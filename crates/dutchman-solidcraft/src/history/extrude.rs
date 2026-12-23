//! Extrudes, as SolidCraft extrude features.

use serde_json::{json, Map, Value};

use super::profile::{profile, profile_beside_text};
use super::sketch::{dot, number, unit, v3, V3};
use super::{name, Context};

mod offset_end;
pub(super) mod open_join;
mod planes;

/// How close to the sketch normal (as a cosine) an explicit direction must be.
const ALONG_NORMAL: f64 = 1.0 - 1e-9;

/// A reduced body/face-set termination needs its own positive source-result replay.
pub(super) const OUTSIDE_RESULT: &str = "_outside_result";
/// The outline of an estimated outside-cut region, in its sketch's frame.
pub(crate) const OUTSIDE_BOUNDS: &str = "_outside_bounds";
/// The names of the bodies an outside cut states it changes.
pub(crate) const OUTSIDE_TARGETS: &str = "_outside_targets";
/// What the report says about how far a proven open profile cut reaches.
pub(crate) const OUTSIDE_NOTE: &str = "_outside_note";

/// No stored shape decides between the two readings of an extension.
pub(crate) const CUTS_SECOND_PART: &str = "the extended open profile leaves the body and meets a second part of it; the file does not say if the cut stops at the first exit, so Dutchman assumed that it cuts the second part too";
/// The stored shape has the second part whole.
pub(crate) const STOPS_AT_FIRST_EXIT: &str = "the extended open profile leaves the body and meets a second part of it; the original shape shows that the cut stops at the first exit";
/// The replay gave no edges to compare.
pub(crate) const REACH_UNCHECKED: &str = "Dutchman could not check if the extended open profile meets a second part of the body, and assumed that the cut takes everything the profile meets";
/// The profile pick of an outside cut's region sketch, taken off the sketch by the cut.
const OUTSIDE_PROFILES: &str = "_outside_profiles";

pub(super) const SHAPE_RESULT: &str = "_shape_result";
/// The second half of a split extrude, which carries the result check of the first.
pub(super) const SPLIT_RESULT: &str = "_split_result";
/// The last cut of a source step over several sketches. The regions of its sweeps have proofs of
/// their own, so without a recorded result it needs none, but it must leave a body.
pub(crate) const SEVERAL_RESULT: &str = "_several_result";

/// A join closed inside an earlier extrude, after a step that can have removed material there.
pub(super) const EARLIER_REMOVAL: &str = "_earlier_removal";

/// A face on an imported base needs a result proof as well as an input-face proof.
pub(super) const BASE_FACE_RESULT: &str = "_base_face_result";

/// Removed from helper sketches by the history mapper after recording them.
pub(super) const START_PROFILE: &str = "_start_profile";

/// Source result witnesses; removed before any design is replayed or saved.
pub(super) const RESULT_SAMPLES: &str = "_extrude_result_samples";

/// Internal marker consumed into the mapping report, never written to SolidCraft.
pub(super) const AXIAL_NOTE: &str = "_axial_end_note";

/// How far a face extrude on an imported base joins along the face's outward normal, while the
/// history is proven: a blind one-sided join in the profile normal's direction.
pub(super) const BASE_FACE_LENGTH: &str = "_base_face_length";

/// A curved end face moved by an offset is not proven the same in SolidCraft. The extrude is
/// kept only when its result matches the source's. Holds the kind of the offset.
pub(super) const CURVED_OFFSET_RESULT: &str = "_curved_offset_result";

/// Marks an extent holding such an offset until the feature is built. Never written.
const CURVED_OFFSET: &str = "_curved_offset";

/// A work plane or point end after earlier geometry, until the start height turns it into a
/// blind distance. Never written.
const PLANE_END: &str = "_plane_end";

/// Why an end whose offset the source states without its side stops.
const UNSETTLED_SIDE: &str = "the file does not state which side of its end object the offset runs to, and the stored result does not prove one, so it is not supported yet";

/// Resolve a scoped Boolean only through bodies already written by the history.
pub(super) fn boolean_targets(
    feature: &Value,
    definition: &Value,
    ctx: &Context,
) -> Result<Option<Vec<String>>, String> {
    scoped_targets(feature, definition, None, ctx)
}

/// [`boolean_targets`] for a caller that knows every feature written before this one. A target
/// no earlier step names by itself is then also found as the only body left without a name.
pub(super) fn boolean_targets_after(
    feature: &Value,
    definition: &Value,
    written: &[Value],
    ctx: &Context,
) -> Result<Option<Vec<String>>, String> {
    scoped_targets(feature, definition, Some(written), ctx)
}

fn scoped_targets(
    feature: &Value,
    definition: &Value,
    written: Option<&[Value]>,
    ctx: &Context,
) -> Result<Option<Vec<String>>, String> {
    let Some(selection) = definition.get("targets") else {
        return Ok(None);
    };
    const REASON: &str = "a Boolean targeting only some input bodies is not supported yet";
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err(format!(
            "{REASON} before SolidCraft 0.69.0; choose a newer target"
        ));
    }
    if let Some(names) = held_names(feature, selection, ctx) {
        return Ok(Some(names));
    }
    super::modify::body_names(feature, selection, ctx)
        .or_else(|why| {
            written
                .and_then(|written| leftover_names(feature, selection, written, ctx))
                .ok_or(why)
        })
        .map(Some)
        .map_err(|why| format!("{REASON}: {why}"))
}

/// The names of the selected bodies of the feature's own input state, one of which only the
/// names of all the other held bodies give. `None` when a body stays without a proven name.
fn leftover_names(
    feature: &Value,
    selection: &Value,
    written: &[Value],
    ctx: &Context,
) -> Option<Vec<String>> {
    if selection.get("kind")?.as_str()? != "historical" {
        return None;
    }
    let state = ctx.row(
        "feature_input_topologies",
        selection.pointer("/value/state")?.as_str()?,
    )?;
    if state.get("input_of")? != feature.get("id")? {
        return None;
    }
    let held = state.get("bodies")?.as_array()?;
    let selected = selection
        .pointer("/value/bodies")?
        .as_array()
        .filter(|ids| !ids.is_empty() && ids.len() <= 256)?;
    let mut names: Vec<String> = Vec::with_capacity(selected.len());
    for body in selected {
        let name = super::modify::held_body_name(feature, state, held, body, written, ctx)?;
        if names.contains(&name) {
            return None;
        }
        names.push(name);
    }
    Some(names)
}

/// The names of an input selection whose every body an earlier feature named by the id the
/// input state holds it by, as a design-layer state does. `None` leaves the selection to the
/// matching of states that hold bodies by ids of their own.
fn held_names(feature: &Value, selection: &Value, ctx: &Context) -> Option<Vec<String>> {
    if selection.get("kind")?.as_str()? != "historical" {
        return None;
    }
    let state = ctx.row(
        "feature_input_topologies",
        selection.pointer("/value/state")?.as_str()?,
    )?;
    if state.get("input_of")? != feature.get("id")? {
        return None;
    }
    let held = state.get("bodies")?.as_array()?;
    let selected = selection
        .pointer("/value/bodies")?
        .as_array()
        .filter(|ids| !ids.is_empty() && ids.len() <= 256)?;
    if !selected.iter().all(|id| held.contains(id)) {
        return None;
    }
    let bodies = json!({"kind": "bodies", "value": selected});
    let names = super::modify::body_names(feature, &bodies, ctx).ok()?;
    let distinct: std::collections::BTreeSet<_> = names.iter().collect();
    (distinct.len() == names.len()).then_some(names)
}

/// Maps an extrude feature whose operation is `definition`.
pub(crate) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    let Some(all) = super::next_end::as_through_all(feature, definition, ctx)? else {
        return map_ends(feature, definition, ctx, preceding, None);
    };
    // The stored faces before an outside cut can give its end where through all can't.
    let mut from_faces = false;
    let outside = cuts_outside(definition) && definition.get("open_side").is_none();
    let asked = outside.then_some(&mut from_faces);
    let mut out = map_ends(feature, &all, ctx, preceding, asked)?;
    // A thin extrusion states its own span, so its ends were not changed.
    if let Some(fields) = out
        .as_object_mut()
        .filter(|fields| !from_faces && !fields.contains_key("thin"))
    {
        fields.insert(super::next_end::NEXT_RESULT.to_owned(), Value::Bool(true));
    }
    Ok(out)
}

/// The distance to the plane that an outside cut to the next face ends at, with the proof of
/// the faces before it, when a through all cut would not do the same: the stored faces show
/// one flat end for the whole region and more of the body past it. `None` leaves the cut as
/// through all.
fn outside_next_end(
    feature: &Value,
    definition: &Value,
    ctx: &Context,
    sketch: &super::sketch::Mapped,
    forward: bool,
    kept: Vec<super::first_face::Curve>,
) -> Option<(f64, super::blend::Pending)> {
    if number(definition.pointer("/extent/side/draft")).is_some_and(|draft| draft != 0.0)
        || definition.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
        || !matches!(
            definition.pointer("/start/kind").and_then(Value::as_str),
            None | Some("profile_plane" | "offset_profile_plane")
        )
    {
        return None;
    }
    let mut states = ctx.implicit_input_states(feature);
    let state = states.next()?;
    if states.next().is_some() {
        return None;
    }
    let faces = state
        .get("faces")
        .and_then(Value::as_array)
        .filter(|faces| faces.len() > 1 && faces.len() <= 64)?;
    let offset = start_offset(definition.get("start")).ok()?.unwrap_or(0.0);
    let mut origin = sketch.origin;
    for (coordinate, normal) in origin.iter_mut().zip(sketch.normal) {
        *coordinate += normal * offset;
    }
    let (depth, past, proof) = super::face_profile::outside_next(
        feature,
        &json!({"state":state.get("id"), "faces":faces, "native":"through-next input faces"}),
        ctx,
        super::face_profile::Sweep {
            origin,
            x: sketch.x_dir,
            y: sketch.y_dir,
            travel: if forward {
                sketch.normal
            } else {
                sketch.normal.map(|v| -v)
            },
        },
        kept,
    )
    .ok()?;
    past.then_some((depth, proof))
}

