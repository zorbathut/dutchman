//! Sheet-metal base and contour flanges, and edge flanges on proven input-state edges. Hems are refused
//! with the reason SolidCraft cannot express them.

use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::corner_join::{with_relief, CornerRelief};
use super::profile::profile;
use super::sketch::{cross, dot, number, v3, Shape, P2, V3};
use super::{name, Context};

/// The K-factor of a sheet rule whose source gives none: SolidCraft's own default.
const DEFAULT_K_FACTOR: f64 = 0.44;

/// Adapt the typed CADIR sheet-metal operation to the existing, proven mappers.
/// Native source labels alone never supply construction parameters.
pub(super) fn typed(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &mut [Value],
    report: &mut Report,
) -> Result<super::Mapped, String> {
    let kind = definition.pointer("/kind/kind").and_then(Value::as_str);
    let value = definition.pointer("/kind/value").unwrap_or(&Value::Null);
    if kind == Some("apply_rule") {
        let rule = source_rule(value, ctx)?;
        rule_values(&rule)?;
        // The rule is resolved by identity on each governed feature, rather than
        // leaking a global default across unrelated sheet bodies.
        return Ok(super::Mapped::Nothing);
    }
    let mut legacy = value.clone();
    let rule = if value.get("rule").is_some() {
        Some(source_rule(value, ctx)?)
    } else {
        None
    };
    let defaults = rule.as_ref().map(rule_values).transpose()?;
    match kind {
        Some("wall") => {
            let fields = legacy
                .as_object_mut()
                .ok_or("its sheet wall construction is missing")?;
            if !fields.contains_key("thickness") {
                let thickness = defaults
                    .as_ref()
                    .map(|v| v.0)
                    .ok_or("its sheet thickness and governing rule are not given")?;
                fields.insert("thickness".into(), json!(thickness));
            }
            let side = match value.get("side").and_then(Value::as_str) {
                Some("along") => "forward",
                Some("against") => "reverse",
                Some("symmetric") => "symmetric",
                _ => return Err("its sheet thickness side is not given".into()),
            };
            fields.insert("side".into(), json!(side));
            let mut mapped = base_flange(feature, &legacy, ctx)?;
            if let Some((thickness, radius, factor)) = defaults {
                if let Some(fields) = mapped.as_object_mut() {
                    fields.insert(
                        "rule".into(),
                        json!(ctx.sheet_rule_of(thickness, bendable(radius), factor)),
                    );
                }
            }
            Ok(super::Mapped::Feature(mapped))
        }
        Some("flange") => {
            let fields = legacy
                .as_object_mut()
                .ok_or("its sheet flange construction is missing")?;
            if value.pointer("/width/kind").and_then(Value::as_str) == Some("full") {
                fields.insert("width".into(), json!({"kind":"full_edge"}));
            }
            let position = match value.get("position").and_then(Value::as_str) {
                Some("material_inside") => "inside",
                Some("material_outside") => "material_outside",
                Some("at_edge") => "at_edge",
                Some("tangent_to_side") => "tangent_to_side",
                _ => return Err("its flange bend position is not supported yet".into()),
            };
            fields.insert("bend_position".into(), json!(position));
            match value.get("height_datum").and_then(Value::as_str) {
                Some("outer_sharp") => {
                    fields.insert("height_datum".into(), json!("outer_faces"));
                }
                Some("inner_sharp") => {
                    fields.insert("height_datum".into(), json!("inner_faces"));
                }
                _ => {}
            }
            let radius = number(value.pointer("/bend/radius"))
                .or_else(|| defaults.as_ref().and_then(|v| v.1))
                .ok_or("its flange bend radius and governing rule radius are not given")?;
            if value.pointer("/bend/radius").is_some()
                && value.pointer("/bend/radius_side").and_then(Value::as_str) != Some("inside")
            {
                return Err("its flange radius is not identified as an inside radius".into());
            }
            fields.insert("bend_radius".into(), json!(radius));
            if let Some((thickness, _, factor)) = defaults {
                fields.insert("thickness".into(), json!(thickness));
                if let Some(factor) = factor {
                    fields.insert("neutral_factor".into(), json!(factor));
                }
            }
            edge_flange(feature, &legacy, ctx, preceding, report).map(super::Mapped::Feature)
        }
        _ => Err("this typed sheet-metal construction is not supported yet".into()),
    }
}

fn source_rule(value: &Value, ctx: &Context) -> Result<Value, String> {
    let id = value
        .get("rule")
        .and_then(Value::as_str)
        .ok_or("its governing sheet-metal rule is not given")?;
    ctx.arena("sheet_metal_rules")
        .iter()
        .find(|rule| rule.get("id").and_then(Value::as_str) == Some(id))
        .cloned()
        .ok_or_else(|| "its governing sheet-metal rule is absent from the IR".into())
}

fn rule_values(rule: &Value) -> Result<(f64, Option<f64>, Option<f64>), String> {
    let thickness = number(rule.get("thickness"))
        .filter(|v| *v > 0.0)
        .ok_or("its sheet-metal rule thickness is not given")?;
    let radius = number(rule.pointer("/bend/radius"));
    if radius.is_some()
        && rule.pointer("/bend/radius_side").and_then(Value::as_str) != Some("inside")
    {
        return Err("its sheet-metal rule radius is not identified as an inside radius".into());
    }
    // Never silently substitute SolidCraft defaults for a source bend table or relief.
    if rule.pointer("/bend/relief").is_some_and(|v| !v.is_null()) {
        return Err("this sheet-metal rule relief is not supported yet".into());
    }
    let factor = match rule.pointer("/allowance/kind").and_then(Value::as_str) {
        Some("k_factor") => Some(
            number(rule.pointer("/allowance/value"))
                .filter(|v| (0.0..=1.0).contains(v))
                .ok_or("its sheet-metal rule K-factor is not given")?,
        ),
        None => None,
        _ => return Err("this sheet-metal bend allowance is not supported yet".into()),
    };
    Ok((thickness, radius, factor))
}

/// The bend radius a flat sheet's rule can hold. SolidCraft 0.45 and later refuse a radius of 0, a
/// sharp bend. The sheet itself has no bend, so its rule keeps SolidCraft's own radius then, and a
/// flange that needs the radius of 0 is refused.
fn bendable(radius: Option<f64>) -> Option<f64> {
    radius.filter(|radius| *radius != 0.0)
}

/// Maps a base flange whose operation is `definition`.
pub(super) fn base_flange(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    let (sketch, mut selection) = profile(definition.get("profile"), ctx)?;
    let reference = definition.get("profile").map(super::profile::planar);
    super::profile::keep_holes(reference, &sketch, &mut selection, ctx);
    let sketch = ctx
        .sketches
        .get(&sketch)
        .map(|mapped| mapped.feature)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let thickness = number(definition.get("thickness"))
        .filter(|t| *t > 0.0)
        .ok_or("its thickness is not given")?;
    // SolidCraft grows the sheet along the sketch's normal, or against it when flipped.
    let flip = match definition.get("side").and_then(Value::as_str) {
        None | Some("forward") => false,
        Some("reverse") => true,
        Some(_) => {
            return Err(
                "a base flange thick on both sides of its sketch is not mapped yet".to_owned(),
            )
        }
    };
    let rule =
        if definition.get("bend_radius").is_none() && definition.get("neutral_factor").is_none() {
            ctx.sheet_rule(thickness)
        } else {
            ctx.sheet_rule_of(
                thickness,
                bendable(number(definition.get("bend_radius"))),
                number(definition.get("neutral_factor")),
            )
        };
    let id = ctx.id();
    ctx.builds = true;
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("BaseFlange{id}")),
        "type": "sheet_base",
        "suppressed": false,
        "sketch": sketch,
        "profiles": selection,
        "rule": rule,
    });
    if let (true, Some(fields)) = (flip, out.as_object_mut()) {
        fields.insert("flip".to_owned(), Value::Bool(true));
    }
    // Name the body the sheet makes so a later through-all cut has something to cut.
    if let Some(fields) = out.as_object_mut() {
        if let Some(names) = super::extrude::body_names(feature, ctx, "new_body") {
            fields.insert("body_names".to_owned(), json!(names));
        }
    }
    Ok(out)
}

/// Maps a contour flange: an open chain of sketch lines and arcs swept along the sketch's
/// normal into a sheet, its bends at the chain's corners.
pub(super) fn contour_flange(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    let definition = definition
        .get("construction")
        .ok_or("its contour-flange construction is not given")?;
    let profile = definition
        .get("profile")
        .ok_or("its profile is not given")?;
    let kind = profile
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if kind != "sketch_entities" {
        return Err(format!(
            "a contour flange whose profile is {kind}, not a list of sketch lines and arcs, is not supported yet"
        ));
    }
    let value = profile.get("value").unwrap_or(&Value::Null);
    let sketch_id = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or("reading this profile sketch reference is not supported yet")?;
    let entities = value
        .get("entities")
        .and_then(Value::as_array)
        .filter(|entities| !entities.is_empty())
        .ok_or("its profile entities are malformed")?;
    let sketch = ctx
        .sketches
        .get(sketch_id)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    if definition.get("edges").is_some_and(|v| !v.is_null()) {
        let sketch = sketch.clone();
        return attached_contour(feature, definition, &sketch, entities, ctx, preceding);
    }
    let chain = open_chain(sketch, entities)?;

    let extent = definition.get("extent").ok_or("its extent is not given")?;
    let (low, high) = travel(extent)?;
    // SolidCraft measures a symmetric width from the sketch plane to each side.
    let symmetric = extent.get("kind").and_then(Value::as_str) == Some("symmetric");
    if symmetric && ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err("a symmetric contour flange is not supported yet for this SolidCraft version; choose SolidCraft 0.69.0 or newer".to_owned());
    }
    let low = if symmetric { 0.0 } else { low };
    let length = high - low;
    let direction = v3(definition.get("direction")).ok_or("its travel direction is not given")?;
    let norm = dot(direction, direction).sqrt();
    if norm < 1e-9 {
        return Err("its travel direction is not given".to_owned());
    }
    let along = dot(direction, sketch.normal) / norm;
    if along.abs() < 1.0 - 1e-6 {
        return Err("a contour flange oblique to its sketch is not supported yet".to_owned());
    }
    // The signed length runs from the profile plane along the stated direction.
    let reverse = !symmetric && length * along < 0.0;
    let flip = match definition.get("side").and_then(Value::as_str) {
        // SolidCraft puts the sheet to the right of the chain's travel by default.
        Some("right") => false,
        Some("left") => true,
        Some("centered") => {
            return Err(
                "a contour flange centered on its profile is not supported yet; SolidCraft puts the sheet on one side"
                    .to_owned(),
            )
        }
        _ => return Err("the side of its profile the sheet lies on is not given".to_owned()),
    };
    let thickness = number(definition.get("thickness"))
        .filter(|t| *t > 0.0)
        .ok_or("its thickness is not given")?;
    let radius = number(definition.get("inside_radius"))
        .filter(|r| *r >= 0.0)
        .ok_or("its inside bend radius is not given")?;
    let k_factor = number(definition.get("neutral_factor"));
    // SolidCraft sweeps two different widths only from one end, so such a flange starts from a
    // copy of the profile on the plane where the width begins.
    let copied = if low == 0.0 {
        None
    } else {
        let origin = [0, 1, 2].map(|i| {
            let at = |v: &V3| v.get(i).copied().unwrap_or(0.0);
            at(&sketch.origin) + at(&direction) / norm * low
        });
        Some(profile_copy(sketch, origin, preceding)?)
    };
    let mut sketch = sketch.feature;
    if let Some(mut copy) = copied {
        sketch = ctx.id();
        if let Some(fields) = copy.as_object_mut() {
            fields.insert("id".to_owned(), json!(sketch));
        }
        ctx.extra.push(copy);
        ctx.topological_replay_required = true;
    }
    let rule = ctx.sheet_rule_of(thickness, Some(radius), k_factor);
    let id = ctx.id();
    ctx.builds = true;
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("ContourFlange{id}")),
        "type": "sheet_contour",
        "suppressed": false,
        "sketch": sketch,
        "curves": chain,
        "distance": format!("{} mm", super::helpers::clean(length.abs())),
        "rule": rule,
    });
    if let Some(fields) = out.as_object_mut() {
        if flip {
            fields.insert("flip".to_owned(), Value::Bool(true));
        }
        if reverse {
            fields.insert("reverse".to_owned(), Value::Bool(true));
        }
        if symmetric {
            fields.insert("symmetric".to_owned(), Value::Bool(true));
        }
    }
    Ok(out)
}

/// Maps a contour flange attached to edges of the base sheet: one edge flange for each bend of
/// its profile, on every picked edge at once. The first grows from the picked edges and each
/// next one from the end of the flange before it.
fn attached_contour(
    feature: &Value,
    definition: &Value,
    sketch: &super::sketch::Mapped,
    entities: &[Value],
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err("a contour flange attached to an edge is not supported yet for this SolidCraft version; choose SolidCraft 0.69.0 or newer".to_owned());
    }
    let thickness = number(definition.get("thickness"))
        .filter(|t| *t > 0.0)
        .ok_or("its thickness is not given")?;
    let radius = number(definition.get("inside_radius"))
        .filter(|r| *r > 0.0)
        .ok_or("its inside bend radius is not given")?;
    let mut right = match definition.get("side").and_then(Value::as_str) {
        Some("right") => true,
        Some("left") => false,
        _ => return Err("the side of its profile the sheet lies on is not given".to_owned()),
    };
    let base = base_edges(ctx, preceding, true).map_err(|why| {
        why.replacen("an attached plate", "an attached contour flange", 1)
            .replacen("an edge flange", "an attached contour flange", 1)
    })?;
    if (thickness - base.thickness).abs() > 1e-6 {
        return Err(
            "its thickness differs from the sheet it is attached to; this is not supported yet"
                .to_owned(),
        );
    }
    let selection = definition
        .get("edges")
        .ok_or("its edge selection is missing")?;
    let picks = if selection.get("kind").and_then(Value::as_str) == Some("stored_edges") {
        let state = stored_state(selection)?;
        let selected = state
            .get("edges")
            .and_then(Value::as_array)
            .ok_or("a flange needs one to four resolved input edges")?;
        prove_picks(&state, selected, &base)?
    } else {
        let (state, selected) = selected_edges(feature, selection, ctx)?;
        prove_picks(&ctx.whole(state), selected, &base)?
    };
    let first = picks
        .first()
        .ok_or("a flange needs one to four resolved input edges")?;
    if picks
        .iter()
        .any(|pick| pick.face == 2 || pick.face != first.face)
    {
        return Err("a contour flange attached to edges of different faces, or to the end of a flange, is not supported yet".to_owned());
    }
    let along = difference(first.ends.1, first.ends.0);
    let length = dot(along, along).sqrt();
    if dot(along, sketch.normal).abs() < (1.0 - 1e-9) * length {
        return Err("an attached contour flange whose profile is not square to its first edge is not supported yet".to_owned());
    }

    let mut corners = Vec::new();
    for (index, (curve, _, from, to)) in walked_chain(sketch, entities)?.into_iter().enumerate() {
        if curve.kind != "line" || !curve.pieces.is_empty() {
            return Err(
                "an attached contour flange whose profile has an arc is not supported yet"
                    .to_owned(),
            );
        }
        let at = |point: usize| {
            sketch
                .points
                .get(point)
                .map(|(_, at)| sketch.world(*at))
                .ok_or("its profile uses a curve whose ends are not known")
        };
        if index == 0 {
            corners.push(at(from)?);
        }
        corners.push(at(to)?);
    }
    let at_edge = |corner: Option<&V3>| {
        corner.and_then(|corner| {
            [first.ends.0, first.ends.1]
                .into_iter()
                .find(|end| near(*corner, *end))
        })
    };
    let start = if let Some(end) = at_edge(corners.first()) {
        end
    } else if let Some(end) = at_edge(corners.last()) {
        // The same sheet, walked away from the edge.
        corners.reverse();
        right = !right;
        end
    } else {
        return Err("an attached contour flange whose profile doesn't start at an end of its first edge is not supported yet".to_owned());
    };
    // The section across the edge: outward from the sheet, and up from the picked face.
    if dot(cross(first.outward, first.rise), sketch.normal) < 0.0 {
        right = !right;
    }
    let section: Vec<P2> = corners
        .iter()
        .map(|corner| {
            let from = difference(*corner, start);
            [dot(from, first.outward), dot(from, first.rise)]
        })
        .collect();
    let bends = section_bends(&section, right, thickness, radius)?;

    // The comparison with the original decides whether the picked edges meet the same way.
    ctx.topological_replay_required = true;
    ctx.builds = true;
    let title = name(feature).map(str::to_owned);
    let mut out = Value::Null;
    let count = bends.len();
    for (index, bend) in bends.into_iter().enumerate() {
        let id = ctx.id();
        let title = title
            .clone()
            .unwrap_or_else(|| format!("ContourFlange{id}"));
        let title = if index + 1 == count {
            title
        } else {
            format!("{title} (bend {})", index + 1)
        };
        let [u, v] = bend.pick;
        let edges: Vec<V3> = picks
            .iter()
            .map(|pick| {
                let (out, up) = (scale(pick.outward, u), scale(pick.rise, v));
                difference(pick.point, difference(scale(out, -1.0), up))
            })
            .collect();
        let mut flange = json!({
            "id": id,
            "name": title,
            "type": "sheet_flange",
            "suppressed": false,
            "edges": edges,
            "height": format!("{} mm", super::helpers::clean(bend.height)),
            "angle": format!("{} deg", super::helpers::clean(bend.angle.to_degrees())),
            "radius": ctx.bound_parameter(feature, radius).unwrap_or_else(|| format!("{radius} mm")),
            "position": bend.position,
        });
        if let (true, Some(fields)) = (bend.offset != 0.0, flange.as_object_mut()) {
            fields.insert(
                "offset".to_owned(),
                json!(format!("{} mm", super::helpers::clean(bend.offset))),
            );
        }
        if index + 1 == count {
            out = flange;
        } else {
            ctx.extra.push(flange);
        }
    }
    Ok(out)
}

/// One bend of an attached contour flange as SolidCraft's edge flange takes it.
#[derive(Debug)]
struct SectionBend {
    /// A point of the edge it grows from, in the section, on the face inside the bend.
    pick: P2,
    angle: f64,
    /// From where the outer faces meet to the end of the flange.
    height: f64,
    position: &'static str,
    offset: f64,
    /// The straight length after the bend.
    flat: f64,
    /// How much of the straight length before the edge the bend takes.
    taken: f64,
}

/// The bends of a profile whose corners are `corners`, in the section across an edge at the
/// origin of a sheet that lies at u < 0 and -`thickness` < v < 0. `right` puts the flange to
/// the right of its profile.
fn section_bends(
    corners: &[P2],
    mut right: bool,
    thickness: f64,
    radius: f64,
) -> Result<Vec<SectionBend>, String> {
    // Straight parts, with collinear lines as one.
    let mut parts: Vec<(P2, P2, f64)> = Vec::new();
    for pair in corners.windows(2) {
        let [[u, v], to @ [next_u, next_v]] = *pair else {
            continue;
        };
        let (du, dv) = (next_u - u, next_v - v);
        let length = du.hypot(dv);
        if !length.is_finite() || length < 1e-9 {
            return Err("its profile has a line without a length".to_owned());
        }
        let direction = [du / length, dv / length];
        match parts.last_mut() {
            Some((end, [a, b], total))
                if (*a * direction[0] + *b * direction[1]) > 0.0
                    && (*a * direction[1] - *b * direction[0]).abs() < 1e-9 =>
            {
                *end = to;
                *total += length;
            }
            _ => parts.push((to, direction, length)),
        }
    }
    // The sheet before the next bend: its edge, the way it runs, and the way its face with the
    // profile looks. `extension` is how far the profile runs straight on past the edge.
    let mut edge = [0.0, 0.0];
    let mut ahead = [1.0, 0.0];
    let mut up = [0.0, 1.0];
    let mut extension = 0.0;
    let mut parts = parts.into_iter().peekable();
    if let Some((_, [u, v], length)) = parts.peek() {
        if *u > 0.0 && v.abs() < 1e-9 && right {
            extension = *length;
            parts.next();
        }
    }
    if parts.peek().is_none() {
        return Err("an attached contour flange that only extends its sheet, without a bend, is not supported yet".to_owned());
    }
    let mut bends: Vec<SectionBend> = Vec::new();
    for (end, direction, length) in parts {
        let flat = |a: P2, b: P2| {
            let ([au, av], [bu, bv]) = (a, b);
            au * bu + av * bv
        };
        let mut bend = section_bend(
            [flat(direction, ahead), flat(direction, up)],
            length,
            extension,
            right,
            thickness,
            radius,
        )?;
        let room = bends.last().map_or(f64::INFINITY, |last| last.flat);
        if bend.flat < -1e-6 || bend.taken > room + 1e-6 {
            return Err("a line of its profile is too short for the bends at its ends; this is not supported yet".to_owned());
        }
        let [_, below] = bend.pick;
        bend.pick = [edge[0] + below * up[0], edge[1] + below * up[1]];
        bends.push(bend);
        let [u, v] = direction;
        // Away from the material.
        up = if right { [-v, u] } else { [v, -u] };
        edge = end;
        ahead = direction;
        extension = 0.0;
        right = true;
    }
    Ok(bends)
}

