//! A typed design-layer thin extrusion, mapped from the typed record.
//!
//! The model-history row of the same feature is read for two things only, both resolved by the
//! projection that solid extrudes use: the boundaries of picked sketch regions, and a start
//! away from the profile plane. Its curve profile, span, direction and Boolean can differ from
//! what the typed record states, so those come from the record. No native-format options cross
//! the writer seam.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use super::Context;

/// A thin extrusion read from its typed record.
pub(super) struct Thin {
    /// The sketch the picked curves belong to.
    pub sketch: String,
    /// The SolidCraft `thin` block: curves, side and thickness.
    pub thin: Value,
    /// The extrusion in the model-history row shape the extrude mapper reads, built from
    /// the typed record alone.
    pub definition: Value,
    /// The parameter expression of a nonzero start offset, when the typed start amount is
    /// bound to a parameter the history writes.
    pub start_expression: Option<String>,
    /// The parameter expression of a blind distance, likewise.
    pub distance_expression: Option<String>,
    /// The wall of a picked region with a hole takes one side or two unequal offsets, which
    /// the source does not state for each boundary: only the stored bodies can prove it.
    pub prove_sides: bool,
}

/// A typed piece this mapping does not handle, by name.
fn refusal(field: &str) -> String {
    format!(
        "the typed thin extrusion's {field} is not supported yet; this thin extrude is not supported yet"
    )
}

/// A typed extrusion read up to, and not including, mapping its curves.
struct Typed {
    sketch: String,
    entities: Vec<Value>,
    definition: Value,
    start_expression: Option<String>,
    distance_expression: Option<String>,
    /// Whether a picked region has a hole.
    holed: bool,
}

/// A typed dimension: its value in the design's units, and the name and negation of the
/// parameter it is bound to, when the history writes that parameter.
struct Dim {
    value: f64,
    bound: Option<(String, bool)>,
}

fn dimension(ctx: &Context, dimension: Option<&Value>) -> Option<Dim> {
    let dimension = dimension?;
    let payload = dimension.get("value");
    let negated = match dimension.get("kind").and_then(Value::as_str)? {
        "literal" => {
            return payload
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .map(|value| Dim { value, bound: None })
        }
        "parameter" => false,
        "negated" => true,
        _ => return None,
    };
    let id = payload?.as_str()?;
    let mut rows = ctx
        .design
        .get("parameters")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("id").and_then(Value::as_str) == Some(id));
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let value = row
        .pointer("/value/value")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())?;
    let name = row
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| ctx.params.values().any(|written| written == name))
        .map(str::to_owned);
    Some(Dim {
        value: if negated { -value } else { value },
        bound: name.map(|name| (name, negated)),
    })
}