/// Maps an extrude feature with the ends `definition` states. `from_faces` asks for the end of
/// an outside cut to the next face from the stored faces, and is set when that gave it.
fn map_ends(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
    from_faces: Option<&mut bool>,
) -> Result<Value, String> {
    // The projected selection. It applies, errors included, only where the typed record's
    // targets do not.
    let scoped_targets = boolean_targets_after(feature, definition, preceding, ctx);
    let every_input_body =
        definition.get("every_input_body").and_then(Value::as_bool) == Some(true);
    let surface = definition.get("solid").and_then(Value::as_bool) == Some(false);
    if surface && ctx.target_version < crate::SolidCraftVersion::V0_52_0 {
        return Err("sheet extrudes require SolidCraft 0.52 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    // Starting on the very face used as the profile is exactly the profile plane.
    // Keep the boundary/outward-normal replay proof; no independent object pick is needed.
    let mut normalized = definition.clone();
    if ctx.target_version >= crate::SolidCraftVersion::V0_52_0 && coincident_face_start(definition)
    {
        if let Some(fields) = normalized.as_object_mut() {
            fields.insert("start".to_owned(), json!({"kind":"profile_plane"}));
        }
    }
    // A typed thin extrusion states its own profile, span, direction and Boolean; the
    // model-history row of the same feature is not read for them.
    let thin = super::thin::map(feature, ctx)?;
    let definition = thin.as_ref().map_or(&normalized, |thin| &thin.definition);
    let reference = definition.get("profile").map(super::profile::planar);
    let profile_kind = reference
        .and_then(|profile| profile.get("kind"))
        .and_then(Value::as_str);
    // A face known only by its plane takes the rules of a face known by its input state.
    let carried = profile_kind == Some("carrier_face");
    let face_profile = carried || profile_kind == Some("historical_faces");
    if face_profile
        && feature
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| ctx.reapplied.contains(id))
    {
        // Its body was imported as the design ends, so the face's outward side there is not
        // the side it had when the extrude was made; finding it would point the extrude the
        // wrong way.
        return Err(
            "an extrude of a face, re-applied to a base body stored only as the design ends, \
             is not mapped yet: the face's side is known only on the body before it"
                .to_owned(),
        );
    }
    // A start plane is measured along the face's normal as written, and a face found by its
    // plane gets its outward side only from the replay.
    if carried && definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_plane") {
        return Err(
            "an extrude of a face the source states only by its plane, starting at a plane, is \
             not mapped yet"
                .to_owned(),
        );
    }
    let spatial_profile = reference
        .and_then(|r| r.get("kind"))
        .and_then(Value::as_str)
        == Some("spatial_sketch_profiles")
        && ctx.target_version >= crate::SolidCraftVersion::V0_44_0;
    let (sketch_id, mut profiles) = if let Some(thin) = &thin {
        (thin.sketch.clone(), json!({"type":"all"}))
    } else if spatial_profile {
        super::spatial::profile::map(reference.ok_or("it has no profile")?, ctx)?
    } else if face_profile {
        // The sketch of the face's boundary runs along the face's outward normal; mapping
        // assumes that side and the replay corrects it, so nothing here may depend on the
        // side beyond traveling along or against the profile normal.
        if !matches!(
            definition
                .pointer("/direction/kind")
                .and_then(Value::as_str),
            None | Some("profile_normal" | "reversed_profile_normal")
        ) {
            return Err(
                "an extrude of a face in a direction of its own is not mapped yet".to_owned(),
            );
        }
        if carried {
            super::face_profile::carried::profile(feature, reference.unwrap_or(&Value::Null), ctx)?
        } else {
            super::face_profile::map(
                feature,
                reference
                    .and_then(|profile| profile.get("value"))
                    .unwrap_or(&Value::Null),
                ctx,
                None,
            )?
        }
    } else {
        profile_beside_text(reference, ctx).map_err(|why| {
            if surface {
                format!("sheet extrude profile is not supported yet: {why}")
            } else {
                why
            }
        })?
    };
    // An outside or open cut states its own region and proves its own result.
    let cuts_region = cuts_a_region(definition);
    if !(surface || face_profile || spatial_profile || cuts_region || thin.is_some()) {
        super::profile::keep_holes(reference, &sketch_id, &mut profiles, ctx);
    }
    let profile_sketch = if surface || face_profile || thin.is_some() {
        None
    } else {
        super::profile::whole_region_sketch(feature, &sketch_id, ctx, preceding)
    };
    let sketch = ctx
        .sketches
        .get(&sketch_id)
        .cloned()
        .ok_or("its sketch is not an earlier mapped sketch")?;
    // Each half of a split extrude maps on its own, with its own region.
    let forward = forward(definition.get("direction"), sketch.normal)?;
    // SolidCraft has no point to end at, so a point end is a blind distance from here on.
    let source_definition = definition;
    let point_ends = has_point_end(source_definition);
    let fixed_ends;
    let definition = if point_ends {
        fixed_ends = fix_point_ends(source_definition, sketch.origin, sketch.normal, forward)?;
        if face_profile {
            // The replay settles which side the face's sketch runs along, so the height of a
            // point above it is not known here.
            return Err("an extrude of a face to or from an object is not mapped yet".to_owned());
        }
        &fixed_ends
    } else {
        source_definition
    };
    let unfit = if surface || thin.is_some() || face_profile || spatial_profile {
        Some("for a surface, thin wall, face, or spatial profile")
    } else if cuts_a_region(definition) {
        Some("for a cut or join that reaches past its profile")
    } else if !matches!(
        definition.pointer("/start/kind").and_then(Value::as_str),
        None | Some("profile_plane")
    ) {
        Some("with a start away from its sketch")
    } else {
        None
    };
    let slanted = planes::extent(
        definition.get("extent"),
        &planes::Base {
            normal: sketch.normal,
            forward,
            unfit,
        },
        ctx.target_version,
        || {
            super::profile::sweep_samples(reference, ctx)
                .or_else(|| super::profile::sweep_enclosure(reference, ctx))
        },
    )?;
    // An extrude between slanted planes stays one feature.
    {
        let definition = if slanted.is_some() {
            &Value::Null
        } else {
            definition
        };
        if split_extent(definition, forward)
            && crate::VersionGate::SplitTwoSidedExtrude.supported(ctx.target_version)
        {
            // The second side would search for the face on the body the first side changed, where
            // another face may lie on the same plane.
            if carried {
                return Err(
                    "a two-sided extrude of a face the source states only by its plane, with an end \
                 that is not a set distance, is not mapped yet"
                        .to_owned(),
                );
            }
            // The two halves share one face sketch, whose side the replay proves once.
            let object_end = ["/extent/first", "/extent/second"].iter().any(|side| {
                definition
                    .pointer(side)
                    .and_then(|side| side.pointer("/termination/kind"))
                    .and_then(Value::as_str)
                    .is_some_and(|kind| matches!(kind, "to_face" | "to_shape" | "to_plane"))
            });
            if face_profile && object_end {
                return Err(
                    "an extrude of a face to or from an object on two sides is not supported yet"
                        .to_owned(),
                );
            }
            // Each side fixes its own point end again, so neither takes a parameter for it.
            return map_split(feature, source_definition, ctx, preceding);
        }
    }
    let mut sketch_feature = profile_sketch.unwrap_or(sketch.feature);
    let mut outside_proof = false;
    let mut closing_over_removed = false;
    let mut outside_bounds = None;
    let mut kept = None;
    let open_side = definition.get("open_side");
    // A sketch that closes no region has nothing to extrude; SolidCraft would refuse it. A cut
    // outside such a sketch would take the whole helper rectangle, so it stops here too.
    if open_side.is_none()
        && !surface
        && !face_profile
        && !spatial_profile
        && thin.is_none()
        && profiles.get("type").and_then(Value::as_str) == Some("all")
    {
        if let Some(ends) = super::open_profile::open_ends(ctx, &sketch_id) {
            return Err(format!(
                "its profile sketch is open: {ends} curve ends touch no other curve, so it \
                 closes no region; the source closes it against existing faces or leaves it \
                 open, which is not supported yet"
            ));
        }
    }
    if cuts_a_region(definition) {
        if open_side.is_none()
            && definition.get("outside") != Some(&json!(true))
            && definition.get("outside") != Some(&json!({"kind":"literal","value":true}))
        {
            return Err(
                "an outside cut with an unresolved outside setting is not supported yet".to_owned(),
            );
        }
        if !matches!(
            definition.get("op").and_then(Value::as_str),
            Some("cut" | "join")
        ) || surface
            || thin.is_some()
            || face_profile
            || spatial_profile
        {
            return Err(if open_side.is_some() {
                "an open profile cut or join needs a planar solid profile; not supported yet for this profile"
            } else {
                "an outside cut needs a planar solid profile; not supported yet for this profile"
            }
            .to_owned());
        }
        if super::profile::holds_text(ctx, &sketch_id) {
            return Err(
                "an outside cut in a sketch that also holds a text is not supported yet".to_owned(),
            );
        }
        let mut enclosure_profiles = profiles.clone();
        if let Some(side) = open_side {
            let fields = enclosure_profiles
                .as_object_mut()
                .ok_or("an open cut has no profile selection")?;
            fields.insert("open_side".to_owned(), side.clone());
            if let Some(chain) = definition.get("open_chain") {
                fields.insert("open_chain".to_owned(), chain.clone());
            }
        }
        let (region, proof) = if definition.get("op").and_then(Value::as_str) == Some("join") {
            if open_side.is_none() {
                return Err("an outside join is not supported yet".to_owned());
            }
            let (region, removed) =
                open_join::region(feature, definition, &sketch_id, &enclosure_profiles, ctx)?;
            closing_over_removed = removed;
            (region, true)
        } else {
            outside_region(feature, &sketch_id, &enclosure_profiles, ctx)?
        };
        sketch_feature = region;
        outside_proof = proof || open_side.is_some();
        let fields = ctx
            .extra
            .iter_mut()
            .find(|row| row.get("id").and_then(Value::as_u64) == Some(region))
            .and_then(Value::as_object_mut);
        let (bounds, selection) = match fields {
            Some(fields) => (
                fields.remove(OUTSIDE_BOUNDS),
                fields.remove(OUTSIDE_PROFILES),
            ),
            None => (None, None),
        };
        // Without a resolved nesting the cut takes every region of the sketch, so there is no
        // kept loop to prove anything about.
        kept = selection.as_ref().and_then(|_| {
            let entities = bounds.as_ref()?.get("entities")?.as_array()?;
            super::profile::outside_curves(ctx.row("sketches", &sketch_id)?, entities)
        });
        outside_bounds = bounds;
        // `all` would take the profile's own islands too; the nesting keeps them.
        profiles = selection.unwrap_or_else(|| json!({"type":"all"}));
    }
    if let Some(copy) = super::profile::without_text(
        feature,
        reference,
        &sketch_id,
        profile_sketch,
        ctx,
        preceding,
    )? {
        sketch_feature = copy;
    }
    let mut reduced_definition = definition.clone();
    let mut reduced = false;
    let mut axial_reduced = false;
    let mut next_depth = None;
    if let (Some(from_faces), Some(kept)) = (from_faces, kept) {
        if let Some((depth, proof)) =
            outside_next_end(feature, definition, ctx, &sketch, forward, kept)
        {
            if let Some(termination) = reduced_definition.pointer_mut("/extent/side/termination") {
                *termination = json!({"kind":"blind", "length":depth});
                ctx.blends.push(proof);
                next_depth = Some(depth);
                *from_faces = true;
                reduced = true;
            }
        }
    }
    if !surface
        && !spatial_profile
        && !outside_proof
        && outside_bounds.is_none()
        && !face_profile
        && thin.is_none()
        && definition.pointer("/extent/kind").and_then(Value::as_str) == Some("one_sided")
        // A split two-sided source must not use its whole result for one helper side.
        && super::operation(feature)
            .pointer("/extent/kind")
            .and_then(Value::as_str)
            != Some("two_sided")
        && number(definition.pointer("/extent/side/draft")).is_none_or(|v| v == 0.0)
        && definition.get("inner_wire_taper").is_none_or(Value::is_null)
        && matches!(
            definition.pointer("/start/kind").and_then(Value::as_str),
            None | Some("profile_plane" | "offset_profile_plane")
        )
        && ctx.target_version >= crate::SolidCraftVersion::V0_69_0
    {
        let termination = definition.pointer("/extent/side/termination");
        if let Some(termination) = termination.filter(|t| {
            t.get("kind").and_then(Value::as_str) == Some("to_face")
                && number(t.get("offset")).is_none_or(|v| v == 0.0)
        }) {
            if let Some(value) = termination
                .get("face")
                .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
                .and_then(|s| s.get("value"))
            {
                let end = super::cap::End {
                    origin: sketch.origin,
                    normal: sketch.normal,
                    x: sketch.x_dir,
                    y: sketch.y_dir,
                    height: start_offset(definition.get("start"))?.unwrap_or(0.0),
                    travel: if forward { 1.0 } else { -1.0 },
                };
                if let Some(point) =
                    super::face_profile::axial_end_plane(feature, value, ctx, reference, &end)
                {
                    if let Some(t) = reduced_definition.pointer_mut("/extent/side/termination") {
                        let [x, y, z] = point;
                        let [nx, ny, nz] = sketch.normal;
                        *t = json!({"kind":"to_plane", "plane":{
                            "origin":{"x":x, "y":y, "z":z},
                            "normal":{"x":nx, "y":ny, "z":nz}
                        }});
                        reduced = true;
                        axial_reduced = true;
                    }
                }
            }
        }
    }
    let through_next = definition
        .pointer("/extent/side/termination/kind")
        .and_then(Value::as_str)
        == Some("through_next");
    if through_next {
        if ctx.target_version < crate::SolidCraftVersion::V0_52_0 {
            return Err("through-next extrudes require SolidCraft 0.52 or newer; choose a newer target to keep this feature editable".to_owned());
        }
        // A final body cannot identify the first face in the feature's input. Use only
        // the uniquely owned historical input state, then run the same face and
        // source-result proofs as a reduced to-shape sweep below.
        let states = ctx.arena("feature_input_topologies");
        if states.len() > 10_000 {
            return Err("through-next input topology exceeds the resolution limit".to_owned());
        }
        let mut states = ctx.implicit_input_states(feature);
        let state = states.next().ok_or("through-next extrude is not supported yet without stored input face geometry; cadmpeg must supply the feature's input topology")?;
        if states.next().is_some() {
            return Err("through-next extrude input topology is not uniquely resolved".to_owned());
        }
        let faces = state
            .get("faces")
            .and_then(Value::as_array)
            .filter(|faces| faces.len() > 1 && faces.len() <= 64)
            .ok_or(
                "through-next extrude is not supported yet without an input set of 2 to 64 faces",
            )?;
        if let Some(termination) = reduced_definition.pointer_mut("/extent/side/termination") {
            *termination = json!({"kind":"to_shape", "target":{"kind":"historical", "value":{
                "state":state.get("id"), "faces":faces, "native":"through-next input faces"
            }}});
        }
    }
    let next_definition = reduced_definition.clone();
    let definition = &next_definition;
    if let Some(target) = definition
        .pointer("/extent/side/termination/target")
        .filter(|_| {
            definition
                .pointer("/extent/side/termination/kind")
                .and_then(Value::as_str)
                == Some("to_shape")
        })
    {
        if target.get("kind").and_then(Value::as_str) == Some("historical")
            && target
                .pointer("/value/faces")
                .and_then(Value::as_array)
                .is_some_and(|faces| faces.len() > 1)
        {
            // The first face is proven only over the drawn profile. The region of such a cut
            // reaches past it, where another face can come first.
            if cuts_a_region(definition) {
                return Err("a cut outside a profile or beside an open profile that ends at the next face or at the first of several faces is not supported yet: that face is not proven for the whole cut region".to_owned());
            }
            if face_profile
                || number(definition.pointer("/extent/side/draft"))
                    .is_some_and(|draft| draft != 0.0)
                || thin.is_some()
                || definition.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
                || !matches!(
                    definition.pointer("/start/kind").and_then(Value::as_str),
                    None | Some("profile_plane" | "offset_profile_plane")
                )
            {
                return Err(
                    "a to-shape sweep from this profile or start is not supported yet".to_owned(),
                );
            }
            let samples = if through_next {
                super::profile::through_next_enclosure(reference, ctx)?
            } else {
                super::profile::sweep_samples(reference, ctx)
                    .ok_or("a to-shape sweep needs resolved profile boundary samples")?
            };
            let offset = start_offset(definition.get("start"))?.unwrap_or(0.0);
            let origins = samples
                .into_iter()
                .map(|mut point| {
                    for (coordinate, normal) in point.iter_mut().zip(sketch.normal) {
                        *coordinate += normal * offset;
                    }
                    point
                })
                .collect::<Vec<_>>();
            let travel = if forward {
                sketch.normal
            } else {
                sketch.normal.map(|v| -v)
            };
            let (one, proof) = super::face_profile::sweep_target(
                feature,
                target.get("value").unwrap_or(&Value::Null),
                ctx,
                &origins,
                travel,
                if through_next {
                    super::face_profile::Reach::Next {
                        cut: definition.get("op").and_then(Value::as_str) == Some("cut"),
                    }
                } else {
                    super::face_profile::Reach::Named
                },
            )?;
            if let Some(fields) = reduced_definition
                .pointer_mut("/extent/side/termination")
                .and_then(Value::as_object_mut)
            {
                fields.insert(
                    "target".to_owned(),
                    json!({"kind":"historical", "value":one}),
                );
            }
            ctx.blends.push(proof.existing());
            reduced = true;
        }
    }
    let definition = &reduced_definition;
    if face_profile {
        for path in [
            "/extent/side/termination/face",
            "/extent/side/termination/target",
        ] {
            if let Some(value) = definition
                .pointer(path)
                .filter(|selection| {
                    selection.get("kind").and_then(Value::as_str) == Some("historical")
                })
                .and_then(|selection| selection.get("value"))
            {
                if super::face_profile::is_cylinder_end(feature, value, ctx) {
                    return Err("a face-profile extrude to a cylinder is not supported yet: its terminal side needs a travel proof independent of the assumed profile normal".to_owned());
                }
            }
        }
    }
    let between_planes = slanted.is_some();
    let mut extent = match slanted {
        Some(extent) => extent,
        None => extent(
            feature,
            definition.get("extent"),
            forward,
            ctx,
            sketch.normal,
        )?,
    };
    let curved_offset = extent.remove(CURVED_OFFSET);
    if let Some(kind) = curved_offset.as_ref().filter(|_| outside_proof) {
        return Err(curved_offset_refusal(kind).to_owned());
    }
    let object_frame = face_profile
        && (extent.contains_key("to")
            || extent.contains_key(PLANE_END)
            || extent.contains_key("from")
            || matches!(
                definition.pointer("/start/kind").and_then(Value::as_str),
                Some("from_face" | "from_plane")
            ));
    // A start plane alone is a start offset, which every target takes.
    // Only a face profile needs this: an extrude of a sketch takes object ends on any target
    // its own gates allow.
    let object_ends = face_profile
        && (extent.contains_key("to")
            || extent.contains_key(PLANE_END)
            || extent.contains_key("from")
            || definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face"));
    // A face found by its plane is written again on its outward side whether or not that side
    // is the assumed one, so its travel toward a fixed end cannot be restated.
    if carried && object_ends {
        return Err(
            "an extrude of a face the source states only by its plane, to or from an object, is \
             not mapped yet"
                .to_owned(),
        );
    }
    if object_ends && ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err("an extrude of a face to or from an object is not mapped yet on this target; choose SolidCraft 0.69 or newer".to_owned());
    }
    // The blind distance of the first side keeps the parameter that sets it, so editing the
    // parameter lengthens that side.
    let same_side = same_side_span(definition.get("extent"), forward)?;
    // The distance to a point is measured here: a parameter of the same size does not set it.
    // Nor does one set a distance proven from the body's faces.
    if !point_ends
        && next_depth.is_none()
        && same_side.is_none()
        && !extent.contains_key("through_all")
        && !extent.contains_key("to")
        && !extent.contains_key(PLANE_END)
    {
        let first = ["/extent/side", "/extent/first"]
            .iter()
            .find_map(|path| number(definition.pointer(path)?.pointer("/termination/length")));
        // A symmetric extent holds its total distance, so only a parameter the source states
        // as the total (`TotalDistance`) drives it; a per-side distance would halve it.
        let symmetric = extent.get("direction").and_then(Value::as_str) == Some("symmetric");
        let kind = if symmetric {
            "TotalDistance"
        } else {
            "AlongDistance"
        };
        let total_parameter = feature
            .pointer("/source_properties/symmetric_distance_parameter")
            .and_then(Value::as_str)
            == Some("total");
        if let Some(expression) = first.and_then(|length| {
            ctx.bound_parameter(feature, length)
                .or_else(|| ctx.owned_parameter(feature, kind, length))
                .or_else(|| {
                    (symmetric && total_parameter)
                        .then(|| ctx.owned_parameter(feature, "AlongDistance", length))
                        .flatten()
                })
        }) {
            // SolidCraft keeps the length along the normal in `distance`. The first side of a
            // reversed two-sided extrude runs the other way, so its length is `distance2`.
            let against = !forward && extent.contains_key("distance2");
            let key = if against { "distance2" } else { "distance" };
            extent.insert(key.to_owned(), json!(expression));
        }
    }
    if let Some(expression) = thin
        .as_ref()
        .and_then(|thin| thin.distance_expression.as_ref())
        .filter(|_| extent.contains_key("distance"))
    {
        extent.insert("distance".to_owned(), json!(expression));
    }
    let base = same_side.map_or(0.0, |(low, _)| low);
    let mut start_height = base;
    if same_side.is_some()
        && definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face")
    {
        return Err(
            "a two-sided extrude with both ends on one side of the sketch plane, starting from a face, is not mapped yet"
                .to_owned(),
        );
    }
    // A parameter that is zero now still moves the start when it is edited.
    let bound_at_zero = base == 0.0
        && definition.pointer("/start/kind").and_then(Value::as_str)
            == Some("offset_profile_plane")
        && start_parameter(ctx, definition, 0.0, false).is_some();
    if let Some(offset) =
        start_offset(definition.get("start"))?.or_else(|| bound_at_zero.then_some(0.0))
    {
        let offset = offset + base;
        start_height = offset;
        // Both offsets are measured along the profile normal, regardless of travel.
        extent.insert("start_offset".to_owned(), json!(mm(offset)));
        // A start amount bound to a parameter keeps the parameter. With `base` added, the
        // height is no longer the parameter's value.
        let expression = thin
            .as_ref()
            .and_then(|thin| thin.start_expression.clone())
            .or_else(|| {
                (base == 0.0)
                    .then(|| start_parameter(ctx, definition, offset, false))
                    .flatten()
            });
        if let Some(expression) = expression {
            extent.insert("start_offset".to_owned(), json!(expression));
        }
    }
    if definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_plane") {
        // A start plane parallel to the sketch is a start offset along the sketch normal.
        let plane = definition
            .pointer("/start/plane")
            .ok_or("its starting plane is missing")?;
        let plane_normal = v3(plane.get("normal"))
            .and_then(unit)
            .ok_or("its starting plane normal is malformed")?;
        if dot(plane_normal, sketch.normal).abs() < ALONG_NORMAL {
            return Err(
                "a starting plane not parallel to the extrude sketch is not supported yet"
                    .to_owned(),
            );
        }
        let origin = v3(plane.get("origin")).ok_or("its starting plane origin is malformed")?;
        let offset: f64 = origin
            .iter()
            .zip(sketch.origin)
            .zip(sketch.normal)
            .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
            .sum();
        // The plane's distance turns with the sketch normal, the base does not: it is part of
        // the span, which follows the face's outward side.
        let mirrored = base - offset;
        let offset = offset + base;
        if offset.abs() > 1e-9 || same_side.is_some() {
            start_height = offset;
            extent.insert("start_offset".to_owned(), json!(mm(offset)));
            // A face's sketch is written on a side the replay has yet to confirm.
            if let Some(face) = ctx
                .blends
                .iter_mut()
                .rev()
                .filter_map(|pending| pending.face.as_mut())
                .find(|face| face_profile && face.sketch == sketch_feature)
            {
                face.mirrored_start = Some(mirrored);
            }
        }
    }
    let mut slanted_start = false;
    if definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face") {
        let start = definition.get("start").ok_or("its start is malformed")?;
        // Historical object starts with a stated offset require a single parallel
        // plane. Like ToFace ends, the signed offset follows travel, not the
        // selected face's orientation. SolidCraft start_offset follows the profile
        // normal, so reverse only the stated offset for reversed travel.
        let object_offset = number(start.get("offset")).unwrap_or(0.0);
        if object_offset != 0.0
            && start.pointer("/face/kind").and_then(Value::as_str) == Some("historical")
        {
            let (point, normal) = super::faces::start_plane(ctx, feature, start.get("face"))?;
            let height = object_start_height(
                point,
                normal,
                sketch.origin,
                sketch.normal,
                object_offset,
                forward,
            )?;
            start_height = height;
            extent.insert("start_offset".to_owned(), json!(mm(height)));
            // The height is along the sketch normal, which the replay may turn over: the
            // plane stays, so its distance changes sign and the offset along the travel
            // does not.
            if let Some(face) = ctx
                .blends
                .iter_mut()
                .rev()
                .filter_map(|pending| pending.face.as_mut())
                .find(|face| face_profile && face.sketch == sketch_feature)
            {
                face.mirrored_start = Some(object_start_height(
                    point,
                    normal,
                    sketch.origin,
                    sketch.normal.map(|axis| -axis),
                    object_offset,
                    forward,
                )?);
            }
        } else {
            let slanted = crate::VersionGate::SlantedFaceExtent.supported(ctx.target_version);
            let (point, tilted) =
                super::faces::pick(ctx, feature, start.get("face"), sketch.normal, slanted)
                    .or_else(|reason| {
                        let (point, normal) =
                            super::faces::start_plane(ctx, feature, start.get("face"))
                                .map_err(|_| reason.clone())?;
                        if dot(normal, sketch.normal).abs() < ALONG_NORMAL {
                            return Err(reason);
                        }
                        Ok((point, false))
                    })?;
            // A slanted start has no single height: no flat-cap proof applies to its far end.
            slanted_start = tilted;
            start_height = point
                .iter()
                .zip(sketch.origin)
                .zip(sketch.normal)
                .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
                .sum();
            extent.insert("from".to_owned(), json!(point));
            if let Some(offset) = number(start.get("offset")) {
                let offset = if forward { offset } else { -offset };
                start_height += offset;
                let written = start_parameter(ctx, definition, offset, !forward)
                    .unwrap_or_else(|| mm(offset));
                extent.insert("start_offset".to_owned(), json!(written));
            }
        }
    }
    if object_frame {
        if let Some(point) = extent.get("to").or_else(|| extent.get(PLANE_END)) {
            // The start offset follows the true travel, which only the replay settles.
            if definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face")
                && number(definition.pointer("/start/offset")).is_some_and(|offset| offset != 0.0)
            {
                return Err(
                    "an extrude of a face to or from an object with an offset starting face is not supported yet"
                        .to_owned(),
                );
            }
            let point = v3(Some(point))
                .or_else(|| serde_json::from_value::<[f64; 3]>(point.clone()).ok())
                .ok_or("its terminating object point is malformed")?;
            let height: f64 = point
                .iter()
                .zip(sketch.origin)
                .zip(sketch.normal)
                .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
                .sum();
            let travel = height - start_height;
            if !travel.is_finite() || travel.abs() <= 1e-9 {
                return Err(
                    "its terminating object has no uniquely resolved travel from the starting face"
                        .to_owned(),
                );
            }
            extent.insert(
                "direction".to_owned(),
                json!(if travel > 0.0 { "positive" } else { "negative" }),
            );
            // The end stays where it is when the replay mirrors the face's sketch.
            if let Some(face) = ctx
                .blends
                .iter_mut()
                .rev()
                .filter_map(|pending| pending.face.as_mut())
                .find(|face| face.sketch == sketch_feature)
            {
                face.world_side = true;
            }
        }
    }
    let shifted_draft = taper_start(&extent, start_height, slanted_start)?;
    // A helper sketch would leave the face's own sketch, which the replay proves, unused.
    if shifted_draft
        && face_profile
        && definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face")
    {
        return Err(
            "a drafted extrude of a face starting from a face is not supported yet".to_owned(),
        );
    }
    let reverse_face_start = !forward
        && !face_profile
        && !slanted_start
        && start_height.abs() > 1e-9
        && definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face")
        && definition.pointer("/extent/kind").and_then(Value::as_str) == Some("one_sided")
        && definition
            .pointer("/extent/side/termination/kind")
            .and_then(Value::as_str)
            == Some("blind");
    let translated_start = shifted_draft || reverse_face_start;
    let source = super::operation(feature);
    // The source does not settle which way this draft leans, so its stored result has to.
    let unsettled_draft =
        source.get("draft_proof").and_then(Value::as_str) == Some("stored_result");
    if unsettled_draft && source.pointer("/extent/kind") != definition.pointer("/extent/kind") {
        // One side alone cannot be held against the result of both.
        return Err("a draft whose direction only the stored result settles is not supported yet on an extrude written as two features".to_owned());
    }
    let result_samples = if translated_start {
        Some(start_result_samples(feature, ctx)?)
    } else if unsettled_draft {
        Some(start_result_samples(feature, ctx).map_err(|_| {
            "the source does not settle which way its draft leans, and it stores no single result to check it against; this is not supported yet"
                .to_owned()
        })?)
    } else {
        None
    };
    if shifted_draft
        && (definition.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
            || definition
                .pointer("/extent/side/termination/kind")
                .and_then(Value::as_str)
                != Some("blind"))
    {
        return Err("extrude draft from a displaced start with a non-blind or multi-sided extent is not supported yet".to_owned());
    }
    if let Some(plane) = extent.remove(PLANE_END) {
        // SolidCraft has no construction plane to end at, and a To Object point could
        // become a pick of an existing face. The plane is parallel to the sketch, so the
        // end is the same at a blind distance from the start.
        if slanted_start {
            return Err(
                "a to-plane extrude ending at a work plane or point and starting from a slanted face is not supported yet"
                    .to_owned(),
            );
        }
        let origin = v3(Some(&plane)).ok_or("its terminating plane origin is malformed")?;
        let height: f64 = origin
            .iter()
            .zip(sketch.origin)
            .zip(sketch.normal)
            .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
            .sum();
        let sign = if extent.get("direction").and_then(Value::as_str) == Some("negative") {
            -1.0
        } else {
            1.0
        };
        // The offset is positive farther along the travel, so it needs the settled direction.
        let offset = number(plane.get("offset")).unwrap_or(0.0);
        let ahead = (height - start_height) * sign;
        if offset != 0.0 && ahead < -1e-9 {
            return Err("its terminating plane is not along the selected extrude side".to_owned());
        }
        let length = ahead + offset;
        if offset != 0.0 && length <= 1e-9 {
            return Err("its end offset leaves no length on the selected extrude side".to_owned());
        }
        if !length.is_finite() || length <= 1e-9 {
            return Err("its terminating plane is not along the selected extrude side".to_owned());
        }
        extent.insert("distance".to_owned(), json!(mm(length)));
    }
    if let Some(target) = extent.get("to").filter(|_| !between_planes) {
        // SolidCraft's To Object chooses a side from the point, whereas CADIR's
        // side is explicit. Do not silently reverse travel to reach the target.
        let height = |pick: &Value| -> Option<f64> {
            let coordinates = pick.as_array()?;
            if coordinates.len() != 3 {
                return None;
            }
            coordinates
                .iter()
                .zip(sketch.origin)
                .zip(sketch.normal)
                .try_fold(0.0, |sum, ((coordinate, origin), normal)| {
                    Some(sum + (coordinate.as_f64()? - origin) * normal)
                })
        };
        let travel =
            height(target).ok_or("its terminating object point is malformed")? - start_height;
        let sign = if extent.get("direction").and_then(Value::as_str) == Some("negative") {
            -1.0
        } else {
            1.0
        };
        if travel * sign <= 0.0 {
            return Err("its terminating object is not along the selected extrude side".to_owned());
        }
        // A negative offset can bring the end back to the start or behind it. At a slant the
        // travel changes by more than the offset, so this holds there too.
        let offset = extent
            .get("to_offset")
            .and_then(Value::as_str)
            .and_then(|text| text.strip_suffix(" mm")?.parse::<f64>().ok())
            .unwrap_or(0.0);
        if travel * sign + offset <= 1e-9 {
            return Err("its end offset leaves no length on the selected extrude side".to_owned());
        }
    }
    // How inner loops taper is written only where there are none.
    let inner_wire_taper = definition.get("inner_wire_taper").and_then(Value::as_str);
    if extent.contains_key("taper")
        && matches!(inner_wire_taper, Some("same_as_outer" | "unstated"))
        && (thin.is_some()
            || face_profile
            || spatial_profile
            || outside_proof
            || !super::profile::without_inner_loops(ctx, &sketch_id))
    {
        return Err(if inner_wire_taper == Some("unstated") {
            "its taper does not state how inner loops taper, and its profile is not proven to have none; this is not supported yet"
        } else {
            "extrude draft with inner wires tapering as the outer wire is not supported yet"
        }
        .to_owned());
    }
    if surface && (thin.is_some() || extent.contains_key("taper") || face_profile) {
        return Err(
            "sheet extrudes with thin walls, draft, or a body-face profile are not supported yet"
                .to_owned(),
        );
    }
    let operation = first_body(operation(definition.get("op"))?, ctx);
    // A Solid Edge part that ends as one body keeps every copy of its first protrusion in that
    // body, so a cut through every body cuts the source's one.
    let one_body = feature
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.starts_with("solidedge:"))
        && ctx.arena("bodies").len() == 1;
    let sole_unnamed_seed = |preceding: &[Value]| unnamed_seed(preceding, one_body);
    if operation == "cut"
        && extent.get("through_all").and_then(Value::as_bool) == Some(true)
        && ctx.named_bodies.is_empty()
        && (ctx.target_version < crate::SolidCraftVersion::V0_50_0
            || ctx.generated_bodies.is_empty())
    {
        // Keep the generated-body gate above independent of the newer exception:
        // a sole unnamed seed has no captured result identity to bind. Stored result
        // bodies that did not resolve to one generated body (for example two bodies
        // from the seed) leave the target ambiguous, so the refusal stays.
        if !(ctx.target_version >= crate::SolidCraftVersion::V0_52_0
            && ctx.arena("feature_result_topologies").is_empty()
            && sole_unnamed_seed(preceding))
        {
            // A row that only names a target states no result, so it leaves nothing ambiguous.
            let results = ctx.arena("feature_result_topologies");
            let targets_only =
                results.iter().all(only_names_a_target) && sole_unnamed_seed(preceding);
            sole_target_cut(targets_only, results.is_empty(), ctx.target_version)?;
        }
    }
    let end = end_of_sweep(definition, &extent, &sketch, start_height, forward)
        .filter(|_| !slanted_start);
    if surface && operation != "new_body" {
        return Err("sheet extrude boolean operations are not supported yet".to_owned());
    }
    // A list of the steps that made the bodies was followed through the timeline by the
    // projection; the record's own list is not read again.
    let targets = match named_step_targets(feature, definition, ctx, operation)? {
        Some(named) => Some(named),
        None => {
            // A record whose targets are unread or opaque leaves the projected list to decide
            // below, and a list it cannot resolve refuses the extrude. Do not fall back to
            // writing no targets there: SolidCraft would then combine with every body it meets.
            // A typed thin extrusion refuses targets it cannot resolve, as it refused every named
            // target before. Other extrudes keep combining with the bodies they meet, as before.
            let targets = match stored_targets(feature, ctx) {
                // A list proven to be the whole input is the join's mapping, without names.
                _ if operation == "new_body" || every_input_body => None,
                Ok(targets) => targets,
                Err(_) if matches!(scoped_targets, Ok(Some(_))) => None,
                Err(why) => {
                    return Err(format!(
                        "its target bodies are not resolved: {why}; an extrude that combines with only some bodies needs them, so it is not supported yet"
                    ))
                }
            };
            if targets.is_some()
                && !crate::VersionGate::StoredBodyTargets.supported(ctx.target_version)
            {
                return Err("an extrude that combines with only some bodies needs SolidCraft 0.69 or newer to name them; kept the final geometry".to_owned());
            }
            // One Boolean has one target list: the typed one, else the projected one.
            match targets {
                Some(typed) => Some(typed),
                None => scoped_targets?,
            }
        }
    };
    let body_names = body_names(feature, ctx, operation);
    if !surface && !face_profile && thin.is_none() {
        let proven = match (operation, end) {
            ("new_body", Some(end)) => {
                // A point selector can name one side of a divided loop; its emitted
                // boundary is established by replay rather than the carrier outline.
                ctx.profile_exact = matches!(
                    profiles.get("type").and_then(Value::as_str),
                    Some("all" | "curves")
                ) && super::cap::feature_exact(feature, reference, ctx, &end)
                    .unwrap_or(false);
                if ctx.sole_builder {
                    match super::cap::check(reference, ctx, &end) {
                        Ok(proven) => proven || ctx.profile_exact,
                        Err(reason) => {
                            ctx.profile_mismatch = true;
                            return Err(reason);
                        }
                    }
                } else {
                    ctx.profile_exact
                }
            }
            _ => false,
        };
        ctx.profile_unverified = !proven;
    }

    if translated_start {
        let source = ctx
            .extra
            .iter()
            .chain(preceding.iter())
            .find(|row| row.get("id").and_then(Value::as_u64) == Some(sketch_feature))
            .ok_or("the drafted extrude's start profile sketch is missing")?;
        let mut helper = translated_start_profile(source, &sketch, start_height)?;
        let helper_id = ctx.id();
        let fields = helper
            .as_object_mut()
            .ok_or("the start profile sketch is missing")?;
        fields.insert("id".to_owned(), json!(helper_id));
        fields.insert(
            "name".to_owned(),
            json!(format!(
                "{} start profile",
                name(feature).unwrap_or("Extrude")
            )),
        );
        fields.insert(START_PROFILE.to_owned(), json!(true));
        ctx.extra.push(helper);
        sketch_feature = helper_id;
        // The helper's plane is now the untapered section, and the stated blind
        // length begins there. Neither From nor an additional offset remains.
        extent.remove("from");
        extent.remove("start_offset");
    }
    let id = ctx.id();
    ctx.builds = true;
    let mut out = json!({
        "id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Extrude{id}")),
        "type": if surface { "surface_extrude" } else { "extrude" },
        "suppressed": false,
        "sketch": sketch_feature,
        "profiles": profiles,
        "extent": extent,
        "operation": operation,
    });
    if let Some(samples) = result_samples {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(RESULT_SAMPLES.to_owned(), json!(samples));
        }
    }
    if surface {
        if let Some(fields) = out.as_object_mut() {
            fields.remove("operation");
        }
    }
    if surface
        && (reference
            .and_then(|r| r.get("kind"))
            .and_then(Value::as_str)
            == Some("sketch")
            || super::profile::profile_count(ctx, &sketch_id) == 0)
    {
        if reference
            .and_then(|r| r.get("kind"))
            .and_then(Value::as_str)
            != Some("sketch")
        {
            return Err("sheet extrudes of selected open curves are not supported yet; the decoded profile must identify the whole sketch".to_owned());
        }
        let curves: Vec<String> = ctx
            .arena("sketch_entities")
            .iter()
            .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch_id.as_str()))
            .filter(|row| row.get("construction").and_then(Value::as_bool) != Some(true))
            .filter_map(|row| row.get("id").and_then(Value::as_str))
            .filter_map(|id| sketch.curve(id))
            .flat_map(|curve| curve.ids())
            .collect();
        if curves.is_empty() {
            return Err("sheet extrude has no decoded drawable profile curves; reading its source curves is not supported yet".to_owned());
        }
        if let Some(fields) = out.as_object_mut() {
            fields.remove("profiles");
            fields.insert("curves".to_owned(), json!(curves));
        }
    }
    if outside_proof {
        let targets = definition
            .get("targets")
            .filter(|selection| !selection.is_null())
            // Unnamed targets cannot show that the cut takes every body; other proofs still can.
            .map(|selection| {
                super::modify::body_names(feature, selection, ctx).unwrap_or_default()
            });
        if let Some(fields) = out.as_object_mut() {
            fields.insert(OUTSIDE_RESULT.to_owned(), Value::Bool(true));
            if let Some(targets) = targets {
                fields.insert(OUTSIDE_TARGETS.to_owned(), json!(targets));
            }
            if let Some(bounds) = outside_bounds {
                fields.insert(OUTSIDE_BOUNDS.to_owned(), bounds);
            }
            fields.insert(SHAPE_RESULT.to_owned(), Value::Bool(true));
        }
        ctx.blends.push(result_only());
    }
    if closing_over_removed {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(EARLIER_REMOVAL.to_owned(), Value::Bool(true));
        }
    }
    if axial_reduced {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(AXIAL_NOTE.to_owned(), Value::Bool(true));
        }
    }
    if let Some(kind) = curved_offset {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(SHAPE_RESULT.to_owned(), Value::Bool(true));
            fields.insert(CURVED_OFFSET_RESULT.to_owned(), kind);
        }
    }
    if reduced {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(SHAPE_RESULT.to_owned(), Value::Bool(true));
        }
    }
    if face_profile
        && preceding
            .iter()
            .any(|feature| feature.get("type").and_then(Value::as_str) == Some("import"))
    {
        if let Some(fields) = out.as_object_mut() {
            fields.insert(BASE_FACE_RESULT.to_owned(), Value::Bool(true));
            if let Some(length) = blind_join_length(definition, &extent, operation, forward) {
                fields.insert(BASE_FACE_LENGTH.to_owned(), json!(length));
            }
        }
    }
    // A later step can name a face of this body that the source stores no model for.
    if operation == "new_body" && !surface && !face_profile && thin.is_none() {
        let selected = reference.and_then(|profile| {
            let value = profile.get("value")?;
            match profile.get("kind")?.as_str()? {
                "sketch" => Some(None),
                "sketch_profiles" => value
                    .get("profiles")?
                    .as_array()?
                    .iter()
                    .map(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()))
                    .collect::<Option<Vec<_>>>()
                    .map(Some),
                _ => None,
            }
        });
        let source = feature.get("id").and_then(Value::as_str);
        let ends = end.map(|end| (end, start_height)).or_else(|| {
            symmetric_ends(definition, &extent, &sketch, start_height).filter(|_| !slanted_start)
        });
        if let (Some((end, base)), Some(loops), Some(source)) = (ends, selected, source) {
            ctx.swept.insert(
                source.to_owned(),
                super::produced::Swept {
                    end,
                    base,
                    sketch: sketch_id.clone(),
                    loops,
                },
            );
        }
    }
    if let Some(thin) = thin {
        ctx.wall_sides_unknown = thin.prove_sides;
        if let Some(fields) = out.as_object_mut() {
            fields.insert("thin".to_owned(), thin.thin);
        }
    }
    if let (Some(names), Some(fields)) = (body_names, out.as_object_mut()) {
        fields.insert("body_names".to_owned(), json!(names));
    }
    if let (Some(targets), Some(fields)) = (targets, out.as_object_mut()) {
        fields.insert("targets".to_owned(), json!(targets));
    }
    Ok(out)
}

