//! Patterns of features or named bodies, as SolidCraft patterns.
//!
//! A linear pattern (in one or two directions) maps to a rectangular one. A circular pattern
//! uses the same total span and instance count: partial spans include both ends, while a
//! full turn spaces the instances around the circle without repeating the original.
//!
//! SolidCraft has no layout for picked points, so a point pattern becomes one two-instance
//! pattern per point. Each runs along a construction line of the points' own sketch, from the
//! seed's reference to the point, as far as a driven dimension measures the line, so moving a
//! point in the sketch moves its instance.

use std::f64::consts::TAU;

use serde_json::{json, Value};

use super::sketch::{cross, dot, number, unit, v3, Shape, V3};
use super::{name, Context};

/// How far from a full turn (radians) a circular pattern may be and still be one.
const FULL_TURN: f64 = 1e-9;

/// Bound the work a pattern asks SolidCraft to replay.
const MAX_INSTANCES: u64 = 10_000;
/// Bound feature/body seed lists, including blends expanded after replay.
pub(super) const MAX_SEEDS: usize = 10_000;
/// The most picked points a pattern may have: each one becomes a timeline feature.
const MAX_POINTS: usize = 256;
/// How far apart (mm) two places may be and still be one.
const SAME_PLACE: f64 = 1e-6;

/// A one-slot rectangular pattern makes no copies, regardless of compute mode.
pub(super) fn adjust_is_identity(definition: &Value) -> bool {
    definition.get("pattern").is_some_and(|pattern| {
        pattern.get("kind").and_then(Value::as_str) == Some("linear")
            && pattern.get("count").and_then(Value::as_u64) == Some(1)
            && pattern
                .get("second")
                .filter(|v| !v.is_null())
                .is_none_or(|second| second.get("count").and_then(Value::as_u64) == Some(1))
    })
}

/// Maps a pattern feature whose operation is `definition`.
pub(crate) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &mut Vec<Value>,
) -> Result<Value, String> {
    let unresolved =
        definition.pointer("/pattern/kind").and_then(Value::as_str) == Some("unresolved");
    let seeds = definition
        .get("seeds")
        .and_then(Value::as_array)
        .filter(|seeds| !seeds.is_empty())
        .ok_or(if unresolved {
            "cadmpeg does not decode what it repeats or how yet"
        } else {
            "it patterns nothing: cadmpeg supplied no seed features or bodies; resolving the pattern operands is not supported yet"
        })?;
    if seeds.len() > MAX_SEEDS {
        return Err("patterns with more than 10000 seeds are not supported yet".to_owned());
    }
    let mut features = Vec::with_capacity(seeds.len());
    let mut bodies = Vec::new();
    for seed in seeds {
        match seed.get("kind").and_then(Value::as_str) {
            Some("feature") => {
                let id = seed
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or("its seed is malformed")?;
                let name = ctx
                    .feature_names
                    .get(id)
                    .ok_or("it patterns a feature that did not map")?;
                if ctx.hollow_coils.contains(id) {
                    return Err("patterns of a coil of hollow section are not supported yet: SolidCraft builds it from two features, and copies of the second one would not cut the copies of the first".to_owned());
                }
                if let Some(group) = ctx.pattern_features.get(id) {
                    if splits_a_new_body(group, preceding) {
                        return Err("patterns of a two-sided extrude that makes a new body, or of a new body from several sketches, are not supported yet: the later sweeps would join the original body".to_owned());
                    }
                    features.extend(group.iter().cloned());
                } else {
                    features.push(name.clone());
                }
                if features.len() > MAX_SEEDS {
                    return Err("patterns with more than 10000 seeds are not supported yet".to_owned());
                }
            }
            Some("bodies") => {
                bodies.extend(body_seeds(feature, seed.get("value"), ctx)?);
                if bodies.len() > MAX_SEEDS {
                    return Err("patterns with more than 10000 body seeds are not supported yet".to_owned());
                }
            }
            Some("faces") => {
                return Err("patterns of faces are not supported yet: SolidCraft patterns repeat whole features or bodies".to_owned())
            }
            Some("occurrences") => {
                return Err("patterns of occurrences are not supported yet: occurrence selections do not identify SolidCraft component definitions".to_owned())
            }
            Some(other)
                if seed.pointer("/value/kind").and_then(Value::as_str) == Some("native") =>
            {
                return Err(format!(
                    "patterns of {other} are not mapped yet: cadmpeg does not resolve which"
                ))
            }
            Some(other) => return Err(format!("patterns of {other} are not mapped yet")),
            None => return Err("its seed is malformed".to_owned()),
        }
    }
    if !features.is_empty() && !bodies.is_empty() {
        return Err("patterns mixing feature and body seeds are not supported yet: SolidCraft requires one seed kind".to_owned());
    }
    // A repeated draft finds its faces by points on the seed's faces; the copies' faces are
    // only there when SolidCraft repeats their making features first, which is not proven yet.
    if preceding.iter().any(|mapped| {
        mapped.get("type").and_then(Value::as_str) == Some("draft")
            && mapped
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| features.iter().any(|seed| seed == name))
    }) {
        return Err("patterns and mirrors of a draft are not supported yet".to_owned());
    }
    // SolidCraft names the copies of a body pattern, or of a feature that makes a new body,
    // itself; the history does not know them.
    let copies_bodies = !bodies.is_empty()
        || preceding.iter().any(|mapped| {
            mapped.get("operation").and_then(Value::as_str) == Some("new_body")
                && mapped
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| features.iter().any(|seed| seed == name))
        });
    if copies_bodies {
        ctx.unnamed_bodies = true;
    }
    // Older SolidCraft cannot use a pattern or mirror feature as a feature seed.
    if preceding.iter().any(|mapped| {
        matches!(
            mapped.get("type").and_then(Value::as_str),
            Some("pattern" | "mirror")
        ) && mapped
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| features.iter().any(|seed| seed == name))
    }) {
        require_chain_version(ctx)?;
    }
    let pattern = definition.get("pattern");
    if pattern.and_then(|p| p.get("kind")).and_then(Value::as_str) == Some("composite")
        && pattern
            .and_then(|p| p.get("stages"))
            .and_then(Value::as_array)
            .is_some_and(|stages| {
                stages.iter().any(|stage| {
                    stage.pointer("/pattern/kind").and_then(Value::as_str) == Some("mirror")
                })
            })
    {
        if !bodies.is_empty() {
            return Err("composite mirror patterns of bodies are not supported yet: intermediate copies have no mapped body names".to_owned());
        }
        return chain(feature, pattern, features, ctx, preceding);
    }
    if pattern.and_then(|p| p.get("kind")).and_then(Value::as_str) == Some("mirror") {
        if !bodies.is_empty() {
            return Err("mirrors of bodies are not mapped yet".to_owned());
        }
        let plane = mirror_plane(pattern)?;
        let id = ctx.id();
        ctx.builds = true;
        return Ok(json!({
            "id": id,
            "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Mirror{id}")),
            "type": "mirror",
            "suppressed": false,
            "features": features,
            "plane": plane,
        }));
    }
    if let Some(pattern) =
        pattern.filter(|p| p.get("kind").and_then(Value::as_str) == Some("points"))
    {
        return at_points(feature, pattern, &features, &bodies, ctx, preceding);
    }
    let layout = mapped_layout(pattern, ctx)?;
    if repeated_endpoint(pattern) {
        ctx.pattern_replay_required = true;
    }
    let id = ctx.id();
    ctx.builds = true;
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Pattern{id}")),
        "type": "pattern",
        "suppressed": false,
        "features": features,
        "pattern": layout,
    });
    if !bodies.is_empty() {
        if let Some(fields) = out.as_object_mut() {
            fields.insert("bodies".to_owned(), json!(bodies));
        }
    }
    Ok(out)
}