/// The bend from a sheet at u < 0 and -`thickness` < v < 0 into a flange whose profile runs
/// `length` along `direction` from (`extension`, 0), with its material on the `right` or left.
fn section_bend(
    direction: P2,
    length: f64,
    extension: f64,
    right: bool,
    thickness: f64,
    radius: f64,
) -> Result<SectionBend, String> {
    let [cos, sin] = direction;
    let angle = sin.abs().atan2(cos);
    if angle < 1e-6 || angle > std::f64::consts::PI - 1e-6 {
        return Err(
            "an attached contour flange that runs flat on or against its sheet is not supported yet"
                .to_owned(),
        );
    }
    // Turned down is turned up seen from the other face, where left and right change places.
    let rising = sin > 0.0;
    let (sin, right) = (sin.abs(), right == rising);
    let start = [extension, if rising { 0.0 } else { -thickness }];
    // The profile is the inner face of a flange that lies to its right, else the outer one.
    let [u, v] = start;
    let (inner, outer) = if right {
        (start, [u + thickness * sin, v - thickness * cos])
    } else {
        ([u - thickness * sin, v + thickness * cos], start)
    };
    // How far along the flange its face meets the sheet's face at height `level`, and where.
    let meets = |[u, v]: P2, level: f64| {
        let run = (level - v) / sin;
        (run, u + run * cos)
    };
    let (inner_run, inner_at) = meets(inner, 0.0);
    let (outer_run, outer_at) = meets(outer, -thickness);
    let height = length - outer_run;
    let setback = radius * (angle / 2.0).tan();
    if !height.is_finite() || !setback.is_finite() || height <= 0.0 {
        return Err("a line of its profile is too short for the bends at its ends; this is not supported yet".to_owned());
    }
    let (position, offset) = if outer_at.abs() < 1e-7 {
        ("inside", 0.0)
    } else if inner_at.abs() < 1e-7 {
        ("material_outside", 0.0)
    } else {
        ("inside", outer_at)
    };
    Ok(SectionBend {
        pick: [0.0, if rising { 0.0 } else { -thickness }],
        angle,
        height,
        position,
        offset,
        flat: length - inner_run - setback,
        taken: setback - inner_at,
    })
}

/// Where a contour flange begins and ends along its travel direction, in mm from the plane of
/// its profile. A single blind length may be negative.
fn travel(extent: &Value) -> Result<(f64, f64), String> {
    let blind = |side: &str| -> Result<f64, String> {
        let side = extent.get(side).ok_or("its extent is malformed")?;
        if number(side.get("draft")).is_some_and(|draft| draft != 0.0) {
            return Err("a drafted contour flange is not supported yet".to_owned());
        }
        match side.pointer("/termination/kind").and_then(Value::as_str) {
            Some("blind") => number(side.pointer("/termination/length"))
                .filter(|length| length.is_finite() && *length != 0.0)
                .ok_or_else(|| "its flange length is not given".to_owned()),
            Some(other) => Err(format!(
                "a contour flange whose length ends {other} is not supported yet; \
                 SolidCraft takes a distance"
            )),
            None => Err("its extent is malformed".to_owned()),
        }
    };
    let (low, high) = match extent.get("kind").and_then(Value::as_str) {
        Some("one_sided") => return Ok((0.0, blind("side")?)),
        Some("symmetric") => {
            let total = blind("side")?;
            (-total / 2.0, total / 2.0)
        }
        Some("two_sided") => (-blind("second")?, blind("first")?),
        Some(other) => {
            return Err(format!(
                "a {other} contour flange is not supported yet; SolidCraft sweeps one distance on one side"
            ))
        }
        None => return Err("its extent is malformed".to_owned()),
    };
    if high <= low {
        return Err("its flange length is not given".to_owned());
    }
    Ok((low, high))
}

/// A copy of the written profile `sketch` on the parallel plane through `origin`: the same
/// curves under the same ids, at their solved positions. The caller gives it an id.
fn profile_copy(
    sketch: &super::sketch::Mapped,
    origin: V3,
    preceding: &[Value],
) -> Result<Value, String> {
    let missing = "its profile sketch is not written yet, so it can't be copied";
    let mut copy = preceding
        .iter()
        .find(|f| f.get("id").and_then(Value::as_u64) == Some(sketch.feature))
        .cloned()
        .ok_or(missing)?;
    let name = copy
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| "Profile".to_owned(), str::to_owned);
    let fields = copy.as_object_mut().ok_or(missing)?;
    fields.insert("name".to_owned(), json!(format!("{name} (far side)")));
    fields.insert(
        "plane".to_owned(),
        json!({"type": "custom", "plane": {
            "origin": origin, "x_dir": sketch.x_dir, "y_dir": sketch.y_dir}}),
    );
    let drawn = fields
        .get("sketch")
        .and_then(Value::as_object)
        .ok_or(missing)?;
    let kept = json!({
        "points": drawn.get("points").ok_or(missing)?,
        "curves": drawn.get("curves").ok_or(missing)?,
        "constraints": [],
    });
    fields.insert("sketch".to_owned(), kept);
    Ok(copy)
}

/// The SolidCraft curve ids of `entities` as one open chain of lines and arcs, each curve
/// reaching the next, in the order the source lists them (so the first curve is where the
/// chain's travel starts, which SolidCraft follows and the sheet's side is judged against).
fn open_chain(sketch: &super::sketch::Mapped, entities: &[Value]) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for (curve, forward, ..) in walked_chain(sketch, entities)? {
        let mut each = curve.ids();
        if !forward {
            each.reverse();
        }
        ids.extend(each);
    }
    Ok(ids)
}

/// A curve of a chain, whether the chain runs along it, and the points it enters and leaves by.
type Walked<'a> = (&'a super::sketch::Curve, bool, usize, usize);

/// The curves of `entities` as one open chain, in the order the source lists them.
fn walked_chain<'a>(
    sketch: &'a super::sketch::Mapped,
    entities: &[Value],
) -> Result<Vec<Walked<'a>>, String> {
    // Each source curve occurs once. Bound allocation by the already mapped sketch,
    // including for a hostile selection that repeats a curve many times.
    if entities.len() > sketch.shapes.len() {
        return Err("its profile repeats sketch curves".to_owned());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut curves = Vec::new();
    for entity in entities {
        let id = entity
            .as_str()
            .ok_or("its profile entities are malformed")?;
        if !seen.insert(id) {
            return Err("its profile repeats sketch curves".to_owned());
        }
        let curve = sketch
            .curve(id)
            .ok_or("its profile uses a curve the sketch does not carry")?;
        let pieces = if curve.pieces.is_empty() {
            std::slice::from_ref(curve)
        } else {
            curve.pieces.as_slice()
        };
        if pieces
            .iter()
            .any(|piece| !matches!(piece.kind, "line" | "arc"))
        {
            return Err(
                "a contour flange along anything but sketch lines and arcs is not supported yet"
                    .to_owned(),
            );
        }
        let (Some(start), Some(end)) = (curve.start, curve.end) else {
            return Err("its profile uses a curve whose ends are not known".to_owned());
        };
        curves.push((curve, start, end));
    }
    let position = |index: usize| sketch.points.get(index).map(|(_, at)| *at);
    let same = |a: usize, b: usize| {
        a == b
            || matches!((position(a), position(b)), (Some(p), Some(q))
                if (p[0] - q[0]).abs() < 1e-7 && (p[1] - q[1]).abs() < 1e-7)
    };
    // Which end of each curve the travel enters it by.
    let mut forward = Vec::new();
    if let [first, second, ..] = curves.as_slice() {
        let (_, a, b) = *first;
        let (_, c, d) = *second;
        let touches = |p: usize| same(p, c) || same(p, d);
        forward.push(match (touches(b), touches(a)) {
            (true, false) => true,
            (false, true) => false,
            _ => return Err("its profile curves do not form an open chain".to_owned()),
        });
    } else {
        forward.push(true);
    }
    let first_forward = forward.first().copied().unwrap_or(true);
    let mut at = curves
        .first()
        .map(|&(_, a, b)| if first_forward { b } else { a });
    for &(_, a, b) in curves.iter().skip(1) {
        let here = at.ok_or("its profile is empty")?;
        if same(here, a) {
            forward.push(true);
            at = Some(b);
        } else if same(here, b) {
            forward.push(false);
            at = Some(a);
        } else {
            return Err("its profile curves do not form an open chain".to_owned());
        }
    }
    let first = curves
        .first()
        .map(|&(_, a, b)| if first_forward { a } else { b });
    if let (Some(first), Some(last)) = (first, at) {
        if same(first, last) {
            return Err("a contour flange along a closed profile is not supported yet".to_owned());
        }
    }
    Ok(curves
        .iter()
        .zip(forward)
        .map(|(&(curve, start, end), forward)| {
            if forward {
                (curve, forward, start, end)
            } else {
                (curve, forward, end, start)
            }
        })
        .collect())
}

/// A fold of the flat base sheet along a sketch line, as SolidCraft's `sheet.fold`.
///
/// CADIR states the direction and the stationary side from the face that holds the line, so
/// that face is proved first: the line must lie on one of the two faces of the base sheet.
pub(super) fn fold(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    const TOL: f64 = 1e-6;
    if !crate::VersionGate::SheetFold.supported(ctx.target_version) {
        return Err(
            "a sheet fold needs SolidCraft 0.69.0 or newer; choose a newer target to keep this feature editable"
                .to_owned(),
        );
    }
    let mut solids = preceding
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str) != Some("sketch"));
    let base = solids
        .next()
        .filter(|f| f.get("type").and_then(Value::as_str) == Some("sheet_base"))
        .ok_or("a fold of a body that is not a base sheet is not supported yet")?;
    if solids.next().is_some() {
        return Err(
            "a fold of a base sheet that earlier features changed is not supported yet".to_owned(),
        );
    }
    let plate = ctx
        .sketches
        .values()
        .find(|sketch| Some(sketch.feature) == base.get("sketch").and_then(Value::as_u64))
        .ok_or("its base sheet's sketch is not known")?;
    let rule = base
        .get("rule")
        .and_then(Value::as_str)
        .and_then(|name| ctx.sheet_rules.iter().find(|known| known.name == name))
        .ok_or("its base sheet's rule is not known")?;
    let thickness = rule.thickness;
    if number(definition.get("thickness")).is_some_and(|t| (t - thickness).abs() > TOL) {
        return Err(
            "its fold rule thickness differs from the base sheet; this is not supported yet"
                .to_owned(),
        );
    }
    // SolidCraft's default K-factor is what `rule` writes where the source gives none.
    if number(definition.get("neutral_factor"))
        .is_some_and(|k| (k - rule.k_factor.unwrap_or(0.44)).abs() > TOL)
    {
        return Err(
            "its fold rule K-factor differs from the base sheet; this is not supported yet"
                .to_owned(),
        );
    }
    // The way the base sheet grows from its sketch, which SolidCraft folds toward.
    let growth = if base.get("flip").and_then(Value::as_bool) == Some(true) {
        scale(plate.normal, -1.0)
    } else {
        plate.normal
    };

    let sketch = definition
        .pointer("/line/sketch")
        .and_then(Value::as_str)
        .and_then(|id| ctx.sketches.get(id))
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let curve = definition
        .pointer("/line/entity")
        .and_then(Value::as_str)
        .and_then(|id| sketch.curve(id))
        .filter(|curve| curve.kind == "line" && curve.pieces.is_empty())
        .ok_or("its fold line is not one whole line of its sketch")?;
    let end = |index: Option<usize>| {
        index
            .and_then(|index| sketch.points.get(index))
            .map(|(_, at)| sketch.world(*at))
            .ok_or("its fold line's ends are not known")
    };
    let (a, b) = (end(curve.start)?, end(curve.end)?);
    let height = |p: V3| dot(difference(p, plate.origin), growth);
    let (ha, hb) = (height(a), height(b));
    // The outward normal of the face that holds the line.
    let outward = if ha.abs() < TOL && hb.abs() < TOL {
        scale(growth, -1.0)
    } else if (ha - thickness).abs() < TOL && (hb - thickness).abs() < TOL {
        growth
    } else {
        return Err("its fold line lies on neither face of the base sheet".to_owned());
    };
    let line = difference(b, a);
    if dot(line, line) < TOL * TOL {
        return Err("its fold line has no length".to_owned());
    }
    // An inner face turns toward the side it faces.
    let toward = match definition.get("line_face").and_then(Value::as_str) {
        Some("inner") => outward,
        Some("outer") => scale(outward, -1.0),
        _ => return Err("the face of the sheet that holds its line is not given".to_owned()),
    };
    // CADIR's left is d x m; SolidCraft's is the growth direction x d.
    let left = cross(line, outward);
    let fixed = match definition.get("fixed_side").and_then(Value::as_str) {
        Some("left") => left,
        Some("right") => scale(left, -1.0),
        _ => return Err("the side of its line that stays put is not given".to_owned()),
    };
    let stays = if dot(fixed, cross(growth, line)) > 0.0 {
        "left"
    } else {
        "right"
    };
    let position = match definition.get("zone").and_then(Value::as_str) {
        Some("moving_side") => "start",
        Some("centered") => "centerline",
        Some("fixed_side") => "end",
        _ => return Err("where its bend lies against the line is not given".to_owned()),
    };
    let angle = number(definition.get("angle"))
        .filter(|v| *v > 0.0 && *v < std::f64::consts::PI)
        .ok_or("a fold angle outside zero to 180 degrees is not supported yet")?;
    let stated = number(definition.get("radius")).ok_or("its fold radius is not given")?;
    let outside = match definition.get("radius_side").and_then(Value::as_str) {
        Some("inside") => false,
        Some("outside") => true,
        _ => return Err("the side its fold radius is measured on is not given".to_owned()),
    };
    let radius = if outside { stated - thickness } else { stated };
    if radius <= 0.0 {
        return Err("a fold with a sharp inside corner is not supported yet".to_owned());
    }
    let (sketch, curve) = (sketch.feature, curve.id.clone());
    // A parameter states the radius as the source measures it, so only an inside one binds.
    let radius = (!outside)
        .then(|| ctx.bound_parameter(feature, radius))
        .flatten()
        .unwrap_or_else(|| format!("{radius} mm"));
    let angle = ctx
        .bound_parameter(feature, angle)
        .unwrap_or_else(|| format!("{} deg", angle.to_degrees()));
    let id = ctx.id();
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Fold{id}")),
        "type": "sheet_fold", "suppressed": false,
        "sketch": sketch, "curve": curve, "a": a, "b": b,
        "angle": angle, "radius": radius, "position": position, "stays": stays,
    });
    if let (true, Some(fields)) = (dot(toward, growth) < 0.0, out.as_object_mut()) {
        fields.insert("flip".to_owned(), Value::Bool(true));
    }
    Ok(out)
}

/// SolidCraft's name for where a flange stands on its edge. With inside radius r, thickness t and
/// bend angle a, the bend starts this far outside the edge:
///
/// | `bend_position` | At the edge | SolidCraft | Bend start |
/// |---|---|---|---|
/// | `inside` | outer faces meet | `inside` | -(r + t) tan(a/2) |
/// | `material_outside` | inner faces meet | `material_outside` | -r tan(a/2) |
/// | `at_edge` | bend starts | `outside` | 0 |
///
/// A target without `material_outside` has no equal among the other two: a bend with a radius
/// would need an offset, and what SolidCraft measures its flange offset from is not proven. Only a
/// sharp bend makes `material_outside` and `at_edge` one place, and those are refused earlier.
fn solidcraft_position(
    position: Option<&str>,
    target: crate::SolidCraftVersion,
) -> Result<&'static str, String> {
    match position {
        Some("inside") => Ok("inside"),
        Some("at_edge") => Ok("outside"),
        Some("material_outside") => {
            if crate::VersionGate::FlangeMaterialOutside.supported(target) {
                Ok("material_outside")
            } else {
                Err("a flange with its material outside the edge needs SolidCraft 0.69.0 or newer; choose a newer target to keep this feature editable".to_owned())
            }
        }
        _ => Err("this flange bend position is not supported yet".to_owned()),
    }
}

/// What a flange's refusal adds when the bend position is one that [`edge_candidates`] could not
/// try on `target`: material outside the edge, where the source states no position.
pub(super) fn untried_position(
    definition: &Value,
    target: crate::SolidCraftVersion,
) -> &'static str {
    let unstated = definition.get("bend_position").is_none_or(Value::is_null);
    if unstated && !crate::VersionGate::FlangeMaterialOutside.supported(target) {
        "; a flange with its material outside the edge was not tried, because it needs SolidCraft 0.69 or newer"
    } else {
        ""
    }
}

/// The selection kind of a flange whose edge was not read from the source.
pub(super) const UNSTATED_EDGE: &str = "unread";
/// What such a flange's refusals start with. The source may well state the edge.
pub(super) const UNREAD_EDGE: &str = "its edge was not read from the file";
/// What the refusal of a flange with no stated height datum starts with.
pub(super) const UNSTATED_DATUM: &str =
    "the source doesn't state where its flange height is measured from";

/// Whether the height datum is the only thing a flange on a read edge leaves to be found.
/// Anything else it lacks is refused by [`edge_flange`] under its own name.
pub(super) fn only_height_datum_unstated(definition: &Value) -> bool {
    let stated = |key: &str| definition.get(key).is_some_and(|value| !value.is_null());
    !stated("height_datum")
        && ["edges", "height", "angle", "bend_radius"]
            .into_iter()
            .all(stated)
        && definition.pointer("/height/kind").and_then(Value::as_str) == Some("distance")
        && definition.pointer("/edges/kind").and_then(Value::as_str) != Some(UNSTATED_EDGE)
}

/// An edge of the rebuilt base sheet tried for such a flange. Only [`edge_candidates`]
/// writes it.
const BASE_EDGE: &str = "rebuilt_base_edge";

/// Every way a flange with an unread edge could stand on the base sheet: along each edge
/// of its two faces, with each bend position when that is unstated too. Nothing here chooses
/// among them; the inference measures each.
pub(super) fn edge_candidates(
    definition: &Value,
    ctx: &Context,
    preceding: &[Value],
) -> Result<Vec<Value>, String> {
    let base = base_edges(ctx, preceding, false)?;
    let positions = match definition.get("bend_position") {
        Some(position) if !position.is_null() => vec![position.clone()],
        // A target that can't place the material outside the edge isn't tried with it.
        _ => ["inside", "at_edge", "material_outside"]
            .into_iter()
            .filter(|position| solidcraft_position(Some(position), ctx.target_version).is_ok())
            .map(|position| json!(position))
            .collect(),
    };
    let mut candidates = Vec::new();
    for index in 0..2 * base.perimeter {
        for position in &positions {
            let mut candidate = definition.clone();
            let fields = candidate
                .as_object_mut()
                .ok_or("its flange construction is malformed")?;
            fields.insert("edges".into(), json!({"kind": BASE_EDGE, "value": index}));
            fields.insert("bend_position".into(), position.clone());
            // An unstated width is tried as the whole edge; a narrower one won't match.
            fields
                .entry("width")
                .or_insert_with(|| json!({"kind": "full_edge"}));
            candidates.push(candidate);
        }
    }
    Ok(candidates)
}

/// A flange on a proven straight perimeter edge of the sole base sheet, or of a FreeCAD pad
/// that is such a sheet, or on the free end of a right-angle flange already on it. Only earlier
/// flanges and blends may have changed the sheet. Selection reads only this feature's input
/// state, or is a candidate the inference measures. The final B-rep is never consulted.
pub(super) fn edge_flange(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &mut [Value],
    report: &mut Report,
) -> Result<Value, String> {
    let rules = ctx.sheet_rules.len();
    let Some((index, sheet)) = pad_sheet(definition, ctx, preceding) else {
        let (flange, corner) = wall(feature, definition, ctx, preceding, false, report)?;
        if let Some(corner) = corner {
            set_corner(&corner, ctx, preceding)?;
        }
        return Ok(flange);
    };
    let mut converted = preceding.to_vec();
    if let Some(slot) = converted.get_mut(index) {
        *slot = sheet.clone();
    }
    match wall(feature, definition, ctx, &converted, true, report) {
        Ok((flange, _)) => {
            // The pad becomes a sheet only now that the wall on it is proven.
            if let Some(slot) = preceding.get_mut(index) {
                *slot = sheet;
            }
            ctx.topological_replay_required = true;
            report.push(
                Severity::Info,
                super::describe(feature),
                "the pad under this wall was written as a base flange with the same profile and thickness, because SolidCraft bends walls only from a sheet; the wall's K-factor and any relief it cuts are set in that sheet's rule as fixed numbers",
            );
            Ok(flange)
        }
        Err(reason) => {
            ctx.sheet_rules.truncate(rules);
            Err(reason)
        }
    }
}

/// The first body-building feature as a base sheet, with its place in `preceding`, when it is a
/// plain blind pad and the wall states neither a rule nor a thickness: the pad's depth is then
/// the thickness of a wall on an edge between its cap and its side. `wall` proves that edge.
fn pad_sheet(definition: &Value, ctx: &mut Context, preceding: &[Value]) -> Option<(usize, Value)> {
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0
        || definition.get("rule").is_some()
        || definition.get("thickness").is_some()
    {
        return None;
    }
    let mut builders = preceding
        .iter()
        .enumerate()
        .filter(|(_, f)| f.get("type").and_then(Value::as_str) != Some("sketch"));
    let (index, pad) = builders.next()?;
    if builders.next().is_some() {
        return None;
    }
    let fields = pad.as_object()?;
    let plain = [
        "id",
        "name",
        "type",
        "suppressed",
        "sketch",
        "profiles",
        "extent",
        "operation",
        "body_names",
    ];
    if fields.get("type").and_then(Value::as_str) != Some("extrude")
        || fields.get("operation").and_then(Value::as_str) != Some("new_body")
        || fields.get("suppressed").and_then(Value::as_bool) != Some(false)
        || fields.keys().any(|key| !plain.contains(&key.as_str()))
    {
        return None;
    }
    let extent = fields.get("extent")?.as_object()?;
    if extent
        .keys()
        .any(|key| !["direction", "distance"].contains(&key.as_str()))
    {
        return None;
    }
    let flip = match extent.get("direction")?.as_str()? {
        "positive" => false,
        "negative" => true,
        _ => return None,
    };
    // A depth a parameter drives keeps the parameter; the source row holds its value.
    let distance = extent.get("distance")?;
    let id = fields.get("id")?.as_u64()?;
    let source = ctx
        .feature_ids
        .iter()
        .find(|(_, output)| **output == id)
        .map(|(source, _)| source.as_str())?;
    let depth = number(
        super::operation(ctx.row("features", source)?).pointer("/extent/side/termination/length"),
    )
    .filter(|depth| *depth > 0.0)?;
    let expression = match millimetres(Some(distance)) {
        Some(literal) if (literal - depth).abs() <= 1e-9 * depth.max(1.0) => None,
        Some(_) => return None,
        None => Some(distance.as_str()?.to_owned()),
    };
    let cut = definition.pointer("/width/kind").and_then(Value::as_str) == Some("from_ends");
    let relief = |key: &str| {
        number(definition.pointer(&format!("/relief/{key}"))).filter(|size| cut && *size > 0.0)
    };
    let mut rule = SheetRule {
        thickness: depth,
        thickness_expression: expression,
        radius: bendable(number(definition.get("bend_radius"))),
        k_factor: number(definition.get("neutral_factor")),
        relief_width: relief("width"),
        relief_depth: relief("depth"),
        // FreeCAD holds each of two square walls its minimum gap back from the corner of their
        // inner faces. SolidCraft's gap lies across the corner's diagonal.
        gap: number(definition.get("miter_gap"))
            .filter(|gap| *gap > 0.0)
            .map(|gap| gap * std::f64::consts::SQRT_2),
        tear_corner: false,
        corner_relief: None,
        name: String::new(),
    };
    rule.name = rule.full_name();
    let mut sheet = json!({
        "id": id,
        "name": fields.get("name")?,
        "type": "sheet_base",
        "suppressed": false,
        "sketch": fields.get("sketch")?,
        // `wall` proves the sketch is one rectangle, so this is the pad's own profile.
        "profiles": {"type": "all"},
        "rule": rule.name,
    });
    if let Some(out) = sheet.as_object_mut() {
        if flip {
            out.insert("flip".to_owned(), Value::Bool(true));
        }
        if let Some(names) = fields.get("body_names") {
            out.insert("body_names".to_owned(), names.clone());
        }
    }
    ctx.sheet_rules.push(rule);
    Some((index, sheet))
}