/// Most target bodies one Boolean names that are resolved.
const MAX_TARGETS: usize = 256;

/// The bodies an extrude's typed design record says its Boolean combines with. `Ok(None)`
/// when the record states no selection to resolve: no record, a new body, no targets, all
/// bodies, or a selection cadmpeg did not read or gave only as native picks (opaque, so not
/// interpreted; a thin extrusion refuses them). A pick resolves only as an earlier feature's
/// named CADIR body or as the one body an earlier feature made; a body pick that resolves to
/// no unique named body is an error.
pub(super) fn stored_targets(
    feature: &Value,
    ctx: &Context,
) -> Result<Option<Vec<String>>, String> {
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
    let (Some(record), None) = (records.next(), records.next()) else {
        return Ok(None);
    };
    let Some(boolean) = record.pointer("/definition/operation/value/output/boolean") else {
        return Ok(None);
    };
    if boolean.get("kind").and_then(Value::as_str) != Some("apply") {
        return Ok(None);
    }
    let Some(targets) = boolean.get("targets") else {
        return Ok(None);
    };
    match targets.get("kind").and_then(Value::as_str) {
        Some("all") => return Ok(None),
        Some("selected") => {}
        _ => return Err("its target selection is malformed".to_owned()),
    }
    if targets
        .pointer("/at/kind")
        .and_then(Value::as_str)
        .is_some_and(|at| at != "input")
    {
        return Err("its target bodies are picked in another state than its input".to_owned());
    }
    let picks = match targets.pointer("/picks/kind").and_then(Value::as_str) {
        Some("unread") => return Ok(None),
        Some("named") => targets
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .ok_or("its target selection is malformed")?,
        Some("rule") => return Err("a rule-based target selection is not supported yet".to_owned()),
        _ => return Err("its target selection is malformed".to_owned()),
    };
    if picks.is_empty() {
        return Err("it selects no target bodies".to_owned());
    }
    if !picks.iter().all(names_a_body) {
        return Ok(None);
    }
    if picks.len() > MAX_TARGETS {
        return Err(format!("it selects more than {MAX_TARGETS} target bodies"));
    }
    let mut ids = Vec::new();
    for pick in picks {
        let body = target_body(pick, ctx)?;
        if ids.contains(&body) {
            return Err("it selects one body twice".to_owned());
        }
        ids.push(body);
    }
    let selection = json!({"kind": "bodies", "value": ids});
    super::modify::body_names(feature, &selection, ctx).map(Some)
}

/// Whether a target pick names a body in a form [`stored_targets`] resolves: a body generated
/// by a feature, or a feature's result.
pub(super) fn names_a_body(pick: &Value) -> bool {
    let Some(target) = pick.get("target") else {
        return false;
    };
    let value = target.get("value");
    match target.get("kind").and_then(Value::as_str) {
        Some("entity") => {
            value.and_then(|v| v.get("kind")).and_then(Value::as_str) == Some("generated")
                && value
                    .and_then(|v| v.pointer("/value/kind"))
                    .and_then(Value::as_str)
                    == Some("body")
        }
        Some("feature_result") => true,
        _ => false,
    }
}

/// The CADIR body id one target pick names.
fn target_body(pick: &Value, ctx: &Context) -> Result<String, String> {
    let target = pick.get("target").ok_or("its target pick is malformed")?;
    let value = target.get("value");
    let made_by = match target.get("kind").and_then(Value::as_str) {
        // A body generated by a feature, by structured name.
        Some("entity")
            if value.and_then(|v| v.get("kind")).and_then(Value::as_str) == Some("generated")
                && value
                    .and_then(|v| v.pointer("/value/kind"))
                    .and_then(Value::as_str)
                    == Some("body") =>
        {
            value.and_then(|v| v.pointer("/value/feature"))
        }
        Some("feature_result") => value,
        _ => return Err("a target pick does not name a body".to_owned()),
    };
    let feature = made_by
        .and_then(Value::as_str)
        .ok_or("its target pick is malformed")?;
    let outputs = ctx
        .row("features", feature)
        .and_then(|row| row.get("outputs"))
        .and_then(Value::as_array)
        .ok_or("a target body's feature states no output body")?;
    match outputs.as_slice() {
        [body] => body
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "a target body's feature output is malformed".to_owned()),
        _ => Err("a target body's feature does not make exactly one body".to_owned()),
    }
}

/// A through-all cut of the sole unnamed body, where the result rows only name targets
/// (`targets_only`): taken from 0.69, and below it refused with that release where a row is all
/// that stands in the way.
fn sole_target_cut(
    targets_only: bool,
    no_rows: bool,
    target: crate::SolidCraftVersion,
) -> Result<(), String> {
    if targets_only && target >= crate::SolidCraftVersion::V0_69_0 {
        return Ok(());
    }
    if targets_only && !no_rows {
        return Err("its through-all cut has no earlier named body; cutting the only body before it needs SolidCraft 0.69 or newer".to_owned());
    }
    Err(
        "its through-all cut has no earlier named body; resolve its body-producing feature first"
            .to_owned(),
    )
}

/// Whether a result row states no stored result, only that a later step names the body of
/// this one as its target.
fn only_names_a_target(row: &Value) -> bool {
    row.get("named_by_target").and_then(Value::as_bool) == Some(true)
}

/// The names of the bodies an extrude changes, when the design states that it changes only
/// some of the bodies before it.
fn named_step_targets(
    feature: &Value,
    definition: &Value,
    ctx: &Context,
    operation: &str,
) -> Result<Option<Vec<String>>, String> {
    let Some(selection) = definition.get("scoped_targets") else {
        return Ok(None);
    };
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err("it changes only some of the bodies before it, which needs SolidCraft 0.69 or newer; choose a newer target to keep this feature editable".into());
    }
    if operation == "new_body" {
        return Err("a new body with target bodies is not supported yet".into());
    }
    // The checks of these cuts compare a region with every body before the cut.
    if cuts_a_region(definition) {
        return Err("an open profile or outside cut of only some of the bodies before it is not supported yet".into());
    }
    super::modify::body_names(feature, selection, ctx)
        .map(Some)
        .map_err(|reason| format!("its target bodies could not be mapped: {reason}"))
}

/// The length of a blind one-sided join that runs from the profile's own plane along the profile
/// normal without a draft.
fn blind_join_length(
    definition: &Value,
    extent: &Map<String, Value>,
    operation: &str,
    forward: bool,
) -> Option<f64> {
    if operation != "join"
        || !forward
        || extent.contains_key("taper")
        || extent.contains_key("draft")
        || extent.contains_key("start_offset")
        || extent.contains_key("from")
    {
        return None;
    }
    let side = definition.pointer("/extent/side")?;
    if definition.pointer("/extent/kind")?.as_str()? != "one_sided"
        || side.pointer("/termination/kind")?.as_str()? != "blind"
        || number(side.get("draft")).is_some_and(|draft| draft != 0.0)
    {
        return None;
    }
    number(side.pointer("/termination/length")).filter(|length| *length > 0.0)
}

/// Only split cases the single-feature writer previously refused. Keep all existing
/// one-feature extents byte-for-byte unchanged.
fn split_extent(definition: &Value, forward: bool) -> bool {
    if definition.pointer("/extent/kind").and_then(Value::as_str) != Some("two_sided") {
        return false;
    }
    let first = definition
        .pointer("/extent/first/termination/kind")
        .and_then(Value::as_str);
    let second = definition
        .pointer("/extent/second/termination/kind")
        .and_then(Value::as_str);
    first == Some("through_next")
        || second == Some("through_next")
        || (first != Some("blind") && second != Some("blind"))
        || (if forward { second } else { first }) == Some("through_all")
}

/// Whether the extrude cuts a region closed by a helper boundary around the body.
pub(super) fn cuts_a_region(definition: &Value) -> bool {
    definition.get("open_side").is_some() || cuts_outside(definition)
}

/// Whether the extrude states that it cuts everything outside its profile.
pub(super) fn cuts_outside(definition: &Value) -> bool {
    definition.get("outside").is_some_and(|value| {
        !value.is_null()
            && value != &json!(false)
            && value != &json!({"kind":"literal","value":false})
    })
}

/// A union of opposite sweeps distributes over join and cut, but not intersection:
/// successive intersections would retain only their common sketch plane.
fn map_split(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    let op = operation(definition.get("op"))?;
    if op == "intersect" {
        return Err("a two-sided non-blind intersection is not supported yet: successive intersections cannot retain the union of both sides".to_owned());
    }
    if definition.get("solid").and_then(Value::as_bool) == Some(false) {
        return Err("a two-sided non-blind sheet extrude is not supported yet: its two sheets cannot be joined as a solid".to_owned());
    }
    let mut first = definition.clone();
    let mut second = definition.clone();
    let first_fields = first
        .as_object_mut()
        .ok_or("its extrude definition is malformed")?;
    first_fields.insert(
        "extent".to_owned(),
        json!({"kind":"one_sided", "side":definition.pointer("/extent/first")}),
    );
    let second_fields = second
        .as_object_mut()
        .ok_or("its extrude definition is malformed")?;
    second_fields.insert(
        "extent".to_owned(),
        json!({"kind":"one_sided", "side":definition.pointer("/extent/second")}),
    );
    // Resolve explicit vectors too, using the same normal as the ordinary mapper.
    let direction = definition
        .get("direction")
        .cloned()
        .unwrap_or(json!({"kind":"profile_normal"}));
    let opposite = match direction.get("kind").and_then(Value::as_str) {
        None | Some("profile_normal") => json!({"kind":"reversed_profile_normal"}),
        Some("reversed_profile_normal") => json!({"kind":"profile_normal"}),
        Some("explicit") => {
            let vector = v3(direction.get("vector")).ok_or("its direction is malformed")?;
            let [x, y, z] = vector.map(|v| -v);
            json!({"kind":"explicit", "vector":{"x":x,"y":y,"z":z}})
        }
        _ => return Err("its extrude direction is not supported yet".to_owned()),
    };
    second_fields.insert("direction".to_owned(), opposite);
    if definition.pointer("/start/kind").and_then(Value::as_str) == Some("from_face") {
        if let Some(offset) = number(definition.pointer("/start/offset")) {
            if let Some(value) = second.pointer_mut("/start/offset") {
                *value = json!(-offset);
            }
        }
    }
    // SplitTwoSidedExtrude targets all have scoped body selection.
    let earlier_bodies = ctx.builds;
    let earlier_proofs = ctx.blends.len();
    let mut a = map(feature, &first, ctx, preceding)?;
    let first_proofs = earlier_proofs..ctx.blends.len();
    if op == "new_body" && earlier_bodies && a.get("body_names").is_none() {
        return Err("a two-sided non-blind new-body extrude cannot resolve its first side's body for the second side to join".to_owned());
    }
    if a.get("operation").and_then(Value::as_str) == Some("new_body") {
        second
            .as_object_mut()
            .ok_or("its extrude definition is malformed")?
            .insert("op".to_owned(), json!("join"));
    }
    let mut b = map(feature, &second, ctx, preceding)?;
    // Neither side alone says where the feature ends.
    for half in [&mut a, &mut b] {
        if let Some(fields) = half.as_object_mut() {
            fields.remove(BASE_FACE_LENGTH);
        }
    }
    // Each half's region is checked, and enlarged when needed, against its own input body,
    // so the halves of such a cut never share one.
    if let Some(fields) = b.as_object_mut().filter(|_| !cuts_a_region(definition)) {
        for key in ["sketch", "profiles"] {
            if let Some(value) = a.get(key) {
                fields.insert(key.to_owned(), value.clone());
            }
        }
    }
    if a.get("operation").and_then(Value::as_str) == Some("new_body") {
        if let Some(names) = a.get("body_names") {
            if let Some(fields) = b.as_object_mut() {
                fields.insert("targets".to_owned(), names.clone());
            }
        }
    }
    // The source's result is the one after both sides, so the last feature carries the check.
    let first_offset = a
        .as_object_mut()
        .and_then(|fields| fields.remove(CURVED_OFFSET_RESULT));
    if let (Some(kind), Some(fields)) = (first_offset, b.as_object_mut()) {
        fields.insert(SHAPE_RESULT.to_owned(), Value::Bool(true));
        fields.insert(CURVED_OFFSET_RESULT.to_owned(), kind);
        if let Some(first) = a.as_object_mut() {
            first.remove(SHAPE_RESULT);
        }
    }
    if let Some(fields) = a.as_object_mut() {
        let label = name(feature).unwrap_or("Extrude");
        fields.insert("name".to_owned(), json!(format!("{label} (first side)")));
    }
    let first_next = definition
        .pointer("/extent/first/termination/kind")
        .and_then(Value::as_str)
        == Some("through_next");
    if cuts_a_region(definition) || first_next {
        prove_first_side(&mut a, &mut b, ctx, first_proofs);
    }
    // The final feature keeps the source name and body identity. Face selections use
    // geometric points on that body, so both halves remain available to later picks.
    ctx.extra.push(a);
    Ok(b)
}

/// Proves the first half of a split extrude on the body before it, not on the body it leaves.
/// The source states a result only after both halves: the second half carries that check.
fn prove_first_side(
    a: &mut Value,
    b: &mut Value,
    ctx: &mut Context,
    proofs: std::ops::Range<usize>,
) {
    prove_next_extra(ctx, proofs);
    let (Some(first), Some(second)) = (a.as_object_mut(), b.as_object_mut()) else {
        return;
    };
    if first.contains_key(OUTSIDE_RESULT) {
        // No result is recorded between the halves: the region must hold the input body.
        first.insert(SHAPE_RESULT.to_owned(), Value::Bool(false));
    } else if first.remove(SHAPE_RESULT).is_some() && !second.contains_key(SHAPE_RESULT) {
        second.insert(SHAPE_RESULT.to_owned(), Value::Bool(true));
        second.insert(SPLIT_RESULT.to_owned(), Value::Bool(true));
        ctx.blends.push(result_only());
    }
}

/// Gives `proofs` to the feature that is written to `ctx.extra` next, so that they run on the
/// body before that feature and not on the body before the last one of the source step.
pub(super) fn prove_next_extra(ctx: &mut Context, proofs: std::ops::Range<usize>) {
    let at = ctx.extra.len();
    for pending in ctx
        .blends
        .iter_mut()
        .skip(proofs.start)
        .take(proofs.len())
        .filter(|pending| pending.extra.is_none())
    {
        pending.extra = Some(at);
    }
}

/// A pending proof with no input edge or face: only the feature's result is checked.
pub(super) fn result_only() -> super::blend::Pending {
    super::blend::Pending {
        feature: 0,
        outcome: 0,
        subject: String::new(),
        edges: Vec::new(),
        named_edges: Vec::new(),
        carriers: Vec::new(),
        angle_chamfer: false,
        offset_chamfer: false,
        curvature: false,
        square_faces: false,
        unequal: None,
        face: None,
        extra: None,
        trimmed: false,
        path: false,
        chain: false,
    }
}