/// Whether `group` holds the sweeps of one source feature whose first makes a new body: the two
/// halves of a split extrude, or one extrude or revolve for each of several sketches.
fn splits_a_new_body(group: &[String], preceding: &[Value]) -> bool {
    let row = |name: Option<&String>| {
        preceding
            .iter()
            .find(|row| row.get("name").and_then(Value::as_str) == name.map(String::as_str))
    };
    let field = |row: Option<&Value>, key: &str, value: &str| {
        row.and_then(|row| row.get(key)).and_then(Value::as_str) == Some(value)
    };
    field(row(group.first()), "operation", "new_body")
        && ["extrude", "revolve"]
            .iter()
            .any(|kind| field(row(group.last()), "type", kind))
}

/// Each stage adds copies of the whole instance set produced so far. A pattern feature
/// selects only its added copies, so the next stage also needs the original seed names.
fn chain(
    feature: &Value,
    pattern: Option<&Value>,
    mut features: Vec<String>,
    ctx: &mut Context,
    preceding: &mut Vec<Value>,
) -> Result<Value, String> {
    let stages = pattern
        .and_then(|pattern| pattern.get("stages"))
        .and_then(Value::as_array)
        .ok_or("its pattern stages are malformed")?;
    if stages.is_empty() {
        return Err("its pattern stages are empty".to_owned());
    }
    if stages.len() > 32 {
        return Err("composite patterns with more than 32 stages are not supported yet".to_owned());
    }
    if stages.len() > 1 {
        require_chain_version(ctx)?;
    }
    let mut mapped = Vec::with_capacity(stages.len());
    let mut instances = 1_u64;
    for (index, stage) in stages.iter().enumerate() {
        let pattern = stage.get("pattern");
        let id = ctx.id();
        let base = name(feature).unwrap_or("Pattern");
        let (mut out, count) =
            if pattern.and_then(|p| p.get("kind")).and_then(Value::as_str) == Some("mirror") {
                (
                    json!({"id": id, "type": "mirror", "suppressed": false,
                "features": features, "plane": mirror_plane(pattern)?}),
                    2,
                )
            } else {
                let layout = mapped_layout(pattern, ctx)?;
                let count = |field: &str| {
                    layout
                        .get(field)
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(1)
                };
                let count = count("count")
                    .saturating_mul(count("count1"))
                    .saturating_mul(count("count2"));
                (
                    json!({"id": id, "type": "pattern", "suppressed": false,
                "features": features, "pattern": layout}),
                    count,
                )
            };
        instances = instances.saturating_mul(count);
        if instances > MAX_INSTANCES || features.len() > MAX_SEEDS {
            return Err("patterns with more than 10000 instances are not supported yet".to_owned());
        }
        let stage_name = if index + 1 == stages.len() {
            base.to_owned()
        } else {
            format!("{base} stage {}", index + 1)
        };
        if let Some(fields) = out.as_object_mut() {
            fields.insert("name".to_owned(), json!(stage_name));
        }
        let unique = ctx.unique_name(&out, preceding.iter().chain(mapped.iter()));
        if let Some(fields) = out.as_object_mut() {
            fields.insert("name".to_owned(), json!(unique));
        }
        features.push(unique);
        mapped.push(out);
    }
    let last = mapped.pop().ok_or("its pattern stages are empty")?;
    if let Some(id) = feature.get("id").and_then(Value::as_str) {
        ctx.pattern_features.insert(id.to_owned(), features);
    }
    preceding.extend(mapped);
    ctx.builds = true;
    ctx.pattern_replay_required = true;
    Ok(last)
}