/// The edge flange of `definition` on the base sheet in `preceding`; `pad` when that sheet was a
/// pad, whose rule is then this wall's own. With it come the corner settings the base sheet's rule
/// needs, where walls of this flange meet and the source states how.
fn wall(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
    pad: bool,
    report: &mut Report,
) -> Result<(Value, Option<CornerCut>), String> {
    let selection = definition
        .get("edges")
        .ok_or("its edge selection is missing")?;
    let stored = (selection.get("kind").and_then(Value::as_str) == Some("stored_edges"))
        .then(|| stored_state(selection))
        .transpose()?;
    let (input, candidate) = match (&stored, selection.get("kind").and_then(Value::as_str)) {
        (Some(state), _) => (
            Some((
                state,
                state
                    .get("edges")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .ok_or("a flange needs one to four resolved input edges")?,
            )),
            None,
        ),
        // Only the inference picks an edge for such a flange.
        (None, Some(UNSTATED_EDGE)) => return Err(UNREAD_EDGE.to_owned()),
        (None, Some(BASE_EDGE)) => (
            None,
            selection
                .get("value")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok()),
        ),
        _ => (Some(selected_edges(feature, selection, ctx)?), None),
    };
    if definition.get("height").is_none_or(Value::is_null) {
        return Err("its flange height is not given".to_owned());
    }
    if definition.pointer("/height/kind").and_then(Value::as_str) != Some("distance") {
        return Err("a flange height ending at an object is not supported yet".to_owned());
    }
    let inner = match definition.get("height_datum").and_then(Value::as_str) {
        Some("outer_faces") => false,
        Some("inner_faces") => true,
        Some(_) => return Err("its flange height datum is not supported yet".to_owned()),
        None => return Err(format!("{UNSTATED_DATUM}; this is not supported yet")),
    };
    let first_end = definition
        .pointer("/width/first_end")
        .and_then(|p| v3(Some(p)));
    let setbacks = match definition.pointer("/width/kind").and_then(Value::as_str) {
        Some("full_edge") => None,
        Some("from_ends") if pad || first_end.is_some() => Some(
            number(definition.pointer("/width/start"))
                .zip(number(definition.pointer("/width/end")))
                .ok_or("its flange states no distance from an end of its edge")?,
        ),
        _ => return Err("a flange spanning only part of its edge is not supported yet".to_owned()),
    };
    if setbacks.is_some() && !crate::VersionGate::FlangeSetback.supported(ctx.target_version) {
        return Err("a flange that stops short of its edge's ends needs SolidCraft 0.69.0 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    let height = number(definition.pointer("/height/value"))
        .filter(|v| *v > 0.0)
        .ok_or("its flange height is not given")?;
    if number(definition.get("angle")).is_some_and(|v| v < 0.0) {
        return Err(
            "a flange turned away from the side of its picked edge is not supported yet".to_owned(),
        );
    }
    let angle = number(definition.get("angle"))
        .filter(|v| *v > 0.0 && *v < std::f64::consts::PI)
        .ok_or("a flange angle outside zero to 180 degrees is not supported yet")?;
    let radius = number(definition.get("bend_radius"))
        .filter(|v| *v >= 0.0)
        .ok_or("its flange bend radius is not given")?;
    if radius == 0.0 {
        return Err("its flange has a sharp bend (radius 0); this is not supported yet".to_owned());
    }
    let position = match definition.get("bend_position").and_then(Value::as_str) {
        // A tangent bend was measured only for a wall on a pad, and below 90 degrees the source
        // does not state where it lies.
        Some("tangent_to_side") if pad && angle >= std::f64::consts::FRAC_PI_2 - 1e-9 => "tangent",
        position => solidcraft_position(position, ctx.target_version)?,
    };
    let base = base_edges(ctx, preceding, false)?;
    if pad && base.outline.is_some() {
        return Err(NOT_ONE_RING.to_owned());
    }
    if number(definition.get("thickness")).is_some_and(|t| (t - base.thickness).abs() > 1e-6) {
        return Err(
            "its flange rule thickness differs from the base sheet; this is not supported yet"
                .into(),
        );
    }
    // SolidCraft's edge flange bends with the K-factor of the sheet it is on.
    if definition.get("neutral_factor").is_some_and(|factor| {
        number(Some(factor)).is_none_or(|factor| (factor - base.k_factor).abs() > 1e-9)
    }) {
        return Err("its flange rule K-factor differs from the base sheet's; this is not supported yet: SolidCraft's edge flange has no K-factor of its own".into());
    }
    // SolidCraft measures from where the outer faces meet. Along the flange that is
    // thickness * tan(angle / 2) before the inner faces meet.
    let outer_height = if inner {
        height + base.thickness * (angle / 2.0).tan()
    } else {
        height
    };
    if !outer_height.is_finite() {
        return Err("its flange height is not given".to_owned());
    }
    let miter = definition.get("miter_gap").is_some();
    let (picks, points) = match (input, candidate) {
        (Some((state, selected)), _) => {
            let picks = prove_picks(&ctx.whole(state), selected, &base)?;
            let points: Vec<V3> = picks.iter().map(|pick| pick.point).collect();
            (picks, points)
        }
        (None, index) => {
            if setbacks.is_some() {
                return Err("its edge was not read, so the ends its setbacks are measured from are not known".to_owned());
            }
            let (a, b) = index
                .filter(|&index| index < 2 * base.perimeter)
                .and_then(|index| base.edges.get(index))
                .ok_or("its candidate edge is not on the base sheet")?;
            let mut middle = *a;
            for (middle, end) in middle.iter_mut().zip(b) {
                *middle = (*middle + end) / 2.0;
            }
            if base.at_or_beside(middle, &base.short) {
                return Err(BESIDE_SHORT.to_owned());
            }
            (Vec::new(), vec![middle])
        }
    };
    if let Some(outline) = &base.outline {
        // What the bend cuts back from the sheet; a bend that starts at the edge cuts nothing.
        let setback =
            (position != "outside").then(|| (radius + base.thickness) * (angle / 2.0).tan());
        outline.prove(&base, &points, setback)?;
    }
    if pad || miter {
        check_corners(&picks, miter && pad, angle, position)?;
    }
    let corner = if !pad && corners(&picks) {
        stated_corner(definition, &picks, angle, position, ctx.target_version)?
    } else {
        None
    };
    if stored.is_some() {
        ctx.topological_replay_required = true;
    }
    let length = |value: f64| {
        ctx.bound_parameter(feature, value)
            .unwrap_or_else(|| format!("{value} mm"))
    };
    // The wall on a pad names the inner faces itself, so it keeps the source's parameter. Any
    // other height from the inner faces is not the value of that parameter any more.
    let written_height = if inner && !pad {
        format!("{} mm", super::helpers::clean(outer_height))
    } else {
        length(height)
    };
    let mut out = json!({
        "id": 0,
        "name": name(feature),
        "type": "sheet_flange", "suppressed": false,
        "edges": points, "height": written_height,
        "angle": ctx.bound_parameter(feature, angle).unwrap_or_else(|| format!("{} deg", angle.to_degrees())),
        "radius": length(radius), "position": position,
    });
    let relief = definition.get("relief");
    let short = setbacks_along(setbacks, first_end, &picks, relief, &base)?;
    if let Some(fields) = out.as_object_mut() {
        if inner && pad {
            fields.insert("height_from".to_owned(), json!("inner"));
        }
        if let Some(short) = &short {
            for (key, value) in [("start_setback", short.start), ("end_setback", short.end)] {
                if value > 0.0 {
                    fields.insert(key.to_owned(), json!(length(value)));
                }
            }
            if first_end.is_none() {
                fields.insert("bend_relief_shape".to_owned(), json!("rectangular"));
            }
        } else if relief.is_some() {
            report.push(
                Severity::Info,
                super::describe(feature),
                "its bend relief settings were left out: the wall is as long as its edge, so no relief is cut",
            );
        }
    }
    if corner.is_some() || (miter && corners(&picks)) {
        report.push(
            Severity::Info,
            super::describe(feature),
            "the minimum gap of its mitered corner was written as the sheet rule's gap, which SolidCraft measures across the corner's diagonal (the source's gap times the square root of 2); it is a fixed number and does not follow a source parameter",
        );
    }
    let id = ctx.id();
    ctx.sheet_flanges.insert(
        id,
        FlangeSize {
            height: outer_height,
            angle,
            radius,
            outside: position == "outside",
            span: short
                .filter(|_| first_end.is_some())
                .map(|short| short.span),
        },
    );
    if let Some(fields) = out.as_object_mut() {
        fields.insert("id".to_owned(), json!(id));
        if name(feature).is_none() {
            fields.insert("name".to_owned(), json!(format!("Flange{id}")));
        }
    }
    Ok((out, corner))
}

/// How the walls of one flange meet at a corner, as the sheet rule states it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CornerCut {
    /// The rule's gap in mm, across the corner's diagonal.
    gap: f64,
    relief: Option<(CornerRelief, f64)>,
}

/// The corner settings a source states for walls that meet, or `None` where it states nothing
/// about them. Refuses a corner whose shape was not measured in both programs: only right-angle
/// walls on two sides of an outward square corner were, each a gap back from the other's
/// inner face.
fn stated_corner(
    definition: &Value,
    picks: &[Pick],
    angle: f64,
    position: &str,
    target: crate::SolidCraftVersion,
) -> Result<Option<CornerCut>, String> {
    if let Some(reason) = definition.get("corner_refusal").and_then(Value::as_str) {
        return Err(reason.to_owned());
    }
    let Some(corner) = definition.get("corner") else {
        return Ok(None);
    };
    if !crate::VersionGate::MiteredFlangeCorner.supported(target) {
        return Err("walls mitered at a corner need SolidCraft 0.69.0 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    if (angle - std::f64::consts::FRAC_PI_2).abs() > 1e-9
        || !matches!(position, "inside" | "material_outside")
    {
        return Err("walls mitered at a corner are not supported yet unless they stand at 90 degrees with one of their faces on the sheet's edges".to_owned());
    }
    if !square_corners(picks) {
        return Err("walls mitered at a corner that is not an outward square corner of the base sheet are not supported yet".to_owned());
    }
    let gap = number(corner.get("gap"))
        .filter(|gap| *gap > 0.0)
        .ok_or("the gap between its walls at their corner is not given")?;
    let relief = match corner.get("relief").filter(|relief| !relief.is_null()) {
        None => None,
        Some(relief) => {
            let shape = match relief.get("shape").and_then(Value::as_str) {
                Some("round") => CornerRelief::Round,
                Some("rectangular") => CornerRelief::Rectangular,
                _ => return Err("its corner relief shape is not supported yet".to_owned()),
            };
            let size = number(relief.get("size"))
                .filter(|size| *size > 0.0)
                .ok_or("its corner relief size is not given")?;
            Some((shape, size))
        }
    };
    Ok(Some(CornerCut {
        gap: gap * std::f64::consts::SQRT_2,
        relief,
    }))
}

/// Whether every two picked edges that share an end are sides of one face of the base sheet that
/// meet there at a right angle, with the sheet between them.
fn square_corners(picks: &[Pick]) -> bool {
    picks.iter().enumerate().all(|(index, pick)| {
        picks.iter().skip(index + 1).all(|other| {
            let ends = |(a, b): (V3, V3)| [(a, b), (b, a)];
            ends(pick.ends).into_iter().all(|(at, far)| {
                ends(other.ends).into_iter().all(|(there, beyond)| {
                    if !near(at, there) {
                        return true;
                    }
                    let (one, two) = (difference(far, at), difference(beyond, there));
                    let square =
                        dot(one, two).abs() <= 1e-9 * (dot(one, one) * dot(two, two)).sqrt();
                    pick.face == other.face
                        && pick.face != 2
                        && square
                        && dot(pick.outward, two) < 0.0
                        && dot(other.outward, one) < 0.0
                })
            })
        })
    })
}

/// Writes `corner` into the rule of the base sheet in `preceding`. A rule that another feature
/// uses too stays as it is, and the sheet gets one of its own.
fn set_corner(
    corner: &CornerCut,
    ctx: &mut Context,
    preceding: &mut [Value],
) -> Result<(), String> {
    let missing = "its base sheet's rule is not known";
    let uses =
        |feature: &Value, rule: &str| feature.get("rule").and_then(Value::as_str) == Some(rule);
    let base = preceding
        .iter()
        .position(|f| f.get("type").and_then(Value::as_str) == Some("sheet_base"))
        .ok_or(missing)?;
    let old = preceding
        .get(base)
        .and_then(|sheet| sheet.get("rule"))
        .and_then(Value::as_str)
        .ok_or(missing)?
        .to_owned();
    let slot = ctx
        .sheet_rules
        .iter()
        .position(|known| known.name == old)
        .ok_or(missing)?;
    let mut rule = ctx.sheet_rules.get(slot).ok_or(missing)?.clone();
    let same = |a: f64, b: f64| (a - b).abs() < 1e-9;
    match rule.gap {
        Some(gap) if same(gap, corner.gap) && rule.corner_relief == corner.relief => return Ok(()),
        Some(_) => {
            return Err("its corner gap or relief differs from the one its sheet already has; this is not supported yet".to_owned())
        }
        None => {}
    }
    rule.gap = Some(corner.gap);
    rule.corner_relief = corner.relief;
    rule.name = rule.full_name();
    let name = rule.name.clone();
    let shared = preceding.iter().filter(|f| uses(f, &old)).count() > 1;
    if !ctx.sheet_rules.iter().any(|known| known.name == name) {
        if shared {
            ctx.sheet_rules.push(rule);
        } else if let Some(own) = ctx.sheet_rules.get_mut(slot) {
            *own = rule;
        }
    }
    if let Some(sheet) = preceding.get_mut(base).and_then(Value::as_object_mut) {
        sheet.insert("rule".to_owned(), json!(name));
    }
    Ok(())
}

/// Whether two picked edges end at one point, where their walls meet.
fn corners(picks: &[Pick]) -> bool {
    picks.iter().enumerate().any(|(index, pick)| {
        let (a, b) = pick.ends;
        picks.iter().skip(index + 1).any(|other| {
            let (c, d) = other.ends;
            near(a, c) || near(a, d) || near(b, c) || near(b, d)
        })
    })
}

/// Refuses walls meeting at a corner unless their miter was measured in SolidCraft: walls at 90
/// degrees with their outer faces on the sheet's edges.
fn check_corners(picks: &[Pick], miter: bool, angle: f64, position: &str) -> Result<(), String> {
    if !corners(picks) {
        return Ok(());
    }
    if !miter {
        return Err(
            "walls that meet at a corner without a stated miter gap are not supported yet"
                .to_owned(),
        );
    }
    if (angle - std::f64::consts::FRAC_PI_2).abs() > 1e-9
        || !matches!(position, "inside" | "tangent")
    {
        return Err("walls mitered at a corner are not supported yet unless they stand at 90 degrees inside the sheet's edges".to_owned());
    }
    Ok(())
}

/// The refusal of a flange near one that stops short of its edge's ends: the relief beside those
/// ends changes the sheet there.
const BESIDE_SHORT: &str = "its input edge is beside a flange that stops short of its edge's ends, where the sheet's outline is not proven; this is not supported yet";

/// A flange that stops short of its edge's ends, as SolidCraft states it.
struct Short {
    start: f64,
    end: f64,
    /// The end points of the stretch of the edge the flange stands on.
    span: (V3, V3),
}

/// The setbacks of a wall from the start and end of its edge as SolidCraft walks it (with the
/// sheet on its left, seen from the side the sheet grows to, for edges of both faces), or
/// `None` for a wall as long as its edge. The first setback is measured from `first_end`.
/// Without it the edge itself orders its ends, and the relief the wall cuts must be stated.
fn setbacks_along(
    setbacks: Option<(f64, f64)>,
    first_end: Option<V3>,
    picks: &[Pick],
    relief: Option<&Value>,
    base: &Base,
) -> Result<Option<Short>, String> {
    let Some((mut first, mut second)) =
        setbacks.filter(|(first, second)| *first > 0.0 || *second > 0.0)
    else {
        return Ok(None);
    };
    let [pick] = picks else {
        return Err(
            "several walls that stop short of their edges' ends are not supported yet".to_owned(),
        );
    };
    let (mut start, mut end) = pick.ends;
    if let Some(first_end) = first_end {
        if pick.face == 2 {
            return Err(
                "a partial flange on the end of another flange is not supported yet".to_owned(),
            );
        }
        if base.at_or_beside(pick.point, &base.flanged) {
            return Err(
                "a partial flange beside an earlier flange is not supported yet".to_owned(),
            );
        }
        if near(first_end, end) {
            std::mem::swap(&mut first, &mut second);
        } else if !near(first_end, start) {
            return Err(
                "the end its setbacks are measured from is not an end of its input edge".to_owned(),
            );
        }
    } else {
        cut_relief(first, second, relief)?;
    }
    let mut along = difference(end, start);
    if dot(along, cross(base.growth, pick.outward)) <= 0.0 {
        std::mem::swap(&mut start, &mut end);
        std::mem::swap(&mut first, &mut second);
        along = scale(along, -1.0);
    }
    let length = dot(along, along).sqrt();
    if first + second >= length - 1e-6 {
        return Err("its wall's gaps leave none of its edge".to_owned());
    }
    let unit = scale(along, 1.0 / length);
    Ok(Some(Short {
        start: first,
        end: second,
        span: (
            sum(start, scale(unit, first)),
            sum(end, scale(unit, -second)),
        ),
    }))
}

/// Refuses a relief beside the ends of a wall that SolidCraft would not cut as stated.
fn cut_relief(first: f64, second: f64, relief: Option<&Value>) -> Result<(), String> {
    let relief = relief.ok_or("its wall stops short of its edge and states no bend relief")?;
    match relief.get("shape").and_then(Value::as_str) {
        Some("rectangle") => {}
        Some("round") => return Err(
            "a round bend relief that is cut is not supported yet: how deep it runs is not known"
                .to_owned(),
        ),
        _ => return Err("its bend relief shape is not supported yet".to_owned()),
    }
    let size = |key: &str| number(relief.get(key)).filter(|size| *size > 0.0);
    let (Some(width), Some(_)) = (size("width"), size("depth")) else {
        return Err("its bend relief states no width or depth".to_owned());
    };
    if [first, second].iter().any(|gap| *gap > 0.0 && *gap < width) {
        return Err(
            "a wall closer to its edge's end than its bend relief is wide is not supported yet"
                .to_owned(),
        );
    }
    Ok(())
}

/// An input state of only the straight edges whose end points the source stores with the
/// selection. The same proof as for a full input state then finds each on the rebuilt sheet.
fn stored_state(selection: &Value) -> Result<Value, String> {
    let rows = selection
        .get("value")
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty() && rows.len() <= 4)
        .ok_or("a flange needs one to four resolved input edges")?;
    let mut edges = Vec::new();
    let mut geometry = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let start = v3(row.get("start")).ok_or("its input edge start vertex is missing")?;
        let end = v3(row.get("end")).ok_or("its input edge end vertex is missing")?;
        let along = difference(end, start);
        let length = dot(along, along).sqrt();
        if !length.is_finite() || length < 1e-6 {
            return Err("its stored input edge has no length".to_owned());
        }
        let middle = [0, 1, 2].map(|i| {
            let at = |v: &V3| v.get(i).copied().unwrap_or(0.0);
            f64::midpoint(at(&start), at(&end))
        });
        let vector = |[x, y, z]: V3| json!({"x": x, "y": y, "z": z});
        let id = format!("stored edge {index}");
        geometry.push(
            json!({"edge": id, "interior": vector(middle), "start": vector(start),
            "end": vector(end), "tangent": vector(scale(along, 1.0 / length))}),
        );
        edges.push(json!(id));
    }
    Ok(json!({"edges": edges, "edge_geometry": geometry}))
}

/// One proven input edge of the rebuilt body: a base-sheet perimeter edge or the
/// tip of an earlier edge flange.
struct Pick {
    /// The input edge's midpoint.
    point: V3,
    /// The rebuilt edge's end points.
    ends: (V3, V3),
    /// The direction the flange rises from the picked edge.
    rise: V3,
    /// The reference face the flange height is measured from.
    outer: V3,
    /// The in-plane outward direction across the picked edge.
    outward: V3,
    /// Which side the picked edge is on: 0 the sketch face, 1 the far face, 2 a flange tip.
    face: i32,
}

/// The dimensions of an edge flange already written, in mm and radians. Its SolidCraft feature
/// can hold parameter names instead.
#[derive(Clone, Copy, Debug)]
pub(super) struct FlangeSize {
    height: f64,
    angle: f64,
    radius: f64,
    /// Whether its bend starts at the picked edge instead of ending flush with it.
    outside: bool,
    /// The stretch of its edge it stands on, where it stops short of an end.
    span: Option<(V3, V3)>,
}

/// An edge a flange can grow from: one of a face of the base sheet, or of the free end (tip) of
/// an earlier edge flange.
#[derive(Clone, Copy, Debug)]
struct Tip {
    /// The edge's end points.
    a: V3,
    b: V3,
    /// The direction a flange attached here rises.
    rise: V3,
    /// The direction out of the sheet across the edge.
    outward: V3,
    /// Which flange wall it ends, counted from 1; 0 for the base sheet.
    wall: usize,
}