/// Prove that every written solid operation acts on the sole original seed.
/// Datums are resolved separately and add no written timeline feature. With `one_body`, the
/// source keeps the copies of that seed in its one body, so repeating the seed is allowed.
fn unnamed_seed(preceding: &[Value], one_body: bool) -> bool {
    let mut seeded = false;
    for (index, feature) in preceding.iter().enumerate() {
        match feature.get("type").and_then(Value::as_str) {
            Some("sketch") => continue,
            Some("extrude" | "revolve") => match feature.get("operation").and_then(Value::as_str) {
                Some("new_body") if !seeded => seeded = true,
                Some("join" | "cut" | "intersect") if seeded => {}
                _ => return false,
            },
            // A sheet-metal base or contour flange always makes a body of its own, so it
            // states no operation.
            Some("sheet_base" | "sheet_contour") if !seeded => seeded = true,
            Some("hole" | "fillet" | "chamfer") if seeded => {}
            Some("pattern" | "mirror") if seeded => {
                // Body patterns and patterns of a new-body feature add bodies.
                if feature.get("bodies").is_some() {
                    return false;
                }
                let Some(seeds) = feature.get("features").and_then(Value::as_array) else {
                    return false;
                };
                if seeds.is_empty()
                    || !seeds.iter().all(|seed| {
                        let Some(name) = seed.as_str() else {
                            return false;
                        };
                        let mut matches = preceding.iter().take(index).filter(|candidate| {
                            candidate.get("name").and_then(Value::as_str) == Some(name)
                        });
                        let Some(candidate) = matches.next() else {
                            return false;
                        };
                        matches.next().is_none()
                            && (repeat_preserves_body(candidate)
                                || one_body && opens_body(candidate))
                    })
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    seeded
}

fn opens_body(feature: &Value) -> bool {
    matches!(
        feature.get("type").and_then(Value::as_str),
        Some("extrude" | "revolve")
    ) && feature.get("operation").and_then(Value::as_str) == Some("new_body")
}

fn repeat_preserves_body(feature: &Value) -> bool {
    match feature.get("type").and_then(Value::as_str) {
        // A blend repeated on other edges changes the bodies that hold them and makes none.
        Some("hole" | "fillet" | "chamfer") => true,
        Some("extrude" | "revolve") => matches!(
            feature.get("operation").and_then(Value::as_str),
            Some("join" | "cut")
        ),
        _ => false,
    }
}

/// Reduce a parallel object start to SolidCraft's profile-normal start offset.
fn object_start_height(
    point: [f64; 3],
    normal: [f64; 3],
    profile_origin: [f64; 3],
    profile_normal: [f64; 3],
    offset: f64,
    forward: bool,
) -> Result<f64, String> {
    if dot(normal, profile_normal).abs() < ALONG_NORMAL {
        return Err(
            "an object start plane not parallel to the extrude profile is not supported yet".into(),
        );
    }
    let height: f64 = point
        .iter()
        .zip(profile_origin)
        .zip(profile_normal)
        .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
        .sum();
    let height = height + if forward { offset } else { -offset };
    if !height.is_finite() {
        return Err("its object start offset is too large; not supported yet".into());
    }
    Ok(height)
}

pub(super) fn coincident_face_start(definition: &Value) -> bool {
    if definition.pointer("/start/kind").and_then(Value::as_str) != Some("from_face")
        || definition
            .pointer("/start/offset")
            .is_some_and(|offset| number(Some(offset)) != Some(0.0))
    {
        return false;
    }
    let profile = definition.get("profile").map(super::profile::planar);
    let Some(profile) = profile
        .filter(|profile| profile.get("kind").and_then(Value::as_str) == Some("historical_faces"))
    else {
        return false;
    };
    let Some(start) = definition
        .pointer("/start/face")
        .filter(|face| face.get("kind").and_then(Value::as_str) == Some("historical"))
    else {
        return false;
    };
    let same = |key: &str| {
        profile
            .get("value")
            .and_then(|value| value.get(key))
            .is_some_and(|value| Some(value) == start.get("value").and_then(|value| value.get(key)))
    };
    same("state") && same("faces")
}

/// Where a one-sided blind sweep of `definition` ends, for the cap proof. `None` for every
/// other extent (drafted, symmetric, two-sided, to an object, through all).
fn end_of_sweep(
    definition: &Value,
    extent: &Map<String, Value>,
    sketch: &super::sketch::Mapped,
    start_height: f64,
    forward: bool,
) -> Option<super::cap::End> {
    if extent.contains_key("taper") || extent.contains_key("draft") {
        return None;
    }
    let side = definition.pointer("/extent/side")?;
    if definition.pointer("/extent/kind")?.as_str()? != "one_sided"
        || side.pointer("/termination/kind")?.as_str()? != "blind"
        || number(side.get("draft")).is_some_and(|draft| draft != 0.0)
    {
        return None;
    }
    let length = number(side.pointer("/termination/length"))?;
    if length <= 0.0 {
        return None;
    }
    let travel = if forward { 1.0 } else { -1.0 };
    Some(super::cap::End {
        origin: sketch.origin,
        normal: sketch.normal,
        x: sketch.x_dir,
        y: sketch.y_dir,
        height: start_height + travel * length,
        travel,
    })
}

/// Where a blind symmetric sweep of `definition` ends: its far end and the height of its
/// near one, half its total length to each side of the start.
fn symmetric_ends(
    definition: &Value,
    extent: &Map<String, Value>,
    sketch: &super::sketch::Mapped,
    start_height: f64,
) -> Option<(super::cap::End, f64)> {
    if extent.contains_key("taper") || extent.contains_key("draft") {
        return None;
    }
    let side = definition.pointer("/extent/side")?;
    if definition.pointer("/extent/kind")?.as_str()? != "symmetric"
        || side.pointer("/termination/kind")?.as_str()? != "blind"
        || number(side.get("draft")).is_some_and(|draft| draft != 0.0)
    {
        return None;
    }
    let half = number(side.pointer("/termination/length"))? / 2.0;
    if half <= 0.0 {
        return None;
    }
    let end = super::cap::End {
        origin: sketch.origin,
        normal: sketch.normal,
        x: sketch.x_dir,
        y: sketch.y_dir,
        height: start_height + half,
        travel: 1.0,
    };
    Some((end, start_height - half))
}

/// The sides an extent can state.
const SIDES: [&str; 3] = ["side", "first", "second"];

/// Why an extrude that ends at a point is not mapped.
const POINT_END: &str = "a to-vertex extrude needs a resolved input vertex position ahead of a start with a known height; native, generated, and historical vertex selections are not mapped yet";

fn ends_at_point(definition: &Value, side: &str) -> bool {
    definition
        .get("extent")
        .and_then(|extent| extent.get(side))
        .and_then(|side| side.pointer("/termination/kind"))
        .and_then(Value::as_str)
        == Some("to_vertex")
}

/// Whether a side of the extrude ends at a point or vertex, resolved or not.
pub(super) fn has_point_end(definition: &Value) -> bool {
    SIDES.iter().any(|side| ends_at_point(definition, side))
}

/// `definition` with each point end as the blind distance from the start to the point, along
/// the sketch `normal`. Refused unless every point is resolved and ahead of the start on its
/// own side, and the start has one known height: the sketch plane or an offset from it.
fn fix_point_ends(
    definition: &Value,
    origin: [f64; 3],
    normal: [f64; 3],
    forward: bool,
) -> Result<Value, String> {
    let start = match definition.pointer("/start/kind").and_then(Value::as_str) {
        None | Some("profile_plane") => 0.0,
        Some("offset_profile_plane") => {
            number(definition.pointer("/start/offset")).ok_or(POINT_END)?
        }
        _ => return Err(POINT_END.to_owned()),
    };
    // One point cannot end both sides of a symmetric extent.
    if definition.pointer("/extent/kind").and_then(Value::as_str) == Some("symmetric") {
        return Err(POINT_END.to_owned());
    }
    let mut fixed = definition.clone();
    for side in SIDES {
        if !ends_at_point(definition, side) {
            continue;
        }
        let termination = fixed
            .get_mut("extent")
            .and_then(|extent| extent.get_mut(side))
            .and_then(|side| side.get_mut("termination"))
            .ok_or(POINT_END)?;
        if termination.pointer("/vertex/kind").and_then(Value::as_str) != Some("point") {
            return Err(POINT_END.to_owned());
        }
        let point = v3(termination.pointer("/vertex/value")).ok_or(POINT_END)?;
        let height: f64 = point
            .iter()
            .zip(origin)
            .zip(normal)
            .map(|((coordinate, origin), normal)| (coordinate - origin) * normal)
            .sum();
        // The second side runs against the first.
        let along = forward != (side == "second");
        let length = if along {
            height - start
        } else {
            start - height
        };
        if !length.is_finite() || length <= 1e-9 {
            return Err(POINT_END.to_owned());
        }
        *termination = json!({"kind": "blind", "length": length});
    }
    Ok(fixed)
}

/// Whether the extrude runs along the sketch normal (`false`: against it).
fn forward(direction: Option<&Value>, normal: [f64; 3]) -> Result<bool, String> {
    let direction = direction.unwrap_or(&Value::Null);
    match direction.get("kind").and_then(Value::as_str) {
        None | Some("profile_normal") => Ok(true),
        Some("reversed_profile_normal") => Ok(false),
        Some("explicit") => {
            let vector = v3(direction.get("vector"))
                .and_then(unit)
                .ok_or("its direction is malformed")?;
            let cos = dot(vector, normal);
            if cos >= ALONG_NORMAL {
                Ok(true)
            } else if cos <= -ALONG_NORMAL {
                Ok(false)
            } else {
                Err("an extrude oblique to its sketch is not mapped yet".to_owned())
            }
        }
        Some(other) => Err(format!("its direction is {other}")),
    }
}

/// The SolidCraft extent, with `forward` saying which way the first side runs.
fn extent(
    feature: &Value,
    extent: Option<&Value>,
    forward: bool,
    ctx: &mut Context,
    normal: [f64; 3],
) -> Result<Map<String, Value>, String> {
    let extent = extent.ok_or("it has no extent")?;
    let way = if forward { "positive" } else { "negative" };
    let mut out = Map::new();
    let travel = if forward { normal } else { normal.map(|v| -v) };
    match extent.get("kind").and_then(Value::as_str) {
        Some("one_sided") => {
            let side = side(feature, extent.get("side"), ctx, normal, travel)?;
            out.insert("direction".to_owned(), json!(way));
            put(&mut out, side, "distance");
        }
        Some("symmetric") => {
            let side = side(feature, extent.get("side"), ctx, normal, travel)?;
            if matches!(
                side,
                Side::ToObject(..) | Side::ToCurvedObject(..) | Side::ToPlane(..)
            ) {
                return Err("a symmetric extrude to an object is not supported yet".to_owned());
            }
            out.insert("direction".to_owned(), json!("symmetric"));
            out.insert("convention".to_owned(), json!("total_distance"));
            put(&mut out, side, "distance");
        }
        Some("two_sided") if same_side_span(Some(extent), forward)?.is_some() => {
            let (low, high) = same_side_span(Some(extent), forward)?.unwrap_or_default();
            // Both ends lie on one side of the sketch plane, so there is no slab on the other
            // side for `distance2` to describe (SolidCraft keeps it a positive length against
            // the normal). The solid is the slab between the two ends: start it at the near
            // end with a start offset along the normal, and sweep one way to the far end.
            out.insert("direction".to_owned(), json!("positive"));
            out.insert("start_offset".to_owned(), json!(mm(low)));
            out.insert("distance".to_owned(), json!(mm(high - low)));
        }
        Some("two_sided") => {
            let first = side(feature, extent.get("first"), ctx, normal, travel)?;
            let second = side(
                feature,
                extent.get("second"),
                ctx,
                normal,
                travel.map(|v| -v),
            )?;
            // SolidCraft stores distance2 against the normal, regardless of direction.
            let (positive, negative) = if forward {
                (first, second)
            } else {
                (second, first)
            };
            // SolidCraft has one non-blind end. A To Object end sets the side of the first
            // travel, and `distance2` runs the other way, so an object end against the normal
            // becomes the first side, run negative.
            match (positive, negative) {
                (positive, Side::Blind(negative)) => {
                    out.insert("direction".to_owned(), json!("positive"));
                    put(&mut out, positive, "distance");
                    out.insert("distance2".to_owned(), json!(mm(negative)));
                }
                (Side::Blind(_), Side::ThroughAll) => {
                    return Err(
                        "a two-sided extrude running through all against the sketch normal is \
                         not supported yet"
                            .to_owned(),
                    )
                }
                (Side::Blind(positive), negative) => {
                    out.insert("direction".to_owned(), json!("negative"));
                    put(&mut out, negative, "distance");
                    out.insert("distance2".to_owned(), json!(mm(positive)));
                }
                _ => {
                    return Err(
                        "a two-sided extrude whose ends both reach an object or run through all \
                         is not supported yet: SolidCraft gives only one side a non-blind end"
                            .to_owned(),
                    )
                }
            }
        }
        Some(other) => return Err(format!("its extent is {other}")),
        None => return Err("its extent is malformed".to_owned()),
    }
    let draft = |key: &str| {
        extent
            .get(key)
            .and_then(|side| number(side.get("draft")))
            .unwrap_or(0.0)
    };
    let kind = extent.get("kind").and_then(Value::as_str);
    let (first, second) = if kind == Some("two_sided") {
        (draft("first"), draft("second"))
    } else {
        (draft("side"), 0.0)
    };
    if first != 0.0 || second != 0.0 {
        if kind != Some("one_sided")
            && (!crate::VersionGate::MultiSideTaper.supported(ctx.target_version)
                || same_side_span(Some(extent), forward)?.is_some())
        {
            return Err(
                "draft on a symmetric or two-sided extrude is not supported yet".to_owned(),
            );
        }
        // Both angles are outward along their own travel, even against the normal.
        // A missing source draft is zero; write taper2 explicitly so SolidCraft's
        // default (the first taper) cannot introduce draft on an undrafted side.
        let (first, second) = if kind == Some("two_sided")
            && ((out.get("direction").and_then(Value::as_str) == Some("positive")) != forward)
        {
            (second, first)
        } else {
            (first, second)
        };
        out.insert(
            "taper".to_owned(),
            json!(format!("{} deg", first.to_degrees())),
        );
        if kind == Some("two_sided") {
            out.insert(
                "taper2".to_owned(),
                json!(format!("{} deg", second.to_degrees())),
            );
        }
    }
    Ok(out)
}

/// Validate the one prescribed construction against this source checkpoint,
/// never against a later state and never by trying other draft conventions.
fn start_result_samples(feature: &Value, ctx: &Context) -> Result<Vec<Value>, String> {
    let mut states: Vec<&Value> = ctx
        .arena("feature_result_topologies")
        .iter()
        .filter(|state| {
            state.get("output_of") == feature.get("id")
                && dutchman_core::state_parts::list(ctx.model, state, "edge_geometry")
                    .is_some_and(|edges| !edges.is_empty())
        })
        .collect();
    if states.is_empty() {
        let ordinal = feature
            .get("ordinal")
            .and_then(Value::as_u64)
            .ok_or("the extrusion's source ordinal is missing")?;
        if let Some(next) = ctx
            .arena("features")
            .iter()
            .filter(|row| {
                row.get("ordinal")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n > ordinal)
            })
            .min_by_key(|row| row.get("ordinal").and_then(Value::as_u64))
        {
            if ctx
                .arena("features")
                .iter()
                .filter(|row| row.get("ordinal") == next.get("ordinal"))
                .count()
                != 1
            {
                return Err("the extrusion's next source checkpoint is not unique".to_owned());
            }
            states = ctx
                .arena("feature_input_topologies")
                .iter()
                .filter(|state| state.get("input_of") == next.get("id"))
                .collect();
        }
    }
    let [state] = states.as_slice() else {
        return Err("a displaced extrusion start is not supported yet without one stored source result edge checkpoint".to_owned());
    };
    let state = ctx.whole(state);
    let state: &Value = &state;
    let edges = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .filter(|edges| !edges.is_empty() && edges.len() <= 10_000)
        .ok_or("a displaced extrusion start needs 1 to 10000 stored source result edges")?;
    let mut samples = Vec::new();
    for edge in edges {
        for key in ["start", "interior", "end"] {
            let sample = edge
                .get(key)
                .filter(|sample| v3(Some(sample)).is_some())
                .ok_or("the extrusion's stored result edge samples are incomplete")?;
            samples.push(sample.clone());
        }
    }
    Ok(samples)
}

/// A displaced parallel start needs a translated untapered section. Negative
/// taper remains inward along travel; its sign is independent of that translation.
fn taper_start(
    extent: &Map<String, Value>,
    start_height: f64,
    slanted: bool,
) -> Result<bool, String> {
    let tapered = extent.contains_key("taper") || extent.contains_key("taper2");
    if tapered && slanted {
        return Err("extrude draft from a slanted start is not supported yet: its untapered section cannot be projected onto one parallel start plane; keep the original geometry".to_owned());
    }
    Ok(tapered && start_height.abs() > 1e-9)
}

/// Copy the exact emitted 2D geometry onto a parallel plane. Local curve IDs and
/// construction flags stay unchanged, so the existing region selection still
/// names the same loops. External links cannot be frozen this way.
fn translated_start_profile(
    source: &Value,
    sketch: &super::sketch::Mapped,
    height: f64,
) -> Result<Value, String> {
    if source.get("type").and_then(Value::as_str) != Some("sketch")
        || source
            .pointer("/sketch/links")
            .and_then(Value::as_array)
            .is_some_and(|links| !links.is_empty())
    {
        return Err(
            "drafted extrude start profiles with external sketch links are not supported yet"
                .to_owned(),
        );
    }
    let mut origin = sketch.origin;
    for (coordinate, normal) in origin.iter_mut().zip(sketch.normal) {
        *coordinate += normal * height;
    }
    if !origin.iter().all(|value| value.is_finite()) {
        return Err(
            "the drafted extrude's start plane cannot be placed at a finite distance".to_owned(),
        );
    }
    let mut copy = source.clone();
    let fields = copy
        .as_object_mut()
        .ok_or("the start profile sketch is missing")?;
    fields.insert(
        "plane".to_owned(),
        json!({"type":"custom", "plane":{
            "origin":origin, "x_dir":sketch.x_dir, "y_dir":sketch.y_dir
        }}),
    );
    let geometry = fields
        .get_mut("sketch")
        .and_then(Value::as_object_mut)
        .ok_or("the start profile geometry is missing")?;
    let points = geometry
        .get_mut("points")
        .and_then(Value::as_array_mut)
        .ok_or("the start profile points are missing")?;
    for point in points {
        point
            .get("pos")
            .and_then(Value::as_array)
            .filter(|pos| {
                pos.len() == 2 && pos.iter().all(|v| v.as_f64().is_some_and(f64::is_finite))
            })
            .ok_or("the start profile needs finite fixed point coordinates")?;
        point
            .as_object_mut()
            .ok_or("a start profile point is missing")?
            .insert("fixed".to_owned(), json!(true));
    }
    let curves = geometry
        .get_mut("curves")
        .and_then(Value::as_array_mut)
        .ok_or("the start profile curves are missing")?;
    for curve in curves {
        // Fix independent radii/conic shape as well as defining points.
        curve
            .as_object_mut()
            .ok_or("a start profile curve is missing")?
            .insert("fixed".to_owned(), json!(true));
    }
    geometry.insert("constraints".to_owned(), json!([]));
    Ok(copy)
}

/// The heights along the sketch normal, `(low, high)`, of a two-sided blind extrude whose
/// second extent is negative. The second extent is a signed distance from the sketch plane,
/// against the first side's travel; a negative one puts both ends on the same side of the plane.
/// `None` when the second extent is not a negative blind length.
fn same_side_span(extent: Option<&Value>, forward: bool) -> Result<Option<(f64, f64)>, String> {
    let Some(extent) =
        extent.filter(|e| e.get("kind").and_then(Value::as_str) == Some("two_sided"))
    else {
        return Ok(None);
    };
    let blind_length = |side: &str| -> Option<f64> {
        let termination = extent.get(side)?.get("termination")?;
        (termination.get("kind")?.as_str()? == "blind")
            .then(|| number(termination.get("length")))
            .flatten()
            .filter(|length| length.is_finite())
    };
    let Some(second) = blind_length("second").filter(|length| *length < 0.0) else {
        return Ok(None);
    };
    let first = blind_length("first")
        .filter(|length| *length > 0.0)
        .ok_or("a two-sided extrude with a negative second extent needs a blind first extent")?;
    // Heights of the first and second ends along the sketch normal.
    let (a, b) = if forward {
        (first, -second)
    } else {
        (-first, second)
    };
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    if high - low <= 1e-9 {
        return Err(
            "its two extents cancel, leaving no thickness between the first and second end"
                .to_owned(),
        );
    }
    Ok(Some((low, high)))
}

/// One side's travel, as far as SolidCraft can follow it.
#[derive(Clone, Copy)]
enum Side {
    Blind(f64),
    ThroughAll,
    /// Through this point of a face, with SolidCraft's offset from it.
    ToObject([f64; 3], Option<f64>),
    /// Through this point of a curved face, with an offset only the result can prove.
    ToCurvedObject([f64; 3], f64, CurvedOffset),
    /// A parallel work plane or point after earlier geometry, through this point, and how much
    /// farther along the travel the end lies.
    ToPlane([f64; 3], f64),
}

fn side(
    feature: &Value,
    side: Option<&Value>,
    ctx: &mut Context,
    normal: [f64; 3],
    travel: [f64; 3],
) -> Result<Side, String> {
    let side = side.ok_or("its extent has no side")?;
    let termination = side.get("termination").unwrap_or(&Value::Null);
    if termination.get("offset_side").is_some() {
        return settled_end(feature, termination, ctx, normal, travel)
            .map_err(|why| format!("{UNSETTLED_SIDE}: {why}"));
    }
    match termination.get("kind").and_then(Value::as_str) {
        Some("blind") => number(termination.get("length"))
            .filter(|length| *length > 0.0)
            .map(Side::Blind)
            .ok_or_else(|| "its blind length is malformed".to_owned()),
        Some("through_all") => Ok(Side::ThroughAll),
        Some("to_face" | "to_shape") => {
            let shape = termination.get("kind").and_then(Value::as_str) == Some("to_shape");
            let selection = termination.get(if shape { "target" } else { "face" });
            if termination.get("extend") == Some(&Value::Bool(true)) {
                let offset = number(termination.get("offset")).unwrap_or(0.0);
                if let Ok(side) = extended_side(ctx, feature, selection, normal, offset) {
                    return Ok(side);
                }
            }
            if shape {
                let faces = selection.and_then(|selection| {
                    match selection.get("kind").and_then(Value::as_str) {
                        Some("faces") => selection.get("value"),
                        Some("resolved" | "historical") => selection.pointer("/value/faces"),
                        _ => None,
                    }
                    .and_then(Value::as_array)
                });
                if faces.is_some_and(|faces| faces.len() > 1) {
                    return Err(
                        "a to-shape target with multiple faces is not supported yet: SolidCraft To Object needs one face; a body or face-set termination has no matching extent"
                            .to_owned(),
                    );
                }
            }
            let distance = termination.get("offset_kind").and_then(Value::as_str)
                == Some("distance")
                && number(termination.get("offset")).is_some_and(|offset| offset != 0.0);
            let (point, surface) = match super::faces::end_pick(
                ctx,
                feature,
                selection,
                normal,
                crate::VersionGate::SlantedFaceExtent.supported(ctx.target_version),
            ) {
                Ok(end) => end,
                Err(why) => {
                    // A distance from a face that is not curved can still be measured from its
                    // plane. Without an offset, a curved face is an ordinary end.
                    let curved = distance
                        .then(|| curved_carrier(feature, selection, ctx))
                        .flatten();
                    let offset = number(termination.get("offset")).filter(|offset| {
                        termination.get("offset_kind").and_then(Value::as_str) == Some("distance")
                            && curved.is_none()
                            && (*offset != 0.0
                                || super::faces::start_plane(ctx, feature, selection).is_ok())
                    });
                    if let Some(offset) = offset {
                        return normal_offset_plane(feature, selection, offset, ctx, normal, &why);
                    }
                    let name_offset = |why: String| match &curved {
                        Some(kind) => format!(
                            "a normal offset of a {kind} extent face is not supported yet: {why}"
                        ),
                        None => why,
                    };
                    let historical = selection
                        .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
                        .and_then(|s| s.get("value"));
                    // A face of the feature's own input state, on a carrier the source states
                    // as curved: say so, rather than only that it is not planar.
                    let historical_surface = historical
                        .and_then(|value| {
                            super::faces::historical_surface(ctx, feature, Some(value))
                        })
                        .filter(|kind| *kind != "plane");
                    let why = match historical_surface {
                        Some(kind) => format!(
                            "an extrude ending on a curved ({kind}) face is not supported yet: \
                             only a whole cylinder there can be proven against SolidCraft's \
                             rebuild ({why})"
                        ),
                        None => why,
                    };
                    let why = if shape {
                        format!("its to-shape face target is not supported yet: {why}")
                    } else {
                        why
                    };
                    let Some(value) = historical
                        .filter(|value| super::face_profile::is_cylinder_end(feature, value, ctx))
                    else {
                        ctx.curved_end = if historical.is_some() {
                            historical_surface.is_some()
                        } else {
                            super::faces::curved(ctx, feature, selection)
                        };
                        return Err(name_offset(why));
                    };
                    if let Some(point) =
                        super::face_profile::axial_cylinder_end(feature, value, ctx, travel)
                            .inspect_err(|_| {
                                ctx.curved_end = true;
                            })
                            .map_err(name_offset)?
                    {
                        return Ok(Side::ToPlane(point, 0.0));
                    }
                    let point = super::face_profile::cylinder_end(feature, value, ctx, travel)
                        .inspect_err(|_| {
                            ctx.curved_end = true;
                        })
                        .map_err(name_offset)?;
                    (point, super::faces::EndSurface::Curved)
                }
            };
            // ToShape carries only a face selection in CADIR; it has no offset or flip.
            // Keep the same face proof and replay checks as a ToFace termination.
            Ok(match to_face_offset(termination, surface, travel)? {
                (Some(offset), Some(unproven)) => Side::ToCurvedObject(point, offset, unproven),
                (offset, _) => Side::ToObject(point, offset),
            })
        }
        Some("to_offset_surface") => offset_end::side(termination, ctx, travel)
            .map(|(point, offset)| Side::ToObject(point, Some(offset)))
            .inspect_err(|_| ctx.curved_end = true),
        Some("to_plane") => {
            let plane = termination
                .get("plane")
                .ok_or("its terminating plane is missing")?;
            let plane_normal = v3(plane.get("normal"))
                .and_then(unit)
                .ok_or("its terminating plane normal is malformed")?;
            if dot(plane_normal, normal).abs() < ALONG_NORMAL {
                return Err(
                    "a terminating plane not parallel to the extrude sketch is not supported yet"
                        .to_owned(),
                );
            }
            // A free point works before any body exists. Later, SolidCraft may
            // reinterpret it as a face pick. Final-body faces cannot prove that
            // the same face exists at this point of the timeline, unless the plane is
            // itself a face's surface: then a pick of that face ends at the same plane.
            let on_face = termination.get("source").and_then(Value::as_str) == Some("face_surface");
            let point =
                v3(plane.get("origin")).ok_or("its terminating plane origin is malformed")?;
            let offset = number(termination.get("offset")).unwrap_or(0.0);
            if !ctx.builds && offset != 0.0 {
                return Ok(Side::ToPlane(point, offset));
            }
            if ctx.builds && (!on_face || offset != 0.0) {
                // Other plane ends become a blind distance from the start to the plane.
                if !crate::VersionGate::WorkPlaneExtent.supported(ctx.target_version) {
                    return Err(
                        "a to-plane extrude ending at a work plane or point after earlier geometry requires SolidCraft 0.46 or newer; choose a newer target to keep this feature editable"
                            .to_owned(),
                    );
                }
                return Ok(Side::ToPlane(point, offset));
            }
            Ok(Side::ToObject(point, None))
        }
        // A resolved point is a blind distance by now (`fix_point_ends`).
        Some("to_vertex") => Err(POINT_END.to_owned()),
        Some(other) => Err(format!("{other} extrude ends are not mapped yet")),
        None => Err("its extent is malformed".to_owned()),
    }
}

/// An end that runs on to the whole surface of its target. A plane along the sketch is met at
/// one blind distance wherever the profile is, so the face's bounds do not matter. A To Object
/// pick is not used: it names the bounded face. A positive offset lies farther along the travel.
fn extended_side(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
    normal: [f64; 3],
    offset: f64,
) -> Result<Side, String> {
    let (point, plane_normal) = super::faces::target_plane(ctx, feature, selection)?;
    if dot(plane_normal, normal).abs() < ALONG_NORMAL {
        return Err(
            "an extrude extended to a plane not parallel to its sketch is not supported yet: \
             its end has no single distance, and SolidCraft is not proven to run a To Object \
             end past the face's bounds"
                .to_owned(),
        );
    }
    plane_end(point, offset, ctx)
}

/// Why a distance from a curved face stops the extrude.
pub(super) const CURVED_DISTANCE: &str = "a normal offset of a curved extent face is not supported yet: the source's finished body does not prove that SolidCraft gives the same result";

/// Why a translated offset from a curved face stops the extrude.
pub(super) const CURVED_TRANSLATION: &str = "an extrude ending at a curved face moved along the extrude direction is not supported yet: SolidCraft offsets a curved face along its own normals, and the source's finished body does not prove the same result";

/// The kind of an offset from a curved face that only the extrude's result can prove.
#[derive(Debug, Clone, Copy, PartialEq)]
enum CurvedOffset {
    Distance,
    Translated,
}

impl CurvedOffset {
    fn name(self) -> &'static str {
        match self {
            Self::Distance => "distance",
            Self::Translated => "translated",
        }
    }
}

/// The reason for an unproven offset from a curved face, by the kind its marker holds.
pub(super) fn curved_offset_refusal(kind: &Value) -> &'static str {
    if kind.as_str() == Some(CurvedOffset::Distance.name()) {
        CURVED_DISTANCE
    } else {
        CURVED_TRANSLATION
    }
}

