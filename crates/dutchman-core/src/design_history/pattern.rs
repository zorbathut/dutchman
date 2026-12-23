//! Patterns and mirrors: the design's repetition of seeds along a layout, written as the
//! model-history pattern row the SolidCraft mapper reads (`seeds` plus a `pattern` layout).
//!
//! A mirror is a pattern whose layout is one reflection. Lengths are millimeters and angles
//! radians. What the design states and the row cannot carry is refused by name, so a pattern
//! never keeps instances the source did not have.

use std::f64::consts::TAU;

use serde_json::{json, Map, Value};

use super::json::{kind, payload, vector, xyz};
use super::ops::{profile, refuse_stated};
use super::parameters::Binder;
use super::sketch::Sketches;
use super::{native_picks, Plan};

type Projection = Result<(Value, Vec<String>), String>;

/// The most instances a layout may ask for, as in the mapper.
const MAX_INSTANCES: u64 = 10_000;
/// How far a derived count may be from a whole number.
const COUNT_TOLERANCE: f64 = 1e-9;
/// Smallest cosine between two statements of one line's direction.
const SAME_LINE: f64 = 1.0 - 1e-9;

const KEYS: &[&str] = &[
    "seeds",
    "layout",
    "instances",
    "native_options",
    "source_settings",
    "native",
];

pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    refuse_stated(operation, KEYS, &[])?;
    let (seeds, mut dependencies) = seeds(operation.get("seeds"), feature, plan)?;
    let omitted = instances(operation.get("instances"))?;
    let stated = operation.get("layout").ok_or("it states no layout")?;
    let pattern = if kind(stated) == Some("points") {
        if !omitted.is_empty() {
            return Err(
                "it skips some of its picked points, which is not projected yet".to_owned(),
            );
        }
        unread_skips(operation)?;
        let (pattern, carrier) = points(payload(stated), feature, plan, sketches)?;
        if !dependencies.contains(&carrier) {
            dependencies.push(carrier);
        }
        pattern
    } else {
        layout(stated, omitted, feature, plan, sketches, binder)?
    };
    let seed_operand = operation.get("seeds");
    let producers = seed_operand.and_then(|seeds| result_picks(seeds.get("bodies")?));
    if let Some(producers) = producers {
        if seed_operand.and_then(|seeds| seeds.get("join")) != Some(&Value::Bool(false)) {
            copies_stay_apart(&producers, &pattern, feature, plan)?;
        }
    }
    let mut value = json!({"seeds": seeds, "pattern": pattern});
    if operation
        .pointer("/seeds/method/kind")
        .and_then(Value::as_str)
        == Some("adjust")
    {
        if let Some(fields) = value.as_object_mut() {
            fields.insert("compute".into(), json!("adjust"));
        }
    }
    Ok((json!({"kind": "pattern", "value": value}), dependencies))
}

/// Whether an Onshape diagnostic only says that the reader's replay of stored geometry has no
/// pattern, mirror, split or variable fillet, about a feature whose design operation reads it
/// completely.
pub(crate) fn restates_note(detail: &str, feature: &Value) -> bool {
    if detail.starts_with("isVariable is not supported yet; kept ") {
        // A setting the reader did not read, such as a partial fillet's, leaves the row unstated.
        return feature.get("unstated").is_none()
            && feature
                .pointer("/definition/operation")
                .is_some_and(super::ops::states_variable_fillet);
    }
    let unread_replay = |names: &[&str]| {
        names.iter().any(|name| {
            detail
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with(" features are not supported yet; kept "))
        })
    };
    if unread_replay(&["splitPart", "split"]) {
        return feature.get("unstated").is_none()
            && feature
                .pointer("/definition/operation")
                .is_some_and(super::split::states_completely);
    }
    unread_replay(&["linearPattern", "circularPattern", "mirror"])
        && feature
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
            == Some("pattern")
        && feature.get("unstated").is_none()
}

fn reverses(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key == "reversed" && value == &json!(true) || reverses(value)),
        Value::Array(items) => items.iter().any(reverses),
        _ => false,
    }
}

/// The seeds as the row states them, and the feature rows they read.
fn seeds(
    seeds: Option<&Value>,
    feature: &str,
    plan: &Plan,
) -> Result<(Value, Vec<String>), String> {
    let seeds = seeds.ok_or("it states no seeds")?;
    match kind(seeds) {
        Some("features") => {
            let selection = seeds
                .get("features")
                .ok_or("its seed features are missing")?;
            match seeds.get("method").map(kind) {
                None | Some(Some("identical")) => {}
                Some(Some("adjust")) => {}
                Some(_) => return Err("its instance method is not projected yet".to_owned()),
            }
            let ids = feature_picks(selection, feature, plan)?;
            let rows = ids
                .iter()
                .map(|id| json!({"kind": "feature", "value": id}))
                .collect::<Vec<_>>();
            Ok((Value::Array(rows), ids))
        }
        // The mapper refuses a face seed or a body seed by its own reason: SolidCraft repeats
        // whole features, and the design names no model body a pick resolves to.
        Some("faces") => Ok((json!([{"kind": "faces"}]), Vec::new())),
        Some("bodies") => {
            let selection = seeds.get("bodies").ok_or("its body selection is missing")?;
            if selection.pointer("/picks/kind").and_then(Value::as_str) == Some("unread") {
                return Ok((
                    json!([{"kind":"bodies","value":{"kind":"unresolved"}}]),
                    Vec::new(),
                ));
            }
            if selection.pointer("/at/kind").and_then(Value::as_str) == Some("pinned") {
                // A seed named twice would be copied twice, and nothing here proves the
                // two copies are one, so a repeated seed stays refused.
                let (value, dependencies) = generated_seeds(selection, feature, plan, false)?;
                return Ok((json!([{"kind":"bodies","value":value}]), dependencies));
            }
            // A native body pick is bound by what it resolves to in this feature's own
            // input evaluation, as a Boolean operand is.
            let native = selection
                .pointer("/picks/value")
                .and_then(Value::as_array)
                .is_some_and(|picks| {
                    picks.iter().any(|pick| {
                        pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
                    })
                });
            if native {
                let mut states = plan
                    .input_topologies
                    .iter()
                    .filter(|state| state.get("input_of").and_then(Value::as_str) == Some(feature));
                let state = states.next().ok_or("its input topology is missing")?;
                if states.next().is_some() {
                    return Err("its input topology is ambiguous".into());
                }
                let bodies = super::body::input_body_list(selection, feature, plan)?;
                // The state says which body it is only when it holds one. Among several,
                // the ids themselves name the bodies, as they do for a body move.
                let held = state.get("bodies").and_then(Value::as_array);
                let value = if held.is_some_and(|held| held.len() == 1) {
                    json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}})
                } else {
                    json!({"kind":"bodies","value":bodies})
                };
                return Ok((json!([{"kind":"bodies","value":value}]), Vec::new()));
            }
            if let Some(producers) = result_picks(selection) {
                let (value, dependencies) = result_seeds(selection, &producers, feature, plan)?;
                return Ok((json!([{"kind":"bodies","value":value}]), dependencies));
            }
            let bodies = super::body::selection(Some(selection))?;
            let input_pick = selection
                .pointer("/picks/value")
                .and_then(Value::as_array)
                .is_some_and(|picks| {
                    picks.iter().all(|pick| {
                        pick.pointer("/target/kind").and_then(Value::as_str)
                            == Some("feature_result")
                    })
                });
            let historical = plan
                .input_topologies
                .iter()
                .filter(|_| input_pick)
                .find(|state| {
                    super::implicit_input_of(state, feature)
                        && bodies.iter().all(|id| {
                            state
                                .get("bodies")
                                .and_then(Value::as_array)
                                .is_some_and(|held| held.iter().any(|v| v.as_str() == Some(id)))
                        })
                });
            let value = if let Some(state) = historical {
                json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}})
            } else {
                json!({"kind":"bodies","value":bodies})
            };
            Ok((json!([{"kind":"bodies","value":value}]), Vec::new()))
        }
        _ => Err("its seeds are malformed".to_owned()),
    }
}

/// The features whose results the picks name, when every pick names one and states no body
/// identity of its own.
fn result_picks(selection: &Value) -> Option<Vec<&str>> {
    selection
        .pointer("/picks/value")?
        .as_array()
        .filter(|picks| !picks.is_empty() && picks.len() <= 10_000)?
        .iter()
        .map(super::body::named_feature)
        .collect()
}

/// A feature's result is a body seed when that feature made exactly one body and the
/// pattern's input state holds it.
fn result_seeds(
    selection: &Value,
    producers: &[&str],
    feature: &str,
    plan: &Plan,
) -> Result<(Value, Vec<String>), String> {
    refuse_stated(selection, &["at", "picks"], &[])?;
    if !selection
        .get("at")
        .is_some_and(|at| super::json::at_input(at, None))
        || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
    {
        return Err("its body selection is not at its input state".into());
    }
    for pick in selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        refuse_stated(pick, &["target"], &[])?;
    }
    let state = plan
        .input_topologies
        .iter()
        .find(|state| state.get("input_of").and_then(Value::as_str) == Some(feature))
        .ok_or("its input topology is missing")?;
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or("its input bodies are missing")?;
    let mut bodies: Vec<&str> = Vec::with_capacity(producers.len());
    for producer in producers {
        let body = super::body::feature_body(producer, feature, held, plan)
            .map_err(|why| why.replacen("its target body", "its seed body", 1))?;
        if bodies.contains(&body) {
            return Err("its body selection repeats a body".into());
        }
        bodies.push(body);
    }
    Ok((
        json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}}),
        producers.iter().map(|id| (*id).to_owned()).collect(),
    ))
}