/// One instance at each picked sketch point: the seed moved from its reference to the point,
/// keeping its orientation. A point the seed's reference lies on is the seed itself.
fn at_points(
    feature: &Value,
    pattern: &Value,
    features: &[String],
    bodies: &[String],
    ctx: &mut Context,
    preceding: &mut Vec<Value>,
) -> Result<Value, String> {
    if !crate::VersionGate::MeasuredDimension.supported(ctx.target_version) {
        return Err(format!(
            "patterns at picked points need SolidCraft 0.69 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    let reference = v3(pattern.get("reference"))
        .ok_or("its reference point on the seed has no stated position; not supported yet")?;
    let (sketch, locations) = super::hole::picked_locations(pattern, ctx)
        .map_err(|reason| reason.replace("hole locations", "points"))?;
    // The lookup leaves out a picked curve without a center; a pattern would lose an instance.
    let picks = pattern
        .pointer("/profile/value/entities")
        .and_then(Value::as_array);
    if picks.into_iter().flatten().any(|id| {
        !id.as_str()
            .and_then(|id| sketch.shapes.get(id))
            .is_some_and(|shape| match shape {
                Shape::Point(_) => true,
                Shape::Curve(curve) => curve.center.is_some(),
                Shape::Collapsed(_) | Shape::Center(_) => false,
            })
    }) {
        return Err(
            "one of its picked points is not a point of its sketch; not supported yet".to_owned(),
        );
    }
    let from =
        |to: V3| [0, 1, 2].map(|i| to.get(i).zip(reference.get(i)).map_or(0.0, |(a, b)| a - b));
    let mut seed_point = None;
    let mut places: Vec<(String, V3)> = Vec::new();
    for (id, at) in locations {
        let delta = from(sketch.world(at));
        let near = |other: V3| {
            let gap = [0, 1, 2].map(|i| delta.get(i).zip(other.get(i)).map_or(0.0, |(a, b)| a - b));
            dot(gap, gap).sqrt() <= SAME_PLACE
        };
        if !delta.iter().all(|c| c.is_finite()) {
            return Err("one of its picked points has no position; not supported yet".to_owned());
        }
        if near([0.0; 3]) {
            seed_point.get_or_insert(id);
        } else if !places.iter().any(|(_, other)| near(*other)) {
            places.push((id, delta));
        }
        if places.len() > MAX_POINTS {
            return Err(format!(
                "patterns at more than {MAX_POINTS} picked points are not supported yet"
            ));
        }
    }
    if places.is_empty() {
        return Err(
            "it adds no instance: every picked point is where the seed already is".to_owned(),
        );
    }
    let away = from(sketch.origin).map(|c| -c);
    let sketch_id = sketch.feature;
    let start = match seed_point {
        Some(id) => Some(Start::Point(id)),
        // Off the sketch plane there is no line of the sketch to follow.
        None if dot(away, sketch.normal).abs() > SAME_PLACE => None,
        None => Some(Start::At([
            dot(away, sketch.x_dir),
            dot(away, sketch.y_dir),
        ])),
    };
    let base = name(feature).map_or_else(|| "Pattern".to_owned(), str::to_owned);
    let layouts = match start {
        Some(start) => follow_points(sketch_id, &start, &places, &base, ctx, preceding)?,
        None => places
            .iter()
            .map(|(_, delta)| {
                let dir =
                    unit(*delta).ok_or("one of its picked points is too close to the seed")?;
                Ok(json!({"type": "rectangular", "dir1": dir, "count1": "2",
                    "spacing1": format!("{} mm", dot(*delta, *delta).sqrt())}))
            })
            .collect::<Result<Vec<_>, String>>()?,
    };
    let mut mapped: Vec<Value> = Vec::with_capacity(layouts.len());
    let mut names = Vec::with_capacity(layouts.len());
    let last = layouts.len();
    for (index, layout) in (1..).zip(layouts) {
        let mut out = json!({"id": ctx.id(), "type": "pattern", "suppressed": false,
            "name": if index == last { base.clone() } else { format!("{base} point {index}") },
            "features": features, "pattern": layout});
        let unique = ctx.unique_name(&out, preceding.iter().chain(mapped.iter()));
        if let Some(fields) = out.as_object_mut() {
            fields.insert("name".to_owned(), json!(unique));
            if !bodies.is_empty() {
                fields.insert("bodies".to_owned(), json!(bodies));
            }
        }
        names.push(unique);
        mapped.push(out);
    }
    let out = mapped.pop().ok_or("it adds no instance")?;
    if let Some(id) = feature.get("id").and_then(Value::as_str) {
        ctx.pattern_features.insert(id.to_owned(), names);
    }
    preceding.extend(mapped);
    ctx.builds = true;
    ctx.pattern_replay_required = true;
    Ok(out)
}

/// Where the lines to the picked points start.
enum Start {
    /// At the sketch point of this id, which the seed's reference lies on.
    Point(String),
    /// At these coordinates of the sketch, where it has no point.
    At([f64; 2]),
}

/// Adds a construction line from `start` to each of `places` to their sketch, each measured by
/// a driven dimension, and returns the layout that follows each line.
fn follow_points(
    sketch_id: u64,
    start: &Start,
    places: &[(String, V3)],
    base: &str,
    ctx: &Context,
    preceding: &mut [Value],
) -> Result<Vec<Value>, String> {
    let mut taken: std::collections::BTreeSet<String> = ctx.params.values().cloned().collect();
    taken.extend(measured_names(preceding));
    let sketch = preceding
        .iter_mut()
        .find(|row| row.get("id").and_then(Value::as_u64) == Some(sketch_id))
        .and_then(|row| row.get_mut("sketch"))
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let rows = |key: &str| {
        sketch
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let (mut points, mut curves, mut constraints) =
        (rows("points"), rows("curves"), rows("constraints"));
    let mut next = [("p", &points), ("l", &curves), ("k", &constraints)].map(|(prefix, rows)| {
        let counted = sketch
            .pointer(&format!("/counters/{prefix}"))
            .and_then(Value::as_u64);
        rows.iter()
            .filter_map(|row| {
                let id = row.get("id")?.as_str()?;
                id.strip_prefix(prefix)?.parse::<u64>().ok()
            })
            .chain(counted)
            .max()
            .unwrap_or(0)
    });
    let mut fresh = |kind: usize, prefix: &str| {
        let n = next.get_mut(kind).map_or(0, |n| {
            *n = n.saturating_add(1);
            *n
        });
        format!("{prefix}{n}")
    };
    let index = |points: &[Value], id: &str| {
        points
            .iter()
            .position(|point| point.get("id").and_then(Value::as_str) == Some(id))
            .ok_or("its sketch does not carry one of its picked points")
    };
    let a = match start {
        Start::Point(id) => index(&points, id)?,
        Start::At(at) => {
            points.push(json!({"id": fresh(0, "p"), "pos": at, "fixed": true}));
            points.len().saturating_sub(1)
        }
    };
    let mut layouts = Vec::with_capacity(places.len());
    for (id, delta) in places {
        let b = index(&points, id)?;
        let line = fresh(1, "l");
        let reach = super::params::usable_name(&format!("{base}_reach"), &taken);
        taken.insert(reach.clone());
        constraints.push(
            json!({"id": fresh(2, "k"), "type": "length", "l": curves.len(),
            "value": dot(*delta, *delta).sqrt(), "driven": true, "driven_param": reach}),
        );
        curves.push(json!({"id": line, "type": "line", "a": a, "b": b, "construction": true}));
        layouts.push(
            json!({"type": "path", "path_sketch": sketch_id, "path": [line],
            "count": "2", "spacing": reach}),
        );
    }
    let fields = sketch
        .as_object_mut()
        .ok_or("its sketch is not an earlier mapped sketch")?;
    if let Some(counters) = fields.get_mut("counters").and_then(Value::as_object_mut) {
        for (prefix, n) in ["p", "l", "k"].into_iter().zip(next) {
            if counters.contains_key(prefix) {
                counters.insert(prefix.to_owned(), json!(n));
            }
        }
    }
    fields.insert("points".to_owned(), Value::Array(points));
    fields.insert("curves".to_owned(), Value::Array(curves));
    fields.insert("constraints".to_owned(), Value::Array(constraints));
    Ok(layouts)
}

/// The names the driven dimensions of `features`' sketches publish their lengths under.
pub(super) fn measured_names(features: &[Value]) -> Vec<String> {
    features
        .iter()
        .filter_map(|feature| feature.pointer("/sketch/constraints"))
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|constraint| constraint.get("driven_param"))
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn require_chain_version(ctx: &Context) -> Result<(), String> {
    if !crate::VersionGate::MirrorChain.supported(ctx.target_version) {
        return Err(format!(
            "needs SolidCraft 0.25 patch 1 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    Ok(())
}

fn repeated_endpoint(pattern: Option<&Value>) -> bool {
    pattern.is_some_and(|pattern| {
        pattern.get("kind").and_then(Value::as_str) == Some("circular_angles")
            && pattern
                .get("angles")
                .and_then(Value::as_array)
                .and_then(|angles| number(angles.last()))
                .is_some_and(|last| (last - TAU).abs() <= FULL_TURN)
    })
}

/// Resolve path references as well as the layout's numeric fields.
fn mapped_layout(pattern: Option<&Value>, ctx: &Context) -> Result<Value, String> {
    let pattern = pattern.ok_or("it has no layout")?;
    match pattern.get("kind").and_then(Value::as_str) {
        Some("curve_driven") => path_layout(Some(pattern), ctx),
        Some("composite") => {
            let stages = pattern
                .get("stages")
                .and_then(Value::as_array)
                .ok_or("its pattern stages are malformed")?;
            if stages.len() == 1 {
                let stage = stages.first().and_then(|stage| stage.get("pattern"));
                if stage
                    .and_then(|stage| stage.get("kind"))
                    .and_then(Value::as_str)
                    == Some("curve_driven")
                {
                    return path_layout(stage, ctx);
                }
            }
            composite_layout(pattern)
        }
        _ => layout(Some(pattern)),
    }
}

/// Resolve only bodies whose earlier history actually assigned a SolidCraft name. A body
/// generated by an earlier feature, or the one body of the pattern's own input state,
/// resolves as it does for a Combine operand.
fn body_seeds(
    feature: &Value,
    selection: Option<&Value>,
    ctx: &Context,
) -> Result<Vec<String>, String> {
    let selection = selection.ok_or("its body selection is malformed")?;
    let value = selection.get("value").unwrap_or(&Value::Null);
    if matches!(
        selection.get("kind").and_then(Value::as_str),
        Some("generated" | "historical")
    ) {
        return super::modify::body_names(feature, selection, ctx);
    }
    let ids: Vec<&Value> = match selection.get("kind").and_then(Value::as_str) {
        Some("bodies") => value.as_array().map(|rows| rows.iter().collect()),
        Some("resolved") => value
            .get("bodies")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().collect()),
        Some("resolved_set") => value
            .get("members")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(|row| row.get("body")).collect()),
        Some("historical_set") => {
            return Err("patterns of historical bodies are not supported yet: their input topology has no mapped body names".to_owned())
        }
        Some("local") => {
            return Err("patterns of feature-local bodies are not supported yet: their persistent identities have no mapped body names".to_owned())
        }
        Some("native" | "native_set" | "unresolved") => {
            return Err("patterns of bodies are not supported yet: cadmpeg does not resolve which bodies".to_owned())
        }
        _ => return Err("its body selection is malformed".to_owned()),
    }
    .filter(|ids: &Vec<&Value>| !ids.is_empty())
    .ok_or("its body selection is empty")?;
    if ids.len() > 10_000 {
        return Err("patterns with more than 10000 body seeds are not supported yet".to_owned());
    }
    ids.into_iter()
        .map(|id| {
            let id = id.as_str().ok_or("its body selection is malformed")?;
            let (_, name) = ctx
                .named_bodies
                .iter()
                .find(|(known, _)| known == id)
                .ok_or("it patterns a body without an earlier mapped name")?;
            if ctx.body_name_shared(id, name) {
                return Err("it patterns a body whose name is ambiguous".to_owned());
            }
            Ok(name.clone())
        })
        .collect()
}

/// Fixed arc-length copies keep their seed orientation; CADIR carries no orientation law.
fn path_layout(pattern: Option<&Value>, ctx: &Context) -> Result<Value, String> {
    let pattern = pattern.ok_or("it has no layout")?;
    let path = pattern
        .get("path")
        .ok_or("its pattern path is not resolved")?;
    let kind = path
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unresolved");
    let (sketch, curves) = if kind == "sketch" {
        let id = path
            .get("value")
            .and_then(Value::as_str)
            .ok_or("its pattern path sketch is malformed")?;
        // A whole sketch supplies its neutral entity order, without construction geometry.
        let curves: Vec<Value> = ctx
            .arena("sketch_entities")
            .iter()
            .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(id))
            .filter(|row| row.get("construction").and_then(Value::as_bool) != Some(true))
            .filter_map(|row| {
                let entity = row.get("id")?.as_str()?;
                ctx.sketches.get(id)?.curve(entity)?;
                Some(json!(entity))
            })
            .collect();
        let selection = json!({"kind": "sketch_curves", "value": {"sketch": id, "curves": curves}});
        super::sweep::curves(Some(&selection), ctx, "pattern path")?
    } else if kind == "sketch_curves" {
        super::sweep::curves(Some(path), ctx, "pattern path")?
    } else {
        return Err(format!("pattern paths from {} are not supported yet: SolidCraft requires curves of an earlier mapped planar sketch", kind.replace('_', " ")));
    };
    let spacing = number(pattern.get("spacing"))
        .filter(|spacing| *spacing > 0.0)
        .ok_or("its spacing is malformed")?;
    Ok(
        json!({"type": "path", "path_sketch": sketch, "path": curves,
        "count": instance_count(pattern.get("count"))?.to_string(),
        "spacing": format!("{spacing} mm")}),
    )
}

fn instance_count(value: Option<&Value>) -> Result<u64, String> {
    let count = value
        .and_then(Value::as_u64)
        .filter(|count| *count >= 1)
        .ok_or("its count is malformed")?;
    if count > MAX_INSTANCES {
        return Err("patterns with more than 10000 instances are not supported yet".to_owned());
    }
    Ok(count)
}

/// The SolidCraft plane of a CADIR mirror: through its point, square to its normal. Which two
/// directions span it does not matter to a reflection, so any pair square to the normal does.
fn mirror_plane(pattern: Option<&Value>) -> Result<Value, String> {
    let pattern = pattern.ok_or("it has no layout")?;
    let origin = v3(pattern.get("plane_origin")).ok_or("its mirror plane is malformed")?;
    let normal = v3(pattern.get("plane_normal"))
        .and_then(unit)
        .ok_or("its mirror plane is malformed")?;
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
    .ok_or("its mirror plane is malformed")?;
    let y = cross(normal, x);
    Ok(json!({"type": "custom", "plane": {"origin": origin, "x_dir": x, "y_dir": y}}))
}

/// Whether a linear direction places its instances on both sides of the original.
fn symmetric(direction: &Value) -> bool {
    direction.get("symmetric").and_then(Value::as_bool) == Some(true)
}

/// The SolidCraft pattern layout for a CADIR pattern transform.
fn layout(pattern: Option<&Value>) -> Result<Value, String> {
    let pattern = pattern.ok_or("it has no layout")?;
    match pattern.get("kind").and_then(Value::as_str) {
        Some("unresolved") => {
            let form = pattern.get("form").and_then(Value::as_str).unwrap_or("unknown");
            Err(format!("cadmpeg does not decode its {} pattern layout yet", form.replace('_', " ")))
        }
        Some("linear") => {
            // SolidCraft's rectangular pattern fills its whole grid; building it would add
            // the instances the source suppressed.
            if let Some(omitted) = pattern
                .get("omitted_instances")
                .and_then(Value::as_array)
                .filter(|omitted| !omitted.is_empty())
            {
                return Err(format!(
                    "patterns that skip grid positions are not supported yet: SolidCraft's rectangular pattern fills the whole grid ({} skipped)",
                    omitted.len()
                ));
            }
            let dir = v3(pattern.get("direction"))
                .and_then(unit)
                .ok_or("its direction is not resolved")?;
            let spacing = number(pattern.get("spacing"))
                .filter(|s| *s > 0.0)
                .ok_or("its spacing is malformed")?;
            let mut out = json!({
                "type": "rectangular",
                "dir1": dir,
                "count1": instance_count(pattern.get("count"))?.to_string(),
                "spacing1": format!("{spacing} mm"),
            });
            // A symmetric direction alternates sides from the original; SolidCraft's
            // center alignment places its slots the same way.
            if symmetric(pattern) {
                if let Some(fields) = out.as_object_mut() {
                    fields.insert("alignment".to_owned(), json!("center"));
                }
            }
            if let Some(second) = pattern.get("second").filter(|s| !s.is_null()) {
                let dir2 = v3(second.get("direction"))
                    .and_then(unit)
                    .ok_or("its second direction is malformed")?;
                let spacing2 = number(second.get("spacing"))
                    .filter(|s| *s > 0.0)
                    .ok_or("its second spacing is malformed")?;
                if let Some(fields) = out.as_object_mut() {
                    fields.insert("dir2".to_owned(), json!(dir2));
                    fields.insert(
                        "count2".to_owned(),
                        json!(instance_count(second.get("count"))?.to_string()),
                    );
                    fields.insert("spacing2".to_owned(), json!(format!("{spacing2} mm")));
                    if symmetric(second) {
                        fields.insert("alignment2".to_owned(), json!("center"));
                    }
                }
            }
            let count1 = instance_count(pattern.get("count"))?;
            let count2 = pattern
                .get("second")
                .filter(|second| !second.is_null())
                .map(|second| instance_count(second.get("count")))
                .transpose()?
                .unwrap_or(1);
            if count1.saturating_mul(count2) > MAX_INSTANCES {
                return Err("patterns with more than 10000 instances are not supported yet".to_owned());
            }
            Ok(out)
        }
        Some("linear_offsets") => {
            let (count, spacing) = regular_locations(pattern.get("offsets"), "linear offsets")?;
            layout(Some(&json!({"kind": "linear", "direction": pattern.get("direction"),
                "spacing": spacing, "count": count})))
        }
        Some("circular_angles") => {
            let (mut count, spacing) = regular_locations(pattern.get("angles"), "circular angles")?;
            let span = spacing * (count.saturating_sub(1) as f64);
            if count > 1 && (span - TAU).abs() <= FULL_TURN {
                // The endpoint coincides with the seed. SolidCraft's full-turn layout
                // already omits it, so retain just the distinct angular locations.
                count -= 1;
            }
            let angle = if count == 1 || (spacing * count as f64 - TAU).abs() <= FULL_TURN {
                TAU
            } else {
                span
            };
            layout(Some(&json!({"kind": "circular", "axis_origin": pattern.get("axis_origin"),
                "axis_dir": pattern.get("axis_dir"), "angle": angle, "count": count})))
        }
        Some("circular") => {
            let origin = v3(pattern.get("axis_origin")).ok_or("its axis is malformed")?;
            let axis = v3(pattern.get("axis_dir"))
                .and_then(unit)
                .ok_or("its axis is malformed")?;
            let angle = number(pattern.get("angle"))
                .filter(|angle| *angle > 0.0)
                .ok_or("its angle is malformed")?;
            // CADIR 0.6.3 PatternTransform::Circular defines angle as the angular span,
            // and count includes the original. SolidCraft 0.19 uses the same convention
            // (three instances over 90 degrees land at 0, 45 and 90 degrees).
            let degrees = if (TAU - angle).abs() <= FULL_TURN {
                360.0
            } else {
                angle.to_degrees()
            };
            if !degrees.is_finite() {
                return Err("its angle is malformed".to_owned());
            }
            Ok(json!({
                "type": "circular",
                "origin": origin,
                "axis": axis,
                "count": instance_count(pattern.get("count"))?.to_string(),
                "angle": format!("{degrees} deg"),
            }))
        }
        Some("composite") => composite_layout(pattern),
        Some("scale") => Err("progressively scaled patterns are not supported yet: SolidCraft pattern commands have no scale option".to_owned()),
        Some("mirror") => Err("composite patterns containing a mirror are not supported yet: SolidCraft has no ordered composite pattern command".to_owned()),
        Some("curve_driven") => Err("composite patterns combining a path with other stages are not supported yet: SolidCraft has no ordered composite pattern command".to_owned()),
        Some("mirror_reference") => Err("mirrors using a referenced plane are not mapped yet: its plane frame is not resolved".to_owned()),
        Some(other) => Err(format!("{other} patterns are not mapped yet")),
        None => Err("its layout is malformed".to_owned()),
    }
}

/// Explicit locations fit a regular pattern only when every interval is equal.
fn regular_locations(value: Option<&Value>, what: &str) -> Result<(u64, f64), String> {
    let locations = value
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty())
        .ok_or_else(|| format!("its {what} are malformed"))?;
    let count = u64::try_from(locations.len()).map_err(|_| "its count is too large")?;
    instance_count(Some(&json!(count)))?;
    if number(locations.first()) != Some(0.0) {
        return Err(format!("its {what} do not start at zero"));
    }
    let spacing = if count == 1 {
        1.0
    } else {
        number(locations.get(1))
            .filter(|value| *value > 0.0)
            .ok_or_else(|| format!("its {what} are malformed"))?
    };
    for (index, location) in locations.iter().enumerate() {
        let expected = spacing * index as f64;
        let actual = number(Some(location)).ok_or_else(|| format!("its {what} are malformed"))?;
        if (actual - expected).abs() > 1e-9 * expected.abs().max(1.0) {
            return Err(format!("nonuniform {what} are not supported yet: SolidCraft patterns have no per-instance locations or skipped instances"));
        }
    }
    Ok((count, spacing))
}

/// A pair of independent linear stages is exactly a two-direction rectangular pattern.
fn composite_layout(pattern: &Value) -> Result<Value, String> {
    let stages = pattern
        .get("stages")
        .and_then(Value::as_array)
        .ok_or("its pattern stages are malformed")?;
    if stages.len() == 1 {
        return layout(stages.first().and_then(|stage| stage.get("pattern")));
    }
    if stages.len() == 2 {
        let mut layouts = stages.iter().map(|stage| layout(stage.get("pattern")));
        let first = layouts.next().transpose()?;
        let second = layouts.next().transpose()?;
        if let (Some(first), Some(second)) = (first, second) {
            if first.get("type").and_then(Value::as_str) == Some("rectangular")
                && second.get("type").and_then(Value::as_str) == Some("rectangular")
                && first.get("dir2").is_none()
                && second.get("dir2").is_none()
            {
                let count1 = first
                    .get("count1")
                    .and_then(Value::as_str)
                    .and_then(|value| value.parse::<u64>().ok())
                    .ok_or("its count is malformed")?;
                let count2 = second
                    .get("count1")
                    .and_then(Value::as_str)
                    .and_then(|value| value.parse::<u64>().ok())
                    .ok_or("its count is malformed")?;
                if count1.saturating_mul(count2) > MAX_INSTANCES {
                    return Err(
                        "patterns with more than 10000 instances are not supported yet".to_owned(),
                    );
                }
                let mut out = first;
                if let Some(fields) = out.as_object_mut() {
                    for (from, to) in [
                        ("dir1", "dir2"),
                        ("count1", "count2"),
                        ("spacing1", "spacing2"),
                        ("alignment", "alignment2"),
                    ] {
                        if let Some(value) = second.get(from) {
                            fields.insert(to.to_owned(), value.clone());
                        }
                    }
                }
                return Ok(out);
            }
        }
    }
    let kinds = stages
        .iter()
        .take(8)
        .map(|stage| {
            stage
                .get("layout_kind")
                .and_then(Value::as_str)
                .or_else(|| stage.pointer("/pattern/kind").and_then(Value::as_str))
                .unwrap_or("unknown")
        })
        .collect::<Vec<_>>()
        .join(" then ");
    Err(format!("composite patterns with {} stages ({kinds}) are not supported yet: SolidCraft has no ordered composite pattern command", stages.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_pattern_keeps_native_output_only_without_copies() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.feature_names.insert("seed".into(), "Seed".into());
        let mut definition = json!({"compute":"adjust", "seeds":[{"kind":"feature","value":"seed"}],
            "pattern":{"kind":"linear","direction":{"x":1.0,"y":0.0,"z":0.0},"count":1,"spacing":7.0}});
        assert!(adjust_is_identity(&definition));
        let adjusted = map(
            &json!({"name":"Grid"}),
            &definition,
            &mut ctx,
            &mut Vec::new(),
        )
        .unwrap();
        definition.as_object_mut().unwrap().remove("compute");
        let mut ctx = Context::testing(&model);
        ctx.feature_names.insert("seed".into(), "Seed".into());
        assert_eq!(
            adjusted,
            map(
                &json!({"name":"Grid"}),
                &definition,
                &mut ctx,
                &mut Vec::new()
            )
            .unwrap()
        );
        definition["pattern"]["count"] = json!(3);
        assert!(!adjust_is_identity(&definition));
        definition["pattern"]["count"] = json!(1);
        definition["pattern"]["second"] = json!({"count":2});
        assert!(!adjust_is_identity(&definition));
    }

    #[test]
    fn malformed_or_oversized_chains_do_not_emit_partial_features() {
        let mirror = json!({"pattern": {"kind": "mirror",
            "plane_origin": {"x": 20.0, "y": 0.0, "z": 0.0},
            "plane_normal": {"x": 1.0, "y": 0.0, "z": 0.0}}});
        for (stages, reason) in [
            (json!([]), "stages are empty"),
            (json!(vec![mirror.clone(); 33]), "more than 32 stages"),
            (
                json!([mirror, {"pattern": {"kind": "scale", "center": {"kind": "first_seed_centroid"},
                "final_factor": 2.0, "count": 3}}]),
                "progressively scaled patterns",
            ),
            (
                json!([mirror, {"pattern": {"kind": "mirror",
                "plane_origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "plane_normal": {"x": 0.0, "y": 0.0, "z": 0.0}}}]),
                "mirror plane is malformed",
            ),
        ] {
            let wire = Value::Null;
            let mut ctx = Context::testing(&wire);
            ctx.target_version = crate::SolidCraftVersion::V0_25_1;
            let mut preceding = vec![json!({"name": "Earlier"})];
            let result = chain(
                &json!({"id": "composite", "name": "Copies"}),
                Some(&json!({"stages": stages})),
                vec!["Block".to_owned()],
                &mut ctx,
                &mut preceding,
            );
            assert!(result.unwrap_err().contains(reason));
            assert_eq!(preceding, vec![json!({"name": "Earlier"})]);
            assert!(ctx.pattern_features.is_empty());
            assert!(!ctx.builds);
        }
    }

    /// A sketch turned about Y (its x axis is (0.8, 0, 0.6)) and 20 mm up, holding `points` and
    /// a line `edge` between its first two, as the context knows it and as the history holds it.
    fn picked_sketch(points: &[[f64; 2]]) -> (super::super::sketch::Mapped, Value) {
        use super::super::sketch::{Curve, Mapped};
        let ids = || (1..=points.len()).map(|n| format!("p{n}"));
        let mut shapes: std::collections::BTreeMap<String, Shape> = (1..=points.len())
            .map(|n| (format!("point{n}"), Shape::Point(n)))
            .collect();
        shapes.insert(
            "edge".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 0,
                id: "l1".to_owned(),
                kind: "line",
                start: Some(1),
                end: Some(2),
                center: None,
            }),
        );
        let origin = || std::iter::once(("origin".to_owned(), [0.0, 0.0]));
        let mapped = Mapped {
            feature: 7,
            normal: [-0.6, 0.0, 0.8],
            origin: [0.0, 0.0, 20.0],
            x_dir: [0.8, 0.0, 0.6],
            y_dir: [0.0, 1.0, 0.0],
            points: origin().chain(ids().zip(points.iter().copied())).collect(),
            point_displacement: 0.0,
            shapes,
        };
        let rows: Vec<Value> = mapped
            .points
            .iter()
            .map(|(id, at)| json!({"id": id, "pos": at, "fixed": id == "origin"}))
            .collect();
        let feature = json!({"id": 7, "name": "Places", "type": "sketch", "sketch": {
            "points": rows, "constraints": [],
            "curves": [{"id": "l1", "type": "line", "a": 1, "b": 2, "construction": false}]}});
        (mapped, feature)
    }

    fn picking(entities: &[&str], reference: [f64; 3]) -> Value {
        json!({"kind": "points", "profile_filter": "all",
            "reference": {"x": reference[0], "y": reference[1], "z": reference[2]},
            "profile": {"kind": "sketch_entities",
                "value": {"sketch": "places", "entities": entities}}})
    }

    /// The features a pattern of `Block` laid out by `pattern` becomes, and its sketch after.
    fn at_picked(points: &[[f64; 2]], pattern: &Value) -> Result<(Vec<Value>, Value), String> {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.next_id = 20;
        ctx.feature_names
            .insert("block".to_owned(), "Block".to_owned());
        let (mapped, feature) = picked_sketch(points);
        ctx.sketches.insert("places".to_owned(), mapped);
        let mut preceding = vec![feature.clone()];
        let made = map(
            &json!({"id": "copies", "name": "Copies"}),
            &json!({"seeds": [{"kind": "feature", "value": "block"}], "pattern": pattern}),
            &mut ctx,
            &mut preceding,
        );
        let last = match made {
            Ok(last) => last,
            Err(reason) => {
                assert_eq!(preceding, vec![feature], "a refusal changes nothing");
                return Err(reason);
            }
        };
        let sketch = preceding.remove(0);
        preceding.push(last);
        Ok((preceding, sketch["sketch"].clone()))
    }

    const FOUR: [[f64; 2]; 4] = [[5.0, 5.0], [90.0, 0.0], [90.0, 70.0], [-20.0, 80.0]];
    /// The first of `FOUR` in model space.
    const FIRST: [f64; 3] = [4.0, 5.0, 23.0];

    #[test]
    fn two_points_follow_one_measured_line_of_their_sketch() {
        let pattern = picking(&["point1", "point2"], FIRST);
        let (made, sketch) = at_picked(&FOUR[..2], &pattern).unwrap();
        assert_eq!(made.len(), 1, "the place on the seed is the seed");
        assert_eq!(made[0]["name"], "Copies");
        assert_eq!(made[0]["features"], json!(["Block"]));
        assert_eq!(
            made[0]["pattern"],
            json!({"type": "path", "path_sketch": 7, "path": ["l2"], "count": "2",
                "spacing": "Copies_reach"})
        );
        assert_eq!(
            sketch["curves"][1],
            json!({"id": "l2", "type": "line", "a": 1, "b": 2, "construction": true})
        );
        let measure = &sketch["constraints"][0];
        assert_eq!(measure["driven_param"], "Copies_reach");
        assert_eq!(
            (&measure["driven"], &measure["l"]),
            (&json!(true), &json!(1))
        );
        let length = measure["value"].as_f64().unwrap();
        assert!((length - 85.0_f64.hypot(5.0)).abs() < 1e-9, "{length}");
        assert_eq!(
            sketch["points"].as_array().unwrap().len(),
            3,
            "no point is added"
        );
    }

    #[test]
    fn four_points_make_a_copy_each_apart_from_the_one_on_the_seed() {
        let picks = ["point1", "point2", "point3", "point4"];
        let (made, sketch) = at_picked(&FOUR, &picking(&picks, FIRST)).unwrap();
        let names: Vec<_> = made.iter().map(|row| row["name"].clone()).collect();
        assert_eq!(names, ["Copies point 1", "Copies point 2", "Copies"]);
        let spacings: Vec<_> = made
            .iter()
            .map(|row| row["pattern"]["spacing"].clone())
            .collect();
        assert_eq!(
            spacings,
            ["Copies_reach", "Copies_reach_2", "Copies_reach_3"]
        );
        let ends: Vec<_> = sketch["curves"].as_array().unwrap()[1..]
            .iter()
            .map(|line| (line["a"].clone(), line["b"].clone()))
            .collect();
        assert_eq!(ends, [2, 3, 4].map(|end| (json!(1), json!(end))));
    }

    #[test]
    fn a_reference_off_every_point_starts_the_lines_at_a_fixed_point() {
        // (-15, 0) in the sketch.
        let pattern = picking(&["point1", "point2"], [-12.0, 0.0, 11.0]);
        let (made, sketch) = at_picked(&FOUR[..2], &pattern).unwrap();
        assert_eq!(made.len(), 2, "the seed stays and every point gets a copy");
        let start = &sketch["points"][3];
        assert_eq!(
            (&start["id"], &start["fixed"]),
            (&json!("p3"), &json!(true))
        );
        assert!((start["pos"][0].as_f64().unwrap() + 15.0).abs() < 1e-9);
        assert!(start["pos"][1].as_f64().unwrap().abs() < 1e-9);
        assert!(sketch["curves"].as_array().unwrap()[1..]
            .iter()
            .all(|line| line["a"] == 3));
    }

    #[test]
    fn a_reference_off_the_sketch_plane_keeps_fixed_offsets() {
        let pattern = picking(&["point1"], [4.0, 5.0, 20.0]);
        let (made, sketch) = at_picked(&FOUR[..1], &pattern).unwrap();
        assert_eq!(
            made[0]["pattern"],
            json!({"type": "rectangular", "dir1": [0.0, 0.0, 1.0], "count1": "2",
                "spacing1": "3 mm"})
        );
        assert_eq!(sketch["constraints"], json!([]));
    }

    #[test]
    fn places_that_coincide_count_once() {
        let points = [[5.0, 5.0], [90.0, 0.0], [90.0, 0.0]];
        let pattern = picking(&["point1", "point2", "point3"], FIRST);
        assert_eq!(at_picked(&points, &pattern).unwrap().0.len(), 1);
    }

    #[test]
    fn point_patterns_that_cannot_be_placed_say_why() {
        let mut unplaced = picking(&["point1", "point2"], FIRST);
        unplaced["reference"] = Value::Null;
        for (pattern, reason) in [
            (unplaced, "no stated position"),
            (
                picking(&["point1", "edge"], FIRST),
                "not a point of its sketch",
            ),
            (
                picking(&["point1", "absent"], FIRST),
                "are not in its sketch",
            ),
            (picking(&["point1"], FIRST), "adds no instance"),
        ] {
            let refused = at_picked(&FOUR, &pattern).unwrap_err();
            assert!(refused.contains(reason), "{reason}: {refused}");
            assert!(!refused.contains("hole"), "{refused}");
        }
        let many: Vec<[f64; 2]> = (0..300).map(|n| [f64::from(n), 0.0]).collect();
        let ids: Vec<String> = (1..=many.len()).map(|n| format!("point{n}")).collect();
        let picks: Vec<&str> = ids.iter().map(String::as_str).collect();
        assert!(at_picked(&many, &picking(&picks, FIRST))
            .unwrap_err()
            .contains("more than 256 picked points"));

        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_54_0;
        ctx.feature_names
            .insert("block".to_owned(), "Block".to_owned());
        let refused = map(
            &json!({"id": "copies"}),
            &json!({"seeds": [{"kind": "feature", "value": "block"}],
                "pattern": picking(&["point1"], FIRST)}),
            &mut ctx,
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(
            refused.contains("need SolidCraft 0.69 or newer"),
            "{refused}"
        );
    }

    #[test]
    fn a_pattern_of_a_split_extrude_repeats_both_halves() {
        let wire = Value::Null;
        let definition = json!({"seeds": [{"kind": "feature", "value": "slot"}],
            "pattern": {"kind": "linear", "direction": {"x": 1.0, "y": 0.0, "z": 0.0},
                "spacing": 20.0, "count": 3, "omitted_instances": [], "symmetric": false}});
        let halves = ["Slot (first side)".to_owned(), "Slot".to_owned()];
        for (operations, accepted) in [(["cut", "cut"], true), (["new_body", "join"], false)] {
            let mut ctx = Context::testing(&wire);
            ctx.feature_names.insert("slot".into(), "Slot".into());
            ctx.pattern_features.insert("slot".into(), halves.to_vec());
            let mut preceding: Vec<Value> = halves
                .iter()
                .zip(operations)
                .map(|(name, operation)| {
                    json!({"type": "extrude", "name": name, "operation": operation})
                })
                .collect();
            let feature = json!({"id": "copies", "name": "Copies"});
            let mapped = map(&feature, &definition, &mut ctx, &mut preceding);
            if accepted {
                assert_eq!(mapped.unwrap()["features"], json!(halves));
            } else {
                let why = mapped.unwrap_err();
                assert!(
                    why.contains("two-sided extrude that makes a new body"),
                    "{why}"
                );
            }
        }
    }

    #[test]
    fn a_pattern_of_a_revolve_over_several_sketches_repeats_cuts_but_no_new_body() {
        let wire = Value::Null;
        let definition = json!({"seeds": [{"kind": "feature", "value": "ring"}],
            "pattern": {"kind": "linear", "direction": {"x": 1.0, "y": 0.0, "z": 0.0},
                "spacing": 20.0, "count": 3, "omitted_instances": [], "symmetric": false}});
        let sweeps = ["Ring (sketch 1)".to_owned(), "Ring".to_owned()];
        for (operations, accepted) in [(["cut", "cut"], true), (["new_body", "join"], false)] {
            let mut ctx = Context::testing(&wire);
            ctx.feature_names.insert("ring".into(), "Ring".into());
            ctx.pattern_features.insert("ring".into(), sweeps.to_vec());
            let mut preceding: Vec<Value> = sweeps
                .iter()
                .zip(operations)
                .map(|(name, operation)| {
                    json!({"type": "revolve", "name": name, "operation": operation})
                })
                .collect();
            let feature = json!({"id": "copies", "name": "Copies"});
            let mapped = map(&feature, &definition, &mut ctx, &mut preceding);
            if accepted {
                assert_eq!(mapped.unwrap()["features"], json!(sweeps));
            } else {
                let why = mapped.unwrap_err();
                assert!(why.contains("a new body from several sketches"), "{why}");
            }
        }
    }

    #[test]
    fn linear_patterns_become_rectangular() {
        let linear = json!({"kind": "linear", "direction": {"x": 2.0, "y": 0.0, "z": 0.0}, "spacing": 20.0, "count": 3, "second": {"direction": {"x": 0.0, "y": 1.0, "z": 0.0}, "spacing": 15.0, "count": 2, "symmetric": false}, "omitted_instances": [], "symmetric": false});
        assert_eq!(
            layout(Some(&linear)).unwrap(),
            json!({"type": "rectangular", "dir1": [1.0, 0.0, 0.0], "count1": "3",
                   "spacing1": "20 mm", "dir2": [0.0, 1.0, 0.0], "count2": "2",
                   "spacing2": "15 mm"})
        );
        let mut skipping = linear.clone();
        skipping["omitted_instances"] = json!([[1, 1], [2, 0]]);
        assert_eq!(
            layout(Some(&skipping)).unwrap_err(),
            "patterns that skip grid positions are not supported yet: SolidCraft's rectangular pattern fills the whole grid (2 skipped)"
        );
        skipping["omitted_instances"] = json!([]);
        assert_eq!(layout(Some(&skipping)), layout(Some(&linear)));
    }

    #[test]
    fn symmetric_directions_are_centered_on_the_original() {
        let mut symmetric = json!({"kind": "linear", "direction": {"x": -1.0, "y": 0.0, "z": 0.0},
            "spacing": 2.0, "count": 4, "symmetric": true,
            "second": {"direction": {"x": 0.0, "y": 1.0, "z": 0.0}, "spacing": 3.0, "count": 3,
                "symmetric": true}});
        assert_eq!(
            layout(Some(&symmetric)).unwrap(),
            json!({"type": "rectangular", "dir1": [-1.0, 0.0, 0.0], "count1": "4",
                   "spacing1": "2 mm", "alignment": "center", "dir2": [0.0, 1.0, 0.0],
                   "count2": "3", "spacing2": "3 mm", "alignment2": "center"})
        );
        symmetric["symmetric"] = json!(false);
        symmetric["second"]["symmetric"] = json!(false);
        let one_sided = layout(Some(&symmetric)).unwrap();
        assert!(one_sided.get("alignment").is_none() && one_sided.get("alignment2").is_none());

        let stage = |x: f64, y: f64, symmetric: bool| {
            json!({"pattern": {"kind": "linear", "direction": {"x": x, "y": y, "z": 0.0},
                "spacing": 2.0, "count": 3, "symmetric": symmetric}})
        };
        let composite = json!({"kind": "composite",
            "stages": [stage(1.0, 0.0, false), stage(0.0, 1.0, true)]});
        assert_eq!(
            layout(Some(&composite)).unwrap(),
            json!({"type": "rectangular", "dir1": [1.0, 0.0, 0.0], "count1": "3",
                   "spacing1": "2 mm", "dir2": [0.0, 1.0, 0.0], "count2": "3",
                   "spacing2": "2 mm", "alignment2": "center"})
        );
    }

    #[test]
    fn circular_patterns_keep_their_span_and_total_count() {
        let circular = |angle: f64, count: u32| {
            json!({"kind": "circular",
            "axis_origin": {"x": 0.0, "y": 0.0, "z": 0.0},
            "axis_dir": {"x": 0.0, "y": 0.0, "z": 2.0}, "angle": angle, "count": count})
        };
        for (angle, expected) in [
            (TAU / 4.0, "90 deg"),
            (TAU / 2.0, "180 deg"),
            (TAU, "360 deg"),
            (TAU + FULL_TURN / 2.0, "360 deg"),
            (TAU * 1.25, "450 deg"),
        ] {
            for count in [1, 2, 3, 6] {
                assert_eq!(
                    layout(Some(&circular(angle, count))).unwrap(),
                    json!({"type": "circular", "origin": [0.0, 0.0, 0.0],
                        "axis": [0.0, 0.0, 1.0], "count": count.to_string(), "angle": expected})
                );
            }
        }
        for angle in [0.0, -1.0, f64::MAX] {
            assert_eq!(
                layout(Some(&circular(angle, 3))).unwrap_err(),
                "its angle is malformed"
            );
        }
        assert!(layout(Some(&circular(TAU / 4.0, 0))).is_err());
        assert!(layout(Some(&json!({"kind": "linear", "spacing": 1.0, "count": 2, "omitted_instances": [], "symmetric": false}))).is_err());
    }
    #[test]
    fn a_whole_turn_keeps_every_instance_and_a_first_to_last_turn_repeats_the_seed() {
        let axis = json!({"x": 0.0, "y": 0.0, "z": 1.0});
        let origin = json!({"x": 0.0, "y": 0.0, "z": 0.0});
        // Six instances spread over the whole turn are 60 degrees apart.
        let spread = json!({"kind": "circular", "axis_origin": origin, "axis_dir": axis,
            "angle": TAU, "count": 6});
        assert!(!repeated_endpoint(Some(&spread)));
        let mapped = layout(Some(&spread)).unwrap();
        assert_eq!(mapped["count"], "6");
        assert_eq!(mapped["angle"], "360 deg");
        // Six from the first to the last over a turn are 72 degrees apart, and the sixth is
        // on the seed. A source that means the spread above must not state this.
        let angles: Vec<f64> = (0..6_u32).map(|i| TAU / 5.0 * f64::from(i)).collect();
        let ends = json!({"kind": "circular_angles", "axis_origin": origin, "axis_dir": axis,
            "angles": angles});
        assert!(repeated_endpoint(Some(&ends)));
        let mapped = layout(Some(&ends)).unwrap();
        assert_eq!(mapped["count"], "5");
        assert_eq!(mapped["angle"], "360 deg");
    }

    #[test]
    fn patterns_cadmpeg_does_not_decode_say_so() {
        let model = json!({});
        let reason = |definition: Value| {
            let mut ctx = Context::testing(&model);
            map(
                &json!({"name": "Pattern"}),
                &definition,
                &mut ctx,
                &mut Vec::new(),
            )
            .unwrap_err()
        };
        assert_eq!(
            reason(json!({"seeds": [], "pattern": {"kind": "unresolved", "form": "linear"}})),
            "cadmpeg does not decode what it repeats or how yet"
        );
        assert_eq!(
            reason(json!({"seeds": [], "pattern": {"kind": "linear"}})),
            "it patterns nothing: cadmpeg supplied no seed features or bodies; resolving the pattern operands is not supported yet"
        );
        // A resolved mirror plane does not identify the geometry to repeat.
        assert_eq!(
            reason(json!({"seeds": [], "pattern": {"kind": "mirror",
                "plane": {"kind": "datum", "value": "plane:1"}}})),
            "it patterns nothing: cadmpeg supplied no seed features or bodies; resolving the pattern operands is not supported yet"
        );
        assert_eq!(
            reason(
                json!({"seeds": [{"kind": "faces", "value": {"kind": "native", "value": "n"}}],
                "pattern": {"kind": "circular"}})
            ),
            "patterns of faces are not supported yet: SolidCraft patterns repeat whole features or bodies"
        );
        assert_eq!(
            layout(Some(&json!({"kind": "unresolved", "form": "mirror"}))).unwrap_err(),
            "cadmpeg does not decode its mirror pattern layout yet"
        );
    }
}

#[cfg(test)]
mod multiple_sweep_tests {
    use super::*;

    #[test]
    fn patterns_and_mirrors_expand_the_complete_source_feature() {
        for pattern in [
            json!({"kind":"linear","direction":{"x":1.0,"y":0.0,"z":0.0},"spacing":4.0,"count":3,"symmetric":false,"omitted_instances":[]}),
            json!({"kind":"mirror","plane_origin":{"x":0.0,"y":0.0,"z":0.0},"plane_normal":{"x":1.0,"y":0.0,"z":0.0}}),
        ] {
            let wire = Value::Null;
            let mut ctx = Context::testing(&wire);
            ctx.feature_names.insert("source".into(), "Sweep".into());
            ctx.pattern_features
                .insert("source".into(), vec!["First sweep".into(), "Sweep".into()]);
            let result = map(
                &json!({"id":"copies","name":"Copies"}),
                &json!({"seeds":[{"kind":"feature","value":"source"}],"pattern":pattern}),
                &mut ctx,
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(
                result.get("features"),
                Some(&json!(["First sweep", "Sweep"]))
            );
        }
    }
}