/// SolidCraft's To Object offset for an end at the face `surface`, on a side that runs along
/// `travel`, and whether only the extrude's result can prove it. This is the one place where
/// the kind of a source offset turns into a length.
///
/// SolidCraft moves the face along its own normals, and counts a positive offset farther along
/// the travel whichever way the face looks. Every kind here is positive farther along the
/// travel too, so no sign changes with the side the face is seen from. A pinned plane parallel
/// to the sketch needs none of this: both kinds move it alike.
fn to_face_offset(
    termination: &Value,
    surface: super::faces::EndSurface,
    travel: [f64; 3],
) -> Result<(Option<f64>, Option<CurvedOffset>), String> {
    use super::faces::EndSurface;
    let stated = number(termination.get("offset"));
    let unproven = |kind| {
        (surface == EndSurface::Curved && stated.is_some_and(|offset| offset != 0.0))
            .then_some(kind)
    };
    match termination.get("offset_kind") {
        // No kind: the end states no offset of its own, so the number is zero or absent.
        None => Ok((stated, None)),
        Some(kind) => match kind.as_str() {
            // "distance": how far the face moved along its own normals. That is SolidCraft's
            // own measure, so the number is the offset as it is, on a flat face at any slant.
            // A curved face needs the result to prove it.
            Some("distance") => {
                let offset = stated.ok_or("its normal object offset is malformed")?;
                Ok((Some(offset), unproven(CurvedOffset::Distance)))
            }
            // "translated": how far the face moved along the travel. A flat face moved by `d`
            // along its normal is met `d / cos` farther along the travel, with `cos` the
            // positive cosine between the two, so the same end needs `offset * cos`. A curved
            // face moved this way has no equal offset, so the result has to prove it.
            Some("translated") => {
                let offset = stated.ok_or("its translated object offset is malformed")?;
                let written = match surface {
                    EndSurface::Flat(normal) if offset != 0.0 => {
                        let cos = normal
                            .map(|normal| dot(normal, travel).abs())
                            .filter(|cos| cos.is_finite())
                            .ok_or("its end face has an offset and no resolved direction; it is not supported yet")?;
                        if cos >= super::faces::PARALLEL_FACE {
                            offset
                        } else {
                            offset * cos
                        }
                    }
                    _ => offset,
                };
                Ok((Some(written), unproven(CurvedOffset::Translated)))
            }
            _ => Err(format!("its object offset is not supported yet ({kind})")),
        },
    }
}

fn put(out: &mut Map<String, Value>, side: Side, key: &str) {
    match side {
        Side::Blind(length) => {
            out.insert(key.to_owned(), json!(mm(length)));
        }
        Side::ToObject(point, offset) => {
            out.insert(key.to_owned(), json!("0 mm"));
            out.insert("to".to_owned(), json!(point));
            if let Some(offset) = offset {
                out.insert("to_offset".to_owned(), json!(mm(offset)));
            }
        }
        Side::ToCurvedObject(point, offset, kind) => {
            put(out, Side::ToObject(point, Some(offset)), key);
            out.insert(CURVED_OFFSET.to_owned(), json!(kind.name()));
        }
        Side::ThroughAll => {
            out.insert(key.to_owned(), json!("0 mm"));
            out.insert("through_all".to_owned(), json!(true));
        }
        Side::ToPlane(point, offset) => {
            out.insert(key.to_owned(), json!("0 mm"));
            out.insert(
                PLANE_END.to_owned(),
                json!({"x": point[0], "y": point[1], "z": point[2], "offset": offset}),
            );
        }
    }
}

/// What the end face is called when it is not flat.
fn curved_carrier(feature: &Value, selection: Option<&Value>, ctx: &Context) -> Option<String> {
    let historical = selection
        .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
        .and_then(|s| s.get("value"));
    let stated =
        super::faces::historical_surface(ctx, feature, historical).filter(|kind| *kind != "plane");
    if let Some(kind) = stated {
        return Some(kind.to_owned());
    }
    (super::faces::curved(ctx, feature, selection)
        || historical
            .is_some_and(|value| super::face_profile::is_cylinder_end(feature, value, ctx)))
    .then(|| "curved".to_owned())
}

/// The end at an offset from a face that cannot be picked, for the reason `why`. Its input state
/// can still state the plane, and a plane parallel to the sketch gives the length.
fn normal_offset_plane(
    feature: &Value,
    selection: Option<&Value>,
    offset: f64,
    ctx: &Context,
    normal: V3,
    why: &str,
) -> Result<Side, String> {
    let (origin, face_normal) = super::faces::start_plane(ctx, feature, selection)
        .map_err(|_| format!("a normal offset of its extent face is not supported yet: {why}"))?;
    if dot(face_normal, normal).abs() < ALONG_NORMAL {
        return Err(format!(
            "a normal offset of a slanted plane extent face is not supported yet: {why}"
        ));
    }
    plane_end(origin, offset, ctx)
}

/// An end `offset` farther along the travel than the parallel plane through `point`.
fn plane_end(point: V3, offset: f64, ctx: &Context) -> Result<Side, String> {
    if !ctx.builds {
        return Ok(Side::ToPlane(point, offset));
    }
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err(
            "a normal-offset plane extent requires SolidCraft 0.69 or newer; choose a newer target"
                .into(),
        );
    }
    Ok(Side::ToPlane(point, offset))
}

/// The end of an extrude whose offset from its end object is stated without a side. The stored
/// result has to hold one new end plane, at that distance from the object on either side.
fn settled_end(
    feature: &Value,
    termination: &Value,
    ctx: &Context,
    normal: V3,
    travel: V3,
) -> Result<Side, String> {
    let amount = number(termination.get("offset")).ok_or("the offset is malformed")?;
    let pinned = termination.get("kind").and_then(Value::as_str) == Some("to_plane");
    let (origin, plane_normal) = if pinned {
        v3(termination.pointer("/plane/origin"))
            .zip(v3(termination.pointer("/plane/normal")).and_then(unit))
            .ok_or("the end plane is malformed")?
    } else {
        super::faces::start_plane(ctx, feature, termination.get("face"))
            .map_err(|_| "the end object is not one flat face of the stored input")?
    };
    if dot(plane_normal, normal).abs() < ALONG_NORMAL {
        return Err("the end object is not parallel to the sketch".to_owned());
    }
    let point = super::face_profile::offset_end_plane(feature, ctx, origin, amount, travel)?;
    plane_end(point, 0.0, ctx)
}

/// The expression of the parameter the start offset is bound to, for the written `offset`,
/// which is the opposite of the stated one when `turned`.
fn start_parameter(ctx: &Context, definition: &Value, offset: f64, turned: bool) -> Option<String> {
    let name = definition.pointer("/start/parameter")?.as_str()?;
    let negated = definition.pointer("/start/parameter_negated")?.as_bool()?;
    ctx.signed_parameter(name, offset, negated != turned)
}

/// The start offset from the sketch plane, if any.
fn start_offset(start: Option<&Value>) -> Result<Option<f64>, String> {
    let start = start.unwrap_or(&Value::Null);
    match start.get("kind").and_then(Value::as_str) {
        None | Some("profile_plane") | Some("from_face") | Some("from_plane") => Ok(None),
        Some("offset_profile_plane") => number(start.get("offset"))
            .map(|offset| (offset != 0.0).then_some(offset))
            .ok_or_else(|| "its start offset is malformed".to_owned()),
        Some(other) => Err(format!("{other} extrude starts are not mapped yet")),
    }
}

/// A join before any feature built a body has nothing to join: it makes the first body,
/// which is then named like any other new body. Shared by the features that sweep or loft a
/// profile.
pub(super) fn first_body(operation: &'static str, ctx: &Context) -> &'static str {
    if operation == "join" && !ctx.builds {
        "new_body"
    } else {
        operation
    }
}

/// SolidCraft's operation for a CADIR boolean.
pub(super) fn operation(op: Option<&Value>) -> Result<&'static str, String> {
    match op.and_then(Value::as_str) {
        Some("new_body") => Ok("new_body"),
        Some("join") => Ok("join"),
        Some("cut") => Ok("cut"),
        Some("intersect") => Ok("intersect"),
        Some(other) => Err(format!("its boolean is {other}")),
        None => Err("its boolean is malformed".to_owned()),
    }
}

/// The name of the one body a new-body extrude makes when cadmpeg lists it in the extrude's
/// result state and not among its outputs, because the final model leaves it out or a later
/// feature changes it. The later feature can then select it.
fn generated_body_name(feature: &Value, ctx: &mut Context) -> Option<Vec<String>> {
    let id = feature.get("id").and_then(Value::as_str)?;
    let states: Vec<&Value> = ctx
        .arena("feature_result_topologies")
        .iter()
        .filter(|state| state.get("output_of").and_then(Value::as_str) == Some(id))
        .collect();
    let [state] = states.as_slice() else {
        return None;
    };
    let bodies: Vec<&str> = state
        .get("members")
        .and_then(Value::as_array)?
        .iter()
        .filter(|member| member.get("kind").and_then(Value::as_str) == Some("body"))
        .filter_map(|member| member.get("id").and_then(Value::as_str))
        .collect();
    let [local] = bodies.as_slice() else {
        return None;
    };
    // A later step changes this body, and the final model still holds it: it is that body from
    // here on, with its name and color.
    let kept = ctx.row("bodies", local);
    let name = kept
        .and_then(|row| row.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && !ctx.body_name_taken(name))
        .map(str::to_owned)
        .or_else(|| {
            (1..)
                .map(|next| format!("Body {next}"))
                .find(|candidate| !ctx.body_name_taken(candidate))
        })?;
    if let Some(row) = kept {
        if let Some(look) = row.get("color").and_then(look) {
            ctx.looks.insert(name.clone(), look);
        }
        ctx.named_bodies.push(((*local).to_owned(), name.clone()));
    }
    ctx.generated_bodies
        .push(((id.to_owned(), (*local).to_owned()), name.clone()));
    Some(vec![name])
}

/// The names of the bodies a new-body extrude makes. A body the source leaves unnamed gets
/// "Body N", the first number not yet taken, so later features can still target it.
/// Captured historical identity/name bindings take precedence over final output names.
/// Without final outputs, a sole generated result can instead be named by its producer.
///
/// Each named body's color is recorded in `ctx.looks` under its name, so the replayed body
/// keeps the color the source gave it.
pub(super) fn body_names(
    feature: &Value,
    ctx: &mut Context,
    operation: &str,
) -> Option<Vec<String>> {
    if operation != "new_body" {
        return None;
    }
    let names = new_body_names(feature, ctx);
    if names.is_none() {
        ctx.unnamed_bodies = true;
    }
    names
}

fn new_body_names(feature: &Value, ctx: &mut Context) -> Option<Vec<String>> {
    if feature
        .pointer("/source_properties/historical_bodies")
        .is_some()
    {
        let bindings = super::reference::body_bindings(feature).ok().flatten()?;
        if bindings.is_empty()
            || bindings
                .iter()
                .any(|(_, name)| ctx.named_bodies.iter().any(|(_, taken)| taken == name))
        {
            return None;
        }
        let names = bindings.iter().map(|(_, name)| name.clone()).collect();
        ctx.named_bodies.extend(bindings);
        return Some(names);
    }
    let Some(outputs) = feature
        .get("outputs")
        .and_then(Value::as_array)
        .filter(|outputs| !outputs.is_empty())
    else {
        return generated_body_name(feature, ctx);
    };
    let rows: Vec<Option<Value>> = outputs
        .iter()
        .map(|id| Some(ctx.output_body(feature, id.as_str()?)))
        .collect::<Option<_>>()?;
    // An output ID alone cannot prove a consumed body's identity. A single output
    // and a single history body from this producer establish the correspondence;
    // multiple historical bodies would leave it ambiguous. An isolated replay trial
    // may defer proof to the complete source check. Older targets retain the original
    // all-or-nothing naming.
    if rows.iter().any(Option::is_none) {
        if !crate::VersionGate::ScopedBodies.supported(ctx.target_version) || outputs.len() != 1 {
            return None;
        }
        if !ctx.confirming_consumed_bodies {
            let producer = feature.get("id")?.as_str()?;
            let made = ctx.states()?.made_by(producer);
            if made.len() != 1 {
                return None;
            }
        }
    }
    let mut taken: std::collections::BTreeSet<String> = ctx
        .named_bodies
        .iter()
        .map(|(_, name)| name)
        .chain(ctx.generated_bodies.iter().map(|(_, name)| name))
        .cloned()
        .collect();
    let given: Vec<Option<String>> = rows
        .iter()
        .map(|row| {
            row.as_ref()
                .and_then(|row| row.get("name"))
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .map(str::to_owned)
        })
        .collect();
    taken.extend(given.iter().flatten().cloned());
    let mut next = 1;
    let names: Vec<String> = given
        .into_iter()
        .map(|name| {
            name.unwrap_or_else(|| loop {
                let candidate = format!("Body {next}");
                next += 1;
                if taken.insert(candidate.clone()) {
                    break candidate;
                }
            })
        })
        .collect();
    for ((row, output), name) in rows.iter().zip(outputs).zip(&names) {
        if let Some(look) = row.as_ref().and_then(|row| row.get("color")).and_then(look) {
            ctx.looks.insert(name.clone(), look);
        }
        if let Some(id) = output.as_str() {
            ctx.named_bodies.push((id.to_owned(), name.clone()));
        }
    }
    Some(names)
}

/// A CADIR color (`{r, g, b, a}`, 0 to 1) as a SolidCraft look.
pub(super) fn look(color: &Value) -> Option<Value> {
    let channel = |key: &str| number(color.get(key)).filter(|c| (0.0..=1.0).contains(c));
    let rgb = [channel("r")?, channel("g")?, channel("b")?].map(|c| (c * 255.0).round() as u8);
    let opacity = channel("a").unwrap_or(1.0);
    Some(json!({
        "name": format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]),
        "color": rgb,
        "opacity": opacity,
    }))
}

/// Turns the travel of an extrude whose sketch the replay has mirrored but whose end is a
/// fixed point or plane in the model.
pub(super) fn turn_travel(feature: &mut Value) {
    let Some(direction) = feature.pointer_mut("/extent/direction") else {
        return;
    };
    match direction.as_str() {
        Some("positive") => *direction = json!("negative"),
        Some("negative") => *direction = json!("positive"),
        _ => {}
    }
}

/// Restates the start offset of every extrude of the sketch `sketch`, which the replay has
/// mirrored (the two sides of a split extrude share one sketch).
pub(super) fn restate_start(features: &mut [Value], sketch: u64, offset: f64) {
    for extent in features
        .iter_mut()
        .filter(|feature| feature.get("sketch").and_then(Value::as_u64) == Some(sketch))
        .filter_map(|feature| feature.get_mut("extent")?.as_object_mut())
    {
        extent.insert("start_offset".to_owned(), json!(mm(offset)));
    }
}