/// The copies of a whole-shape pattern join the original where they meet, and SolidCraft's body
/// pattern keeps them as separate bodies. Both agree only when the stored result holds every
/// copy of every seed solid on its own.
fn copies_stay_apart(
    producers: &[&str],
    pattern: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<(), String> {
    let solids = plan.seed_solids.get(feature).ok_or(
        "its copies may join the original, and the design stores no result that shows they stay apart; joined copies are not supported yet",
    )?;
    let instances = instance_total(pattern)
        .ok_or("joined copies are not supported yet for this pattern layout")?;
    let seed = producers.iter().try_fold(0_usize, |total, producer| {
        let [body] = plan.target_producers.get(*producer)?.as_slice() else {
            return None;
        };
        total.checked_add(*solids.before.get(body)?)
    });
    let before = solids
        .before
        .values()
        .try_fold(0_usize, |total, count| total.checked_add(*count));
    let expected = seed
        .filter(|seed| *seed > 0)
        .zip(before)
        .zip(
            instances
                .checked_sub(1)
                .and_then(|n| usize::try_from(n).ok()),
        )
        .and_then(|((seed, before), copies)| seed.checked_mul(copies)?.checked_add(before));
    if expected != Some(solids.after) {
        return Err(
            "its stored result does not hold every copy as a separate solid; joined copies are not supported yet"
                .into(),
        );
    }
    Ok(())
}

/// How many instances, the original among them, a single-run layout places.
fn instance_total(pattern: &Value) -> Option<u64> {
    let count = |run: &Value| run.get("count").and_then(Value::as_u64);
    match kind(pattern)? {
        "mirror" => Some(2),
        "circular" => count(pattern),
        "linear" if pattern.get("omitted_instances").is_none() => {
            let first = count(pattern)?;
            match pattern.get("second") {
                Some(second) => first.checked_mul(count(second)?),
                None => Some(first),
            }
        }
        _ => None,
    }
}

/// A producer's body identities belong to the state immediately after that producer.
/// `set_of_bodies` counts several picks of one body once, for a Boolean operand.
pub(super) fn generated_seeds(
    selection: &Value,
    feature: &str,
    plan: &Plan,
    set_of_bodies: bool,
) -> Result<(Value, Vec<String>), String> {
    super::body::readable(selection, set_of_bodies)?;
    let producer = selection
        .pointer("/at/value/value/value")
        .and_then(Value::as_str)
        .filter(|_| {
            selection.pointer("/at/value/kind").and_then(Value::as_str) == Some("after")
                && selection
                    .pointer("/at/value/value/kind")
                    .and_then(Value::as_str)
                    == Some("feature")
        })
        .ok_or("its body selection is not at its input state")?;
    let consumer = plan
        .positions
        .get(feature)
        .ok_or("its feature is not in the timeline")?;
    match plan.positions.get(producer) {
        Some(position) if position < consumer => {}
        Some(_) => {
            return Err(format!(
                "its seed {producer} is not available before this feature"
            ))
        }
        None => return Err(format!("its seed {producer} is not part of the history")),
    }
    super::ops::refuse_stated(selection, &["at", "picks"], &[])?;
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| {
            !picks.is_empty()
                && picks.len() <= 10_000
                && selection.pointer("/picks/kind").and_then(Value::as_str) == Some("named")
        })
        .ok_or("its body picks are empty or exceed the selection limit")?;
    let mut bodies = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for pick in picks {
        // The alias mark says this pick repeats another one, which only a set may drop.
        let pick = if set_of_bodies {
            super::body::without_alias(pick, picks)
        } else {
            std::borrow::Cow::Borrowed(pick)
        };
        let pick = pick.as_ref();
        super::ops::refuse_stated(pick, &["target", "resolved", "native", "witness"], &[])?;
        if !super::body::topology_target(pick.get("target").unwrap_or(&Value::Null), "body")
            || (pick.pointer("/target/value").and_then(Value::as_str) != Some(producer)
                && pick
                    .pointer("/target/value/value/feature")
                    .and_then(Value::as_str)
                    != Some(producer))
        {
            return Err("its generated body does not name its anchored producer".into());
        }
        let resolved = pick
            .get("resolved")
            .and_then(Value::as_array)
            .ok_or("its body picks are not resolved")?;
        let [body] = resolved.as_slice() else {
            return Err("its selection must resolve to one identity per pick".into());
        };
        let id = payload(body)
            .as_str()
            .filter(|id| !id.is_empty() && kind(body) == Some("body"))
            .ok_or("its body identity is missing")?;
        if !seen.insert(id.to_owned()) {
            if set_of_bodies {
                continue;
            }
            return Err("its body selection repeats a body".into());
        }
        bodies.push(json!({"feature":producer,"local_id":id}));
    }
    Ok((
        json!({"kind":"generated","value":{"bodies":bodies}}),
        vec![producer.to_owned()],
    ))
}

fn feature_picks(selection: &Value, feature: &str, plan: &Plan) -> Result<Vec<String>, String> {
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its seeds are read in a state other than its input".to_owned());
    }
    if selection.get("native").is_some() {
        return Err("its seeds have a native selection, which is not projected yet".to_owned());
    }
    let picks = selection.get("picks").unwrap_or(&Value::Null);
    if kind(picks) != Some("named") {
        return Err("its seeds are not named picks".to_owned());
    }
    let picks = payload(picks).as_array().map_or(&[][..], Vec::as_slice);
    if picks.is_empty() {
        return Err("it patterns nothing: it names no seed features".to_owned());
    }
    let consumer = plan
        .positions
        .get(feature)
        .ok_or("its feature is not in the timeline")?;
    let mut ids = Vec::with_capacity(picks.len());
    for pick in picks {
        if pick.get("resolved").is_some() {
            return Err("patterns mixing feature and body seeds are not supported yet: SolidCraft requires one seed kind".to_owned());
        }
        let target = pick.get("target").unwrap_or(&Value::Null);
        if kind(target) != Some("feature_result")
            || !super::pick::states_only(pick, super::pick::NAME_AND_WITNESS)
        {
            return Err(
                "its seeds are not whole feature results, which is all that is projected yet"
                    .to_owned(),
            );
        }
        let id = payload(target).as_str().ok_or("its seed is malformed")?;
        match plan.positions.get(id) {
            Some(position) if position < consumer => ids.push(id.to_owned()),
            Some(_) => {
                return Err(format!(
                    "its seed {id} is not available before this feature"
                ))
            }
            None => return Err(format!("its seed {id} is not part of the history")),
        }
    }
    Ok(ids)
}

/// The instances the design skips, which the row lists so the mapper can refuse them.
fn instances(instances: Option<&Value>) -> Result<Vec<Value>, String> {
    let Some(instances) = instances else {
        return Ok(Vec::new());
    };
    match kind(instances) {
        Some("implicit") => {
            let mut skipped = Vec::new();
            for change in payload(instances).as_array().map_or(&[][..], Vec::as_slice) {
                match change.get("change").and_then(kind) {
                    Some("skipped") => {
                        skipped.push(change.get("index").cloned().unwrap_or(Value::Null));
                    }
                    Some("varied") => {
                        return Err(
                            "it varies parameters in some instances, which is not projected yet"
                                .to_owned(),
                        )
                    }
                    _ => return Err("its instance override is malformed".to_owned()),
                }
            }
            Ok(skipped)
        }
        Some("members") => {
            Err("its instances are features of their own, which is not projected yet".to_owned())
        }
        _ => Err("its instances are malformed".to_owned()),
    }
}

fn layout(
    layout: &Value,
    omitted: Vec<Value>,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let body = payload(layout);
    // Skipped positions are a feature of grid layouts only.
    let grid = matches!(kind(layout), Some("linear"));
    if !omitted.is_empty() && !grid {
        return Err(
            "it skips instances of a layout that is not a linear one, which is not projected yet"
                .to_owned(),
        );
    }
    match kind(layout) {
        Some("linear") => linear(body, omitted, feature, plan, binder),
        Some("circular") => circular(body, feature, plan, binder),
        Some("path") => path(body, feature, plan, sketches, binder),
        Some("mirror") => mirror(body, feature, plan),
        Some("composite") => {
            let stages = body.as_array().ok_or("its pattern stages are malformed")?;
            let mut rows = Vec::with_capacity(stages.len());
            for stage in stages {
                let pattern = match kind(stage) {
                    Some("linear") => linear(payload(stage), Vec::new(), feature, plan, binder)?,
                    Some("circular") => circular(payload(stage), feature, plan, binder)?,
                    Some("mirror") => mirror(payload(stage), feature, plan)?,
                    Some("scale") => json!({"kind": "scale"}),
                    _ => json!({"kind": "native"}),
                };
                rows.push(json!({"pattern": pattern, "layout_kind": kind(stage)}));
            }
            Ok(json!({"kind": "composite", "stages": rows}))
        }
        // The mapper refuses each by name.
        Some("scale") => Ok(json!({"kind": "scale"})),
        Some(other @ ("dimensions" | "table" | "follow" | "chain")) => Ok(json!({"kind": other})),
        Some("native") => Ok(json!({"kind": "unresolved", "form": payload(layout)})),
        _ => Err("its layout is malformed".to_owned()),
    }
}

/// A count the design states: a whole number of at least one.
fn count(value: f64) -> Result<u64, String> {
    if !value.is_finite() || value < 1.0 || (value - value.round()).abs() > COUNT_TOLERANCE {
        return Err("its count is not a whole number of at least one".to_owned());
    }
    let count = value.round() as u64;
    if count > MAX_INSTANCES {
        return Err("patterns with more than 10000 instances are not supported yet".to_owned());
    }
    Ok(count)
}

/// How a run places its instances, with the options the row cannot carry refused.
enum Placed {
    /// `count` instances `spacing` apart; `symmetric` when both sides of the seed are used.
    Regular {
        count: u64,
        spacing: f64,
        symmetric: bool,
    },
    /// Explicit offsets from the first instance, from a list of neighbor spacings.
    Offsets(Vec<f64>),
    /// `count` instances over the whole path or turn.
    Fit(u64),
}

fn run(run: &Value, binder: &Binder<'_>, what: &str) -> Result<Placed, String> {
    refuse_stated(
        run,
        &["spacing", "sides", "seed", "increments", "native"],
        &[],
    )?;
    if run
        .get("increments")
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty())
    {
        return Err(format!(
            "its {what} run changes seed parameters per instance, which is not projected yet"
        ));
    }
    if run.get("seed").is_some_and(|seed| !seed.is_null()) {
        return Err(format!(
            "its {what} run puts the seed away from the run's first instance, which is not projected yet"
        ));
    }
    let mut symmetric = false;
    match run.get("sides") {
        None => {}
        Some(sides) => match kind(sides) {
            Some("one") => {}
            Some("symmetric") => {
                let sides = payload(sides);
                let total = sides.get("count").and_then(Value::as_str) == Some("total");
                if !total || sides.get("extent").is_some_and(|extent| !extent.is_null()) {
                    return Err(format!("its {what} run is symmetric in a way that is not projected yet: only a total count about the seed is"));
                }
                symmetric = true;
            }
            Some("against") => {
                return Err(format!(
                    "its {what} run goes against its direction, which is not projected yet"
                ))
            }
            Some("reverse") => {
                return Err(format!(
                "its {what} run has a second arm with its own spacing, which is not projected yet"
            ))
            }
            _ => {
                return Err(format!(
                    "its {what} run places its instances in a way that is malformed"
                ))
            }
        },
    }
    let spacing = run.get("spacing").ok_or("its run states no spacing")?;
    let body = payload(spacing);
    // The steps of a circular run are angles.
    let step = |value: &Value| match what {
        "angular" => binder.angle(value),
        _ => binder.number(value),
    };
    let number = |key: &str, what: &str| -> Result<f64, String> {
        let value = body
            .get(key)
            .ok_or_else(|| format!("its {what} is not stated"))?;
        match key {
            "count" => binder.plain(value),
            _ => step(value),
        }
    };
    let placed = match kind(spacing) {
        Some("pitch") => Placed::Regular {
            count: count(number("count", "count")?)?,
            spacing: number("pitch", "spacing")?,
            symmetric,
        },
        Some("span") => {
            let total = count(number("count", "count")?)?;
            if total < 2 {
                return Err("a run of one instance has no span to divide".to_owned());
            }
            Placed::Regular {
                count: total,
                spacing: number("span", "span")? / (total - 1) as f64,
                symmetric,
            }
        }
        Some("pitch_span") => {
            let pitch = number("pitch", "spacing")?;
            let span = number("span", "span")?;
            if pitch <= 0.0 || !pitch.is_finite() {
                return Err("its spacing is malformed".to_owned());
            }
            Placed::Regular {
                count: count(span / pitch + 1.0)
                    .map_err(|_| "its span is not a whole number of spacings".to_owned())?,
                spacing: pitch,
                symmetric,
            }
        }
        Some("fit") => Placed::Fit(count(number("count", "count")?)?),
        Some("up_to") => {
            return Err("a run filled up to a reference is not projected yet".to_owned())
        }
        Some("list") => {
            let mut offsets = vec![0.0];
            let mut at = 0.0;
            for gap in body.as_array().map_or(&[][..], Vec::as_slice) {
                if gap.is_null() {
                    return Err("one of its neighbor spacings is not stated".to_owned());
                }
                at += step(gap)?;
                offsets.push(at);
            }
            if offsets.len() as u64 > MAX_INSTANCES {
                return Err(
                    "patterns with more than 10000 instances are not supported yet".to_owned(),
                );
            }
            Placed::Offsets(offsets)
        }
        Some("native") => {
            return Err(super::json::kind_reason(
                "its spacing is not established",
                body.as_str(),
            ));
        }
        _ => return Err("its spacing is malformed".to_owned()),
    };
    if symmetric && !matches!(placed, Placed::Regular { .. }) {
        return Err("a symmetric run with this spacing is not projected yet".to_owned());
    }
    Ok(placed)
}