/// The non-construction curves of a sketch, by id.
fn sketch_curves(ctx: &Context, sketch: &str) -> Vec<Value> {
    ctx.arena("sketch_entities")
        .iter()
        .filter(|entity| {
            entity.get("sketch").and_then(Value::as_str) == Some(sketch)
                && entity.get("construction").and_then(Value::as_bool) == Some(false)
                && entity
                    .pointer("/geometry/kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| !matches!(kind, "point" | "reference_line"))
        })
        .filter_map(|entity| entity.get("id").cloned())
        .collect()
}

pub(super) fn map(feature: &Value, ctx: &Context) -> Result<Option<Thin>, String> {
    let Some(id) = feature.get("id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let mut records = ctx
        .design
        .get("features")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|f| f.get("id").and_then(Value::as_str) == Some(id));
    let Some(record) = records.next() else {
        return Ok(None);
    };
    // Readers can supply typed design records beside ordinary model history.
    // Only an explicit thin output needs this bridge; other records leave
    // the model projection's mapping and refusal reason in control.
    if record
        .pointer("/definition/operation/value/output/body/kind")
        .and_then(Value::as_str)
        != Some("thin")
    {
        return Ok(None);
    }
    if records.next().is_some() {
        return Err(refusal("feature identity (duplicate records)"));
    }
    let op = record
        .pointer("/definition/operation")
        .ok_or_else(|| refusal("operation"))?;
    if op.get("kind").and_then(Value::as_str) != Some("extrude") {
        return Err(refusal("operation kind"));
    }
    let design = op.get("value").ok_or_else(|| refusal("operation value"))?;
    let body = design
        .pointer("/output/body")
        .ok_or_else(|| refusal("output body"))?;
    if body.get("kind").and_then(Value::as_str) != Some("thin") {
        return Err(refusal("output body kind"));
    }
    if !crate::VersionGate::ThinExtrude.supported(ctx.target_version) {
        return Err(
            "thin extrudes need SolidCraft 0.44 or newer; kept the final geometry".to_owned(),
        );
    }
    let typed = typed_extrusion(design, feature, ctx)?;
    if body.get("ends").is_some() || body.get("corner_round").is_some() {
        return Err("thin-wall end and corner treatments are not supported yet".to_owned());
    }
    let mapped = ctx
        .sketches
        .get(&typed.sketch)
        .ok_or("the thin extrude sketch is not mapped yet")?;
    let mut curves = Vec::new();
    for entity in &typed.entities {
        let curve = mapped
            .curve(entity.as_str().ok_or_else(|| refusal("profile/curves"))?)
            .ok_or("the thin extrude curve is not mapped yet")?;
        curves.extend(curve.ids());
    }
    if curves.is_empty() {
        return Err("the thin extrude selects no curves".to_owned());
    }
    let thickness = body.get("thickness").ok_or_else(|| refusal("thickness"))?;
    let mut thin = json!({"curves":curves});
    let fields = thin.as_object_mut().ok_or_else(|| refusal("output body"))?;
    fields.extend(wall(ctx, body)?);
    let symmetric = thickness.get("kind").and_then(Value::as_str) == Some("symmetric");
    Ok(Some(Thin {
        prove_sides: typed.holed && !symmetric,
        sketch: typed.sketch,
        thin,
        definition: typed.definition,
        start_expression: typed.start_expression,
        distance_expression: typed.distance_expression,
    }))
}

/// The `side` and thickness fields of a thin body's one wall. A span that starts away from the
/// sketch plane can state a second wall, `start`, for its other side; SolidCraft has one wall
/// for the whole sweep, so the two have to be equal.
fn wall(ctx: &Context, body: &Value) -> Result<Map<String, Value>, String> {
    let thickness = body.get("thickness").ok_or_else(|| refusal("thickness"))?;
    let fields = wall_fields(ctx, thickness)?;
    if let Some(start) = body.get("start") {
        if wall_fields(ctx, start)? != fields {
            return Err(refusal(
                "thickness (a different wall on each side of the sketch plane)",
            ));
        }
    }
    Ok(fields)
}

fn wall_fields(ctx: &Context, thickness: &Value) -> Result<Map<String, Value>, String> {
    let mm = |value: Option<&Value>, positive: bool| -> Result<String, String> {
        let value = dimension(ctx, value)
            .map(|dim| dim.value)
            .filter(|v| if positive { *v > 0.0 } else { *v >= 0.0 })
            .ok_or("the thin-wall thickness has no supported length")?;
        Ok(format!("{value} mm"))
    };
    let mut fields = Map::new();
    match thickness.get("kind").and_then(Value::as_str) {
        Some("symmetric") => {
            fields.insert("thickness".into(), json!(mm(thickness.get("value"), true)?));
        }
        Some("one_side") => {
            let side = thickness
                .pointer("/value/side/kind")
                .and_then(Value::as_str)
                .ok_or("the thin-wall side is not resolved")?;
            // SolidCraft's two one-sided walls are side1 (inside) and side2 (outside); along
            // an open chain they are the left and right of its direction. The rebuilt body is
            // checked against the stored one, so a wall on the wrong side does not pass.
            fields.insert("side".into(), json!(thin_side(side)?));
            fields.insert(
                "thickness".into(),
                json!(mm(thickness.pointer("/value/value"), true)?),
            );
        }
        Some("offsets") => {
            fields.insert("side".into(), json!("two_sides"));
            fields.insert(
                "thickness".into(),
                json!(mm(thickness.pointer("/value/inside"), false)?),
            );
            fields.insert(
                "thickness2".into(),
                json!(mm(thickness.pointer("/value/outside"), false)?),
            );
        }
        _ => return Err("this thin-wall thickness is not supported yet".to_owned()),
    }
    Ok(fields)
}

/// Reads the typed extrusion's profile, span, direction and Boolean. Each part the typed
/// record states is used as stated; a part that is not supported is refused by name.
/// `row` is the feature's model-history row.
fn typed_extrusion(design: &Value, row: &Value, ctx: &Context) -> Result<Typed, String> {
    for field in ["draft", "fit", "outside", "sheet_cut", "loops"] {
        if design.get(field).is_some() {
            return Err(refusal(&format!("options.{field}")));
        }
    }
    // `native_options` holds decoder-side details; no key of it feeds the thin output below.
    // Only an end offset without its side blocks the mapping, where the span is read.
    if design
        .get("source_settings")
        .and_then(Value::as_object)
        .is_none_or(|v| !v.is_empty())
    {
        return Err(refusal("options.source_settings"));
    }
    let moved_start = match design.pointer("/origin/kind").and_then(Value::as_str) {
        Some("profile_plane") => None,
        Some(kind) => Some(projected_start(row, kind)?),
        None => return Err(refusal("start/origin")),
    };
    if design.pointer("/direction/kind").and_then(Value::as_str) != Some("profile_normal") {
        return Err(refusal("direction kind"));
    }
    let mut reversed = design
        .pointer("/direction/reversed")
        .filter(|r| r.get("kind").and_then(Value::as_str) == Some("literal"))
        .and_then(|r| r.get("value"))
        .and_then(Value::as_bool)
        .ok_or_else(|| refusal("direction reversed"))?;

    // Profile: the sketch curves the picks denote.
    let mut holed = false;
    let (sketch, entities) = match typed_profile(design.get("profile")) {
        TypedProfile::Curves(curves) => {
            let mut sketches = BTreeSet::new();
            let mut seen = BTreeSet::new();
            for curve in &curves {
                let name = curve.as_str().ok_or_else(|| refusal("profile/curves"))?;
                let row = ctx
                    .arena("sketch_entities")
                    .iter()
                    .find(|row| row.get("id").and_then(Value::as_str) == Some(name))
                    .ok_or_else(|| refusal("profile/curves"))?;
                sketches.insert(row.get("sketch").and_then(Value::as_str).unwrap_or(""));
                seen.insert(name);
            }
            let mut sketches = sketches.into_iter();
            match (sketches.next(), sketches.next()) {
                (Some(sketch), None) if !sketch.is_empty() && seen.len() == curves.len() => {
                    (sketch.to_owned(), curves)
                }
                _ => return Err(refusal("profile/curves")),
            }
        }
        TypedProfile::Sketch(name) => {
            let curves = sketch_curves(ctx, &name);
            if curves.is_empty() {
                return Err(refusal("profile/curves"));
            }
            (name, curves)
        }
        TypedProfile::Region => {
            let (sketch, curves, hole) = picked_regions(design, row, ctx)?;
            holed = hole;
            (sketch, curves)
        }
        TypedProfile::Other => return Err(refusal("profile kind")),
    };

    // Span. Heights are along the typed direction; a start amount is where the span
    // begins behind the profile plane, as in the model-history projection of the same span.
    let span = design.get("span").ok_or_else(|| refusal("span"))?;
    let mut start_amount: Option<Dim> = None;
    let mut distance_expression = None;
    let mut blind = |length: &Dim| -> Value {
        if let Some((name, false)) = &length.bound {
            distance_expression = Some(name.clone());
        }
        json!({"termination":{"kind":"blind","length":length.value}})
    };
    let extent = match span.get("kind").and_then(Value::as_str) {
        Some("symmetric") => {
            let amount = dimension(ctx, span.get("amount"))
                .filter(|d| d.value > 0.0)
                .ok_or_else(|| refusal("span amount"))?;
            let total = match span.get("measure").and_then(Value::as_str) {
                Some("total") => amount.value,
                Some("per_side") if (2.0 * amount.value).is_finite() => 2.0 * amount.value,
                _ => return Err(refusal("span measure")),
            };
            // A per-side amount has no parameter holding the total.
            let total = Dim {
                value: total,
                bound: amount
                    .bound
                    .filter(|_| span.get("measure").and_then(Value::as_str) == Some("total")),
            };
            json!({"kind":"symmetric","side":blind(&total)})
        }
        Some("between") => {
            match span.pointer("/start/kind").and_then(Value::as_str) {
                Some("at_origin") => {}
                Some("amount") => {
                    let amount = dimension(ctx, span.pointer("/start/value"))
                        .filter(|d| d.value != 0.0)
                        .ok_or_else(|| refusal("span start amount"))?;
                    start_amount = Some(amount);
                }
                _ => return Err(refusal("span start")),
            }
            let end = span.get("end").ok_or_else(|| refusal("span end"))?;
            let side = match end.get("kind").and_then(Value::as_str) {
                Some("amount") => {
                    if start_amount.is_some() {
                        return Err(refusal("span start amount with an amount end"));
                    }
                    let length = dimension(ctx, end.get("value"))
                        .filter(|d| d.value != 0.0)
                        .ok_or_else(|| refusal("span end amount"))?;
                    // A negative end runs against the direction.
                    if length.value < 0.0 {
                        reversed = !reversed;
                    }
                    let magnitude = Dim {
                        value: length.value.abs(),
                        bound: length.bound.filter(|_| length.value > 0.0),
                    };
                    blind(&magnitude)
                }
                Some("through_all") => json!({"termination":{"kind":"through_all"}}),
                // The reader keeps an end offset whose side it cannot tell as an option.
                Some("to_geometry")
                    if design.pointer("/native_options/f3d:Side1Offset").is_some() =>
                {
                    return Err(refusal("span end offset without its side"))
                }
                Some("to_geometry") => json!({"termination":to_geometry_termination(end)?}),
                _ => return Err(refusal("span end kind")),
            };
            json!({"kind":"one_sided","side":side})
        }
        _ => return Err(refusal("span kind")),
    };

    if moved_start.is_some() && start_amount.is_some() {
        return Err(refusal("span start amount with a start/origin of its own"));
    }

    // The start offset along the profile normal: a start amount sits behind the profile
    // plane along the direction.
    let mut start = moved_start.unwrap_or_else(|| json!({"kind":"profile_plane"}));
    let mut start_expression = None;
    if let Some(amount) = &start_amount {
        let sign = if reversed { 1.0 } else { -1.0 }
            * if amount.bound.as_ref().is_some_and(|b| b.1) {
                -1.0
            } else {
                1.0
            };
        // `value` already carries the negation of a negated parameter.
        let offset = if reversed {
            amount.value
        } else {
            -amount.value
        };
        start = json!({"kind":"offset_profile_plane","offset":offset});
        if let Some((name, _)) = &amount.bound {
            start_expression = Some(if sign > 0.0 {
                name.clone()
            } else {
                format!("-{name}")
            });
        }
    }

    let op = match design.pointer("/output/boolean") {
        Some(b) if b.get("kind").and_then(Value::as_str) == Some("new_body") => "new_body",
        Some(b) if b.get("kind").and_then(Value::as_str) == Some("apply") => {
            // "all", or a selection cadmpeg could not read: the boolean then applies as the
            // non-thin extrude's does (to the bodies it meets). Picks that each name a body
            // are resolved by the extrude mapper, which refuses picks that name no unique
            // body. Other picks are settled by the model-history projection, from the stored
            // state before the step, as for any extrude.
            if let Some(targets) = b.get("targets") {
                check_targets(targets, row)?;
            }
            match b.pointer("/op/kind").and_then(Value::as_str) {
                Some("join") => "join",
                Some("cut") => "cut",
                Some("intersect") => "intersect",
                _ => return Err(refusal("boolean")),
            }
        }
        _ => return Err(refusal("boolean")),
    };

    let mut definition = json!({
        "profile": {"kind":"planar","value":{"kind":"sketch_entities",
            "value":{"sketch":sketch,"entities":entities}}},
        "direction": {"kind": if reversed {"reversed_profile_normal"} else {"profile_normal"}},
        "start": start,
        "extent": extent,
        "op": op,
    });
    // Bodies the projection followed through the timeline to the steps that made them.
    if let (Some(targets), Some(fields)) = (
        super::operation(row).get("scoped_targets"),
        definition.as_object_mut(),
    ) {
        fields.insert("scoped_targets".into(), targets.clone());
    }
    Ok(Typed {
        sketch,
        entities,
        definition,
        start_expression,
        distance_expression,
        holed,
    })
}

/// Whether the extrude mapper can settle a typed target selection: its picks each name a body,
/// or the model-history row of the step states the list the projection proved. A row the
/// projection could not make is left to its own reason, which says what is missing.
fn check_targets(targets: &Value, row: &Value) -> Result<(), String> {
    if targets.get("kind").and_then(Value::as_str) == Some("all") {
        return Ok(());
    }
    match targets.pointer("/picks/kind").and_then(Value::as_str) {
        Some("unread") => return Ok(()),
        Some("named") => {}
        _ => return Err(refusal("boolean targets")),
    }
    let by_name = targets
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| picks.iter().all(super::extrude::names_a_body));
    let projected = super::operation(row);
    let listed = ["targets", "scoped_targets"]
        .iter()
        .any(|key| projected.get(*key).is_some())
        || projected.get("every_input_body").and_then(Value::as_bool) == Some(true);
    if by_name || listed || projection_reason(row).is_some() {
        return Ok(());
    }
    Err(format!(
        "{}: the model history of the step states no list of bodies proven at its input",
        refusal("boolean targets")
    ))
}

