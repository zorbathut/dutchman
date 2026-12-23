//! Holes at sketch locations or resolved spatial placements, with supported entry
//! forms, drill points, and terminations proven against earlier extrusion caps.

use std::collections::BTreeSet;

use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::sketch::{cross, dot, number, synthesized, unit, v3, Mapped, Shape, V3};
use super::{describe, name, Context};

/// A recovered final entry must reproduce the source result before it can
/// displace a previously retained prefix. Removed after replay proof.
pub(super) const ENTRY_RESULT: &str = "_hole_entry_result";

/// Maps a hole feature whose operation is `definition`.
pub(crate) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    report: &mut Report,
) -> Result<Value, String> {
    let targets = definition
        .get("targets")
        .filter(|selection| !selection.is_null())
        .map(|selection| {
            if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
                return Err(
                    "a hole that cuts only some of the bodies needs SolidCraft 0.69 or newer; choose a newer target to keep this feature editable"
                        .to_owned(),
                );
            }
            super::modify::body_names(feature, selection, ctx)
        })
        .transpose()?;
    let earlier_proofs = ctx.blends.len();
    let normalized = datum_start(definition, ctx)?;
    let definition = &normalized;
    let (position, direction, points) = placement(feature, definition, ctx)?;
    let infers_body = definition.get("infer_target_body").and_then(Value::as_bool) == Some(true);
    if infers_body {
        ctx.blends.push(super::face_profile::inferred_hole_body(
            position, direction,
        )?);
    }
    let mut inferred_point_side = false;
    if definition.get("infer_target_face").and_then(Value::as_bool) == Some(true) {
        let placements = definition
            .get("placements")
            .and_then(Value::as_array)
            .ok_or("its unstated target needs resolved placed hole positions")?;
        let mut pending = super::face_profile::inferred_hole_target(placements)?;
        // A hole written with `flip` keeps a side that leaves the material, so
        // its entry face may face along the stated direction.
        inferred_point_side = placements.len() == 1
            && points
                .as_ref()
                .and_then(|points| points.get("flip"))
                .and_then(Value::as_bool)
                == Some(true);
        if let Some(proof) = &mut pending.face {
            proof.inferred_point_side = inferred_point_side;
        }
        ctx.blends.push(pending);
    }

    let shape = definition.get("shape").unwrap_or(&Value::Null);
    if shape.get("exit_kind").is_some_and(|v| !v.is_null()) {
        return Err("a hole with an exit treatment is not mapped yet".to_owned());
    }
    let construction = shape.get("construction").unwrap_or(&Value::Null);
    if construction.get("kind").and_then(Value::as_str) == Some("native_thread") {
        return Err("a hole with native thread geometry is not mapped yet".to_owned());
    }
    let form = construction.pointer("/value/kind").unwrap_or(&Value::Null);
    let extent = definition.get("extent").unwrap_or(&Value::Null);
    let through_all = matches!(
        extent.get("kind").and_then(Value::as_str),
        Some("through_all")
    );
    let drilled_recess = form.get("kind").and_then(Value::as_str) == Some("counterbore_drilled");
    let pointed = drilled_recess
        || definition.pointer("/bottom/kind").and_then(Value::as_str) == Some("angled");
    // A through-all hole has no bottom: its drill point cannot affect the shape.
    // Newer SolidCraft drills a bounded entry-recess hole to a point as well.
    let recess_tip = crate::VersionGate::EntryRecessTip.supported(ctx.target_version);
    if !through_all
        && pointed
        && matches!(
            form.get("kind").and_then(Value::as_str),
            Some("counterbore" | "counterbore_drilled" | "countersink" | "chamfer")
        )
        && !recess_tip
    {
        return Err("SolidCraft holes take a drill point only on a plain drilled hole".to_owned());
    }
    let diameter = number(shape.get("diameter"))
        .filter(|diameter| *diameter > 0.0)
        .ok_or("its positive bore diameter is not given")?;
    let tapped = cosmetic_thread(construction.pointer("/value/specification"), diameter)?;
    let mut hole = match (
        construction.get("kind").and_then(Value::as_str),
        form.get("kind").and_then(Value::as_str),
    ) {
        (Some("form"), Some("simple")) => json!({"type": "simple"}),
        (Some("form"), Some("simple_drilled")) if through_all => json!({"type": "simple"}),
        (Some("form"), Some("simple_drilled")) => {
            let angle = number(form.get("drill_point_angle"))
                .filter(|a| *a > 0.0 && *a < std::f64::consts::PI)
                .ok_or("its drill point's angle is not given")?;
            json!({"type": "drilled", "tip_angle": format!("{}", angle.to_degrees())})
        }
        (Some("form"), Some("counterbore" | "counterbore_drilled" | "countersink" | "chamfer")) => {
            let entry = number(form.get("diameter"))
                .filter(|d| *d > diameter)
                .ok_or("its entry diameter must be greater than its bore diameter")?;
            if matches!(
                form.get("kind").and_then(Value::as_str),
                Some("counterbore" | "counterbore_drilled")
            ) {
                let depth = number(form.get("depth"))
                    .filter(|d| *d > 0.0)
                    .ok_or("its counterbore depth is not given")?;
                json!({"type": "counterbore", "cb_diameter": format!("{entry} mm"),
                    "cb_depth": format!("{depth} mm")})
            } else {
                let angle = number(form.get("angle"))
                    .filter(|a| *a > 0.0 && *a < std::f64::consts::PI)
                    .ok_or("its countersink angle is not given")?;
                json!({"type": "countersink", "cs_diameter": format!("{entry} mm"),
                    "cs_angle": format!("{}", angle.to_degrees())})
            }
        }
        (Some("form"), Some("counterdrill")) => {
            return Err(
                "a counterdrill with a conical entry and cylindrical recess is not mapped yet"
                    .to_owned(),
            )
        }
        (Some("form"), Some("partial_counterbore")) => {
            return Err("its counterbore diameter or depth is not resolved".to_owned())
        }
        (Some("form"), Some("partial_countersink")) => {
            return Err("its countersink diameter or angle is not resolved".to_owned())
        }
        (Some("form"), Some("unresolved")) => {
            return Err("its hole entry form or dimensions are not resolved".to_owned())
        }
        (Some("form"), Some(kind)) => return Err(format!("a {kind} hole is not mapped yet")),
        _ => return Err("a hole of this construction is not mapped yet".to_owned()),
    };

    // Newer SolidCraft applies entry-recess tip angles. These source forms have
    // flat bottoms; 180 degrees makes that explicit on those releases.
    if crate::VersionGate::EntryRecessTip.supported(ctx.target_version)
        && matches!(
            hole.get("type").and_then(Value::as_str),
            Some("counterbore" | "countersink")
        )
    {
        // A through-all hole's omitted drill point has no bottom to make explicit.
        let has_bottom = !(through_all && pointed);
        if let Some(fields) = hole.as_object_mut().filter(|_| has_bottom) {
            fields.insert("tip_angle".to_owned(), json!("180"));
        }
    }

    // For a hole that ends at the first face: its depths, each with the positions that have it.
    let mut first_faces = Vec::new();
    let mut drilled_at = Vec::new();
    let mut depth = None;
    let mut to = None;
    match extent.get("kind").and_then(Value::as_str) {
        Some("through_all") => {}
        None => return Err("its hole extent is not resolved".to_owned()),
        Some("blind") => {
            let length = number(extent.get("length"))
                .filter(|length| *length > 0.0)
                .ok_or("its depth is not given")?;
            depth = Some(bottom_depth(
                definition, form, &mut hole, length, diameter, recess_tip,
            )?);
        }
        Some("to_face") => {
            if number(extent.get("offset")).is_some_and(|offset| offset != 0.0) {
                return Err("a hole that ends offset from a face is not mapped yet".to_owned());
            }
            // A face with arcs or inner loops is proven by replay, like an entry face.
            let earlier = earlier_end_face(feature, extent.get("face"), ctx);
            let mut face = entry_face(feature, earlier.as_ref().or(extent.get("face")), ctx)?;
            if dot(sub(face.point, position), direction) <= 0.0
                || dot(face.normal, direction).abs() < 1.0 - 1e-9
            {
                return Err("its terminating face is not ahead of the hole".to_owned());
            }
            if let Some(entry) = face.entry.take() {
                ctx.blends.push(entry.existing());
            }
            if drilled_recess
                || hole.get("type").and_then(Value::as_str) == Some("drilled")
                || definition.pointer("/bottom/kind").and_then(Value::as_str) == Some("angled")
            {
                // A shoulder-measured extent leaves the point beyond the face
                // (CADIR depth_to_tip = false). Resolve the distance only after
                // proving that this cap exists in the preceding timeline state.
                let length = dot(sub(face.point, position), direction);
                depth = Some(bottom_depth(
                    definition, form, &mut hole, length, diameter, recess_tip,
                )?);
            } else {
                to = Some(face.point);
            }
        }
        Some("unresolved") => {
            return Err("its hole end condition is not supported yet: the source decoder did not resolve its termination; keep the imported shape".to_owned())
        }
        Some("through_next") => {
            return Err("a hole through the next material region is not mapped yet".to_owned())
        }
        Some("to_first") => {
            if pointed || hole.get("type").and_then(Value::as_str) == Some("drilled") {
                return Err("a hole ending at the first encountered face with a drill point is not supported yet: the file does not settle whether the point reaches past that face".to_owned());
            }
            if points
                .as_ref()
                .and_then(|points| points.get("flip"))
                .and_then(Value::as_bool)
                == Some(true)
            {
                return Err("a hole ending at the first encountered face points away from the material; not supported yet".to_owned());
            }
            drilled_at = places(points.as_ref(), position, definition, ctx)
                .ok_or("its hole positions are not resolved")?;
            let ends = first_ends(
                feature,
                ctx,
                &drilled_at,
                direction,
                diameter / 2.0,
                recess_depth(form, diameter)?,
                points.is_some(),
            )?;
            first_faces = by_depth(&ends)?;
            depth = first_faces.first().map(|(depth, _)| *depth);
        }
        Some("to_last") => {
            return Err("a hole ending at the last encountered face is not mapped yet".to_owned())
        }
        Some("to_vertex") => {
            return Err("a hole ending at a source vertex is not mapped yet".to_owned())
        }
        Some("offset_from_face") => {
            return Err("a hole that ends offset from a face is not mapped yet".to_owned())
        }
        Some("to_shape") => {
            return Err("a hole ending at a selected shape is not mapped yet".to_owned())
        }
        Some(other) => return Err(format!("a hole that ends {other} is not mapped yet")),
    }
    let from_datum = definition.pointer("/start/kind").and_then(Value::as_str) == Some("datum");
    // A selected entry face already proves the face a recess is cut from; a datum does not.
    let entry_open = definition.get("face").is_none_or(Value::is_null);
    let recessed = matches!(
        hole.get("type").and_then(Value::as_str),
        Some("counterbore" | "countersink")
    );
    let wall = depth;
    // Whether a depth was replaced by the point where the bore ends.
    let mut ends_at_point = false;
    if from_datum && entry_open && recessed {
        // SolidCraft cuts the recess from the face the hole enters, and an end point does
        // not move it. Replay has to find that face on the datum.
        if definition.get("infer_target_face").and_then(Value::as_bool) != Some(true) {
            let placements = definition
                .get("placements")
                .and_then(Value::as_array)
                .ok_or("its position is not given")?;
            ctx.blends
                .push(super::face_profile::datum_hole_entry(placements)?);
        }
    } else if let Some(length) = depth.filter(|_| from_datum && !recessed) {
        if definition.pointer("/start/kind").and_then(Value::as_str) == Some("datum")
            && depth.is_some()
            && hole.get("type").and_then(Value::as_str) == Some("simple")
            && ctx.target_version < crate::SolidCraftVersion::V0_60_0
        {
            return Err("a blind hole starting on a datum needs SolidCraft 0.60 or newer to preserve its end position".to_owned());
        }
        if hole.get("type").and_then(Value::as_str) != Some("simple")
            && !crate::VersionGate::DatumPointedHoleEnd.supported(ctx.target_version)
        {
            return Err("a blind hole with a drill point starting on a datum needs SolidCraft 0.69 or newer to preserve its end position".to_owned());
        }
        // SolidCraft measures a depth from the body's entry face. An absolute end point
        // keeps the bore's end, or its shoulder when it has a drill point, across the gap
        // between the datum and the material.
        to = Some(add(position, direction, length));
        depth = None;
        ends_at_point = true;
    }
    // A kept open side removes nothing. That is the source's hole only where the source
    // states the direction.
    if direction_assumed(definition) && keeps_open_side(points.as_ref()) {
        return Err(UNCONFIRMED_OPEN_SIDE.to_owned());
    }
    if definition.get("taper_angle").is_some_and(|t| !t.is_null()) {
        return Err("a tapered hole is not mapped yet".to_owned());
    }

    // Without a finished check, an unconfirmed direction stays beside the original.
    ctx.native_loft_replay_required |= direction_assumed(definition);
    let id = ctx.id();
    ctx.builds = true;
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Hole{id}")),
        "type": "hole",
        "suppressed": false,
        "diameter": format!("{diameter} mm"),
        "direction": direction,
        "hole": hole,
        "position": position,
    });
    if inferred_point_side && last_body_change(feature, ctx) {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(ENTRY_RESULT.to_owned(), json!(true));
        }
    }
    if let (Some(targets), Some(fields)) = (targets, out.as_object_mut()) {
        // SolidCraft's hole has no `targets` of its own: it cuts the feature's participants, and
        // without them every body of its component.
        fields.insert("participants".to_owned(), json!(targets));
    }
    let plain = (first_faces.len() > 1).then(|| (out.clone(), tapped.clone()));
    let end = HoleEnd { wall, depth, to };
    let thread_note = finish(&mut out, end, points.clone(), tapped, form, ctx);
    if let Some((plain, tapped)) = plain {
        let sketch_points = points
            .as_ref()
            .ok_or("its hole positions are not resolved")?;
        // The proofs of this hole run on the body before the first hole that is written.
        let proofs = earlier_proofs..ctx.blends.len();
        super::extrude::prove_next_extra(ctx, proofs);
        let label = out
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Hole")
            .to_owned();
        for (index, (length, members)) in first_faces.iter().enumerate() {
            let own = Some(points_of(sketch_points, members)?);
            if index == 0 {
                // The hole of the first position is written last and keeps the source name.
                if let (Some(fields), Some(own)) = (out.as_object_mut(), own) {
                    fields.insert("points".to_owned(), own);
                }
                continue;
            }
            let start = *members
                .first()
                .and_then(|member| drilled_at.get(*member))
                .ok_or("its hole positions are not resolved")?;
            let mut row = plain.clone();
            if let Some(fields) = row.as_object_mut() {
                fields.insert("id".to_owned(), json!(ctx.id()));
                let number = index.saturating_add(1);
                fields.insert(
                    "name".to_owned(),
                    json!(format!("{label} (depth {number})")),
                );
                fields.insert("position".to_owned(), json!(start));
            }
            let end = HoleEnd {
                wall: Some(*length),
                depth: (!ends_at_point).then_some(*length),
                to: ends_at_point.then(|| add(start, direction, *length)),
            };
            let note = finish(&mut row, end, own, tapped.clone(), form, ctx);
            if let Some(note) = note.filter(|note| Some(note) != thread_note.as_ref()) {
                report.push(Severity::Degraded, describe(feature), note);
            }
            if index > 1 && infers_body {
                let before = ctx.blends.len();
                ctx.blends
                    .push(super::face_profile::inferred_hole_body(start, direction)?);
                let proof = before..ctx.blends.len();
                super::extrude::prove_next_extra(ctx, proof);
            }
            ctx.extra.push(row);
        }
        if infers_body {
            ctx.blends.push(super::face_profile::inferred_hole_body(
                position, direction,
            )?);
        }
        report.push(
            Severity::Info,
            describe(feature),
            format!(
                "its positions end at {} different depths, so Dutchman wrote one hole for each depth",
                first_faces.len()
            ),
        );
    }
    if !first_faces.is_empty() {
        report.push(
            Severity::Info,
            describe(feature),
            first_face_note(feature, ctx),
        );
    }
    // The other side of a hole to both sides can still have material.
    if through_all
        && definition.get("both_sides").is_none()
        && out.pointer("/points/flip").and_then(Value::as_bool) == Some(true)
    {
        report.push(
            Severity::Info,
            describe(feature),
            "This hole points away from the material and changes nothing",
        );
    }
    if let Some(note) = thread_note {
        report.push(Severity::Degraded, describe(feature), note);
    }
    Ok(out)
}

const UNCONFIRMED_OPEN_SIDE: &str = "its drilling direction is not confirmed by the file, and as \
                                     read it points away from the body and would remove nothing";

/// Whether nothing in the file confirms the sense the hole drills in.
fn direction_assumed(definition: &Value) -> bool {
    definition.get("direction_assumed").and_then(Value::as_bool) == Some(true)
}