/// A length as a SolidCraft expression.
fn mm(length: f64) -> String {
    format!("{} mm", super::helpers::clean(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displaced_start_checkpoint_samples_require_one_complete_result() {
        let feature = json!({"id":"test:extrude", "ordinal":1});
        let point = json!({"x":0.0,"y":0.0,"z":7.0});
        let result = json!({"output_of":"test:extrude", "edge_geometry":[{
            "start":point,"interior":point,"end":point
        }]});
        let model = json!({"feature_result_topologies":[result]});
        assert_eq!(
            start_result_samples(&feature, &Context::testing(&model)).unwrap(),
            vec![point.clone(), point.clone(), point]
        );
        for results in [
            json!([]),
            json!([result, result]),
            json!([{"output_of":"test:extrude","edge_geometry":[{"start":{}}]}]),
        ] {
            let model = json!({"feature_result_topologies":results});
            assert!(start_result_samples(&feature, &Context::testing(&model)).is_err());
        }
    }

    #[test]
    fn scoped_boolean_targets_resolve_states_that_hold_final_body_ids() {
        let held = ["test:brep:body#0", "test:brep:body#1"];
        let model = json!({"feature_input_topologies":[
            {"id":"input","input_of":"consumer","bodies":held}]});
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_69_0;
        ctx.named_bodies.extend([
            (held[0].into(), "Body A".into()),
            (held[1].into(), "Body B".into()),
        ]);
        let definition = json!({"targets":{"kind":"historical","value":{
            "state":"input","bodies":[held[1]]}}});
        let consumer = json!({"id":"consumer","ordinal":3});
        assert_eq!(
            boolean_targets(&consumer, &definition, &ctx).unwrap(),
            Some(vec!["Body B".into()])
        );
        // Another feature's state, and a body no earlier feature named, prove nothing.
        assert!(boolean_targets(&json!({"id":"other","ordinal":3}), &definition, &ctx).is_err());
        ctx.named_bodies.truncate(1);
        assert!(boolean_targets(&consumer, &definition, &ctx).is_err());
    }

    #[test]
    fn a_new_body_a_later_step_changes_keeps_its_final_name_and_can_be_a_target() {
        let made = ["test:brep:body#1", "test:brep:body#2"];
        let model = json!({
            "bodies":[{"id":made[0],"name":"Lid","color":{"r":1.0,"g":0.0,"b":0.0,"a":1.0}}],
            "feature_result_topologies":[
                {"id":"r1","output_of":"lid","members":[{"kind":"body","id":made[0]}]},
                {"id":"r2","output_of":"tool","members":[{"kind":"body","id":made[1]}]}],
            "feature_input_topologies":[{"id":"input","input_of":"consumer",
                "bodies":["test:brep:body#0",made[0],made[1]]}]});
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_69_0;
        ctx.named_bodies
            .push(("test:brep:body#0".into(), "Box".into()));
        for (feature, name) in [("lid", "Lid"), ("tool", "Body 1")] {
            assert_eq!(
                body_names(&json!({"id":feature}), &mut ctx, "new_body"),
                Some(vec![name.to_owned()])
            );
        }
        assert!(!ctx.unnamed_bodies);
        assert!(ctx.looks.contains_key("Lid"));
        let consumer = json!({"id":"consumer","ordinal":3});
        let targets = |ids: &[&str]| json!({"targets":{"kind":"historical","value":{"state":"input","bodies":ids}}});
        assert_eq!(
            boolean_targets(&consumer, &targets(&made), &ctx).unwrap(),
            Some(vec!["Lid".into(), "Body 1".into()])
        );
        // Two producers that list one id say nothing about which body it is.
        ctx.generated_bodies
            .push((("other".into(), made[1].into()), "Body 2".into()));
        assert!(boolean_targets(&consumer, &targets(&made[1..]), &ctx).is_err());
    }

    #[test]
    fn a_target_no_step_names_is_the_only_body_left_without_a_name() {
        // The first step's result lists a second body, so it alone names neither.
        let made = |step: &str, body: &str| {
            json!({"id": format!("r:{step}"), "output_of": step,
                "members": [{"kind": "body", "id": body}]})
        };
        let mut model = json!({"features": [
                {"id": "f:one", "ordinal": 1, "outputs": ["end-one"]},
                {"id": "f:two", "ordinal": 2, "outputs": ["end-two"]},
                {"id": "f:cut", "ordinal": 3, "outputs": []}],
            "bodies": [{"id": "end-one"}, {"id": "end-two"}],
            "feature_input_topologies": [
                {"id": "s", "input_of": "f:cut", "bodies": ["one", "two"]}],
            "feature_result_topologies": [made("f:one", "one"), made("f:two", "two")]});
        model["feature_result_topologies"][0]["members"] =
            json!([{"kind": "body", "id": "one"}, {"kind": "body", "id": "spare"}]);
        let names = |bodies: &[&str], written: Option<&[Value]>, more: bool| {
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_69_0;
            for step in ["f:one", "f:two"] {
                ctx.feature_names.insert(step.into(), step.into());
            }
            ctx.named_bodies.extend([
                ("end-one".into(), "Body 1".into()),
                ("end-two".into(), "Body 2".into()),
            ]);
            if more {
                ctx.named_bodies.push(("end-three".into(), "Body 3".into()));
            }
            let definition = json!({"targets": {"kind": "historical",
                "value": {"state": "s", "bodies": bodies}}});
            let feature = json!({"id": "f:cut", "ordinal": 3});
            match written {
                Some(written) => boolean_targets_after(&feature, &definition, written, &ctx),
                None => boolean_targets(&feature, &definition, &ctx),
            }
        };
        let one = Some(vec!["Body 1".to_owned()]);
        assert_eq!(names(&["one"], Some(&[]), false), Ok(one));
        assert_eq!(
            names(&["one", "two"], Some(&[]), false),
            Ok(Some(vec!["Body 1".to_owned(), "Body 2".to_owned()]))
        );
        // Without the steps written before it, a name left over may be that of a body that is
        // gone. Two names left, or a body picked twice or not held, settle nothing either.
        for refused in [
            names(&["one"], None, false),
            names(&["one"], Some(&[]), true),
            names(&["one", "one"], Some(&[]), false),
            names(&["other"], Some(&[]), false),
        ] {
            assert!(refused
                .unwrap_err()
                .starts_with("a Boolean targeting only some input bodies is not supported yet"));
        }
    }

    #[test]
    fn scoped_boolean_targets_preserve_the_other_body() {
        let model = json!({"features":[
            {"id":"seed-a","ordinal":1,"outputs":["a"],"source_properties":{"affected_bodies":"1"}},
            {"id":"seed-b","ordinal":2,"outputs":["b"],"source_properties":{"affected_bodies":"2"}}],
            "feature_input_topologies":[{"id":"input","input_of":"consumer","bodies":["input:1","input:2"]}]});
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_69_0;
        ctx.named_bodies
            .extend([("a".into(), "Body A".into()), ("b".into(), "Body B".into())]);
        let feature = json!({"id":"consumer","ordinal":3});
        for op in ["join", "cut", "intersect"] {
            let definition = json!({"op":op,"targets":{"kind":"historical","value":{"state":"input","bodies":["input:1"]}}});
            assert_eq!(
                boolean_targets(&feature, &definition, &ctx).unwrap(),
                Some(vec!["Body A".into()])
            );
            assert_eq!(ctx.named_bodies.len(), 2);
            ctx.target_version = "0.68.0".parse().unwrap();
            assert!(boolean_targets(&feature, &definition, &ctx)
                .unwrap_err()
                .contains("before SolidCraft 0.69.0"));
            ctx.target_version = crate::SolidCraftVersion::V0_69_0;
            let mut unresolved = definition.clone();
            unresolved["targets"]["value"]["bodies"] = json!(["input:3"]);
            assert!(boolean_targets(&feature, &unresolved, &ctx)
                .unwrap_err()
                .starts_with("a Boolean targeting only some input bodies is not supported yet"));
        }
    }

    fn extent(extent: Option<&Value>, forward: bool) -> Result<Map<String, Value>, String> {
        super::extent(
            &Value::Null,
            extent,
            forward,
            &mut Context::testing(&Value::Null),
            [0.0, 0.0, 1.0],
        )
    }

    fn blind(length: f64) -> Value {
        json!({"termination": {"kind": "blind", "length": length}})
    }

    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn point(z: Value) -> Value {
        json!({"kind": "point", "value": {"x": 8.0, "y": -3.0, "z": z}})
    }

    fn point_ended(vertex: Value, start: Value) -> Value {
        json!({"start": start, "extent": {"kind": "one_sided", "side": {
            "termination": {"kind": "to_vertex", "vertex": vertex}
        }}})
    }

    #[test]
    fn point_ends_need_a_resolved_point_ahead_of_a_known_start() {
        let profile = json!({"kind": "profile_plane"});
        for vertex in [
            json!({"kind": "native", "value": "unresolved"}),
            point(Value::Null),
            point(json!("NaN")),
            point(json!(0.0)),
            point(json!(-1.0)),
        ] {
            let definition = point_ended(vertex, profile.clone());
            assert!(has_point_end(&definition));
            assert_eq!(
                fix_point_ends(&definition, [0.0; 3], Z, true).unwrap_err(),
                POINT_END,
                "{definition}"
            );
        }
        for start in [
            json!({"kind": "from_face"}),
            json!({"kind": "from_plane"}),
            json!({"kind": "offset_profile_plane", "offset": null}),
            json!({"kind": "offset_profile_plane", "offset": 15.0}),
        ] {
            let definition = point_ended(point(json!(12.0)), start);
            assert!(
                fix_point_ends(&definition, [0.0; 3], Z, true).is_err(),
                "{definition}"
            );
        }
        let overflow = point_ended(point(json!(f64::MAX)), profile.clone());
        assert!(fix_point_ends(&overflow, [0.0, 0.0, -f64::MAX], Z, true).is_err());
        let mut symmetric = point_ended(point(json!(12.0)), profile);
        symmetric["extent"]["kind"] = json!("symmetric");
        assert!(fix_point_ends(&symmetric, [0.0; 3], Z, true).is_err());
    }

    #[test]
    fn point_ends_measure_from_the_start_along_the_sketch_normal() {
        let length = |fixed: &Value, side: &str| {
            fixed["extent"][side]["termination"]["length"]
                .as_f64()
                .unwrap()
        };
        let offset = json!({"kind": "offset_profile_plane", "offset": 2.0});
        for (forward, z) in [(true, 12.0), (false, -8.0)] {
            let definition = point_ended(point(json!(z)), offset.clone());
            let fixed = fix_point_ends(&definition, [0.0; 3], Z, forward).unwrap();
            assert!((length(&fixed, "side") - 10.0).abs() < 1e-9);
        }
        // The second side runs against the first.
        let end = |z: f64| {
            json!({"termination": {"kind": "to_vertex",
            "vertex": point(json!(z))}})
        };
        let both = json!({"start": offset, "extent": {"kind": "two_sided",
            "first": end(12.0), "second": end(-3.0)}});
        let fixed = fix_point_ends(&both, [0.0; 3], Z, true).unwrap();
        assert!((length(&fixed, "first") - 10.0).abs() < 1e-9);
        assert!((length(&fixed, "second") - 5.0).abs() < 1e-9);
        assert!(fix_point_ends(&both, [0.0; 3], Z, false).is_err());
        // A placed sketch measures along its own normal, not world Z.
        let placed = point_ended(
            json!({"kind": "point", "value": {"x": 14.0, "y": 91.0, "z": -72.0}}),
            json!({"kind": "profile_plane"}),
        );
        let fixed = fix_point_ends(&placed, [4.0, 2.0, 3.0], [1.0, 0.0, 0.0], true).unwrap();
        assert!((length(&fixed, "side") - 10.0).abs() < 1e-9);
    }

    /// The extent `map` writes for a 10 x 10 square extruded as `reversed` and `extent` say. The
    /// extrude owns the parameter `Depth` of `value` mm, which `source_kind` says sets it.
    fn mapped_with_depth(reversed: bool, extent: Value, value: f64, source_kind: &str) -> Value {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id": id, "sketch": "sketch", "construction": false, "geometry": {
                "kind": "line", "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
        };
        let entities = [
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("b", [10.0, 0.0], [10.0, 10.0]),
            line("c", [10.0, 10.0], [0.0, 10.0]),
            line("d", [0.0, 10.0], [0.0, 0.0]),
        ];
        let model = json!({
            "sketches": [{"id": "sketch"}],
            "sketch_entities": entities,
            "parameters": [{"id": "depth", "owner": "block", "name": "Depth",
                "value": {"kind": "length", "value": value},
                "properties": {"source_kind": source_kind}}],
        });
        let mut ctx = Context::testing(&model);
        ctx.params.insert("depth".to_owned(), "Depth".to_owned());
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let (_, sketch) = super::super::sketch::synthesized(1, "Base", frame, &entities).unwrap();
        ctx.sketches.insert("sketch".to_owned(), sketch);
        let direction = if reversed {
            "reversed_profile_normal"
        } else {
            "profile_normal"
        };
        let definition = json!({
            "profile": {"kind": "planar", "value": {"kind": "sketch", "value": "sketch"}},
            "direction": {"kind": direction}, "extent": extent, "op": "new_body",
        });
        map(&json!({"id": "block"}), &definition, &mut ctx, &[]).unwrap()["extent"].clone()
    }

    #[test]
    fn the_first_sides_parameter_stays_with_the_first_side() {
        // Unequal sides, then equal ones: those look right until the parameter is edited.
        for second in [2.0, 7.0] {
            let extent = json!({"kind": "two_sided", "first": blind(7.0), "second": blind(second)});
            let plain = format!("{second} mm");
            assert_eq!(
                mapped_with_depth(false, extent.clone(), 7.0, "AlongDistance"),
                json!({"direction": "positive", "distance": "Depth", "distance2": plain})
            );
            // Against the normal the first side is in `distance2`.
            assert_eq!(
                mapped_with_depth(true, extent.clone(), 7.0, "AlongDistance"),
                json!({"direction": "positive", "distance": plain, "distance2": "Depth"})
            );
            assert_eq!(
                mapped_with_depth(true, extent, -7.0, "AlongDistance"),
                json!({"direction": "positive", "distance": plain, "distance2": "abs(Depth)"})
            );
        }
    }

    #[test]
    fn one_length_keeps_its_parameter_in_either_direction() {
        for (reversed, direction) in [(false, "positive"), (true, "negative")] {
            let one = json!({"kind": "one_sided", "side": blind(7.0)});
            assert_eq!(
                mapped_with_depth(reversed, one, 7.0, "AlongDistance"),
                json!({"direction": direction, "distance": "Depth"})
            );
            let symmetric = json!({"kind": "symmetric", "side": blind(7.0)});
            assert_eq!(
                mapped_with_depth(reversed, symmetric, 7.0, "TotalDistance"),
                json!({"direction": "symmetric", "convention": "total_distance",
                       "distance": "Depth"})
            );
        }
    }

    #[test]
    fn a_symmetric_sweep_ends_half_its_length_to_each_side() {
        let sketch = super::super::sketch::Mapped {
            feature: 1,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 0.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: Vec::new(),
            shapes: std::collections::BTreeMap::new(),
        };
        let definition = json!({"extent": {"kind": "symmetric", "side": blind(8.0)}});
        let (end, base) =
            symmetric_ends(&definition, &Map::new(), &sketch, 1.0).expect("a blind span");
        assert_eq!((base, end.height), (-3.0, 5.0));
        let through = json!({"extent": {"kind": "symmetric",
            "side": {"termination": {"kind": "through_all"}}}});
        assert!(symmetric_ends(&through, &Map::new(), &sketch, 0.0).is_none());
    }

    #[test]
    fn a_join_before_any_body_makes_the_first_body() {
        let mut ctx = Context::testing(&Value::Null);
        assert_eq!(first_body("join", &ctx), "new_body");
        assert_eq!(first_body("cut", &ctx), "cut");
        ctx.builds = true;
        assert_eq!(first_body("join", &ctx), "join");
    }

    #[test]
    fn port_edge_midpoint_inward_draft_needs_a_translated_section_at_a_displaced_parallel_start() {
        // Synthetic section projected to a plane 7 mm from its sketch. If the
        // draft remains sketch-relative, its boundary at that plane moves by
        // 7 * tan(angle), although the source's projected start must not move.
        let angle = -0.2_f64.atan();
        let mut side = blind(4.0);
        side["draft"] = json!(angle);
        for forward in [true, false] {
            let mapped = extent(Some(&json!({"kind":"one_sided", "side":side})), forward).unwrap();
            assert!(mapped["taper"].as_str().unwrap().starts_with('-'));
            assert!((7.0 * angle.tan() + 1.4).abs() < 1e-12);
            for height in [7.0, -7.0] {
                assert_eq!(taper_start(&mapped, height, false), Ok(true));
            }
            assert!(taper_start(&mapped, 0.0, true).is_err());
            assert_eq!(taper_start(&mapped, 0.0, false), Ok(false));
        }
        let plain = extent(Some(&json!({"kind":"one_sided", "side":blind(4.0)})), true).unwrap();
        assert_eq!(taper_start(&plain, 7.0, false), Ok(false));
        assert_eq!(taper_start(&plain, 0.0, true), Ok(false));
    }

    #[test]
    fn port_edge_midpoint_start_profile_freezes_circle_shape_and_rejects_external_links() {
        let sketch = super::super::sketch::Mapped {
            feature: 1,
            normal: [0.0, 0.0, -1.0],
            origin: [2.0, 3.0, 4.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, -1.0, 0.0],
            points: Vec::new(),
            point_displacement: 0.0,
            shapes: Default::default(),
        };
        let source = json!({"id":1, "type":"sketch", "sketch":{
            "points":[{"id":"p0", "pos":[2.0,3.0]}],
            "curves":[{"id":"c0", "type":"circle", "c":"p0", "r":2.0}],
            "constraints":[{"type":"diameter", "curve":"c0", "value":"4 mm"}]
        }});
        let copy = translated_start_profile(&source, &sketch, -7.0).unwrap();
        assert_eq!(copy["plane"]["plane"]["origin"], json!([2.0, 3.0, 11.0]));
        assert_eq!(copy["sketch"]["curves"][0]["r"], 2.0);
        assert_eq!(copy["sketch"]["curves"][0]["fixed"], true);
        assert_eq!(
            copy["sketch"]["points"][0]["pos"],
            source["sketch"]["points"][0]["pos"]
        );
        assert_eq!(copy["sketch"]["constraints"], json!([]));
        let mut linked = source;
        linked["sketch"]["links"] = json!([{"id":"external"}]);
        assert!(translated_start_profile(&linked, &sketch, -7.0)
            .unwrap_err()
            .contains("external sketch links"));
    }

    #[test]
    fn unnamed_seed_accepts_only_body_preserving_histories() {
        let sole_unnamed_seed = |preceding: &[Value]| super::unnamed_seed(preceding, false);
        let seed = json!({"type":"extrude", "operation":"new_body", "name":"Seed"});
        let join = json!({"type":"extrude", "operation":"join", "name":"Join"});
        let cut = json!({"type":"extrude", "operation":"cut", "name":"Cut"});
        assert!(sole_unnamed_seed(&[
            seed.clone(),
            join.clone(),
            cut.clone()
        ]));
        for kind in ["pattern", "mirror"] {
            let repeat = json!({"type":kind, "features":["Cut"]});
            assert!(sole_unnamed_seed(&[
                seed.clone(),
                cut.clone(),
                repeat,
                cut.clone()
            ]));
            assert!(!sole_unnamed_seed(&[
                seed.clone(),
                json!({"type":kind, "features":["Seed"]})
            ]));
            assert!(!sole_unnamed_seed(&[
                seed.clone(),
                cut.clone(),
                json!({"type":kind, "features":["Cut"], "bodies":["Body"]})
            ]));
        }
        for kind in ["fillet", "chamfer", "hole", "sketch"] {
            assert!(sole_unnamed_seed(&[
                seed.clone(),
                json!({"type":kind}),
                cut.clone()
            ]));
        }
        assert!(sole_unnamed_seed(&[
            json!({"type":"revolve", "operation":"new_body"}),
            join.clone()
        ]));
        let sheet = json!({"type":"sheet_contour", "name":"Sheet"});
        assert!(sole_unnamed_seed(&[sheet.clone(), cut.clone()]));
        assert!(!sole_unnamed_seed(&[sheet.clone(), sheet.clone()]));
        assert!(!sole_unnamed_seed(&[seed.clone(), sheet]));
        assert!(!sole_unnamed_seed(&[join, seed.clone()]));
        let base = json!({"type":"sheet_base"});
        let sketch = json!({"type":"sketch"});
        assert!(sole_unnamed_seed(&[sketch.clone(), base.clone(), sketch]));
        assert!(!sole_unnamed_seed(&[base.clone(), seed.clone()]));
        assert!(!sole_unnamed_seed(&[base, json!({"type":"sheet_flange"})]));
        assert!(!sole_unnamed_seed(&[]));
        assert!(!sole_unnamed_seed(&[seed.clone(), seed.clone()]));
        for kind in [
            "unknown",
            "remove",
            "move",
            "copy",
            "import",
            "surface_extrude",
        ] {
            assert!(!sole_unnamed_seed(&[seed.clone(), json!({"type":kind})]));
        }
        assert!(!sole_unnamed_seed(&[]));

        for kind in ["fillet", "chamfer"] {
            assert!(sole_unnamed_seed(&[
                seed.clone(),
                json!({"type":kind, "name":"Round"}),
                json!({"type":"pattern", "features":["Round"]})
            ]));
        }
        let repeated = [seed, json!({"type":"pattern", "features":["Seed"]})];
        assert!(super::unnamed_seed(&repeated, true));
        assert!(!sole_unnamed_seed(&repeated));
    }

    #[test]
    fn an_extended_plane_end_is_the_plane_whatever_the_face_bounds() {
        // The state gives the face's plane and no trim at all.
        let feature = json!({"id": "feature"});
        let model = |surface: Value| {
            json!({"feature_input_topologies": [{
                "id": "input", "input_of": "feature", "faces": ["face"],
                "face_geometry": [{"face": "face", "surface": surface}]
            }]})
        };
        let plane = |normal: [f64; 3]| {
            json!({"kind": "plane", "origin": {"x": 40.0, "y": -3.0, "z": 7.0},
                "normal": {"x": normal[0], "y": normal[1], "z": normal[2]}})
        };
        let end = |surface: Value, forward: bool, offset: f64, kind: &str| {
            let extent = json!({"kind": "one_sided", "side": {"termination": {
                "kind": "to_face", "extend": true, "offset": offset, "offset_kind": kind,
                "face": {"kind": "historical", "value": {"state": "input", "faces": ["face"]}}
            }}});
            let model = model(surface);
            super::extent(
                &feature,
                Some(&extent),
                forward,
                &mut Context::testing(&model),
                [0.0, 0.0, 1.0],
            )
        };
        // The offset is stated along the travel, whichever way the face looks.
        for (normal, forward, offset, kind) in [
            ([0.0, 0.0, 1.0], true, 0.0, "translated"),
            ([0.0, 0.0, -1.0], true, 2.0, "translated"),
            ([0.0, 0.0, 1.0], false, 2.0, "translated"),
            ([0.0, 0.0, 1.0], true, -2.0, "translated"),
            ([0.0, 0.0, -1.0], true, 2.0, "distance"),
            ([0.0, 0.0, 1.0], false, 2.0, "distance"),
        ] {
            let out = end(plane(normal), forward, offset, kind).unwrap();
            assert_eq!(
                out.get(PLANE_END),
                Some(&json!({"x": 40.0, "y": -3.0, "z": 7.0, "offset": offset}))
            );
            assert!(!out.contains_key("to") && !out.contains_key("to_offset"));
        }
        let refused = |surface: Value| {
            let model = model(surface);
            let face =
                json!({"kind": "historical", "value": {"state": "input", "faces": ["face"]}});
            let up = [0.0, 0.0, 1.0];
            super::extended_side(&Context::testing(&model), &feature, Some(&face), up, 0.0)
                .err()
                .unwrap()
        };
        assert!(refused(plane([0.0, 1.0, 1.0])).contains("not parallel to its sketch"));
        assert!(refused(json!({"kind": "cylinder"})).contains("curved (cylinder) surface"));
    }

    #[test]
    fn directions_follow_or_oppose_the_sketch_normal() {
        let n = [0.0, 0.0, 1.0];
        assert_eq!(forward(None, n), Ok(true));
        assert_eq!(
            forward(Some(&json!({"kind": "profile_normal"})), n),
            Ok(true)
        );
        assert_eq!(
            forward(Some(&json!({"kind": "reversed_profile_normal"})), n),
            Ok(false)
        );
        let explicit =
            |z: f64, x: f64| json!({"kind": "explicit", "vector": {"x": x, "y": 0.0, "z": z}});
        assert_eq!(forward(Some(&explicit(-2.0, 0.0)), n), Ok(false));
        assert!(forward(Some(&explicit(1.0, 1.0)), n).is_err());
        assert!(forward(Some(&json!({"kind": "unresolved"})), n).is_err());
    }

    #[test]
    fn extents_map_to_solidcraft_extents() {
        let one = json!({"kind": "one_sided", "side": blind(5.0)});
        assert_eq!(
            Value::Object(extent(Some(&one), false).unwrap()),
            json!({"direction": "negative", "distance": "5 mm"})
        );
        let symmetric = json!({"kind": "symmetric", "side": blind(8.0)});
        assert_eq!(
            Value::Object(extent(Some(&symmetric), true).unwrap()),
            json!({"direction": "symmetric", "convention": "total_distance", "distance": "8 mm"})
        );
        let two = json!({"kind": "two_sided", "first": blind(3.0), "second": blind(2.0)});
        assert_eq!(
            Value::Object(extent(Some(&two), true).unwrap()),
            json!({"direction": "positive", "distance": "3 mm", "distance2": "2 mm"})
        );
    }

    #[test]
    fn unsupported_extents_stop_the_history() {
        let drafted = json!({"kind": "one_sided",
            "side": {"termination": {"kind": "blind", "length": 5.0}, "draft": 0.1}});
        assert!(extent(Some(&drafted), true).unwrap().contains_key("taper"));
        let to_face = json!({"kind": "one_sided", "side": {"termination": {"kind": "to_face"}}});
        assert!(extent(Some(&to_face), true).is_err());
        let mixed = json!({"kind": "two_sided", "first": blind(3.0),
            "second": {"termination": {"kind": "through_all"}}});
        assert!(extent(Some(&mixed), true).is_err());
    }

    #[test]
    fn split_only_the_previously_unrepresentable_extents() {
        let blind = blind(3.0);
        let all = json!({"termination":{"kind":"through_all"}});
        let object = json!({"termination":{"kind":"to_face"}});
        let next = json!({"termination":{"kind":"through_next"}});
        for (first, second, positive, negative) in [
            (&next, &next, true, true),
            (&next, &blind, true, true),
            (&blind, &next, true, true),
            (&next, &all, true, true),
            (&all, &next, true, true),
            (&blind, &blind, false, false),
            (&all, &blind, false, true),
            (&blind, &all, true, false),
            (&object, &blind, false, false),
            (&blind, &object, false, false),
            (&all, &all, true, true),
            (&object, &all, true, true),
            (&object, &object, true, true),
        ] {
            let definition = json!({"extent":{"kind":"two_sided", "first":first, "second":second}});
            assert_eq!(split_extent(&definition, true), positive);
            assert_eq!(split_extent(&definition, false), negative);
        }
    }

    #[test]
    fn colors_become_looks() {
        assert_eq!(
            look(&json!({"r": 1.0, "g": 0.5, "b": 0.0, "a": 0.25})),
            Some(json!({"name": "#ff8000", "color": [255, 128, 0], "opacity": 0.25}))
        );
        assert_eq!(look(&json!({"r": 2.0, "g": 0.5, "b": 0.0})), None);
    }

    #[test]
    fn only_a_plain_blind_join_says_where_a_face_extrude_ends() {
        let definition = json!({"extent": {"kind": "one_sided", "side": {
            "termination": {"kind": "blind", "length": 5.0}
        }}});
        let extent = |value: Value| value.as_object().cloned().unwrap();
        let plain = extent(json!({"distance": "5 mm"}));
        assert_eq!(
            blind_join_length(&definition, &plain, "join", true),
            Some(5.0)
        );
        assert_eq!(blind_join_length(&definition, &plain, "cut", true), None);
        assert_eq!(blind_join_length(&definition, &plain, "join", false), None);
        for key in ["start_offset", "from", "taper"] {
            let other = extent(json!({"distance": "5 mm", key: "1 mm"}));
            assert_eq!(
                blind_join_length(&definition, &other, "join", true),
                None,
                "{key}"
            );
        }
    }

    #[test]
    fn each_offset_kind_gives_its_own_to_face_offset() {
        use super::super::faces::EndSurface;
        let up = [0.0, 0.0, 1.0];
        let written = |kind: &str, offset: f64, surface, travel| {
            let end = json!({"offset": offset, "offset_kind": kind});
            to_face_offset(&end, surface, travel).unwrap()
        };
        for degrees in [30.0_f64, 60.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            for face in [[0.0, sin, cos], [0.0, -sin, -cos]] {
                let flat = EndSurface::Flat(Some(face));
                for travel in [up, [0.0, 0.0, -1.0]] {
                    for offset in [2.0, -2.0] {
                        assert_eq!(
                            written("distance", offset, flat, travel),
                            (Some(offset), None)
                        );
                        // cos 30 = 0.8660254, cos 60 = 0.5.
                        let (moved, unproven) = written("translated", offset, flat, travel);
                        assert!((moved.unwrap() - offset * cos).abs() < 1e-12);
                        assert_eq!(unproven, None);
                    }
                }
            }
        }
        for face in [up, [0.0, 0.0, -1.0]] {
            let flat = EndSurface::Flat(Some(face));
            assert_eq!(written("translated", -0.3, flat, up), (Some(-0.3), None));
        }
        for (kind, unproven) in [
            ("distance", CurvedOffset::Distance),
            ("translated", CurvedOffset::Translated),
        ] {
            assert_eq!(
                written(kind, 2.0, EndSurface::Curved, up),
                (Some(2.0), Some(unproven))
            );
            assert_eq!(
                written(kind, 0.0, EndSurface::Curved, up),
                (Some(0.0), None)
            );
        }
        let unplaced = EndSurface::Flat(None);
        assert_eq!(written("translated", 0.0, unplaced, up), (Some(0.0), None));
        let end = json!({"offset": 1.0, "offset_kind": "translated"});
        assert!(to_face_offset(&end, unplaced, up).is_err());
        let end = json!({"offset": 1.0, "offset_kind": "angle"});
        assert!(to_face_offset(&end, unplaced, up)
            .unwrap_err()
            .contains("angle"));
    }

    #[test]
    fn starts_and_booleans() {
        assert_eq!(start_offset(None), Ok(None));
        assert_eq!(
            start_offset(Some(&json!({"kind": "profile_plane"}))),
            Ok(None)
        );
        assert_eq!(
            start_offset(Some(
                &json!({"kind": "offset_profile_plane", "offset": 2.5})
            )),
            Ok(Some(2.5))
        );
        assert_eq!(start_offset(Some(&json!({"kind": "from_face"}))), Ok(None));
        for op in ["new_body", "join", "cut", "intersect"] {
            assert_eq!(operation(Some(&json!(op))), Ok(op));
        }
        assert!(operation(Some(&json!("unresolved"))).is_err());
    }

    /// A cut whose design record applies to `targets`, beside two earlier one-body features.
    fn targeted(targets: Value) -> (Value, Value) {
        let model = json!({"features": [
            {"id": "feature:a", "outputs": ["body:a"]},
            {"id": "feature:b", "outputs": ["body:b"]},
            {"id": "feature:c", "outputs": ["body:c"]},
            {"id": "feature:both", "outputs": ["body:a", "body:b"]},
            {"id": "feature:cut", "outputs": ["body:a"]},
        ]});
        let design = json!({"features": [{
            "id": "feature:cut",
            "definition": {"operation": {"value": {"output": {"boolean": {
                "kind": "apply",
                "op": {"kind": "cut"},
                "targets": targets,
            }}}}},
        }]});
        (model, design)
    }

    fn picks(targets: Vec<Value>) -> Value {
        let value: Vec<Value> = targets.into_iter().map(|t| json!({"target": t})).collect();
        json!({"kind": "selected", "at": {"kind": "input"}, "picks": {"kind": "named", "value": value}})
    }

    fn made_by(feature: &str) -> Value {
        json!({"kind": "entity", "value": {
            "kind": "generated",
            "value": {"kind": "body", "feature": feature},
        }})
    }

    fn resolve(targets: Value) -> Result<Option<Vec<String>>, String> {
        let (model, design) = targeted(targets);
        let mut ctx = Context::testing(&model);
        ctx.design = &design;
        ctx.named_bodies = vec![
            ("body:a".to_owned(), "Body A".to_owned()),
            ("body:b".to_owned(), "Body B".to_owned()),
        ];
        stored_targets(&json!({"id": "feature:cut"}), &ctx)
    }

    #[test]
    fn stored_targets_name_one_of_two_input_bodies() {
        let one = Ok(Some(vec!["Body A".to_owned()]));
        assert_eq!(
            resolve(picks(vec![
                json!({"kind": "feature_result", "value": "feature:a"})
            ])),
            one
        );
        assert_eq!(resolve(picks(vec![made_by("feature:a")])), one);
        assert_eq!(
            resolve(picks(vec![
                json!({"kind": "feature_result", "value": "feature:b"}),
                made_by("feature:a"),
            ])),
            Ok(Some(vec!["Body B".to_owned(), "Body A".to_owned()]))
        );
    }

    #[test]
    fn stored_targets_without_a_selection_keep_the_previous_mapping() {
        assert_eq!(resolve(json!({"kind": "all"})), Ok(None));
        assert_eq!(
            resolve(
                json!({"kind": "selected", "at": {"kind": "input"}, "picks": {"kind": "unread"}})
            ),
            Ok(None)
        );
        let (model, design) = targeted(picks(vec![made_by("feature:a")]));
        let mut ctx = Context::testing(&model);
        ctx.design = &design;
        ctx.named_bodies = vec![("body:a".to_owned(), "Body A".to_owned())];
        // Native picks are opaque: they are not interpreted, even beside a body pick.
        for native in [
            picks(vec![json!({"kind": "native", "value": {}})]),
            picks(vec![
                made_by("feature:a"),
                json!({"kind": "native", "value": {}}),
            ]),
        ] {
            assert_eq!(resolve(native), Ok(None));
        }
        // Another feature's record is not this feature's selection.
        assert_eq!(stored_targets(&json!({"id": "feature:a"}), &ctx), Ok(None));
    }

    #[test]
    fn unresolved_stored_targets_say_why() {
        let refused = |targets: Value, why: &str| {
            assert_eq!(resolve(targets), Err(why.to_owned()));
        };
        refused(
            picks(vec![
                json!({"kind": "feature_result", "value": "feature:both"}),
            ]),
            "a target body's feature does not make exactly one body",
        );
        refused(
            picks(vec![
                json!({"kind": "feature_result", "value": "feature:missing"}),
            ]),
            "a target body's feature states no output body",
        );
        refused(
            picks(vec![made_by("feature:c")]),
            "it selects a body that an earlier feature has not named",
        );
        refused(
            picks(vec![
                made_by("feature:a"),
                json!({"kind": "feature_result", "value": "feature:a"}),
            ]),
            "it selects one body twice",
        );
        refused(picks(vec![]), "it selects no target bodies");
        refused(
            json!({"kind": "selected", "at": {"kind": "output"}, "picks": {"kind": "named", "value": []}}),
            "its target bodies are picked in another state than its input",
        );
        refused(
            json!({"kind": "selected", "at": {"kind": "input"}, "picks": {"kind": "rule"}}),
            "a rule-based target selection is not supported yet",
        );
        refused(
            json!({"kind": "named"}),
            "its target selection is malformed",
        );
    }
}

/// Bound all preceding additive extrusions, then invert the whole planar profile by
/// adding an enclosing loop. Unsupported builders must never yield an undersized box.
fn legacy_outside_region(
    feature: &Value,
    sketch_id: &str,
    profiles: &Value,
    ctx: &mut Context,
) -> Result<u64, String> {
    let refused = "an outside cut is not supported yet: its planar profile or target bounds cannot be resolved";
    if !matches!(
        profiles.get("type").and_then(Value::as_str),
        Some("all" | "curves" | "whole_boundaries" | "points")
    ) {
        return Err(refused.to_owned());
    }
    ctx.sketches.get(sketch_id).ok_or(refused)?;
    let ordinal = feature
        .get("ordinal")
        .and_then(Value::as_u64)
        .ok_or(refused)?;
    let mut points = Vec::new();
    let rows = ctx.arena("features");
    if rows.len() > 10_000 {
        return Err(refused.to_owned());
    }
    for row in rows.iter().filter(|row| {
        row.get("ordinal")
            .and_then(Value::as_u64)
            .is_some_and(|n| n < ordinal)
    }) {
        if row.get("suppressed").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if points.len() > 100_000 {
            return Err(refused.to_owned());
        }
        let op = super::operation(row);
        match super::operation_kind(row) {
            Some("sketch" | "datum_plane" | "datum_principal_plane" | "datum_offset_plane") => {
                continue
            }
            Some("extrude") if op.get("op").and_then(Value::as_str) == Some("cut") => continue,
            // The row names only the first of its sketches: the box would miss the others.
            Some("extrude") if op.get("additional_sweeps").is_some() => {
                return Err(refused.to_owned())
            }
            Some("block") => {
                let (low, extent) = super::primitive::box_bounds(op)?;
                let [x, y, z] = low;
                let [dx, dy, dz] = extent;
                for px in [x, x + dx] {
                    for py in [y, y + dy] {
                        for pz in [z, z + dz] {
                            points.push([px, py, pz]);
                        }
                    }
                }
            }
            Some("extrude") => {
                if op.pointer("/start/kind").and_then(Value::as_str) != Some("profile_plane")
                    || op.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
                    || op
                        .pointer("/extent/side/termination/kind")
                        .and_then(Value::as_str)
                        != Some("blind")
                    || number(op.pointer("/extent/side/draft")).is_some_and(|v| v != 0.0)
                {
                    return Err(refused.to_owned());
                }
                let reference = op.get("profile").map(super::profile::planar);
                let (id, _) = profile(reference, ctx)?;
                let base = ctx.sketches.get(&id).ok_or(refused)?;
                let length =
                    number(op.pointer("/extent/side/termination/length")).ok_or(refused)?;
                let sign = if forward(op.get("direction"), base.normal)? {
                    1.0
                } else {
                    -1.0
                };
                for point in super::profile::sweep_enclosure(reference, ctx).ok_or(refused)? {
                    points.push(point);
                    let mut end = point;
                    for (cell, normal) in end.iter_mut().zip(base.normal) {
                        *cell += sign * length * normal;
                    }
                    points.push(end);
                }
            }
            _ => return Err(refused.to_owned()),
        }
    }
    if points.is_empty() {
        return Err(refused.to_owned());
    }
    points.extend(
        super::profile::sweep_enclosure(Some(&json!({"kind":"sketch","value":sketch_id})), ctx)
            .ok_or(refused)?,
    );
    enclose_outside(sketch_id, profiles, ctx, points, 0.01)
}

fn enclose_outside(
    sketch_id: &str,
    profiles: &Value,
    ctx: &mut Context,
    points: Vec<[f64; 3]>,
    margin: f64,
) -> Result<u64, String> {
    let refused =
        "an outside cut has no finite bounds inside SolidCraft size limits; not supported yet";
    let sketch = ctx.sketches.get(sketch_id).cloned().ok_or(refused)?;
    let mut entities: Vec<Value> = ctx
        .arena("sketch_entities")
        .iter()
        .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch_id))
        .cloned()
        .collect();
    if entities.len() > 10_000 {
        return Err(refused.to_owned());
    }
    let mut source = ctx.row("sketches", sketch_id).cloned();
    if matches!(
        profiles.get("type").and_then(Value::as_str),
        Some("whole_boundaries" | "points")
    ) {
        let selected = super::profile::outside_loops(
            source
                .as_ref()
                .ok_or("an outside cut has no source loops; not supported yet")?,
            &entities,
            &sketch,
            profiles,
        )?;
        let ids: std::collections::BTreeSet<&str> = super::crossing::loops(&selected)
            .into_iter()
            .flatten()
            .filter_map(|member| member.get("entity").and_then(Value::as_str))
            .collect();
        entities.retain(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ids.contains(id))
        });
        source = Some(selected);
    }
    if profiles.get("type").and_then(Value::as_str) == Some("curves") {
        let selected = profiles
            .get("loops")
            .and_then(Value::as_array)
            .ok_or("an outside cut profile is not resolved; not supported yet")?;
        let ids: std::collections::BTreeSet<&str> = selected
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        entities.retain(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| sketch.curve(id))
                .is_some_and(|curve| curve.ids().iter().all(|id| ids.contains(id.as_str())))
        });
        if entities.is_empty() {
            return Err("an outside cut profile is not resolved; not supported yet".to_owned());
        }
    }
    if let Some(chain) = profiles.get("open_chain").and_then(Value::as_array) {
        entities.retain(|entity| entity.get("id").is_some_and(|id| chain.contains(id)));
    }
    let id = ctx.id();
    let copy = enclosed_sketch_side(
        id,
        (sketch.origin, sketch.x_dir, sketch.y_dir),
        entities,
        points,
        margin,
        source.as_ref(),
        profiles.get("open_side"),
    )?;
    if matches!(
        profiles.get("type").and_then(Value::as_str),
        Some("whole_boundaries" | "points")
    ) && copy.get(OUTSIDE_PROFILES).is_none()
    {
        return Err(
            "an outside cut needs separated non-crossing selected loops; not supported yet"
                .to_owned(),
        );
    }
    ctx.extra.push(copy);
    Ok(id)
}