/// Why the projection of the feature's model-history row stopped, when it did.
fn projection_reason(row: &Value) -> Option<&str> {
    super::operation(row)
        .get("projection_reason")
        .and_then(Value::as_str)
}

/// The start of a thin extrusion away from its profile plane, as the projection that solid
/// extrudes use states it. The extrude mapper then maps it like any other extrude's start.
fn projected_start(row: &Value, kind: &str) -> Result<Value, String> {
    let start = super::operation(row).get("start").filter(|start| {
        matches!(
            start.get("kind").and_then(Value::as_str),
            Some("offset_profile_plane" | "from_face" | "from_plane")
        )
    });
    if let Some(start) = start {
        return Ok(start.clone());
    }
    Err(match projection_reason(row) {
        Some(reason) => format!("{}: {reason}", refusal(&format!("start/origin ({kind})"))),
        None => refusal("start/origin"),
    })
}

/// The boundary curves of the picked sketch regions, and whether a region has a hole. The
/// regions are read as the projection that solid extrudes use resolved them. A wall follows
/// whole curves, and no source statement says how walls along a shared edge join.
fn picked_regions(
    design: &Value,
    row: &Value,
    ctx: &Context,
) -> Result<(String, Vec<Value>, bool), String> {
    const SHARED: &str = "the thin extrude picks regions that share an edge, and the source \
        does not state how their walls join; this thin extrude is not supported yet";
    const PARTIAL: &str = "the thin-wall boundary runs along a part of a sketch curve, which is \
        not supported yet; this thin extrude is not supported yet";
    if stated_regions_share_an_edge(design.get("profile")) {
        return Err(SHARED.to_owned());
    }
    let unresolved = || match projection_reason(row) {
        Some(reason) => format!("{}: {reason}", refusal("profile kind (region picks)")),
        None => refusal("profile kind (region picks)"),
    };
    let profile = super::operation(row)
        .get("profile")
        .map(super::profile::planar)
        .ok_or_else(unresolved)?;
    let sketch = profile
        .pointer("/value/sketch")
        .and_then(Value::as_str)
        .ok_or_else(unresolved)?;
    let whole_loop = |index: &Value| super::profile::source_members(ctx, sketch, index);
    // Each region's rings: the outer boundary first, then its holes.
    let mut regions: Vec<Vec<&[Value]>> = Vec::new();
    match profile.get("kind").and_then(Value::as_str) {
        Some("sketch_profiles") => {
            for index in profile
                .pointer("/value/profiles")
                .and_then(Value::as_array)
                .ok_or_else(unresolved)?
            {
                regions.push(vec![whole_loop(index)?]);
            }
        }
        Some("sketch_regions") => {
            for region in profile
                .pointer("/value/regions")
                .and_then(Value::as_array)
                .ok_or_else(unresolved)?
            {
                let (outer, holes) = match region.get("kind").and_then(Value::as_str) {
                    Some("loops") => ("outer", "holes"),
                    Some("trimmed") => ("outer_boundary", "hole_boundaries"),
                    Some("unresolved") => {
                        return Err(region
                            .get("reason")
                            .and_then(Value::as_str)
                            .map_or_else(unresolved, str::to_owned))
                    }
                    _ => return Err(unresolved()),
                };
                let whole = outer == "outer";
                let mut rings = Vec::new();
                let outer = region.get(outer).ok_or_else(unresolved)?;
                let holes = region
                    .get(holes)
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice);
                for boundary in std::iter::once(outer).chain(holes) {
                    rings.push(if whole {
                        // A whole region names its loops in the sketch's table.
                        whole_loop(boundary)?
                    } else {
                        boundary.as_array().ok_or_else(unresolved)?.as_slice()
                    });
                }
                regions.push(rings);
            }
        }
        _ => return Err(unresolved()),
    }
    let stated = stated_regions(design.get("profile"));
    // The source's own holes count too: the projection can state a ring as two whole loops.
    let mut holed = stated.iter().any(|region| {
        region
            .get("holes")
            .and_then(Value::as_array)
            .is_some_and(|holes| !holes.is_empty())
    });
    let mut seen_regions = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut curves = Vec::new();
    for rings in regions {
        let mut names: Vec<Vec<&str>> = Vec::with_capacity(rings.len());
        for ring in &rings {
            let mut ring = ring
                .iter()
                .map(|edge| edge.get("entity").and_then(Value::as_str))
                .collect::<Option<Vec<_>>>()
                .filter(|ring| !ring.is_empty())
                .ok_or_else(unresolved)?;
            ring.sort_unstable();
            names.push(ring);
        }
        // A region picked twice is one region.
        if !seen_regions.insert(names) {
            continue;
        }
        holed |= rings.len() > 1;
        let mut own = BTreeSet::new();
        for edge in rings.into_iter().flatten() {
            if edge.get("parameter_range").is_some() {
                return Err(PARTIAL.to_owned());
            }
            let name = edge
                .get("entity")
                .and_then(Value::as_str)
                .ok_or_else(unresolved)?;
            // Twice in one region is a cut that the boundary runs along and back.
            if !own.insert(name) {
                return Err(PARTIAL.to_owned());
            }
            if !used.insert(name) {
                return Err(SHARED.to_owned());
            }
            curves.push(json!(name));
        }
    }
    if curves.is_empty() {
        return Err(unresolved());
    }
    // A wall along fewer or other regions than the source picks is another shape.
    if stated.len() != seen_regions.len() {
        return Err(refusal(
            "profile kind (the picked regions don't match the resolved ones)",
        ));
    }
    Ok((sketch.to_owned(), curves, holed))
}