/// The input topology row and the selected edge ids of a historical selection.
fn selected_edges<'a, 'b>(
    feature: &Value,
    selection: &'b Value,
    ctx: &Context<'a>,
) -> Result<(&'a Value, &'b [Value]), String> {
    if selection.get("kind").and_then(Value::as_str) != Some("historical") {
        return Err("its edge pick can't be matched to the model before it".to_owned());
    }
    let state = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
        .filter(|state| state.get("input_of") == feature.get("id"))
        .ok_or("its selected input topology does not belong to this feature")?;
    let selected = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|edges| !edges.is_empty() && edges.len() <= 4)
        .ok_or("a flange needs one to four resolved input edges")?;
    Ok((state, selected))
}

/// Proves each selected input edge is exactly one rebuilt edge of the base sheet.
fn prove_picks(state: &Value, selected: &[Value], base: &Base) -> Result<Vec<Pick>, String> {
    let geometry = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .filter(|geometry| !geometry.is_empty())
        .ok_or("its input topology has no edge geometry")?;
    let members = state
        .get("edges")
        .and_then(Value::as_array)
        .filter(|members| !members.is_empty())
        .ok_or("its input topology has no edges")?;
    let mut picks = Vec::new();
    let mut taken = Vec::new();
    for edge in selected {
        if !members.contains(edge) {
            return Err("its selected edge is absent from its input topology".to_owned());
        }
        let mut rows = geometry.iter().filter(|row| row.get("edge") == Some(edge));
        let row = rows
            .next()
            .ok_or("its selected input edge has no geometry")?;
        if rows.next().is_some() {
            return Err("its selected input edge has ambiguous geometry".to_owned());
        }
        let point = v3(row.get("interior")).ok_or("its input edge midpoint is missing")?;
        let start = v3(row.get("start")).ok_or("its input edge start vertex is missing")?;
        let end = v3(row.get("end")).ok_or("its input edge end vertex is missing")?;
        let tangent = v3(row.get("tangent")).ok_or("its input edge tangent is missing")?;
        let base_matches: Vec<_> = base
            .edges
            .iter()
            .enumerate()
            .filter(|(_, (a, b))| on_segment(point, *a, *b))
            .collect();
        let tip_matches: Vec<_> = base
            .tips
            .iter()
            .enumerate()
            .filter(|(_, tip)| on_segment(point, tip.a, tip.b))
            .collect();
        let (index, (a, b), face, rise, outer, outward) =
            match (base_matches.as_slice(), tip_matches.as_slice()) {
                ([(index, (a, b))], []) => {
                    let index = *index;
                    let face = i32::from(index >= base.perimeter);
                    let rise = if face == 1 {
                        base.growth
                    } else {
                        scale(base.growth, -1.0)
                    };
                    let outer = if face == 1 {
                        base.origin
                    } else {
                        let [x, y, z] = base.origin;
                        let [gx, gy, gz] = base.growth;
                        [
                            x + base.thickness * gx,
                            y + base.thickness * gy,
                            z + base.thickness * gz,
                        ]
                    };
                    let outward = base
                        .outward
                        .get(index % base.perimeter.max(1))
                        .copied()
                        .ok_or_else(|| "its input edge has no outward direction".to_owned())?;
                    (index, (*a, *b), face, rise, outer, outward)
                }
                ([], [(ti, tip)]) => {
                    let index = base.edges.len() + *ti;
                    let outer = [
                        point[0] - base.thickness * tip.rise[0],
                        point[1] - base.thickness * tip.rise[1],
                        point[2] - base.thickness * tip.rise[2],
                    ];
                    (index, (tip.a, tip.b), 2, tip.rise, outer, tip.rise)
                }
                _ => {
                    return Err(
                        "its input edge midpoint does not identify exactly one rebuilt edge"
                            .to_owned(),
                    )
                }
            };
        if index < 2 * base.perimeter && base.flanged.contains(&(index % base.perimeter.max(1))) {
            return Err(
                "its input edge is on a side of the sheet that already has a flange; this is not supported yet"
                    .to_owned(),
            );
        }
        // The base's thickness edges join its two faces and cannot grow a flange.
        if ((2 * base.perimeter)..(3 * base.perimeter)).contains(&index) || taken.contains(&index) {
            return Err("its input edges repeat a pick or select a thickness edge".to_owned());
        }
        if base.at_or_beside(point, &base.short) {
            return Err(BESIDE_SHORT.to_owned());
        }
        let direction = difference(b, a);
        let length = dot(direction, direction).sqrt();
        // Where earlier features trimmed the sheet (cuts, corner rounds) the input
        // edge is the surviving sub-segment of the rebuilt edge, so its endpoints
        // only need to lie on the rebuilt edge. A tip edge carries the rebuilt
        // edge's sub-vertex wobble, so its endpoints may sit a hair past the
        // tip's exact vertices. On an unmodified base they must coincide with it.
        // Either way the flange spans the input edge's own endpoints.
        let endpoints_ok = if base.modified || face == 2 {
            near_edge(start, a, b) && near_edge(end, a, b)
        } else {
            (near(start, a) && near(end, b)) || (near(start, b) && near(end, a))
        };
        if !endpoints_ok || (dot(tangent, direction).abs() / length - 1.0).abs() > 1e-9 {
            return Err(
                "its input edge vertices or tangent differ from the rebuilt edge".to_owned(),
            );
        }
        taken.push(index);
        picks.push(Pick {
            point,
            ends: (start, end),
            rise,
            outer,
            outward,
            face,
        });
    }
    Ok(picks)
}

/// The rebuilt base sheet and the numbers a flange on it needs.
struct Base {
    edges: Vec<(V3, V3)>,
    thickness: f64,
    /// The K-factor of its SolidCraft rule.
    k_factor: f64,
    /// Unit direction the sheet grows from its sketch face.
    growth: V3,
    /// A point on the sketch face.
    origin: V3,
    /// Number of straight edges on each face.
    perimeter: usize,
    /// Outward unit direction across each sketch perimeter edge.
    outward: Vec<V3>,
    /// Whether earlier mapped features changed the base sheet, so a flange's
    /// input edges may be sub-segments of the rebuilt perimeter edges.
    modified: bool,
    /// The tips of earlier edge flanges, where a further flange may attach.
    tips: Vec<Tip>,
    /// The sides of the base sheet an earlier edge flange grew from.
    flanged: Vec<usize>,
    /// The sides of the base sheet with a flange that stops short of an end.
    short: Vec<usize>,
    /// The outline of an edge flange's base that is not one plain rectangle.
    outline: Option<Outline>,
}

impl Base {
    /// Whether the face edge through `point` is one of `sides` or shares a corner with one.
    fn at_or_beside(&self, point: V3, sides: &[usize]) -> bool {
        let Some((side, edge)) = self.face_edge(point) else {
            return false;
        };
        sides.iter().any(|&other| {
            other == side
                || self.edges.get(other).is_some_and(|&(c, d)| {
                    // The sketch-face edge of `side`, whichever face `edge` is on.
                    let (a, b) = self.edges.get(side).copied().unwrap_or((edge.a, edge.b));
                    [a, b].into_iter().any(|p| near(p, c) || near(p, d))
                })
        })
    }

    /// The one edge of the base's two faces through `point`, as an edge to grow a flange from.
    fn face_edge(&self, point: V3) -> Option<(usize, Tip)> {
        let mut found = self
            .edges
            .iter()
            .take(2 * self.perimeter)
            .enumerate()
            .filter(|(_, (a, b))| on_segment(point, *a, *b));
        let (index, (a, b)) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let side = index % self.perimeter.max(1);
        let rise = if index >= self.perimeter {
            self.growth
        } else {
            scale(self.growth, -1.0)
        };
        Some((
            side,
            Tip {
                a: *a,
                b: *b,
                rise,
                outward: self.outward.get(side).copied()?,
                wall: 0,
            },
        ))
    }
}

/// Enumerates the pre-feature body edges from the mapped base sketch.
/// Refuse other histories rather than assume their final edges survived earlier operations. An
/// edge flange allows earlier edge flanges and blends (a broken corner): they only shorten the
/// edges they leave, which the input edge's own ends show.
fn base_edges(ctx: &Context, preceding: &[Value], attached: bool) -> Result<Base, String> {
    let mut solids = preceding
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str) != Some("sketch"));
    let base = solids
        .next()
        .filter(|f| f.get("type").and_then(Value::as_str) == Some("sheet_base"))
        .ok_or("an edge flange on a body that is not a base sheet is not supported yet")?;
    let changed = solids.clone().any(|f| {
        !matches!(
            f.get("type").and_then(Value::as_str),
            Some("sheet_flange" | "fillet" | "chamfer")
        )
    });
    let modified = solids.next().is_some();
    if !attached && changed {
        return Err(
            "an edge flange on a base sheet that earlier features changed is not supported yet"
                .to_owned(),
        );
    }
    let reason = if attached {
        "an attached plate needs one closed, non-crossing base perimeter with distinct straight edges; curved, disconnected, or collinear base edges are not supported yet"
    } else {
        NOT_ONE_RING
    };
    let sketch = ctx
        .sketches
        .values()
        .find(|sketch| Some(sketch.feature) == base.get("sketch").and_then(Value::as_u64))
        .ok_or(reason)?;
    let mapped = preceding
        .iter()
        .find(|f| f.get("id") == base.get("sketch"))
        .ok_or(reason)?;
    let curves = mapped
        .pointer("/sketch/curves")
        .and_then(Value::as_array)
        .ok_or(reason)?;
    let profiles = base.get("profiles").ok_or(reason)?;
    let (ring, outline) = if attached {
        (profile_ring(sketch, curves, profiles).ok_or(reason)?, None)
    } else {
        flange_ring(sketch, curves, profiles)?
    };
    let rule = base.get("rule").and_then(Value::as_str).ok_or(reason)?;
    let rule = ctx
        .sheet_rules
        .iter()
        .find(|known| known.name == rule)
        .ok_or(reason)?;
    let thickness = rule.thickness;
    let sign = if base.get("flip").and_then(Value::as_bool) == Some(true) {
        -1.0
    } else {
        1.0
    };
    let shift = |p: V3| -> V3 {
        let [x, y, z] = p;
        let [nx, ny, nz] = sketch.normal;
        [
            x + sign * thickness * nx,
            y + sign * thickness * ny,
            z + sign * thickness * nz,
        ]
    };
    let perimeter = ring.len();
    let area = match &outline {
        Some(outline) => outline.area(),
        None => super::crossing::signed_area(ring.iter().copied()),
    };
    let mut outward = Vec::new();
    for (a, b) in &ring {
        let direction = difference(sketch.world(*b), sketch.world(*a));
        outward.push(scale(
            cross(direction, sketch.normal),
            area.signum() / dot(direction, direction).sqrt(),
        ));
    }
    let mut edges = Vec::new();
    for top in [false, true] {
        for (a, b) in &ring {
            let (a, b) = (sketch.world(*a), sketch.world(*b));
            edges.push(if top { (shift(a), shift(b)) } else { (a, b) });
        }
    }
    for (p, _) in &ring {
        let p = sketch.world(*p);
        edges.push((p, shift(p)));
    }
    let [nx, ny, nz] = sketch.normal;
    let growth = [sign * nx, sign * ny, sign * nz];
    let mut base = Base {
        edges,
        thickness,
        k_factor: rule.k_factor.unwrap_or(DEFAULT_K_FACTOR),
        growth,
        origin: sketch.origin,
        perimeter,
        outward,
        modified,
        tips: Vec::new(),
        flanged: Vec::new(),
        short: Vec::new(),
        outline,
    };
    let (tips, flanged, short) = tip_edges(ctx, preceding, &base, attached);
    base.tips = tips;
    base.flanged = flanged;
    base.short = short;
    Ok(base)
}

/// Whether the source of the history under way is a Creo file.
pub(super) fn from_creo(ctx: &Context) -> bool {
    ctx.source
        .and_then(|model| model.ir.source.as_ref())
        .is_some_and(|source| source.format() == "creo")
}

/// Which side of its sketch a Creo flat sheet that states none lies on, read from the saved
/// body: `Some(true)` is against the sketch's normal. The sheet must be the first shape, and
/// the sole saved solid must hold, within the profile's extent, a flat face on the sketch
/// plane and one a thickness from it, both facing out of the same slab. `None` when the
/// faces show neither side or both, or anything needed is missing.
pub(super) fn side_from_body(ctx: &Context, preceding: &[Value], wall: &Value) -> Option<bool> {
    if !from_creo(ctx) || !preceding.iter().all(super::keeps_bodies) {
        return None;
    }
    let [body] = ctx.arena("bodies") else {
        return None;
    };
    if body.get("kind").and_then(Value::as_str) != Some("solid")
        || body.get("transform").is_some_and(|t| !t.is_null())
    {
        return None;
    }
    let sketch_id = wall.get("sketch").and_then(Value::as_u64)?;
    let sketch = ctx
        .sketches
        .values()
        .find(|sketch| sketch.feature == sketch_id)?;
    let curves = preceding
        .iter()
        .find(|f| f.get("id").and_then(Value::as_u64) == Some(sketch_id))?
        .pointer("/sketch/curves")?
        .as_array()?;
    let ring = profile_ring(sketch, curves, wall.get("profiles")?)?;
    let rule = wall.get("rule").and_then(Value::as_str)?;
    let thickness = ctx
        .sheet_rules
        .iter()
        .find(|known| known.name == rule)?
        .thickness;
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for (start, _) in &ring {
        for ((lo, hi), value) in min.iter_mut().zip(max.iter_mut()).zip(start) {
            *lo = lo.min(*value);
            *hi = hi.max(*value);
        }
    }
    let flat: Vec<(f64, f64)> = ctx
        .arena("faces")
        .iter()
        .filter_map(|face| face_over(ctx, face, sketch, (min, max)))
        .collect();
    let holds = |height: f64, facing: f64| {
        flat.iter()
            .any(|&(at, toward)| (at - height).abs() <= ON_FACE && toward * facing > 0.0)
    };
    let along = holds(0.0, -1.0) && holds(thickness, 1.0);
    let against = holds(0.0, 1.0) && holds(-thickness, -1.0);
    (along != against).then_some(against)
}

/// Distance (mm) within which a saved vertex or face lies where the sheet puts it.
const ON_FACE: f64 = 1e-6;

/// A flat face parallel to `sketch` whose every vertex lies within the extent of the
/// profile: its height over the sketch plane, and whether it faces along the normal (1) or
/// against it (-1).
fn face_over(
    ctx: &Context,
    face: &Value,
    sketch: &super::sketch::Mapped,
    (min, max): (P2, P2),
) -> Option<(f64, f64)> {
    let surface = ctx.row("surfaces", face.get("surface")?.as_str()?)?;
    let geometry = surface.pointer("/geometry/value")?;
    if geometry.get("kind")?.as_str()? != "plane" {
        return None;
    }
    let normal = super::sketch::unit(v3(geometry.get("normal"))?)?;
    let parallel = dot(normal, sketch.normal);
    if (parallel.abs() - 1.0).abs() > 1e-9 {
        return None;
    }
    let toward = match face.get("sense")?.as_str()? {
        "forward" => parallel.signum(),
        "reversed" => -parallel.signum(),
        _ => return None,
    };
    let height = dot(
        difference(v3(geometry.get("origin"))?, sketch.origin),
        sketch.normal,
    );
    let [u_min, v_min] = min;
    let [u_max, v_max] = max;
    let mut vertices = 0usize;
    for lp in super::cap::face_loops(face) {
        let coedges = ctx.row("loops", lp)?.pointer("/boundary/coedges")?;
        for coedge in coedges.as_array()? {
            let coedge = ctx.row("coedges", coedge.as_str()?)?;
            let edge = ctx.row("edges", coedge.get("edge")?.as_str()?)?;
            for end in ["start", "end"] {
                let vertex = ctx.row("vertices", edge.get("ends")?.get(end)?.as_str()?)?;
                let point = ctx.row("points", vertex.get("point")?.as_str()?)?;
                let at = difference(v3(point.get("position"))?, sketch.origin);
                let (u, v) = (dot(at, sketch.x_dir), dot(at, sketch.y_dir));
                if u < u_min - ON_FACE
                    || u > u_max + ON_FACE
                    || v < v_min - ON_FACE
                    || v > v_max + ON_FACE
                    || (dot(at, sketch.normal) - height).abs() > ON_FACE
                {
                    return None;
                }
                vertices = vertices.saturating_add(1);
            }
        }
    }
    (vertices >= 3).then_some((height, toward))
}

/// The free ends of the edge flanges earlier mapped features built, where a next flange may
/// attach when the source history stacks flanges, and the sides of the base they grew from.
/// Only a right-angle flange's end is placed; an edge on another matches nothing and is refused.
///
/// An attached plate is only proven on the outer edge of a flange standing on the base itself.
fn tip_edges(
    ctx: &Context,
    preceding: &[Value],
    base: &Base,
    attached: bool,
) -> (Vec<Tip>, Vec<usize>, Vec<usize>) {
    let mut tips: Vec<Tip> = Vec::new();
    let mut flanged = Vec::new();
    let mut short = Vec::new();
    let mut wall = 0;
    for flange in preceding
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str) == Some("sheet_flange"))
    {
        let Some(size) = flange
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|id| ctx.sheet_flanges.get(&id))
        else {
            continue;
        };
        let Some(picks) = flange.get("edges").and_then(Value::as_array) else {
            continue;
        };
        for point in picks.iter().filter_map(point3) {
            let parent = if let Some((side, edge)) = base.face_edge(point) {
                if !attached {
                    flanged.push(side);
                }
                match size.span {
                    Some((a, b)) => {
                        short.push(side);
                        Tip { a, b, ..edge }
                    }
                    None => edge,
                }
            } else if attached {
                continue;
            } else {
                let mut found = tips.iter().filter(|tip| on_segment(point, tip.a, tip.b));
                let (Some(&tip), None) = (found.next(), found.next()) else {
                    continue;
                };
                // The bend takes the place of both edges of that end.
                tips.retain(|other| other.wall != tip.wall);
                tip
            };
            // The end of a wall whose inner face is at the edge, whose bend is tangent to the
            // side, or that stops short of its edge's ends by an unproven stretch is not placed.
            if (size.angle - std::f64::consts::FRAC_PI_2).abs() > 1e-9
                || matches!(
                    flange.get("position").and_then(Value::as_str),
                    Some("material_outside" | "tangent")
                )
                || (size.span.is_none()
                    && ["start_setback", "end_setback"]
                        .iter()
                        .any(|key| flange.get(*key).is_some()))
            {
                continue;
            }
            wall += 1;
            // The height runs from the face opposite the picked edge. The wall's outer face is
            // flush with the edge, or a bend radius and a thickness beyond it.
            let up = scale(parent.rise, size.height - base.thickness);
            let out = if size.outside {
                size.radius + base.thickness
            } else {
                0.0
            };
            let tip = |across: f64, rise: V3| {
                let off = sum(up, scale(parent.outward, across));
                Tip {
                    a: sum(parent.a, off),
                    b: sum(parent.b, off),
                    rise,
                    outward: parent.rise,
                    wall,
                }
            };
            tips.push(tip(out, parent.outward));
            if !attached {
                tips.push(tip(out - base.thickness, scale(parent.outward, -1.0)));
            }
        }
    }
    (tips, flanged, short)
}

/// A length written as a bare number or as `"{x} mm"`.
fn millimetres(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    if let Some(n) = value.as_f64() {
        return Some(n);
    }
    let text = value.as_str()?;
    text.strip_suffix(" mm")?
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
}

/// A stored `[x, y, z]` point.
fn point3(value: &Value) -> Option<V3> {
    let a = value.as_array()?;
    Some([
        a.first()?.as_f64()?,
        a.get(1)?.as_f64()?,
        a.get(2)?.as_f64()?,
    ])
}

/// Preserve the existing rectangular edge-flange proof and edge ordering.
fn rectangular_ring(sketch: &super::sketch::Mapped, curves: &[Value]) -> Option<Vec<(P2, P2)>> {
    if curves.iter().filter(|curve| !construction(curve)).count() != 4 {
        return None;
    }
    let mut lines = Vec::new();
    for shape in sketch.shapes.values() {
        let Shape::Curve(curve) = shape else {
            continue;
        };
        if curves.get(curve.index).is_some_and(construction) {
            continue;
        }
        if curve.kind != "line" {
            return None;
        }
        let a = sketch.points.get(curve.start?)?.1;
        let b = sketch.points.get(curve.end?)?.1;
        lines.push((a, b));
    }
    if lines.len() != 4 {
        return None;
    }
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for (a, b) in &lines {
        for (i, (lo, hi)) in min.iter_mut().zip(max.iter_mut()).enumerate() {
            for p in [a, b] {
                let v = p.get(i).copied()?;
                *lo = lo.min(v);
                *hi = hi.max(v);
            }
        }
    }
    let [x0, y0] = min;
    let [x1, y1] = max;
    if x1 - x0 < 1e-6 || y1 - y0 < 1e-6 {
        return None;
    }
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let ring: Vec<_> = corners
        .iter()
        .copied()
        .zip(corners.iter().copied().cycle().skip(1))
        .collect();
    for (a, b) in &ring {
        if lines
            .iter()
            .filter(|(c, d)| (a == c && b == d) || (a == d && b == c))
            .count()
            != 1
        {
            return None;
        }
    }
    Some(ring)
}

fn construction(curve: &Value) -> bool {
    curve.get("construction").and_then(Value::as_bool) == Some(true)
}

const NOT_ONE_RING: &str = "an edge flange on a base sheet whose outline is not one simple closed ring (it has a hole, a second outline, or curves that cross or stay open) is not supported yet";
const OTHER_CURVE: &str = "an edge flange on a base sheet with a curve other than lines and arcs in its outline is not supported yet";
const COLLINEAR: &str = "an edge flange on a base sheet whose outline has two edges end to end in one straight line is not supported yet";

/// One segment of an emitted outline: a whole source line, or one chord of an arc.
struct Segment {
    a: P2,
    b: P2,
    line: bool,
}