/// Opposite corners of a box around a sketch curve; nothing for other geometry.
fn curve_extent(entity: &Value) -> Vec<[f64; 2]> {
    let geometry = entity.get("geometry").unwrap_or(&Value::Null);
    let point = |key: &str| super::sketch::p2(geometry.get(key));
    let radius = match geometry.get("kind").and_then(Value::as_str) {
        Some("line") => return ["start", "end"].into_iter().filter_map(point).collect(),
        Some("arc" | "circle") => number(geometry.get("radius")),
        Some("ellipse") => number(geometry.get("major_radius"))
            .zip(number(geometry.get("minor_radius")))
            .map(|(a, b)| a.max(b)),
        _ => None,
    };
    match (point("center"), radius) {
        (Some([u, v]), Some(r)) => vec![[u - r, v - r], [u + r, v + r]],
        _ => Vec::new(),
    }
}

#[cfg(test)]
fn enclosed_sketch(
    id: u64,
    frame: ([f64; 3], [f64; 3], [f64; 3]),
    entities: Vec<Value>,
    points: Vec<[f64; 3]>,
    margin: f64,
    source: Option<&Value>,
) -> Result<Value, String> {
    enclosed_sketch_side(id, frame, entities, points, margin, source, None)
}

fn enclosed_sketch_side(
    id: u64,
    frame: ([f64; 3], [f64; 3], [f64; 3]),
    entities: Vec<Value>,
    points: Vec<[f64; 3]>,
    margin: f64,
    source: Option<&Value>,
    open_side: Option<&Value>,
) -> Result<Value, String> {
    let refused =
        "an outside cut has no finite bounds inside SolidCraft size limits; not supported yet";
    let (origin, x, y) = frame;
    let mut low_u = f64::INFINITY;
    let mut low_v = f64::INFINITY;
    let mut high_u = f64::NEG_INFINITY;
    let mut high_v = f64::NEG_INFINITY;
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for point in points {
        for ((lo, hi), value) in low.iter_mut().zip(&mut high).zip(point) {
            if !value.is_finite() {
                return Err(refused.to_owned());
            }
            *lo = lo.min(value);
            *hi = hi.max(value);
        }
        let [px, py, pz] = point;
        let [ox, oy, oz] = origin;
        let delta = [px - ox, py - oy, pz - oz];
        let u = dot(delta, x);
        let v = dot(delta, y);
        low_u = low_u.min(u);
        high_u = high_u.max(u);
        low_v = low_v.min(v);
        high_v = high_v.max(v);
    }
    // A profile can reach past the measured bodies; a boundary across it would close
    // another region.
    for [u, v] in entities.iter().flat_map(curve_extent) {
        low_u = low_u.min(u);
        high_u = high_u.max(u);
        low_v = low_v.min(v);
        high_v = high_v.max(v);
    }
    let diagonal = low
        .iter()
        .zip(high)
        .fold(0.0_f64, |d, (lo, hi)| d.hypot(hi - lo));
    let span = if margin < 1.0 {
        (high_u - low_u).max(high_v - low_v)
    } else {
        diagonal
    };
    let pad = (span * margin).max(1.0);
    if ![low_u, low_v, high_u, high_v, pad]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(refused.to_owned());
    }
    let corners = [
        [low_u - pad, low_v - pad],
        [high_u + pad, low_v - pad],
        [high_u + pad, high_v + pad],
        [low_u - pad, high_v + pad],
    ];
    enclosed_in(id, frame, entities, corners, margin, source, open_side)
}

/// The region sketch of `entities` inside the rectangle `corners`, listed counterclockwise.
fn enclosed_in(
    id: u64,
    frame: ([f64; 3], [f64; 3], [f64; 3]),
    mut entities: Vec<Value>,
    corners: [[f64; 2]; 4],
    margin: f64,
    source: Option<&Value>,
    open_side: Option<&Value>,
) -> Result<Value, String> {
    let refused =
        "an outside cut has no finite bounds inside SolidCraft size limits; not supported yet";
    let (origin, x, y) = frame;
    let profile_entities = entities.clone();
    let [low, _, high, _] = corners;
    let mut meeting = None;
    let mut extensions = Vec::new();
    if let Some(side) = open_side {
        let closed = super::open_region::enclose(&entities, corners, side.as_str())?;
        (entities, meeting, extensions) = (closed.rows, closed.meeting, closed.extensions);
    } else {
        for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)).take(4) {
            let [u, v] = *a;
            let [end_u, end_v] = *b;
            entities.push(json!({"id":format!("outside-boundary-{}",entities.len()),"construction":false,"geometry":{"kind":"line","start":{"u":u,"v":v},"end":{"u":end_u,"v":end_v}}}));
        }
    }
    if corners
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || v.abs() >= 1e9)
    {
        return Err(refused.to_owned());
    }
    let (mut copy, mapped) =
        super::sketch::synthesized(id, "Outside cut region", frame, &entities)?;
    let crossing_source = json!({"profiles": [entities.iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .filter(|id| !id.starts_with("outside-boundary-"))
        .map(|id| json!({"entity": id, "reversed": false}))
        .collect::<Vec<_>>() ]});
    let complement = open_side.is_some()
        && entities.iter().any(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with("outside-boundary-"))
        });
    let selection = if complement {
        Some(
            super::profile::outside_selection(&crossing_source, &entities, &mapped).ok_or(
                "an open profile crossing has no resolved complementary region; not supported yet",
            )?,
        )
    } else {
        source
            .filter(|_| open_side.is_none())
            .and_then(|row| super::profile::outside_selection(row, &entities, &mapped))
    };
    if let Some(fields) = copy.as_object_mut() {
        if let Some(selection) = selection {
            fields.insert(OUTSIDE_PROFILES.to_owned(), selection);
        }
        fields.insert(
            OUTSIDE_BOUNDS.to_owned(),
            json!({
                "origin": origin, "x": x, "y": y,
                "entities": profile_entities, "margin": margin,
                "low": low,
                "high": high,
            }),
        );
    }
    if let Some(side) = open_side {
        if let Some(bounds) = copy.get_mut(OUTSIDE_BOUNDS).and_then(Value::as_object_mut) {
            bounds.insert("open_side".to_owned(), side.clone());
            bounds.insert("extensions".to_owned(), json!(extensions));
            if let Some(meeting) = meeting {
                bounds.insert("meeting".to_owned(), json!(meeting));
            }
        }
    }
    Ok(copy)
}

/// Prefer a complete recorded polyhedral input; curved or missing caches use a
/// deliberately generous envelope and require an independent source-result proof.
fn outside_region(
    feature: &Value,
    sketch_id: &str,
    profiles: &Value,
    ctx: &mut Context,
) -> Result<(u64, bool), String> {
    if !matches!(
        profiles.get("type").and_then(Value::as_str),
        Some("all" | "curves" | "whole_boundaries" | "points")
    ) {
        return Err("an outside cut profile is not resolved; not supported yet".to_owned());
    }
    let points_in = |records: &Value| -> Option<Vec<[f64; 3]>> {
        let rows = records.get("points")?.as_array()?;
        if rows.is_empty() || rows.len() > 100_000 {
            return None;
        }
        rows.iter().map(|row| v3(row.get("position"))).collect()
    };
    if let Some(states) = ctx.states() {
        if let Some(id) = feature.get("id").and_then(Value::as_str) {
            let bodies = states.consumed_by(id);
            let mut points = Vec::new();
            let complete = !bodies.is_empty()
                && bodies.len() <= 256
                && bodies.iter().all(|body| {
                    let Some(records) = states
                        .records(&body.evaluation)
                        .and_then(|records| serde_json::to_value(records.as_ref()).ok())
                    else {
                        return false;
                    };
                    if super::checkpoint_centers(&records).is_none() {
                        return false;
                    }
                    let Some(part) = points_in(&records) else {
                        return false;
                    };
                    points.extend(part);
                    points.len() <= 100_000
                });
            if complete {
                let profile = json!({"kind":"sketch","value":sketch_id});
                let outline = super::profile::sweep_enclosure(Some(&profile), ctx)
                    .ok_or("an outside cut profile is not resolved; not supported yet")?;
                points.extend(outline);
                return enclose_outside(sketch_id, profiles, ctx, points, 0.01)
                    .map(|id| (id, false));
            }
        }
    }
    if let Ok(id) = legacy_outside_region(feature, sketch_id, profiles, ctx) {
        return Ok((id, false));
    }
    let mut points = points_in(ctx.geometry).unwrap_or_default();
    let mut length: f64 = 0.0;
    if ctx.arena("features").len() > 10_000 || ctx.sketches.len() > 10_000 {
        return Err("an outside cut has no bounded enclosure; not supported yet".to_owned());
    }
    for row in ctx.arena("features") {
        let op = super::operation(row);
        for side in ["side", "first", "second"] {
            if let Some(value) = number(
                op.get("extent")
                    .and_then(|v| v.get(side))
                    .and_then(|v| v.pointer("/termination/length")),
            ) {
                length = length.max(value.abs());
            }
        }
    }
    for id in ctx.sketches.keys() {
        if let Some(part) =
            super::profile::sweep_enclosure(Some(&json!({"kind":"sketch","value":id})), ctx)
        {
            points.extend(part);
        }
        if points.len() > 100_000 {
            return Err("an outside cut has no bounded enclosure; not supported yet".to_owned());
        }
    }
    if points.is_empty() {
        return Err("an outside cut has no bounds; not supported yet".to_owned());
    }
    // Stated sweep lengths contribute in every direction, independent of start mode.
    let original = points.clone();
    for point in original {
        points.push(point.map(|v| v - length));
        points.push(point.map(|v| v + length));
    }
    enclose_outside(sketch_id, profiles, ctx, points, 10.0).map(|id| (id, true))
}

#[cfg(test)]
mod outside_tests {
    use super::*;

    #[test]
    fn missing_bounds_and_unresolved_profiles_have_distinct_reasons() {
        let model = json!({"features":[], "points":[]});
        let mut ctx = Context::testing(&model);
        let feature = json!({"id":"cut", "ordinal":1});
        let missing =
            outside_region(&feature, "missing", &json!({"type":"all"}), &mut ctx).unwrap_err();
        assert!(missing.contains("no bounds"), "{missing}");
        let unresolved =
            outside_region(&feature, "missing", &json!({"type":"unresolved"}), &mut ctx)
                .unwrap_err();
        assert!(
            unresolved.contains("profile is not resolved"),
            "{unresolved}"
        );
    }
}

/// Rebuild the helper boundary and tangent extensions; preserve the source curves and frame.
pub(crate) fn rebuild_outside(
    history: &mut super::History,
    at: usize,
    bodies: &[crate::verify::Placed],
) -> Result<(), String> {
    let refused = "the outside cut region could not be rebuilt";
    let cut = history.features.get(at).ok_or(refused)?;
    let bounds = cut.get(OUTSIDE_BOUNDS).ok_or(refused)?;
    let read = |key: &str| -> Result<[f64; 3], String> {
        serde_json::from_value(bounds.get(key).cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())
    };
    let frame = (read("origin")?, read("x")?, read("y")?);
    let entities: Vec<Value> =
        serde_json::from_value(bounds.get("entities").cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())?;
    let sketch = cut.get("sketch").and_then(Value::as_u64).ok_or(refused)?;
    if bodies.is_empty() || bodies.len() > 10_000 {
        return Err(refused.to_owned());
    }
    // A revolved region is sized around its axis and records no rectangle margin.
    if super::revolve::open::is_region(cut) {
        let copy = super::revolve::open::rebuilt(sketch, frame, &entities, bounds, bodies)?;
        return replace_region(history, at, sketch, copy);
    }
    let margin = bounds
        .get("margin")
        .and_then(Value::as_f64)
        .ok_or(refused)?;
    let mut points = Vec::new();
    if bounds.get("open_side").is_some() {
        let (origin, x, y) = frame;
        for [u, v] in super::open_region::spline_poles(&entities) {
            let mut point = origin;
            for ((value, x), y) in point.iter_mut().zip(x).zip(y) {
                *value += u * x + v * y;
            }
            points.push(point);
        }
    }
    for body in bodies {
        let center = body.center.ok_or(refused)?;
        let lengths = body.lengths.ok_or(refused)?;
        for sx in [-0.5, 0.5] {
            for sy in [-0.5, 0.5] {
                for sz in [-0.5, 0.5] {
                    let mut point = center;
                    for ((value, length), sign) in point.iter_mut().zip(lengths).zip([sx, sy, sz]) {
                        *value += length * sign;
                    }
                    points.push(point);
                }
            }
        }
    }
    let copy = enclosed_sketch_side(
        sketch,
        frame,
        entities,
        points,
        margin,
        None,
        bounds.get("open_side"),
    )?;
    replace_region(history, at, sketch, copy)
}

/// Whether the feature cuts with a region closed around an open profile.
pub(crate) fn is_open_cut(cut: &Value) -> bool {
    // A revolved region has no first exit along an extension to end at.
    cut.get("operation").and_then(Value::as_str) == Some("cut")
        && !super::revolve::open::is_region(cut)
        && cut
            .get(OUTSIDE_BOUNDS)
            .is_some_and(|bounds| bounds.get("open_side").is_some())
}

/// Close the region of the open profile cut at `at` where its extensions first leave the body.
pub(crate) fn stop_at_first_exit(
    history: &mut super::History,
    at: usize,
    stops: &[super::Stop],
) -> Result<(), String> {
    let refused = "the open profile cut cannot be ended at the first exit from the body";
    let cut = history.features.get(at).ok_or(refused)?;
    let bounds = cut.get(OUTSIDE_BOUNDS).ok_or(refused)?;
    let read = |key: &str| -> Result<[f64; 3], String> {
        serde_json::from_value(bounds.get(key).cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())
    };
    let corner = |key: &str| -> Result<[f64; 2], String> {
        serde_json::from_value(bounds.get(key).cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())
    };
    let frame = (read("origin")?, read("x")?, read("y")?);
    let [left, bottom] = corner("low")?;
    let [right, top] = corner("high")?;
    let entities: Vec<Value> =
        serde_json::from_value(bounds.get("entities").cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())?;
    let margin = bounds
        .get("margin")
        .and_then(Value::as_f64)
        .ok_or(refused)?;
    let sketch = cut.get("sketch").and_then(Value::as_u64).ok_or(refused)?;
    let mut profile = super::open_region::spline_poles(&entities);
    profile.extend(entities.iter().flat_map(curve_extent));
    let corners = super::open_region::narrowed(
        [[left, bottom], [right, bottom], [right, top], [left, top]],
        stops,
        &profile,
    )
    .ok_or(refused)?;
    let copy = enclosed_in(
        sketch,
        frame,
        entities,
        corners,
        margin,
        None,
        bounds.get("open_side"),
    )?;
    replace_region(history, at, sketch, copy)
}

/// Give the cut at `at` the region in `copy`, a rebuilt row of its region sketch.
fn replace_region(
    history: &mut super::History,
    at: usize,
    sketch: u64,
    mut copy: Value,
) -> Result<(), String> {
    let refused = "the outside cut region could not be rebuilt";
    let crossing_selection = copy
        .as_object_mut()
        .and_then(|fields| fields.remove(OUTSIDE_PROFILES));
    let bounds = copy
        .as_object_mut()
        .and_then(|fields| fields.remove(OUTSIDE_BOUNDS))
        .ok_or(refused)?;
    // Only the outline changes: the sketch keeps the unique name it was given in the history.
    let outline = copy
        .as_object_mut()
        .and_then(|fields| fields.remove("sketch"))
        .ok_or(refused)?;
    let target = history
        .features
        .iter_mut()
        .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(sketch))
        .and_then(Value::as_object_mut)
        .ok_or(refused)?;
    target.insert("sketch".to_owned(), outline);
    let cut = history
        .features
        .get_mut(at)
        .and_then(Value::as_object_mut)
        .ok_or(refused)?;
    if bounds.get("open_side").is_some() {
        cut.insert(
            "profiles".to_owned(),
            crossing_selection.unwrap_or_else(|| json!({"type":"all"})),
        );
    }
    cut.insert(OUTSIDE_BOUNDS.to_owned(), bounds);
    Ok(())
}