/// The resolved vector of a construction.
fn resolved(construction: Option<&Value>, key: &str, what: &str) -> Result<[f64; 3], String> {
    let found = construction.and_then(|c| c.get("resolved"));
    let found = match key {
        "" => found,
        key => found.and_then(|resolved| resolved.get(key)),
    };
    found
        .and_then(vector)
        .ok_or_else(|| format!("it states no resolved {what}"))
}

/// Resolve only a complete, unmodified direction constraint. Cached results above
/// remain authoritative; no final-body geometry is used to guess historical picks.
fn stated_direction(construction: &Value) -> Option<[f64; 3]> {
    if !construction.get("after")?.as_array()?.is_empty()
        || construction.get("solution").is_some()
        || construction.get("mode").is_some()
    {
        return None;
    }
    let inputs = construction.get("inputs")?.as_array()?;
    let [input] = inputs.as_slice() else {
        return None;
    };
    if input.pointer("/role/subject")?.as_str()? != "whole" || input.get("value").is_some() {
        return None;
    }
    let relation = input.pointer("/role/relation/kind")?.as_str()?;
    let reference = input.get("reference")?;
    let direction = match kind(reference)? {
        "built" => {
            let built = payload(reference);
            let resolved = built.get("resolved")?;
            match (kind(built)?, relation) {
                ("direction", "parallel" | "coincident") => vector(resolved),
                ("axis", "parallel" | "coincident") => vector(resolved.get("direction")?),
                ("plane", "perpendicular") => vector(resolved.get("normal")?),
                ("curve", "parallel" | "coincident") if kind(resolved) == Some("segment") => {
                    difference(resolved.get("start")?, resolved.get("end")?)
                }
                _ => None,
            }
        }
        "picks" => {
            let selection = payload(reference);
            if selection.pointer("/at/kind")?.as_str()? != "input"
                || selection.pointer("/picks/kind")?.as_str()? != "named"
            {
                return None;
            }
            let picks = selection.pointer("/picks/value")?.as_array()?;
            if picks
                .iter()
                .any(|pick| pick.get("context").is_some() || pick.get("domain").is_some())
            {
                return None;
            }
            match picks.as_slice() {
                [first, second] if relation == "coincident" => difference(
                    first.pointer("/witness/point")?,
                    second.pointer("/witness/point")?,
                ),
                [pick] => {
                    let witness = pick.get("witness")?;
                    match relation {
                        "parallel" | "coincident" => witness.get("direction").and_then(vector),
                        "perpendicular" => witness
                            .get("surface")
                            .filter(|surface| kind(surface) == Some("plane"))
                            .and_then(|surface| surface.get("normal"))
                            .and_then(vector),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }?;
    let [x, y, z] = direction;
    let length = x.hypot(y).hypot(z);
    if !length.is_finite() || length <= 1e-12 {
        return None;
    }
    let sign = if input
        .get("reversed")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        -1.0
    } else {
        1.0
    };
    Some([sign * x / length, sign * y / length, sign * z / length])
}

fn difference(start: &Value, end: &Value) -> Option<[f64; 3]> {
    let [a, b, c] = vector(start)?;
    let [x, y, z] = vector(end)?;
    Some([x - a, y - b, z - c])
}

/// Whether `operation` is an Onshape pattern with a run or an axis that goes against the
/// reference picked for it. Its direction is proven on that reference in the input state.
pub(super) fn reverses_a_pick(operation: &Value, feature: &str) -> bool {
    feature.starts_with("onshape:")
        && kind(operation) == Some("pattern")
        && operation.pointer("/value/layout").is_some_and(reverses)
}

/// The way a run or an axis goes, from the direction its construction stores.
///
/// Onshape's opposite flag turns the step against the picked reference. A reader can store the
/// direction of the reference itself or the turned one, so the two are compared: a stored
/// direction along the reference still has to turn.
fn turned(
    construction: Option<&Value>,
    stored: [f64; 3],
    feature: &str,
    plan: &Plan,
) -> Result<[f64; 3], String> {
    const UNPROVEN: &str = "it goes against the direction picked for it, and the direction of what is picked is not stored in the shape before it, which is not supported yet";
    let Some(construction) = construction.filter(|value| reverses(value)) else {
        return Ok(stored);
    };
    if !feature.starts_with("onshape:") {
        return Ok(stored);
    }
    let input = match construction.get("inputs").and_then(Value::as_array) {
        Some(inputs) if !construction.get("after").is_some_and(super::ops::stated) => {
            match inputs.as_slice() {
                [input] => input,
                _ => return Err(UNPROVEN.to_owned()),
            }
        }
        _ => return Err(UNPROVEN.to_owned()),
    };
    let picked = picked_direction(input, feature, plan).ok_or(UNPROVEN)?;
    let length = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>().sqrt();
    let along = picked.iter().zip(stored).map(|(a, b)| a * b).sum::<f64>()
        / (length(picked) * length(stored));
    if along >= SAME_LINE {
        Ok(stored.map(|c| -c))
    } else if along <= -SAME_LINE {
        Ok(stored)
    } else {
        Err(
            "its stored direction is not along what is picked for it, which is not supported yet"
                .to_owned(),
        )
    }
}

/// The normal of the Onshape default plane `pick` names: by its principal entity, or by
/// the id every Part Studio gives that plane, which the reader keeps for the stored query.
/// Right looks along +x, Front along -y and Top along +z.
fn default_plane(pick: &Value) -> Option<[f64; 3]> {
    let target = pick.get("target")?;
    let entity = match kind(target)? {
        "principal" => {
            let target = payload(target);
            if target.get("container").is_some_and(super::ops::stated) {
                return None;
            }
            target.get("entity")?.as_str()?
        }
        "native" => {
            let native = pick.get("native")?;
            if native.get("codec")?.as_str()? != "onshape" {
                return None;
            }
            match native.pointer("/value/value")?.as_str()? {
                "JEC" => "yz_plane",
                "JCC" => "xz_plane",
                "JDC" => "xy_plane",
                _ => return None,
            }
        }
        _ => return None,
    };
    match entity {
        "yz_plane" => Some([1.0, 0.0, 0.0]),
        "xz_plane" => Some([0.0, -1.0, 0.0]),
        "xy_plane" => Some([0.0, 0.0, 1.0]),
        _ => None,
    }
}

/// The direction of the picked default plane, or the one the picked straight edge,
/// cylindrical face or flat face has in the shape before the step.
fn picked_direction(input: &Value, feature: &str, plan: &Plan) -> Option<[f64; 3]> {
    let reference = input.get("reference")?;
    let selection = payload(reference);
    if kind(reference) != Some("picks")
        || selection.get("at").and_then(kind) != Some("input")
        || selection.get("picks").and_then(kind) != Some("named")
    {
        return None;
    }
    let [pick] = selection.pointer("/picks/value")?.as_array()?.as_slice() else {
        return None;
    };
    // A default plane is in no shape: its direction is fixed.
    if let Some(normal) = default_plane(pick) {
        return Some(normal);
    }
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = plan.whole(states.next().filter(|_| states.next().is_none())?);
    let state = state.as_ref();
    let entity = match pick.get("resolved").filter(|rows| !rows.is_null()) {
        Some(rows) => match rows.as_array()?.as_slice() {
            [entity] => entity,
            _ => return None,
        },
        None => {
            let native = pick.get("native").filter(|name| !name.is_null())?;
            native_picks::member_row(state, "entity_names", "native", native)?.get("entity")?
        }
    };
    match kind(entity)? {
        "edge" => {
            let edge = native_picks::member_row(state, "edge_geometry", "edge", payload(entity))?;
            let curve = edge.pointer("/carrier/curve")?;
            (kind(curve) == Some("line"))
                .then(|| curve.get("direction").and_then(vector))
                .flatten()
        }
        "face" => {
            let face = native_picks::member_row(state, "face_geometry", "face", payload(entity))?;
            let surface = face.get("surface")?;
            match kind(surface)? {
                "cylinder" => surface.get("axis").and_then(vector),
                // Of a face that looks against its plane, either direction could be meant.
                "plane" if face.get("reversed").and_then(Value::as_bool) == Some(false) => {
                    surface.get("normal").and_then(vector)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn linear(
    layout: &Value,
    omitted: Vec<Value>,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    refuse_stated(layout, &["first", "second", "seed_only", "native"], &[])?;
    if let Some(flag) = layout.get("seed_only").filter(|flag| !flag.is_null()) {
        if super::json::literal(flag).and_then(Value::as_bool) != Some(false) {
            return Err(
                "its second run repeats only the seed, which is not projected yet".to_owned(),
            );
        }
    }
    let first = linear_run(
        layout.get("first").ok_or("it states no first run")?,
        feature,
        plan,
        binder,
    )?;
    let mut out = match first {
        Run::Regular {
            direction,
            count,
            spacing,
            symmetric,
        } => {
            let mut out = Map::new();
            out.insert("kind".into(), json!("linear"));
            out.insert("direction".into(), xyz(direction));
            out.insert("spacing".into(), json!(spacing));
            out.insert("count".into(), json!(count));
            if symmetric {
                out.insert("symmetric".into(), json!(true));
            }
            out
        }
        Run::Offsets { direction, offsets } => {
            let mut out = Map::new();
            out.insert("kind".into(), json!("linear_offsets"));
            out.insert("direction".into(), xyz(direction));
            out.insert("offsets".into(), json!(offsets));
            out
        }
    };
    if let Some(second) = layout.get("second").filter(|second| !second.is_null()) {
        let Run::Regular {
            direction,
            count,
            spacing,
            symmetric,
        } = linear_run(second, feature, plan, binder)?
        else {
            return Err("an irregular second run is not projected yet".to_owned());
        };
        if out.get("kind").and_then(Value::as_str) != Some("linear") {
            return Err("an irregular first run with a second run is not projected yet".to_owned());
        }
        let mut second = Map::new();
        second.insert("direction".into(), xyz(direction));
        second.insert("spacing".into(), json!(spacing));
        second.insert("count".into(), json!(count));
        if symmetric {
            second.insert("symmetric".into(), json!(true));
        }
        out.insert("second".into(), Value::Object(second));
    }
    if !omitted.is_empty() {
        out.insert("omitted_instances".into(), Value::Array(omitted));
    }
    Ok(Value::Object(out))
}

enum Run {
    Regular {
        direction: [f64; 3],
        count: u64,
        spacing: f64,
        symmetric: bool,
    },
    Offsets {
        direction: [f64; 3],
        offsets: Vec<f64>,
    },
}

fn linear_run(
    run_value: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Run, String> {
    refuse_stated(run_value, &["direction", "run", "native"], &[])?;
    let construction = run_value.get("direction");
    let direction = match resolved(construction, "", "direction") {
        Ok(stored) => turned(construction, stored, feature, plan)?,
        Err(reason) => construction.and_then(stated_direction).ok_or_else(|| {
            construction.map_or(reason, |c| {
                format!(
                    "it states no resolved direction: {}",
                    super::plane::unresolved_reason(c)
                )
            })
        })?,
    };
    let placed = run(
        run_value.get("run").ok_or("it states no run")?,
        binder,
        "linear",
    )?;
    Ok(match placed {
        Placed::Regular {
            count,
            spacing,
            symmetric,
        } => Run::Regular {
            direction,
            count,
            spacing,
            symmetric,
        },
        Placed::Offsets(offsets) => Run::Offsets { direction, offsets },
        Placed::Fit(_) => {
            return Err(
                "a linear run cannot fit its instances over a whole turn or path".to_owned(),
            )
        }
    })
}

/// Whether an angular run is a count over a span of one whole turn, either way round.
fn full_turn(run: &Value, binder: &Binder<'_>) -> bool {
    let spacing = run.get("spacing").unwrap_or(&Value::Null);
    kind(spacing) == Some("span")
        && payload(spacing)
            .get("span")
            .and_then(|span| binder.number(span).ok())
            .is_some_and(|span| (span.abs() - TAU).abs() <= 1e-9)
}

fn circular(
    layout: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    refuse_stated(
        layout,
        &["axis", "angular", "radial", "orientation", "native"],
        &[],
    )?;
    if layout.get("radial").is_some_and(|radial| !radial.is_null()) {
        return Err(
            "its radial run is not projected: SolidCraft circular patterns have none".to_owned(),
        );
    }
    match layout.get("orientation").map(kind) {
        None | Some(Some("follow")) => {}
        Some(Some("fixed")) => {
            return Err(
                "its instances keep the seed's orientation, which a circular pattern does not do"
                    .to_owned(),
            )
        }
        Some(_) => return Err("its instance orientation is not projected yet".to_owned()),
    }
    let axis = layout.get("axis");
    let origin = resolved(axis, "origin", "axis")?;
    let direction = resolved(axis, "direction", "axis")?;
    let angular = layout.get("angular").ok_or("it states no angular run")?;
    let placed = match run(angular, binder, "angular")? {
        // A span of a whole turn has no last instance on the first one: its instances
        // divide the turn evenly. Any other span ends on its last instance.
        Placed::Regular {
            count,
            symmetric: false,
            ..
        } if full_turn(angular, binder) => Placed::Fit(count),
        placed => placed,
    };
    // Instances that divide a whole turn lie at the same places either way round.
    let direction = match placed {
        Placed::Fit(_) => direction,
        _ => turned(axis, direction, feature, plan)?,
    };
    let mut out = Map::new();
    out.insert("axis_origin".into(), xyz(origin));
    out.insert("axis_dir".into(), xyz(direction));
    match placed {
        Placed::Fit(count) => {
            out.insert("kind".into(), json!("circular"));
            out.insert("angle".into(), json!(TAU));
            out.insert("count".into(), json!(count));
        }
        Placed::Regular {
            count,
            spacing,
            symmetric,
        } => {
            if symmetric {
                return Err("a symmetric angular run is not projected yet".to_owned());
            }
            let angles: Vec<f64> = (0..count).map(|i| spacing * i as f64).collect();
            out.insert("kind".into(), json!("circular_angles"));
            out.insert("angles".into(), json!(angles));
        }
        Placed::Offsets(angles) => {
            out.insert("kind".into(), json!("circular_angles"));
            out.insert("angles".into(), json!(angles));
        }
    }
    Ok(Value::Object(out))
}

fn path(
    layout: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    refuse_stated(layout, &["path", "run", "orientation", "native"], &[])?;
    match layout.get("orientation").map(kind) {
        None | Some(Some("fixed")) => {}
        Some(_) => {
            return Err("its instances turn with the path, which is not projected yet".to_owned())
        }
    }
    if layout.pointer("/path/picks/kind").and_then(Value::as_str) == Some("unread") {
        return Err("pattern paths from native are not supported yet: SolidCraft requires curves of an earlier mapped planar sketch".to_owned());
    }
    if layout
        .pointer("/path/picks/value")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
    {
        return Err("its pattern path is not resolved".to_owned());
    }
    let (sketch, _) = profile(layout.get("path"), feature, plan, sketches)
        .map_err(|reason| reason.replace("profile", "path"))?;
    let selected = sketches.selected(layout.get("path").unwrap_or(&Value::Null), sketch);
    let selected = if kind(&selected) == Some("sketch_entities") {
        json!({"kind":"sketch_curves","value":{"sketch":sketch,"curves":selected.pointer("/value/entities")}})
    } else {
        selected
    };
    let placed = run(layout.get("run").ok_or("it states no run")?, binder, "path")?;
    let (count, spacing) = match placed {
        Placed::Regular {
            count,
            spacing,
            symmetric: false,
        } => (count, spacing),
        Placed::Regular { .. } => {
            return Err("a symmetric path run is not projected yet".to_owned())
        }
        Placed::Fit(_) => {
            return Err("a run fitted over the whole path is not projected yet".to_owned())
        }
        Placed::Offsets(_) => {
            return Err("a path run of listed spacings is not projected yet".to_owned())
        }
    };
    Ok(json!({"kind": "curve_driven", "path": selected,
        "spacing": spacing, "count": count}))
}

/// Whether `operation` is a mirror, or has a mirror stage, whose plane is stated only by the
/// face picked for it.
pub(super) fn mirrors_across_a_pick(operation: &Value) -> bool {
    let picked = |layout: &Value| {
        kind(layout) == Some("mirror")
            && payload(layout).get("plane").is_some_and(|plane| {
                plane.get("resolved").is_none_or(Value::is_null) && one_picked_face(plane).is_some()
            })
    };
    let layout = operation.pointer("/value/layout").unwrap_or(&Value::Null);
    kind(operation) == Some("pattern")
        && match kind(layout) {
            Some("composite") => payload(layout)
                .as_array()
                .is_some_and(|stages| stages.iter().any(picked)),
            _ => picked(layout),
        }
}

/// The one pick a plane is laid on, when the construction states nothing else.
fn one_picked_face(plane: &Value) -> Option<&Value> {
    if plane.as_object()?.iter().any(|(key, value)| {
        !matches!(
            key.as_str(),
            "inputs" | "after" | "resolved" | "resolved_in"
        ) && !value.is_null()
    }) || !plane
        .get("after")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return None;
    }
    let [input] = plane.get("inputs")?.as_array()?.as_slice() else {
        return None;
    };
    let selection = input.pointer("/reference/value")?;
    if input.pointer("/role/subject")?.as_str()? != "whole"
        || input.pointer("/role/relation/kind")?.as_str()? != "coincident"
        || input.get("value").is_some()
        || kind(input.get("reference")?) != Some("picks")
        || selection.pointer("/at/kind")?.as_str()? != "input"
        || selection.pointer("/picks/kind")?.as_str()? != "named"
    {
        return None;
    }
    match selection.pointer("/picks/value")?.as_array()?.as_slice() {
        [pick] => Some(pick),
        _ => None,
    }
}

/// The plane of the flat face a mirror picks in its own input state. The pick has to resolve
/// to that face, and where the source also says where the face lies, the two have to agree.
fn picked_plane(plane: &Value, feature: &str, plan: &Plan) -> Result<([f64; 3], [f64; 3]), String> {
    let pick = one_picked_face(plane).ok_or("it states no resolved mirror plane")?;
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = match (states.next(), states.next()) {
        (Some(state), None) => state,
        _ => return Err("it states no resolved mirror plane".to_owned()),
    };
    let stated = |key: &str| pick.get(key).is_some_and(|value| !value.is_null());
    if !stated("resolved") || !stated("witness") {
        return Err("it states no resolved mirror plane".to_owned());
    }
    let face = native_picks::resolve(pick, state, Some("face")).ok_or(
        "its mirror face is not one its input holds where the source says it is, which is not supported yet",
    )?;
    let surface = native_picks::member_row(state, "face_geometry", "face", payload(&face))
        .and_then(|row| row.get("surface"))
        .ok_or("the surface of its mirror face is not stated")?;
    if kind(surface) != Some("plane") {
        return Err("mirroring across a face that is not flat is not supported yet".to_owned());
    }
    native_picks::plane(surface).ok_or_else(|| "its mirror face is not placed".to_owned())
}

/// Refuses a pattern whose reader kept its skipped instances as a source option, which says
/// that some are left out without saying which.
fn unread_skips(operation: &Value) -> Result<(), String> {
    let unread = operation
        .get("native_options")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .any(|(key, _)| {
            key.rsplit(':')
                .next()
                .is_some_and(|name| name.split('_').any(|word| word.starts_with("skip")))
        });
    if unread {
        return Err("it skips instances that were not read, so which picked points get one is not known; not supported yet".to_owned());
    }
    Ok(())
}

/// One instance at each picked sketch point: the picks as a hole states its locations, and the
/// position of the seed's point that lands on each. Also the feature row carrying the sketch.
fn points(
    layout: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<(Value, String), String> {
    refuse_stated(layout, &["points", "reference"], &[])?;
    let reference = layout
        .get("reference")
        .filter(|value| !value.is_null())
        .ok_or(
        "it does not state which point of the seed lands on each picked point; not supported yet",
    )?;
    let reference = match kind(reference) {
        Some("point") => reference
            .get("resolved")
            .and_then(vector)
            .ok_or("its reference point on the seed has no stated position; not supported yet")?,
        Some("centroid") => return Err(
            "its reference is the seed's centroid, whose position is not stated; not supported yet"
                .to_owned(),
        ),
        _ => return Err("its reference point is malformed".to_owned()),
    };
    // A whole sketch stands for its points; its circles and arcs are not picked points.
    let positions = json!({"points": layout.get("points"), "centers": ["points"]});
    let mut row = Map::new();
    let carrier = super::hole::points(
        &positions,
        feature,
        plan,
        sketches,
        &mut row,
        "one of its picked points is not a resolved sketch point; not supported yet",
    )?;
    row.insert("kind".to_owned(), json!("points"));
    row.insert("reference".to_owned(), xyz(reference));
    Ok((Value::Object(row), carrier))
}

fn mirror(layout: &Value, feature: &str, plan: &Plan) -> Result<Value, String> {
    refuse_stated(layout, &["plane", "stitch_tolerance", "native"], &[])?;
    let plane = layout.get("plane");
    if let Some(plane) = plane.filter(|plane| plane.get("resolved").is_none_or(Value::is_null)) {
        let (origin, normal) = picked_plane(plane, feature, plan)?;
        return Ok(
            json!({"kind": "mirror", "plane_origin": xyz(origin), "plane_normal": xyz(normal)}),
        );
    }
    let origin = resolved(plane, "origin", "mirror plane")?;
    let normal = resolved(plane, "normal", "mirror plane")?;
    Ok(json!({"kind": "mirror", "plane_origin": xyz(origin), "plane_normal": xyz(normal)}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::{json, Value};

    use super::super::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, sketch_id, square_sketch,
    };
    use super::super::CODE_FEATURE;
    use crate::Report;

    fn lit(value: f64) -> Value {
        json!({"kind": "literal", "value": value})
    }

    fn whole(count: f64) -> Value {
        json!({"kind": "literal", "value": count as u32})
    }

    fn xyz(v: [f64; 3]) -> Value {
        json!({"x": v[0], "y": v[1], "z": v[2]})
    }

    fn construction(resolved: Value) -> Value {
        json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": resolved})
    }

    fn direction(v: [f64; 3]) -> Value {
        construction(xyz(v))
    }

    fn run(spacing: Value) -> Value {
        json!({"spacing": spacing, "increments": []})
    }

    fn pitch(count: f64, pitch: f64) -> Value {
        json!({"kind": "pitch", "value": {"count": whole(count), "pitch": lit(pitch)}})
    }

    fn linear_run(v: [f64; 3], spacing: Value) -> Value {
        json!({"direction": direction(v), "run": run(spacing)})
    }

    fn picks(seeds: &[u32]) -> Value {
        let picks: Vec<Value> = seeds
            .iter()
            .map(|n| json!({"target": {"kind": "feature_result", "value": feature_id(*n)}}))
            .collect();
        json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}})
    }

    fn pattern(seeds: Value, layout: Value) -> Value {
        json!({"kind": "pattern", "value": {"seeds": seeds, "layout": layout,
            "instances": {"kind": "implicit", "value": []},
            "native_options": {}, "source_settings": {}}})
    }

    fn of_features(seeds: &[u32]) -> Value {
        json!({"kind": "features", "features": picks(seeds)})
    }

    /// A block (feature 1, sketches 1 and 2) and a pattern (feature 2) of `operation`.
    fn history(operation: Value) -> (Vec<Value>, Value) {
        let mut report = Report::default();
        let ir = design_only(
            vec![
                feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
                feature(2, "Pattern", operation),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 1)],
            None,
        );
        let _ = super::super::project(&ir, &mut report);
        let wire = crate::ir_wire::to_value(&ir).unwrap();
        let mut rows = wire["model"]["features"].as_array().unwrap().clone();
        rows.sort_by_key(|row| row["ordinal"].as_u64().unwrap());
        let detail = report
            .losses()
            .iter()
            .find(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
            .map_or(Value::Null, |loss| json!(loss.detail));
        (rows, detail)
    }

    /// The pattern row's operation value, or the refusal detail.
    fn project(layout: Value) -> Result<Value, String> {
        project_seeds(of_features(&[1]), layout)
    }

    fn project_seeds(seeds: Value, layout: Value) -> Result<Value, String> {
        let (rows, detail) = history(pattern(seeds, layout));
        let last = rows.last().unwrap();
        match last["definition"]["value"]["kind"].as_str().unwrap() {
            "pattern" => Ok(last["definition"]["value"]["value"].clone()),
            _ => Err(detail.as_str().unwrap().to_owned()),
        }
    }

    fn constructed_run(reference: Value, relation: &str) -> Value {
        json!({"direction": {"inputs": [{"role": {"subject": "whole",
            "relation": {"kind": relation}}, "reference": reference}],
            "after": [], "resolved_in": {}}, "run": run(pitch(3.0, 12.0))})
    }

    fn built(kind: &str, value: Value) -> Value {
        let mut value = construction(value);
        value["kind"] = json!(kind);
        json!({"kind": "built", "value": value})
    }

    fn witnessed(witnesses: Vec<Value>) -> Value {
        let picks: Vec<Value> = witnesses
            .into_iter()
            .map(|mut witness| {
                witness["curves"] = json!([]);
                json!({"target": {"kind": "native"}, "witness": witness})
            })
            .collect();
        json!({"kind": "picks", "value": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": picks}}})
    }

    fn check_direction(reference: Value, relation: &str) {
        let first = constructed_run(reference, relation);
        let result = project(json!({"kind": "linear", "value": {"first": first}})).unwrap();
        assert_eq!(result["pattern"]["direction"], xyz([0.0, 1.0, 0.0]));
    }

    #[test]
    fn direction_from_edge_witness() {
        check_direction(
            witnessed(vec![json!({"direction": xyz([0.0, 1.0, 0.0])})]),
            "parallel",
        );
    }

    #[test]
    fn direction_from_axis() {
        check_direction(
            built(
                "axis",
                json!({"origin": xyz([0.0; 3]),
            "direction": xyz([0.0, 1.0, 0.0])}),
            ),
            "parallel",
        );
    }

    #[test]
    fn direction_from_face_normal() {
        check_direction(
            witnessed(vec![json!({"surface": {"kind": "plane",
            "origin": xyz([0.0; 3]), "normal": xyz([0.0, 1.0, 0.0]),
            "u_axis": xyz([1.0, 0.0, 0.0])}})]),
            "perpendicular",
        );
    }

    #[test]
    fn direction_from_two_points() {
        check_direction(
            witnessed(vec![
                json!({"point": xyz([2.0, 3.0, 4.0])}),
                json!({"point": xyz([2.0, 8.0, 4.0])}),
            ]),
            "coincident",
        );
    }

    #[test]
    fn direction_from_stated_sketch_line_segment() {
        check_direction(
            built(
                "curve",
                json!({"kind": "segment",
            "start": xyz([2.0, 3.0, 4.0]), "end": xyz([2.0, 8.0, 4.0])}),
            ),
            "parallel",
        );
    }

    #[test]
    fn stated_direction_preserves_reversal_and_cached_results() {
        let mut first = constructed_run(
            built(
                "axis",
                json!({"origin": xyz([0.0; 3]),
            "direction": xyz([0.0, 1.0, 0.0])}),
            ),
            "parallel",
        );
        first["direction"]["inputs"][0]["reversed"] = json!(true);
        let result = project(json!({"kind": "linear", "value": {"first": first.clone()}})).unwrap();
        assert_eq!(result["pattern"]["direction"], xyz([0.0, -1.0, 0.0]));
        first["direction"]["resolved"] = xyz([1.0, 0.0, 0.0]);
        let result = project(json!({"kind": "linear", "value": {"first": first}})).unwrap();
        assert_eq!(result["pattern"]["direction"], xyz([1.0, 0.0, 0.0]));
    }

    #[test]
    fn only_a_completely_read_variable_fillet_outlives_its_note() {
        let note = "isVariable is not supported yet; kept the final STEP geometry; subject: Round";
        let end = |fraction: f64, radius: f64| {
            json!({"at": {"kind": "parameter", "value": {"along": {"kind": "chain"},
                "fraction": {"kind": "literal", "value": fraction}}},
                "value": {"kind": "literal", "value": radius}})
        };
        let constant = json!({"kind": "radius", "value": {"kind": "literal", "value": 2.0}});
        let variable = json!({"kind": "variable", "value": {
            "points": [end(0.0, 2.0), end(1.0, 4.0)], "law": {"kind": "linear"}}});
        let row = |sizes: &[&Value]| {
            let sets: Vec<_> = sizes
                .iter()
                .map(|size| json!({"kind": "edges", "section": {"size": size}}))
                .collect();
            json!({"definition": {"operation": {"kind": "fillet", "value": {"sets": sets}}}})
        };
        let whole = row(&[&variable, &constant]);
        assert!(super::restates_note(note, &whole));
        let other = "isPartial is not supported yet; kept the final STEP geometry; subject: Round";
        assert!(!super::restates_note(other, &whole));
        // One radius everywhere never stands in for the radii at the ends.
        assert!(!super::restates_note(note, &row(&[&constant])));
        assert!(!super::restates_note(note, &row(&[])));
        for field in ["/value/law", "/value/points/1/value", "/value/points/1/at"] {
            let mut part = variable.clone();
            *part.pointer_mut(field).unwrap() = json!(null);
            assert!(!super::restates_note(note, &row(&[&part])), "{field}");
        }
        let mut unread = whole.clone();
        unread["unstated"] = json!("members");
        assert!(!super::restates_note(note, &unread));
    }

    #[test]
    fn only_the_replay_note_of_a_read_pattern_is_set_aside() {
        let note =
            "mirror features are not supported yet; kept the final STEP geometry; subject: M";
        let feature = json!({"definition": {"operation": {"kind": "pattern"}}});
        assert!(super::restates_note(note, &feature));
        let other = "reapplyFeatures requires an instance evaluation order; subject: M";
        assert!(!super::restates_note(other, &feature));
        let unread = json!({"definition": {"operation": {"kind": "unresolved"}}});
        assert!(!super::restates_note(note, &unread));
        let mut partial = feature.clone();
        partial["unstated"] = json!({});
        assert!(!super::restates_note(note, &partial));
        let mut reversed = feature.clone();
        reversed["definition"]["operation"]["value"] =
            json!({"layout": {"value": {"axis": {"inputs": [{"reversed": true}]}}}});
        assert!(super::restates_note(note, &reversed));
    }

    #[test]
    fn only_the_replay_note_of_a_read_variable_fillet_is_set_aside() {
        let note = "isVariable is not supported yet; kept the final STEP geometry; subject: F";
        let fillet = |size: Value| {
            json!({"definition": {"operation": {"kind": "fillet", "value": {"sets": [
                {"kind": "edges", "section": {"size": size}}]}}}})
        };
        let at = |fraction: f64| json!({"kind": "parameter", "value": {"fraction": lit(fraction)}});
        let read = fillet(json!({"kind": "variable", "value": {"points": [
            {"at": at(0.0), "value": lit(3.0)}, {"at": at(1.0), "value": lit(1.0)}],
            "law": {"kind": "linear"}}}));
        assert!(super::restates_note(note, &read));
        let partial = "isPartial is not supported yet; kept the final STEP geometry; subject: F";
        assert!(!super::restates_note(partial, &read));
        for size in [
            json!({"kind": "radius", "value": lit(3.0)}),
            json!({"kind": "variable", "value": {"points": []}}),
        ] {
            assert!(!super::restates_note(note, &fillet(size)));
        }
        let mut unread = read.clone();
        unread["unstated"] = json!("members");
        assert!(!super::restates_note(note, &unread));
        let unresolved = json!({"definition": {"operation": {"kind": "unresolved"}}});
        assert!(!super::restates_note(note, &unresolved));
    }

    #[test]
    fn incomplete_direction_keeps_named_refusal() {
        use super::stated_direction;
        let mut first = constructed_run(
            built(
                "axis",
                json!({"origin": xyz([0.0; 3]),
            "direction": xyz([0.0, 1.0, 0.0])}),
            ),
            "parallel",
        );
        first["direction"]["after"] = json!([{"kind": "reverse"}]);
        assert!(stated_direction(&first["direction"]).is_none());
        first["direction"]["after"] = json!([]);
        first["direction"]["inputs"][0]["reference"] = witnessed(vec![]);
        let reason = project(json!({"kind": "linear", "value": {"first": first}})).unwrap_err();
        assert!(
            reason.contains("it states no resolved direction"),
            "{reason}"
        );
    }

    #[test]
    fn a_two_direction_linear_pattern_becomes_a_linear_row_over_its_seed_feature() {
        let layout = json!({"kind": "linear", "value": {
            "first": linear_run([1.0, 0.0, 0.0], pitch(3.0, 20.0)),
            "second": linear_run([0.0, 1.0, 0.0], pitch(2.0, 15.0))}});
        let (rows, _) = history(pattern(of_features(&[1]), layout));
        let row = rows.last().unwrap();
        assert_eq!(row["dependencies"], json!([feature_id(1)]));
        let value = &row["definition"]["value"]["value"];
        assert_eq!(
            value["seeds"],
            json!([{"kind": "feature", "value": feature_id(1)}])
        );
        assert_eq!(value["pattern"]["kind"], "linear");
        assert_eq!(value["pattern"]["count"], 3);
        assert_eq!(value["pattern"]["spacing"], 20.0);
        assert_eq!(value["pattern"]["direction"], xyz([1.0, 0.0, 0.0]));
        assert_eq!(value["pattern"]["second"]["count"], 2);
        assert_eq!(value["pattern"]["second"]["spacing"], 15.0);
    }

    #[test]
    fn spans_and_listed_spacings_become_pitches_and_offsets() {
        let span = json!({"kind": "span", "value": {"count": whole(5.0), "span": lit(40.0)}});
        let layout =
            json!({"kind": "linear", "value": {"first": linear_run([0.0, 0.0, 1.0], span)}});
        let value = project(layout).unwrap();
        assert_eq!(value["pattern"]["count"], 5);
        assert_eq!(value["pattern"]["spacing"], 10.0);
        let pitch_span =
            json!({"kind": "pitch_span", "value": {"pitch": lit(5.0), "span": lit(20.0)}});
        let layout =
            json!({"kind": "linear", "value": {"first": linear_run([1.0, 0.0, 0.0], pitch_span)}});
        assert_eq!(project(layout).unwrap()["pattern"]["count"], 5);
        let list = json!({"kind": "list", "value": [lit(4.0), lit(4.0), lit(6.0)]});
        let layout =
            json!({"kind": "linear", "value": {"first": linear_run([1.0, 0.0, 0.0], list)}});
        let value = project(layout).unwrap();
        assert_eq!(value["pattern"]["kind"], "linear_offsets");
        assert_eq!(value["pattern"]["offsets"], json!([0.0, 4.0, 8.0, 14.0]));
        let bad = json!({"kind": "pitch_span", "value": {"pitch": lit(6.0), "span": lit(20.0)}});
        let layout =
            json!({"kind": "linear", "value": {"first": linear_run([1.0, 0.0, 0.0], bad)}});
        assert!(project(layout)
            .unwrap_err()
            .contains("whole number of spacings"));
    }

    #[test]
    fn a_symmetric_total_run_is_center_aligned_and_other_sides_are_refused() {
        let mut first = linear_run([1.0, 0.0, 0.0], pitch(5.0, 10.0));
        first["run"]["sides"] = json!({"kind": "symmetric", "value": {"count": "total"}});
        let layout = json!({"kind": "linear", "value": {"first": first}});
        assert_eq!(project(layout).unwrap()["pattern"]["symmetric"], true);
        for (sides, reason) in [
            (
                json!({"kind": "symmetric", "value": {"count": "per_side"}}),
                "symmetric",
            ),
            (json!({"kind": "against"}), "against"),
            (
                json!({"kind": "reverse", "value": pitch(2.0, 1.0)}),
                "second arm",
            ),
        ] {
            let mut first = linear_run([1.0, 0.0, 0.0], pitch(5.0, 10.0));
            first["run"]["sides"] = sides;
            let layout = json!({"kind": "linear", "value": {"first": first}});
            assert!(project(layout).unwrap_err().contains(reason));
        }
    }

    #[test]
    fn circular_runs_state_their_angles_or_a_full_turn() {
        let axis =
            construction(json!({"origin": xyz([0.0; 3]), "direction": xyz([0.0, 0.0, 1.0])}));
        let circular = |spacing: Value| json!({"kind": "circular", "value": {"axis": axis, "angular": run(spacing)}});
        let value = project(circular(pitch(4.0, 1.5))).unwrap();
        assert_eq!(value["pattern"]["kind"], "circular_angles");
        assert_eq!(value["pattern"]["angles"], json!([0.0, 1.5, 3.0, 4.5]));
        assert_eq!(value["pattern"]["axis_dir"], xyz([0.0, 0.0, 1.0]));
        let span = json!({"kind": "span", "value": {"count": whole(3.0), "span": lit(1.0)}});
        let value = project(circular(span)).unwrap();
        assert_eq!(value["pattern"]["angles"], json!([0.0, 0.5, 1.0]));
        // Over a whole turn the last instance does not repeat the first.
        let turn = std::f64::consts::TAU;
        let span = json!({"kind": "span", "value": {"count": whole(4.0), "span": lit(turn)}});
        let value = project(circular(span)).unwrap();
        assert_eq!(value["pattern"]["kind"], "circular");
        assert_eq!(value["pattern"]["count"], 4);
        assert_eq!(value["pattern"]["angle"], turn);
        // A turn the other way keeps its direction, and both ends of its span.
        let span = json!({"kind": "span", "value": {"count": whole(3.0), "span": lit(-1.0)}});
        let value = project(circular(span)).unwrap();
        assert_eq!(value["pattern"]["angles"], json!([0.0, -0.5, -1.0]));
        let fit = json!({"kind": "fit", "value": {"count": whole(6.0)}});
        let value = project(circular(fit)).unwrap();
        assert_eq!(value["pattern"]["kind"], "circular");
        assert_eq!(value["pattern"]["count"], 6);
        assert_eq!(value["pattern"]["angle"], std::f64::consts::TAU);
        let mut radial = circular(pitch(4.0, 1.5));
        radial["value"]["radial"] = run(pitch(2.0, 5.0));
        assert!(project(radial).unwrap_err().contains("radial"));
        let mut fixed = circular(pitch(4.0, 1.5));
        fixed["value"]["orientation"] = json!({"kind": "fixed"});
        assert!(project(fixed).unwrap_err().contains("orientation"));
    }

    #[test]
    fn a_mirrored_copy_keeps_its_plane_and_follows_its_source() {
        // The plane names the datum it came from and states where it lies.
        let mut plane = construction(
            json!({"origin": xyz([0.0; 3]), "normal": xyz([0.0, 0.0, 1.0]), "x_axis": xyz([1.0, 0.0, 0.0])}),
        );
        plane["inputs"] = json!([{"reference": {"kind": "picks", "value": picks(&[1])}}]);
        let layout = json!({"kind": "mirror", "value": {"plane": plane}});
        let value = project(layout.clone()).unwrap();
        assert_eq!(value["seeds"][0]["value"], feature_id(1));
        assert_eq!(value["pattern"]["plane_normal"], xyz([0.0, 0.0, 1.0]));
        // Feature 2 is the pattern itself: a seed that is not before it is refused.
        assert!(project_seeds(of_features(&[2]), layout)
            .unwrap_err()
            .contains("is not available before this feature"));
    }

    #[test]
    fn a_mirror_states_its_plane_and_a_composite_keeps_its_stages() {
        let plane = construction(
            json!({"origin": xyz([1.0, 2.0, 3.0]), "normal": xyz([1.0, 0.0, 0.0]), "x_axis": xyz([0.0, 1.0, 0.0])}),
        );
        let layout = json!({"kind": "mirror", "value": {"plane": plane}});
        let value = project(layout).unwrap();
        assert_eq!(
            value["pattern"],
            json!({"kind": "mirror", "plane_origin": xyz([1.0, 2.0, 3.0]), "plane_normal": xyz([1.0, 0.0, 0.0])})
        );
        let stages = json!({"kind": "composite", "value": [
            {"kind": "linear", "value": {"first": linear_run([1.0, 0.0, 0.0], pitch(2.0, 5.0))}},
            {"kind": "mirror", "value": {"plane": plane}},
            {"kind": "scale", "value": {"center": {"kind": "centroid"}}}]});
        let value = project(stages).unwrap();
        let kinds: Vec<&str> = value["pattern"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| stage["pattern"]["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["linear", "mirror", "scale"]);
    }

    #[test]
    fn a_path_pattern_names_its_whole_sketch() {
        let path = json!({"at": {"kind": "input"}, "picks": {"kind": "named",
            "value": [{"target": {"kind": "sketch", "value": sketch_id(2)}}]}});
        let layout = json!({"kind": "path", "value": {"path": path, "run": run(pitch(4.0, 12.0))}});
        let value = project(layout).unwrap();
        assert_eq!(
            value["pattern"],
            json!({"kind": "curve_driven", "path": {"kind": "sketch", "value": sketch_id(2)},
                "spacing": 12.0, "count": 4})
        );
        let follow = json!({"kind": "path", "value": {"path": path, "run": run(pitch(4.0, 12.0)),
            "orientation": {"kind": "follow"}}});
        assert!(project(follow).unwrap_err().contains("turn with the path"));
    }

    fn entity_picks(entities: &[&str]) -> Value {
        let picks: Vec<Value> = entities
            .iter()
            .map(|id| json!({"target": {"kind": "sketch_entity", "value": id}}))
            .collect();
        json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}})
    }

    fn at_points(points: Value, reference: Value) -> Value {
        json!({"kind": "points", "value": {"points": points, "reference": reference}})
    }

    fn reference_at(position: [f64; 3]) -> Value {
        let mut reference = construction(xyz(position));
        reference["kind"] = json!("point");
        reference
    }

    #[test]
    fn a_point_pattern_names_its_picks_and_the_seeds_reference() {
        let picked = [
            "test:design:sketch-entity#20",
            "test:design:sketch-entity#21",
        ];
        let layout = at_points(entity_picks(&picked), reference_at([1.0, 2.0, 3.0]));
        assert_eq!(
            project(layout).unwrap()["pattern"],
            json!({"kind": "points", "profile_filter": "all", "reference": xyz([1.0, 2.0, 3.0]),
                "profile": {"kind": "sketch_entities",
                    "value": {"sketch": sketch_id(2), "entities": picked}}})
        );
        let whole = json!({"at": {"kind": "input"}, "picks": {"kind": "named",
            "value": [{"target": {"kind": "sketch", "value": sketch_id(2)}}]}});
        let pattern = project(at_points(whole, reference_at([0.0; 3]))).unwrap()["pattern"].clone();
        assert_eq!(
            pattern["profile"],
            json!({"kind": "sketch", "value": sketch_id(2)})
        );
        assert_eq!(pattern["profile_filter"], "points");
    }

    #[test]
    fn a_point_pattern_without_its_operands_is_refused_by_name() {
        let picked = || entity_picks(&["test:design:sketch-entity#20"]);
        let mut unplaced = reference_at([0.0; 3]);
        unplaced.as_object_mut().unwrap().remove("resolved");
        let mut unstated = at_points(picked(), Value::Null);
        unstated["value"]
            .as_object_mut()
            .unwrap()
            .remove("reference");
        for (layout, reason) in [
            (unstated, "does not state which point of the seed"),
            (
                at_points(picked(), json!({"kind": "centroid"})),
                "the seed's centroid",
            ),
            (at_points(picked(), unplaced), "has no stated position"),
            (
                at_points(
                    json!({"at": {"kind": "input"}, "picks": {"kind": "named",
                        "value": [{"target": {"kind": "feature_result", "value": feature_id(1)}}]}}),
                    reference_at([0.0; 3]),
                ),
                "is not a resolved sketch point",
            ),
            (
                at_points(
                    json!({"at": {"kind": "input"}, "picks": {"kind": "unread"}}),
                    reference_at([0.0; 3]),
                ),
                "not a named pick",
            ),
            (
                at_points(
                    entity_picks(&[
                        "test:design:sketch-entity#10",
                        "test:design:sketch-entity#20",
                    ]),
                    reference_at([0.0; 3]),
                ),
                "several sketches",
            ),
        ] {
            let refused = project(layout).unwrap_err();
            assert!(refused.contains(reason), "{reason}: {refused}");
        }
    }

    #[test]
    fn a_point_pattern_that_skips_instances_is_refused_by_name() {
        let layout = at_points(
            entity_picks(&["test:design:sketch-entity#20"]),
            reference_at([1.0, 2.0, 3.0]),
        );
        let mut skipping = pattern(of_features(&[1]), layout);
        let mut unread = skipping.clone();
        skipping["value"]["instances"] =
            json!({"kind": "implicit", "value": [{"index": [1], "change": {"kind": "skipped"}}]});
        let detail = history(skipping).1;
        assert!(
            detail
                .as_str()
                .unwrap()
                .contains("skips some of its picked points"),
            "{detail}"
        );
        unread["value"]["native_options"] = json!({"sldprt:skipped_instances":
            {"kind": "integer", "value": {"kind": "literal", "value": 2}}});
        let detail = history(unread).1;
        assert!(
            detail
                .as_str()
                .unwrap()
                .contains("instances that were not read"),
            "{detail}"
        );
    }

    #[test]
    fn skipped_instances_and_unprojected_layouts_reach_the_mapper_by_name() {
        let layout = json!({"kind": "linear", "value": {
            "first": linear_run([1.0, 0.0, 0.0], pitch(3.0, 20.0))}});
        let mut operation = pattern(of_features(&[1]), layout);
        operation["value"]["instances"] =
            json!({"kind": "implicit", "value": [{"index": [1], "change": {"kind": "skipped"}}]});
        let (rows, _) = history(operation);
        let omitted =
            &rows.last().unwrap()["definition"]["value"]["value"]["pattern"]["omitted_instances"];
        assert_eq!(omitted.as_array().unwrap().len(), 1);
        assert_eq!(
            project(json!({"kind": "scale", "value": {"center": {"kind": "centroid"}}})).unwrap()
                ["pattern"]["kind"],
            "scale"
        );
    }

    #[test]
    fn seeds_the_mapper_cannot_repeat_are_stated_for_it_to_refuse() {
        let layout = json!({"kind": "linear", "value": {
            "first": linear_run([1.0, 0.0, 0.0], pitch(3.0, 20.0))}});
        let bodies =
            json!({"kind": "bodies", "bodies": {"at":{"kind":"input"},"picks":{"kind":"unread"}}});
        let value = project_seeds(bodies, layout.clone()).unwrap();
        assert_eq!(value["seeds"][0]["value"], json!({"kind": "unresolved"}));
        let adjust = json!({"kind": "features", "features": picks(&[1]),
            "method": {"kind": "adjust", "value": {}}});
        assert_eq!(
            project_seeds(adjust, layout.clone()).unwrap()["compute"],
            "adjust"
        );
        let identical = json!({"kind": "features", "features": picks(&[1]),
            "method": {"kind": "identical"}});
        assert!(project_seeds(identical, layout.clone()).is_ok());
        let ahead = json!({"kind": "features", "features": picks(&[2])});
        assert!(project_seeds(ahead, layout.clone())
            .unwrap_err()
            .contains("not available"));
        let unknown = json!({"kind": "features", "features": picks(&[9])});
        assert!(project_seeds(unknown, layout)
            .unwrap_err()
            .contains("not part of the history"));
    }

    #[test]
    fn a_seed_may_carry_its_own_native_name_but_not_a_domain_or_context() {
        let layout = json!({"kind": "linear", "value": {
            "first": linear_run([1.0, 0.0, 0.0], pitch(3.0, 20.0))}});
        let seed = |extra: Value| {
            let mut pick = json!({"target": {"kind": "feature_result", "value": feature_id(1)}});
            pick.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            json!({"kind": "features", "features":
                {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [pick]}}})
        };
        let named =
            json!({"native": {"codec": "test", "value": {"kind": "integers", "value": [4]}}});
        let value = project_seeds(seed(named), layout.clone()).unwrap();
        assert_eq!(value["seeds"][0]["kind"], "feature");
        let why = project_seeds(
            seed(json!({"domain": {"kind": "fragment", "value": {"index": 0, "count": 2}}})),
            layout,
        )
        .unwrap_err();
        assert!(why.contains("whole feature results"), "{why}");
    }

    #[test]
    fn the_sources_record_name_for_a_pattern_has_no_design_effect() {
        let native = json!({"codec": "test", "value": {"kind": "integers", "value": [325]}});
        assert!(super::refuse_stated(&json!({"native": native}), super::KEYS, &[]).is_ok());
        assert!(super::refuse_stated(&json!({"twist": true}), super::KEYS, &[]).is_err());
    }
}

#[cfg(test)]
mod result_seed_tests {
    use super::*;

    fn design() -> Value {
        json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]})
    }

    fn plan(design: &Value) -> Plan<'_> {
        let mut plan = Plan::new(design).unwrap();
        plan.positions.insert("maker".into(), 0);
        plan.positions.insert("pattern".into(), 1);
        plan.target_producers
            .insert("maker".into(), vec!["body".into()]);
        plan.input_topologies = vec![json!({"id":"state","input_of":"pattern","bodies":["body"]})];
        plan
    }

    fn operand() -> Value {
        json!({"kind":"bodies","join":true,"bodies":{"at":{"kind":"input"},"picks":{"kind":"named",
            "value":[{"target":{"kind":"feature_result","value":"maker"}}]}}})
    }

    #[test]
    fn a_feature_result_seed_is_the_one_body_that_feature_made() {
        let design = design();
        let mut plan = plan(&design);
        let (rows, dependencies) = seeds(Some(&operand()), "pattern", &plan).unwrap();
        assert_eq!(
            rows,
            json!([{"kind":"bodies","value":{"kind":"historical",
                "value":{"state":"state","bodies":["body"]}}}])
        );
        assert_eq!(dependencies, vec!["maker"]);
        plan.target_producers
            .insert("maker".into(), vec!["body".into(), "other".into()]);
        assert_eq!(
            seeds(Some(&operand()), "pattern", &plan).unwrap_err(),
            "its seed body is named by a feature that made 2 bodies; exactly one is supported"
        );
        plan.target_producers
            .insert("maker".into(), vec!["gone".into()]);
        assert!(seeds(Some(&operand()), "pattern", &plan)
            .unwrap_err()
            .contains("no longer exists"));
    }

    #[test]
    fn joined_copies_need_a_result_that_holds_each_apart() {
        let design = design();
        let mut plan = plan(&design);
        let layout = json!({"kind":"linear","count":3,"spacing":30.0});
        let check = |plan: &Plan| copies_stay_apart(&["maker"], &layout, "pattern", plan);
        assert!(check(&plan).unwrap_err().contains("stores no result"));
        let solids = |after| super::super::states::Solids {
            before: [("body".to_owned(), 1)].into(),
            after,
        };
        plan.seed_solids.insert("pattern".into(), solids(3));
        assert_eq!(check(&plan), Ok(()));
        plan.seed_solids.insert("pattern".into(), solids(1));
        assert!(check(&plan).unwrap_err().contains("separate solid"));
    }
}

#[cfg(test)]
mod resolved_body_tests {
    use super::*;

    #[test]
    fn body_seeds_keep_resolved_bodies() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let operand = json!({"kind":"bodies","bodies":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":"test:design:feature#1"},
                "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}}});
        let (rows, dependencies) = seeds(Some(&operand), "consumer", &plan).unwrap();
        assert_eq!(rows[0]["value"]["value"], json!(["test:model:body#1"]));
        assert!(dependencies.is_empty());
    }
}

#[cfg(test)]
mod seed_regressions {
    use super::*;

    #[test]
    fn unread_body_seeds_reach_the_mappers_specific_refusal() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let selection =
            json!({"kind":"bodies","bodies":{"at":{"kind":"input"},"picks":{"kind":"unread"}}});
        let (rows, dependencies) = seeds(Some(&selection), "consumer", &plan).unwrap();
        assert_eq!(
            rows,
            json!([{"kind":"bodies","value":{"kind":"unresolved"}}])
        );
        assert!(dependencies.is_empty());
    }
}

#[cfg(test)]
mod generated_seed_tests {
    use super::*;

    #[test]
    fn generated_body_seeds_keep_the_producer_state_and_dependency() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.positions.insert("test:design:feature#maker".into(), 0);
        plan.positions.insert("pattern".into(), 1);
        let mut selection = json!({"at":{"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":"test:design:feature#maker"}}},
            "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":"test:design:feature#maker"},
                "resolved":[{"kind":"body","value":"test:geometry:body#cube"}]}]}});
        let operand = json!({"kind":"bodies","bodies":selection});
        let (rows, dependencies) = seeds(Some(&operand), "pattern", &plan).unwrap();
        assert_eq!(
            rows,
            json!([{"kind":"bodies","value":{"kind":"generated","value":{
            "bodies":[{"feature":"test:design:feature#maker","local_id":"test:geometry:body#cube"}]}}}])
        );
        assert_eq!(dependencies, vec!["test:design:feature#maker"]);
        selection["picks"]["value"][0]["target"] = json!({"kind":"entity","value":{
            "kind":"generated","value":{"kind":"body","feature":"test:design:feature#maker","index":0}
        }});
        assert_eq!(
            generated_seeds(&selection, "pattern", &plan, false)
                .unwrap()
                .0,
            rows[0]["value"]
        );
        selection["picks"]["value"][0]["target"] =
            json!({"kind":"feature_result","value":"test:design:feature#maker"});
        plan.positions.insert("test:design:feature#maker".into(), 2);
        assert_eq!(
            generated_seeds(&selection, "pattern", &plan, false).unwrap_err(),
            "its seed test:design:feature#maker is not available before this feature"
        );
        plan.positions.insert("test:design:feature#maker".into(), 0);
        selection["picks"]["value"][0]["target"]["value"] = json!("test:design:feature#other");
        assert_eq!(
            generated_seeds(&selection, "pattern", &plan, false).unwrap_err(),
            "its generated body does not name its anchored producer"
        );
    }
}