/// Whether sketch locations are flipped to the side away from the body.
fn keeps_open_side(points: Option<&Value>) -> bool {
    points
        .and_then(|points| points.get("flip"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Where a hole ends: the depth of its bore to the shoulder, and how it is written, as a depth
/// or as the point where it ends.
struct HoleEnd {
    wall: Option<f64>,
    depth: Option<f64>,
    to: Option<V3>,
}

/// Adds to `out` where the hole ends, its thread, and its sketch points. Returns the note on
/// what of the thread does not survive.
fn finish(
    out: &mut Value,
    end: HoleEnd,
    points: Option<Value>,
    tapped: Tapped,
    form: &Value,
    ctx: &Context,
) -> Option<String> {
    let HoleEnd { wall, depth, to } = end;
    if let (Some(depth), Some(fields)) = (depth, out.as_object_mut()) {
        fields.insert("depth".to_owned(), json!(format!("{depth} mm")));
    }
    let note = tapped.fields(form, wall, depth.is_none(), ctx, out);
    if let Some(fields) = out.as_object_mut() {
        if let Some(points) = points {
            fields.insert("points".to_owned(), points);
        }
        if let Some(to) = to {
            fields.insert("to".to_owned(), json!(to));
        }
    }
    note
}

/// `points` with only the sketch points at `members`.
fn points_of(points: &Value, members: &[usize]) -> Result<Value, String> {
    let ids = points
        .get("ids")
        .and_then(Value::as_array)
        .and_then(|ids| {
            members
                .iter()
                .map(|member| ids.get(*member))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or("its hole positions are not resolved")?;
    let ids = json!(ids);
    let mut own = points.clone();
    if let Some(fields) = own.as_object_mut() {
        fields.insert("ids".to_owned(), ids);
    }
    Ok(own)
}

/// Every place a hole is drilled at, in model space and in the order of its sketch points.
/// `position` is the place of a hole without sketch points.
pub(super) fn places(
    points: Option<&Value>,
    position: V3,
    definition: &Value,
    ctx: &Context,
) -> Option<Vec<V3>> {
    let Some(points) = points else {
        return Some(vec![position]);
    };
    let ids = points.get("ids")?.as_array()?;
    let feature = points.get("sketch")?.as_u64()?;
    if let Some(sketch) = ctx.sketches.values().find(|s| s.feature == feature) {
        return ids
            .iter()
            .map(|id| {
                let (_, at) = sketch
                    .points
                    .iter()
                    .find(|(known, _)| Some(known.as_str()) == id.as_str())?;
                Some(sketch.world(*at))
            })
            .collect();
    }
    // A helper sketch has one point for each placement, in their order.
    definition
        .get("placements")?
        .as_array()
        .filter(|rows| rows.len() == ids.len())?
        .iter()
        .map(|row| v3(row.get("position")))
        .collect()
}

/// How far below the entry the cylindrical bore starts: the depth of a counterbore, or of the
/// cone between a countersink's two diameters.
fn recess_depth(form: &Value, diameter: f64) -> Result<f64, String> {
    let depth = match form.get("kind").and_then(Value::as_str) {
        Some("counterbore") => number(form.get("depth")),
        Some("countersink" | "chamfer") => number(form.get("diameter"))
            .zip(number(form.get("angle")))
            .map(|(entry, angle)| (entry - diameter) / 2.0 / (angle / 2.0).tan()),
        _ => Some(0.0),
    };
    depth
        .filter(|depth| depth.is_finite() && *depth >= 0.0)
        .ok_or_else(|| "the depth of its entry recess is not resolved".to_owned())
}

/// Groups positions by depth, in the order of the first position of each depth.
fn by_depth(ends: &[f64]) -> Result<Vec<(f64, Vec<usize>)>, String> {
    const DEPTHS: usize = 64;
    let mut groups: Vec<(f64, Vec<usize>)> = Vec::new();
    for (index, end) in ends.iter().enumerate() {
        match groups
            .iter_mut()
            .find(|(depth, _)| (depth - end).abs() <= crate::tolerances::FACE_POSITION_MM)
        {
            Some((_, members)) => members.push(index),
            None => groups.push((*end, vec![index])),
        }
    }
    if groups.len() > DEPTHS {
        return Err(format!(
            "a hole ending at the first encountered face has {} different depths; not supported yet above {DEPTHS}",
            groups.len()
        ));
    }
    Ok(groups)
}

/// What the report says of a depth that a stored cylindrical wall proves.
pub(super) fn first_face_note(feature: &Value, ctx: &Context) -> String {
    let mut note = "The hole uses the depth proven by its stored cylindrical wall; the link to the terminating face is not kept".to_owned();
    if shape_changes_after(feature, ctx) {
        // The stored wall is the finished one.
        note.push_str(". This assumes that no later feature shortened that wall: if one did, the hole was deeper in the source");
    }
    note
}

/// A datum supplies the start plane only when no entry face was selected.
fn datum_start(definition: &Value, ctx: &Context) -> Result<Value, String> {
    let mut out = definition.clone();
    let is_datum = |value: &Value| value.get("kind").and_then(Value::as_str) == Some("datum");
    if definition
        .get("face")
        .is_some_and(|face| !face.is_null() && !is_datum(face))
    {
        return Ok(out);
    }
    let Some(target) = definition
        .get("start")
        .or_else(|| definition.get("face"))
        .map(|start| start.get("target").unwrap_or(start))
        .filter(|start| is_datum(start))
    else {
        return Ok(out);
    };
    let target = target.get("value").unwrap_or(target);
    if target.get("part").is_some_and(|part| !part.is_null()) {
        return Err("a hole started from a datum in another part is not supported yet".to_owned());
    }
    let frame = target
        .get("feature")
        .and_then(Value::as_str)
        .and_then(|id| ctx.planes.get(id))
        .ok_or("its hole start datum is not an earlier resolved plane")?;
    if let Some(fields) = out.as_object_mut() {
        fields.remove("face");
        // Keep the datum marker when the design projection supplied it as a face.
        // Placement uses this marker to select the gated directed side control.
        fields.insert(
            "start".to_owned(),
            json!({"kind": "datum", "value": target}),
        );
    }
    let placements = out.get_mut("placements").and_then(Value::as_array_mut)
        .filter(|placements| !placements.is_empty() && placements.len() <= 4096)
        .ok_or("a hole started from a datum needs resolved spatial placements; not supported yet for sketch locations")?;
    for placement in placements {
        if placement.get("kind").and_then(Value::as_str) != Some("directed") {
            return Err("a hole started from a datum needs a directed placement; not supported yet for this placement".to_owned());
        }
        let position = v3(placement.get("position")).ok_or("its position is not given")?;
        let direction = v3(placement.get("direction"))
            .and_then(unit)
            .ok_or("its direction is zero")?;
        let cos = dot(direction, frame.normal);
        if cos.abs() < 1e-9 {
            return Err("its hole direction is parallel to its start datum".to_owned());
        }
        let position = add(
            position,
            direction,
            dot(sub(frame.origin, position), frame.normal) / cos,
        );
        if !position.iter().all(|coordinate| coordinate.is_finite()) {
            return Err("its hole start datum intersection cannot be resolved".to_owned());
        }
        if let Some(fields) = placement.as_object_mut() {
            let [x, y, z] = position;
            fields.insert("position".to_owned(), json!({"x": x, "y": y, "z": z}));
        }
    }
    Ok(out)
}

/// Only the final body-changing source feature can be compared with final geometry.
fn last_body_change(feature: &Value, ctx: &Context) -> bool {
    let Some(ordinal) = feature.get("ordinal").and_then(Value::as_u64) else {
        return false;
    };
    ctx.arena("features").iter().all(|row| {
        if row
            .get("ordinal")
            .and_then(Value::as_u64)
            .is_some_and(|n| n < ordinal)
            || row
                .get("id")
                .is_some_and(|id| Some(id) == feature.get("id"))
            || row.get("suppressed").and_then(Value::as_bool) == Some(true)
        {
            return true;
        }
        matches!(
            super::operation_kind(row),
            Some(
                "sketch"
                    | "spatial_sketch"
                    | "datum_plane"
                    | "datum_axis"
                    | "datum_point"
                    | "tree_node"
                    | "cosmetic_thread"
                    | "reference_image"
            )
        )
    })
}

/// SolidCraft measures the cylindrical depth to the shoulder for every entry form.
fn bottom_depth(
    definition: &Value,
    form: &Value,
    hole: &mut Value,
    length: f64,
    diameter: f64,
    recess_tip: bool,
) -> Result<f64, String> {
    let mut depth = length;
    // The drilled form carries a shoulder-referenced point even if no separate
    // bottom record is supplied by the reader.
    let form_bottom = if form.get("kind").and_then(Value::as_str) == Some("counterbore_drilled") {
        json!({"kind": "angled", "included_angle": form.get("drill_point_angle"), "depth_to_tip": false})
    } else {
        Value::Null
    };
    let bottom = definition
        .get("bottom")
        .filter(|bottom| !bottom.is_null())
        .unwrap_or(&form_bottom);
    match bottom.get("kind").and_then(Value::as_str) {
        None => {}
        Some("flat") => {
            if form.get("kind").and_then(Value::as_str) == Some("simple_drilled") {
                return Err("its flat bottom conflicts with its drill-point form".to_owned());
            }
        }
        Some("angled") => {
            let angle = number(bottom.get("included_angle"))
                .filter(|a| *a > 0.0 && *a < std::f64::consts::PI)
                .ok_or("its drill point's angle is not given")?;
            // SolidCraft's depth is to the shoulder, where the point begins.
            let to_tip = bottom.get("depth_to_tip").and_then(Value::as_bool) == Some(true);
            let point = diameter / 2.0 / (angle / 2.0).tan();
            let shoulder = if to_tip { length - point } else { length };
            if shoulder <= 0.0 {
                return Err("its drill point is deeper than the hole".to_owned());
            }
            depth = shoulder;
            let tip = format!("{}", angle.to_degrees());
            match hole.as_object_mut() {
                Some(fields)
                    if recess_tip
                        && matches!(
                            fields.get("type").and_then(Value::as_str),
                            Some("counterbore" | "countersink")
                        ) =>
                {
                    fields.insert("tip_angle".to_owned(), json!(tip));
                }
                _ => *hole = json!({"type": "drilled", "tip_angle": tip}),
            }
        }
        Some(other) => return Err(format!("a hole with a {other} bottom is not mapped yet")),
    }
    if !depth.is_finite() || depth <= 0.0 {
        return Err("its drill point is deeper than the hole".to_owned());
    }
    Ok(depth)
}

/// The cosmetic thread a threaded hole keeps. SolidCraft labels a hole with an ISO metric
/// thread (`M6x1`) and keeps the source's resolved bore diameter. Its thread length and
/// left hand (0.40.0 on) and tolerance class (0.43.0 on) are written when the target stores
/// them; otherwise, and for details SolidCraft has no field for, they are reported rather than
/// blocking a hole whose geometry maps exactly. A modeled (helical) thread changes the geometry
/// and is refused.
#[derive(Clone, Default)]
struct Tapped {
    label: Option<String>,
    /// Why the thread is left out entirely.
    left_out: Option<String>,
    left_hand: bool,
    class: Option<String>,
    length: ThreadLength,
}

#[derive(Clone, Default)]
enum ThreadLength {
    #[default]
    Full,
    Blind(Option<f64>),
    TappedStandard,
}

fn cosmetic_thread(specification: Option<&Value>, bore: f64) -> Result<Tapped, String> {
    let Some(specification) = specification.filter(|value| !value.is_null()) else {
        return Ok(Tapped::default());
    };
    if specification.get("kind").and_then(Value::as_str) != Some("threaded") {
        return Ok(Tapped::default());
    }
    if specification.get("modeled").and_then(Value::as_bool) == Some(true) {
        return Err("a hole with a modeled thread is not mapped yet".to_owned());
    }
    let designation = specification
        .get("designation")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let pitch = number(specification.get("pitch")).filter(|p| *p > 0.0);
    let label = match designation {
        None => Err("its thread size is not given".to_owned()),
        Some(designation) => match metric_thread(designation, pitch) {
            None => Err(format!(
                "SolidCraft labels ISO metric threads only, not {designation}"
            )),
            Some((major, pitch)) if !thread_fits(major, pitch, bore) => Err(format!(
                "an {designation} thread does not fit its {bore} mm bore"
            )),
            Some((major, pitch)) => Ok(format!("M{major}x{pitch}")),
        },
    };
    let label = match label {
        Ok(label) => label,
        Err(why) => {
            return Ok(Tapped {
                left_out: Some(format!("its thread is left out ({why}); the bore is kept")),
                ..Tapped::default()
            })
        }
    };
    Ok(Tapped {
        label: Some(label),
        left_out: None,
        left_hand: specification.get("hand").and_then(Value::as_str) == Some("left"),
        class: specification
            .get("class")
            .and_then(Value::as_str)
            .map(str::to_owned),
        length: match specification.pointer("/depth/kind").and_then(Value::as_str) {
            Some("blind") => ThreadLength::Blind(
                number(specification.pointer("/depth/depth")).filter(|d| *d > 0.0),
            ),
            Some("tapped_standard") => ThreadLength::TappedStandard,
            _ => ThreadLength::Full,
        },
    })
}

impl Tapped {
    /// Writes the thread fields the target stores into `out` and returns the note on what of
    /// the thread does not survive. `depth` is a blind hole's depth to the shoulder, and
    /// `gap` says that it may start above the material, where SolidCraft's thread starts.
    fn fields(
        self,
        form: &Value,
        depth: Option<f64>,
        gap: bool,
        ctx: &Context,
        out: &mut Value,
    ) -> Option<String> {
        let Some(label) = self.label else {
            return self.left_out;
        };
        let target = ctx.target_version;
        let threads = crate::VersionGate::HoleThreadDepth.supported(target);
        let mut fields = serde_json::Map::new();
        fields.insert("thread".to_owned(), json!(label));
        let mut lost = Vec::new();
        if self.left_hand {
            if threads {
                fields.insert("hand".to_owned(), json!("left"));
            } else {
                lost.push("its left-hand direction".to_owned());
            }
        }
        if let Some(class) = self.class {
            if crate::VersionGate::HoleThreadClass.supported(target) && iso_metric_class(&class) {
                fields.insert("thread_class".to_owned(), json!(class));
            } else {
                lost.push(format!("its {class} tolerance class"));
            }
        }
        match self.length {
            ThreadLength::Full => {}
            ThreadLength::TappedStandard => lost.push("its standard tapped runout".to_owned()),
            ThreadLength::Blind(None) => lost.push("its thread length".to_owned()),
            ThreadLength::Blind(Some(length)) => {
                // SolidCraft's thread length runs from the cylindrical wall's entry and must
                // fit that wall. Only a blind hole without an entry recess shows its wall
                // here: the thread starts at the hole's start, as the source measures it.
                let plain = matches!(
                    form.get("kind").and_then(Value::as_str),
                    Some("simple" | "simple_drilled")
                );
                match depth.filter(|_| plain) {
                    Some(wall) if length >= wall - 1e-9 => {}
                    Some(_) if threads && !gap => {
                        fields.insert("thread_depth".to_owned(), json!(format!("{length} mm")));
                    }
                    _ => lost.push(format!("its {length} mm thread length")),
                }
            }
        }
        if let Some(out) = out.as_object_mut() {
            out.extend(fields);
        }
        (!lost.is_empty()).then(|| {
            format!(
                "its thread is kept as a cosmetic {label} label{}, without {}",
                if out.get("thread_depth").is_some() {
                    ""
                } else {
                    " over the whole hole"
                },
                series(&lost)
            )
        })
    }
}

/// An ISO metric internal-thread tolerance class SolidCraft accepts: `6H`, `7G` or a pitch
/// and minor diameter class such as `5H6H`.
fn iso_metric_class(class: &str) -> bool {
    let bytes = class.as_bytes();
    matches!(bytes.len(), 2 | 4)
        && bytes
            .chunks(2)
            .all(|pair| matches!(pair, [b'3'..=b'9', b'G' | b'H']))
}

/// `a`, `a and b`, or `a, b, and c`.
fn series(items: &[String]) -> String {
    dutchman_core::join_list(items, dutchman_core::Conjunction::And)
}

/// ISO 261 coarse pitches, for a metric designation that gives no pitch.
const ISO_COARSE: [(f64, f64); 34] = [
    (1.0, 0.25),
    (1.2, 0.25),
    (1.4, 0.3),
    (1.6, 0.35),
    (1.8, 0.35),
    (2.0, 0.4),
    (2.5, 0.45),
    (3.0, 0.5),
    (3.5, 0.6),
    (4.0, 0.7),
    (5.0, 0.8),
    (6.0, 1.0),
    (7.0, 1.0),
    (8.0, 1.25),
    (10.0, 1.5),
    (12.0, 1.75),
    (14.0, 2.0),
    (16.0, 2.0),
    (18.0, 2.5),
    (20.0, 2.5),
    (22.0, 2.5),
    (24.0, 3.0),
    (27.0, 3.0),
    (30.0, 3.5),
    (33.0, 3.5),
    (36.0, 4.0),
    (39.0, 4.0),
    (42.0, 4.5),
    (45.0, 4.5),
    (48.0, 5.0),
    (52.0, 5.0),
    (56.0, 5.5),
    (60.0, 5.5),
    (64.0, 6.0),
];

/// The major diameter and pitch (mm) of an ISO metric designation such as `M6`, `M6x0.75`
/// or `M6x1-6H`; a pitch the designation leaves out comes from `pitch`, then the coarse
/// series. A class or hand after the size is not part of it.
pub(super) fn metric_thread(designation: &str, pitch: Option<f64>) -> Option<(f64, f64)> {
    let upper = designation.trim().to_ascii_uppercase();
    let body = upper.strip_prefix('M')?;
    let size: String = body
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | 'X' | '\u{d7}' | ' '))
        .filter(|c| *c != ' ')
        .collect();
    let (major, own_pitch) = match size.split_once(['X', '\u{d7}']) {
        Some((major, pitch)) => (major.parse::<f64>().ok()?, Some(pitch.parse::<f64>().ok()?)),
        None => (size.parse::<f64>().ok()?, None),
    };
    let pitch = own_pitch.or(pitch).or_else(|| {
        ISO_COARSE
            .iter()
            .find(|(size, _)| (size - major).abs() < 1e-9)
            .map(|(_, pitch)| *pitch)
    })?;
    (major.is_finite() && pitch.is_finite() && major > 0.0 && pitch > 0.0 && pitch < major)
        .then_some((major, pitch))
}

/// Whether SolidCraft accepts a thread of `major` and `pitch` on a hole of `bore`: the bore
/// is near the thread's minor diameter or its tap drill.
fn thread_fits(major: f64, pitch: f64, bore: f64) -> bool {
    (major - pitch * 1.0825 - bore).abs() < 0.2 * major
        || (major - pitch - bore).abs() < 0.15 * major
}

/// A complete placement, or sketch locations that keep following their sketch.
fn placement(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<(V3, V3, Option<Value>), String> {
    if let Some(placements) = definition.get("placements").and_then(Value::as_array) {
        let [placement] = placements.as_slice() else {
            if definition.get("profile").is_none_or(Value::is_null) {
                return spatial_placements(feature, definition, ctx, placements);
            }
            return sketch_placements(feature, definition, ctx, placements);
        };
        return match placement.get("kind").and_then(Value::as_str) {
            Some("directed") => {
                let position = v3(placement.get("position")).ok_or("its position is not given")?;
                let direction = v3(placement.get("direction"))
                    .and_then(unit)
                    .ok_or("its direction is zero")?;
                if let Some(round) = round_face(feature, definition.get("face"), ctx)? {
                    if !round.drills_inward(position, direction) {
                        return Err(
                            "a hole referring to a curved face needs a placement on its entry cylinder pointing inward; not supported yet for this placement"
                                .to_owned(),
                        );
                    }
                    return Ok((position, direction, None));
                }
                if definition.get("face").is_some_and(|face| !face.is_null()) {
                    let mut face = start_face(feature, definition.get("face"), ctx)?;
                    if dot(sub(position, face.point), face.normal).abs() > 1e-7
                        || !face.contains(position)
                        || (face.entry.is_none() && dot(direction, face.normal) >= 0.0)
                    {
                        return Err("its placement does not drill into its entry face".to_owned());
                    }
                    if let Some(entry) = face.entry.take() {
                        ctx.blends.push(entry.pending_at(direction, true, position));
                    }
                }
                // A single spatial hole is loaded through SolidCraft's legacy Single
                // placement, which mirrors an outward direction into the body. Use the
                // sketch-point side control when the preceding body proves this is a no-op.
                // Datum starts are new work, so they take the window's side-control gate.
                let on_datum =
                    definition.pointer("/start/kind").and_then(Value::as_str) == Some("datum");
                // An inferred entry has only its direction to say which side it is on,
                // so it takes the side control as soon as the target has it.
                let inferred = definition.get("infer_target_face").and_then(Value::as_bool)
                    == Some(true)
                    && ctx.target_version >= crate::SolidCraftVersion::V0_69_0;
                // Every release from 0.69 also has the side control the condition asks for.
                let datum_start = on_datum || inferred;
                if (datum_start
                    && crate::VersionGate::DirectedThroughHoleSide.supported(ctx.target_version))
                    || (definition.pointer("/extent/kind").and_then(Value::as_str)
                        == Some("through_all")
                        && crate::VersionGate::DirectedThroughHoleSide
                            .supported(ctx.target_version))
                {
                    let normal = direction.map(|c| -c);
                    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
                        .into_iter()
                        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
                        .ok_or("its direction is zero")?;
                    let x = unit(cross(helper, normal)).ok_or("its direction is zero")?;
                    let y = unit(cross(normal, x)).ok_or("its direction is zero")?;
                    let entities = [json!({"id": "location", "construction": false,
                        "geometry": {"kind": "point", "position": {"u": 0.0, "v": 0.0}}})];
                    let (_, mapped) =
                        synthesized(0, "Hole locations", (position, x, y), &entities)?;
                    let flip = material_side(feature, &mapped, ctx)
                        .is_some_and(|toward| dot(direction, toward) < -1e-9);
                    if on_datum || flip {
                        let id = ctx.id();
                        let (sketch, mapped) =
                            synthesized(id, "Hole locations", (position, x, y), &entities)?;
                        let ids: Vec<_> = mapped.points.iter().skip(1).map(|(id, _)| id).collect();
                        ctx.extra.push(sketch);
                        return Ok((
                            position,
                            direction,
                            Some(json!({"sketch": id, "ids": ids, "flip": flip})),
                        ));
                    }
                }
                Ok((position, direction, None))
            }
            Some("axis") => {
                if let Some(round) = round_face(feature, definition.get("face"), ctx)? {
                    let origin =
                        v3(placement.get("origin")).ok_or("its axis origin is not given")?;
                    let axis = v3(placement.get("axis"))
                        .and_then(unit)
                        .ok_or("its axis is zero")?;
                    let (position, direction) = round.entry(origin, axis)?;
                    return Ok((position, direction, None));
                }
                let mut face = start_face(feature, definition.get("face"), ctx)?;
                let origin = v3(placement.get("origin")).ok_or("its axis origin is not given")?;
                let axis = v3(placement.get("axis"))
                    .and_then(unit)
                    .ok_or("its axis is zero")?;
                let cos = dot(axis, face.normal);
                if cos.abs() < 1e-9 {
                    return Err("its hole axis is parallel to its entry face".to_owned());
                }
                let position = add(
                    origin,
                    axis,
                    dot(sub(face.point, origin), face.normal) / cos,
                );
                if !position.iter().all(|c| c.is_finite()) || !face.contains(position) {
                    return Err("its hole axis misses its entry face".to_owned());
                }
                // An axis has no sign: the entry face supplies the inward direction.
                let direction = axis.map(|c| if cos > 0.0 { -c } else { c });
                if let Some(entry) = face.entry.take() {
                    ctx.blends
                        .push(entry.pending_at(direction, false, position));
                }
                Ok((position, direction, None))
            }
            _ => Err("a hole of this placement is not mapped yet".to_owned()),
        };
    }
    let (position, direction, points, _) = sketch_locations(feature, definition, ctx, None)?;
    Ok((position, direction, points))
}

/// Parallel, coplanar directed entries already give complete hole locations. A
/// helper sketch keeps them editable using SolidCraft's existing multi-point hole.
/// Each placement passes the same entry-face checks as a single spatial hole.
fn spatial_placements(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    placements: &[Value],
) -> Result<(V3, V3, Option<Value>), String> {
    if placements.is_empty() || placements.len() > 4096 {
        return Err(
            "its spatial hole placements are empty or exceed the location limit".to_owned(),
        );
    }
    if !crate::VersionGate::SpatialHoleLocations.supported(ctx.target_version) {
        return Err(
            "multiple spatial hole locations need SolidCraft 0.44 patch 1 or newer".to_owned(),
        );
    }
    let mut entries = Vec::new();
    let mut single = definition.clone();
    // Each placement is read alone. The sketch it may add for its own side is dropped, as
    // one sketch of all the locations replaces it, but the side it found still counts.
    let sketches = ctx.extra.len();
    let mut open_side = false;
    for item in placements {
        // An axis takes its side from the entry face, as a single one does.
        if !matches!(
            item.get("kind").and_then(Value::as_str),
            Some("directed" | "axis")
        ) {
            return Err("multiple spatial hole placements are not mapped yet".to_owned());
        }
        *single
            .get_mut("placements")
            .ok_or("its placements are missing")? = json!([item]);
        let (position, direction, points) = placement(feature, &single, ctx)?;
        open_side |= keeps_open_side(points.as_ref());
        entries.push((position, direction));
    }
    ctx.extra.truncate(sketches);
    if open_side && direction_assumed(definition) {
        return Err(UNCONFIRMED_OPEN_SIDE.to_owned());
    }
    let &(origin, direction) = entries.first().ok_or("its placements are missing")?;
    // Match an entry sketch's outward-facing normal; drilling runs against it.
    let normal = direction.map(|c| -c);
    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
        .ok_or("its direction is zero")?;
    let x = unit(cross(helper, normal)).ok_or("its direction is zero")?;
    let y = unit(cross(normal, x)).ok_or("its direction is zero")?;
    let mut entities = Vec::new();
    for (index, &(position, along)) in entries.iter().enumerate() {
        if dot(direction, along) < 1.0 - 1e-9 {
            return Err("holes drilled in different directions are not mapped yet".to_owned());
        }
        let delta = sub(position, origin);
        if dot(delta, direction).abs() > ON {
            return Err(
                "spatial hole locations on different entry planes are not mapped yet".to_owned(),
            );
        }
        let u = dot(delta, x);
        let v = dot(delta, y);
        if !u.is_finite() || !v.is_finite() {
            return Err("its spatial hole locations cannot be resolved".to_owned());
        }
        entities.push(
            json!({"id": format!("location{index}"), "construction": false,
            "geometry": {"kind": "point", "position": {"u": u, "v": v}}}),
        );
    }
    let id = ctx.id();
    let (sketch, mapped) = synthesized(id, "Hole locations", (origin, x, y), &entities)?;
    let ids: Vec<_> = mapped.points.iter().skip(1).map(|(id, _)| id).collect();
    let points = json!({"sketch": id, "ids": ids});
    ctx.extra.push(sketch);
    Ok((origin, direction, Some(points)))
}

/// Several directed placements, drilled at the sketch locations they stand on: every
/// placement must be one of the hole's sketch locations, every location one of the
/// placements, and all of them must drill the same way.
fn sketch_placements(
    feature: &Value,
    definition: &Value,
    ctx: &Context,
    placements: &[Value],
) -> Result<(V3, V3, Option<Value>), String> {
    const NEAR: f64 = 1e-6;
    let mut spots = Vec::new();
    let mut direction = None::<V3>;
    for placement in placements {
        if placement.get("kind").and_then(Value::as_str) != Some("directed") {
            return Err("multiple spatial hole placements are not mapped yet".to_owned());
        }
        let position = v3(placement.get("position")).ok_or("its position is not given")?;
        let along = v3(placement.get("direction"))
            .and_then(unit)
            .ok_or("its direction is zero")?;
        if direction.is_some_and(|first| dot(first, along) < 1.0 - 1e-9) {
            return Err("holes drilled in different directions are not mapped yet".to_owned());
        }
        direction.get_or_insert(along);
        spots.push(position);
    }
    let direction = direction.ok_or("its placements are missing")?;
    let (position, direction, points, worlds) =
        sketch_locations(feature, definition, ctx, Some(direction)).map_err(|reason| {
            format!("multiple spatial hole placements without sketch locations: {reason}")
        })?;
    let near = |a: V3, b: V3| dot(sub(a, b), sub(a, b)).sqrt() <= NEAR;
    if worlds.len() != spots.len()
        || !spots.iter().all(|s| worlds.iter().any(|w| near(*s, *w)))
        || !worlds.iter().all(|w| spots.iter().any(|s| near(*s, *w)))
    {
        return Err("its placements are not its sketch locations".to_owned());
    }
    Ok((position, direction, points))
}

/// A mapped sketch and points of it: their ids and positions in the sketch.
pub(super) type PickedLocations<'c> = (&'c Mapped, Vec<(String, [f64; 2])>);

/// The earlier mapped sketch `definition`'s `profile` picks points of, and those points: their
/// ids and positions in the sketch, in its order. Holes and point patterns both read picks here.
pub(super) fn picked_locations<'c>(
    definition: &Value,
    ctx: &'c Context,
) -> Result<PickedLocations<'c>, String> {
    let profile = definition.get("profile").unwrap_or(&Value::Null);
    let kind = profile.get("kind").and_then(Value::as_str);
    let value = profile.get("value").unwrap_or(&Value::Null);
    let sketch_id = match kind {
        Some("sketch") => value.as_str(),
        Some("sketch_entities") => value.get("sketch").and_then(Value::as_str),
        Some("sketch_profiles" | "sketch_regions") => {
            return Err("holes placed from sketch profile regions are not mapped yet".to_owned())
        }
        Some("sketch_selection") => {
            return Err("its selected sketch hole locations are not resolved".to_owned())
        }
        Some("historical_faces" | "faces") => {
            return Err("holes placed from face profiles are not mapped yet".to_owned())
        }
        Some("feature" | "generated") => {
            return Err("holes placed from generated curve profiles are not mapped yet".to_owned())
        }
        _ => return Err("a hole placed without resolved points is not mapped yet".to_owned()),
    }
    .ok_or("its sketch is not resolved")?;
    let sketch = ctx
        .sketches
        .get(sketch_id)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let selected = if kind == Some("sketch_entities") {
        let entities = value
            .get("entities")
            .and_then(Value::as_array)
            .filter(|ids| !ids.is_empty() && ids.len() <= 4096)
            .ok_or("its selected hole locations are not resolved")?;
        let selected = entities
            .iter()
            .map(|id| {
                id.as_str()
                    .filter(|id| sketch.shapes.contains_key(*id))
                    .ok_or("its selected hole locations are not in its sketch")
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        Some(selected)
    } else {
        // Construction references become hole locations only when explicitly selected.
        let construction: BTreeSet<&str> = ctx
            .arena("sketch_entities")
            .iter()
            .filter(|entity| entity.get("sketch").and_then(Value::as_str) == Some(sketch_id))
            .filter(|entity| entity.get("construction").and_then(Value::as_bool) == Some(true))
            .filter_map(|entity| entity.get("id").and_then(Value::as_str))
            .collect();
        Some(
            sketch
                .shapes
                .keys()
                .map(String::as_str)
                .filter(|id| !construction.contains(id))
                .collect(),
        )
    };
    let locations = locations(sketch, definition.get("profile_filter"), selected.as_ref())?;
    Ok((sketch, locations))
}

/// Sketch locations that keep following their sketch, the first one's position, the drill
/// direction (`direction`, else against the sketch normal) and every location's position.
fn sketch_locations(
    feature: &Value,
    definition: &Value,
    ctx: &Context,
    direction: Option<V3>,
) -> Result<(V3, V3, Option<Value>, Vec<V3>), String> {
    let (sketch, locations) = picked_locations(definition, ctx)?;
    let first = locations
        .first()
        .ok_or("its sketch has no points to drill at")?;
    let mut direction = match direction.or_else(|| v3(definition.get("direction"))) {
        Some(direction) => unit(direction).ok_or("its direction is zero")?,
        None => sketch.normal.map(|c| -c),
    };
    // SolidCraft's multi-point placement drills perpendicular to the sketch.
    if dot(direction, sketch.normal).abs() < 1.0 - 1e-9 {
        return Err("a hole oblique to its location sketch is not mapped yet".to_owned());
    }
    if definition
        .get("prove_design_entry")
        .and_then(Value::as_bool)
        == Some(true)
    {
        let face = design_entry(feature, sketch, ctx)
            .ok_or("its design sketch does not prove a bounded extrusion cap")?;
        direction = face.normal.map(|c| -c);
        if !locations
            .iter()
            .all(|(_, p)| face.contains(sketch.world(*p)))
        {
            return Err("its design sketch does not prove a direction into the target body".into());
        }
    }
    let position = sketch.world(first.1);
    let worlds = locations.iter().map(|(_, p)| sketch.world(*p)).collect();
    let ids: Vec<String> = locations.into_iter().map(|(id, _)| id).collect();
    let mut points = json!({"sketch": sketch.feature, "ids": ids});
    // SolidCraft drills every sketch point into the material on its side of the sketch plane
    // and drops the stated direction. A direction that leaves the one body there is kept by a
    // flip of the side it would pick, which then removes nothing, as in the source. A Single
    // hole is not used for one point: design format 23 opens it with the legacy outward
    // mirroring, so it would cut into the material.
    let keeps_side = crate::VersionGate::HoleSketchPointSide.supported(ctx.target_version);
    if let (true, Some(toward), Some(fields)) = (
        keeps_side,
        material_side(feature, sketch, ctx),
        points.as_object_mut(),
    ) {
        if dot(direction, toward) < -1e-9 {
            fields.insert("flip".to_owned(), json!(true));
        }
    }
    Ok((position, direction, Some(points), worlds))
}

/// The way from `sketch`'s plane into the material, when the hole's sketch lies on or beyond
/// a cap of the only body before the hole, so that body is wholly on one side of the plane.
/// `None` when that is not proven: another or unmapped feature, a sketch inside the body, or
/// a body this proof does not cover.
fn material_side(feature: &Value, sketch: &Mapped, ctx: &Context) -> Option<V3> {
    const NEAR: f64 = 1e-7;
    let ordinal = feature.get("ordinal").and_then(Value::as_u64)?;
    let mut earlier = ctx.arena("features").iter().filter(|row| {
        // Reference geometry makes no body: an Inventor part lists its three origin planes first.
        super::operation_kind(row)
            .is_none_or(|kind| kind != "sketch" && !kind.starts_with("datum_"))
            && row
                .get("ordinal")
                .and_then(Value::as_u64)
                .is_some_and(|before| before < ordinal)
    });
    let body = earlier.next()?;
    if earlier.next().is_some()
        || !body
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| ctx.feature_names.contains_key(id))
    {
        return None;
    }
    let op = super::operation(body);
    if op.get("op").and_then(Value::as_str) != Some("new_body") {
        return None;
    }
    let along = sketch.normal;
    let (low, high) = match super::operation_kind(body)? {
        "block" => {
            let (corner, extent) = super::primitive::box_bounds(op).ok()?;
            // A box's height range along the normal: its corner plus, per axis, the part of
            // its extent that points along or against the normal.
            let base = dot(corner, along);
            let (rise, fall) = extent
                .iter()
                .zip(along)
                .fold((0.0, 0.0), |(up, down), (e, n)| {
                    let step = e * n;
                    (up + step.max(0.0), down + step.min(0.0))
                });
            let heights = [base + fall, base + rise];
            (
                heights.iter().copied().fold(f64::INFINITY, f64::min),
                heights.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            )
        }
        "extrude" => {
            if op.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
                || op
                    .pointer("/extent/side/termination/kind")
                    .and_then(Value::as_str)
                    != Some("blind")
                || number(op.pointer("/extent/side/draft")).is_some_and(|a| a != 0.0)
                || op
                    .get("start")
                    .is_some_and(|s| s.get("kind").and_then(Value::as_str) != Some("profile_plane"))
            {
                return None;
            }
            let length = number(op.pointer("/extent/side/termination/length"))?;
            let (id, _) = super::profile::profile(op.get("profile"), ctx).ok()?;
            let profile = ctx.sketches.get(&id)?;
            let sign = extrusion_sign(op, profile.normal)?;
            let cos = dot(profile.normal, along);
            if cos.abs() < 1.0 - 1e-9 {
                return None;
            }
            // Every point of the body is a point of the profile plane, moved up to `length`.
            let base = dot(profile.origin, along);
            let end = base + sign * length * cos;
            (base.min(end), base.max(end))
        }
        _ => return None,
    };
    let at = dot(sketch.origin, along);
    if at >= high - NEAR {
        Some(along.map(|c| -c))
    } else if at <= low + NEAR {
        Some(along)
    } else {
        None
    }
}

/// A whole cylinder an entry face of the hole's own input topology stands on. The input
/// topology is the model as it was just before the hole, so no earlier operation has to be
/// proven to have made the face.
struct Round {
    origin: V3,
    axis: V3,
    radius: f64,
    low: f64,
    high: f64,
}

/// How far, in millimeters, a point may be from the cylinder and still be on it.
const ON: f64 = 1e-6;

impl Round {
    /// The part of `point` away from the axis, and how far along the axis it is.
    fn radial(&self, point: V3) -> (V3, f64) {
        let d = sub(point, self.origin);
        let along = dot(d, self.axis);
        (sub(d, add([0.0; 3], self.axis, along)), along)
    }

    fn on_face(&self, point: V3) -> bool {
        let (radial, along) = self.radial(point);
        (dot(radial, radial).sqrt() - self.radius).abs() <= ON * self.radius.max(1.0)
            && along >= self.low - ON
            && along <= self.high + ON
    }

    /// A directed placement supplies the entry point and drilling direction exactly.
    /// Its radial component must enter the material; tangencies have no entry.
    fn drills_inward(&self, position: V3, direction: V3) -> bool {
        self.on_face(position)
            && unit(self.radial(position).0).is_some_and(|outward| dot(outward, direction) < -1e-9)
    }

    /// Where a hole axis along a radius meets the cylinder, and the way it drills in. An axis
    /// has no sign and meets the cylinder twice, so the end nearer `origin` is the entry, and
    /// an origin midway between them leaves it open.
    fn entry(&self, origin: V3, axis: V3) -> Result<(V3, V3), String> {
        if dot(axis, self.axis).abs() > 1e-9 {
            return Err("its hole axis is not along a radius of its entry cylinder".to_owned());
        }
        let centre = add(self.origin, self.axis, self.radial(origin).1);
        if super::sketch::cross(axis, sub(origin, centre))
            .iter()
            .any(|c| c.abs() > ON * self.radius.max(1.0))
        {
            return Err("its hole axis does not cross the axis of its entry cylinder".to_owned());
        }
        let near = add(centre, axis, self.radius);
        let far = add(centre, axis, -self.radius);
        let distance = |p: V3| dot(sub(p, origin), sub(p, origin)).sqrt();
        if (distance(near) - distance(far)).abs() <= ON * self.radius.max(1.0) {
            return Err(
                "its hole axis meets its entry cylinder at two points and its origin does not choose between them"
                    .to_owned(),
            );
        }
        let position = if distance(near) < distance(far) {
            near
        } else {
            far
        };
        if !self.on_face(position) {
            return Err("its hole axis misses its entry cylinder".to_owned());
        }
        let direction = unit(sub(centre, position)).ok_or("its entry cylinder has no radius")?;
        Ok((position, direction))
    }
}

/// Prove an entire outer wall from one filled circle extruded without draft.
/// A saved surface only identifies the carrier; this builder establishes that the
/// entry existed before the hole, independently of the saved result's trims.
fn extruded_round(
    previous: &Value,
    origin: V3,
    axis: V3,
    radius: f64,
    ctx: &Context,
) -> Result<Round, &'static str> {
    let op = super::operation(previous);
    if radius <= 0.0
        || op.get("op").and_then(Value::as_str) != Some("new_body")
        || op.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
        || op
            .pointer("/extent/side/termination/kind")
            .and_then(Value::as_str)
            != Some("blind")
        || number(op.pointer("/extent/side/draft")).is_some_and(|a| a != 0.0)
        || op.get("solid").and_then(Value::as_bool) == Some(false)
        || op
            .get("start")
            .is_some_and(|s| s.get("kind").and_then(Value::as_str) != Some("profile_plane"))
    {
        return Err("extrusion_form");
    }
    // A typed thin extrusion is written from its own record, not from this row.
    if !matches!(super::thin::map(previous, ctx), Ok(None)) {
        return Err("extrusion_thin_wall");
    }
    let length =
        number(op.pointer("/extent/side/termination/length")).ok_or("extrusion_length_missing")?;
    if length <= 0.0 {
        return Err("extrusion_positive_length");
    }
    let sign = match op.pointer("/direction/kind").and_then(Value::as_str) {
        None | Some("profile_normal") => 1.0,
        Some("reversed_profile_normal") => -1.0,
        _ => return Err("extrusion_normal_direction"),
    };
    let (id, selection) = super::profile::profile(op.get("profile"), ctx)
        .map_err(|_| "extrusion_profile_unresolved")?;
    let sketch = ctx.sketches.get(&id).ok_or("mapped_sketch_missing")?;
    let profiles = ctx
        .row("sketches", &id)
        .and_then(|r| r.get("profiles"))
        .and_then(Value::as_array)
        .ok_or("profile_loops_missing")?;
    let [profile] = profiles.as_slice() else {
        return Err("single_filled_profile");
    };
    let [entry] = profile.as_array().ok_or("profile_uses_missing")?.as_slice() else {
        return Err("single_circle_use");
    };
    let entity = entry
        .get("entity")
        .and_then(Value::as_str)
        .ok_or("profile_entity_missing")?;
    let curve = sketch.curve(entity).ok_or("mapped_circle_missing")?;
    if curve.kind != "circle" || dot(sketch.normal, axis).abs() < 1.0 - 1e-9 {
        return Err("circle_and_parallel_axis");
    }
    let whole = match selection.get("type").and_then(Value::as_str) {
        Some("all") => true,
        Some("curves") => selection.get("loops") == Some(&json!([curve.ids()])),
        _ => false,
    };
    if !whole {
        return Err("profile_selection_whole_circle");
    }
    let source = ctx
        .row("sketch_entities", entity)
        .ok_or("source_circle_missing")?;
    if source.get("sketch").and_then(Value::as_str) != Some(id.as_str())
        || source.pointer("/geometry/kind").and_then(Value::as_str) != Some("circle")
        || (number(source.pointer("/geometry/radius")).ok_or("source_radius_missing")? - radius)
            .abs()
            > ON
    {
        return Err("source_circle_matches");
    }
    let (_, center) = sketch
        .points
        .get(curve.center.ok_or("circle_center_missing")?)
        .ok_or("circle_center_missing")?;
    let base = sketch.world(*center);
    let delta = sub(base, origin);
    let low = dot(delta, axis);
    let off = sub(delta, add([0.0; 3], axis, low));
    if dot(off, off).sqrt() > ON {
        return Err("extrusion_coaxial_axis");
    }
    let end = low + sign * length * dot(sketch.normal, axis);
    Ok(Round {
        origin,
        axis,
        radius,
        low: low.min(end),
        high: low.max(end),
    })
}

/// Whether a timeline row neither makes nor changes a body.
fn leaves_bodies(row: &Value) -> bool {
    row.get("suppressed").and_then(Value::as_bool) == Some(true)
        || super::unchanged_geometry(row)
        || super::operation_kind(row).is_some_and(|kind| {
            matches!(
                kind,
                "sketch" | "spatial_sketch" | "tree_node" | "reference_image"
            ) || kind.starts_with("datum_")
        })
}

/// A saved cylinder is usable only when the last mapped builder proves its carrier
/// and finite extent. The saved result alone may contain faces made by the hole.
fn saved_round_checked(
    feature: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Round, &'static str> {
    let ids = match selection
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("saved_selection_kind")?
    {
        "faces" => selection.get("value").ok_or("saved_face_ids_missing")?,
        "resolved" => selection
            .pointer("/value/faces")
            .ok_or("saved_face_ids_missing")?,
        _ => return Err("saved_selection_kind"),
    }
    .as_array()
    .ok_or("saved_face_ids_missing")?;
    let [id] = ids.as_slice() else {
        return Err("single_saved_face");
    };
    let face = ctx
        .row("faces", id.as_str().ok_or("saved_face_id_missing")?)
        .ok_or("saved_face_missing")?;
    if face.get("sense").and_then(Value::as_str) != Some("forward") {
        return Err("forward_face_sense");
    }
    let surface = ctx
        .row(
            "surfaces",
            face.get("surface")
                .and_then(Value::as_str)
                .ok_or("saved_surface_missing")?,
        )
        .ok_or("saved_surface_missing")?;
    if surface.pointer("/geometry/kind").and_then(Value::as_str) != Some("solved") {
        return Err("saved_surface_unsolved");
    }
    let surface = surface
        .pointer("/geometry/value")
        .ok_or("saved_surface_geometry_missing")?;
    if surface
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("saved_surface_kind_missing")?
        != "cylinder"
    {
        return Err("saved_surface_cylinder");
    }
    let origin = v3(surface.get("origin")).ok_or("saved_origin_missing")?;
    let axis = v3(surface.get("axis"))
        .and_then(unit)
        .ok_or("saved_axis_missing")?;
    let radius = number(surface.get("radius")).ok_or("saved_radius_missing")?;
    let previous = ctx
        .arena("features")
        .iter()
        .filter(|row| {
            !leaves_bodies(row)
                && row
                    .get("ordinal")
                    .and_then(Value::as_u64)
                    .zip(feature.get("ordinal").and_then(Value::as_u64))
                    .is_some_and(|(before, current)| before < current)
        })
        .max_by_key(|row| row.get("ordinal").and_then(Value::as_u64))
        .ok_or("preceding_solid_missing")?;
    if !previous
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| ctx.feature_names.contains_key(id))
    {
        return Err("preceding_solid_mapped");
    }
    if super::operation_kind(previous) == Some("extrude") {
        return extruded_round(previous, origin, axis, radius, ctx);
    }
    if super::operation_kind(previous) != Some("primitive") {
        return Err("preceding_builder_supported");
    }
    let op = super::operation(previous);
    if op
        .get("op")
        .and_then(Value::as_str)
        .ok_or("builder_operation_missing")?
        != "new_body"
        || op
            .pointer("/solid/kind")
            .and_then(Value::as_str)
            .ok_or("primitive_kind_missing")?
            != "cylinder"
        || (number(op.pointer("/solid/angle")).ok_or("primitive_angle_missing")?
            - std::f64::consts::TAU)
            .abs()
            > 1e-9
        || (number(op.pointer("/solid/radius")).ok_or("primitive_radius_missing")? - radius).abs()
            > ON
        || radius <= 0.0
    {
        return Err("primitive_full_matching_cylinder");
    }
    let height = number(op.pointer("/solid/height")).ok_or("primitive_height_missing")?;
    if height <= 0.0 {
        return Err("primitive_positive_height");
    }
    let frame = op
        .get("placement")
        .and_then(Value::as_array)
        .ok_or("primitive_frame_missing")?;
    let component = |row: usize, column: usize| number(frame.get(row)?.get(column));
    let base = [
        component(0, 3).ok_or("primitive_frame_component_missing")?,
        component(1, 3).ok_or("primitive_frame_component_missing")?,
        component(2, 3).ok_or("primitive_frame_component_missing")?,
    ];
    let x = [
        component(0, 0).ok_or("primitive_frame_component_missing")?,
        component(1, 0).ok_or("primitive_frame_component_missing")?,
        component(2, 0).ok_or("primitive_frame_component_missing")?,
    ];
    let y = [
        component(0, 1).ok_or("primitive_frame_component_missing")?,
        component(1, 1).ok_or("primitive_frame_component_missing")?,
        component(2, 1).ok_or("primitive_frame_component_missing")?,
    ];
    let along = [
        component(0, 2).ok_or("primitive_frame_component_missing")?,
        component(1, 2).ok_or("primitive_frame_component_missing")?,
        component(2, 2).ok_or("primitive_frame_component_missing")?,
    ];
    if [x, y, along]
        .iter()
        .any(|v| (dot(*v, *v) - 1.0).abs() > 1e-9)
        || dot(x, y).abs() > 1e-9
        || dot(x, along).abs() > 1e-9
        || dot(y, along).abs() > 1e-9
    {
        return Err("primitive_rigid_frame");
    }
    if dot(along, axis).abs() < 1.0 - 1e-9 {
        return Err("primitive_parallel_axis");
    }
    let delta = sub(base, origin);
    let low = dot(delta, axis);
    let off = sub(delta, add([0.0; 3], axis, low));
    if dot(off, off).sqrt() > ON {
        return Err("primitive_coaxial_axis");
    }
    let end = low + height * dot(along, axis);
    Ok(Round {
        origin,
        axis,
        radius,
        low: low.min(end),
        high: low.max(end),
    })
}