/// The segments of the emitted profile curves, ignoring construction geometry. Only a selection
/// that takes every solid curve as one perimeter is admitted: extra solid curves could subdivide
/// or merge its edges.
fn profile_segments(
    sketch: &super::sketch::Mapped,
    curves: &[Value],
    selection: &Value,
) -> Result<Vec<Segment>, &'static str> {
    let solid = || curves.iter().filter(|curve| !construction(curve));
    if solid().count() > super::crossing::MAX_LINES {
        return Err(NOT_ONE_RING);
    }
    let selected = match selection.get("type").and_then(Value::as_str) {
        Some("all") => None,
        Some("curves") => match selection.get("loops").and_then(Value::as_array) {
            Some(loops) if loops.len() == 1 => loops
                .first()
                .and_then(Value::as_array)
                .map(Some)
                .ok_or(NOT_ONE_RING)?,
            _ => return Err(NOT_ONE_RING),
        },
        Some("whole_boundaries") => {
            let regions = selection.get("profiles").and_then(Value::as_array);
            let region = match regions.map(Vec::as_slice) {
                Some([region]) => region,
                _ => return Err(NOT_ONE_RING),
            };
            if region
                .get("holes")
                .and_then(Value::as_array)
                .is_none_or(|holes| !holes.is_empty())
            {
                return Err(NOT_ONE_RING);
            }
            Some(
                region
                    .get("outer")
                    .and_then(Value::as_array)
                    .ok_or(NOT_ONE_RING)?,
            )
        }
        _ => return Err(NOT_ONE_RING),
    };
    if selected.is_some_and(|selected| {
        selected.len() > super::crossing::MAX_LINES || selected.len() != solid().count()
    }) {
        return Err(NOT_ONE_RING);
    }
    let by_id: std::collections::BTreeMap<_, _> = sketch
        .shapes
        .values()
        .filter_map(|shape| match shape {
            Shape::Curve(curve) => Some((curve.id.as_str(), curve)),
            _ => None,
        })
        .collect();
    let mut segments = Vec::new();
    for curve in solid() {
        let id = curve
            .get("id")
            .and_then(Value::as_str)
            .ok_or(NOT_ONE_RING)?;
        if selected.is_some_and(|selected| {
            selected
                .iter()
                .filter(|pick| pick.as_str() == Some(id))
                .count()
                != 1
        }) {
            return Err(NOT_ONE_RING);
        }
        let mapped = by_id.get(id).ok_or(NOT_ONE_RING)?;
        let at = |index: Option<usize>| {
            index
                .and_then(|index| sketch.points.get(index))
                .map(|point| point.1)
                .ok_or(NOT_ONE_RING)
        };
        match mapped.kind {
            "line" => segments.push(Segment {
                a: at(mapped.start)?,
                b: at(mapped.end)?,
                line: true,
            }),
            "arc" => {
                // The emitted arc runs counter-clockwise from `a` to `b` about `c`, whichever
                // way the source's did.
                let emitted = |key: &str| {
                    at(curve
                        .get(key)
                        .and_then(Value::as_u64)
                        .and_then(|index| usize::try_from(index).ok()))
                };
                chords(emitted("c")?, emitted("a")?, emitted("b")?, &mut segments)?;
            }
            _ => return Err(OTHER_CURVE),
        }
    }
    Ok(segments)
}

/// Follows a counter-clockwise arc with chords of at most an eighth of a half turn.
fn chords([cx, cy]: P2, a: P2, b: P2, segments: &mut Vec<Segment>) -> Result<(), &'static str> {
    let angle = |[x, y]: P2| (y - cy).atan2(x - cx);
    let [ax, ay] = a;
    let radius = (ax - cx).hypot(ay - cy);
    let start = angle(a);
    let sweep = (angle(b) - start).rem_euclid(std::f64::consts::TAU);
    if !(radius > 0.0 && sweep > 1e-9) {
        return Err(NOT_ONE_RING);
    }
    let step = std::f64::consts::PI / 8.0;
    // At least two chords, so a half circle closed by one line still spans an area.
    let mut count = 2u32;
    while f64::from(count) * step < sweep && count < 16 {
        count += 1;
    }
    let mut from = a;
    for index in 1..=count {
        let to = if index == count {
            b
        } else {
            let turn = start + sweep * f64::from(index) / f64::from(count);
            [cx + radius * turn.cos(), cy + radius * turn.sin()]
        };
        segments.push(Segment {
            a: from,
            b: to,
            line: false,
        });
        from = to;
    }
    Ok(())
}

/// The vertices of the one simple ring the segments close, in order.
fn closed_ring(segments: &[Segment]) -> Option<Vec<P2>> {
    let ends: Vec<_> = segments.iter().map(|s| (s.a, s.b)).collect();
    super::crossing::line_ring(&ends)
}

/// Read actual emitted profile lines, ignoring construction geometry. Only a single simple
/// perimeter is admitted: holes, disconnected regions, curves, and merged collinear edges
/// need a different proof of which edges SolidCraft builds.
fn profile_ring(
    sketch: &super::sketch::Mapped,
    curves: &[Value],
    selection: &Value,
) -> Option<Vec<(P2, P2)>> {
    let segments = profile_segments(sketch, curves, selection).ok()?;
    if segments.iter().any(|segment| !segment.line) {
        return None;
    }
    let ring = closed_ring(&segments)?;
    Some(
        ring.iter()
            .copied()
            .zip(ring.iter().copied().cycle().skip(1))
            .collect(),
    )
}

/// The straight edges of an edge flange's base that a flange can be picked on, and the outline
/// around them when it is not one plain rectangle.
type FlangeRing = (Vec<(P2, P2)>, Option<Outline>);

fn flange_ring(
    sketch: &super::sketch::Mapped,
    curves: &[Value],
    selection: &Value,
) -> Result<FlangeRing, &'static str> {
    // A plain rectangle read whole keeps its own edge order and needs no further proof.
    if selection.get("type").and_then(Value::as_str) == Some("all") {
        if let Some(ring) = rectangular_ring(sketch, curves) {
            return Ok((ring, None));
        }
    }
    let segments = profile_segments(sketch, curves, selection)?;
    if let Some(ring) = rectangular_ring(sketch, curves) {
        return Ok((ring, None));
    }
    let lines: Vec<&Segment> = segments.iter().filter(|segment| segment.line).collect();
    let along = |s: &Segment| [s.b[0] - s.a[0], s.b[1] - s.a[1]];
    for (index, one) in lines.iter().enumerate() {
        for other in lines.iter().skip(index + 1) {
            let joined = [one.a, one.b]
                .iter()
                .any(|p| same_point(*p, other.a) || same_point(*p, other.b));
            let ([ux, uy], [vx, vy]) = (along(one), along(other));
            if joined && (ux * vy - uy * vx).abs() <= 1e-8 * ux.hypot(uy) * vx.hypot(vy) {
                return Err(COLLINEAR);
            }
        }
    }
    let ring = closed_ring(&segments).ok_or(NOT_ONE_RING)?;
    let mut sides = Vec::new();
    let mut straight = Vec::new();
    for (index, (a, b)) in ring
        .iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
        .enumerate()
    {
        if lines.iter().any(|line| {
            (same_point(line.a, a) && same_point(line.b, b))
                || (same_point(line.a, b) && same_point(line.b, a))
        }) {
            sides.push((a, b));
            straight.push(index);
        }
    }
    if sides.is_empty() {
        return Err(NOT_ONE_RING);
    }
    Ok((sides, Some(Outline { ring, straight })))
}

fn same_point(a: P2, b: P2) -> bool {
    super::sketch::distance(a, b) <= 1e-7
}

/// The outline of a base sheet that is not one plain rectangle.
struct Outline {
    /// Every vertex in order. Arcs are followed by chords.
    ring: Vec<P2>,
    /// The ring edges that are whole source lines, in the order of the base's edges: edge `i`
    /// runs from vertex `i`.
    straight: Vec<usize>,
}

impl Outline {
    /// Signed area, positive for a counter-clockwise ring.
    fn area(&self) -> f64 {
        super::crossing::signed_area(
            self.ring
                .iter()
                .copied()
                .zip(self.ring.iter().copied().cycle().skip(1)),
        )
    }

    fn vertex(&self, index: usize) -> Option<P2> {
        self.ring.get(index.checked_rem(self.ring.len())?).copied()
    }

    /// Proves the flanges of one step, on top of the base's earlier ones, are certain on this
    /// outline. `setback` is how far the bend cuts the sheet back from its edge, if it does.
    fn prove(&self, base: &Base, picks: &[V3], setback: Option<f64>) -> Result<(), String> {
        let sides: Vec<usize> = picks
            .iter()
            .filter_map(|&point| base.face_edge(point).map(|(side, _)| side))
            .collect();
        for &side in &sides {
            self.side(side, setback)?;
            for &other in sides.iter().chain(&base.flanged) {
                if self.meet_askew(side, other) {
                    return Err("two flanges on neighboring edges of the base sheet meet at a corner that is not square; this is not supported yet".to_owned());
                }
            }
        }
        Ok(())
    }

    /// Whether two straight sides share a corner that is not a right angle.
    fn meet_askew(&self, one: usize, other: usize) -> bool {
        let edge = |side: usize| {
            let from = *self.straight.get(side)?;
            let (a, b) = (self.vertex(from)?, self.vertex(from + 1)?);
            Some((from, [b[0] - a[0], b[1] - a[1]]))
        };
        let (Some((i, u)), Some((j, v))) = (edge(one), edge(other)) else {
            return false;
        };
        let n = self.ring.len();
        ((i + 1) % n == j || (j + 1) % n == i) && !square(u, v)
    }

    /// Proves a flange on straight side `side` stands clear of the rest of the sheet.
    fn side(&self, side: usize, setback: Option<f64>) -> Result<(), String> {
        const TOL: f64 = 1e-6;
        let missing = || "its input edge is not on the base sheet's outline".to_owned();
        let n = self.ring.len();
        let from = *self.straight.get(side).ok_or_else(missing)?;
        let a = self.vertex(from).ok_or_else(missing)?;
        let b = self.vertex(from + 1).ok_or_else(missing)?;
        let before = self.vertex(from + n - 1).ok_or_else(missing)?;
        let after = self.vertex(from + 2).ok_or_else(missing)?;
        let length = super::sketch::distance(a, b);
        let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        // Into the sheet: left of a counter-clockwise ring's edge.
        let turn = self.area().signum();
        let inward = [-turn * along[1], turn * along[0]];
        let measure = |p: P2, axis: P2| (p[0] - a[0]) * axis[0] + (p[1] - a[1]) * axis[1];
        let depth = |p: P2| measure(p, inward);
        if depth(before) < -TOL || depth(after) < -TOL {
            return Err("its flange edge ends at an inward corner of the base sheet, where the relief SolidCraft would cut is not proven; this is not supported yet".to_owned());
        }
        if self.ring.iter().any(|&p| depth(p) < -TOL) {
            return Err("other parts of the base sheet's outline reach past the line of its flange edge; this is not supported yet".to_owned());
        }
        let Some(setback) = setback else {
            return Ok(());
        };
        // The neighbor is a whole line that leaves its corner square to the picked edge.
        let corner = |edge: usize, p: P2, at: f64| {
            self.straight.contains(&(edge % n)) && (measure(p, along) - at).abs() <= TOL
        };
        if !(corner(from + n - 1, before, 0.0) && corner(from + 1, after, length)) {
            return Err("its flange edge does not end in two square corners, and its bend cuts the sheet back there; this is not supported yet".to_owned());
        }
        let crowded = self.ring.iter().enumerate().any(|(index, &p)| {
            index != from
                && index != (from + 1) % n
                && (-TOL..=length + TOL).contains(&measure(p, along))
                && depth(p) < setback - TOL
        });
        if crowded {
            return Err("the base sheet is narrower behind its flange edge than its bend cuts back; this is not supported yet".to_owned());
        }
        Ok(())
    }
}

fn square([ux, uy]: P2, [vx, vy]: P2) -> bool {
    (ux * vx + uy * vy).abs() <= 1e-9 * ux.hypot(uy) * vx.hypot(vy)
}

fn difference(a: V3, b: V3) -> V3 {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax - bx, ay - by, az - bz]
}

fn sum(a: V3, b: V3) -> V3 {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax + bx, ay + by, az + bz]
}

fn near(a: V3, b: V3) -> bool {
    let d = difference(a, b);
    dot(d, d) < 1e-12
}

fn on_segment(p: V3, a: V3, b: V3) -> bool {
    let d = difference(b, a);
    let t = dot(difference(p, a), d) / dot(d, d);
    let [x, y, z] = a;
    let [dx, dy, dz] = d;
    (0.0..=1.0).contains(&t) && near(p, [x + t * dx, y + t * dy, z + t * dz])
}

/// On the segment, or within vertex noise of either endpoint: rebuilt edges carry
/// sub-vertex wobble that a source edge's exact vertices can sit a hair past.
fn near_edge(p: V3, a: V3, b: V3) -> bool {
    on_segment(p, a, b) || near(p, a) || near(p, b)
}

/// CADIR hems retain developed lengths; SolidCraft accepts an outer-face length.
pub(super) fn hem_refusal(definition: &Value) -> String {
    let reason = match definition.get("direction").and_then(Value::as_str) {
        Some("unresolved") => "a hem with unresolved fold direction is not supported yet",
        _ => match definition.pointer("/form/kind").and_then(Value::as_str) {
            Some("flat" | "open") => {
                "a hem specified by developed length is not supported yet; SolidCraft requires length to the outer face"
            }
            Some("gap_length") => "an unresolved flat-or-open hem is not supported yet",
            Some("rolled") => "a rolled hem is not supported yet",
            Some("teardrop") => "a teardrop hem is not supported yet",
            _ => "this hem form is not supported yet",
        },
    };
    reason.to_owned()
}

/// A plate attached to a sheet edge together with its paired bend, written as one 90 degree
/// edge flange. SolidCraft has no feature that joins a separate plate, so only a rectangular
/// plate that spans the whole edge, stands square to the sheet and starts where the bend ends
/// is the same shape as an edge flange. The bend feature is consumed with its plate.
pub(super) fn attached_plate(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    const TOL: f64 = 1e-4;
    let selection = definition
        .get("attachment")
        .ok_or("an attached plate has no selected sheet edge to attach to")?;
    let (state, selected) = selected_edges(feature, selection, ctx)?;
    let plate_id = feature.get("id").and_then(Value::as_str);
    let bend = ctx
        .model
        .get("features")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|f| {
            let op = super::operation(f);
            super::operation_kind(f) == Some("sheet_metal_bend")
                && op.get("plate").and_then(Value::as_str) == plate_id
        })
        .ok_or("its paired bend is missing, so the plate has no joining region")?;
    let bend_id = bend
        .get("id")
        .and_then(Value::as_str)
        .ok_or("its paired bend has no id")?
        .to_owned();
    let radius = number(super::operation(bend).get("inside_radius"))
        .filter(|r| *r > 0.0)
        .ok_or("its bend radius is not given")?;
    let thickness = number(definition.get("thickness"))
        .filter(|t| *t > 0.0)
        .ok_or("its thickness is not given")?;
    let base = base_edges(ctx, preceding, true)?;
    if (thickness - base.thickness).abs() > TOL {
        return Err("its thickness differs from the base sheet's".to_owned());
    }
    let picks = prove_picks(&ctx.whole(state), selected, &base)?;
    let (pick, others) = picks
        .split_first()
        .ok_or("a plate needs at least one attached edge")?;
    let (sketch_id, _) = profile(definition.get("profile"), ctx)?;
    let sketch = ctx
        .sketches
        .get(&sketch_id)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let corners = rectangle(sketch)
        .ok_or("an attached plate whose profile is not one rectangle is not supported yet")?;
    let (a, b) = pick.ends;
    let along = difference(b, a);
    let length = dot(along, along).sqrt();
    // Inventor builds the plate once on each attached edge: the same rectangle, standing
    // square on the same side of the body. A perimeter flange reaches the far edges of a
    // non-square base, so the further edges only need to stand on the same side.
    for other in others {
        if other.face != pick.face {
            return Err(
                "a plate attached along edges on both faces of the base sheet is not supported yet"
                    .to_owned(),
            );
        }
    }
    let e = scale(along, 1.0 / length);
    let normal = sketch.normal;
    if dot(normal, e).abs() > 1e-6 || dot(normal, pick.rise).abs() > 1e-6 {
        return Err("a plate not square to the base sheet is not supported yet".to_owned());
    }
    // The profile's winding supplies the local outward direction even at a concave edge.
    let out = pick.outward;
    let offset = dot(difference(sketch.origin, a), out);
    if offset.abs() > TOL && (offset + thickness).abs() > TOL {
        return Err(
            "a plate not flush with the end face of the sheet is not supported yet".to_owned(),
        );
    }
    // The flange rises from the picked side: up or down from a base face, outward from a tip.
    let rise = pick.rise;
    let outer = pick.outer;
    let mut near = f64::INFINITY;
    let mut far = f64::NEG_INFINITY;
    for corner in corners {
        let at = dot(difference(corner, a), e);
        if at.abs() > TOL && (at - length).abs() > TOL {
            return Err(
                "a plate that does not span the whole edge is not supported yet".to_owned(),
            );
        }
        let up = dot(difference(corner, outer), rise);
        near = near.min(up);
        far = far.max(up);
    }
    // The plate starts where its bend ends, or, as Inventor stores a flange whose height is
    // measured from where the outer faces meet, at the outer face itself; either way its far
    // end is the flange's height from the outer face.
    if (near - (radius + thickness)).abs() > TOL && near.abs() > TOL {
        return Err(format!(
            "a plate that does not start where its 90 degree bend ends is not supported yet \
             (it starts {near:.4} mm from the sheet's outer face, the bend ends at {:.4} mm)",
            radius + thickness
        ));
    }
    ctx.consumed_bends.insert(bend_id);
    let id = ctx.id();
    ctx.sheet_flanges.insert(
        id,
        FlangeSize {
            height: far,
            angle: std::f64::consts::FRAC_PI_2,
            radius,
            outside: false,
            span: None,
        },
    );
    Ok(json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Flange{id}")),
        "type": "sheet_flange", "suppressed": false,
        "edges": picks.iter().map(|pick| pick.point).collect::<Vec<_>>(),
        "height": format!("{} mm", super::helpers::clean(far)),
        "angle": "90 deg", "radius": format!("{radius} mm"), "position": "inside",
    }))
}

/// The four world-space corners of a sketch that is exactly one rectangle of four lines.
fn rectangle(sketch: &super::sketch::Mapped) -> Option<[V3; 4]> {
    let mut corners: Vec<V3> = Vec::new();
    let mut lines = Vec::new();
    for shape in sketch.shapes.values() {
        let Shape::Curve(curve) = shape else {
            continue;
        };
        if curve.kind != "line" {
            return None;
        }
        let a = sketch.world(sketch.points.get(curve.start?)?.1);
        let b = sketch.world(sketch.points.get(curve.end?)?.1);
        for p in [a, b] {
            if !corners.iter().any(|c| near(*c, p)) {
                corners.push(p);
            }
        }
        lines.push((a, b));
    }
    let [c0, c1, c2, c3] = <[V3; 4]>::try_from(corners).ok()?;
    if lines.len() != 4 {
        return None;
    }
    // The corner farthest from the first is its diagonal; the other two are its neighbors.
    let mut rest = [c1, c2, c3];
    rest.sort_by(|p, q| {
        let (dp, dq) = (difference(*p, c0), difference(*q, c0));
        dot(dp, dp).total_cmp(&dot(dq, dq))
    });
    let [n1, n2, diagonal] = rest;
    let (s1, s2) = (difference(n1, c0), difference(n2, c0));
    let scale_of = dot(s1, s1).max(dot(s2, s2));
    if scale_of < 1e-12
        || dot(s1, s2).abs() > 1e-9 * scale_of
        || !near(
            diagonal,
            [
                c0[0] + s1[0] + s2[0],
                c0[1] + s1[1] + s2[1],
                c0[2] + s1[2] + s2[2],
            ],
        )
    {
        return None;
    }
    let (l1, l2) = (dot(s1, s1).sqrt(), dot(s2, s2).sqrt());
    let sides = lines.iter().all(|(a, b)| {
        let d = difference(*b, *a);
        let len = dot(d, d).sqrt();
        (len - l1).abs() < 1e-6 || (len - l2).abs() < 1e-6
    });
    sides.then_some([c0, n1, diagonal, n2])
}

fn scale(a: V3, k: f64) -> V3 {
    let [x, y, z] = a;
    [x * k, y * k, z * k]
}

/// The reason a bend not consumed by its plate cannot be mapped.
pub(super) fn bend_refusal() -> String {
    "a bend whose attached plate was not written with it as an edge flange is not supported yet"
        .to_owned()
}

/// A sheet rule a sheet-metal feature uses: its thickness, and the bend radius and K-factor
/// when the feature states them.
#[derive(Clone)]
pub(super) struct SheetRule {
    pub(super) thickness: f64,
    /// The parameter expression that drives the thickness, where the source has one.
    pub(super) thickness_expression: Option<String>,
    pub(super) radius: Option<f64>,
    pub(super) k_factor: Option<f64>,
    /// The source sheet's bend-relief width and gap in mm, where the source gives them.
    pub(super) relief_width: Option<f64>,
    /// The bend relief's depth past the bend in mm; SolidCraft's own where not given.
    pub(super) relief_depth: Option<f64>,
    pub(super) gap: Option<f64>,
    /// Set only for a corner whose stored relief form is proved to be a tear. An untouched
    /// Inventor corner stores the style default, which is not a decoded tear, so it stays a notch.
    pub(super) tear_corner: bool,
    /// A corner relief of a stated shape and size (diameter or width) in mm, around the point
    /// where the center lines of the two bends cross in the flat sheet.
    pub(super) corner_relief: Option<(CornerRelief, f64)>,
    pub(super) name: String,
}

impl SheetRule {
    /// The SolidCraft rule.
    pub(super) fn value(&self) -> Value {
        let mut value = rule(
            &self.name,
            self.thickness,
            self.radius,
            self.k_factor,
            self.relief_width,
            self.gap,
            self.tear_corner,
        );
        if let Some(fields) = value.as_object_mut() {
            if let Some(expression) = &self.thickness_expression {
                fields.insert("thickness".to_owned(), json!(expression));
            }
            if let Some(depth) = self.relief_depth {
                fields.insert("relief_depth".to_owned(), json!(format!("{depth} mm")));
            }
            if let Some((_, size)) = self.corner_relief {
                fields.insert("corner_relief".to_owned(), json!(format!("{size} mm")));
            }
        }
        if let Some((shape, _)) = self.corner_relief {
            value = with_relief(value, shape);
        }
        value
    }