#[cfg(test)]
mod measured_outside_tests {
    use super::*;

    #[test]
    fn rebuild_measured_rectangle_preserves_profile_and_limits() {
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let entities = vec![
            json!({"id":"island", "geometry":{"kind":"circle", "center":{"u":0.0,"v":0.0},"radius":1.0}}),
        ];
        let mut original = enclosed_sketch(
            1,
            frame,
            entities.clone(),
            vec![[-2.0; 3], [2.0; 3]],
            0.01,
            None,
        )
        .unwrap();
        original["name"] = json!("Outside cut region 2");
        let cut = json!({"id":2,"sketch":1, OUTSIDE_BOUNDS:original[OUTSIDE_BOUNDS]});
        let mut history = super::super::History {
            features: vec![original, cut],
            ..Default::default()
        };
        let body = crate::verify::Placed {
            center: Some([10.0; 3]),
            lengths: Some([8.0; 3]),
            size: None,
            volume: None,
            faces: None,
        };
        assert_eq!(
            crate::verify::outside_contained(
                &history.features[1][OUTSIDE_BOUNDS],
                None,
                Some(&[body]),
                None
            ),
            Err(crate::verify::OUTSIDE_TOO_SMALL.to_owned())
        );
        let outline = history.features[0]["sketch"].clone();
        rebuild_outside(&mut history, 1, &[body]).unwrap();
        assert_eq!(history.features[0]["name"], "Outside cut region 2");
        assert_ne!(history.features[0]["sketch"], outline);
        assert!(crate::verify::outside_contained(
            &history.features[1][OUTSIDE_BOUNDS],
            None,
            Some(&[body]),
            None
        )
        .is_ok());
        assert_eq!(
            history.features[1][OUTSIDE_BOUNDS]["entities"],
            json!(entities)
        );
        let oversized = crate::verify::Placed {
            center: Some([1e10; 3]),
            ..body
        };
        let before = history.features.clone();
        assert!(rebuild_outside(&mut history, 1, &[oversized]).is_err());
        assert_eq!(history.features, before);
    }

    /// A revolved region records its extent around the axis and no rectangle margin.
    #[test]
    fn rebuild_grows_a_revolved_region_to_the_measured_body() {
        let entities = json!([{"id":"profile", "geometry":{"kind":"line",
            "start":{"u":-2.0,"v":2.0}, "end":{"u":2.0,"v":2.0}}}]);
        let bounds = json!({
            "origin":[0.0, 0.0, 0.0], "x":[1.0, 0.0, 0.0], "y":[0.0, 1.0, 0.0],
            "entities":entities, "open_side":"left",
            "axis":{"origin":[0.0, 0.0, 0.0], "direction":[1.0, 0.0, 0.0],
                "low":-3.0, "high":3.0, "radius":3.0},
        });
        let mut history = super::super::History {
            features: vec![
                json!({"id":1, "name":"Open revolve region 1", "sketch":{}}),
                json!({"id":2, "sketch":1, OUTSIDE_BOUNDS:bounds}),
            ],
            ..Default::default()
        };
        let body = crate::verify::Placed {
            center: Some([0.0; 3]),
            lengths: Some([8.0; 3]),
            size: None,
            volume: None,
            faces: None,
        };
        let holds = |history: &super::super::History| {
            super::super::revolve::open::contains(
                &history.features[1][OUTSIDE_BOUNDS]["axis"],
                &[body],
            )
        };
        assert_eq!(holds(&history), Some(false));
        rebuild_outside(&mut history, 1, &[body]).unwrap();
        assert_eq!(holds(&history), Some(true));
        assert_eq!(history.features[0]["name"], "Open revolve region 1");
        assert_ne!(history.features[0]["sketch"], json!({}));
    }
}

#[cfg(test)]
mod object_start_tests {
    use super::*;

    #[test]
    fn port_slice_offset_extrude_parallel_object_start_preserves_signed_offset_and_direction() {
        for forward in [false, true] {
            for offset in [-3.0, 3.0] {
                for normal in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
                    assert_eq!(
                        object_start_height(
                            [4.0, 6.0, 11.0],
                            normal,
                            [2.0, 1.0, 4.0],
                            [0.0, 0.0, 1.0],
                            offset,
                            forward,
                        )
                        .unwrap(),
                        7.0 + if forward { offset } else { -offset }
                    );
                }
            }
        }
    }

    #[test]
    fn port_slice_offset_extrude_object_start_refuses_nonfinite_height() {
        assert!(object_start_height(
            [0.0, 0.0, f64::MAX],
            [0.0, 0.0, 1.0],
            [0.0; 3],
            [0.0, 0.0, 1.0],
            f64::MAX,
            true,
        )
        .is_err());
    }

    #[test]
    fn port_slice_offset_extrude_nonparallel_object_start_is_refused() {
        assert!(object_start_height(
            [0.0, 0.0, 9.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
            [0.0, 0.0, 1.0],
            2.0,
            true,
        )
        .unwrap_err()
        .contains("not parallel"));
    }
}

#[cfg(test)]
mod open_cut_tests {
    use super::*;

    #[test]
    fn a_spline_cut_rebuilds_after_body_growth() {
        let entities = vec![
            json!({"id":"first","geometry":{"kind":"line","start":{"u":-3.0,"v":0.0},"end":{"u":-1.0,"v":0.0}}}),
            json!({"id":"second","geometry":{"kind":"nurbs","curve":{"degree":3,"periodic":false,
                "knots":[0.0,0.0,0.0,0.0,1.0,1.0,1.0,1.0],"poles":{"kind":"polynomial","points":[
                {"u":-1.0,"v":0.0},{"u":0.0,"v":0.0},{"u":1.0,"v":1.0},{"u":1.0,"v":2.0}]}}}}),
        ];
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        for side in ["left", "right"] {
            let region = enclosed_sketch_side(
                1,
                frame,
                entities.clone(),
                vec![[-4.0; 3], [4.0; 3]],
                0.01,
                None,
                Some(&json!(side)),
            )
            .unwrap();
            let outline = region["sketch"].clone();
            let cut = json!({"id":2,"sketch":1, OUTSIDE_BOUNDS:region[OUTSIDE_BOUNDS]});
            let mut history = super::super::History {
                features: vec![region, cut],
                ..Default::default()
            };
            let body = crate::verify::Placed {
                center: Some([0.0; 3]),
                lengths: Some([40.0; 3]),
                size: None,
                volume: None,
                faces: None,
            };
            rebuild_outside(&mut history, 1, &[body]).unwrap();
            assert_ne!(history.features[0]["sketch"], outline);
            assert_eq!(history.features[1][OUTSIDE_BOUNDS]["open_side"], side);
            assert_eq!(
                history.features[1][OUTSIDE_BOUNDS]["entities"],
                json!(entities)
            );
        }
    }

    #[test]
    fn a_cut_ends_between_the_legs_of_a_u() {
        let line = json!({"id":"line","geometry":{"kind":"line",
            "start":{"u":0.5,"v":8.0},"end":{"u":1.5,"v":8.0}}});
        let region = enclosed_sketch_side(
            1,
            ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            vec![line],
            vec![[0.0; 3], [10.0; 3]],
            0.01,
            None,
            Some(&json!("left")),
        )
        .unwrap();
        let cut = json!({"id":2,"sketch":1,"operation":"cut",
            OUTSIDE_BOUNDS:region[OUTSIDE_BOUNDS]});
        assert!(is_open_cut(&cut));
        let mut history = super::super::History {
            features: vec![region, cut],
            ..Default::default()
        };
        // The top edges of the two legs, on the wall of the cut.
        let edge = |a: f64, b: f64| crate::verify::ReplayedEdge {
            start: [a, 8.0, 0.0],
            end: [b, 8.0, 0.0],
            mid: [(a + b) / 2.0, 8.0, 0.0],
            length: b - a,
            name: String::new(),
            index: None,
            circle: None,
        };
        let bounds = &history.features[1][OUTSIDE_BOUNDS];
        let stops =
            super::super::second_parts(bounds, &[], &[edge(0.0, 2.0), edge(8.0, 10.0)]).unwrap();
        let outline = history.features[0]["sketch"].clone();
        stop_at_first_exit(&mut history, 1, &stops).unwrap();
        assert_ne!(history.features[0]["sketch"], outline);
        let bounds = &history.features[1][OUTSIDE_BOUNDS];
        assert!((bounds["high"][0].as_f64().unwrap() - 5.0).abs() < 1e-9);
        assert!(bounds["high"][1].as_f64().unwrap() > 10.0);
        assert!(bounds["low"][0].as_f64().unwrap() < 0.0);
    }

    #[test]
    fn crossing_complement_uses_a_hole_selection() {
        let arc = json!({"id":"arc","geometry":{"kind":"arc",
            "center":{"u":0.0,"v":0.0},"radius":1.0,
            "start_angle":0.0,"end_angle":3.0 * std::f64::consts::FRAC_PI_2}});
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let region = enclosed_sketch_side(
            1,
            frame,
            vec![arc],
            vec![[-3.0; 3], [3.0; 3]],
            0.01,
            None,
            Some(&json!("right")),
        )
        .unwrap();
        let selection = &region[OUTSIDE_PROFILES];
        let meeting: [f64; 2] =
            serde_json::from_value(region[OUTSIDE_BOUNDS]["meeting"].clone()).unwrap();
        assert!((meeting[0] - 1.0).abs() < 1e-9 && (meeting[1] + 1.0).abs() < 1e-9);
        assert_eq!(selection["type"], "whole_boundaries");
        assert_eq!(selection["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(
            selection["profiles"][0]["holes"].as_array().unwrap().len(),
            1
        );
    }

    #[test]
    fn a_cut_of_proven_bodies_names_them() {
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let entities: Vec<Value> = (0..4)
            .map(|k| {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                json!({"id":format!("line{k}"),"sketch":"profile","geometry":{"kind":"line",
                    "start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}})
            })
            .collect();
        let model = json!({"sketches":[{"id":"profile","placement":{"kind":"resolved","frame":{
                "origin":{"x":0.0,"y":0.0,"z":0.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0},
                "normal":{"x":0.0,"y":0.0,"z":1.0}}}}],
            "sketch_entities":entities,"features":[]});
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let cut = |proven: Option<&str>, version: crate::SolidCraftVersion| {
            let mut ctx = Context::testing(&model);
            ctx.target_version = version;
            ctx.named_bodies = vec![
                ("first".into(), "Body 1".into()),
                ("second".into(), "Body 2".into()),
            ];
            let (_, mapped) =
                super::super::sketch::synthesized(1, "Profile", frame, &entities).unwrap();
            ctx.sketches.insert("profile".into(), mapped);
            let mut definition = json!({"profile":{"kind":"sketch","value":"profile"},"op":"cut",
                "solid":true,"start":{"kind":"profile_plane"},"direction":{"kind":"profile_normal"},
                "extent":{"kind":"one_sided","side":{"termination":{"kind":"blind","length":4.0},"draft":0.0}}});
            if let Some(body) = proven {
                definition["targets"] = json!({"kind":"bodies","value":[body]});
            }
            map(&json!({"id":"cut","ordinal":1}), &definition, &mut ctx, &[])
        };
        let newest = crate::SolidCraftVersion::default();
        assert_eq!(
            cut(Some("second"), newest).unwrap()["targets"],
            json!(["Body 2"])
        );
        assert!(cut(None, newest).unwrap().get("targets").is_none());
        let unnamed = cut(Some("third"), newest).unwrap_err();
        assert!(unnamed.contains("has not named"), "{unnamed}");
        let old = cut(Some("second"), crate::SolidCraftVersion::V0_45_0).unwrap_err();
        assert!(old.contains("before SolidCraft 0.69.0"), "{old}");
    }

    #[test]
    fn full_l_cut_row_maps_and_rebuilds_after_body_growth() {
        let entities = vec![
            json!({"id":"first","sketch":"profile","geometry":{"kind":"line","start":{"u":-1.0,"v":0.0},"end":{"u":0.0,"v":0.0}}}),
            json!({"id":"second","sketch":"profile","geometry":{"kind":"line","start":{"u":0.0,"v":0.0},"end":{"u":0.0,"v":1.0}}}),
        ];
        let model = json!({"sketches":[{"id":"profile","placement":{"kind":"resolved","frame":{"origin":{"x":0.0,"y":0.0,"z":0.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0},"normal":{"x":0.0,"y":0.0,"z":1.0}}}}],
            "sketch_entities":entities,"features":[{"id":"base","ordinal":0,"definition":{"kind":"operation","value":{"kind":"block","value":{"dimensions":[4.0,4.0,4.0],"placement":[[1.0,0.0,0.0,-2.0],[0.0,1.0,0.0,-2.0],[0.0,0.0,1.0,-2.0]]}}}}]});
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        for side in ["left", "right"] {
            let mut ctx = Context::testing(&model);
            let (_, mapped) =
                super::super::sketch::synthesized(1, "Profile", frame, &entities).unwrap();
            ctx.sketches.insert("profile".into(), mapped);
            let definition = json!({"profile":{"kind":"sketch","value":"profile"},"op":"cut","open_side":side,"solid":true,
                "start":{"kind":"profile_plane"},"direction":{"kind":"profile_normal"},"extent":{"kind":"one_sided","side":{"termination":{"kind":"blind","length":4.0},"draft":0.0}}});
            let cut = map(&json!({"id":"cut","ordinal":1}), &definition, &mut ctx, &[]).unwrap();
            assert_eq!(cut["profiles"], json!({"type":"all"}));
            assert_eq!(cut[OUTSIDE_BOUNDS]["open_side"], side);
            let region = ctx
                .extra
                .iter()
                .find(|r| r["id"] == cut["sketch"])
                .unwrap()
                .clone();
            // Each emitted boundary vertex belongs to exactly two curves: one closed loop.
            let check = |region: &Value| {
                let curves = region["sketch"]["curves"].as_array().unwrap();
                let mut degree = std::collections::BTreeMap::new();
                for c in curves {
                    for key in ["a", "b"] {
                        *degree.entry(c[key].as_u64().unwrap()).or_insert(0) += 1;
                    }
                }
                assert!(degree.values().all(|d| *d == 2));
            };
            check(&region);
            let mut history = super::super::History {
                features: vec![region.clone(), cut],
                ..Default::default()
            };
            let body = crate::verify::Placed {
                center: Some([0.0; 3]),
                lengths: Some([20.0; 3]),
                size: None,
                volume: None,
                faces: None,
            };
            rebuild_outside(&mut history, 1, &[body]).unwrap();
            assert_ne!(region["sketch"], history.features[0]["sketch"]);
            assert_eq!(history.features[1][OUTSIDE_BOUNDS]["open_side"], side);
            assert!(crate::verify::outside_contained(
                &history.features[1][OUTSIDE_BOUNDS],
                None,
                Some(&[body]),
                None
            )
            .is_ok());
            check(&history.features[0]);
        }
    }

    fn open_cut_model() -> Value {
        json!({"sketches":[{"id":"profile","placement":{"kind":"resolved","frame":{"origin":{"x":0.0,"y":0.0,"z":0.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0},"normal":{"x":0.0,"y":0.0,"z":1.0}}}}],
            "sketch_entities":[
                {"id":"first","sketch":"profile","geometry":{"kind":"line","start":{"u":-1.0,"v":0.0},"end":{"u":1.0,"v":0.0}}},
                {"id":"center","sketch":"profile","geometry":{"kind":"point","position":{"u":0.5,"v":0.5}}}
            ],
            "feature_input_topologies":[{"id":"input","input_of":"cut","faces":["near","far"]}],
            "features":[{"id":"base","ordinal":0,"definition":{"kind":"operation","value":{"kind":"block","value":{"dimensions":[4.0,4.0,4.0],"placement":[[1.0,0.0,0.0,-2.0],[0.0,1.0,0.0,-2.0],[0.0,0.0,1.0,-2.0]]}}}}]})
    }

    fn mapped_open_cut(ctx: &mut Context, model: &Value, extent: Value) -> Result<Value, String> {
        let entities = model["sketch_entities"].as_array().unwrap();
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let id = ctx.id();
        let (_, mapped) =
            super::super::sketch::synthesized(id, "Profile", frame, entities).unwrap();
        ctx.sketches.insert("profile".into(), mapped);
        let definition = json!({"profile":{"kind":"sketch","value":"profile"},"op":"cut","open_side":"left","solid":true,
            "start":{"kind":"profile_plane"},"direction":{"kind":"profile_normal"},"extent":extent});
        let seed = json!({"type":"extrude","operation":"new_body","name":"Seed"});
        map(
            &json!({"id":"cut","name":"Cut","ordinal":1}),
            &definition,
            ctx,
            &[seed],
        )
    }

    #[test]
    fn a_hole_center_in_the_profile_sketch_does_not_stop_an_open_cut() {
        let model = open_cut_model();
        let mut ctx = Context::testing(&model);
        let extent =
            json!({"kind":"one_sided","side":{"termination":{"kind":"blind","length":4.0}}});
        let cut = mapped_open_cut(&mut ctx, &model, extent).unwrap();
        // The cut uses its own region sketch, so the sketch stays free for a hole.
        assert_ne!(json!(ctx.sketches["profile"].feature), cut["sketch"]);
        assert!(ctx
            .extra
            .iter()
            .any(|row| row["type"] == "sketch" && row["id"] == cut["sketch"]));
        assert_eq!(cut[OUTSIDE_BOUNDS]["open_side"], "left");
    }

    #[test]
    fn an_open_cut_to_the_next_face_needs_the_result_beyond_its_drawn_profile() {
        let model = open_cut_model();
        let mut ctx = Context::testing(&model);
        let extent = json!({"kind":"one_sided","side":{"termination":{"kind":"through_next"}}});
        let cut = mapped_open_cut(&mut ctx, &model, extent).unwrap();
        // The stored input proves the first face over the drawn profile only, so it is not used.
        assert_eq!(cut["extent"]["through_all"], true);
        assert_eq!(cut[super::super::next_end::NEXT_RESULT], true);
        let faces = json!({"kind":"one_sided","side":{"termination":{"kind":"to_shape","target":{
            "kind":"historical","value":{"state":"input","faces":["near","far"]}}}}});
        let mut ctx = Context::testing(&model);
        let why = mapped_open_cut(&mut ctx, &model, faces).unwrap_err();
        assert!(why.contains("whole cut region"), "{why}");
    }

    #[test]
    fn an_open_cut_to_the_next_face_on_both_sides_is_proven_once() {
        let mut model = open_cut_model();
        model["feature_input_topologies"] = json!([]);
        let mut ctx = Context::testing(&model);
        let next = json!({"termination":{"kind":"through_next"}});
        let extent = json!({"kind":"two_sided","first":next,"second":next});
        let second = mapped_open_cut(&mut ctx, &model, extent).unwrap();
        let first = ctx.extra.last().unwrap();
        for half in [first, &second] {
            assert_eq!(half["extent"]["through_all"], true);
        }
        assert_ne!(
            first["extent"]["direction"], second["extent"]["direction"],
            "each half runs its own way"
        );
        // The comparison runs after both halves.
        let mark = super::super::next_end::NEXT_RESULT;
        assert!(first.get(mark).is_none());
        assert_eq!(second[mark], true);
    }

    #[test]
    fn both_halves_of_a_two_sided_open_cut_are_proven_on_their_own_region() {
        let model = open_cut_model();
        let mut ctx = Context::testing(&model);
        let extent = json!({"kind":"two_sided",
            "first":{"termination":{"kind":"blind","length":2.0}},
            "second":{"termination":{"kind":"through_all"}}});
        let second = mapped_open_cut(&mut ctx, &model, extent).unwrap();
        let first = ctx.extra.last().unwrap().clone();
        assert_eq!(first["type"], "extrude");
        assert_ne!(first["sketch"], second["sketch"]);
        let regions: Vec<_> = ctx
            .extra
            .iter()
            .filter(|row| row["type"] == "sketch")
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(
            regions,
            vec![first["sketch"].clone(), second["sketch"].clone()]
        );

        // Place the rows and their proofs as the history mapper does.
        let mut features = ctx.extra.clone();
        features.push(second.clone());
        let main = features.len() - 1;
        let mut blends = std::mem::take(&mut ctx.blends);
        for pending in &mut blends {
            pending.feature = pending.extra.unwrap_or(main);
        }
        let mut mapping = super::super::Mapping {
            withdrawn: Vec::new(),
            notes: Default::default(),
            result: Ok(super::super::History {
                features,
                blends,
                ..Default::default()
            }),
            features: Vec::new(),
            references: Default::default(),
            keep_sketches: true,
        };
        let mut checked = Vec::new();
        super::super::prove_blends(
            &mut mapping,
            |_, _, _| Err("no replay is needed".to_owned()),
            |_, _| super::super::infer::Fit::Unknown,
            |history, id, last, check| {
                let row = history.features.iter().find(|row| row["id"] == id).unwrap();
                assert!(row.get(OUTSIDE_BOUNDS).is_some());
                checked.push((json!(id), last, check));
                Ok(super::super::infer::Fit::Matches(
                    super::super::infer::Measure {
                        against: dutchman_core::InferredAgainst::StoredBodies,
                        deviation: None,
                    },
                ))
            },
            |_, _, _| Ok(super::super::infer::Fit::Unknown),
            |_, _| Err(String::new()),
        );
        assert_eq!(
            checked,
            vec![
                (
                    first["id"].clone(),
                    false,
                    super::super::ResultCheck::Outside
                ),
                (
                    second["id"].clone(),
                    true,
                    super::super::ResultCheck::Outside
                )
            ]
        );
        for row in &mapping.result.unwrap().features {
            let fields = row.as_object().unwrap();
            assert!(fields.keys().all(|key| !key.starts_with('_')), "{row}");
        }
    }

    #[test]
    fn a_rebuilt_region_still_holds_a_profile_that_reaches_past_the_body() {
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let entities = vec![
            json!({"id":"long","geometry":{"kind":"line","start":{"u":-30.0,"v":0.0},"end":{"u":30.0,"v":0.0}}}),
        ];
        let side = json!("left");
        let original = enclosed_sketch_side(
            1,
            frame,
            entities,
            vec![[-2.0; 3], [2.0; 3]],
            0.01,
            None,
            Some(&side),
        )
        .unwrap();
        let cut = json!({"id":2,"sketch":1, OUTSIDE_BOUNDS:original[OUTSIDE_BOUNDS]});
        let mut history = super::super::History {
            features: vec![original, cut],
            ..Default::default()
        };
        // Taller than the first boundary, and narrower than the profile.
        let body = crate::verify::Placed {
            center: Some([0.0; 3]),
            lengths: Some([10.0, 100.0, 10.0]),
            size: None,
            volume: None,
            faces: None,
        };
        rebuild_outside(&mut history, 1, &[body]).unwrap();
        let bounds = &history.features[1][OUTSIDE_BOUNDS];
        assert!(bounds["low"][0].as_f64().unwrap() < -30.0, "{bounds}");
        assert!(bounds["high"][0].as_f64().unwrap() > 30.0, "{bounds}");
        assert!(bounds["high"][1].as_f64().unwrap() > 50.0, "{bounds}");
    }
}

#[cfg(test)]
mod normal_object_offset_tests {
    use super::*;

    #[test]
    fn object_offset_mirror_turns_only_the_travel() {
        let mut feature = json!({"extent":{"direction":"positive","start_offset":"3 mm",
            "to":[0.0,0.0,12.0]}});
        turn_travel(&mut feature);
        assert_eq!(feature["extent"]["direction"], "negative");
        assert_eq!(feature["extent"]["start_offset"], "3 mm");
        assert_eq!(feature["extent"]["to"], json!([0.0, 0.0, 12.0]));
        turn_travel(&mut feature);
        assert_eq!(feature["extent"]["direction"], "positive");
    }
}

#[cfg(test)]
mod sole_target_tests {
    #[test]
    fn a_through_all_cut_of_a_body_only_named_as_a_target_names_the_release_below_0_69() {
        let older: crate::SolidCraftVersion = "0.68.0".parse().unwrap();
        let why = super::sole_target_cut(true, false, older).unwrap_err();
        assert!(why.contains("needs SolidCraft 0.69 or newer"), "{why}");
        assert!(super::sole_target_cut(true, false, "0.69.0".parse().unwrap()).is_ok());
        let why = super::sole_target_cut(false, false, older).unwrap_err();
        assert!(
            why.ends_with("resolve its body-producing feature first"),
            "{why}"
        );
    }
}