#[cfg(test)]
mod native_reason_tests {
    use super::*;

    #[test]
    fn a_native_body_seed_binds_by_its_input_state_identity() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
            "bodies":["test:model:body#1"]})];
        let mut value = json!({"kind":"bodies","bodies":{"at":{"kind":"input"},"picks":{
            "kind":"named","value":[{"target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
            "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}}});
        let (rows, _) = seeds(Some(&value), "consumer", &plan).unwrap();
        assert_eq!(
            rows,
            json!([{"kind":"bodies","value":{"kind":"historical",
                "value":{"state":"input","bodies":["test:model:body#1"]}}}])
        );
        // Beside another body the state proves nothing about names: the id itself does.
        plan.input_topologies[0]["bodies"] = json!(["test:model:body#0", "test:model:body#1"]);
        let (rows, _) = seeds(Some(&value), "consumer", &plan).unwrap();
        assert_eq!(
            rows,
            json!([{"kind":"bodies","value":{"kind":"bodies","value":["test:model:body#1"]}}])
        );
        value["bodies"]["picks"]["value"][0]["resolved"][0]["value"] = json!("test:model:body#2");
        assert!(seeds(Some(&value), "consumer", &plan)
            .unwrap_err()
            .contains("names a body that this step's input does not hold"));
    }

    /// A mirror across a flat face, stated as cadmpeg does for Fusion: a native pick, the face
    /// it resolves to, and one point and the normal of that face.
    fn mirror_across(face: &str, witness: Value) -> Value {
        json!({"plane": {"inputs": [{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": {"at": {"kind": "input"}, "picks": {
                "kind": "named", "value": [{"target": {"kind": "native", "value": {}},
                    "native": {"codec": "f3d", "value": {"kind": "integers", "value": [3]}},
                    "witness": witness,
                    "resolved": [{"kind": "face", "value": face}]}]}}}}],
            "after": [], "resolved_in": {}}})
    }

    fn plan_with_faces() -> Plan<'static> {
        let design = Box::leak(Box::new(
            json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}),
        ));
        let mut plan = Plan::new(design).unwrap();
        plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
            "bodies":["test:model:body#1"], "faces":["flat", "round"], "edges":[],
            "face_geometry":[
                {"face":"flat","reversed":false,"surface":{"kind":"plane",
                    "origin":xyz([4.0,2.0,0.0]),"normal":xyz([0.0,-1.0,0.0]),
                    "u_axis":xyz([1.0,0.0,0.0])}},
                {"face":"round","reversed":false,"surface":{"kind":"cylinder",
                    "origin":xyz([0.0,0.0,0.0]),"axis":xyz([0.0,0.0,1.0]),
                    "ref_direction":xyz([1.0,0.0,0.0]),"radius":3.0}}]})];
        plan
    }

    #[test]
    fn a_mirror_takes_the_plane_of_the_face_its_input_holds() {
        let plan = plan_with_faces();
        let witness = json!({"point":xyz([9.0,2.0,7.0]),"direction":xyz([0.0,1.0,0.0]),
            "curves":[]});
        let layout = mirror_across("flat", witness);
        assert!(mirrors_across_a_pick(
            &json!({"kind":"pattern","value":{"layout":{"kind":"mirror","value":layout}}})
        ));
        assert_eq!(
            mirror(&layout, "consumer", &plan).unwrap(),
            json!({"kind":"mirror","plane_origin":xyz([4.0,2.0,0.0]),
                "plane_normal":xyz([0.0,-1.0,0.0])})
        );
    }

    #[test]
    fn a_mirror_face_that_proves_no_plane_is_refused() {
        let plan = plan_with_faces();
        let on = |point: [f64; 3], direction: [f64; 3]| json!({"point":xyz(point),"direction":xyz(direction),"curves":[]});
        let flat = on([9.0, 2.0, 7.0], [0.0, 1.0, 0.0]);
        for (layout, reason) in [
            // The witness lies off the resolved face, or the input holds no such face.
            (
                mirror_across("flat", on([9.0, 3.0, 7.0], [0.0, 1.0, 0.0])),
                "where the source says",
            ),
            (
                mirror_across("gone", json!({"curves":[]})),
                "where the source says",
            ),
            (
                mirror_across("round", on([0.0; 3], [0.0, 0.0, 1.0])),
                "not flat",
            ),
            (
                mirror_across("flat", Value::Null),
                "no resolved mirror plane",
            ),
        ] {
            let why = mirror(&layout, "consumer", &plan).unwrap_err();
            assert!(why.contains(reason), "{why}");
        }
        // An offset from the face is another plane.
        let mut moved = mirror_across("flat", flat.clone());
        moved["plane"]["after"] = json!([{"kind":"offset"}]);
        assert!(mirror(&moved, "consumer", &plan)
            .unwrap_err()
            .contains("no resolved mirror plane"));
        // Without the state before the mirror there is no face to read.
        assert!(mirror(&mirror_across("flat", flat), "other", &plan)
            .unwrap_err()
            .contains("no resolved mirror plane"));
    }

    #[test]
    fn native_spacing_still_stops() {
        let design = json!({});
        let binder = Binder::new(&design);
        for label in ["synthetic_spacing", "bad/label"] {
            let value = json!({"spacing":{"kind":"native","value":label}});
            let reason = run(&value, &binder, "linear").err().unwrap();
            assert_eq!(
                reason,
                super::super::json::kind_reason("its spacing is not established", Some(label))
            );
        }
    }
}