    /// A name that tells apart every setting the rule was given, since the parts of an assembly
    /// share rules by name.
    fn full_name(&self) -> String {
        let mut name = format!("Sheet {} mm", self.thickness);
        if let Some(radius) = self.radius {
            name.push_str(&format!(" R{radius}"));
        }
        if let Some(k_factor) = self.k_factor {
            name.push_str(&format!(" K{k_factor}"));
        }
        if let (Some(width), Some(depth)) = (self.relief_width, self.relief_depth) {
            name.push_str(&format!(" relief {width} x {depth} mm"));
        }
        if let Some(gap) = self.gap {
            name.push_str(&format!(" gap {} mm", super::helpers::clean(gap)));
        }
        if let Some((shape, size)) = self.corner_relief {
            name.push_str(&format!(" {} corner {size} mm", shape.schema_name()));
        }
        if let Some(expression) = &self.thickness_expression {
            name.push_str(&format!(" ({expression})"));
        }
        name
    }
}

/// A SolidCraft sheet rule of `thickness` mm, named after it, with SolidCraft's own defaults
/// for everything else but the bend radius, K-factor, relief width and gap, where given. The
/// corner relief is a notch unless `tear_corner` says the source corner is proved to be a tear.
pub(super) fn rule(
    name: &str,
    thickness: f64,
    radius: Option<f64>,
    k_factor: Option<f64>,
    relief_width: Option<f64>,
    gap: Option<f64>,
    tear_corner: bool,
) -> Value {
    json!({
        "name": name,
        "thickness": format!("{thickness} mm"),
        "bend_radius": radius.map_or_else(|| "Thickness".to_owned(), |r| format!("{r} mm")),
        "k_factor": k_factor.unwrap_or(DEFAULT_K_FACTOR).to_string(),
        "relief_width": relief_width.map_or_else(|| "Thickness".to_owned(), |w| format!("{w} mm")),
        "relief_depth": "Thickness * 0.5",
        "corner_relief": "Thickness * 4.0",
        "corner_relief_shape": if tear_corner { "tear" } else { "notch" },
        "hem_gap": "0.01 mm",
        "gap": gap.map_or_else(|| "Thickness".to_owned(), |g| format!("{g} mm")),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::sketch::{Curve, Mapped, Shape};
    use super::*;

    fn line(index: usize, a: usize, b: usize) -> Shape {
        Shape::Curve(Curve {
            pieces: Vec::new(),
            index,
            id: format!("l{}", index + 1),
            kind: "line",
            start: Some(a),
            end: Some(b),
            center: None,
        })
    }

    /// A sketch on XY with the open chain (0,0) - (20,0) - (20,15) as entities e1, e2, a
    /// detached line e3 and the closing line e4 back to the start.
    fn sketch() -> Mapped {
        let shapes = [
            ("e1", line(0, 1, 2)),
            ("e2", line(1, 2, 3)),
            ("e3", line(2, 4, 5)),
            ("e4", line(3, 3, 1)),
        ];
        Mapped {
            feature: 7,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 0.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: vec![
                ("origin".to_owned(), [0.0, 0.0]),
                ("l1.start".to_owned(), [0.0, 0.0]),
                ("l1.end".to_owned(), [20.0, 0.0]),
                ("l2.end".to_owned(), [20.0, 15.0]),
                ("l3.start".to_owned(), [50.0, 0.0]),
                ("l3.end".to_owned(), [60.0, 0.0]),
            ],
            shapes: shapes
                .into_iter()
                .map(|(id, shape)| (id.to_owned(), shape))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn definition(change: Value) -> Value {
        let mut full = json!({
            "profile": chain(&["e1", "e2"]),
            "direction": {"x": 0.0, "y": 0.0, "z": 1.0},
            "extent": travel(10.0),
            "thickness": 2.0,
            "inside_radius": 2.0,
            "side": "right",
            "neutral_factor": 0.4,
        });
        for (key, value) in change.as_object().unwrap() {
            full[key] = value.clone();
        }
        json!({"definition": "sheet_metal_contour_flange", "construction": full})
    }

    fn chain(entities: &[&str]) -> Value {
        json!({"kind": "sketch_entities", "value": {"sketch": "s", "entities": entities}})
    }

    fn travel(length: f64) -> Value {
        json!({"kind": "one_sided", "side": {"termination": {"kind": "blind", "length": length}}})
    }

    fn mapped(change: Value) -> Result<(Value, Vec<Value>), String> {
        let model = json!({});
        let mut ctx = Context::new(&model);
        ctx.sketches.insert("s".to_owned(), sketch());
        let out = contour_flange(
            &json!({"name": "Contour"}),
            &definition(change),
            &mut ctx,
            &[],
        )?;
        Ok((out, ctx.sheet_rules.iter().map(SheetRule::value).collect()))
    }

    #[test]
    fn a_contour_flange_is_a_sheet_contour_under_a_rule_of_its_bend() {
        let (flange, rules) = mapped(json!({})).unwrap();
        assert_eq!(flange["type"], "sheet_contour");
        assert_eq!(flange["sketch"], 7);
        assert_eq!(flange["curves"], json!(["l1", "l2"]));
        assert_eq!(flange["distance"], "10 mm");
        assert_eq!(flange["rule"], "Sheet 2 mm R2 K0.4");
        assert!(flange.get("flip").is_none());
        assert!(flange.get("reverse").is_none());
        assert_eq!(rules[0]["thickness"], "2 mm");
        assert_eq!(rules[0]["bend_radius"], "2 mm");
        assert_eq!(rules[0]["k_factor"], "0.4");
    }

    #[test]
    fn a_contour_flange_keeps_its_side_and_travel() {
        // CADIR's left of the chain is SolidCraft's flip; travel against the direction reverses.
        assert_eq!(mapped(json!({"side": "left"})).unwrap().0["flip"], true);
        let back = mapped(json!({"extent": travel(-10.0)})).unwrap().0;
        assert_eq!(back["reverse"], true);
        assert_eq!(back["distance"], "10 mm");
        let down = json!({"x": 0.0, "y": 0.0, "z": -1.0});
        assert_eq!(
            mapped(json!({"direction": down})).unwrap().0["reverse"],
            true
        );
        let both = mapped(json!({"direction": down, "extent": travel(-10.0)}))
            .unwrap()
            .0;
        assert!(both.get("reverse").is_none());
        // The chain runs in the order the source lists it, each curve entered by its shared end.
        let backwards = mapped(json!({"profile": chain(&["e2", "e1"])})).unwrap().0;
        assert_eq!(backwards["curves"], json!(["l2", "l1"]));
        let one = mapped(json!({"profile": chain(&["e2"])})).unwrap().0;
        assert_eq!(one["curves"], json!(["l2"]));
    }

    #[test]
    fn a_contour_flange_solidcraft_cannot_hold_is_refused_with_its_reason() {
        let blind = json!({"termination": {"kind": "blind", "length": 10.0}});
        for (change, reason) in [
            (
                json!({"side": "centered"}),
                "a contour flange centered on its profile is not supported yet",
            ),
            (
                json!({"extent": {"kind": "two_sided", "first": blind, "second":
                    {"termination": {"kind": "through_all"}}}}),
                "a contour flange whose length ends through_all is not supported yet",
            ),
            (
                json!({"extent": {"kind": "offset", "side": blind}}),
                "a offset contour flange is not supported yet",
            ),
            (
                json!({"extent": {"kind": "one_sided",
                    "side": {"termination": {"kind": "through_all"}}}}),
                "a contour flange whose length ends through_all is not supported yet",
            ),
            (
                json!({"extent": {"kind": "one_sided", "side": {
                    "termination": {"kind": "blind", "length": 10.0}, "draft": 0.1}}}),
                "a drafted contour flange is not supported yet",
            ),
            (
                json!({"direction": {"x": 1.0, "y": 0.0, "z": 1.0}}),
                "a contour flange oblique to its sketch is not supported yet",
            ),
            (
                json!({"profile": chain(&["e1", "e3"])}),
                "its profile curves do not form an open chain",
            ),
            (
                json!({"profile": chain(&["e1", "e2", "e4"])}),
                "a contour flange along a closed profile is not supported yet",
            ),
            (
                json!({"profile": {"kind": "sketch_profiles",
                    "value": {"sketch": "s", "profiles": [0]}}}),
                "a contour flange whose profile is sketch_profiles",
            ),
            (json!({"thickness": null}), "its thickness is not given"),
            (
                json!({"inside_radius": null}),
                "its inside bend radius is not given",
            ),
        ] {
            let error = mapped(change.clone()).unwrap_err();
            assert!(error.contains(reason), "{change}: {error}");
        }
    }

    #[test]
    fn a_contour_flange_on_both_sides_starts_from_a_copy_of_its_profile() {
        let side = |length: f64| json!({"termination": {"kind": "blind", "length": length}});
        let written = json!({"id": 7, "name": "Profile", "type": "sketch",
            "plane": {"type": "origin", "name": "XY"},
            "sketch": {"points": [], "curves": [{"id": "l1"}, {"id": "l2"}],
                "constraints": [{"type": "horizontal"}]}});
        let model = json!({});
        for (extent, z, start, length, reverse) in [
            (
                json!({"kind": "two_sided", "first": side(8.0), "second": side(3.0)}),
                1.0,
                -3.0,
                "11 mm",
                false,
            ),
            (
                json!({"kind": "two_sided", "first": side(8.0), "second": side(3.0)}),
                -1.0,
                3.0,
                "11 mm",
                true,
            ),
        ] {
            let mut ctx = Context::new(&model);
            ctx.sketches.insert("s".to_owned(), sketch());
            let change = json!({"extent": extent, "direction": {"x": 0.0, "y": 0.0, "z": z}});
            let flange = contour_flange(
                &json!({}),
                &definition(change),
                &mut ctx,
                std::slice::from_ref(&written),
            )
            .unwrap();
            let [copy] = ctx.extra.as_slice() else {
                panic!("one copied sketch: {:?}", ctx.extra);
            };
            assert_eq!(flange["sketch"], copy["id"]);
            assert_ne!(copy["id"], 7);
            assert_eq!(copy["plane"]["plane"]["origin"], json!([0.0, 0.0, start]));
            assert_eq!(copy["sketch"]["curves"], written["sketch"]["curves"]);
            assert_eq!(copy["sketch"]["constraints"], json!([]));
            assert_eq!(flange["curves"], json!(["l1", "l2"]));
            assert_eq!(flange["distance"], length);
            assert_eq!(flange["reverse"].as_bool().unwrap_or(false), reverse);
            assert!(ctx.topological_replay_required);
        }
        // Without the written profile there is nothing to copy.
        let why = mapped(json!({"extent":
            {"kind": "two_sided", "first": side(8.0), "second": side(3.0)}}))
        .unwrap_err();
        assert!(why.contains("not written yet"), "{why}");
    }

    #[test]
    fn a_symmetric_contour_flange_keeps_its_profile_sketch() {
        let extent = json!({"extent": {"kind": "symmetric", "side":
            {"termination": {"kind": "blind", "length": 10.0}}}});
        let flange = mapped(extent.clone()).unwrap().0;
        assert_eq!(flange["sketch"], 7);
        assert_eq!(flange["symmetric"], true);
        // The width to each side.
        assert_eq!(flange["distance"], "5 mm");
        assert!(flange.get("reverse").is_none());

        let model = json!({});
        let mut ctx = Context::new(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_52_0;
        ctx.sketches.insert("s".to_owned(), sketch());
        assert!(
            contour_flange(&json!({}), &definition(extent), &mut ctx, &[])
                .unwrap_err()
                .contains("choose SolidCraft 0.69.0 or newer")
        );
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// Every case is a sheet 2 mm thick with a 3 mm inside radius.
    #[test]
    fn a_square_attached_line_is_a_flange_of_its_own_height() {
        // (end, right, position, height, pick)
        for (end, right, position, height, pick) in [
            // Up, outside the edge: the inner faces meet on it, the outer ones 2 mm below.
            ([0.0, 15.0], true, "material_outside", 17.0, [0.0, 0.0]),
            // Up, above the sheet: the outer faces meet on the edge.
            ([0.0, 15.0], false, "inside", 17.0, [0.0, 0.0]),
            // Down along the edge's end face: the bend's inside is the far face.
            ([0.0, -15.0], false, "material_outside", 15.0, [0.0, -2.0]),
            ([0.0, -15.0], true, "inside", 15.0, [0.0, -2.0]),
        ] {
            let bends = section_bends(&[[0.0, 0.0], end], right, 2.0, 3.0).unwrap();
            let [bend] = bends.as_slice() else {
                panic!("{bends:?}")
            };
            assert_eq!((bend.position, bend.offset), (position, 0.0), "{end:?}");
            assert!(close(bend.height, height), "{end:?}: {bend:?}");
            assert!(close(bend.angle, std::f64::consts::FRAC_PI_2));
            assert_eq!(bend.pick, pick);
        }
    }

    #[test]
    fn a_line_that_runs_on_first_moves_the_bend_out() {
        // 10 mm on along the picked face, then 15 mm up with the sheet below and outside it.
        let corners = [[0.0, 0.0], [4.0, 0.0], [10.0, 0.0], [10.0, 15.0]];
        let bends = section_bends(&corners, true, 2.0, 3.0).unwrap();
        let [bend] = bends.as_slice() else {
            panic!("{bends:?}")
        };
        assert_eq!(bend.position, "inside");
        // The outer face of the flange is at 10 + 2 mm.
        assert!(close(bend.offset, 12.0), "{bend:?}");
        assert!(close(bend.height, 17.0), "{bend:?}");
    }

    #[test]
    fn each_corner_of_an_attached_profile_is_a_flange_on_the_end_of_the_last() {
        // Up 15, out 12, up 10: a Z with the material to the right.
        let corners = [[0.0, 0.0], [0.0, 15.0], [12.0, 15.0], [12.0, 25.0]];
        let bends = section_bends(&corners, true, 2.0, 3.0).unwrap();
        assert_eq!(bends.len(), 3);
        // The second turns toward the material, so its inside is the far face, 2 mm out, and
        // the profile is its outer face.
        assert_eq!(bends[1].pick, [2.0, 15.0]);
        assert_eq!(bends[1].position, "inside");
        assert!(close(bends[1].height, 12.0), "{:?}", bends[1]);
        // The third turns away from it again: its outer faces meet 2 mm past the corner.
        assert_eq!(bends[2].pick, [12.0, 15.0]);
        assert_eq!(bends[2].position, "material_outside");
        assert!(close(bends[2].height, 12.0), "{:?}", bends[2]);
    }

    #[test]
    fn an_attached_profile_solidcraft_cannot_bend_is_refused_with_its_reason() {
        for (corners, right, reason) in [
            (
                vec![[0.0, 0.0], [10.0, 0.0]],
                true,
                "only extends its sheet",
            ),
            (vec![[0.0, 0.0], [10.0, 0.0]], false, "runs flat on"),
            (vec![[0.0, 0.0], [-10.0, 0.0]], true, "runs flat on"),
            (vec![[0.0, 0.0], [0.0, 1.0]], true, "too short"),
            (
                vec![[0.0, 0.0], [0.0, 15.0], [4.0, 15.0], [4.0, 30.0]],
                true,
                "too short",
            ),
            (vec![[0.0, 0.0], [0.0, 0.0]], true, "without a length"),
        ] {
            let why = section_bends(&corners, right, 2.0, 3.0).unwrap_err();
            assert!(why.contains(reason), "{corners:?}: {why}");
        }
    }

    #[test]
    fn an_oblique_attached_line_keeps_its_length_past_the_outer_corner() {
        // 60 degrees up and outward, its material to the right: the inner faces meet on the
        // edge and the outer ones thickness * tan(30 degrees) before it along the flange.
        let (sin, cos) = 60.0_f64.to_radians().sin_cos();
        let bend = section_bend([cos, sin], 20.0, 0.0, true, 2.0, 3.0).unwrap();
        assert_eq!(bend.position, "material_outside");
        assert!(close(bend.height, 20.0 + 2.0 * 30.0_f64.to_radians().tan()));
        assert!(close(bend.angle.to_degrees(), 60.0));
    }

    #[test]
    fn stored_edge_ends_become_one_straight_input_edge() {
        let point = |x: f64| json!({"x": x, "y": 0.0, "z": 1.0});
        let state =
            stored_state(&json!({"value": [{"start": point(10.0), "end": point(0.0)}]})).unwrap();
        let row = &state["edge_geometry"][0];
        assert_eq!(row["edge"], state["edges"][0]);
        assert_eq!(row["interior"], point(5.0));
        assert_eq!(row["tangent"]["x"], -1.0);
        for rows in [
            json!([]),
            json!([{"start": point(1.0), "end": point(1.0)}]),
            json!([{"start": point(1.0)}]),
        ] {
            assert!(stored_state(&json!({"value": rows})).is_err());
        }
    }

    #[test]
    fn contour_flanges_of_one_bend_share_a_rule() {
        let model = json!({});
        let mut ctx = Context::new(&model);
        ctx.sketches.insert("s".to_owned(), sketch());
        let default = ctx.sheet_rule(2.0);
        for change in [
            json!({}),
            json!({}),
            json!({"inside_radius": 3.0}),
            json!({"neutral_factor": 0.5}),
        ] {
            contour_flange(&json!({}), &definition(change), &mut ctx, &[]).unwrap();
        }
        assert_eq!(ctx.sheet_rules.len(), 4);
        assert_eq!(ctx.sheet_rule(2.0), default);
        let base = ctx.sheet_rules[0].value();
        assert_eq!(base["name"], "Sheet 2 mm");
        assert_eq!(base["bend_radius"], "Thickness");
        assert_eq!(base["k_factor"], "0.44");
        assert_eq!(base["corner_relief_shape"], "notch");
    }

    #[test]
    fn only_a_proved_tear_corner_writes_tear() {
        let notch = rule("r", 2.0, None, None, None, None, false);
        assert_eq!(notch["corner_relief_shape"], "notch");
        let tear = rule("r", 2.0, None, None, None, None, true);
        assert_eq!(tear["corner_relief_shape"], "tear");
    }

    #[test]
    fn contour_profiles_reject_repeated_curves_and_single_closed_curves() {
        assert!(mapped(json!({"profile": chain(&["e1", "e2", "e1"])}))
            .unwrap_err()
            .contains("repeats sketch curves"));
        let mut sketch = sketch();
        if let Some(Shape::Curve(curve)) = sketch.shapes.get_mut("e1") {
            curve.end = curve.start;
        }
        assert!(open_chain(&sketch, &[json!("e1")])
            .unwrap_err()
            .contains("closed profile"));
    }

    /// A saved solid of square faces parallel to XY, each `(height, sense, corner)` with
    /// its lowest corner at `corner` and 5 mm sides.
    fn saved_body(faces: &[(f64, &str, f64)]) -> Value {
        let mut arenas: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for (f, &(height, sense, corner)) in faces.iter().enumerate() {
            let mut coedges = Vec::new();
            let square = [[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [0.0, 5.0]];
            for (i, [u, v]) in square.into_iter().enumerate() {
                let id = format!("{f}.{i}");
                let next = format!("{f}.{}", (i + 1) % 4);
                arenas.entry("points").or_default().push(json!({"id": id,
                    "position": {"x": corner + u, "y": corner + v, "z": height}}));
                arenas
                    .entry("vertices")
                    .or_default()
                    .push(json!({"id": id, "point": id}));
                arenas
                    .entry("edges")
                    .or_default()
                    .push(json!({"id": id, "ends": {"start": id, "end": next}}));
                arenas
                    .entry("coedges")
                    .or_default()
                    .push(json!({"id": id, "edge": id}));
                coedges.push(id);
            }
            let id = f.to_string();
            arenas
                .entry("loops")
                .or_default()
                .push(json!({"id": id, "boundary": {"coedges": coedges}}));
            arenas
                .entry("surfaces")
                .or_default()
                .push(json!({"id": id, "geometry": {
                "kind": "solved", "value": {"kind": "plane",
                "origin": {"x": 0.0, "y": 0.0, "z": height},
                "normal": {"x": 0.0, "y": 0.0, "z": 1.0}}}}));
            arenas
                .entry("faces")
                .or_default()
                .push(json!({"id": id, "surface": id,
                "sense": sense, "loops": {"kind": "classified", "outer": id}}));
        }
        arenas.insert("bodies", vec![json!({"id": "b", "kind": "solid"})]);
        json!(arenas)
    }

    /// The side read for a 2 mm sheet on a 20 by 15 rectangle, from `body`.
    fn side(format: &str, body: &Value, before: Option<Value>) -> Option<bool> {
        let source = crate::testing::from_format(format);
        let mut ctx = Context::testing(body);
        ctx.source = Some(&source);
        let mut mapped = sketch();
        mapped.points = [[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [0.0, 15.0]]
            .into_iter()
            .enumerate()
            .map(|(index, point)| (format!("p{index}"), point))
            .collect();
        mapped.shapes = [(0, 1), (1, 2), (2, 3), (3, 0)]
            .into_iter()
            .enumerate()
            .map(|(index, (a, b))| (format!("e{index}"), line(index, a, b)))
            .collect();
        ctx.sketches.insert("s".to_owned(), mapped);
        let rule = ctx.sheet_rule(2.0);
        let curves: Vec<_> = (1..5)
            .map(|i| json!({"id": format!("l{i}"), "construction": false}))
            .collect();
        let mut preceding = vec![json!({"id": 7, "type": "sketch", "sketch": {"curves": curves}})];
        preceding.extend(before);
        let wall = json!({"type": "sheet_base", "sketch": 7, "profiles": {"type": "all"},
            "rule": rule});
        side_from_body(&ctx, &preceding, &wall)
    }

    #[test]
    fn a_creo_sheet_takes_its_side_from_the_saved_faces() {
        let along = saved_body(&[(0.0, "reversed", 0.0), (2.0, "forward", 0.0)]);
        assert_eq!(side("creo", &along, None), Some(false));
        let against = saved_body(&[(0.0, "forward", 0.0), (-2.0, "reversed", 0.0)]);
        assert_eq!(side("creo", &against, None), Some(true));
        // A flange's tip, higher up, changes nothing.
        let flanged = saved_body(&[
            (0.0, "reversed", 0.0),
            (2.0, "forward", 0.0),
            (20.0, "forward", 0.0),
        ]);
        assert_eq!(side("creo", &flanged, None), Some(false));
    }

    #[test]
    fn a_sheet_whose_saved_faces_do_not_show_one_side_keeps_it_unread() {
        let along = saved_body(&[(0.0, "reversed", 0.0), (2.0, "forward", 0.0)]);
        assert_eq!(side("sldprt", &along, None), None);
        let earlier = json!({"id": 8, "type": "extrude"});
        assert_eq!(side("creo", &along, Some(earlier)), None);
        let mut two = along.clone();
        two["bodies"] = json!([{"id": "a", "kind": "solid"}, {"id": "b", "kind": "solid"}]);
        assert_eq!(side("creo", &two, None), None);
        for faces in [
            // One face alone.
            vec![(0.0, "reversed", 0.0)],
            // The other face is not a thickness away.
            vec![(0.0, "reversed", 0.0), (3.0, "forward", 0.0)],
            // It reaches past the profile.
            vec![(0.0, "reversed", 0.0), (2.0, "forward", 18.0)],
            // Both sides hold a slab.
            vec![
                (0.0, "reversed", 0.0),
                (2.0, "forward", 0.0),
                (0.0, "forward", 0.0),
                (-2.0, "reversed", 0.0),
            ],
        ] {
            assert_eq!(side("creo", &saved_body(&faces), None), None, "{faces:?}");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod fold_tests {
    use std::collections::BTreeMap;

    use super::super::sketch::{Curve, Mapped, Shape};
    use super::*;

    /// A sketch parallel to XY at `z`, holding one line along +Y at x = 60.
    fn sketch(feature: u64, z: f64) -> Mapped {
        let line = Shape::Curve(Curve {
            pieces: Vec::new(),
            index: 0,
            id: "l1".to_owned(),
            kind: "line",
            start: Some(0),
            end: Some(1),
            center: None,
        });
        Mapped {
            feature,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, z],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: vec![
                ("l1.start".to_owned(), [60.0, 0.0]),
                ("l1.end".to_owned(), [60.0, 60.0]),
            ],
            shapes: BTreeMap::from([("e1".to_owned(), line)]),
        }
    }

    fn definition(change: Value) -> Value {
        let mut full = json!({
            "line": {"sketch": "line", "entity": "e1"},
            "angle": 1.0, "radius": 3.0, "radius_side": "inside",
            "zone": "centered", "line_face": "inner", "fixed_side": "left",
            "thickness": 2.0,
        });
        for (key, value) in change.as_object().unwrap() {
            full[key] = value.clone();
        }
        full
    }

    /// Folds a 2 mm base sheet, grown along +Z unless `flipped`, along a line at `z`.
    fn folded(
        z: f64,
        flipped: bool,
        change: Value,
        after: &[Value],
        target: crate::SolidCraftVersion,
    ) -> Result<Value, String> {
        let model = json!({});
        let mut ctx = Context::new(&model);
        ctx.target_version = target;
        ctx.sketches.insert("base".to_owned(), sketch(1, 0.0));
        ctx.sketches.insert("line".to_owned(), sketch(2, z));
        let rule = ctx.sheet_rule(2.0);
        let mut base = json!({"type": "sheet_base", "sketch": 1, "rule": rule});
        if flipped {
            base["flip"] = json!(true);
        }
        let mut preceding = vec![json!({"type": "sketch"}), base, json!({"type": "sketch"})];
        preceding.extend_from_slice(after);
        fold(
            &json!({"name": "Fold"}),
            &definition(change),
            &mut ctx,
            &preceding,
        )
    }

    fn mapped(z: f64, flipped: bool, change: Value) -> Result<Value, String> {
        folded(z, flipped, change, &[], crate::SolidCraftVersion::V0_69_0)
    }

    #[test]
    fn a_fold_takes_its_direction_and_side_from_the_face_holding_the_line() {
        // (line height, base flipped, line face, fixed side, flip, stays)
        for (z, flipped, face, side, flip, stays) in [
            (0.0, false, "inner", "left", true, "left"),
            (0.0, false, "outer", "right", false, "right"),
            (2.0, false, "inner", "left", false, "right"),
            (2.0, false, "outer", "right", true, "left"),
            (0.0, true, "inner", "left", true, "left"),
            (-2.0, true, "inner", "left", false, "right"),
        ] {
            let row = mapped(z, flipped, json!({"line_face": face, "fixed_side": side})).unwrap();
            assert_eq!(row.get("flip").is_some(), flip, "{z} {flipped} {face}");
            assert_eq!(row["stays"], stays, "{z} {flipped} {side}");
        }
        let row = mapped(0.0, false, json!({})).unwrap();
        assert_eq!(row["type"], "sheet_fold");
        assert_eq!(row["sketch"], 2);
        assert_eq!(row["curve"], "l1");
        assert_eq!(row["a"], json!([60.0, 0.0, 0.0]));
        assert_eq!(row["b"], json!([60.0, 60.0, 0.0]));
        assert_eq!(row["angle"], format!("{} deg", 1.0_f64.to_degrees()));
        assert_eq!(row["radius"], "3 mm");
    }

    #[test]
    fn a_fold_keeps_where_its_bend_lies_and_its_inside_radius() {
        for (zone, position) in [
            ("moving_side", "start"),
            ("centered", "centerline"),
            ("fixed_side", "end"),
        ] {
            let row = mapped(0.0, false, json!({"zone": zone})).unwrap();
            assert_eq!(row["position"], position);
        }
        let outside = mapped(0.0, false, json!({"radius": 5.0, "radius_side": "outside"}));
        assert_eq!(outside.unwrap()["radius"], "3 mm");
    }

    #[test]
    fn a_fold_that_is_not_proved_is_refused_by_name() {
        for (z, change, reason) in [
            (1.0, json!({}), "neither face of the base sheet"),
            (0.0, json!({"thickness": 3.0}), "rule thickness differs"),
            (0.0, json!({"neutral_factor": 0.3}), "K-factor differs"),
            (
                0.0,
                json!({"line": {"sketch": "line", "entity": "e2"}}),
                "not one whole line",
            ),
            (0.0, json!({"angle": 4.0}), "outside zero to 180"),
            (
                0.0,
                json!({"radius": 2.0, "radius_side": "outside"}),
                "sharp inside corner",
            ),
            (
                0.0,
                json!({"radius_side": null}),
                "measured on is not given",
            ),
            (0.0, json!({"line_face": null}), "holds its line"),
            (0.0, json!({"fixed_side": null}), "stays put"),
            (0.0, json!({"zone": null}), "against the line"),
        ] {
            let error = mapped(z, false, change.clone()).unwrap_err();
            assert!(error.contains(reason), "{change}: {error}");
        }
        let target = crate::SolidCraftVersion::V0_69_0;
        let changed = [json!({"type": "sheet_fold"})];
        assert!(folded(0.0, false, json!({}), &changed, target)
            .unwrap_err()
            .contains("earlier features changed"));
        let older = crate::SolidCraftVersion::V0_54_0;
        assert!(folded(0.0, false, json!({}), &[], older)
            .unwrap_err()
            .contains("0.69.0 or newer"));
    }
}

#[cfg(test)]
mod typed_tests {
    use super::*;

    #[test]
    fn rule_preserves_thickness_radius_and_factor() {
        let rule = json!({"thickness": {"value": 2.0},
            "bend": {"radius": {"value": 3.0}, "radius_side": "inside"},
            "allowance": {"kind": "k_factor", "value": {"value": 0.4}}});
        assert_eq!(rule_values(&rule).unwrap(), (2.0, Some(3.0), Some(0.4)));
    }

    #[test]
    fn rule_refuses_missing_thickness_unknown_radius_and_allowance() {
        assert!(rule_values(&json!({})).unwrap_err().contains("thickness"));
        assert!(
            rule_values(&json!({"thickness": 2.0, "bend": {"radius": 3.0}}))
                .unwrap_err()
                .contains("inside radius")
        );
        assert!(
            rule_values(&json!({"thickness": 2.0, "allowance": {"kind": "table"}}))
                .unwrap_err()
                .contains("allowance")
        );
        assert!(
            rule_values(&json!({"thickness": 2.0, "bend": {"relief": {}}}))
                .unwrap_err()
                .contains("relief")
        );
    }

    #[test]
    fn a_typed_flange_names_both_height_datums() {
        let model = json!({});
        for datum in ["inner_sharp", "outer_sharp"] {
            let mut ctx = Context::new(&model);
            let flange = json!({"kind": {"kind": "flange", "value": {
                "edges": {"kind": BASE_EDGE, "value": 0},
                "height": {"kind": "distance"}, "height_datum": datum,
                "position": "material_inside",
                "bend": {"radius": 2.0, "radius_side": "inside"}}}});
            // The refusal after the datum's: no width is stated.
            let refused = typed(
                &json!({}),
                &flange,
                &mut ctx,
                &mut [],
                &mut Report::default(),
            )
            .err()
            .unwrap();
            assert!(refused.contains("part of its edge"), "{datum}: {refused}");
        }
    }

    #[test]
    fn each_flange_position_has_its_own_solidcraft_name() {
        let new = crate::SolidCraftVersion::V0_69_0;
        let old = "0.59.0".parse().unwrap();
        for (position, name) in [
            ("inside", "inside"),
            ("material_outside", "material_outside"),
            ("at_edge", "outside"),
        ] {
            assert_eq!(solidcraft_position(Some(position), new), Ok(name));
        }
        assert_eq!(solidcraft_position(Some("inside"), old), Ok("inside"));
        assert_eq!(solidcraft_position(Some("at_edge"), old), Ok("outside"));
        assert!(solidcraft_position(Some("material_outside"), old)
            .unwrap_err()
            .contains("needs SolidCraft 0.69.0 or newer"));
        // SolidCraft's own word for a bend that starts at the edge is no source position.
        for position in [Some("outside"), Some("tangent_to_side"), None] {
            assert!(solidcraft_position(position, new)
                .unwrap_err()
                .contains("bend position"));
        }
    }

    #[test]
    fn only_a_wall_inside_its_edge_gives_a_tip_over_that_edge() {
        let edges = [
            ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            ([0.0, 0.0, 1.0], [10.0, 0.0, 1.0]),
        ];
        let base = Base {
            edges: edges.to_vec(),
            thickness: 1.0,
            k_factor: DEFAULT_K_FACTOR,
            growth: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 0.0],
            perimeter: 1,
            outward: vec![[0.0, -1.0, 0.0]],
            modified: false,
            tips: Vec::new(),
            flanged: Vec::new(),
            short: Vec::new(),
            outline: None,
        };
        let model = json!({});
        for (position, setback, over_the_edge) in [
            ("inside", false, true),
            ("inside", true, false),
            ("material_outside", false, false),
            ("tangent", false, false),
            ("outside", false, false),
        ] {
            let mut ctx = Context::new(&model);
            ctx.sheet_flanges.insert(
                4,
                FlangeSize {
                    height: 30.0,
                    angle: std::f64::consts::FRAC_PI_2,
                    radius: 2.0,
                    outside: position == "outside",
                    span: None,
                },
            );
            let mut flange = json!({"id": 4, "type": "sheet_flange", "height": "30 mm",
                "edges": [[5.0, 0.0, 1.0]], "position": position});
            if setback {
                flange["start_setback"] = json!("3 mm");
            }
            let (tips, flanged, _) = tip_edges(&ctx, &[flange], &base, false);
            let above = tips.iter().any(|tip| tip.a[1].abs() < 1e-9);
            assert_eq!(above, over_the_edge, "{position}");
            // No further flange takes its side of the sheet, wherever its end is.
            assert_eq!(flanged, vec![0], "{position}");
        }
    }

    #[test]
    fn template_resolves_rule_by_identity() {
        let model = json!({"sheet_metal_rules": [{"id": "r", "thickness": 2.0}]});
        let mut ctx = Context::new(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_69_0;
        assert!(matches!(
            typed(
                &json!({}),
                &json!({"kind": {"kind": "apply_rule", "value": {"rule": "r"}}}),
                &mut ctx,
                &mut [],
                &mut Report::default()
            ),
            Ok(super::super::Mapped::Nothing)
        ));
        assert!(source_rule(&json!({"rule": "absent"}), &ctx)
            .unwrap_err()
            .contains("absent"));
        // Sheet metal has no release gate: the mappers it reaches serve every target.
        ctx.target_version = crate::SolidCraftVersion::V0_52_0;
        assert!(matches!(
            typed(
                &json!({}),
                &json!({"kind": {"kind": "apply_rule", "value": {"rule": "r"}}}),
                &mut ctx,
                &mut [],
                &mut Report::default()
            ),
            Ok(super::super::Mapped::Nothing)
        ));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod stacked_tests {
    use super::super::sketch::{Curve, Mapped};
    use super::*;

    type Edge = (V3, V3);

    /// A 40 x 30 mm sheet, 2 mm thick, growing up from a sketch on XY.
    fn sheet(ctx: &mut Context) -> Vec<Value> {
        let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
        let shapes = (0..4)
            .map(|i| {
                let curve = Curve {
                    pieces: Vec::new(),
                    index: i,
                    id: format!("l{i}"),
                    kind: "line",
                    start: Some(i),
                    end: Some((i + 1) % 4),
                    center: None,
                };
                (format!("e{i}"), Shape::Curve(curve))
            })
            .collect();
        ctx.sketches.insert(
            "s".to_owned(),
            Mapped {
                feature: 1,
                normal: [0.0, 0.0, 1.0],
                origin: [0.0, 0.0, 0.0],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
                point_displacement: 0.0,
                points: corners
                    .iter()
                    .enumerate()
                    .map(|(i, at)| (format!("p{i}"), *at))
                    .collect(),
                shapes,
            },
        );
        let rule = ctx.sheet_rule_of(2.0, Some(3.0), Some(0.4));
        ctx.next_id = 3;
        let curves: Vec<_> = (0..4).map(|i| json!({"id": format!("l{i}")})).collect();
        vec![
            json!({"id": 1, "type": "sketch", "sketch": {"curves": curves}}),
            json!({"id": 2, "type": "sheet_base", "sketch": 1,
                "profiles": {"type": "all"}, "rule": rule}),
        ]
    }

    fn middle((a, b): Edge) -> V3 {
        scale(sum(a, b), 0.5)
    }

    fn xyz([x, y, z]: V3) -> Value {
        json!({"x": x, "y": y, "z": z})
    }

    /// The model before each step, holding just the edges that step picks.
    fn inputs(steps: &[&[Edge]]) -> Value {
        let states: Vec<_> = steps
            .iter()
            .enumerate()
            .map(|(step, edges)| {
                let ids: Vec<_> = (0..edges.len()).map(|i| format!("{step}/{i}")).collect();
                let geometry: Vec<_> = edges
                    .iter()
                    .zip(&ids)
                    .map(|(&(a, b), id)| {
                        let along = difference(b, a);
                        json!({"edge": id, "curve_kind": "line", "start": xyz(a), "end": xyz(b),
                            "interior": xyz(middle((a, b))),
                            "tangent": xyz(scale(along, 1.0 / dot(along, along).sqrt()))})
                    })
                    .collect();
                json!({"id": format!("state{step}"), "input_of": format!("step{step}"),
                    "edges": ids, "edge_geometry": geometry})
            })
            .collect();
        json!({"feature_input_topologies": states})
    }

    fn picks(step: usize, count: usize) -> Value {
        let ids: Vec<_> = (0..count).map(|i| format!("{step}/{i}")).collect();
        json!({"kind": "historical", "value": {"state": format!("state{step}"), "edges": ids}})
    }

    struct Flange {
        edges: Vec<Edge>,
        height: f64,
        degrees: f64,
        position: &'static str,
    }

    fn flange(edges: &[Edge], height: f64, position: &'static str) -> Flange {
        Flange {
            edges: edges.to_vec(),
            height,
            degrees: 90.0,
            position,
        }
    }

    /// Writes `steps` one after the other on the sheet, each with a 3 mm inside radius.
    fn build(steps: &[Flange]) -> Result<Vec<Value>, String> {
        let edges: Vec<&[Edge]> = steps.iter().map(|step| step.edges.as_slice()).collect();
        let model = inputs(&edges);
        let mut ctx = Context::testing(&model);
        let mut features = sheet(&mut ctx);
        for (index, step) in steps.iter().enumerate() {
            let definition = json!({"edges": picks(index, step.edges.len()),
                "height": {"kind": "distance", "value": step.height},
                "height_datum": "outer_faces", "width": {"kind": "full_edge"},
                "angle": step.degrees.to_radians(), "bend_radius": 3.0,
                "bend_position": step.position});
            let feature = json!({"id": format!("step{index}")});
            let flange = edge_flange(
                &feature,
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default(),
            )?;
            features.push(flange);
        }
        Ok(features)
    }

    /// The upper edge of the sheet's front side (y = 0).
    const FRONT: Edge = ([0.0, 0.0, 2.0], [40.0, 0.0, 2.0]);

    #[test]
    fn one_step_flanges_two_edges_of_a_sheet() {
        let right = ([40.0, 0.0, 2.0], [40.0, 30.0, 2.0]);
        let built = build(&[flange(&[FRONT, right], 20.0, "inside")]).unwrap();
        assert_eq!(built.len(), 3);
        assert_eq!(
            built[2]["edges"],
            json!([[20.0, 0.0, 2.0], [40.0, 15.0, 2.0]])
        );
    }

    const RIGHT: Edge = ([40.0, 0.0, 2.0], [40.0, 30.0, 2.0]);

    /// Flanges of one step on `edges` whose source states `extra` about their corners.
    fn cornered(
        edges: &[Edge],
        extra: (&str, Value),
        degrees: f64,
        position: &str,
        target: &str,
        shared: bool,
    ) -> Result<(Vec<Value>, Vec<Value>), String> {
        let model = inputs(&[edges]);
        let mut ctx = Context::testing(&model);
        ctx.target_version = target.parse().unwrap();
        let mut features = sheet(&mut ctx);
        if shared {
            let rule = features[1]["rule"].clone();
            features.push(json!({"id": 9, "type": "sketch", "rule": rule}));
        }
        let mut definition = json!({"edges": picks(0, edges.len()),
            "height": {"kind": "distance", "value": 20.0}, "height_datum": "outer_faces",
            "width": {"kind": "full_edge"}, "angle": degrees.to_radians(),
            "bend_radius": 3.0, "bend_position": position});
        definition[extra.0] = extra.1;
        let feature = json!({"id": "step0"});
        let mut report = Report::default();
        let flange = edge_flange(&feature, &definition, &mut ctx, &mut features, &mut report)?;
        features.push(flange);
        let rules = ctx.sheet_rules.iter().map(SheetRule::value).collect();
        Ok((features, rules))
    }

    fn cut(relief: Value) -> (&'static str, Value) {
        ("corner", json!({"gap": 0.6, "relief": relief}))
    }

    #[test]
    fn a_stated_corner_sets_the_gap_and_relief_of_the_sheets_rule() {
        for (relief, shape, size) in [
            (Value::Null, "notch", "Thickness * 4.0"),
            (json!({"shape": "round", "size": 9.0}), "round", "9 mm"),
            (
                json!({"shape": "rectangular", "size": 7.5}),
                "rectangular",
                "7.5 mm",
            ),
        ] {
            for position in ["inside", "material_outside"] {
                let (features, rules) = cornered(
                    &[FRONT, RIGHT],
                    cut(relief.clone()),
                    90.0,
                    position,
                    "0.69.0",
                    false,
                )
                .unwrap();
                let [rule] = rules.as_slice() else {
                    panic!("{rules:?}")
                };
                assert_eq!(features[1]["rule"], rule["name"]);
                let gap = rule["gap"].as_str().unwrap().strip_suffix(" mm").unwrap();
                assert!((gap.parse::<f64>().unwrap() - 0.6 * 2.0_f64.sqrt()).abs() < 1e-12);
                assert_eq!(rule["corner_relief_shape"], shape);
                assert_eq!(rule["corner_relief"], size);
                assert_eq!(rule["relief_width"], "Thickness");
            }
        }
    }

    #[test]
    fn a_rule_another_feature_uses_keeps_its_gap() {
        let (features, rules) = cornered(
            &[FRONT, RIGHT],
            cut(Value::Null),
            90.0,
            "inside",
            "0.69.0",
            true,
        )
        .unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["gap"], "Thickness");
        assert_eq!(features[2]["rule"], rules[0]["name"]);
        assert_eq!(features[1]["rule"], rules[1]["name"]);
        assert_ne!(rules[1]["gap"], "Thickness");
    }

    #[test]
    fn a_corner_changes_nothing_for_walls_that_do_not_meet() {
        let back = along(30.0, 2.0);
        for extra in [cut(Value::Null), ("corner_refusal", json!("unread"))] {
            let (features, rules) =
                cornered(&[FRONT, back], extra, 90.0, "inside", "0.69.0", false).unwrap();
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0]["gap"], "Thickness");
            assert_eq!(features[1]["rule"], rules[0]["name"]);
        }
    }

    #[test]
    fn an_unproven_corner_says_why() {
        for (extra, degrees, position, target, reason) in [
            (
                ("corner_refusal", json!("unread")),
                90.0,
                "inside",
                "0.69.0",
                "unread",
            ),
            (cut(Value::Null), 80.0, "inside", "0.69.0", "90 degrees"),
            (cut(Value::Null), 90.0, "at_edge", "0.69.0", "90 degrees"),
            (
                cut(Value::Null),
                90.0,
                "inside",
                "0.68.0",
                "SolidCraft 0.69.0",
            ),
        ] {
            let why =
                cornered(&[FRONT, RIGHT], extra, degrees, position, target, false).unwrap_err();
            assert!(why.contains(reason), "{reason}: {why}");
        }
    }

    #[test]
    fn only_an_outward_square_corner_of_one_face_is_square() {
        let pick = |ends: Edge, outward: V3, face: i32| Pick {
            point: middle(ends),
            ends,
            rise: [0.0, 0.0, 1.0],
            outer: [0.0; 3],
            outward,
            face,
        };
        let front = || pick(FRONT, [0.0, -1.0, 0.0], 1);
        assert!(square_corners(&[front(), pick(RIGHT, [1.0, 0.0, 0.0], 1)]));
        // An inward corner, a slanted side, and an edge of a wall's end.
        let inward = ([40.0, 0.0, 2.0], [40.0, -30.0, 2.0]);
        assert!(!square_corners(&[
            front(),
            pick(inward, [1.0, 0.0, 0.0], 1)
        ]));
        let slanted = ([40.0, 0.0, 2.0], [50.0, 30.0, 2.0]);
        let across = [30.0 / 1000.0_f64.sqrt(), -10.0 / 1000.0_f64.sqrt(), 0.0];
        assert!(!square_corners(&[front(), pick(slanted, across, 1)]));
        assert!(!square_corners(&[front(), pick(RIGHT, [1.0, 0.0, 0.0], 2)]));
    }

    #[test]
    fn a_flange_reads_a_base_whose_boundary_is_listed() {
        let model = inputs(&[&[FRONT]]);
        let run = |profiles: Value, extra: bool| {
            let mut ctx = Context::testing(&model);
            let mut features = sheet(&mut ctx);
            features[1]["profiles"] = profiles;
            if extra {
                features[0]["sketch"]["curves"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "l4"}));
            }
            let definition = json!({"edges": picks(0, 1),
                "height": {"kind": "distance", "value": 20.0},
                "height_datum": "outer_faces", "width": {"kind": "full_edge"},
                "angle": 90_f64.to_radians(), "bend_radius": 3.0,
                "bend_position": "inside"});
            edge_flange(
                &json!({"id": "step0"}),
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default(),
            )
        };
        let ring = json!(["l2", "l3", "l0", "l1"]);
        let curves = json!({"type": "curves", "loops": [ring]});
        for listed in [
            curves.clone(),
            json!({"type": "whole_boundaries", "profiles": [{"outer": ring, "holes": []}]}),
        ] {
            let built = run(listed, false).unwrap();
            assert_eq!(built["edges"], json!([[20.0, 0.0, 2.0]]));
        }
        // A boundary that leaves a solid curve out, or names one twice, isn't one ring of every curve.
        for (listed, extra) in [
            (curves, true),
            (
                json!({"type": "curves", "loops": [["l0", "l1", "l2"]]}),
                false,
            ),
            (
                json!({"type": "curves", "loops": [["l0", "l1", "l2", "l2"]]}),
                false,
            ),
            (json!({"type": "curves", "loops": [ring, ring]}), false),
        ] {
            let why = run(listed, extra).unwrap_err();
            assert!(why.contains("not one simple closed ring"), "{why}");
        }
    }

    #[test]
    fn a_second_step_flanges_an_edge_the_first_one_shortened() {
        // The first flange is flush with the front side, so its bend takes the inside radius and
        // the thickness, 5 mm, from the front end of the right edge.
        let right = ([40.0, 5.0, 2.0], [40.0, 30.0, 2.0]);
        let built = build(&[
            flange(&[FRONT], 20.0, "inside"),
            flange(&[right], 15.0, "inside"),
        ])
        .unwrap();
        assert_eq!(built.len(), 4);
        assert_eq!(built[3]["type"], "sheet_flange");
        assert_eq!(built[3]["edges"], json!([[40.0, 17.5, 2.0]]));
        assert_eq!(built[3]["height"], "15 mm");
        // The edge must still be on the sheet: one that runs past its corner is not.
        let past = ([40.0, 5.0, 2.0], [40.0, 31.0, 2.0]);
        let why = build(&[
            flange(&[FRONT], 20.0, "inside"),
            flange(&[past], 15.0, "inside"),
        ])
        .unwrap_err();
        assert!(why.contains("vertices or tangent"), "{why}");
    }

    #[test]
    fn a_side_that_has_a_flange_takes_no_second_one() {
        let below = ([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
        let why = build(&[
            flange(&[FRONT], 20.0, "at_edge"),
            flange(&[below], 20.0, "at_edge"),
        ])
        .unwrap_err();
        assert!(why.contains("already has a flange"), "{why}");
    }

    /// An edge along the whole front side at `y`, `z`.
    fn along(y: f64, z: f64) -> Edge {
        ([0.0, y, z], [40.0, y, z])
    }

    #[test]
    fn a_flange_grows_from_either_edge_of_an_earlier_ones_free_end() {
        // The wall ends 20 mm above the sheet's lower face. Flush with the front side it runs
        // from y = 0 to 2; starting its bend there, from y = -5 to -3.
        for (position, wall) in [("inside", [0.0, 2.0]), ("at_edge", [-5.0, -3.0])] {
            for y in wall {
                let built = build(&[
                    flange(&[FRONT], 20.0, position),
                    flange(&[along(y, 20.0)], 10.0, "inside"),
                ])
                .unwrap();
                assert_eq!(built[3]["edges"], json!([[20.0, y, 20.0]]), "{position}");
            }
            let short = build(&[
                flange(&[FRONT], 20.0, position),
                flange(&[along(wall[0], 18.0)], 10.0, "inside"),
            ]);
            assert!(short.unwrap_err().contains("exactly one rebuilt edge"));
        }
    }

    #[test]
    fn a_third_flange_grows_from_the_second_ones_end_only() {
        // The second flange turns outward from the first one's outer edge (y = 0, z = 20). Its
        // height runs from the first one's inner face, y = 2, so it ends at y = -8, and it lies
        // between z = 18 and z = 20.
        let two = || {
            vec![
                flange(&[FRONT], 20.0, "inside"),
                flange(&[along(0.0, 20.0)], 10.0, "inside"),
            ]
        };
        for z in [18.0, 20.0] {
            let mut steps = two();
            steps.push(flange(&[along(-8.0, z)], 10.0, "inside"));
            assert_eq!(build(&steps).unwrap()[4]["edges"], json!([[20.0, -8.0, z]]));
        }
        // The bend took the first one's end away.
        let mut steps = two();
        steps.push(flange(&[along(2.0, 20.0)], 10.0, "inside"));
        assert!(build(&steps)
            .unwrap_err()
            .contains("exactly one rebuilt edge"));
    }

    #[test]
    fn the_end_of_an_oblique_flange_is_not_guessed() {
        let mut first = flange(&[FRONT], 20.0, "inside");
        first.degrees = 60.0;
        let why = build(&[first, flange(&[along(0.0, 20.0)], 10.0, "inside")]).unwrap_err();
        assert!(why.contains("exactly one rebuilt edge"), "{why}");
    }

    #[test]
    fn the_end_of_a_wall_outside_its_edge_is_not_guessed() {
        let why = build(&[
            flange(&[FRONT], 20.0, "material_outside"),
            flange(&[along(0.0, 20.0)], 10.0, "inside"),
        ])
        .unwrap_err();
        assert!(why.contains("exactly one rebuilt edge"), "{why}");
    }

    /// A 2 mm sheet whose outline runs through `corners`, growing up from a sketch on XY. An
    /// `arcs` entry `(i, center)` makes the edge from corner `i` a counter-clockwise arc.
    fn outlined(ctx: &mut Context, corners: &[P2], arcs: &[(usize, P2)]) -> Vec<Value> {
        let count = corners.len();
        let mut points: Vec<(String, P2)> = corners
            .iter()
            .enumerate()
            .map(|(i, at)| (format!("p{i}"), *at))
            .collect();
        let mut curves = Vec::new();
        let mut shapes = std::collections::BTreeMap::new();
        for i in 0..count {
            let (a, b) = (i, (i + 1) % count);
            let center = arcs.iter().find(|arc| arc.0 == i).map(|arc| {
                points.push((format!("c{i}"), arc.1));
                points.len() - 1
            });
            curves.push(match center {
                Some(c) => json!({"id": format!("l{i}"), "type": "arc", "c": c, "a": a, "b": b}),
                None => json!({"id": format!("l{i}"), "type": "line", "a": a, "b": b}),
            });
            let curve = Curve {
                pieces: Vec::new(),
                index: i,
                id: format!("l{i}"),
                kind: if center.is_some() { "arc" } else { "line" },
                start: Some(a),
                end: Some(b),
                center,
            };
            shapes.insert(format!("e{i}"), Shape::Curve(curve));
        }
        ctx.sketches.insert(
            "s".to_owned(),
            Mapped {
                feature: 1,
                normal: [0.0, 0.0, 1.0],
                origin: [0.0, 0.0, 0.0],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
                point_displacement: 0.0,
                points,
                shapes,
            },
        );
        let rule = ctx.sheet_rule_of(2.0, Some(3.0), Some(0.4));
        ctx.next_id = 3;
        let ids: Vec<_> = (0..count).map(|i| format!("l{i}")).collect();
        vec![
            json!({"id": 1, "type": "sketch", "sketch": {"curves": curves}}),
            json!({"id": 2, "type": "sheet_base", "sketch": 1,
                "profiles": {"type": "curves", "loops": [ids]}, "rule": rule}),
        ]
    }

    /// Writes one flange step per entry of `steps` on the outlined sheet.
    fn build_on(
        corners: &[P2],
        arcs: &[(usize, P2)],
        steps: &[Flange],
    ) -> Result<Vec<Value>, String> {
        let edges: Vec<&[Edge]> = steps.iter().map(|step| step.edges.as_slice()).collect();
        let model = inputs(&edges);
        let mut ctx = Context::testing(&model);
        let mut features = outlined(&mut ctx, corners, arcs);
        for (index, step) in steps.iter().enumerate() {
            let definition = json!({"edges": picks(index, step.edges.len()),
                "height": {"kind": "distance", "value": step.height},
                "height_datum": "outer_faces", "width": {"kind": "full_edge"},
                "angle": step.degrees.to_radians(), "bend_radius": 3.0,
                "bend_position": step.position});
            let feature = json!({"id": format!("step{index}")});
            let built = edge_flange(
                &feature,
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default(),
            )?;
            features.push(built);
        }
        Ok(features)
    }

    /// The edge of the sheet's upper face from `a` to `b`.
    fn upper([ax, ay]: P2, [bx, by]: P2) -> Edge {
        ([ax, ay, 2.0], [bx, by, 2.0])
    }

    /// An L: 40 x 30 mm less its 20 x 10 mm upper right corner, counter-clockwise.
    const L_SHAPE: [P2; 6] = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 20.0],
        [20.0, 20.0],
        [20.0, 30.0],
        [0.0, 30.0],
    ];

    #[test]
    fn an_edge_between_square_corners_of_an_outline_takes_a_flange() {
        let right = upper([40.0, 0.0], [40.0, 20.0]);
        let built = build_on(&L_SHAPE, &[], &[flange(&[right], 15.0, "inside")]).unwrap();
        assert_eq!(built[2]["edges"], json!([[40.0, 10.0, 2.0]]));
        // The same outline drawn clockwise: the winding still finds the outward side.
        let mut clockwise = L_SHAPE;
        clockwise.reverse();
        let built = build_on(&clockwise, &[], &[flange(&[right], 15.0, "inside")]).unwrap();
        assert_eq!(built[2]["edges"], json!([[40.0, 10.0, 2.0]]));
        // Only a whole edge of the outline is picked, not the box around it.
        let boxed = upper([40.0, 0.0], [40.0, 30.0]);
        let why = build_on(&L_SHAPE, &[], &[flange(&[boxed], 15.0, "inside")]).unwrap_err();
        assert!(why.contains("rebuilt edge"), "{why}");
    }

    #[test]
    fn a_flange_beside_an_inward_corner_is_not_guessed() {
        for edge in [
            upper([40.0, 20.0], [20.0, 20.0]),
            upper([20.0, 20.0], [20.0, 30.0]),
        ] {
            for position in ["inside", "at_edge"] {
                let why = build_on(&L_SHAPE, &[], &[flange(&[edge], 15.0, position)]).unwrap_err();
                assert!(why.contains("inward corner"), "{why}");
            }
        }
    }

    #[test]
    fn a_slanted_neighbor_allows_only_a_bend_that_cuts_nothing() {
        let trapezoid = [[0.0, 0.0], [40.0, 0.0], [30.0, 20.0], [0.0, 20.0]];
        let front = upper([0.0, 0.0], [40.0, 0.0]);
        let built = build_on(&trapezoid, &[], &[flange(&[front], 15.0, "at_edge")]).unwrap();
        assert_eq!(built[2]["edges"], json!([[20.0, 0.0, 2.0]]));
        let why = build_on(&trapezoid, &[], &[flange(&[front], 15.0, "inside")]).unwrap_err();
        assert!(why.contains("two square corners"), "{why}");
        // A second flange across the slanted corner would have to be mitred against the first.
        let slant = upper([40.0, 0.0], [30.0, 20.0]);
        let why = build_on(
            &trapezoid,
            &[],
            &[
                flange(&[front], 15.0, "at_edge"),
                flange(&[slant], 15.0, "at_edge"),
            ],
        )
        .unwrap_err();
        assert!(why.contains("not square"), "{why}");
    }

    #[test]
    fn an_edge_clear_of_an_outlines_rounded_end_takes_a_flange() {
        // 40 x 20 mm with a half round of 10 mm radius on its right end.
        let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]];
        let arcs = [(1, [40.0, 10.0])];
        let left = upper([0.0, 0.0], [0.0, 20.0]);
        let built = build_on(&corners, &arcs, &[flange(&[left], 15.0, "inside")]).unwrap();
        assert_eq!(built[2]["edges"], json!([[0.0, 10.0, 2.0]]));
        // The front edge runs tangent into the round, which is no square corner.
        let front = upper([0.0, 0.0], [40.0, 0.0]);
        let why = build_on(&corners, &arcs, &[flange(&[front], 15.0, "inside")]).unwrap_err();
        assert!(why.contains("two square corners"), "{why}");
    }

    #[test]
    fn an_outline_with_an_edge_split_in_one_line_is_named() {
        let split = [
            [0.0, 0.0],
            [20.0, 0.0],
            [40.0, 0.0],
            [40.0, 30.0],
            [0.0, 30.0],
        ];
        let left = upper([0.0, 0.0], [0.0, 30.0]);
        let why = build_on(&split, &[], &[flange(&[left], 15.0, "inside")]).unwrap_err();
        assert!(why.contains("one straight line"), "{why}");
    }

    #[test]
    fn a_web_narrower_than_the_bend_takes_no_flange() {
        // The notch leaves 4 mm behind the front edge; the bend cuts 3 + 2 = 5 mm.
        let notched = [
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, 30.0],
            [30.0, 30.0],
            [30.0, 4.0],
            [10.0, 4.0],
            [10.0, 30.0],
            [0.0, 30.0],
        ];
        let front = upper([0.0, 0.0], [40.0, 0.0]);
        let why = build_on(&notched, &[], &[flange(&[front], 15.0, "inside")]).unwrap_err();
        assert!(why.contains("narrower behind"), "{why}");
    }

    #[test]
    fn a_broken_corner_is_a_blend_a_later_flange_can_follow() {
        let corner = ([0.0, 0.0, 0.0], [0.0, 0.0, 2.0]);
        // A 4 mm break leaves the front edge starting at x = 4.
        let front = ([4.0, 0.0, 2.0], [40.0, 0.0, 2.0]);
        let model = inputs(&[&[corner], &[front]]);
        for (kind, size, value) in [
            (
                "fillet",
                "radius",
                json!({"radius": {"kind": "constant", "radius": 4.0}}),
            ),
            (
                "chamfer",
                "distance",
                json!({"spec": {"kind": "distance", "distance": 4.0}}),
            ),
        ] {
            let mut ctx = Context::testing(&model);
            let mut features = sheet(&mut ctx);
            let mut group = value;
            group["edges"] = picks(0, 1);
            let definition = json!({"groups": [group]});
            let feature = json!({"id": "step0", "definition": {"kind": "operation",
                "value": {"kind": kind, "value": definition}}});
            let blend = super::super::blend::map(
                &feature,
                &definition,
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap();
            assert_eq!(blend["type"], kind);
            assert_eq!(blend[size], "4 mm");
            assert_eq!(blend["edges"], json!([[0.0, 0.0, 1.0]]));
            features.push(blend);
            let definition = json!({"edges": picks(1, 1),
                "height": {"kind": "distance", "value": 20.0}, "height_datum": "outer_faces",
                "width": {"kind": "full_edge"}, "angle": std::f64::consts::FRAC_PI_2,
                "bend_radius": 3.0, "bend_position": "inside"});
            let feature = json!({"id": "step1"});
            let flange = edge_flange(
                &feature,
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default(),
            )
            .unwrap();
            assert_eq!(flange["edges"], json!([[22.0, 0.0, 2.0]]));
            // Any other earlier change still stops the flange.
            features.push(json!({"id": 9, "type": "extrude"}));
            assert!(edge_flange(
                &feature,
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default()
            )
            .unwrap_err()
            .contains("earlier features changed"));
        }
    }

    /// A flange of one step on `edge` of the sheet, `setbacks` in from its two ends, the first
    /// measured from `first_end`.
    fn set_back(
        ctx: &mut Context,
        features: &[Value],
        step: usize,
        setbacks: [f64; 2],
        first_end: V3,
    ) -> Result<Value, String> {
        let definition = json!({"edges": picks(step, 1),
            "height": {"kind": "distance", "value": 20.0}, "height_datum": "outer_faces",
            "width": {"kind": "from_ends", "start": setbacks[0], "end": setbacks[1],
                "first_end": xyz(first_end)},
            "angle": std::f64::consts::FRAC_PI_2, "bend_radius": 3.0, "bend_position": "inside"});
        let feature = json!({"id": format!("step{step}")});
        edge_flange(
            &feature,
            &definition,
            ctx,
            &mut features.to_vec(),
            &mut Report::default(),
        )
    }

    fn stated(flange: &Value) -> [Option<&str>; 2] {
        ["start_setback", "end_setback"].map(|key| flange.get(key).and_then(Value::as_str))
    }

    #[test]
    fn setbacks_go_to_the_end_met_first_with_the_sheet_on_the_left() {
        // The sheet grows along +z from y >= 0 to y <= 30: seen from +z it lies left of a walk
        // along +x on the front side, and of a walk along -x on the back side.
        let below = along(0.0, 0.0);
        let back = along(30.0, 2.0);
        for (edge, first_end, expected) in [
            (FRONT, [0.0, 0.0, 2.0], ["5 mm", "10 mm"]),
            (FRONT, [40.0, 0.0, 2.0], ["10 mm", "5 mm"]),
            // The same for an edge of the other face, and for an edge listed backwards.
            (below, [0.0, 0.0, 0.0], ["5 mm", "10 mm"]),
            ((FRONT.1, FRONT.0), [0.0, 0.0, 2.0], ["5 mm", "10 mm"]),
            (back, [0.0, 30.0, 2.0], ["10 mm", "5 mm"]),
            (back, [40.0, 30.0, 2.0], ["5 mm", "10 mm"]),
        ] {
            let model = inputs(&[&[edge]]);
            let mut ctx = Context::testing(&model);
            let features = sheet(&mut ctx);
            let flange = set_back(&mut ctx, &features, 0, [5.0, 10.0], first_end).unwrap();
            assert_eq!(
                stated(&flange),
                expected.map(Some),
                "{edge:?} {first_end:?}"
            );
        }
    }

    #[test]
    fn a_setback_of_zero_is_not_written() {
        let model = inputs(&[&[FRONT]]);
        let mut ctx = Context::testing(&model);
        let features = sheet(&mut ctx);
        let flange = set_back(&mut ctx, &features, 0, [0.0, 8.0], [0.0, 0.0, 2.0]).unwrap();
        assert_eq!(stated(&flange), [None, Some("8 mm")]);
    }

    #[test]
    fn setbacks_need_a_release_that_has_them() {
        let model = inputs(&[&[FRONT]]);
        let mut ctx = Context::testing(&model);
        let features = sheet(&mut ctx);
        ctx.target_version = "0.68.0".parse().unwrap();
        let why = set_back(&mut ctx, &features, 0, [5.0, 10.0], [0.0, 0.0, 2.0]).unwrap_err();
        assert!(why.contains("SolidCraft 0.69.0"), "{why}");
    }

    #[test]
    fn a_partial_flange_leaves_a_shorter_end_and_an_unproven_corner() {
        // The wall stands from x = 5 to x = 30, its outer face on the front side.
        let wall_end = ([5.0, 0.0, 20.0], [30.0, 0.0, 20.0]);
        let whole_end = along(0.0, 20.0);
        let right = ([40.0, 0.0, 2.0], [40.0, 30.0, 2.0]);
        for (next, refusal) in [
            (wall_end, None),
            (along(30.0, 2.0), None),
            (whole_end, Some("vertices or tangent")),
            (right, Some("stops short")),
        ] {
            let model = inputs(&[&[FRONT], &[next]]);
            let mut ctx = Context::testing(&model);
            let mut features = sheet(&mut ctx);
            let first = set_back(&mut ctx, &features, 0, [5.0, 10.0], [0.0, 0.0, 2.0]).unwrap();
            features.push(first);
            let definition = json!({"edges": picks(1, 1),
                "height": {"kind": "distance", "value": 10.0}, "height_datum": "outer_faces",
                "width": {"kind": "full_edge"}, "angle": std::f64::consts::FRAC_PI_2,
                "bend_radius": 3.0, "bend_position": "inside"});
            let feature = json!({"id": "step1"});
            let built = edge_flange(
                &feature,
                &definition,
                &mut ctx,
                &mut features,
                &mut Report::default(),
            );
            match refusal {
                None => assert!(built.is_ok(), "{next:?}: {built:?}"),
                Some(reason) => assert!(built.unwrap_err().contains(reason), "{next:?}"),
            }
        }
    }
}

#[cfg(test)]
mod untried_position_tests {
    use super::*;

    #[test]
    fn a_position_that_could_not_be_tried_names_its_release() {
        let older: crate::SolidCraftVersion = "0.68.0".parse().unwrap();
        let unstated = serde_json::json!({"bend_position": null});
        assert!(untried_position(&unstated, older).contains("needs SolidCraft 0.69 or newer"));
        assert_eq!(
            untried_position(&unstated, crate::SolidCraftVersion::V0_69_0),
            ""
        );
        let stated = serde_json::json!({"bend_position": "inside"});
        assert_eq!(untried_position(&stated, older), "");
    }
}