fn saved_round(feature: &Value, selection: &Value, ctx: &Context) -> Option<Round> {
    saved_round_checked(feature, selection, ctx).ok()
}

/// The whole cylinder a historical entry face is, when it is one; `None` for any other
/// selection and for a historical plane, which the planar proof handles.
fn round_face(
    feature: &Value,
    selection: Option<&Value>,
    ctx: &Context,
) -> Result<Option<Round>, String> {
    if let Some(round) = selection.and_then(|s| saved_round(feature, s, ctx)) {
        return Ok(Some(round));
    }
    let Some(selection) =
        selection.filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
    else {
        return Ok(None);
    };
    let value = selection.get("value").unwrap_or(&Value::Null);
    if value
        .get("faces")
        .and_then(Value::as_array)
        .is_some_and(|faces| faces.len() > 1)
    {
        super::faces::start_plane(ctx, feature, Some(selection))?;
        return Ok(None);
    }
    if super::faces::historical_surface(ctx, feature, Some(value)) == Some("plane")
        || super::face_profile::planar_normal(feature, value, ctx).is_ok()
    {
        return Ok(None);
    }
    let (origin, axis, radius, (low, high)) =
        super::face_profile::whole_cylinder(feature, value, ctx)?;
    Ok(Some(Round {
        origin,
        axis,
        radius,
        low,
        high,
    }))
}