#[cfg(test)]
mod reversed_tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    const PATTERN: &str = "onshape:model:feature#2";

    fn native(name: &str) -> Value {
        json!({"codec": "onshape", "value": {"kind": "text", "value": name}})
    }

    /// A construction as the Onshape reader writes it: one pick by the source's id, the
    /// opposite flag, and the direction or axis it stores.
    fn picked(name: &str, reversed: bool, resolved: Value) -> Value {
        json!({"inputs": [{"reference": {"kind": "picks", "value": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [
                {"target": {"kind": "native", "value": {}}, "native": native(name)}]}}},
            "reversed": reversed}],
            "after": [], "resolved": resolved, "resolved_in": {}})
    }

    fn lit(value: f64) -> Value {
        json!({"kind": "literal", "value": value})
    }

    fn pitch(count: u32, pitch: f64) -> Value {
        json!({"spacing": {"kind": "pitch", "value": {
            "count": {"kind": "literal", "value": count}, "pitch": lit(pitch)}},
            "sides": {"kind": "one"}, "increments": []})
    }

    fn along(name: &str, reversed: bool, stored: [f64; 3]) -> Value {
        json!({"direction": picked(name, reversed, xyz(stored)), "run": pitch(3, 12.0)})
    }

    /// A pattern after a body with an edge along +x, an edge along +y, an arc, and a round
    /// face about +z.
    fn project(kind: &str, value: Value) -> Result<Value, String> {
        let design = json!({
            "scopes": [{"definition": "part", "roots": ["root"]}],
            "containers": [{"kind": "ordered", "value":
                {"id": "root", "kind": "timeline", "members": []}}]});
        let mut plan = Plan::new(&design).unwrap();
        let line = |edge: &str, direction: [f64; 3]| {
            json!({"edge": edge, "curve_kind": "line",
            "carrier": {"curve": {"kind": "line", "origin": xyz([0.0; 3]),
                "direction": xyz(direction)}, "range": [0.0, 40.0]}})
        };
        let entity = |kind: &str, id: &str, name: &str| json!({"entity": {"kind": kind, "value": id}, "native": native(name)});
        plan.input_topologies = vec![json!({"id": "before", "input_of": PATTERN,
            "bodies": ["block"], "edges": ["x", "y", "arc"], "faces": ["round"],
            "edge_geometry": [line("x", [1.0, 0.0, 0.0]), line("y", [0.0, 1.0, 0.0]),
                {"edge": "arc", "curve_kind": "circle", "carrier": {"curve": {"kind": "circle"}}}],
            "face_geometry": [{"face": "round", "reversed": true, "surface": {
                "kind": "cylinder", "origin": xyz([5.0, 5.0, 0.0]),
                "axis": xyz([0.0, 0.0, 1.0]), "radius": 2.0}}],
            "entity_names": [entity("edge", "x", "X"), entity("edge", "y", "Y"),
                entity("edge", "arc", "ARC"), entity("face", "round", "ROUND")]})];
        let design = json!({});
        let binder = Binder::new(&design);
        match kind {
            "linear" => linear(&value, Vec::new(), PATTERN, &plan, &binder),
            _ => circular(&value, PATTERN, &plan, &binder),
        }
    }

    #[test]
    fn a_reversed_run_goes_against_the_picked_edge_whichever_way_the_reader_stores() {
        // The file picks the +x edge and says opposite, so the copies go to -x.
        for stored in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]] {
            let row = project("linear", json!({"first": along("X", true, stored)})).unwrap();
            assert_eq!(vector(&row["direction"]), Some([-1.0, 0.0, 0.0]));
            assert_eq!((&row["count"], &row["spacing"]), (&json!(3), &json!(12.0)));
        }
    }

    #[test]
    fn each_of_two_runs_turns_on_its_own() {
        let layout = json!({"first": along("X", false, [1.0, 0.0, 0.0]),
            "second": along("Y", true, [0.0, 1.0, 0.0])});
        let row = project("linear", layout).unwrap();
        assert_eq!(vector(&row["direction"]), Some([1.0, 0.0, 0.0]));
        assert_eq!(vector(&row["second"]["direction"]), Some([0.0, -1.0, 0.0]));
    }

    #[test]
    fn a_reversed_axis_turns_the_other_way_round() {
        let axis = |name: &str| {
            let axis = json!({"origin": xyz([5.0, 5.0, 0.0]), "direction": xyz([0.0, 0.0, 1.0])});
            picked(name, true, axis)
        };
        let layout = json!({"axis": axis("ROUND"), "angular": pitch(3, 0.5)});
        let row = project("circular", layout).unwrap();
        assert_eq!(vector(&row["axis_dir"]), Some([0.0, 0.0, -1.0]));
        assert_eq!(row["angles"], json!([0.0, 0.5, 1.0]));
        // Copies around a whole turn need no direction.
        let whole = json!({"axis": axis("GONE"), "angular": {"spacing": {"kind": "fit",
            "value": {"count": {"kind": "literal", "value": 6}}}, "increments": []}});
        assert_eq!(project("circular", whole).unwrap()["count"], 6);
    }

    #[test]
    fn a_reversed_run_without_proof_of_its_direction_is_refused() {
        for name in ["GONE", "ARC"] {
            let why = project(
                "linear",
                json!({"first": along(name, true, [1.0, 0.0, 0.0])}),
            );
            assert!(why
                .unwrap_err()
                .contains("not stored in the shape before it"));
        }
        let skew = project(
            "linear",
            json!({"first": along("X", true, [0.0, 1.0, 0.0])}),
        );
        assert!(skew.unwrap_err().contains("not along what is picked"));
        // A run that is not reversed needs no proof.
        assert!(project(
            "linear",
            json!({"first": along("GONE", false, [1.0, 0.0, 0.0])})
        )
        .is_ok());
    }

    #[test]
    fn a_reversed_run_from_a_default_plane_goes_against_its_normal() {
        let principal = |entity: &str, stored: [f64; 3]| {
            let mut run = along("GONE", true, stored);
            run["direction"]["inputs"][0]["reference"]["value"]["picks"]["value"] =
                json!([{"target": {"kind": "principal", "value": {"entity": entity}}}]);
            run
        };
        for (name, entity, normal) in [
            ("JEC", "yz_plane", [1.0, 0.0, 0.0]),
            ("JCC", "xz_plane", [0.0, -1.0, 0.0]),
            ("JDC", "xy_plane", [0.0, 0.0, 1.0]),
        ] {
            let back = normal.map(|c: f64| -c);
            // Whichever way the reader stores it, the copies go against the normal.
            for stored in [normal, back] {
                for run in [along(name, true, stored), principal(entity, stored)] {
                    let row = project("linear", json!({"first": run})).unwrap();
                    assert_eq!(vector(&row["direction"]), Some(back));
                }
            }
        }
        // A stored direction off the plane's normal proves nothing.
        let skew = project(
            "linear",
            json!({"first": along("JEC", true, [0.0, 1.0, 0.0])}),
        );
        assert!(skew.unwrap_err().contains("not along what is picked"));
    }

    #[test]
    fn only_a_reversed_onshape_pattern_reads_the_shape_before_it() {
        let pattern = |reversed: bool| {
            json!({"kind": "pattern", "value": {"layout": {
            "kind": "linear", "value": {"first": along("X", reversed, [1.0, 0.0, 0.0])}}}})
        };
        assert!(reverses_a_pick(&pattern(true), PATTERN));
        assert!(!reverses_a_pick(&pattern(false), PATTERN));
        assert!(!reverses_a_pick(&pattern(true), "test:design:feature#2"));
    }
}