/// The different sketch regions the typed record picks, each once.
fn stated_regions(profile: Option<&Value>) -> Vec<&Value> {
    let mut regions: Vec<&Value> = Vec::new();
    for pick in profile
        .and_then(|profile| profile.pointer("/picks/value"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(region) = pick.pointer("/target/value/region") {
            if !regions.contains(&region) {
                regions.push(region);
            }
        }
    }
    regions
}

/// Whether two different picked regions state the same piece of a curve: the same fragment,
/// or a curve that either one takes whole.
fn stated_regions_share_an_edge(profile: Option<&Value>) -> bool {
    // For each curve, the regions before this one that use it, by fragment.
    let mut used: BTreeMap<&str, Vec<(usize, Option<u64>)>> = BTreeMap::new();
    for (index, region) in stated_regions(profile).into_iter().enumerate() {
        let holes = region
            .get("holes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        let edges = region
            .get("outer")
            .into_iter()
            .chain(holes)
            .flat_map(|ring| ring.as_array().into_iter().flatten());
        for edge in edges {
            let Some(name) = edge.get("entity").and_then(Value::as_str) else {
                continue;
            };
            let fragment = edge.pointer("/fragment/index").and_then(Value::as_u64);
            let uses = used.entry(name).or_default();
            if uses.iter().any(|(other, piece)| {
                *other != index && (piece.is_none() || fragment.is_none() || *piece == fragment)
            }) {
                return true;
            }
            uses.push((index, fragment));
        }
    }
    false
}

/// A point or direction as the `{x,y,z}` object the extrude mapper reads; cadmpeg writes
/// these as objects, and a three-number array is taken the same way.
fn xyz(value: Option<&Value>) -> Option<Value> {
    let value = value?;
    let part = |axis: &str, index: usize| -> Option<f64> {
        value
            .get(axis)
            .or_else(|| value.get(index))
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
    };
    Some(json!({"x":part("x", 0)?,"y":part("y", 1)?,"z":part("z", 2)?}))
}

/// The termination an up-to-geometry end names, in the form the extrude mapper reads:
/// `to_face` for a pick of a face entity, `to_plane` for a native pick whose witness is a
/// plane. The design record holds its lengths in the design's units, and the plane is passed on
/// as recorded, as the extrude mapper reads any other plane.
fn to_geometry_termination(end: &Value) -> Result<Value, String> {
    let value = end
        .get("value")
        .ok_or_else(|| refusal("span end geometry"))?;
    for key in ["offset", "extend", "far"] {
        if value.get(key).is_some() {
            return Err(refusal(&format!("span end {key}")));
        }
    }
    let picks = value
        .pointer("/target/picks/value")
        .and_then(Value::as_array)
        .ok_or_else(|| refusal("span end geometry"))?;
    let [pick] = picks.as_slice() else {
        return Err(refusal("span end geometry (needs exactly one pick)"));
    };
    match pick.pointer("/target/kind").and_then(Value::as_str) {
        Some("entity") => {
            let name = pick.pointer("/target/value");
            let face = name
                .and_then(Value::as_str)
                .or_else(|| {
                    name.filter(|n| n.get("kind").and_then(Value::as_str) == Some("face"))
                        .and_then(|n| n.get("value"))
                        .and_then(Value::as_str)
                })
                .ok_or_else(|| refusal("span end target entity (not a face id)"))?;
            Ok(json!({"kind":"to_face","face":{"kind":"faces","value":[face]}}))
        }
        Some("native") => {
            let surface = pick
                .pointer("/witness/surface")
                .ok_or_else(|| refusal("span end target native (no surface witness)"))?;
            if surface.get("kind").and_then(Value::as_str) != Some("plane") {
                return Err(refusal("span end target native (not a plane)"));
            }
            let origin = xyz(surface.get("origin"))
                .ok_or_else(|| refusal("span end target native (plane origin)"))?;
            let normal = xyz(surface.get("normal"))
                .ok_or_else(|| refusal("span end target native (plane normal)"))?;
            Ok(json!({"kind":"to_plane","plane":{"origin":origin,"normal":normal}}))
        }
        Some(kind) => Err(refusal(&format!("span end target {kind}"))),
        None => Err(refusal("span end geometry")),
    }
}

/// What the typed operation's profile picks, by kind.
enum TypedProfile {
    /// Picks of sketch curves.
    Curves(Vec<Value>),
    /// A pick of a whole sketch.
    Sketch(String),
    /// Picks of closed regions.
    Region,
    Other,
}

fn typed_profile(profile: Option<&Value>) -> TypedProfile {
    let Some(profile) = profile else {
        return TypedProfile::Other;
    };
    let picks = (profile.pointer("/at/kind").and_then(Value::as_str) == Some("input")
        && profile.pointer("/picks/kind").and_then(Value::as_str) == Some("named"))
    .then(|| profile.pointer("/picks/value").and_then(Value::as_array))
    .flatten();
    let Some(picks) = picks else {
        return TypedProfile::Other;
    };
    let target = |pick: &Value, kind: &str| -> Option<Value> {
        (pick.pointer("/target/kind").and_then(Value::as_str) == Some(kind))
            .then(|| pick.pointer("/target/value").cloned())
            .flatten()
    };
    if picks
        .iter()
        .any(|p| p.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_region"))
    {
        return TypedProfile::Region;
    }
    if let [only] = picks.as_slice() {
        if let Some(name) = target(only, "sketch").and_then(|v| v.as_str().map(str::to_owned)) {
            return TypedProfile::Sketch(name);
        }
    }
    let curves: Option<Vec<Value>> = picks.iter().map(|p| target(p, "sketch_entity")).collect();
    curves.map_or(TypedProfile::Other, TypedProfile::Curves)
}

/// SolidCraft's side for a one-sided thin wall. Its two one-sided walls are side1 (inside)
/// and side2 (outside); along an open chain they are the left and right of its direction.
/// The rebuilt body is checked against the stored one, so a wall on the wrong side does not
/// pass.
fn thin_side(side: &str) -> Result<&'static str, String> {
    match side {
        "inside" | "left" => Ok("inside"),
        "outside" | "right" => Ok("outside"),
        _ => Err(format!("the thin-wall side {side} is not supported yet")),
    }
}

#[cfg(test)]
mod region_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, construction: bool) -> Value {
        json!({"id":id,"sketch":"synthetic:sketch","construction":construction,
            "geometry":{"kind":"line"}})
    }

    /// A model whose history row says nothing true about the thin feature.
    fn model() -> Value {
        json!({
            "direction":{"kind":"reversed_profile_normal"},
            "start":{"kind":"profile_plane"},
            "extent":{"kind":"one_sided","side":{"termination":{"kind":"blind","length":1}}},
            "op":"new_body",
            "profile":{"kind":"sketch_regions","value":{"sketch":"synthetic:sketch"}},
            "sketch_entities":[line("synthetic:a", false), line("synthetic:b", false),
                line("synthetic:c", false), line("synthetic:x", true)]
        })
    }

    fn curve_picks(ids: &[&str]) -> Value {
        Value::Array(
            ids.iter()
                .map(|id| json!({"target":{"kind":"sketch_entity","value":id}}))
                .collect(),
        )
    }

    /// A native pick whose witness is a plane, as cadmpeg writes an up-to-plane end.
    fn plane_pick() -> Value {
        json!({"target":{"kind":"native","value":{}},"witness":{"curves":[],"surface":{
            "kind":"plane","origin":{"x":0.0,"y":0.0,"z":12.5},
            "normal":{"x":0.0,"y":0.0,"z":1.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0}}}})
    }

    /// An end up to the given picks.
    fn end_at(picks: Value) -> Value {
        json!({"kind":"to_geometry","value":{"target":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":picks},"native":[]}}})
    }

    /// Three open curves, a start amount bound to a parameter, an end up to a face, a join.
    fn operation() -> Value {
        json!({
            "origin":{"kind":"profile_plane"},
            "direction":{"kind":"profile_normal","reversed":{"kind":"literal","value":false}},
            "span":{"kind":"between",
                "start":{"kind":"amount","value":{"kind":"parameter","value":"synthetic:p"}},
                "end":{"kind":"to_geometry","value":{"target":{"at":{"kind":"input"},"picks":{
                    "kind":"named","value":[plane_pick()]},"native":[]}}}},
            "output":{"body":{"kind":"thin","thickness":{"kind":"one_side","value":{
                "side":{"kind":"inside"},"value":{"kind":"literal","value":2}}}},
                "boolean":{"kind":"apply","op":{"kind":"join"},"targets":{"kind":"all"}}},
            "profile":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":curve_picks(&["synthetic:a","synthetic:b","synthetic:c"])}},
            "native_options":{"Side2WallThickness":1}, "source_settings":{}
        })
    }

    fn design_with(operation: &Value) -> Value {
        json!({
            "parameters":[{"id":"synthetic:p","name":"Offset",
                "value":{"kind":"length","value":3.0}}],
            "features":[{"id":"synthetic:feature",
                "definition":{"operation":{"kind":"extrude","value":operation}}}]
        })
    }

    fn typed(operation: &Value) -> Result<Typed, String> {
        typed_beside(operation, &Value::Null)
    }

    /// The typed record read beside the model-history row `row` of the same step.
    fn typed_beside(operation: &Value, row: &Value) -> Result<Typed, String> {
        let model = model();
        let design = design_with(operation);
        let mut ctx = Context::new(&model);
        ctx.design = &design;
        ctx.params.insert("model:p".to_owned(), "Offset".to_owned());
        typed_extrusion(operation, row, &ctx)
    }

    /// A join whose one target the source states only by its own id.
    fn native_target() -> Value {
        let mut operation = operation();
        operation["output"]["boolean"]["targets"] = json!({"kind":"selected",
            "at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native","value":{}},
                    "resolved":[{"kind":"body","value":"synthetic:body"}]}]}});
        operation
    }

    fn row_with(field: &str, value: Value) -> Value {
        json!({"definition":{"kind":"operation",
            "value":{"kind":"extrude","value":{field:value}}}})
    }

    #[test]
    fn a_native_target_passes_when_the_history_row_states_the_proven_list() {
        let operation = native_target();
        // Every body before the step, and only some of them.
        assert!(typed_beside(&operation, &row_with("every_input_body", json!(true))).is_ok());
        let listed = json!({"kind":"historical",
            "value":{"state":"synthetic:state","bodies":["synthetic:body"]}});
        assert!(typed_beside(&operation, &row_with("targets", listed)).is_ok());
        // A list followed through the timeline reaches the extrude mapper.
        let followed = json!({"kind":"bodies","value":["synthetic:body"]});
        let typed =
            typed_beside(&operation, &row_with("scoped_targets", followed.clone())).unwrap();
        assert_eq!(typed.definition["scoped_targets"], followed);
    }

    #[test]
    fn a_native_target_without_a_proven_list_is_refused() {
        let operation = native_target();
        for row in [Value::Null, row_with("op", json!("join"))] {
            let reason = typed_beside(&operation, &row).err().unwrap();
            assert!(reason.contains("boolean targets"), "{reason}");
            assert!(reason.contains("no list of bodies proven"), "{reason}");
        }
        // A row the projection could not make reports its own reason.
        let unmade = row_with("projection_reason", json!("synthetic reason"));
        assert!(typed_beside(&operation, &unmade).is_ok());
    }

    #[test]
    fn two_walls_of_one_sweep_have_to_be_equal() {
        let model = model();
        let ctx = Context::new(&model);
        let one_side = |side: &str, length: f64| {
            json!({"kind":"one_side","value":{"side":{"kind":side},
                "value":{"kind":"literal","value":length}}})
        };
        let body = json!({"thickness":one_side("right", 2.0),"start":one_side("right", 2.0)});
        assert_eq!(wall(&ctx, &body).unwrap()["side"], "outside");
        for start in [one_side("left", 2.0), one_side("right", 3.0)] {
            let body = json!({"thickness":one_side("right", 2.0),"start":start});
            let reason = wall(&ctx, &body).unwrap_err();
            assert!(reason.contains("different wall"), "{reason}");
        }
    }

    #[test]
    fn other_typed_operations_leave_model_history_in_control() {
        let feature = json!({"id": "synthetic:test:feature#extrude"});
        let model = json!({});
        for operation in [
            json!({"kind":"unresolved", "value":{"family":"extrude"}}),
            json!({"kind":"native", "value":{"kind":"synthetic:extrude"}}),
            json!({"kind":"extrude", "value":{"output":{"body":{"kind":"solid"}}}}),
            json!({"kind":"extrude", "value":{"output":{"body":{"kind":"surface"}}}}),
        ] {
            let design = json!({"features":[{
                "id": feature["id"], "definition":{"operation":operation}
            }]});
            let mut ctx = Context::new(&model);
            ctx.design = &design;
            assert!(map(&feature, &ctx).unwrap().is_none(), "{design}");
        }
    }

    #[test]
    fn three_open_curves_with_a_start_amount_an_end_face_and_a_join_map_from_the_typed_record() {
        // The model row (a region, a new body, a one-unit blind span, reversed) is not read.
        let typed = typed(&operation()).unwrap();
        assert_eq!(typed.sketch, "synthetic:sketch");
        assert_eq!(
            typed.entities,
            [
                json!("synthetic:a"),
                json!("synthetic:b"),
                json!("synthetic:c")
            ]
        );
        assert_eq!(
            typed.definition,
            json!({
                "profile":{"kind":"planar","value":{"kind":"sketch_entities","value":{
                    "sketch":"synthetic:sketch",
                    "entities":["synthetic:a","synthetic:b","synthetic:c"]}}},
                "direction":{"kind":"profile_normal"},
                "start":{"kind":"offset_profile_plane","offset":-3.0},
                "extent":{"kind":"one_sided","side":{"termination":{
                    "kind":"to_plane","plane":{
                        "origin":{"x":0.0,"y":0.0,"z":12.5},
                        "normal":{"x":0.0,"y":0.0,"z":1.0}}}}},
                "op":"join"
            })
        );
        // The start amount keeps its parameter.
        assert_eq!(typed.start_expression.as_deref(), Some("-Offset"));
        assert_eq!(typed.distance_expression, None);
    }

    #[test]
    fn an_end_offset_without_its_side_is_refused() {
        let mut op = operation();
        op["native_options"]["f3d:Side1Offset"] =
            json!({"kind":"length","value":{"kind":"literal","value":1.5}});
        let why = typed(&op).map(|_| ()).unwrap_err();
        assert!(why.contains("offset without its side"), "{why}");
        // The option belongs to an end at an object only.
        op["span"]["end"] = json!({"kind":"through_all"});
        assert!(typed(&op).is_ok());
    }

    #[test]
    fn an_entity_face_pick_ends_at_that_face() {
        let mut op = operation();
        op["span"]["end"] = end_at(json!([{"target":{"kind":"entity","value":"synthetic:face"}}]));
        assert_eq!(
            typed(&op).unwrap().definition["extent"]["side"]["termination"],
            json!({"kind":"to_face","face":{"kind":"faces","value":["synthetic:face"]}})
        );
    }

    #[test]
    fn a_reversed_direction_flips_the_start_offset_and_its_expression() {
        let mut operation = operation();
        operation["direction"]["reversed"]["value"] = json!(true);
        let typed = typed(&operation).unwrap();
        assert_eq!(
            typed.definition["direction"]["kind"],
            "reversed_profile_normal"
        );
        assert_eq!(typed.definition["start"]["offset"], json!(3.0));
        assert_eq!(typed.start_expression.as_deref(), Some("Offset"));
    }

    #[test]
    fn blind_and_through_all_spans_and_every_boolean_map() {
        let mut op = operation();
        op["span"] = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"amount","value":{"kind":"parameter","value":"synthetic:p"}}});
        let typed_blind = typed(&op).unwrap();
        assert_eq!(
            typed_blind.definition["extent"],
            json!({"kind":"one_sided","side":{"termination":{"kind":"blind","length":3.0}}})
        );
        assert_eq!(typed_blind.distance_expression.as_deref(), Some("Offset"));
        op["span"]["end"] = json!({"kind":"through_all"});
        assert_eq!(
            typed(&op).unwrap().definition["extent"]["side"]["termination"]["kind"],
            "through_all"
        );
        op["span"] = json!({"kind":"symmetric","measure":"per_side",
            "amount":{"kind":"literal","value":2.0}});
        assert_eq!(
            typed(&op).unwrap().definition["extent"],
            json!({"kind":"symmetric","side":{"termination":{"kind":"blind","length":4.0}}})
        );
        for (boolean, expected) in [
            (json!({"kind":"new_body"}), "new_body"),
            (
                json!({"kind":"apply","op":{"kind":"cut"},"targets":{"kind":"all"}}),
                "cut",
            ),
            (
                json!({"kind":"apply","op":{"kind":"join"},"targets":{"kind":"selected",
                    "at":{"kind":"input"},"picks":{"kind":"unread"}}}),
                "join",
            ),
            (
                json!({"kind":"apply","op":{"kind":"intersect"}}),
                "intersect",
            ),
            (
                json!({"kind":"apply","op":{"kind":"cut"},"targets":{"kind":"selected",
                    "at":{"kind":"input"},"picks":{"kind":"named","value":[
                        {"target":{"kind":"feature_result","value":"synthetic:base"}}]}}}),
                "cut",
            ),
        ] {
            op["output"]["boolean"] = boolean;
            assert_eq!(typed(&op).unwrap().definition["op"], expected);
        }
    }

    #[test]
    fn a_whole_sketch_pick_takes_every_drawn_curve() {
        let mut op = operation();
        op["profile"]["picks"]["value"] =
            json!([{"target":{"kind":"sketch","value":"synthetic:sketch"}}]);
        let typed = typed(&op).unwrap();
        assert_eq!(typed.entities.len(), 3, "the construction line is left out");
    }

    #[test]
    fn unsupported_typed_pieces_refuse_by_name() {
        let two_picks = end_at(json!([plane_pick(), plane_pick()]))["value"].clone();
        let mut offset_end = end_at(json!([plane_pick()]))["value"].clone();
        offset_end["offset"] = json!({"kind":"literal","value":1});
        let mut far_end = end_at(json!([plane_pick()]))["value"].clone();
        far_end["far"] = json!({"kind":"literal","value":true});
        let datum_end = end_at(json!([{"target":{"kind":"datum","value":{}}}]))["value"].clone();
        let curved_end = end_at(json!([{"target":{"kind":"native","value":{}},
            "witness":{"curves":[],"surface":{"kind":"sphere"}}}]))["value"]
            .clone();
        for (pointer, replacement, field) in [
            ("/origin/kind", json!("offset"), "start/origin"),
            ("/direction/kind", json!("vector"), "direction kind"),
            (
                "/direction/reversed",
                json!({"kind":"parameter","value":"p"}),
                "direction reversed",
            ),
            ("/span/end/kind", json!("to_object"), "span end kind"),
            (
                "/span/end/value",
                two_picks,
                "span end geometry (needs exactly one pick)",
            ),
            ("/span/end/value", offset_end, "span end offset"),
            ("/span/end/value", far_end, "span end far"),
            ("/span/end/value", datum_end, "span end target datum"),
            (
                "/span/end/value",
                curved_end,
                "span end target native (not a plane)",
            ),
            ("/span/start/kind", json!("from_face"), "span start"),
            ("/output/boolean/kind", json!("unknown"), "boolean"),
            // Body picks pass here (the extrude mapper resolves them); a rule or a native
            // pick does not.
            (
                "/output/boolean/targets",
                json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named",
                    "value":[{"target":{"kind":"native","value":{}}}]}}),
                "boolean targets",
            ),
            (
                "/output/boolean/targets",
                json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"rule"}}),
                "boolean targets",
            ),
            (
                "/output/boolean/targets",
                json!({"kind":"named"}),
                "boolean targets",
            ),
            ("/profile/picks/value", json!([]), "profile/curves"),
            (
                "/profile/picks/value",
                curve_picks(&["synthetic:missing"]),
                "profile/curves",
            ),
            (
                "/profile/picks/value",
                json!([{"target":{"kind":"sketch_region","value":"r"}}]),
                "profile kind (region picks)",
            ),
            (
                "/source_settings",
                json!({"synthetic":true}),
                "options.source_settings",
            ),
        ] {
            let mut changed = operation();
            *changed.pointer_mut(pointer).unwrap() = replacement;
            let reason = typed(&changed).err().unwrap_or_default();
            assert!(
                reason.contains(&format!(
                    "typed thin extrusion's {field} is not supported yet;"
                )),
                "{pointer}: {reason}"
            );
        }
        // A start amount and an amount end together: the heights are not guessed.
        let mut op = operation();
        op["span"]["end"] = json!({"kind":"amount","value":{"kind":"literal","value":5}});
        let reason = typed(&op).err().unwrap_or_default();
        assert!(
            reason.contains("span start amount with an amount end"),
            "{reason}"
        );
        // Draft is a typed piece with no thin mapping.
        let mut op = operation();
        op["draft"] = json!({});
        assert!(typed(&op)
            .err()
            .unwrap_or_default()
            .contains("options.draft"));
    }

    #[test]
    fn explicit_thin_output_still_checks_its_operation() {
        let feature = json!({"id":"synthetic:test:feature#extrude"});
        let model = json!({});
        let design = json!({"features":[{
            "id":feature["id"], "definition":{"operation":{
                "kind":"unresolved", "value":{"output":{"body":{"kind":"thin"}}}
            }}
        }]});
        let mut ctx = Context::new(&model);
        ctx.design = &design;
        assert!(map(&feature, &ctx)
            .err()
            .unwrap()
            .contains("operation kind is not supported yet"));
    }

    #[test]
    fn one_sided_walls_map_left_and_right_to_solidcraft_sides() {
        assert_eq!(thin_side("left"), Ok("inside"));
        assert_eq!(thin_side("right"), Ok("outside"));
        assert_eq!(thin_side("inside"), Ok("inside"));
        assert_eq!(thin_side("outside"), Ok("outside"));
        assert!(thin_side("middle").is_err());
    }

    #[test]
    fn pairing_is_by_feature_id_not_position() {
        let model = model();
        let extrude = |id: &str, body: Value| {
            let mut op = operation();
            op["output"]["body"] = body;
            json!({"id":id,"definition":{"operation":{"kind":"extrude","value":op}}})
        };
        // operation() starts at a parameter amount; keep its typed parameter table
        // so this test reaches sketch mapping after pairing the feature record.
        let mut design = design_with(&operation());
        design["features"] = json!([
            extrude("synthetic:solid", json!({"kind":"solid"})),
            {"id":"synthetic:sketch-row","definition":{"operation":{"kind":"sketch"}}},
            extrude("synthetic:thin", json!({"kind":"thin","thickness":{"kind":"symmetric",
                "value":{"kind":"literal","value":2}}})),
        ]);
        let mut ctx = Context::new(&model);
        ctx.design = &design;
        // The non-thin neighbor is left to the model projection.
        assert!(map(&json!({"id":"synthetic:solid"}), &ctx)
            .unwrap()
            .is_none());
        // A row with no typed record is left alone.
        assert!(map(&json!({"id":"synthetic:missing"}), &ctx)
            .unwrap()
            .is_none());
        // The thin feature pairs with its own record; the unmapped sketch is what stops it.
        let reason = map(&json!({"id":"synthetic:thin"}), &ctx).err().unwrap();
        assert!(reason.contains("sketch is not mapped yet"), "{reason}");
    }
}