/// A planar face with a point on its plane. Terminating caps also need that point
/// inside their boundary, as in `faces.rs`. The final B-rep
/// alone cannot establish when a face existed: `earlier_face` also proves its cap
/// against the last preceding solid feature's sketch and extrusion distance.
struct PlanarFace {
    point: V3,
    normal: V3,
    u: V3,
    v: V3,
    corners: Vec<V3>,
    /// The exact outline, when the source states it. `corners` then only approximates arcs.
    edges: Option<Vec<super::face_profile::Edge>>,
    /// The holes the face has before the hole feature, each a loop of exact edges.
    holes: Vec<Vec<super::face_profile::Edge>>,
    entry: Option<super::face_profile::EntryFace>,
}

impl PlanarFace {
    fn contains(&self, point: V3) -> bool {
        if let Some(entry) = &self.entry {
            return entry.contains(point);
        }
        if self.corners.is_empty() {
            // A stated plane whose boundary the input does not carry: any point on it.
            return true;
        }
        let in_hole = |hole: &Vec<super::face_profile::Edge>| {
            super::face_profile::outline_points(hole, self.normal, self.u, self.v).map_or(
                true,
                |corners| {
                    super::face_profile::outline_contains(hole, &corners, self.u, self.v, point)
                },
            )
        };
        if self.holes.iter().any(in_hole) {
            return false;
        }
        if let Some(edges) = &self.edges {
            return super::face_profile::outline_contains(
                edges,
                &self.corners,
                self.u,
                self.v,
                point,
            );
        }
        let flat = |p: V3| [dot(p, self.u), dot(p, self.v)];
        let polygon: Vec<[f64; 2]> = self.corners.iter().map(|p| flat(*p)).collect();
        inside(&polygon, flat(point))
    }
}

/// Circular historical boundaries need replay, since a fillet or an earlier
/// hole may have changed the extrusion cap. Straight caps retain their existing proof.
fn entry_face(
    feature: &Value,
    selection: Option<&Value>,
    ctx: &Context,
) -> Result<PlanarFace, String> {
    if let Some(value) = selection
        .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
        .and_then(|s| s.get("value"))
    {
        if let Some(entry) = super::face_profile::curved_hole_face(feature, value, ctx)? {
            return Ok(replayed(entry));
        }
        return earlier_face(feature, selection, ctx).or_else(|reason| {
            match super::face_profile::replayed_hole_face(feature, value, ctx) {
                Ok(Some(entry)) => Ok(replayed(entry)),
                _ => Err(reason),
            }
        });
    }
    earlier_face(feature, selection, ctx)
}

/// The end face of a hole as a face of the hole's own input state, when a later feature left
/// no such face in the finished part. `None` keeps the selection as it is.
fn earlier_end_face(feature: &Value, selection: Option<&Value>, ctx: &Context) -> Option<Value> {
    let selection =
        selection.filter(|s| s.get("kind").and_then(Value::as_str) == Some("resolved"))?;
    let [id] = selection.pointer("/value/faces")?.as_array()?.as_slice() else {
        return None;
    };
    if ctx.row("faces", id.as_str()?).is_some() {
        return None;
    }
    let feature = feature.get("id")?;
    let mut states = ctx
        .arena("feature_input_topologies")
        .iter()
        .filter(|state| state.get("input_of") == Some(feature));
    let state = states.next()?;
    if states.next().is_some() || !state.get("faces")?.as_array()?.contains(id) {
        return None;
    }
    Some(
        json!({"kind": "historical", "value": {"state": state.get("id")?, "faces": [id],
        "native": "design input faces"}}),
    )
}

/// The face a hole starts on: its entry face, or, when its input topology states the face's
/// plane but carries no boundary for it (a split face), that oriented plane. The hole's own
/// placement must still lie on the plane and drill into the material, and replay verifies the
/// result.
fn start_face(
    feature: &Value,
    selection: Option<&Value>,
    ctx: &Context,
) -> Result<PlanarFace, String> {
    match entry_face(feature, selection, ctx) {
        Err(reason)
            if reason.contains(super::face_profile::NO_EDGE_GEOMETRY)
                || selection
                    .and_then(|value| value.pointer("/value/faces"))
                    .and_then(Value::as_array)
                    .is_some_and(|faces| faces.len() > 1) =>
        {
            let (point, normal) =
                super::faces::start_plane(ctx, feature, selection).map_err(|plane_reason| {
                    if reason.contains(super::face_profile::NO_EDGE_GEOMETRY) {
                        reason.clone()
                    } else {
                        plane_reason
                    }
                })?;
            let normal = unit(normal).ok_or(reason)?;
            let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
                .into_iter()
                .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
                .ok_or("its face has no plane")?;
            let u = unit(cross(helper, normal)).ok_or("its face has no plane")?;
            let v = cross(normal, u);
            Ok(PlanarFace {
                point,
                normal,
                u,
                v,
                corners: Vec::new(),
                edges: None,
                holes: Vec::new(),
                entry: None,
            })
        }
        other => other,
    }
}

/// An entry face whose existence replay proves.
fn replayed(entry: super::face_profile::EntryFace) -> PlanarFace {
    PlanarFace {
        point: entry.point,
        normal: entry.normal,
        u: [0.0; 3],
        v: [0.0; 3],
        corners: Vec::new(),
        edges: None,
        holes: Vec::new(),
        entry: Some(entry),
    }
}

fn earlier_face(
    feature: &Value,
    selection: Option<&Value>,
    ctx: &Context,
) -> Result<PlanarFace, String> {
    let selection = selection.ok_or("its face is not resolved")?;
    if selection.get("kind").and_then(Value::as_str) == Some("historical") {
        let value = selection.get("value").unwrap_or(&Value::Null);
        let (normal, corners) = super::face_profile::polygon(feature, value, ctx)?;
        let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
            .ok_or("its face has no plane")?;
        let u = unit(super::sketch::cross(helper, normal)).ok_or("its face has no plane")?;
        let v = super::sketch::cross(normal, u);
        let (mut planar, outward) = interior(
            feature,
            PlanarFace {
                point: [0.0; 3],
                normal,
                u,
                v,
                corners,
                edges: None,
                holes: Vec::new(),
                entry: None,
            },
            ctx,
        )?;
        // Only the cap proof knows which way the face looks.
        if dot(outward, normal).abs() < 1.0 - 1e-9 {
            return Err("its face is not proven to exist before the hole".to_owned());
        }
        planar.normal = outward;
        return Ok(planar);
    }
    let ids = match selection.get("kind").and_then(Value::as_str) {
        Some("faces") => selection.get("value"),
        Some("resolved") => selection.pointer("/value/faces"),
        _ => None,
    }
    .and_then(Value::as_array)
    .ok_or("its face has no resolved geometry")?;
    let [id] = ids.as_slice() else {
        return Err("a hole referring to several faces is not mapped yet".to_owned());
    };
    let face = id
        .as_str()
        .and_then(|id| ctx.row("faces", id))
        .ok_or("its face is missing")?;
    let geometry = face
        .get("surface")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("surfaces", id))
        .and_then(|row| row.pointer("/geometry/value"))
        .ok_or("its face's surface is missing")?;
    if geometry.get("kind").and_then(Value::as_str) != Some("plane") {
        return Err("a hole referring to a curved face is not mapped yet".to_owned());
    }
    let normal = v3(geometry.get("normal"))
        .and_then(unit)
        .ok_or("its face's normal is missing")?;
    let u = v3(geometry.get("u_axis"))
        .and_then(unit)
        .ok_or("its face's axes are missing")?;
    let v = [
        normal[1] * u[2] - normal[2] * u[1],
        normal[2] * u[0] - normal[0] * u[2],
        normal[0] * u[1] - normal[1] * u[0],
    ];
    let origin = v3(geometry.get("origin")).ok_or("its face's origin is missing")?;
    // Only the outer loop can be compared with an earlier extrusion cap. Inner
    // loops in the saved result may have been introduced by this very hole; the
    // proven earlier cap has the profile's own holes, reconstructed below.
    let boundary = face.get("loops").ok_or("its face's boundary is missing")?;
    let (edges, straight_corners) =
        if boundary.get("kind").and_then(Value::as_str) == Some("classified") {
            face_loop(boundary.get("outer"), ctx)?
        } else {
            let ids = boundary
                .get("loops")
                .and_then(Value::as_array)
                .filter(|ids| ids.len() <= 4096)
                .ok_or("its face's outer boundary is missing")?;
            let first = face_loop(ids.first(), ctx)?;
            if ids.len() == 1 {
                first
            } else {
                // The source does not say which loop is the outer one: it encloses the most area.
                let read = ids
                    .iter()
                    .map(|id| {
                        let read = face_loop(Some(id), ctx)?;
                        let area = super::face_profile::outline_area(&read.0, normal, u, v)?;
                        Ok((area, read))
                    })
                    .collect::<Result<Vec<_>, String>>();
                // A loop that cannot be measured leaves the first one, as the source lists it.
                read.ok()
                    .and_then(|read| read.into_iter().max_by(|(a, _), (b, _)| a.total_cmp(b)))
                    .map_or(first, |(_, read)| read)
            }
        };
    // Preserve the polygon path's chosen plane point and serialized placement.
    let corners = if straight_corners.len() == edges.len() {
        if straight_corners.len() < 3 {
            return Err("its face has no polygonal boundary".to_owned());
        }
        straight_corners
    } else {
        super::face_profile::circular_boundary_supported(ctx)?;
        super::face_profile::outline_points(&edges, normal, u, v)?
    };
    if corners
        .iter()
        .any(|p| dot(sub(*p, origin), normal).abs() > 1e-7)
    {
        return Err("its face's boundary is not on its plane".to_owned());
    }
    let (mut planar, _) = interior(
        feature,
        PlanarFace {
            point: [0.0; 3],
            normal,
            u,
            v,
            corners,
            edges: Some(edges),
            holes: Vec::new(),
            entry: None,
        },
        ctx,
    )?;
    // The underlying surface normal need not be the face's outward normal.
    if face.get("sense").and_then(Value::as_str) == Some("reversed") {
        planar.normal = planar.normal.map(|c| -c);
    }
    Ok(planar)
}

/// The edges of one loop of a face, and the start of each straight one along the loop.
fn face_loop(
    id: Option<&Value>,
    ctx: &Context,
) -> Result<(Vec<super::face_profile::Edge>, Vec<V3>), String> {
    let lp = id
        .ok_or("its face's outer boundary is missing")?
        .as_str()
        .and_then(|id| ctx.row("loops", id))
        .ok_or("its face's boundary is missing")?;
    let coedges = lp
        .pointer("/boundary/coedges")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 4096)
        .ok_or("its face's polygonal boundary is not resolved")?;
    let mut edges = Vec::new();
    let mut straight_corners = Vec::new();
    for id in coedges {
        let coedge = id
            .as_str()
            .and_then(|id| ctx.row("coedges", id))
            .ok_or("its face's boundary is missing")?;
        let row = coedge
            .get("edge")
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("edges", id))
            .ok_or("its face's edge is missing")?;
        let edge = super::face_profile::resolved_edge(row, ctx)?;
        if let super::face_profile::Edge::Line { start, end } = &edge {
            let reversed = coedge.get("sense").and_then(Value::as_str) == Some("reversed");
            straight_corners.push(if reversed { *end } else { *start });
        }
        edges.push(edge);
    }
    Ok((edges, straight_corners))
}

/// `planar` with a point inside its outline and outside its holes, and the way its cap faces
/// when it is the cap of the extrusion just before the hole.
fn interior(
    feature: &Value,
    mut planar: PlanarFace,
    ctx: &Context,
) -> Result<(PlanarFace, V3), String> {
    let (outward, holes) = earlier_cap_with_holes(feature, &planar, ctx)
        .ok_or("its face is not proven to exist before the hole")?;
    planar.holes = holes;
    let curved = planar
        .edges
        .as_deref()
        .filter(|edges| super::face_profile::is_curved(edges));
    let point = if let Some(edges) = curved {
        // Triangles of neighboring arc samples hug the rim; take a point clear of it.
        let all: Vec<_> = edges
            .iter()
            .chain(planar.holes.iter().flatten())
            .cloned()
            .collect();
        super::face_profile::outline_interior(&all, planar.normal)?
    } else if !planar.holes.is_empty() {
        let outer = planar.corners.iter();
        let mut all: Vec<_> = outer
            .clone()
            .zip(outer.cycle().skip(1))
            .map(|(&start, &end)| super::face_profile::Edge::Line { start, end })
            .collect();
        all.extend(planar.holes.iter().flatten().cloned());
        super::face_profile::outline_interior(&all, planar.normal)?
    } else {
        // As in faces.rs, choose the centroid of a nondegenerate corner triangle
        // inside the earlier cap's filled outline.
        let outer = &planar.corners;
        (0..outer.len())
            .find_map(|i| {
                let a = *outer.get((i + outer.len() - 1) % outer.len())?;
                let b = *outer.get(i)?;
                let c = *outer.get((i + 1) % outer.len())?;
                let centre = [
                    (a[0] + b[0] + c[0]) / 3.0,
                    (a[1] + b[1] + c[1]) / 3.0,
                    (a[2] + b[2] + c[2]) / 3.0,
                ];
                let ab = sub(b, a);
                let ac = sub(c, a);
                let area = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                (dot(area, area) > 1e-18 && planar.contains(centre)).then_some(centre)
            })
            .ok_or("its face has no resolved interior point")?
    };
    planar.point = point;
    Ok((planar, outward))
}

/// A deliberately narrow proof: one line/circular profile, extruded as a new body,
/// with no intervening solid operation. Matching the cap's ordered outer edges
/// rules out a blind bottom or shoulder introduced by this hole or a later cut.
fn earlier_cap(feature: &Value, face: &PlanarFace, ctx: &Context) -> Option<V3> {
    earlier_cap_with_holes(feature, face, ctx)
        .filter(|(_, holes)| holes.is_empty())
        .map(|(outward, _)| outward)
}

/// [`earlier_cap`] of a profile that may have holes of its own, with those holes on the cap.
fn earlier_cap_with_holes(
    feature: &Value,
    face: &PlanarFace,
    ctx: &Context,
) -> Option<(V3, Vec<Vec<super::face_profile::Edge>>)> {
    use super::face_profile::{same_outline, Edge};
    let previous = ctx
        .arena("features")
        .iter()
        .filter(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ctx.feature_names.contains_key(id))
                && super::operation_kind(row) != Some("sketch")
                // Proven holes only remove material from the same bounded body;
                // they cannot reverse the original extrusion's inward side.
                && !(super::operation_kind(row) == Some("hole")
                    && super::operation(row).get("prove_design_entry").and_then(Value::as_bool) == Some(true))
                && row.get("ordinal").and_then(Value::as_u64)
                    < feature.get("ordinal").and_then(Value::as_u64)
        })
        .max_by_key(|row| row.get("ordinal").and_then(Value::as_u64))?;
    let op = super::operation(previous);
    if super::operation_kind(previous) == Some("block") {
        return box_cap(op, face).map(|outward| (outward, Vec::new()));
    }
    if super::operation_kind(previous) != Some("extrude")
        || op.get("op").and_then(Value::as_str) != Some("new_body")
        || op.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
        || op
            .pointer("/extent/side/termination/kind")
            .and_then(Value::as_str)
            != Some("blind")
        || number(op.pointer("/extent/side/draft")).is_some_and(|a| a != 0.0)
        || op
            .get("start")
            .is_some_and(|s| s.get("kind").and_then(Value::as_str) != Some("profile_plane"))
    {
        return None;
    }
    if !matches!(
        op.get("profile")
            .map(super::profile::planar)
            .and_then(|profile| profile.get("kind"))
            .and_then(Value::as_str),
        Some("sketch" | "sketch_profiles" | "sketch_regions" | "sketch_entities")
    ) {
        return None;
    }
    let length = number(op.pointer("/extent/side/termination/length"))?;
    let Ok((sketch_id, selection)) = super::profile::profile(op.get("profile"), ctx) else {
        return None;
    };
    let region = stated_region(op);
    // A region that does not state its loops can prove the same cap only when the
    // mapper established that it takes the whole sketch. The single-loop and
    // complete-boundary checks below still reject subdivisions, holes, and faces
    // introduced later.
    if region.is_none()
        && op
            .get("profile")
            .map(super::profile::planar)
            .and_then(|profile| profile.get("kind"))
            .and_then(Value::as_str)
            == Some("sketch_regions")
        && selection.get("type").and_then(Value::as_str) != Some("all")
    {
        return None;
    }
    let sketch = ctx.sketches.get(&sketch_id)?;
    let profiles = ctx
        .row("sketches", &sketch_id)
        .and_then(|row| row.get("profiles"))
        .and_then(Value::as_array)?;
    // Whole-sketch design picks need not carry stored region boundaries. In that
    // case prove the cap from every non-construction profile curve; the checks
    // below still require a bijection onto the candidate face's straight edges.
    let inferred;
    let uses = match profiles.as_slice() {
        _ if region.is_some() => profiles.get(region.as_ref()?.0)?.as_array()?,
        [profile] => profile.as_array()?,
        [] if selection.get("type").and_then(Value::as_str) == Some("all")
            || op
                .get("profile")
                .map(super::profile::planar)
                .and_then(|p| p.get("kind"))
                .and_then(Value::as_str)
                == Some("sketch_entities") =>
        {
            inferred = super::profile::sketch_entities(ctx, &sketch_id)
                .into_iter()
                .filter(|entity| {
                    entity.get("construction").and_then(Value::as_bool) != Some(true)
                        && !matches!(
                            entity.pointer("/geometry/kind").and_then(Value::as_str),
                            Some("point" | "reference_line")
                        )
                })
                .map(|entity| serde_json::json!({"entity": entity.get("id")}))
                .collect::<Vec<_>>();
            &inferred
        }
        _ => return None,
    };
    if let Some(profile) = op
        .get("profile")
        .map(super::profile::planar)
        .filter(|p| p.get("kind").and_then(Value::as_str) == Some("sketch_entities"))
    {
        let ids = profile.pointer("/value/entities")?.as_array()?;
        if ids.len() != uses.len()
            || !uses
                .iter()
                .all(|entry| entry.get("entity").is_some_and(|id| ids.contains(id)))
        {
            return None;
        }
    }
    let outer = &face.corners;
    let count = face.edges.as_ref().map_or(outer.len(), Vec::len);
    if uses.len() != count || dot(face.normal, sketch.normal).abs() < 1.0 - 1e-9 {
        return None;
    }
    let unique: BTreeSet<_> = uses
        .iter()
        .filter_map(|entry| entry.get("entity").and_then(Value::as_str))
        .collect();
    if unique.len() != uses.len() {
        return None;
    }
    let holes = region
        .as_ref()
        .map_or(&[][..], |(_, holes)| holes.as_slice())
        .iter()
        .map(|index| {
            profiles
                .get(*index)?
                .as_array()
                .filter(|ring| !ring.is_empty())
        })
        .collect::<Option<Vec<_>>>()?;
    let direction = extrusion_sign(op, sketch.normal)?;
    let mut caps = [0.0, direction * length].into_iter().filter_map(|height| {
        let lift = |p: [f64; 2]| add(sketch.world(p), sketch.normal, height);
        let ring = |uses: &Vec<Value>| {
            uses.iter()
                .map(|entry| sketch_edge(entry.get("entity")?.as_str()?, sketch, lift, ctx))
                .collect::<Option<Vec<Edge>>>()
        };
        let boundary = ring(uses)?;
        let holes = holes
            .iter()
            .map(|uses| ring(uses))
            .collect::<Option<Vec<_>>>()?;
        let polygon: Vec<Edge>;
        let expected = if let Some(edges) = &face.edges {
            edges
        } else {
            polygon = outer
                .iter()
                .zip(outer.iter().cycle().skip(1))
                .map(|(&start, &end)| Edge::Line { start, end })
                .collect();
            &polygon
        };
        same_outline(expected, &boundary).then(|| {
            let along = if height == 0.0 { -direction } else { direction };
            (sketch.normal.map(|c| c * along), holes)
        })
    });
    let cap = caps.next()?;
    caps.next().is_none().then_some(cap)
}

/// The outer loop and the holes of an extrusion's one profile region, as positions in its
/// sketch's list of loops, when the profile states them all.
fn stated_region(op: &Value) -> Option<(usize, Vec<usize>)> {
    let profile = op.get("profile").map(super::profile::planar)?;
    if profile.get("kind").and_then(Value::as_str) != Some("sketch_regions") {
        return None;
    }
    let [region] = profile.pointer("/value/regions")?.as_array()?.as_slice() else {
        return None;
    };
    if region.get("kind").and_then(Value::as_str) != Some("loops") {
        return None;
    }
    let index = |value: &Value| usize::try_from(value.as_u64()?).ok();
    let holes = region.get("holes")?.as_array()?;
    Some((
        index(region.get("outer")?)?,
        holes.iter().map(index).collect::<Option<_>>()?,
    ))
}

/// One line, arc or circle of a sketch, placed in space by `lift`.
fn sketch_edge(
    id: &str,
    sketch: &Mapped,
    lift: impl Fn([f64; 2]) -> V3,
    ctx: &Context,
) -> Option<super::face_profile::Edge> {
    use super::face_profile::Edge;
    let curve = sketch.curve(id)?;
    if curve.kind == "line" {
        let point = |index: usize| sketch.points.get(index).map(|(_, p)| lift(*p));
        let (start, end) = (point(curve.start?)?, point(curve.end?)?);
        return Some(Edge::Line { start, end });
    }
    let geometry = ctx.row("sketch_entities", id)?.get("geometry")?;
    let c = super::sketch::p2(geometry.get("center"))?;
    let radius = number(geometry.get("radius"))?;
    let at = |angle: f64| lift([c[0] + radius * angle.cos(), c[1] + radius * angle.sin()]);
    match curve.kind {
        "circle" => Some(Edge::Circle {
            start: at(0.0),
            mid: at(std::f64::consts::PI),
            center: lift(c),
            radius,
            axis: sketch.normal,
        }),
        "arc" => {
            // The angles keep their signed sweep, so their mean is on the arc's own side.
            let a = number(geometry.get("start_angle"))?;
            let b = number(geometry.get("end_angle"))?;
            Some(Edge::Arc {
                start: at(a),
                mid: at((a + b) / 2.0),
                end: at(b),
                center: lift(c),
                radius,
                axis: sketch.normal.map(|n| n * (b - a).signum()),
            })
        }
        _ => None,
    }
}

/// Resolve the same perpendicular explicit directions the extrusion mapper accepts.
fn extrusion_sign(op: &Value, normal: V3) -> Option<f64> {
    match op.pointer("/direction/kind").and_then(Value::as_str) {
        None | Some("profile_normal") => Some(1.0),
        Some("reversed_profile_normal") => Some(-1.0),
        Some("explicit") => {
            let direction = v3(op.pointer("/direction/vector")).and_then(unit)?;
            let cosine = dot(direction, normal);
            (cosine.abs() >= 1.0 - 1e-9).then_some(cosine.signum())
        }
        _ => None,
    }
}

/// A box made as a new body: `face` must be one of its six faces, its four corners being four
/// corners of the box that share a side. Returns the way that side faces, out of the box.
fn box_cap(op: &Value, face: &PlanarFace) -> Option<V3> {
    if op.get("op").and_then(Value::as_str) != Some("new_body") {
        return None;
    }
    let (low, extent) = super::primitive::box_bounds(op).ok()?;
    let high = [low[0] + extent[0], low[1] + extent[1], low[2] + extent[2]];
    let near = |a: f64, b: f64| (a - b).abs() < 1e-7;
    if face.corners.len() != 4 {
        return None;
    }
    (0..3).find_map(|axis| {
        let at = |corner: &V3| corner.get(axis).copied();
        let first = at(face.corners.first()?)?;
        let side = [(low.get(axis)?, -1.0), (high.get(axis)?, 1.0)]
            .into_iter()
            .find(|(bound, _)| near(first, **bound))?
            .1;
        let bound = if side < 0.0 { low } else { high };
        let bound = *bound.get(axis)?;
        if !face
            .corners
            .iter()
            .all(|c| at(c).is_some_and(|v| near(v, bound)))
        {
            return None;
        }
        // The four corners are the four distinct corners of that side.
        let (u, v) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let mut seen = [false; 4];
        for corner in &face.corners {
            let pick = |i: usize, lo: &V3, hi: &V3| {
                let value = *corner.get(i)?;
                if near(value, *lo.get(i)?) {
                    Some(0)
                } else if near(value, *hi.get(i)?) {
                    Some(1)
                } else {
                    None
                }
            };
            let slot = pick(u, &low, &high)? * 2 + pick(v, &low, &high)?;
            let cell = seen.get_mut(slot)?;
            if *cell {
                return None;
            }
            *cell = true;
        }
        let mut outward = [0.0; 3];
        *outward.get_mut(axis)? = side;
        Some(outward)
    })
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, direction: V3, distance: f64) -> V3 {
    [
        a[0] + direction[0] * distance,
        a[1] + direction[1] * distance,
        a[2] + direction[2] * distance,
    ]
}

fn inside(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let (Some(a), Some(b)) = (polygon.get(i), polygon.get((i + n - 1) % n)) else {
            continue;
        };
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

/// The sketch points holes are drilled at, with their positions in the sketch: the centers of
/// its circles and arcs, and its points, as far as `filter` takes each, in the sketch's order.
fn locations(
    sketch: &Mapped,
    filter: Option<&Value>,
    selected: Option<&BTreeSet<&str>>,
) -> Result<Vec<(String, [f64; 2])>, String> {
    let filter = filter.and_then(Value::as_str).unwrap_or("all");
    let (points, circles, arcs) = match filter {
        "points" => (true, false, false),
        "circles" => (false, true, false),
        "points_and_circles" => (true, true, false),
        "arcs" => (false, false, true),
        "points_and_arcs" => (true, false, true),
        "circles_and_arcs" => (false, true, true),
        "all" => (true, true, true),
        other => return Err(format!("holes at a sketch's {other} are not mapped yet")),
    };
    let mut indices: Vec<usize> = sketch
        .shapes
        .iter()
        .filter(|(id, _)| selected.is_none_or(|ids| ids.contains(id.as_str())))
        .filter_map(|(_, shape)| match shape {
            Shape::Point(index) if points => Some(*index),
            Shape::Curve(curve)
                if (circles && curve.kind == "circle") || (arcs && curve.kind == "arc") =>
            {
                curve.center
            }
            _ => None,
        })
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
        .into_iter()
        .map(|index| {
            sketch
                .points
                .get(index)
                .cloned()
                .ok_or_else(|| "its sketch's points are malformed".to_owned())
        })
        .collect()
}

/// Prove a rectangular cap from the earlier extrusion's complete actual boundary.
fn design_entry(feature: &Value, sketch: &Mapped, ctx: &Context) -> Option<PlanarFace> {
    let previous = ctx.arena("features").iter().find(|row| {
        super::operation_kind(row) == Some("extrude")
            && row.get("ordinal").and_then(Value::as_u64)
                < feature.get("ordinal").and_then(Value::as_u64)
    })?;
    let (id, _) = super::profile::profile(super::operation(previous).get("profile"), ctx).ok()?;
    let base = ctx.sketches.get(&id)?;
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for entity in super::profile::sketch_entities(ctx, &id) {
        if entity.get("construction").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let entity_id = entity.get("id")?.as_str()?;
        // Isolated sketch points locate geometry but do not bound an extrusion.
        if matches!(base.shapes.get(entity_id), Some(Shape::Point(_))) {
            continue;
        }
        let curve = base.curve(entity_id)?;
        if curve.kind != "line" {
            return None;
        }
        for index in [curve.start?, curve.end?] {
            let delta = sub(base.world(base.points.get(index)?.1), sketch.origin);
            let uv = [dot(delta, sketch.x_dir), dot(delta, sketch.y_dir)];
            for axis in 0..2 {
                let value = *uv.get(axis)?;
                let lo = low.get(axis)?.min(value);
                let hi = high.get(axis)?.max(value);
                *low.get_mut(axis)? = lo;
                *high.get_mut(axis)? = hi;
            }
        }
    }
    let [u0, v0] = low;
    let [u1, v1] = high;
    if ![u0, v0, u1, v1].iter().all(|v| v.is_finite()) || u1 <= u0 || v1 <= v0 {
        return None;
    }
    let corners = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]]
        .map(|[u, v]| add(add(sketch.origin, sketch.x_dir, u), sketch.y_dir, v))
        .to_vec();
    let mut face = PlanarFace {
        point: sketch.origin,
        normal: sketch.normal,
        u: sketch.x_dir,
        v: sketch.y_dir,
        corners,
        edges: None,
        holes: Vec::new(),
        entry: None,
    };
    face.normal = earlier_cap(feature, &face, ctx)?;
    Some(face)
}

/// Whether an active feature after `feature` can change the body.
fn shape_changes_after(feature: &Value, ctx: &Context) -> bool {
    let ordinal = |row: &Value| row.get("ordinal").and_then(Value::as_u64);
    let Some(at) = ordinal(feature) else {
        return true;
    };
    ctx.arena("features").iter().any(|row| {
        ordinal(row).is_some_and(|n| n > at)
            && row.get("suppressed").and_then(Value::as_bool) != Some(true)
            && !super::operation_kind(row).is_some_and(|kind| {
                matches!(kind, "sketch" | "spatial_sketch") || kind.starts_with("datum")
            })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::sketch::Curve;
    use super::*;

    #[test]
    fn saved_cylinder_requires_an_earlier_matching_builder() {
        let mut model = json!({
            "features": [{"id":"base", "ordinal":0, "definition":{"kind":"operation", "value":{"kind":"primitive", "value":{
                "solid":{"kind":"cylinder", "radius":4.0, "height":12.0, "angle":std::f64::consts::TAU},
                "placement":[[1,0,0,0],[0,1,0,0],[0,0,1,0]], "op":"new_body"}}}}],
            "faces":[{"id":"wall", "surface":"carrier", "sense":"forward"}],
            "surfaces":[{"id":"carrier", "geometry":{"kind":"solved", "value":{
                "kind":"cylinder", "origin":{"x":0,"y":0,"z":0},
                "axis":{"x":0,"y":0,"z":1}, "radius":4.0}}}]
        });
        let feature = json!({"id":"hole", "ordinal":1});
        let selection = json!({"kind":"faces", "value":["wall"]});
        let mut ctx = Context::testing(&model);
        // This is the precise stop from the saved-result selection path.
        assert_eq!(
            earlier_face(&feature, Some(&selection), &ctx)
                .err()
                .unwrap(),
            "a hole referring to a curved face is not mapped yet"
        );
        assert!(saved_round(&feature, &selection, &ctx).is_none());
        assert_eq!(
            saved_round_checked(&feature, &selection, &ctx).err(),
            Some("preceding_solid_mapped")
        );
        ctx.feature_names.insert("base".into(), "Cylinder".into());
        let definition = hole(json!({"profile":null, "face":selection,
            "placements":[{"kind":"directed", "position":{"x":4,"y":0,"z":6},
                "direction":{"x":-1,"y":0,"z":0}}]}));
        let (position, direction, _) = placement(&feature, &definition, &mut ctx).unwrap();
        assert_eq!(position, [4.0, 0.0, 6.0]);
        assert_eq!(direction, [-1.0, 0.0, 0.0]);
        // A directed saved-face placement also retains main's oblique drilling support.
        let mut oblique = definition.clone();
        oblique["placements"][0]["direction"]["z"] = json!(1);
        let (position, direction, _) = placement(&feature, &oblique, &mut ctx).unwrap();
        assert_eq!(position, [4.0, 0.0, 6.0]);
        let diagonal = 1.0 / 2.0_f64.sqrt();
        assert_eq!(direction, [-diagonal, 0.0, diagonal]);
        let mut unsigned = definition.clone();
        unsigned["placements"] = json!([{"kind":"axis", "origin":{"x":9,"y":0,"z":6},
            "axis":{"x":1,"y":0,"z":0}}]);
        let (position, direction, _) = placement(&feature, &unsigned, &mut ctx).unwrap();
        assert_eq!(position, [4.0, 0.0, 6.0]);
        assert_eq!(direction, [-1.0, 0.0, 0.0]);
        let mut outside = definition.clone();
        outside["placements"][0]["position"]["z"] = json!(13);
        assert!(placement(&feature, &outside, &mut ctx).is_err());
        outside = definition.clone();
        outside["placements"][0]["direction"]["x"] = json!(1);
        assert!(placement(&feature, &outside, &mut ctx).is_err());
        drop(ctx);
        model["features"][0]["definition"]["value"]["value"]["solid"]["radius"] = json!(5);
        let mut ctx = Context::testing(&model);
        ctx.feature_names.insert("base".into(), "Cylinder".into());
        assert!(saved_round(&feature, &selection, &ctx).is_none());
    }

    #[test]
    fn a_radial_hole_starts_on_a_stated_round_wall_without_a_seam() {
        let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let rim = |name: &str, z: f64| {
            json!({"edge": name, "faces": ["wall"], "start": xyz(4.0, 0.0, z),
                "interior": xyz(-4.0, 0.0, z), "end": xyz(4.0, 0.0, z),
                "tangent": xyz(0.0, 1.0, 0.0)})
        };
        let model = json!({"feature_input_topologies": [{"id": "before", "input_of": "hole",
            "faces": ["wall"], "edge_geometry": [rim("low", 0.0), rim("high", 12.0)],
            "face_geometry": [{"face": "wall", "reversed": false, "surface": {
                "kind": "cylinder", "origin": xyz(0.0, 0.0, 0.0), "axis": xyz(0.0, 0.0, 1.0),
                "ref_direction": xyz(1.0, 0.0, 0.0), "radius": 4.0}}]}]});
        let feature = json!({"id": "hole", "ordinal": 1});
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_60_0;
        let mut drilled = |position: Value, direction: Value| {
            let definition = hole(json!({"profile": null,
                "face": {"kind": "historical", "value": {"state": "before", "faces": ["wall"]}},
                "placements": [{"kind": "directed", "position": position,
                    "direction": direction}]}));
            placement(&feature, &definition, &mut ctx)
        };
        let (position, direction, _) = drilled(xyz(0.0, -4.0, 5.0), xyz(0.0, 1.0, 0.0)).unwrap();
        assert_eq!(position, [0.0, -4.0, 5.0]);
        assert_eq!(direction, [0.0, 1.0, 0.0]);
        // Past the rim, and away from the axis, is not into this wall.
        assert!(drilled(xyz(0.0, -4.0, 13.0), xyz(0.0, 1.0, 0.0)).is_err());
        assert!(drilled(xyz(0.0, -4.0, 5.0), xyz(0.0, -1.0, 0.0)).is_err());
    }

    #[test]
    fn saved_circular_extrusion_proves_entries_without_using_final_trims() {
        let mut model = json!({
            "features": [{"id":"base", "ordinal":0, "definition":{"kind":"operation", "value":{"kind":"extrude", "value":{
                "op":"new_body", "profile":{"kind":"sketch", "value":"s"},
                "extent":{"kind":"one_sided", "side":{"termination":{"kind":"blind", "length":12.0}, "draft":0.0}}
            }}}}],
            "sketches":[{"id":"s", "profiles":[[{"entity":"circle"}]]}],
            "sketch_entities":[{"id":"circle", "sketch":"s", "geometry":{"kind":"circle", "radius":4.0}}],
            "faces":[{"id":"wall", "surface":"carrier", "sense":"forward"}],
            "surfaces":[{"id":"carrier", "geometry":{"kind":"solved", "value":{
                "kind":"cylinder", "origin":{"x":3,"y":4,"z":0},
                "axis":{"x":0,"y":0,"z":-1}, "radius":4.0}}}]
        });
        let feature = json!({"id":"hole", "ordinal":2});
        let definition = hole(
            json!({"profile":null, "face":{"kind":"resolved", "value":{"faces":["wall"]}},
            "placements":[{"kind":"directed", "position":{"x":7,"y":4,"z":16},
                "direction":{"x":-1,"y":0,"z":0}}]}),
        );
        {
            let mut ctx = Context::testing(&model);
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            let (position, direction, _) = placement(&feature, &definition, &mut ctx).unwrap();
            assert_eq!(position, [7.0, 4.0, 16.0]);
            assert_eq!(direction, [-1.0, 0.0, 0.0]);
            let mut outside = definition.clone();
            outside["placements"][0]["position"]["z"] = json!(23);
            assert!(placement(&feature, &outside, &mut ctx).is_err());
        }
        for (path, value) in [
            (
                "/features/0/definition/value/value/extent/side/draft",
                json!(0.1),
            ),
            ("/sketch_entities/0/geometry/radius", json!(5)),
            ("/faces/0/sense", json!("reversed")),
            (
                "/sketches/0/profiles",
                json!([[{"entity":"circle"}], [{"entity":"other"}]]),
            ),
        ] {
            let mut changed = model.clone();
            *changed.pointer_mut(path).unwrap() = value;
            let mut ctx = Context::testing(&changed);
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            assert!(
                placement(&feature, &definition, &mut ctx).is_err(),
                "{path}"
            );
        }
        // A region pick of the whole circle is the same filled wall.
        let mut picked = model.clone();
        picked["features"][0]["definition"]["value"]["value"]["profile"] =
            json!({"kind":"sketch_profiles", "value":{"sketch":"s", "profiles":[0]}});
        picked["sketch_entities"][0]["geometry"]["center"] = json!({"u":3, "v":4});
        {
            let mut ctx = Context::testing(&picked);
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            assert!(saved_round_checked(&feature, &definition["face"], &ctx).is_ok());
        }
        // A sheet or a thin wall is not the filled circle this proof describes.
        let mut sheet = model.clone();
        sheet["features"][0]["definition"]["value"]["value"]["solid"] = json!(false);
        {
            let mut ctx = Context::testing(&sheet);
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            assert_eq!(
                saved_round_checked(&feature, &definition["face"], &ctx).err(),
                Some("extrusion_form")
            );
        }
        {
            let design = json!({"features":[{"id":"base",
                "definition":{"operation":{"value":{"output":{"body":{"kind":"thin"}}}}}}]});
            let mut ctx = Context::testing(&model);
            ctx.design = &design;
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            assert_eq!(
                saved_round_checked(&feature, &definition["face"], &ctx).err(),
                Some("extrusion_thin_wall")
            );
        }
        // Reference geometry and suppressed rows make no body between wall and hole.
        let mut inert = model.clone();
        let rows = inert["features"].as_array_mut().unwrap();
        rows.push(json!({"id":"plane", "ordinal":1,
            "definition":{"kind":"operation", "value":{"kind":"datum_plane", "value":{}}}}));
        rows.push(json!({"id":"off", "ordinal":1, "suppressed":true,
            "definition":{"kind":"operation", "value":{"kind":"hole", "value":{}}}}));
        {
            let mut ctx = Context::testing(&inert);
            ctx.sketches.insert("s".into(), sketch());
            ctx.feature_names.insert("base".into(), "Extrude".into());
            assert!(saved_round_checked(&feature, &definition["face"], &ctx).is_ok());
        }
        // An unmapped operation cannot be silently skipped when proving chronology.
        model["features"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"cut", "ordinal":1,
            "definition":{"kind":"operation", "value":{"kind":"hole", "value":{}}}}));
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".into(), sketch());
        ctx.feature_names.insert("base".into(), "Extrude".into());
        assert!(placement(&feature, &definition, &mut ctx).is_err());
        assert_eq!(
            saved_round_checked(&feature, &definition["face"], &ctx).err(),
            Some("preceding_solid_mapped")
        );
    }

    /// A sketch 10 mm up on XY with a circle about (3, 4) and a lone point at (-1, 0).
    fn sketch() -> Mapped {
        let mut shapes = BTreeMap::new();
        shapes.insert(
            "circle".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 0,
                id: "c1".to_owned(),
                kind: "circle",
                start: None,
                end: None,
                center: Some(1),
            }),
        );
        shapes.insert("point".to_owned(), Shape::Point(2));
        Mapped {
            feature: 7,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 10.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: vec![
                ("origin".to_owned(), [0.0, 0.0]),
                ("p1".to_owned(), [3.0, 4.0]),
                ("p2".to_owned(), [-1.0, 0.0]),
            ],
            shapes,
        }
    }

    fn hole(extra: Value) -> Value {
        let mut hole = json!({"kind": "hole", "value": {"profile": {"kind": "sketch", "value": "s"}, "profile_filter": "circles", "direction": {"x": 0.0, "y": 0.0, "z": -1.0}, "shape": {"construction": {"kind": "form", "value": {"kind": {"kind": "simple"}}}, "diameter": 5.0}, "extent": {"kind": "through_all"}}});
        let mut hole = hole["value"].take();
        if let (Some(fields), Some(more)) = (hole.as_object_mut(), extra.as_object()) {
            fields.extend(more.clone());
        }
        hole
    }

    fn mapped(definition: &Value) -> Result<Value, String> {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), sketch());
        map(
            &json!({"name": "Hole"}),
            definition,
            &mut ctx,
            &mut Report::default(),
        )
    }

    /// A new body extruded 10 mm (or `length`) from the whole sketch `s`.
    fn extruded(length: f64, profiles: &Value, entities: &Value) -> Value {
        json!({"features": [{"id": "base", "ordinal": 0, "definition": {"kind": "operation",
            "value": {"kind": "extrude", "value": {"op": "new_body",
                "profile": {"kind": "sketch", "value": "s"},
                "extent": {"kind": "one_sided", "side": {"termination": {
                    "kind": "blind", "length": length}}}}}}}],
            "sketches": [{"id": "s", "profiles": profiles}], "sketch_entities": entities})
    }

    fn flat_face(edges: Vec<super::super::face_profile::Edge>, corners: Vec<V3>) -> PlanarFace {
        PlanarFace {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
            corners,
            edges: Some(edges),
            holes: Vec::new(),
            entry: None,
        }
    }

    #[test]
    fn rounded_rectangle_face_matches_the_extruded_arc_profile() {
        use super::super::face_profile::{outline_points, Edge};
        use super::super::sketch::Curve;
        use std::f64::consts::FRAC_PI_2;
        let mut entities = Vec::new();
        let mut uses = Vec::new();
        let mut boundary = Vec::new();
        let mut mapped = sketch();
        mapped.origin = [0.0; 3];
        mapped.points.clear();
        mapped.shapes.clear();
        for index in 0..8 {
            let angle = f64::from(index / 2) * FRAC_PI_2;
            let (sin, cos) = angle.sin_cos();
            let rotate = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos];
            let world = |p: [f64; 2]| [p[0], p[1], 10.0];
            let arc = index % 2 == 1;
            let (start, end) = if arc {
                (rotate(2.0, 1.0), rotate(1.0, 2.0))
            } else {
                (rotate(2.0, -1.0), rotate(2.0, 1.0))
            };
            let center = rotate(1.0, 1.0);
            let id = format!("edge{index}");
            let first = mapped.points.len();
            for (n, p) in [start, end, center].into_iter().enumerate() {
                mapped.points.push((format!("p{}", first + n), p));
            }
            let geometry = if arc {
                json!({"kind": "arc", "center": {"u": center[0], "v": center[1]},
                    "radius": 1.0, "start_angle": angle, "end_angle": angle + FRAC_PI_2})
            } else {
                json!({"kind": "line"})
            };
            entities.push(json!({"id": id, "sketch": "s", "geometry": geometry}));
            uses.push(json!({"entity": id}));
            let curve = Curve {
                pieces: Vec::new(),
                index: entities.len() - 1,
                id: format!("c{index}"),
                kind: if arc { "arc" } else { "line" },
                start: Some(first),
                end: Some(first + 1),
                center: arc.then_some(first + 2),
            };
            mapped.shapes.insert(id, Shape::Curve(curve));
            let (start, end) = (world(start), world(end));
            let middle = 1.0 + 0.5_f64.sqrt();
            boundary.push(if arc {
                Edge::Arc {
                    start,
                    mid: world(rotate(middle, middle)),
                    end,
                    center: world(center),
                    radius: 1.0,
                    axis: [0.0, 0.0, 1.0],
                }
            } else {
                Edge::Line { start, end }
            });
        }
        let model = extruded(10.0, &json!([uses]), &json!(entities));
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), mapped);
        ctx.feature_names
            .insert("base".to_owned(), "Base".to_owned());
        let (normal, u, v) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let corners = outline_points(&boundary, normal, u, v).unwrap();
        let face = flat_face(boundary, corners);
        let (face, outward) = interior(&json!({"ordinal": 1}), face, &ctx).unwrap();
        assert_eq!(outward, normal);
        assert!(face.contains([0.0, 0.0, 10.0]));
    }

    #[test]
    fn circular_caps_match_uniquely_without_corners() {
        use super::super::face_profile::Edge;
        use super::super::sketch::Curve;
        let rim = json!([{"id": "rim", "sketch": "s", "geometry": {"kind": "circle",
            "center": {"u": 0.0, "v": 0.0}, "radius": 5.0}}]);
        let once = json!([[{"entity": "rim"}]]);
        let twice = json!([[{"entity": "rim"}], [{"entity": "rim"}]]);
        // With no length both ends are the same face, so neither one is proven.
        for (length, profiles, proven) in [
            (0.0, &once, false),
            (10.0, &once, true),
            (10.0, &twice, false),
        ] {
            let model = extruded(length, profiles, &rim);
            let mut ctx = Context::testing(&model);
            ctx.feature_names
                .insert("base".to_owned(), "Base".to_owned());
            let mut mapped = sketch();
            mapped.origin = [0.0; 3];
            mapped.shapes.clear();
            let curve = Curve {
                pieces: Vec::new(),
                index: 0,
                id: "c0".to_owned(),
                kind: "circle",
                start: None,
                end: None,
                center: None,
            };
            mapped.shapes.insert("rim".to_owned(), Shape::Curve(curve));
            ctx.sketches.insert("s".to_owned(), mapped);
            let circle = Edge::Circle {
                start: [5.0, 0.0, length],
                mid: [-5.0, 0.0, length],
                center: [0.0, 0.0, length],
                radius: 5.0,
                axis: [0.0, 0.0, 1.0],
            };
            let face = flat_face(vec![circle], Vec::new());
            let cap = earlier_cap(&json!({"ordinal": 1}), &face, &ctx);
            assert_eq!(cap.is_some(), proven, "{length} {profiles}");
        }
    }

    #[test]
    fn a_cap_keeps_the_holes_its_profile_states() {
        use super::super::face_profile::{outline_area, Edge};
        use super::super::sketch::Curve;
        let circle = |id: &str, radius: f64| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "circle",
                "center": {"u": 0.0, "v": 0.0}, "radius": radius}})
        };
        let entities = json!([circle("rim", 5.0), circle("bore", 2.0)]);
        let loops = json!([[{"entity": "rim"}], [{"entity": "bore"}]]);
        let at = |radius: f64| Edge::Circle {
            start: [radius, 0.0, 10.0],
            mid: [-radius, 0.0, 10.0],
            center: [0.0, 0.0, 10.0],
            radius,
            axis: [0.0, 0.0, 1.0],
        };
        // The region states both loops, or an outer one the face does not have.
        for (outer, hole, proven) in [(0, 1, true), (1, 0, false)] {
            let mut model = extruded(10.0, &loops, &entities);
            *model
                .pointer_mut("/features/0/definition/value/value/profile")
                .unwrap() = json!({"kind": "sketch_regions", "value": {"sketch": "s",
                "regions": [{"kind": "loops", "outer": outer, "holes": [hole]}]}});
            let mut ctx = Context::testing(&model);
            ctx.feature_names
                .insert("base".to_owned(), "Base".to_owned());
            let mut mapped = sketch();
            mapped.origin = [0.0; 3];
            mapped.shapes.clear();
            for (index, id) in ["rim", "bore"].into_iter().enumerate() {
                let curve = Curve {
                    pieces: Vec::new(),
                    index,
                    id: format!("c{index}"),
                    kind: "circle",
                    start: None,
                    end: None,
                    center: None,
                };
                mapped.shapes.insert(id.to_owned(), Shape::Curve(curve));
            }
            ctx.sketches.insert("s".to_owned(), mapped);
            let feature = json!({"ordinal": 1});
            let found = interior(&feature, flat_face(vec![at(5.0)], Vec::new()), &ctx);
            assert_eq!(found.is_ok(), proven);
            if let Ok((mut face, outward)) = found {
                assert_eq!(outward, [0.0, 0.0, 1.0]);
                let from_axis = face.point[0].hypot(face.point[1]);
                assert!(from_axis > 2.0 && from_axis < 5.0, "{:?}", face.point);
                let edges = face.edges.clone().unwrap();
                face.corners =
                    super::super::face_profile::outline_points(&edges, face.normal, face.u, face.v)
                        .unwrap();
                assert!(face.contains([3.5, 0.0, 10.0]));
                assert!(!face.contains([1.0, 0.0, 10.0]));
            }
        }
        let area = |radius| {
            outline_area(
                &[at(radius)],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            )
        };
        assert!(area(5.0).unwrap() > area(2.0).unwrap());
    }

    fn mapped_for(version: &str, definition: &Value) -> Result<Value, String> {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.target_version = version.parse().unwrap();
        ctx.sketches.insert("s".to_owned(), sketch());
        ctx.named_bodies = vec![
            ("first".to_owned(), "First".to_owned()),
            ("second".to_owned(), "Second".to_owned()),
        ];
        map(
            &json!({"name": "Hole"}),
            definition,
            &mut ctx,
            &mut Report::default(),
        )
    }

    #[test]
    fn a_null_hole_target_list_is_an_omitted_one() {
        for version in ["0.43.0", "0.60.0"] {
            let omitted = mapped_for(version, &hole(json!({}))).unwrap();
            let null = mapped_for(version, &hole(json!({"targets": null}))).unwrap();
            assert_eq!(null, omitted, "{version}");
        }
    }

    #[test]
    fn an_explicit_hole_target_list_names_only_its_bodies() {
        let definition = hole(json!({"targets": {"kind": "bodies", "value": ["second"]}}));
        let row = mapped_for("0.69.0", &definition).unwrap();
        assert_eq!(row["participants"], json!(["Second"]));
        assert!(row.get("targets").is_none());
    }

    #[test]
    fn explicit_extrusion_directions_prove_only_perpendicular_caps() {
        for (vector, expected) in [
            ([0.0, 0.0, 2.0], Some(1.0)),
            ([0.0, 0.0, -2.0], Some(-1.0)),
            ([1.0, 0.0, 1.0], None),
            ([0.0, 0.0, 0.0], None),
        ] {
            let [x, y, z] = vector;
            assert_eq!(
                extrusion_sign(
                    &json!({"direction":{"kind":"explicit",
                "vector":{"x":x,"y":y,"z":z}}}),
                    [0.0, 0.0, 1.0]
                ),
                expected
            );
        }
    }

    #[test]
    fn whole_sketch_caps_need_no_stored_regions_but_need_every_edge() {
        for (duplicate, selected) in [(false, false), (true, false), (false, true), (true, true)] {
            let ids = ["a", "b", "c", "d"];
            let mut entities: Vec<_> = ids
                .iter()
                .map(|id| {
                    json!({
                        "id": id, "sketch": "s", "construction": false,
                        "geometry": {"kind": "line"}
                    })
                })
                .collect();
            // Some sources keep a line's end points as rows of their own, with no curve.
            for id in ["a-start", "a-end"] {
                entities.push(json!({
                    "id": id, "sketch": "s", "construction": false,
                    "geometry": {"kind": "point"}
                }));
            }
            let mut model = json!({
                "features": [{"id":"base", "ordinal":0, "definition":{
                    "kind":"operation", "value":{"kind":"extrude", "value":{
                        "profile":{"kind":"sketch", "value":"s"}, "op":"new_body",
                        "extent":{"kind":"one_sided", "side":{"termination":{"kind":"blind", "length":10.0}}}
                    }}
                }}],
                "sketches":[{"id":"s", "profiles":[]}],
                "sketch_entities": entities
            });
            if selected {
                model["features"][0]["definition"]["value"]["value"]["profile"] =
                    json!({"kind":"sketch_entities","value":{"sketch":"s","entities":ids}});
            }
            let mut ctx = Context::testing(&model);
            ctx.feature_names
                .insert("base".to_owned(), "Base".to_owned());
            let mut mapped = sketch();
            mapped.origin = [0.0; 3];
            mapped.points = vec![
                ("p0".to_owned(), [0.0, 0.0]),
                ("p1".to_owned(), [10.0, 0.0]),
                ("p2".to_owned(), [10.0, 10.0]),
                ("p3".to_owned(), [0.0, 10.0]),
            ];
            mapped.shapes.clear();
            mapped.shapes.insert("a-start".to_owned(), Shape::Point(0));
            mapped.shapes.insert("a-end".to_owned(), Shape::Point(1));
            for (i, id) in ids.iter().enumerate() {
                let start = if duplicate && i == 3 { 0 } else { i };
                mapped.shapes.insert(
                    (*id).to_owned(),
                    Shape::Curve(Curve {
                        pieces: Vec::new(),
                        index: i,
                        id: format!("c{i}"),
                        kind: "line",
                        start: Some(start),
                        end: Some((start + 1) % 4),
                        center: None,
                    }),
                );
            }
            ctx.sketches.insert("s".to_owned(), mapped);
            let face = PlanarFace {
                point: [0.0, 0.0, 10.0],
                normal: [0.0, 0.0, 1.0],
                u: [1.0, 0.0, 0.0],
                v: [0.0, 1.0, 0.0],
                entry: None,
                edges: None,
                holes: Vec::new(),
                corners: vec![
                    [0.0, 0.0, 10.0],
                    [10.0, 0.0, 10.0],
                    [10.0, 10.0, 10.0],
                    [0.0, 10.0, 10.0],
                ],
            };
            let feature = json!({"ordinal":1});
            let entry = design_entry(&feature, &sketch(), &ctx);
            assert_eq!(entry.is_some(), !duplicate);
            if let Some(entry) = entry {
                assert!(entry.contains([5.0, 5.0, 10.0]));
                assert!(!entry.contains([12.0, 5.0, 10.0]));
            }
            let mut inside = sketch();
            inside.origin[2] = 5.0;
            assert!(design_entry(&feature, &inside, &ctx).is_none());
            assert_eq!(
                earlier_cap(&json!({"ordinal":1}), &face, &ctx),
                if duplicate {
                    None
                } else {
                    Some([0.0, 0.0, 1.0])
                }
            );
        }
    }

    fn on_datum(extra: Value, target: &str) -> (Result<Value, String>, usize) {
        on_datum_over(&json!({}), extra, target)
    }

    fn on_datum_over(model: &Value, extra: Value, target: &str) -> (Result<Value, String>, usize) {
        let mut ctx = Context::testing(model);
        ctx.feature_names
            .insert("box".to_owned(), "Box1".to_owned());
        ctx.target_version = target.parse().unwrap();
        ctx.planes.insert(
            "plane".to_owned(),
            super::super::datum::Frame {
                origin: [0.0, 0.0, 13.0],
                normal: [0.0, 0.0, 1.0],
                x: [1.0, 0.0, 0.0],
            },
        );
        let mut definition = hole(json!({
            "start": {"kind": "datum", "feature": "plane", "part": null},
            "placements": [{"kind": "directed", "position": {"x": 3.0, "y": 4.0, "z": 10.0},
                "direction": {"x": 0.0, "y": 0.0, "z": -1.0}}],
            "extent": {"kind": "blind", "length": 6.0},
        }));
        for (key, value) in extra.as_object().unwrap() {
            definition[key] = value.clone();
        }
        let mapped = map(
            &json!({"name": "Hole", "ordinal": 1}),
            &definition,
            &mut ctx,
            &mut Report::default(),
        );
        (mapped, ctx.blends.len())
    }

    #[test]
    fn a_pointed_hole_from_a_datum_ends_at_its_shoulder() {
        let angle = std::f64::consts::FRAC_PI_2;
        for (to_tip, end) in [(false, 7.0), (true, 9.5)] {
            let bottom = json!({"bottom": {"kind": "angled", "included_angle": angle,
                "depth_to_tip": to_tip}});
            let (mapped, _) = on_datum(bottom.clone(), "0.69.0");
            let mapped = mapped.unwrap();
            assert_eq!(mapped["hole"]["type"], "drilled");
            assert!(mapped.get("depth").is_none(), "{mapped}");
            let z = mapped["to"][2].as_f64().unwrap();
            assert!((z - end).abs() < 1e-9, "{mapped}");
            assert!(on_datum(bottom, "0.68.0")
                .0
                .unwrap_err()
                .contains("needs SolidCraft 0.69 or newer"));
        }
    }

    /// A 10 mm box at the origin whose top face, `entry`, is stored with its boundary.
    fn box_with_top_face() -> Value {
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let row = |kind: &str, n: usize| format!("{kind}{n}");
        let each = |build: &dyn Fn(usize) -> Value| (0..4).map(build).collect::<Vec<_>>();
        json!({
            "features": [{"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                "kind": "block", "value": {"op": "new_body", "dimensions": [10.0, 10.0, 10.0],
                    "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                  [0.0, 0.0, 1.0, 0.0]]}}}}],
            "faces": [{"id": "entry", "surface": "top", "sense": "forward",
                "loops": {"loops": ["rim"]}}],
            "surfaces": [{"id": "top", "geometry": {"kind": "solved", "value": {"kind": "plane",
                "origin": {"x": 0.0, "y": 0.0, "z": 10.0},
                "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}}}],
            "loops": [{"id": "rim", "boundary": {"coedges": each(&|n| json!(row("coedge", n)))}}],
            "coedges": each(&|n| json!({"id": row("coedge", n), "edge": row("edge", n),
                "sense": "forward"})),
            "edges": each(&|n| json!({"id": row("edge", n), "carrier": {"curve": "straight"},
                "ends": {"start": row("vertex", n), "end": row("vertex", (n + 1) % 4)}})),
            "curves": [{"id": "straight", "geometry": {"kind": "solved",
                "value": {"kind": "line"}}}],
            "vertices": each(&|n| json!({"id": row("vertex", n), "point": row("point", n)})),
            "points": corners.iter().enumerate().map(|(n, [x, y])| json!({"id": row("point", n),
                "position": {"x": x, "y": y, "z": 10.0}})).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn a_picked_entry_face_does_not_replace_the_end_of_a_hole_from_a_datum() {
        let face = json!({"face": {"kind": "faces", "value": ["entry"]}});
        let model = box_with_top_face();
        // The picked face keeps the stated position, so the hole ends 6 below z = 10.
        let mapped = on_datum_over(&model, face.clone(), "0.60.0").0.unwrap();
        assert!(mapped.get("depth").is_none(), "{mapped}");
        assert_eq!(mapped["to"], json!([3.0, 4.0, 4.0]));
        assert!(on_datum_over(&model, face, "0.59.0")
            .0
            .unwrap_err()
            .contains("preserve its end position"));
    }

    #[test]
    fn a_stepped_hole_from_a_datum_waits_for_proof_of_its_entry_face() {
        for kind in [
            json!({"kind": "counterbore", "diameter": 8.0, "depth": 2.0}),
            json!({"kind": "countersink", "diameter": 8.0, "angle": std::f64::consts::FRAC_PI_2}),
        ] {
            let shape = json!({"construction": {"kind": "form", "value": {"kind": kind}},
                "diameter": 5.0});
            for extent in [
                json!({"kind": "blind", "length": 6.0}),
                json!({"kind": "through_all"}),
            ] {
                let (mapped, proofs) =
                    on_datum(json!({"shape": shape, "extent": extent}), "0.60.0");
                assert!(mapped.unwrap().get("to").is_none());
                assert_eq!(proofs, 1);
            }
        }
        assert_eq!(on_datum(json!({}), "0.60.0").1, 0);
    }

    #[test]
    fn datum_start_projects_onto_the_plane_and_keeps_face_precedence() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.planes.insert(
            "plane".to_owned(),
            super::super::datum::Frame {
                origin: [0.0, 0.0, 13.0],
                normal: [0.0, 0.0, 1.0],
                x: [1.0, 0.0, 0.0],
            },
        );
        let mut definition = hole(json!({
            "start":{"kind":"datum", "feature":"plane", "part":null},
            "placements":[{"kind":"directed", "position":{"x":3.0,"y":4.0,"z":10.0}, "direction":{"x":0.0,"y":0.0,"z":-1.0}}]
        }));
        let mapped = map(
            &json!({"name":"Hole"}),
            &definition,
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap();
        assert_eq!(mapped["position"], json!([3.0, 4.0, 13.0]));
        assert_eq!(mapped["direction"], json!([0.0, 0.0, -1.0]));
        let mut projected = definition.clone();
        projected["face"] = projected["start"].take();
        projected.as_object_mut().unwrap().remove("start");
        let normalized = datum_start(&projected, &ctx).unwrap();
        assert_eq!(normalized["start"]["kind"], "datum");
        assert_eq!(normalized["placements"][0]["position"]["z"], 13.0);
        assert!(normalized.get("face").is_none());
        definition["start"]["feature"] = json!("missing");
        assert!(datum_start(&definition, &ctx)
            .unwrap_err()
            .contains("start datum"));
        definition["face"] = json!({"kind":"faces", "value":["entry"]});
        assert_eq!(datum_start(&definition, &ctx).unwrap(), definition);
    }

    #[test]
    fn missing_source_facts_do_not_become_through_all_holes() {
        assert_eq!(
            mapped(&hole(json!({"extent": null}))).unwrap_err(),
            "its hole extent is not resolved"
        );
        for diameter in [0.0, -1.0] {
            let mut definition = hole(json!({}));
            definition["shape"]["diameter"] = json!(diameter);
            assert_eq!(
                mapped(&definition).unwrap_err(),
                "its positive bore diameter is not given"
            );
        }
    }

    #[test]
    fn a_simple_hole_through_all_drills_at_each_circle() {
        let out = mapped(&hole(json!({}))).unwrap();
        assert_eq!(out["type"], "hole");
        assert_eq!(out["diameter"], "5 mm");
        assert_eq!(out["direction"], json!([0.0, 0.0, -1.0]));
        assert_eq!(out["hole"], json!({"type": "simple"}));
        assert_eq!(out["points"], json!({"sketch": 7, "ids": ["p1"]}));
        assert_eq!(out["position"], json!([3.0, 4.0, 10.0]));
        assert!(out.get("depth").is_none(), "through all");
    }

    /// `mapped`, after a 10 mm box from the origin: its top face is the sketch's plane.
    fn mapped_on_box(definition: &Value) -> Value {
        mapped_on(definition, &json!({"kind": "sketch", "value": {}}))
    }

    /// The hole mapped after a 10 mm box and one other earlier operation.
    fn mapped_on(definition: &Value, other: &Value) -> Value {
        let model = json!({"features": [
            {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                "kind": "block", "value": {"op": "new_body", "dimensions": [10.0, 10.0, 10.0],
                    "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                  [0.0, 0.0, 1.0, 0.0]]}}}},
            {"id": "other", "ordinal": 1, "definition": {"kind": "operation", "value": other}},
        ]});
        let mut ctx = Context::testing(&model);
        // The outward forms need SolidCraft 0.54.0; never depend on the test machine's default.
        ctx.target_version = "0.69.0".parse().unwrap();
        ctx.feature_names
            .insert("box".to_owned(), "Box1".to_owned());
        ctx.sketches.insert("s".to_owned(), sketch());
        map(
            &json!({"name": "Hole", "ordinal": 2}),
            definition,
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap()
    }

    #[test]
    fn inferred_single_placed_holes_keep_the_stated_side_without_a_source_sketch() {
        for (z, outward) in [(1.0, true), (-1.0, false)] {
            let definition = hole(json!({"profile":null,"infer_target_face":true,
                "placements":[{"kind":"directed","position":{"x":3.0,"y":4.0,"z":10.0},
                    "direction":{"x":0.0,"y":0.0,"z":z}}]}));
            let out = mapped_on_box(&definition);
            assert_eq!(out["direction"], json!([0.0, 0.0, z]));
            // Only the outward hole needs the helper sketch and the result check.
            assert_eq!(out.get(ENTRY_RESULT).is_some(), outward);
            assert_eq!(out.get("points").is_some(), outward);
            if outward {
                assert_eq!(out["points"]["flip"], true);
                assert_eq!(out["points"]["ids"].as_array().unwrap().len(), 1);
            }
        }
    }

    #[test]
    fn an_outward_inferred_hole_takes_the_side_control_from_0_69() {
        // Only the inferred entry gives a blind hole the control. A directed through-all hole
        // has it from the older gate of its own, inferred or not.
        let (blind, through) = (
            json!({"kind": "blind", "length": 6.0}),
            json!({"kind": "through_all"}),
        );
        for (version, extent, outward) in [
            ("0.68.0", &blind, false),
            ("0.69.0", &blind, true),
            ("0.59.0", &through, false),
            ("0.68.0", &through, true),
        ] {
            let model = json!({"features": [
                {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                    "kind": "block", "value": {"op": "new_body", "dimensions": [10.0, 10.0, 10.0],
                        "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                      [0.0, 0.0, 1.0, 0.0]]}}}},
            ]});
            let mut ctx = Context::testing(&model);
            ctx.target_version = version.parse().unwrap();
            ctx.feature_names
                .insert("box".to_owned(), "Box1".to_owned());
            let definition = hole(
                json!({"profile":null,"infer_target_face":true,"extent":extent,
                "placements":[{"kind":"directed","position":{"x":3.0,"y":4.0,"z":10.0},
                    "direction":{"x":0.0,"y":0.0,"z":1.0}}]}),
            );
            let out = map(
                &json!({"name":"Hole","ordinal":1}),
                &definition,
                &mut ctx,
                &mut Report::default(),
            )
            .unwrap();
            assert_eq!(out.get("points").is_some(), outward, "{version}");
            assert_eq!(ctx.extra.len(), usize::from(outward), "{version}");
            assert_eq!(
                ctx.blends[0].face.as_ref().unwrap().inferred_point_side,
                outward,
                "{version}"
            );
        }
    }

    #[test]
    fn later_body_operations_prevent_comparing_a_hole_with_the_final_result() {
        let row = |kind: &str| json!({"id":"later","ordinal":2,"definition":{"kind":"operation","value":{"kind":kind,"value":{}}}});
        for (kind, last) in [
            ("datum_plane", true),
            ("sketch", true),
            ("fillet", false),
            ("pattern", false),
        ] {
            let model = json!({"features":[row(kind)]});
            let ctx = Context::testing(&model);
            assert_eq!(
                last_body_change(&json!({"id":"hole","ordinal":1}), &ctx),
                last
            );
        }
    }

    #[test]
    fn a_hole_pointing_out_of_the_part_flips_to_the_open_side() {
        let outward = hole(json!({"direction": {"x": 0.0, "y": 0.0, "z": 1.0}}));
        let out = mapped_on_box(&outward);
        assert_eq!(out["direction"], json!([0.0, 0.0, 1.0]));
        assert_eq!(
            out["points"],
            json!({"sketch": 7, "ids": ["p1"], "flip": true})
        );
    }

    #[test]
    fn a_directed_through_all_hole_preserves_the_open_side() {
        for (z, outward) in [(1.0, true), (-1.0, false)] {
            let directed = hole(json!({"placements": [{"kind": "directed",
                "position": {"x": 3.0, "y": 4.0, "z": 10.0},
                "direction": {"x": 0.0, "y": 0.0, "z": z}}]}));
            let out = mapped_on_box(&directed);
            assert_eq!(out["direction"], json!([0.0, 0.0, z]));
            if outward {
                assert_eq!(out["points"]["flip"], true);
            } else {
                assert!(out.get("points").is_none());
            }
        }
    }

    #[test]
    fn an_assumed_direction_never_keeps_the_open_side() {
        for (z, outward) in [(1.0, true), (-1.0, false)] {
            let directed = hole(json!({"direction_assumed": true,
                "placements": [{"kind": "directed",
                    "position": {"x": 3.0, "y": 4.0, "z": 10.0},
                    "direction": {"x": 0.0, "y": 0.0, "z": z}}]}));
            let model = json!({"features": [
                {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                    "kind": "block", "value": {"op": "new_body",
                        "dimensions": [10.0, 10.0, 10.0],
                        "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                      [0.0, 0.0, 1.0, 0.0]]}}}},
            ]});
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.69.0".parse().unwrap();
            ctx.feature_names
                .insert("box".to_owned(), "Box1".to_owned());
            ctx.sketches.insert("s".to_owned(), sketch());
            let out = map(
                &json!({"name": "Hole", "ordinal": 2}),
                &directed,
                &mut ctx,
                &mut Report::default(),
            );
            if outward {
                assert!(out.unwrap_err().contains("would remove nothing"));
            } else {
                assert!(out.unwrap().get("points").is_none());
                // Only a finished comparison may show this hole as the model.
                assert!(ctx.native_loft_replay_required);
            }
        }
    }

    #[test]
    fn an_assumed_direction_never_keeps_the_open_side_at_several_placements() {
        let model = json!({"features": [
            {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                "kind": "block", "value": {"op": "new_body",
                    "dimensions": [10.0, 10.0, 10.0],
                    "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                  [0.0, 0.0, 1.0, 0.0]]}}}},
        ]});
        for (assumed, z, refused) in [(true, 1.0, true), (true, -1.0, false), (false, 1.0, false)] {
            let placements: Vec<_> = [3.0, 6.0]
                .into_iter()
                .map(|x| {
                    json!({"kind": "directed", "position": {"x": x, "y": 4.0, "z": 10.0},
                        "direction": {"x": 0.0, "y": 0.0, "z": z}})
                })
                .collect();
            let definition = hole(json!({"profile": null, "direction_assumed": assumed,
                "placements": placements}));
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.69.0".parse().unwrap();
            ctx.feature_names
                .insert("box".to_owned(), "Box1".to_owned());
            let out = map(
                &json!({"name": "Hole", "ordinal": 2}),
                &definition,
                &mut ctx,
                &mut Report::default(),
            );
            if refused {
                assert!(out.unwrap_err().contains("would remove nothing"));
            } else {
                assert!(out.is_ok(), "{out:?}");
                // The one sketch of both locations.
                assert_eq!(ctx.extra.len(), 1);
            }
        }
    }

    #[test]
    fn reference_geometry_before_a_hole_does_not_hide_the_open_side() {
        let directed = hole(json!({"placements": [{"kind": "directed",
            "position": {"x": 3.0, "y": 4.0, "z": 10.0},
            "direction": {"x": 0.0, "y": 0.0, "z": 1.0}}]}));
        for kind in [
            "datum_plane",
            "datum_principal_plane",
            "datum_axis",
            "datum_point",
        ] {
            let out = mapped_on(&directed, &json!({"kind": kind, "value": {}}));
            assert_eq!(out["points"]["flip"], true, "{kind}");
        }
        // Any other operation could change the body, so nothing is proven after one.
        let out = mapped_on(&directed, &json!({"kind": "fillet", "value": {}}));
        assert!(out.get("points").is_none());
    }

    #[test]
    fn several_holes_pointing_out_of_the_part_flip_to_the_open_side() {
        let at = |x: f64, y: f64| {
            json!({"kind": "directed", "position": {"x": x, "y": y, "z": 10.0},
                "direction": {"x": 0.0, "y": 0.0, "z": 1.0}})
        };
        let both = hole(json!({"profile_filter": "all",
            "placements": [at(3.0, 4.0), at(-1.0, 0.0)]}));
        let out = mapped_on_box(&both);
        assert_eq!(
            out["points"],
            json!({"sketch": 7, "ids": ["p1", "p2"], "flip": true})
        );
    }

    #[test]
    fn a_hole_pointing_into_the_part_is_unchanged() {
        let inward = hole(json!({}));
        let out = mapped_on_box(&inward);
        assert_eq!(out["direction"], json!([0.0, 0.0, -1.0]));
        assert_eq!(out["points"], json!({"sketch": 7, "ids": ["p1"]}));
    }

    #[test]
    fn a_hole_whose_material_side_is_not_proven_is_unchanged() {
        let outward = hole(json!({"direction": {"x": 0.0, "y": 0.0, "z": 1.0}}));
        // Another feature stands between the body and the hole, or no body is known at all.
        let model = json!({"features": [
            {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                "kind": "block", "value": {"op": "new_body", "dimensions": [10.0, 10.0, 10.0],
                    "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                  [0.0, 0.0, 1.0, 0.0]]}}}},
            {"id": "pad", "ordinal": 1, "definition": {"kind": "operation", "value": {
                "kind": "extrude", "value": {}}}},
        ]});
        for (model, known) in [(&model, true), (&json!({}), false)] {
            let mut ctx = Context::testing(model);
            if known {
                ctx.feature_names
                    .insert("box".to_owned(), "Box1".to_owned());
            }
            ctx.sketches.insert("s".to_owned(), sketch());
            let out = map(
                &json!({"name": "Hole", "ordinal": 2}),
                &outward,
                &mut ctx,
                &mut Report::default(),
            )
            .unwrap();
            assert_eq!(out["points"], json!({"sketch": 7, "ids": ["p1"]}));
        }
        // A sketch through the middle of the body has material on both sides.
        let mut inside = sketch();
        inside.origin = [0.0, 0.0, 5.0];
        let model = json!({"features": [
            {"id": "box", "ordinal": 0, "definition": {"kind": "operation", "value": {
                "kind": "block", "value": {"op": "new_body", "dimensions": [10.0, 10.0, 10.0],
                    "placement": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0],
                                  [0.0, 0.0, 1.0, 0.0]]}}}},
        ]});
        let mut ctx = Context::testing(&model);
        ctx.feature_names
            .insert("box".to_owned(), "Box1".to_owned());
        ctx.sketches.insert("s".to_owned(), inside);
        let out = map(
            &json!({"name": "Hole", "ordinal": 2}),
            &outward,
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap();
        assert_eq!(out["points"], json!({"sketch": 7, "ids": ["p1"]}));
    }

    #[test]
    fn several_placements_on_sketch_locations_drill_at_those_locations() {
        let at = |x: f64, y: f64, z: f64| {
            json!({"kind": "directed", "position": {"x": x, "y": y, "z": z},
                "direction": {"x": 0.0, "y": 0.0, "z": z.signum()}})
        };
        let both = json!({"profile_filter": "all", "placements": [
            at(3.0, 4.0, 10.0), at(-1.0, 0.0, 10.0)]});
        let out = mapped(&hole(both)).unwrap();
        assert_eq!(out["points"]["ids"], json!(["p1", "p2"]));
        // The placements' direction wins over the sketch's default drilling side.
        assert_eq!(out["direction"], json!([0.0, 0.0, 1.0]));

        let elsewhere = json!({"profile_filter": "all", "placements": [
            at(3.0, 4.0, 10.0), at(5.0, 5.0, 10.0)]});
        assert_eq!(
            mapped(&hole(elsewhere)).unwrap_err(),
            "its placements are not its sketch locations"
        );
        let opposed = json!({"profile_filter": "all", "placements": [
            at(3.0, 4.0, 10.0), at(-1.0, 0.0, -10.0)]});
        assert_eq!(
            mapped(&hole(opposed)).unwrap_err(),
            "holes drilled in different directions are not mapped yet"
        );
    }

    #[test]
    fn every_location_the_filter_takes_is_drilled() {
        let out = mapped(&hole(json!({"profile_filter": "all"}))).unwrap();
        assert_eq!(out["points"]["ids"], json!(["p1", "p2"]));
        let none = mapped(&hole(json!({"profile_filter": "arcs"}))).unwrap_err();
        assert_eq!(none, "its sketch has no points to drill at");
    }

    #[test]
    fn construction_locations_require_an_explicit_selection() {
        for (entity, expected) in [("point", "p1"), ("circle", "p2")] {
            let model = json!({"sketch_entities": [
                {"id": entity, "sketch": "s", "construction": true}]});
            let mut ctx = Context::testing(&model);
            ctx.sketches.insert("s".to_owned(), sketch());
            let definition = hole(json!({"profile_filter": "all"}));
            let feature = json!({"name": "Hole"});
            let implicit = map(&feature, &definition, &mut ctx, &mut Report::default()).unwrap();
            assert_eq!(implicit["points"]["ids"], json!([expected]));
            let explicit = hole(json!({"profile_filter": "all", "profile": {
                "kind": "sketch_entities", "value": {"sketch": "s", "entities": ["circle", "point"]}}}));
            let explicit = map(&feature, &explicit, &mut ctx, &mut Report::default()).unwrap();
            assert_eq!(explicit["points"]["ids"], json!(["p1", "p2"]));
        }
    }

    #[test]
    fn a_blind_hole_with_a_drill_point_is_drilled_to_its_shoulder() {
        let angle = 118_f64.to_radians();
        let flat = mapped(&hole(json!({"extent": {"kind": "blind", "length": 6.0}}))).unwrap();
        assert_eq!(flat["depth"], "6 mm");
        let to_shoulder = mapped(&hole(json!({
            "extent": {"kind": "blind", "length": 6.0},
            "bottom": {"kind": "angled", "included_angle": angle, "depth_to_tip": false},
        })))
        .unwrap();
        assert_eq!(to_shoulder["depth"], "6 mm");
        assert_eq!(
            to_shoulder["hole"],
            json!({"type": "drilled", "tip_angle": "118.00000000000001"})
        );
        let to_tip = mapped(&hole(json!({
            "extent": {"kind": "blind", "length": 6.0},
            "bottom": {"kind": "angled", "included_angle": angle, "depth_to_tip": true},
        })))
        .unwrap();
        let depth: f64 = to_tip["depth"]
            .as_str()
            .unwrap()
            .trim_end_matches(" mm")
            .parse()
            .unwrap();
        assert!((depth - (6.0 - 2.5 / (59_f64.to_radians()).tan())).abs() < 1e-9);
    }

    #[test]
    fn entry_forms_require_their_dimensions() {
        for (form, reason) in [
            (
                json!({"kind": "counterbore"}),
                "its entry diameter must be greater than its bore diameter",
            ),
            (
                json!({"kind": "counterbore", "diameter": 5.0, "depth": 2.0}),
                "its entry diameter must be greater than its bore diameter",
            ),
            (
                json!({"kind": "counterbore", "diameter": 8.0}),
                "its counterbore depth is not given",
            ),
            (
                json!({"kind": "counterbore", "diameter": 8.0, "depth": 0.0}),
                "its counterbore depth is not given",
            ),
            (
                json!({"kind": "countersink", "diameter": 8.0}),
                "its countersink angle is not given",
            ),
            (
                json!({"kind": "countersink", "diameter": 8.0, "angle": std::f64::consts::PI}),
                "its countersink angle is not given",
            ),
        ] {
            let definition = hole(
                json!({"shape": {"construction": {"kind": "form", "value": {"kind": form}}, "diameter": 5.0}}),
            );
            assert_eq!(mapped(&definition).unwrap_err(), reason);
        }
    }

    #[test]
    fn entry_forms_with_a_drill_point_are_not_silently_simplified() {
        for (form, kind) in [
            (
                json!({"kind": "counterbore", "diameter": 8.0, "depth": 2.0}),
                "counterbore",
            ),
            (
                json!({"kind": "countersink", "diameter": 8.0, "angle": std::f64::consts::FRAC_PI_2}),
                "countersink",
            ),
            (
                json!({"kind": "chamfer", "diameter": 8.0, "angle": std::f64::consts::FRAC_PI_2}),
                "countersink",
            ),
        ] {
            for to_tip in [false, true] {
                let definition = hole(json!({
                    "shape": {"construction": {"kind": "form", "value": {"kind": form}}, "diameter": 5.0},
                    "extent": {"kind": "blind", "length": 6.0},
                    "bottom": {"kind": "angled", "included_angle": 118_f64.to_radians(), "depth_to_tip": to_tip},
                }));
                // SolidCraft that drills an entry-recess hole to a point keeps both.
                let out = mapped(&definition).unwrap();
                assert_eq!(out["hole"]["type"], kind);
                assert_eq!(out["hole"]["tip_angle"], "118.00000000000001");
                // Older SolidCraft would silently drop the point: refused.
                let model = json!({});
                let mut ctx = Context::testing(&model);
                ctx.target_version = "0.22.0".parse().unwrap();
                ctx.sketches.insert("s".to_owned(), sketch());
                assert_eq!(
                    map(
                        &json!({"name": "Hole"}),
                        &definition,
                        &mut ctx,
                        &mut Report::default()
                    )
                    .unwrap_err(),
                    "SolidCraft holes take a drill point only on a plain drilled hole"
                );
            }
        }
    }

    #[test]
    fn a_drilled_counterbore_keeps_its_form_point_without_a_bottom_record() {
        let counterbore = hole(
            json!({"shape": {"construction": {"kind": "form", "value": {"kind": {"kind": "counterbore_drilled", "diameter": 8.0, "depth": 2.0,
                "drill_point_angle": 118_f64.to_radians()}}}, "diameter": 5.0},
            "extent": {"kind": "blind", "length": 6.0}}),
        );
        let out = mapped(&counterbore).unwrap();
        assert_eq!(out["hole"]["type"], "counterbore");
        assert_eq!(out["hole"]["tip_angle"], "118.00000000000001");
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.target_version = "0.22.0".parse().unwrap();
        ctx.sketches.insert("s".to_owned(), sketch());
        assert_eq!(
            map(
                &json!({"name": "Hole"}),
                &counterbore,
                &mut ctx,
                &mut Report::default()
            )
            .unwrap_err(),
            "SolidCraft holes take a drill point only on a plain drilled hole"
        );
    }

    #[test]
    fn other_holes_say_why_they_are_not_mapped() {
        let to_face = hole(json!({"extent": {"kind": "to_face"}}));
        assert_eq!(mapped(&to_face).unwrap_err(), "its face is not resolved");
    }
}

/// The depth at each of `places` of a hole that ends at the first face, measured from the entry
/// to the end of the stored wall of its bore. That wall starts `recess` below the entry.
///
/// The walls are those of the finished body. With `strict`, a wall that a later feature can have
/// cut proves nothing: one that is not whole, or one with another wall of the same bore behind it.
/// A wall that ends on a slanted face counts only when no later feature changes the body, which
/// could have made that face. The depth then runs [`SLANT_OVERRUN`] past the face.
fn first_ends(
    feature: &Value,
    ctx: &Context,
    places: &[V3],
    direction: V3,
    radius: f64,
    recess: f64,
    strict: bool,
) -> Result<Vec<f64>, String> {
    const NEEDS: &str = "a hole ending at the first encountered face needs a unique stored cylindrical wall on its axis and radius starting at the entry face or at the floor of its entry recess; not supported yet without that proof";
    let body = StoredBody::new(ctx.geometry).ok_or(NEEDS)?;
    let changes = shape_changes_after(feature, ctx);
    let strict = strict || recess > 0.0;
    let (mut ends, mut missing, mut cut) = (Vec::new(), 0_usize, 0_usize);
    for place in places {
        let walls = body.walls(*place, direction, radius);
        let doubtful =
            |end: f64| strict && (walls.partial || (changes && walls.goes_on_after(end)));
        match walls.end_from(recess) {
            Some((end, false)) if !doubtful(end) => ends.push(end),
            Some((end, true)) if !walls.partial && !changes => {
                ends.push(end + radius * SLANT_OVERRUN)
            }
            None if !walls.partial && walls.slanted.is_empty() => {
                missing = missing.saturating_add(1)
            }
            _ => cut = cut.saturating_add(1),
        }
    }
    if missing == 0 && cut == 0 {
        return Ok(ends);
    }
    let mut why = NEEDS.to_owned();
    for (count, state) in [
        (missing, "without such a wall"),
        (cut, "with a wall that is not whole"),
    ] {
        if count > 0 {
            why.push_str(&format!("; positions {state}: {count} of {}", places.len()));
        }
    }
    if changes {
        why.push_str(if missing > 0 {
            "; a later feature changes the body and may have removed the wall"
        } else {
            "; a later feature changes the body and may have cut the wall"
        });
    }
    Err(why)
}

/// The depths a hole from `entry` to the next face reaches along `direction` and against it,
/// `None` for a side without a bore. The stored walls must leave no doubt: every wall of this
/// bore is complete, and no wall lies apart from the entry on a side where none starts there.
pub(super) fn stored_first_depths(
    body: &StoredBody,
    entry: V3,
    direction: V3,
    radius: f64,
) -> Option<(Option<f64>, Option<f64>)> {
    let near = crate::tolerances::FACE_POSITION_MM;
    let walls = body.walls(entry, direction, radius);
    if walls.partial || !walls.slanted.is_empty() {
        return None;
    }
    // One side: the heights of each wall, measured away from the entry.
    let side = |heights: &[(f64, f64)]| -> Option<Option<f64>> {
        let mut starting = heights
            .iter()
            .filter(|(low, high)| *low <= near && *high > near);
        match (starting.next(), starting.next()) {
            (Some((_, high)), None) => Some(Some(*high)),
            (None, _) if heights.iter().all(|(_, high)| *high <= near) => Some(None),
            _ => None,
        }
    };
    let along = side(&walls.whole)?;
    let mirrored: Vec<_> = walls
        .whole
        .iter()
        .map(|(low, high)| (-high, -low))
        .collect();
    let against = side(&mirrored)?;
    (along.is_some() || against.is_some()).then_some((along, against))
}

/// How far past the far end of a slanted face a hole runs, as a share of its radius. Nothing
/// lies there, and a flat bottom that only touches the face would leave a degenerate solid.
const SLANT_OVERRUN: f64 = 0.1;

/// One rim of a bore wall, by its heights along the direction.
enum Rim {
    /// A whole circle.
    Round(f64),
    /// A whole ellipse on a flat face at a slant to the bore.
    Slanted { near: f64, far: f64 },
}

/// The walls of a bore in the one stored solid.
struct Walls {
    /// Where each wall between two whole circular rims starts and ends along the direction.
    whole: Vec<(f64, f64)>,
    /// Walls from a whole circular rim to a flat face at a slant, which ends them at its
    /// farthest point.
    slanted: Vec<(f64, f64)>,
    /// Whether the bore also has a wall of neither kind.
    partial: bool,
}

impl Walls {
    /// Where the one wall that starts at `start` ends, and whether it ends on a slanted face.
    fn end_from(&self, start: f64) -> Option<(f64, bool)> {
        let near = crate::tolerances::FACE_POSITION_MM;
        let whole = self.whole.iter().map(|wall| (wall, false));
        let slanted = self.slanted.iter().map(|wall| (wall, true));
        let mut ends = whole
            .chain(slanted)
            .filter(|((low, high), _)| (low - start).abs() <= near && high - start > near)
            .map(|((_, high), slant)| (*high, slant));
        let end = ends.next()?;
        ends.next().is_none().then_some(end)
    }

    /// Whether the bore has another wall behind `end`.
    fn goes_on_after(&self, end: f64) -> bool {
        let near = crate::tolerances::FACE_POSITION_MM;
        self.whole
            .iter()
            .chain(&self.slanted)
            .any(|(_, high)| *high > end + near)
    }
}

/// The one stored solid, with its rows by arena and id.
pub(super) struct StoredBody<'a> {
    id: &'a str,
    faces: &'a [Value],
    /// `None` for an id two rows share.
    rows: std::collections::HashMap<(&'static str, &'a str), Option<&'a Value>>,
}

impl<'a> StoredBody<'a> {
    /// `None` unless `geometry` holds exactly one body, and that is a solid.
    pub(super) fn new(geometry: &'a Value) -> Option<Self> {
        let arena_rows = |arena: &str| {
            geometry
                .get(arena)?
                .as_array()
                .filter(|rows| rows.len() <= 10_000)
        };
        let mut rows: std::collections::HashMap<(&'static str, &'a str), Option<&'a Value>> =
            Default::default();
        for arena in [
            "regions", "shells", "surfaces", "loops", "coedges", "edges", "curves",
        ] {
            for row in arena_rows(arena)? {
                if let Some(id) = row.get("id").and_then(Value::as_str) {
                    rows.entry((arena, id))
                        .and_modify(|found| *found = None)
                        .or_insert(Some(row));
                }
            }
        }
        let [body] = arena_rows("bodies")?.as_slice() else {
            return None;
        };
        (body.get("kind")?.as_str()? == "solid").then_some(Self {
            id: body.get("id")?.as_str()?,
            faces: arena_rows("faces")?,
            rows,
        })
    }

    fn row(&self, arena: &'static str, id: &'a Value) -> Option<&'a Value> {
        *self.rows.get(&(arena, id.as_str()?))?
    }

    /// Whether a face other than `face` that uses `edge` is flat, and every one of them is.
    fn flat_beyond(&self, face: &Value, edge: &str) -> bool {
        let uses = |other: &'a Value| {
            let loops = other.pointer("/loops/loops").and_then(Value::as_array);
            loops.into_iter().flatten().any(|lp| {
                let coedges = self
                    .row("loops", lp)
                    .and_then(|lp| lp.pointer("/boundary/coedges")?.as_array());
                coedges.into_iter().flatten().any(|coedge| {
                    let used = self.row("coedges", coedge).and_then(|c| c.get("edge"));
                    used.and_then(Value::as_str) == Some(edge)
                })
            })
        };
        let flat = |other: &'a Value| {
            other
                .get("surface")
                .and_then(|id| self.row("surfaces", id))
                .and_then(|surface| surface.pointer("/geometry/value/kind")?.as_str())
                == Some("plane")
        };
        let mut beyond = self
            .faces
            .iter()
            .filter(|other| other.get("id") != face.get("id") && uses(other))
            .peekable();
        beyond.peek().is_some() && beyond.all(flat)
    }

    /// The walls of the bore of `radius` about `direction` through `entry`. Two whole circular
    /// rims give a length, and so does a whole circle with a whole ellipse on a flat face beyond
    /// it: other partial and intersected walls need more proof.
    fn walls(&self, entry: V3, direction: V3, radius: f64) -> Walls {
        let row = |arena, id| self.row(arena, id);
        let near = crate::tolerances::FACE_POSITION_MM;
        let mut walls = Walls {
            whole: Vec::new(),
            slanted: Vec::new(),
            partial: false,
        };
        for face in self.faces {
            let on_bore = || -> Option<()> {
                let shell = row("shells", face.get("shell")?)?;
                let region = row("regions", shell.get("region")?)?;
                if region.get("body")?.as_str()? != self.id
                    || face.get("sense")?.as_str()? != "reversed"
                {
                    return None;
                }
                let surface = row("surfaces", face.get("surface")?)?.pointer("/geometry/value")?;
                let axis = unit(v3(surface.get("axis"))?)?;
                let origin = v3(surface.get("origin"))?;
                if surface.get("kind")?.as_str()? != "cylinder"
                    || (number(surface.get("radius"))? - radius).abs() > near
                    || dot(axis, direction).abs() < 1.0 - 1e-9
                    || dot(
                        cross(sub(entry, origin), axis),
                        cross(sub(entry, origin), axis),
                    ) > near * near
                {
                    return None;
                }
                Some(())
            };
            if on_bore().is_none() {
                continue;
            }
            let rims = || -> Option<(Rim, Rim)> {
                let loops = face.pointer("/loops/loops")?.as_array()?;
                let [first, second] = loops.as_slice() else {
                    return None;
                };
                let rim = |lp| -> Option<Rim> {
                    let lp = row("loops", lp)?;
                    let coedges = lp.pointer("/boundary/coedges")?.as_array()?;
                    let [coedge] = coedges.as_slice() else {
                        return None;
                    };
                    let edge_id = row("coedges", coedge)?.get("edge")?;
                    let edge = row("edges", edge_id)?;
                    let curve = row("curves", edge.pointer("/carrier/curve")?)?
                        .pointer("/geometry/value")?;
                    let range = edge.pointer("/carrier/param_range")?.as_array()?;
                    let span = number(range.get(1))? - number(range.first())?;
                    let center = v3(curve.get("center"))?;
                    let normal = unit(v3(curve.get("axis"))?)?;
                    if (span.abs() - std::f64::consts::TAU).abs() > 1e-9
                        || dot(sub(center, entry), sub(center, entry))
                            - dot(sub(center, entry), direction).powi(2)
                            > near * near
                    {
                        return None;
                    }
                    let height = dot(sub(center, entry), direction);
                    let cosine = dot(normal, direction).abs();
                    match curve.get("kind")?.as_str()? {
                        "circle" => ((number(curve.get("radius"))? - radius).abs() <= near
                            && cosine >= 1.0 - 1e-9)
                            .then_some(Rim::Round(height)),
                        // A plane at a slant cuts the cylinder in an ellipse with these radii.
                        "ellipse" => {
                            let major = number(curve.get("major_radius"))?;
                            let section = (number(curve.get("minor_radius"))? - radius).abs()
                                <= near
                                && major - radius > near
                                && (major * cosine - radius).abs() <= near
                                && self.flat_beyond(face, edge_id.as_str()?);
                            // How far the rim leaves the height of its center.
                            let reach = (major * major - radius * radius).sqrt();
                            section.then_some(Rim::Slanted {
                                near: height - reach,
                                far: height + reach,
                            })
                        }
                        _ => None,
                    }
                };
                Some((rim(first)?, rim(second)?))
            };
            match rims() {
                Some((Rim::Round(a), Rim::Round(b))) if (a - b).abs() > near => {
                    walls.whole.push((a.min(b), a.max(b)));
                }
                Some(
                    (Rim::Round(start), Rim::Slanted { near: first, far })
                    | (Rim::Slanted { near: first, far }, Rim::Round(start)),
                ) if first - start > near => walls.slanted.push((start, far)),
                _ => walls.partial = true,
            }
        }
        walls
    }
}

#[cfg(test)]
mod stored_first_tests {
    use super::*;

    fn geometry() -> Value {
        let vector = |z| json!({"x":0.0,"y":0.0,"z":z});
        json!({
            "bodies":[{"id":"body","kind":"solid"}],
            "regions":[{"id":"region","body":"body"}],
            "shells":[{"id":"shell","region":"region"}],
            "faces":[{"id":"wall","shell":"shell","sense":"reversed","surface":"surface","loops":{"loops":["near","far"]}}],
            "surfaces":[{"id":"surface","geometry":{"value":{"kind":"cylinder","radius":2.0,"origin":vector(0.0),"axis":vector(1.0)}}}],
            "loops":[{"id":"near","boundary":{"coedges":["cn"]}},{"id":"far","boundary":{"coedges":["cf"]}}],
            "coedges":[{"id":"cn","edge":"en"},{"id":"cf","edge":"ef"}],
            "edges":[{"id":"en","carrier":{"curve":"rn","param_range":[0.0,std::f64::consts::TAU]}},
                {"id":"ef","carrier":{"curve":"rf","param_range":[0.0,std::f64::consts::TAU]}}],
            "curves":[{"id":"rn","geometry":{"value":{"kind":"circle","radius":2.0,"center":vector(0.0),"axis":vector(1.0)}}},
                {"id":"rf","geometry":{"value":{"kind":"circle","radius":2.0,"center":vector(7.0),"axis":vector(1.0)}}}]
        })
    }

    fn depth(entry: V3, radius: f64) -> Option<f64> {
        let geometry = geometry();
        let body = StoredBody::new(&geometry).unwrap();
        let walls = body.walls(entry, [0.0, 0.0, 1.0], radius);
        walls.end_from(0.0).map(|(end, _)| end)
    }

    /// The wall of [`geometry`] ended on a flat face at a slant: the normal of the face is
    /// (0.6, 0, 0.8), so the rim is an ellipse of radii 2.5 and 2 that reaches from 5.5 to 8.5.
    fn slanted() -> Value {
        let mut model = geometry();
        model["curves"][1]["geometry"]["value"] = json!({"kind":"ellipse",
            "major_radius":2.5,"minor_radius":2.0,
            "center":{"x":0.0,"y":0.0,"z":7.0},"axis":{"x":0.6,"y":0.0,"z":0.8},
            "major_direction":{"x":0.8,"y":0.0,"z":-0.6}});
        model["faces"].as_array_mut().unwrap().push(
            json!({"id":"floor","shell":"shell","sense":"forward","surface":"flat","loops":{"loops":["rim"]}}));
        model["surfaces"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"flat","geometry":{"value":{"kind":"plane"}}}));
        model["loops"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"rim","boundary":{"coedges":["cr"]}}));
        model["coedges"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"cr","edge":"ef"}));
        model
    }

    #[test]
    fn a_hole_to_a_slanted_face_runs_past_the_far_side_of_the_face() {
        let definition = json!({
            "placements":[{"kind":"directed","position":{"x":0,"y":0,"z":0},"direction":{"x":0,"y":0,"z":1}}],
            "shape":{"diameter":4.0,"construction":{"kind":"form","value":{"kind":{"kind":"simple"}}}},
            "extent":{"kind":"to_first"}
        });
        let mut model = slanted();
        let mut ctx = Context::testing(&model);
        // Its place in the history is known, and nothing comes after it.
        let out = map(
            &json!({"name":"Bore","ordinal":1}),
            &definition,
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap();
        // The far side of the rim at 8.5 and a tenth of the radius past it.
        assert_eq!(out["depth"], "8.7 mm");

        // A later cut could have made the slanted face.
        model["features"] = json!([{"id":"later","ordinal":2,"definition":{"kind":"operation","value":{"kind":"extrude","value":{}}}}]);
        let mut ctx = Context::testing(&model);
        let why = map(
            &json!({"name":"Bore","ordinal":1}),
            &definition,
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap_err();
        assert!(why.contains("with a wall that is not whole"), "{why}");
    }

    #[test]
    fn a_slanted_rim_needs_the_radii_of_its_slant_and_a_flat_face() {
        let body = |model: &Value| {
            let body = StoredBody::new(model).unwrap();
            let walls = body.walls([0.0; 3], [0.0, 0.0, 1.0], 2.0);
            (walls.end_from(0.0), walls.partial)
        };
        assert_eq!(body(&slanted()), (Some((8.5, true)), false));
        let mut curved = slanted();
        curved["surfaces"][1]["geometry"]["value"]["kind"] = json!("cylinder");
        assert_eq!(body(&curved), (None, true));
        let mut other = slanted();
        other["curves"][1]["geometry"]["value"]["major_radius"] = json!(3.0);
        assert_eq!(body(&other), (None, true));
        // A pair of holes on both sides takes whole walls only.
        let model = slanted();
        let body = StoredBody::new(&model).unwrap();
        assert_eq!(
            stored_first_depths(&body, [0.0; 3], [0.0, 0.0, 1.0], 2.0),
            None
        );
    }

    #[test]
    fn mapped_first_face_hole_reports_the_fixed_link() {
        let geometry = geometry();
        let mut ctx = Context::testing(&geometry);
        let mut report = Report::default();
        let definition = json!({
            "placements":[{"kind":"directed","position":{"x":0,"y":0,"z":0},"direction":{"x":0,"y":0,"z":1}}],
            "shape":{"diameter":4.0,"construction":{"kind":"form","value":{"kind":{"kind":"simple"}}}},
            "extent":{"kind":"to_first"}
        });
        let out = map(&json!({"name":"Bore"}), &definition, &mut ctx, &mut report).unwrap();
        assert_eq!(out["depth"], "7 mm");
        assert!(report.losses().iter().any(|loss| loss
            .detail
            .contains("link to the terminating face is not kept")));
    }

    #[test]
    fn proves_depth_from_two_complete_rims_on_the_bore_axis() {
        assert_eq!(depth([0.0; 3], 2.0), Some(7.0));
    }

    #[test]
    fn the_depth_note_names_its_assumption_only_when_later_steps_can_change_the_wall() {
        let later = |kind: &str| json!({"id":"later","ordinal":2,"definition":{"kind":"operation","value":{"kind":kind,"value":{}}}});
        for (kind, assumed) in [("extrude", true), ("sketch", false), ("datum_plane", false)] {
            let mut model = geometry();
            model["features"] = json!([later(kind)]);
            let mut ctx = Context::testing(&model);
            let mut report = Report::default();
            let definition = json!({
                "placements":[{"kind":"directed","position":{"x":0,"y":0,"z":0},"direction":{"x":0,"y":0,"z":1}}],
                "shape":{"diameter":4.0,"construction":{"kind":"form","value":{"kind":{"kind":"simple"}}}},
                "extent":{"kind":"to_first"}
            });
            let feature = json!({"name":"Bore","ordinal":1});
            map(&feature, &definition, &mut ctx, &mut report).unwrap();
            let noted = report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("no later feature shortened that wall"));
            assert_eq!(noted, assumed, "{kind}");
        }
    }

    #[test]
    fn refuses_a_wall_starting_beyond_the_entry_or_with_another_radius() {
        assert_eq!(depth([0.0, 0.0, -1.0], 2.0), None);
        assert_eq!(depth([0.0; 3], 3.0), None);
    }
}

#[cfg(test)]
#[path = "hole/first_face_tests.rs"]
mod first_face_tests;
