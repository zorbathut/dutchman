//! Which closed profiles of a sketch a feature uses, as a SolidCraft profile selection.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::crossing::{Rim, Unsettled};
use super::sketch::{Curve, Mapped, Shape, P2};
use super::Context;

/// V11 operations use either PlanarProfileRef directly or ProfileRef's planar arm.
/// Spatial arms stay intact so the mapper names the unsupported profile form.
pub(super) fn planar(reference: &Value) -> &Value {
    if reference.get("kind").and_then(Value::as_str) == Some("planar") {
        reference.get("value").unwrap_or(&Value::Null)
    } else {
        reference
    }
}

/// A Feature profile takes the complete curve result, rather than an opaque native pick.
/// Resolve only an earlier, active planar sketch operation. Normalize the mapping copy so
/// region selection, cap proving, and sketch-curve classification see the same reference.
pub(super) fn resolve_sketch_features(model: &mut Value, target: crate::SolidCraftVersion) {
    if target < crate::SolidCraftVersion::V0_45_0 {
        return;
    }
    let profile_sketches: BTreeSet<String> = model
        .get("sketch_entities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entity| profile_curve(entity))
        .filter_map(|entity| entity.get("sketch").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    let Some(features) = model.get_mut("features").and_then(Value::as_array_mut) else {
        return;
    };
    let sketches: BTreeMap<String, (u64, String)> = features
        .iter()
        .filter_map(|feature| {
            if feature.pointer("/definition/kind").and_then(Value::as_str) != Some("operation")
                || super::operation_kind(feature) != Some("sketch")
                || feature.get("suppressed").and_then(Value::as_bool) != Some(false)
            {
                return None;
            }
            let binding = super::operation(feature).get("sketch")?;
            if binding.get("kind").and_then(Value::as_str) != Some("planar") {
                return None;
            }
            Some((
                feature.get("id")?.as_str()?.to_owned(),
                (
                    feature.get("ordinal")?.as_u64()?,
                    binding.get("sketch")?.as_str()?.to_owned(),
                ),
            ))
        })
        .collect();
    for feature in features {
        let Some(ordinal) = feature.get("ordinal").and_then(Value::as_u64) else {
            continue;
        };
        let path = match super::operation_kind(feature) {
            Some("extrude") => "/definition/value/value/profile",
            Some("revolve")
                if super::operation(feature)
                    .pointer("/construction/kind")
                    .and_then(Value::as_str)
                    == Some("resolved") =>
            {
                "/definition/value/value/construction/value/profile"
            }
            _ => continue,
        };
        let Some(reference) = feature.pointer_mut(path) else {
            continue;
        };
        let reference = if reference.get("kind").and_then(Value::as_str) == Some("planar") {
            let Some(value) = reference.get_mut("value") else {
                continue;
            };
            value
        } else {
            reference
        };
        if reference.get("kind").and_then(Value::as_str) != Some("feature") {
            continue;
        }
        let Some((source_ordinal, sketch)) = reference
            .get("value")
            .and_then(Value::as_str)
            .and_then(|id| sketches.get(id))
        else {
            continue;
        };
        if *source_ordinal < ordinal && profile_sketches.contains(sketch) {
            *reference = json!({"kind": "sketch", "value": sketch});
        }
    }
}

/// Points and infinite reference axes cannot bound a profile, even when a sketch has a
/// resolved frame. Unknown curve kinds still reach the sketch mapper's existing refusal.
pub(super) fn profile_curve(entity: &Value) -> bool {
    entity.get("construction").and_then(Value::as_bool) != Some(true)
        && entity
            .pointer("/geometry/kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| !matches!(kind, "point" | "reference_line"))
}

/// Whether the curves are texts and nothing else.
fn only_text(entities: &[&Value]) -> bool {
    !entities.is_empty()
        && entities
            .iter()
            .all(|entity| entity.pointer("/geometry/kind").and_then(Value::as_str) == Some("text"))
}

/// Proves that no region of the sketch has a hole: its profile loops hold every solid curve,
/// and none of them lies inside, touches or crosses another.
pub(super) fn without_inner_loops(ctx: &Context, sketch: &str) -> bool {
    let Some(row) = ctx.row("sketches", sketch) else {
        return false;
    };
    let entities = sketch_entities(ctx, sketch);
    let listed: BTreeSet<&str> = super::crossing::loops(row)
        .into_iter()
        .flatten()
        .filter_map(|member| member.get("entity").and_then(Value::as_str))
        .collect();
    entities
        .iter()
        .filter(|entity| profile_curve(entity))
        .all(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| listed.contains(id))
        })
        && super::crossing::apart(row, &entities)
}

/// Prove that all stated solid curves form exactly one simple line region.
/// This replaces no ambiguous selection: several rings and incomplete proofs fail.
fn only_line_region(entities: &[&Value]) -> bool {
    super::infer::line_rings::recover(entities).is_some_and(|source| {
        super::crossing::loop_regions(&source, entities)
            .is_some_and(|regions| regions == vec![vec![0]])
    })
}

const UNSETTLED_PARTS: &str = "it picks a part of a sketch without saying which region, and the sketch does not hold exactly one closed region";

fn is_text(entity: &Value) -> bool {
    entity.pointer("/geometry/kind").and_then(Value::as_str) == Some("text")
}

/// Whether a profile reference picks part of a sketch that also holds a text. SolidCraft sets
/// the letters as curves of the sketch, so they could divide or join the picked regions.
fn beside_text(reference: Option<&Value>, sketch: &str, ctx: &Context) -> bool {
    reference
        .map(planar)
        .and_then(|reference| reference.get("kind"))
        .and_then(Value::as_str)
        != Some("sketch")
        && holds_text(ctx, sketch)
}

pub(super) fn holds_text(ctx: &Context, sketch: &str) -> bool {
    sketch_entities(ctx, sketch).into_iter().any(is_text)
}

/// The sketch a profile reference uses, and the SolidCraft profile selection for it.
pub(super) fn profile(profile: Option<&Value>, ctx: &Context) -> Result<(String, Value), String> {
    let (sketch, selection) = profile_beside_text(profile, ctx)?;
    if beside_text(profile, &sketch, ctx) {
        return Err(
            "its profile is picked in a sketch that also holds a text; only an extrude supports \
             that yet"
                .to_owned(),
        );
    }
    Ok((sketch, selection))
}

/// [`profile`] for a step that then uses the sketch [`without_text`] gives it.
pub(super) fn profile_beside_text(
    profile: Option<&Value>,
    ctx: &Context,
) -> Result<(String, Value), String> {
    let profile = planar(profile.ok_or("it has no profile")?);
    let kind = profile
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let value = profile.get("value").unwrap_or(&Value::Null);
    if kind == "feature" {
        if ctx.target_version < crate::SolidCraftVersion::V0_45_0 {
            return Err(
                "profiles from sketch features require SolidCraft 0.45 or newer; choose a newer target to keep this feature editable"
                    .to_owned(),
            );
        }
        if let Some(producer) = value.as_str().and_then(|id| ctx.row("features", id)) {
            if super::operation_kind(producer) == Some("sketch") {
                if let Some(sketch) = super::operation(producer)
                    .pointer("/sketch/sketch")
                    .and_then(Value::as_str)
                {
                    if !sketch_entities(ctx, sketch).into_iter().any(profile_curve) {
                        return Err(
                            "its sketch feature has no resolved non-construction profile curves; this is not supported yet"
                                .to_owned(),
                        );
                    }
                }
            }
        }
        return Err(
            "its feature profile has no earlier active resolved planar sketch mapping; this is not supported yet"
                .to_owned(),
        );
    }
    if kind == "sketch" {
        let sketch = value
            .as_str()
            .ok_or("reading this profile sketch reference is not supported yet")?;
        if !sketch_entities(ctx, sketch).into_iter().any(profile_curve) {
            return Err(
                "its profile sketch has no resolved non-construction curves; the source must state its profile geometry before this feature can be mapped"
                    .to_owned(),
            );
        }
        let entities = sketch_entities(ctx, sketch);
        if entities.iter().any(|entity| is_text(entity))
            && entities
                .iter()
                .any(|entity| profile_curve(entity) && !is_text(entity))
        {
            // Missing letters could change the body by less than the check allows.
            return Err(
                "its profile takes the letters of a sketch text together with other curves; this \
                 is not supported yet"
                    .to_owned(),
            );
        }
        let source = ctx.row("sketches", sketch);
        if let Some(source) =
            source.filter(|row| row.get("letter_loops").and_then(Value::as_bool) == Some(true))
        {
            return letter_regions(ctx, sketch, source, &entities)
                .map(|selection| (sketch.to_owned(), selection));
        }
        // Every loop of the sketch, as the extrude takes them: loops inside loops are holes.
        if let Some(mapped) = ctx.sketches.get(sketch) {
            let every: Vec<usize> = (0..profile_count(ctx, sketch)).collect();
            closed_without_left_out(ctx, sketch, every.iter().copied(), mapped)?;
            if let Some(selection) = nested(ctx, sketch, &every, mapped) {
                return Ok((sketch.to_owned(), selection));
            }
        }
        return Ok((sketch.to_owned(), json!({"type": "all"})));
    }
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{kind} profiles are not mapped yet"))?;
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let selection = match kind {
        "sketch_profiles" => {
            let indices = value
                .get("profiles")
                .and_then(Value::as_array)
                .ok_or("its profile selection is malformed")?;
            let loops = indices
                .iter()
                .map(|index| source_loop(ctx, sketch, index, mapped))
                .collect::<Result<Vec<_>, _>>()?;
            let wanted: Option<Vec<usize>> = indices
                .iter()
                .map(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()))
                .collect();
            if let Some(selection) = wanted.and_then(|wanted| nested(ctx, sketch, &wanted, mapped))
            {
                return Ok((sketch.to_owned(), selection));
            }
            if let Some(selection) = overlapped(indices, ctx, sketch, mapped)? {
                return Ok((sketch.to_owned(), selection));
            }
            // The one loop of a one-loop sketch whose other curves bound no profile: they
            // are written as construction, so the loop's curves are all the sketch has and
            // every profile is exactly the pick. A sketch without such curves keeps its
            // listed loop, so a written design does not change.
            if let ([only], [ring]) = (indices.as_slice(), loops.as_slice()) {
                if only.as_u64() == Some(0)
                    && profile_count(ctx, sketch) == 1
                    && !needs_split(ctx, sketch, only, ring)
                {
                    if let Some(source) = ctx.row("sketches", sketch) {
                        let entities = sketch_entities(ctx, sketch);
                        // Every release in the supported window reads pinched regions, so
                        // the curves written as construction are the ones it would demote.
                        let demoted = super::crossing::demoted(
                            source,
                            &entities,
                            ctx.arena("features"),
                            true,
                        );
                        if !demoted.stray.is_empty() || !demoted.crossing.is_empty() {
                            return Ok((sketch.to_owned(), json!({"type": "all"})));
                        }
                    }
                }
            }
            // The design layer states a whole, hole-free loop selection as profile indices,
            // whether the source listed loops or picked regions. Loops that share an edge or
            // cross bound their regions by points, as region picks do; any other selection
            // keeps its listed loops, so a written design does not change.
            if indices
                .iter()
                .zip(&loops)
                .all(|(index, ring)| !needs_split(ctx, sketch, index, ring))
            {
                let picked: Vec<Value> = indices
                    .iter()
                    .map(|index| json!({"kind": "loops", "outer": index, "holes": []}))
                    .collect();
                if shares_an_edge(&picked, ctx, sketch)
                    || loops_cross(&picked, ctx, sketch)
                    || picked_loops_touch(&picked, ctx, sketch)
                {
                    if let Some(points) = region_points(&picked, ctx, sketch, mapped) {
                        return Ok((
                            sketch.to_owned(),
                            json!({"type": "points", "points": points}),
                        ));
                    }
                }
            }
            let mut selected = Vec::new();
            for (index, ring) in indices.iter().zip(loops) {
                if needs_split(ctx, sketch, index, &ring) {
                    match split_loop(ctx, sketch, index, mapped) {
                        Ok(rings) => selected.extend(rings),
                        // Preserve the existing whole-sketch mapping when every source
                        // loop is taken, including arrangements we cannot split yet.
                        Err(_) if takes_every_loop(ctx, sketch, indices) => {
                            return Ok((sketch.to_owned(), json!({"type": "all"})));
                        }
                        Err(reason) => return Err(reason),
                    }
                } else {
                    selected.push(ring);
                }
            }
            curves(selected)?
        }
        "sketch_regions" => regions(value.get("regions"), ctx, sketch, mapped)?,
        "sketch_entities" => entities(value.get("entities"), mapped)?,
        // Native picks carry no neutral point or index. Infer only a single material
        // region, including a surrounding loop with holes under even-odd nesting.
        // The design reader found neither the sketch nor a stored body to settle the pick, so
        // no reading of the sketch alone is taken: only one that infer::map measures.
        "sketch_selection"
            if value.get("needs_body_check").and_then(Value::as_bool) == Some(true) =>
        {
            return Err(UNSETTLED_PARTS.to_owned());
        }
        "sketch_selection" => {
            if holds_text(ctx, sketch) {
                return Err(
                    "a profile cadmpeg does not resolve, in a sketch that also holds a text, is \
                     not mapped yet: it could be the letters"
                        .to_owned(),
                );
            }
            let count = profile_count(ctx, sketch);
            let source = ctx
                .row("sketches", sketch)
                .ok_or("its sketch has no profiles")?;
            let entities = sketch_entities(ctx, sketch);
            if count == 0 && only_line_region(&entities) {
                // A recovered boundary is still an inferred source selection.
                // Let infer::map confirm it against the feature's source body.
                return Err("its native profile region needs a source body check".into());
            } else if count == 1 {
                closed_without_left_out(ctx, sketch, [0], mapped)?;
                // Other curves of the sketch can divide its one stored loop into several
                // regions, and the source picked one of them: cutting the whole sketch would
                // take them all.
                if split_loop(ctx, sketch, &json!(0), mapped).is_ok_and(|rings| rings.len() > 1) {
                    return Err(
                        "a profile cadmpeg does not resolve, in a sketch whose curves \
                                divide its one profile into several regions, is not mapped yet"
                            .to_owned(),
                    );
                }
                // A stored loop is not a count of the regions SolidCraft will find.
                // Curves needed by a later trimmed consumer remain solid, including
                // curved arrangements split_loop cannot enumerate. Taking `all` would
                // revolve or extrude those extra regions without proving the native pick.
                let members = source_members(ctx, sketch, &json!(0))?;
                let own: BTreeSet<&str> = members
                    .iter()
                    .filter_map(|member| member.get("entity").and_then(Value::as_str))
                    .collect();
                let demoted = super::crossing::demoted(
                    source,
                    &entities,
                    ctx.arena("features"),
                    crate::VersionGate::PinchedRegion.supported(ctx.target_version),
                );
                if entities.iter().any(|entity| {
                    entity.get("construction").and_then(Value::as_bool) != Some(true)
                        && entity.pointer("/geometry/kind").and_then(Value::as_str)
                            != Some("reference_line")
                        && entity.get("id").and_then(Value::as_str).is_some_and(|id| {
                            !own.contains(id)
                                && !demoted.crossing.contains(id)
                                && !demoted.stray.contains(id)
                                && matches!(mapped.shapes.get(id), Some(Shape::Curve(_)))
                        })
                }) {
                    return Err(
                        "its unresolved profile region cannot be proven from the sketch's one \
                         stored loop yet: other solid curves remain"
                            .to_owned(),
                    );
                }
                json!({"type": "all"})
            } else if let Some(outer) = super::crossing::single_region(source, &entities) {
                let boundary = source_loop(ctx, sketch, &json!(outer), mapped)?;
                let holes = (0..count)
                    .filter(|index| *index != outer)
                    .map(|index| source_loop(ctx, sketch, &json!(index), mapped))
                    .collect::<Result<Vec<_>, _>>()?;
                let holes: Vec<_> = holes
                    .into_iter()
                    .map(|hole| canonical_loop(hole, mapped))
                    .collect();
                sorted_whole(json!({"type": "whole_boundaries", "profiles": [{
                    "outer": canonical_loop(boundary, mapped),
                    "holes": holes,
                }]}))?
            } else {
                return Err(format!(
                    "a profile cadmpeg does not resolve, in a sketch of {count} profiles, is not \
                     mapped yet"
                ));
            }
        }
        other => return Err(format!("{other} profiles are not mapped yet")),
    };
    Ok((sketch.to_owned(), selection))
}

/// A whole source region may span subdivisions needed by another feature's trimmed picks:
/// lines across it, or unused curves (a notch drawn from its edge, say) that touch or enter
/// it. Give that whole-loop consumer, or a native pick read as the loops' one region, a copy
/// with its unused curves construction,
/// while the shared sketch retains every trimmed boundary. Geometry, constraints, and curve ids
/// are copied unchanged; SolidCraft still has to match the selected boundaries uniquely.
pub(super) fn whole_region_sketch(
    feature: &Value,
    sketch: &str,
    ctx: &mut Context,
    preceding: &[Value],
) -> Option<u64> {
    let reference = planar(super::operation(feature).get("profile")?);
    match reference.get("kind")?.as_str()? {
        // A native pick of a several-loop sketch is read as the one region its loops bound,
        // with curves that cross them taken as construction: its copy must agree. (A one-loop
        // pick maps as `all` or is refused, and then needs no copy.)
        "sketch_profiles" | "sketch_selection" => {}
        "sketch_regions"
            if reference
                .pointer("/value/regions")?
                .as_array()?
                .iter()
                .all(|region| region.get("kind").and_then(Value::as_str) == Some("loops")) => {}
        _ => return None,
    }
    let source = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    let pinch = crate::VersionGate::PinchedRegion.supported(ctx.target_version);
    let demoted = super::crossing::demoted(source, &entities, std::slice::from_ref(feature), pinch);
    let mapped = ctx.sketches.get(sketch)?;
    let dividing = super::crossing::dividing(source, &entities, feature, &demoted.stray, pinch);
    let splitting_ids: BTreeSet<String> = demoted
        .crossing
        .iter()
        .chain(&dividing)
        .filter_map(|entity| mapped.curve(entity))
        .flat_map(Curve::ids)
        .collect();
    let demoted: BTreeSet<String> = demoted.crossing.into_iter().chain(demoted.stray).collect();
    let ids: BTreeSet<String> = demoted
        .iter()
        .filter_map(|entity| mapped.curve(entity))
        .flat_map(Curve::ids)
        .collect();
    let original = preceding
        .iter()
        .find(|row| row.get("id").and_then(Value::as_u64) == Some(mapped.feature))?;
    let curves = original.pointer("/sketch/curves")?.as_array()?;
    if !curves.iter().any(|curve| {
        curve.get("construction").and_then(Value::as_bool) != Some(true)
            && curve
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| splitting_ids.contains(id))
    }) {
        return None;
    }
    let mut copy = original.clone();
    for curve in copy.pointer_mut("/sketch/curves")?.as_array_mut()? {
        if curve
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| ids.contains(id))
        {
            curve
                .as_object_mut()?
                .insert("construction".to_owned(), json!(true));
        }
    }
    let id = ctx.id();
    let fields = copy.as_object_mut()?;
    fields.insert("id".to_owned(), json!(id));
    fields.insert(
        "name".to_owned(),
        json!(format!(
            "{} profile",
            super::name(feature).unwrap_or("Extrude")
        )),
    );
    ctx.extra.push(copy);
    Some(id)
}

/// The sketch a step takes its picked regions from when the source sketch also holds a text: a
/// copy without the text, so the letters can neither divide a region nor be taken with it.
/// `copy` is the sketch [`whole_region_sketch`] made for the step, if any. `None` when the
/// step picks nothing beside a text and keeps the sketch it has.
pub(super) fn without_text(
    feature: &Value,
    reference: Option<&Value>,
    sketch: &str,
    copy: Option<u64>,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Option<u64>, String> {
    fn strip(row: &mut Value) {
        if let Some(fields) = row.pointer_mut("/sketch").and_then(Value::as_object_mut) {
            fields.remove("links");
            fields.remove("counters");
        }
    }
    if !beside_text(reference, sketch, ctx) {
        return Ok(None);
    }
    const MISSING: &str = "the sketch its profile is picked in is not an earlier mapped sketch";
    let has_id = |row: &Value, id: u64| row.get("id").and_then(Value::as_u64) == Some(id);
    if let Some(id) = copy {
        strip(
            ctx.extra
                .iter_mut()
                .find(|row| has_id(row, id))
                .ok_or(MISSING)?,
        );
        return Ok(Some(id));
    }
    let source = ctx.sketches.get(sketch).ok_or(MISSING)?.feature;
    let mut own = preceding
        .iter()
        .find(|row| has_id(row, source))
        .cloned()
        .ok_or(MISSING)?;
    strip(&mut own);
    // The second side of a two-sided extrude takes the copy made for the first.
    let made = ctx
        .extra
        .iter()
        .find(|row| row.get("sketch") == own.get("sketch"))
        .and_then(|row| row.get("id"))
        .and_then(Value::as_u64);
    if made.is_some() {
        return Ok(made);
    }
    let id = ctx.id();
    let fields = own.as_object_mut().ok_or(MISSING)?;
    fields.insert("id".to_owned(), json!(id));
    fields.insert(
        "name".to_owned(),
        json!(format!(
            "{} profile",
            super::name(feature).unwrap_or("Extrude")
        )),
    );
    ctx.extra.push(own);
    Ok(Some(id))
}

/// Every region of the letters a source draws as curves: each outline with the holes in it.
/// Taking every region of the sketch instead would fill the holes, so an arrangement that is
/// not proved is refused.
fn letter_regions(
    ctx: &Context,
    sketch: &str,
    source: &Value,
    entities: &[&Value],
) -> Result<Value, String> {
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let every: Vec<usize> = (0..profile_count(ctx, sketch)).collect();
    let regions = super::crossing::arrangement(source, entities, &every).ok_or(
        "which of the drawn letters' loops are holes is not proved, so it is not supported yet",
    )?;
    let ring = |index: usize| {
        source_loop(ctx, sketch, &json!(index), mapped).map(|ring| canonical_loop(ring, mapped))
    };
    let profiles = regions
        .into_iter()
        .map(|(outer, holes)| {
            let holes = holes.into_iter().map(ring).collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"outer": ring(outer)?, "holes": holes}))
        })
        .collect::<Result<Vec<_>, String>>()?;
    sorted_whole(json!({"type": "whole_boundaries", "profiles": profiles}))
}

/// The area (mm squared) of the sketch region a profile reference selects, from the source's
/// own loops, or `None` when the reference is not a whole sketch or a list of its profiles, or
/// the loops cannot be followed.
pub(super) fn swept_area(profile: Option<&Value>, ctx: &Context) -> Option<f64> {
    let profile = profile?;
    let value = profile.get("value")?;
    let (sketch, wanted): (&str, Vec<usize>) = match profile.get("kind")?.as_str()? {
        "sketch" => {
            let sketch = value.as_str()?;
            (sketch, (0..profile_count(ctx, sketch)).collect())
        }
        "sketch_profiles" => (
            value.get("sketch")?.as_str()?,
            value
                .get("profiles")?
                .as_array()?
                .iter()
                .map(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()))
                .collect::<Option<Vec<_>>>()?,
        ),
        _ => return None,
    };
    let row = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    super::crossing::selected_area(row, &entities, &wanted)
}

/// A selection of whole profiles, each the entities of its outer loop and of its holes in
/// `mapped`'s sketch: a loop inside another is a hole of it, and the region inside the hole is not taken.
pub(super) fn whole_faces(
    profiles: Vec<(Vec<String>, Vec<Vec<String>>)>,
    mapped: &Mapped,
) -> Result<Value, String> {
    let mut whole = Vec::with_capacity(profiles.len());
    for (outer, holes) in profiles {
        let mut rings = mapped.boundaries(std::iter::once(outer).chain(holes).collect())?;
        if rings.is_empty() {
            return Err("it selects no profile".to_owned());
        }
        let outer = rings.remove(0);
        let holes: Vec<_> = rings
            .into_iter()
            .map(|hole| canonical_loop(hole, mapped))
            .collect();
        whole.push(json!({"outer": canonical_loop(outer, mapped), "holes": holes}));
    }
    sorted_whole(json!({"type": "whole_boundaries", "profiles": whole}))
}

/// Selected boundary samples in the source sketch's resolved model-space frame.
pub(super) fn sweep_samples(
    profile: Option<&Value>,
    ctx: &Context,
) -> Option<Vec<super::sketch::V3>> {
    let profile = profile?;
    let value = profile.get("value")?;
    let (sketch, wanted): (&str, Vec<usize>) = match profile.get("kind")?.as_str()? {
        "sketch" => {
            let sketch = value.as_str()?;
            let count = profile_count(ctx, sketch);
            if count > LOOP_LIMIT {
                return None;
            }
            (sketch, (0..count).collect())
        }
        "sketch_profiles" => (
            value.get("sketch")?.as_str()?,
            value
                .get("profiles")?
                .as_array()
                .filter(|profiles| profiles.len() <= LOOP_LIMIT)?
                .iter()
                .map(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()))
                .collect::<Option<Vec<_>>>()?,
        ),
        _ => return None,
    };
    let row = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    let points = super::crossing::selected_samples(row, &entities, &wanted)?;
    super::sketch::source_points(row, &points)
}

/// Preserve established next-face proofs, including their original overbounds.
pub(super) fn through_next_enclosure(
    profile: Option<&Value>,
    ctx: &Context,
) -> Result<Vec<super::sketch::V3>, String> {
    if let Some(points) = sweep_enclosure(profile, ctx) {
        return Ok(points);
    }
    sweep_enclosure_extended(profile, ctx)
}

fn sweep_enclosure_extended(
    profile: Option<&Value>,
    ctx: &Context,
) -> Result<Vec<super::sketch::V3>, String> {
    let missing = || {
        "through-next extrude needs a resolved finite profile enclosure; this profile is not supported yet".to_owned()
    };
    let profile = profile.ok_or_else(missing)?;
    let value = profile.get("value").ok_or_else(missing)?;
    let sketch = match profile.get("kind").and_then(Value::as_str) {
        Some("sketch") => value.as_str(),
        Some("sketch_profiles" | "sketch_regions") => value.get("sketch").and_then(Value::as_str),
        _ => None,
    }
    .ok_or_else(missing)?;
    let row = ctx.row("sketches", sketch).ok_or_else(missing)?;
    let entities = sketch_entities(ctx, sketch);
    if entities.is_empty() || entities.len() > 10_000 {
        return Err(missing());
    }
    let (mut x, mut y, mut xx, mut yy) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for entity in entities {
        let g = entity.get("geometry").ok_or_else(missing)?;
        let kind = g.get("kind").and_then(Value::as_str).unwrap_or("unknown");
        let points = curve_enclosure(g).ok_or_else(|| format!("through-next extrude is not supported yet without a proven finite enclosure for {kind} sketch curves; supply resolved bounded geometry"))?;
        for [u, v] in points {
            if !u.is_finite() || !v.is_finite() {
                return Err(format!("through-next extrude is not supported yet without a finite enclosure for {kind} sketch curves"));
            }
            x = x.min(u);
            y = y.min(v);
            xx = xx.max(u);
            yy = yy.max(v);
        }
    }
    super::sketch::source_points(row, &[[x, y], [xx, y], [xx, yy], [x, yy]]).ok_or_else(missing)
}

/// Analytic extrema or the convex hull of positive-weight spline control points.
fn curve_enclosure(g: &Value) -> Option<Vec<P2>> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let number = |field| super::sketch::number(g.get(field));
    match g.get("kind")?.as_str()? {
        "line" => Some(vec![
            super::sketch::p2(g.get("start"))?,
            super::sketch::p2(g.get("end"))?,
        ]),
        kind @ ("circle" | "arc" | "ellipse") => {
            let [u, v] = super::sketch::p2(g.get("center"))?;
            if kind == "ellipse" {
                let a = number("major_radius")?;
                let b = number("minor_radius")?;
                let angle = number("major_angle")?;
                if a <= 0.0 || b <= 0.0 {
                    return None;
                }
                let x = (a * angle.cos()).hypot(b * angle.sin());
                let y = (a * angle.sin()).hypot(b * angle.cos());
                return Some(vec![[u - x, v - y], [u + x, v + y]]);
            }
            let r = number("radius")?;
            if r <= 0.0 {
                return None;
            }
            if kind == "circle" {
                return Some(vec![[u - r, v - r], [u + r, v + r]]);
            }
            let start = number("start_angle")?;
            let end = number("end_angle")?;
            let lo = start.min(end);
            let hi = start.max(end);
            if start.abs() > TAU || end.abs() > TAU || hi - lo <= 0.0 || hi - lo >= TAU {
                return None;
            }
            let at = |t: f64| [u + r * t.cos(), v + r * t.sin()];
            let mut points = vec![at(start), at(end)];
            for i in 0..4 {
                let angle = f64::from(i) * FRAC_PI_2;
                if (angle - lo).rem_euclid(TAU) <= hi - lo {
                    points.push(at(angle));
                }
            }
            Some(points)
        }
        "nurbs" => {
            let curve = g.get("curve")?;
            let poles = curve.get("poles")?;
            let rational = match poles.get("kind")?.as_str()? {
                "rational" => true,
                "polynomial" | "non_rational" => false,
                _ => return None,
            };
            let points = poles.get("points")?.as_array()?;
            let degree = usize::try_from(curve.get("degree")?.as_u64()?).ok()?;
            if degree == 0 || degree > 9 || points.len() <= degree || points.len() > 500 {
                return None;
            }
            let knots = curve.get("knots")?.as_array()?;
            if knots.len() != points.len().checked_add(degree)?.checked_add(1)? {
                return None;
            }
            let knots = knots
                .iter()
                .map(|k| super::sketch::number(Some(k)))
                .collect::<Option<Vec<_>>>()?;
            if knots.windows(2).any(|w| w.first() > w.get(1))
                || knots.get(degree)? >= knots.get(points.len())?
            {
                return None;
            }
            points
                .iter()
                .map(|p| {
                    if rational {
                        if super::sketch::number(p.get("weight"))? <= 0.0 {
                            return None;
                        }
                        super::sketch::p2(p.get("point"))
                    } else {
                        super::sketch::p2(Some(p))
                    }
                })
                .collect()
        }
        _ => None,
    }
}

/// An enclosure of every primitive curve in the source sketch. Whole carriers
/// deliberately overbound selected or trimmed regions; they never underbound an
/// arc bulge between samples. The caller uses this only as a conservative proof.
pub(super) fn sweep_enclosure(
    profile: Option<&Value>,
    ctx: &Context,
) -> Option<Vec<super::sketch::V3>> {
    let profile = profile?;
    let value = profile.get("value")?;
    let sketch = match profile.get("kind")?.as_str()? {
        "sketch" => value.as_str()?,
        // The enclosure covers every primitive curve of the carrier, so it
        // also encloses a selected region (including trimmed boundaries).
        "sketch_profiles" | "sketch_regions" => value.get("sketch")?.as_str()?,
        _ => return None,
    };
    let row = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    if entities.is_empty() || entities.len() > 10_000 {
        return None;
    }
    let (mut low_u, mut low_v) = (f64::INFINITY, f64::INFINITY);
    let (mut high_u, mut high_v) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut include = |[u, v]: P2| {
        if !u.is_finite() || !v.is_finite() {
            return None;
        }
        low_u = low_u.min(u);
        low_v = low_v.min(v);
        high_u = high_u.max(u);
        high_v = high_v.max(v);
        Some(())
    };
    for entity in entities {
        let geometry = entity.get("geometry")?;
        match geometry.get("kind")?.as_str()? {
            "line" => {
                include(super::sketch::p2(geometry.get("start"))?)?;
                include(super::sketch::p2(geometry.get("end"))?)?;
            }
            kind @ ("arc" | "circle" | "ellipse") => {
                let [u, v] = super::sketch::p2(geometry.get("center"))?;
                let radius = if kind == "ellipse" {
                    let major = super::sketch::number(geometry.get("major_radius"))?;
                    let minor = super::sketch::number(geometry.get("minor_radius"))?;
                    if major <= 0.0 || minor <= 0.0 {
                        return None;
                    }
                    major.max(minor)
                } else {
                    super::sketch::number(geometry.get("radius"))?
                };
                if radius <= 0.0 {
                    return None;
                }
                include([u - radius, v - radius])?;
                include([u + radius, v + radius])?;
            }
            // A point bounds no region.
            "point" => {}
            _ => return None,
        }
    }
    if !low_u.is_finite() {
        return None;
    }
    let points = [
        [low_u, low_v],
        [high_u, low_v],
        [high_u, high_v],
        [low_u, high_v],
    ];
    super::sketch::source_points(row, &points)
}

/// The selected source loops as whole boundaries when some lie inside others: a loop inside
/// one selected loop is its hole, as Fusion's even-odd profile nesting has it, so concentric
/// circles are a ring, not a disc. `None` when nothing nests, a loop is not followed whole, or
/// the loops touch or cross.
fn nested(ctx: &Context, sketch: &str, wanted: &[usize], mapped: &Mapped) -> Option<Value> {
    let row = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    let nesting = super::crossing::nesting(row, &entities, wanted)?;
    let mut whole = Vec::with_capacity(nesting.len());
    for (outer, holes) in nesting {
        let outer = source_loop(ctx, sketch, &json!(outer), mapped).ok()?;
        let holes = holes
            .into_iter()
            .map(|hole| {
                source_loop(ctx, sketch, &json!(hole), mapped).map(|h| canonical_loop(h, mapped))
            })
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        whole.push(json!({"outer": canonical_loop(outer, mapped), "holes": holes}));
    }
    // `crossing::nesting` takes at most `MAX_LINES` (128) loops, none repeated, so this pick is
    // always within what SolidCraft loads.
    sorted_whole(json!({"type": "whole_boundaries", "profiles": whole})).ok()
}

/// Restrict the enclosure to the selected whole loops, including every hole.
/// Shared boundaries between two selected regions disappear from their union.
pub(super) fn outside_loops(
    source: &Value,
    entities: &[Value],
    mapped: &Mapped,
    selection: &Value,
) -> Result<Value, String> {
    let refused = "an outside cut profile needs resolved whole loops; not supported yet";
    let loops = super::crossing::loops(source);
    if loops.len() > MAX_WHOLE_PROFILES {
        return Err(refused.to_owned());
    }
    let refs: Vec<&Value> = entities.iter().collect();
    let regions = match selection.get("type").and_then(Value::as_str) {
        Some("points") => {
            let points = selection
                .get("points")
                .and_then(Value::as_array)
                .filter(|points| points.len() <= MAX_WHOLE_PROFILES)
                .and_then(|points| {
                    points
                        .iter()
                        .map(|point| {
                            let values = point.as_array()?;
                            Some([values.first()?.as_f64()?, values.get(1)?.as_f64()?])
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or(refused)?;
            super::crossing::point_regions(source, &refs, &points).ok_or(
                "an outside cut point needs exactly one region with resolved separated loops; not supported yet",
            )?
        }
        Some("whole_boundaries") => {
            let profiles = selection
                .get("profiles")
                .and_then(Value::as_array)
                .filter(|rows| !rows.is_empty() && rows.len() <= MAX_WHOLE_PROFILES)
                .ok_or(refused)?;
            let named = loops
                .iter()
                .map(|members| {
                    let mut ids = member_ring(members, mapped)?;
                    ids.sort();
                    Ok(ids)
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut regions = Vec::new();
            for profile in profiles {
                let holes = profile
                    .get("holes")
                    .and_then(Value::as_array)
                    .filter(|holes| holes.len() <= MAX_WHOLE_PROFILES)
                    .ok_or(refused)?;
                let mut region = Vec::new();
                for boundary in std::iter::once(profile.get("outer").ok_or(refused)?).chain(holes) {
                    let ids = boundary
                        .as_array()
                        .ok_or(refused)?
                        .iter()
                        .map(|id| id.as_str().map(str::to_owned).ok_or(refused.to_owned()))
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut ids = ids;
                    ids.sort();
                    let matches: Vec<_> = named
                        .iter()
                        .enumerate()
                        .filter(|(_, ring)| **ring == ids)
                        .map(|(i, _)| i)
                        .collect();
                    let [index] = matches.as_slice() else {
                        return Err(refused.to_owned());
                    };
                    region.push(*index);
                }
                if !regions.contains(&region) {
                    regions.push(region);
                }
            }
            regions
        }
        _ => return Err(refused.to_owned()),
    };
    let mut boundary = BTreeSet::new();
    for region in regions {
        for index in region {
            if !boundary.insert(index) {
                boundary.remove(&index);
            }
        }
    }
    if boundary.is_empty() {
        return Err(refused.to_owned());
    }
    let selected = boundary
        .into_iter()
        .map(|index| loops.get(index).map(|members| members.to_vec()))
        .collect::<Option<Vec<_>>>()
        .ok_or(refused)?;
    Ok(json!({"profiles":selected}))
}

/// The loops an outside cut keeps, as plain curves in the sketch's own coordinates. `entities`
/// are the profile's rows and `source` the sketch row whose loops they form. `None` when a
/// kept loop holds a curve other than a line, an arc, or a circle.
pub(super) fn outside_curves(
    source: &Value,
    entities: &[Value],
) -> Option<Vec<super::first_face::Curve>> {
    use super::first_face::Curve;
    use super::sketch::{number, p2};

    let geometry: BTreeMap<&str, &Value> = entities
        .iter()
        .filter_map(|entity| Some((entity.get("id")?.as_str()?, entity.get("geometry")?)))
        .collect();
    let mut curves = Vec::new();
    for members in super::crossing::loops(source) {
        let ids = members
            .iter()
            .map(|member| member.get("entity").and_then(Value::as_str))
            .collect::<Option<Vec<_>>>()?;
        if ids.is_empty() || !ids.iter().all(|id| geometry.contains_key(id)) {
            continue;
        }
        for id in ids {
            let shape = geometry.get(id)?;
            curves.push(match shape.get("kind")?.as_str()? {
                "line" => Curve::Line {
                    start: p2(shape.get("start"))?,
                    end: p2(shape.get("end"))?,
                },
                "arc" => {
                    let from = number(shape.get("start_angle"))?;
                    Curve::Arc {
                        center: p2(shape.get("center"))?,
                        radius: number(shape.get("radius"))?,
                        from,
                        turn: number(shape.get("end_angle"))? - from,
                    }
                }
                "circle" => Curve::Arc {
                    center: p2(shape.get("center"))?,
                    radius: number(shape.get("radius"))?,
                    from: 0.0,
                    turn: std::f64::consts::TAU,
                },
                _ => return None,
            });
        }
    }
    (!curves.is_empty()).then_some(curves)
}

/// What an outside cut takes from its region sketch: the enclosing rectangle and the profile's
/// loops under even-odd nesting, so the rectangle's ring and the holes inside the profile go and
/// the profile's own material stays. SolidCraft's `all` takes every region of the sketch, the
/// profile's island too, so the whole boundaries are stated. `entities` are the region's rows,
/// the profile's then the enclosure's `outside-boundary-` lines; `source` is the profile sketch's
/// row, whose loops those entities keep. `None` when no unique nesting is found.
pub(super) fn outside_selection(
    source: &Value,
    entities: &[Value],
    mapped: &Mapped,
) -> Option<Value> {
    let named: BTreeSet<&str> = entities
        .iter()
        .filter_map(|entity| entity.get("id").and_then(Value::as_str))
        .collect();
    let mut table: Vec<Vec<Value>> = super::crossing::loops(source)
        .into_iter()
        .filter(|members| {
            !members.is_empty()
                && members.iter().all(|member| {
                    member
                        .get("entity")
                        .and_then(Value::as_str)
                        .is_some_and(|id| named.contains(id))
                })
        })
        .map(<[Value]>::to_vec)
        .collect();
    let enclosure: Vec<Value> = entities
        .iter()
        .filter_map(|entity| entity.get("id").and_then(Value::as_str))
        .filter(|id| id.starts_with("outside-boundary-"))
        .map(|id| json!({"entity": id, "reversed": false}))
        .collect();
    if enclosure.is_empty() || table.len() + 1 > MAX_WHOLE_PROFILES {
        return None;
    }
    table.push(enclosure);
    let row = json!({"profiles": table});
    let refs: Vec<&Value> = entities.iter().collect();
    let wanted: Vec<usize> = (0..table.len()).collect();
    let nesting = super::crossing::nesting(&row, &refs, &wanted)?;
    whole_boundaries(&table, nesting, mapped)
}

/// A whole-boundary selection of `nesting`'s loops, each an index into the profile `table`.
fn whole_boundaries(
    table: &[Vec<Value>],
    nesting: Vec<(usize, Vec<usize>)>,
    mapped: &Mapped,
) -> Option<Value> {
    let ring = |index: usize| -> Option<Vec<String>> {
        let ids = member_ring(table.get(index)?, mapped).ok()?;
        Some(canonical_loop(ids, mapped))
    };
    let mut whole = Vec::with_capacity(nesting.len());
    for (outer, holes) in nesting {
        let holes = holes.into_iter().map(ring).collect::<Option<Vec<_>>>()?;
        whole.push(json!({"outer": ring(outer)?, "holes": holes}));
    }
    sorted_whole(json!({"type": "whole_boundaries", "profiles": whole})).ok()
}

/// An extrude or revolve that takes every region of `sketch` fills the loops inside loops.
/// Where the sketch's curves show which loops are holes, `selection` states them; where the
/// sketch can hold a hole that they don't settle, the step needs the source's bodies to prove it.
pub(super) fn keep_holes(
    reference: Option<&Value>,
    sketch: &str,
    selection: &mut Value,
    ctx: &mut Context,
) {
    let kind = reference
        .and_then(|reference| reference.get("kind"))
        .and_then(Value::as_str);
    // A whole sketch's stated loops can leave out a hole its curves hold.
    let listed = match selection.get("type").and_then(Value::as_str) {
        Some("all") => false,
        Some("whole_boundaries") if kind == Some("sketch") => true,
        _ => return,
    };
    if !matches!(
        kind,
        Some("sketch" | "sketch_profiles" | "sketch_selection")
    ) {
        return;
    }
    let (Some(row), Some(mapped)) = (ctx.row("sketches", sketch), ctx.sketches.get(sketch)) else {
        return;
    };
    let (entities, demoted) = demoted_curves(row, ctx, sketch);
    let solid: Vec<&Value> = entities
        .into_iter()
        .filter(|entity| profile_curve(entity))
        .filter(|entity| {
            !entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| demoted.crossing.contains(id) || demoted.stray.contains(id))
        })
        .collect();
    // SolidCraft takes each counter of a letter as a hole of it.
    if only_text(&solid) {
        return;
    }
    if listed {
        // Stated loops that name every curve are the source's own reading.
        let named: BTreeSet<&str> = super::crossing::loops(row)
            .into_iter()
            .flatten()
            .filter_map(|member| member.get("entity").and_then(Value::as_str))
            .collect();
        if solid.iter().all(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| named.contains(id))
        }) {
            return;
        }
    }
    let shown = match super::crossing::holes(&solid) {
        super::crossing::Holes::Solid => return,
        // A list of the sketch's loops keeps the source's own reading; only a reference to the
        // whole sketch is written with the holes its curves show.
        super::crossing::Holes::Nested { table, nesting } if kind == Some("sketch") => {
            whole_boundaries(&table, nesting, mapped)
        }
        _ => None,
    };
    match shown {
        Some(whole) => {
            if !listed || holds_more(&whole, selection) {
                *selection = whole;
            }
        }
        None => ctx.holes_unknown = true,
    }
}

/// Whether the whole-boundary selection `a` has more material loops or more holes than `b`.
fn holds_more(a: &Value, b: &Value) -> bool {
    let size = |selection: &Value| {
        let profiles = selection.get("profiles").and_then(Value::as_array);
        let holes: usize = profiles
            .into_iter()
            .flatten()
            .filter_map(|profile| profile.get("holes").and_then(Value::as_array))
            .map(Vec::len)
            .sum();
        (profiles.map_or(0, Vec::len), holes)
    };
    let (a, b) = (size(a), size(b));
    a.0 > b.0 || a.1 > b.1
}

/// SolidCraft refuses to load a whole-boundary pick of more than this many profiles, or a
/// profile with more than this many holes (`format_offsets.rs`, every release since 0.2).
const MAX_WHOLE_PROFILES: usize = 128;

/// A whole-boundary selection in the form every SolidCraft release validates when it loads a
/// design: each boundary's curve ids in ascending order, and its holes in ascending order. The
/// identity SolidCraft matches is the set of curves in each loop, so sorting changes no match;
/// a hole list out of order (`c10` sorts before `c2`) is refused as damaged by 0.18.2 to 0.22.1.
fn sorted_whole(mut selection: Value) -> Result<Value, String> {
    let sort = |boundary: &mut Value| {
        if let Some(ids) = boundary.as_array_mut() {
            ids.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
    };
    let profiles = selection
        .get_mut("profiles")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten();
    for profile in profiles {
        if let Some(outer) = profile.get_mut("outer") {
            sort(outer);
        }
        if let Some(holes) = profile.get_mut("holes").and_then(Value::as_array_mut) {
            holes.iter_mut().for_each(sort);
            holes.sort_by(|a, b| {
                let ids = |v: &Value| -> Vec<String> {
                    v.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                };
                ids(a).cmp(&ids(b))
            });
            // SolidCraft names a hole by its set of curves, so a repeat is the same hole.
            holes.dedup();
        }
    }
    // The same region picked twice is one region to SolidCraft, which refuses the repeat.
    if let Some(profiles) = selection.get_mut("profiles").and_then(Value::as_array_mut) {
        let mut seen = std::collections::BTreeSet::new();
        profiles.retain(|profile| seen.insert(profile.to_string()));
        if profiles.len() > MAX_WHOLE_PROFILES {
            return Err(format!(
                "its profile picks {} regions, more than the {MAX_WHOLE_PROFILES} SolidCraft takes \
                 in one feature; split it into features of at most {MAX_WHOLE_PROFILES} regions",
                profiles.len()
            ));
        }
        let most_holes = profiles
            .iter()
            .filter_map(|profile| profile.get("holes").and_then(Value::as_array))
            .map(Vec::len)
            .max()
            .unwrap_or(0);
        if most_holes > MAX_WHOLE_PROFILES {
            return Err(format!(
                "a region of its profile has {most_holes} holes, more than the \
                 {MAX_WHOLE_PROFILES} SolidCraft takes in one region; split the profile so no \
                 region has more than {MAX_WHOLE_PROFILES}"
            ));
        }
    }
    Ok(selection)
}

/// A whole boundary as SolidCraft lists the loops it finds itself, which is the only order it
/// matches: counter-clockwise, holes included, starting at the curve through the loop's leftmost
/// point, or at the curve leaving it when that point is a vertex. Of vertices equally far left,
/// the one with the lowest sketch point index starts the loop.
/// A loop of curves other than lines and arcs, or one that does not close, is left as it is.
fn canonical_loop(ring: Vec<String>, mapped: &Mapped) -> Vec<String> {
    let Some(curves) = ring
        .iter()
        .map(|id| {
            mapped.shapes.values().find_map(|shape| match shape {
                Shape::Curve(curve) => {
                    if curve.pieces.is_empty() {
                        (curve.id == *id).then_some(curve)
                    } else {
                        curve.pieces.iter().find(|piece| piece.id == *id)
                    }
                }
                _ => None,
            })
        })
        .collect::<Option<Vec<&Curve>>>()
    else {
        return ring;
    };
    if curves.len() < 2 || ring.len() > LOOP_LIMIT {
        return ring;
    }
    let Some(mut steps) = chain(&curves) else {
        return ring;
    };
    let Some(mut samples) = steps
        .iter()
        .map(|&(index, forward)| run_points(curves.get(index).copied(), forward, mapped))
        .collect::<Option<Vec<_>>>()
    else {
        return ring;
    };
    if signed_area(&samples) < 0.0 {
        steps.reverse();
        for step in &mut steps {
            step.1 = !step.1;
        }
        samples = match steps
            .iter()
            .map(|&(index, forward)| run_points(curves.get(index).copied(), forward, mapped))
            .collect::<Option<Vec<_>>>()
        {
            Some(samples) => samples,
            None => return ring,
        };
    }
    let mut first = 0;
    let mut best: Option<(f64, usize)> = None;
    for (position, points) in samples.iter().enumerate() {
        for (point, vertex) in points {
            // A point inside an arc ranks after every vertex at the same x.
            let rank = vertex.unwrap_or(usize::MAX);
            let left = match best {
                None => true,
                Some((x, best_rank)) => {
                    point[0] < x - EPSILON || ((point[0] - x).abs() <= EPSILON && rank < best_rank)
                }
            };
            if left {
                best = Some((point[0], rank));
                first = position;
            }
        }
    }
    steps.rotate_left(first);
    steps
        .iter()
        .filter_map(|&(index, _)| ring.get(index).cloned())
        .collect()
}

/// More curves than this in one loop are left in their source order.
const LOOP_LIMIT: usize = 10_000;

/// Positions within this (mm) are the same for the leftmost-point test.
const EPSILON: f64 = 1e-9;

/// The loop's curves in order, each with whether it runs from its start to its end.
fn chain(curves: &[&Curve]) -> Option<Vec<(usize, bool)>> {
    let ends = |curve: &Curve, forward: bool| -> Option<(usize, usize)> {
        let (start, end) = (curve.start?, curve.end?);
        Some(if forward { (start, end) } else { (end, start) })
    };
    if curves
        .iter()
        .any(|curve| !matches!(curve.kind, "line" | "arc"))
    {
        return None;
    }
    let first = *curves.first()?;
    let second = *curves.get(1)?;
    let (start, end) = ends(first, true)?;
    let (next_start, next_end) = ends(second, true)?;
    let forward = if end == next_start || end == next_end {
        true
    } else if start == next_start || start == next_end {
        false
    } else {
        return None;
    };
    let mut steps = vec![(0, forward)];
    let mut at = ends(first, forward)?.1;
    for (index, curve) in curves.iter().enumerate().skip(1) {
        let (start, end) = ends(curve, true)?;
        let forward = if start == at {
            true
        } else if end == at {
            false
        } else {
            return None;
        };
        steps.push((index, forward));
        at = if forward { end } else { start };
    }
    (at == ends(first, forward)?.0).then_some(steps)
}

/// Points along a curve as the loop runs it, from its start and leaving out its end, each with
/// its sketch point index when it is a vertex. An arc's run includes its leftmost point when the
/// arc passes it.
fn run_points(
    curve: Option<&Curve>,
    forward: bool,
    mapped: &Mapped,
) -> Option<Vec<(P2, Option<usize>)>> {
    let curve = curve?;
    let at = |index: Option<usize>| mapped.points.get(index?).map(|(_, position)| *position);
    let (start, end) = (at(curve.start)?, at(curve.end)?);
    let first = if forward {
        (start, curve.start)
    } else {
        (end, curve.end)
    };
    if curve.kind == "line" {
        return Some(vec![first]);
    }
    // SolidCraft arcs run counter-clockwise from their start to their end about their center.
    let center = at(curve.center)?;
    let radius = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
    let from = (start[1] - center[1]).atan2(start[0] - center[0]);
    let to = (end[1] - center[1]).atan2(end[0] - center[0]);
    let tau = std::f64::consts::TAU;
    let mut sweep = (to - from).rem_euclid(tau);
    if sweep <= EPSILON {
        sweep = tau;
    }
    let point = |angle: f64| {
        [
            center[0] + radius * angle.cos(),
            center[1] + radius * angle.sin(),
        ]
    };
    let mut angles: Vec<f64> = (0..16)
        .map(|step| from + sweep * f64::from(step) / 16.0)
        .collect();
    let leftmost = (std::f64::consts::PI - from).rem_euclid(tau);
    if leftmost > EPSILON && leftmost < sweep - EPSILON {
        angles.push(from + leftmost);
        angles.sort_by(f64::total_cmp);
    }
    // Interior points only: the stored ends are exact.
    let interior: Vec<(P2, Option<usize>)> = angles
        .into_iter()
        .skip(1)
        .map(|angle| (point(angle), None))
        .collect();
    Some(if forward {
        std::iter::once(first).chain(interior).collect()
    } else {
        // Run backwards: from the end, leaving out the start.
        std::iter::once(first)
            .chain(interior.into_iter().rev())
            .collect()
    })
}

/// Twice the signed area enclosed by the samples, positive counter-clockwise.
fn signed_area(samples: &[Vec<(P2, Option<usize>)>]) -> f64 {
    let points: Vec<P2> = samples.iter().flatten().map(|(point, _)| *point).collect();
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

/// Whether a loop runs along one of its curves more than once.
fn crossed(curves: &[String]) -> bool {
    curves
        .iter()
        .enumerate()
        .any(|(index, curve)| curves.iter().skip(index + 1).any(|other| other == curve))
}

/// How many profile loops the source sketch has.
pub(super) fn profile_count(ctx: &Context, sketch: &str) -> usize {
    ctx.row("sketches", sketch)
        .and_then(|row| row.get("profiles"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn takes_every_loop(ctx: &Context, sketch: &str, indices: &[Value]) -> bool {
    (0..profile_count(ctx, sketch)).all(|wanted| {
        indices
            .iter()
            .any(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()) == Some(wanted))
    })
}

fn needs_split(ctx: &Context, sketch: &str, index: &Value, ring: &[String]) -> bool {
    if crossed(ring) {
        return true;
    }
    source_members(ctx, sketch, index)
        .is_ok_and(|members| super::crossing::crossed_loop(members, &sketch_entities(ctx, sketch)))
}

/// Source entities belonging to this sketch.
pub(super) fn sketch_entities<'a>(ctx: &'a Context, sketch: &str) -> Vec<&'a Value> {
    ctx.arena("sketch_entities")
        .iter()
        .filter(|entity| entity.get("sketch").and_then(Value::as_str) == Some(sketch))
        .collect()
}

fn split_loop(
    ctx: &Context,
    sketch: &str,
    index: &Value,
    mapped: &Mapped,
) -> Result<Vec<Vec<String>>, String> {
    let members = source_members(ctx, sketch, index)?;
    let source = sketch_entities(ctx, sketch);
    let sketch = ctx
        .row("sketches", sketch)
        .ok_or("its sketch has no profiles")?;
    let mut construction = super::crossing::crossing(sketch, &source);
    construction.extend(super::crossing::region_lines(
        sketch,
        &source,
        ctx.arena("features"),
        crate::VersionGate::PinchedRegion.supported(ctx.target_version),
    ));
    construction.extend(super::crossing::stray_curves(
        sketch,
        &source,
        ctx.arena("features"),
        crate::VersionGate::PinchedRegion.supported(ctx.target_version),
    ));
    let entities: Vec<&Value> = source
        .into_iter()
        .filter(|entity| {
            !entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| construction.contains(id))
        })
        .collect();
    let rings = super::crossing::split(members, &entities)
        .ok_or_else(|| crossed_message(members, &entities))?;
    mapped.boundaries(rings)
}

/// Why a crossed profile is refused: its own loop crosses itself, or other curves cross it.
fn crossed_message(members: &[Value], entities: &[&Value]) -> String {
    if std::env::var_os("DUTCHMAN_REGION_COUNTS").is_some() {
        eprintln!(
            "REGION_COUNTS refused=split_loop merged={}",
            super::crossing::merged_regions(members, entities)
        );
    }
    if super::crossing::merged_regions(members, entities) {
        "its profile is several selected regions merged into one self-crossing loop; this is not mapped yet"
    } else {
        "a profile crossed by its own sketch's curves is not mapped yet"
    }
    .to_owned()
}

/// Profiles whose outer loops are these curve loops.
fn curves(loops: Vec<Vec<String>>) -> Result<Value, String> {
    if loops.is_empty() {
        return Err("it selects no profile".to_owned());
    }
    Ok(json!({"type": "curves", "loops": loops}))
}

/// Loop `index` of the source sketch's profile loops, as SolidCraft curve ids.
fn source_loop(
    ctx: &Context,
    sketch: &str,
    index: &Value,
    mapped: &Mapped,
) -> Result<Vec<String>, String> {
    member_ring(source_members(ctx, sketch, index)?, mapped)
}

/// The SolidCraft curve ids of one stated loop.
fn member_ring(members: &[Value], mapped: &Mapped) -> Result<Vec<String>, String> {
    mapped.ring(members.iter().map(|uses| {
        (
            uses.get("entity").and_then(Value::as_str),
            uses.get("reversed").and_then(Value::as_bool) == Some(true),
        )
    }))
}

/// Refuses those of the sketch's loops `indices` that a left-out line without length leaves
/// open. Taking every region of the sketch would hide that.
fn closed_without_left_out(
    ctx: &Context,
    sketch: &str,
    indices: impl IntoIterator<Item = usize>,
    mapped: &Mapped,
) -> Result<(), String> {
    for index in indices {
        let members = source_members(ctx, sketch, &json!(index))?;
        if members.iter().any(|uses| {
            uses.get("entity")
                .and_then(Value::as_str)
                .is_some_and(|entity| mapped.left_out(entity))
        }) {
            member_ring(members, mapped)?;
        }
    }
    Ok(())
}

pub(super) fn source_members<'a>(
    ctx: &'a Context,
    sketch: &str,
    index: &Value,
) -> Result<&'a [Value], String> {
    let loops = ctx
        .row("sketches", sketch)
        .and_then(|row| row.get("profiles"))
        .and_then(Value::as_array)
        .ok_or("its sketch has no profiles")?;
    index
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| loops.get(i))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| "it selects a sketch profile that does not exist".to_owned())
}

/// The SolidCraft curve id of a source entity.
fn curve_ids(
    entity: Option<&Value>,
    mapped: &Mapped,
    reversed: bool,
) -> Result<Vec<String>, String> {
    entity
        .and_then(Value::as_str)
        .and_then(|entity| mapped.curve(entity))
        .map(|curve| {
            let mut ids = curve.ids();
            if reversed {
                ids.reverse();
            }
            ids
        })
        .ok_or_else(|| "its profile uses a curve the sketch does not carry".to_owned())
}

/// Opt-in categorical diagnostics; never emit source identifiers or coordinates.
fn region_counts(regions: &[Value], ctx: &Context, sketch: &str) {
    if std::env::var_os("DUTCHMAN_REGION_COUNTS").is_none() {
        return;
    }
    if std::env::var("DUTCHMAN_REGION_COUNTS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|count| count != regions.len())
    {
        return;
    }
    let entities = sketch_entities(ctx, sketch);
    eprintln!("REGION_COUNTS selected={}", regions.len());
    let mut seen = std::collections::BTreeSet::new();
    let mut vertices: Vec<Value> = Vec::new();
    for region in regions {
        let whole = region.get("kind").and_then(Value::as_str) == Some("loops");
        let rings: Vec<&[Value]> = if whole {
            region
                .get("outer")
                .into_iter()
                .chain(
                    region
                        .get("holes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten(),
                )
                .filter_map(|index| source_members(ctx, sketch, index).ok())
                .collect()
        } else {
            region
                .get("outer_boundary")
                .into_iter()
                .chain(
                    region
                        .get("hole_boundaries")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten(),
                )
                .filter_map(Value::as_array)
                .map(Vec::as_slice)
                .collect()
        };
        eprintln!("REGION_COUNTS whole={} rings={}", whole, rings.len());
        for ring in rings {
            let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
            let mut shared = false;
            let mut shared_vertex = false;
            let mut ring_vertices: Vec<Value> = Vec::new();
            for edge in ring {
                if let Some(id) = edge.get("entity").and_then(Value::as_str) {
                    shared |= !seen.insert(id.to_owned());
                    if let Some(geometry) = entities
                        .iter()
                        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
                        .and_then(|e| e.get("geometry"))
                    {
                        for point in [geometry.get("start"), geometry.get("end")]
                            .into_iter()
                            .flatten()
                        {
                            shared_vertex |= vertices.contains(point);
                            if !ring_vertices.contains(point) {
                                ring_vertices.push(point.clone());
                            }
                        }
                    }
                    let kind = entities
                        .iter()
                        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
                        .and_then(|e| e.pointer("/geometry/kind"))
                        .and_then(Value::as_str)
                        .unwrap_or("unstated");
                    *kinds.entry(kind).or_default() += 1;
                }
            }
            vertices.extend(ring_vertices);
            eprintln!(
                "REGION_COUNTS carriers={:?} shared_carrier={} shared_stated_vertex={} reversed={}",
                kinds,
                shared,
                shared_vertex,
                ring.iter()
                    .any(|e| e.get("reversed").and_then(Value::as_bool) == Some(true))
            );
        }
    }
}

fn regions(
    regions: Option<&Value>,
    ctx: &Context,
    sketch: &str,
    mapped: &Mapped,
) -> Result<Value, String> {
    let regions = regions
        .and_then(Value::as_array)
        .filter(|regions| !regions.is_empty())
        .ok_or("its profile regions are malformed")?;
    region_counts(regions, ctx, sketch);
    if profile_count(ctx, sketch) == 1 {
        closed_without_left_out(ctx, sketch, [0], mapped)?;
    }
    // The one loop of a one-loop sketch, whole: every profile, which needs no boundary order.
    if let [region] = regions.as_slice() {
        let holes = region
            .get("holes")
            .and_then(Value::as_array)
            .is_some_and(|holes| !holes.is_empty());
        if region.get("kind").and_then(Value::as_str) == Some("loops")
            && region.get("outer").and_then(Value::as_u64) == Some(0)
            && !holes
            && profile_count(ctx, sketch) == 1
            && !source_loop(ctx, sketch, &json!(0), mapped)
                .is_ok_and(|ring| needs_split(ctx, sketch, &json!(0), &ring))
        {
            return Ok(json!({"type": "all"}));
        }
    }
    let whole_outers: Option<Vec<Value>> = regions
        .iter()
        .map(|region| {
            (region.get("kind").and_then(Value::as_str) == Some("loops")
                && region
                    .get("holes")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty))
            .then(|| region.get("outer").cloned())?
        })
        .collect();
    if let Some(indices) = whole_outers {
        if let Some(selection) = overlapped(&indices, ctx, sketch, mapped)? {
            return Ok(selection);
        }
    }
    let expanded = expand_enclosing_loops(regions, ctx, sketch);
    let regions = expanded.as_deref().unwrap_or(regions);
    let mut whole = Vec::with_capacity(regions.len());
    let mut outers = Vec::with_capacity(regions.len());
    let mut trimmed = false;
    for region in regions {
        match region.get("kind").and_then(Value::as_str) {
            Some("loops") => {
                let outer = source_loop(
                    ctx,
                    sketch,
                    region.get("outer").unwrap_or(&Value::Null),
                    mapped,
                )?;
                let holes = region
                    .get("holes")
                    .and_then(Value::as_array)
                    .map(|holes| {
                        holes
                            .iter()
                            .map(|hole| source_loop(ctx, sketch, hole, mapped))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?
                    .unwrap_or_default();
                let index = region.get("outer").unwrap_or(&Value::Null);
                if needs_split(ctx, sketch, index, &outer) {
                    if !holes.is_empty() {
                        return Err(source_members(ctx, sketch, index).map_or_else(
                            |_| {
                                "a profile crossed by its own sketch's curves is not mapped yet"
                                    .to_owned()
                            },
                            |members| crossed_message(members, &sketch_entities(ctx, sketch)),
                        ));
                    }
                    trimmed = true;
                    outers.extend(split_loop(ctx, sketch, index, mapped)?);
                } else {
                    outers.push(outer.clone());
                    whole.push(json!({
                        "outer": canonical_loop(outer, mapped),
                        "holes": holes
                            .into_iter()
                            .map(|hole| canonical_loop(hole, mapped))
                            .collect::<Vec<_>>(),
                    }));
                }
            }
            Some("trimmed") => {
                trimmed = true;
                let mut outer: Vec<String> = Vec::new();
                for boundary in region
                    .get("outer_boundary")
                    .and_then(Value::as_array)
                    .ok_or("its trimmed region is malformed")?
                {
                    for id in curve_ids(
                        boundary.get("entity"),
                        mapped,
                        boundary.get("reversed").and_then(Value::as_bool) == Some(true),
                    )? {
                        if !outer.contains(&id) {
                            outer.push(id);
                        }
                    }
                }
                outers.push(outer);
            }
            Some("unresolved") => {
                return Err(region
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("its selected region is not supported yet")
                    .to_owned())
            }
            _ => return Err("its profile regions are malformed".to_owned()),
        }
    }
    if trimmed {
        if regions
            .iter()
            .any(|region| region.get("kind").and_then(Value::as_str) == Some("trimmed"))
        {
            let points = region_points(regions, ctx, sketch, mapped).ok_or_else(|| {
                format!(
                    "its trimmed profile boundary does not close unambiguously or has no \
                     unambiguous interior point: {}",
                    unsettled_case(regions, ctx, sketch).text()
                )
            })?;
            return Ok(json!({"type": "points", "points": points}));
        }
        curves(outers)
    } else {
        // A loop that runs along part of another solid line is split there in SolidCraft, and
        // loops of one region that cross bound it by their union: either way its own curves
        // bound none of SolidCraft's profiles, so name each region by a point.
        if shares_an_edge(regions, ctx, sketch) || loops_cross(regions, ctx, sketch) {
            if let Some(points) = region_points(regions, ctx, sketch, mapped) {
                return Ok(json!({"type": "points", "points": points}));
            }
        }
        sorted_whole(json!({"type": "whole_boundaries", "profiles": whole}))
    }
}

/// Selected whole loops whose areas partly overlap cover their union. Neither the loops
/// themselves nor one point for each states it (the shared area is a region of its own), so
/// every region of every loop is taken once; SolidCraft makes those that share edges one
/// body. `None` when no two selected straight-sided loops overlap.
fn overlapped(
    indices: &[Value],
    ctx: &Context,
    sketch: &str,
    mapped: &Mapped,
) -> Result<Option<Value>, String> {
    let entities = sketch_entities(ctx, sketch);
    let rings: Vec<Option<Vec<P2>>> = indices
        .iter()
        .map(|index| {
            let members = source_members(ctx, sketch, index).ok()?;
            let straight = members.iter().all(|member| {
                entities.iter().any(|entity| {
                    entity.get("id") == member.get("entity")
                        && entity.pointer("/geometry/kind").and_then(Value::as_str) == Some("line")
                })
            });
            straight.then(|| super::crossing::loop_ring(members, &entities))?
        })
        .collect();
    let overlap = rings.iter().enumerate().any(|(i, a)| {
        rings
            .iter()
            .skip(i + 1)
            .any(|b| matches!((a, b), (Some(a), Some(b)) if super::crossing::areas_overlap(a, b)))
    });
    if !overlap {
        return Ok(None);
    }
    let mut taken = BTreeSet::new();
    let mut atoms = Vec::new();
    for (index, ring) in indices.iter().zip(&rings) {
        let regions = match ring {
            Some(_) => split_loop(ctx, sketch, index, mapped).ok(),
            None => source_loop(ctx, sketch, index, mapped)
                .ok()
                .filter(|ring| !needs_split(ctx, sketch, index, ring))
                .map(|ring| vec![ring]),
        }
        .ok_or(
            "its selected profile loops overlap each other, and the area they cover together \
             cannot be picked yet",
        )?;
        for region in regions {
            if taken.insert(region.iter().cloned().collect::<BTreeSet<String>>()) {
                atoms.push(region);
            }
        }
    }
    curves(atoms).map(Some)
}

/// A selection of whole-loop regions where a hole-less region encloses another loop the
/// selection names: the enclosing loop alone is not a region of the sketch (the loop inside
/// divides it into a ring and that loop's own disc), and SolidCraft refuses it as an unknown
/// profile. It is the ring around the loops directly inside it plus the disc of each, which
/// take the same material. `None` when nothing needs that, or a region is not a whole loop.
fn expand_enclosing_loops(regions: &[Value], ctx: &Context, sketch: &str) -> Option<Vec<Value>> {
    let index = |value: Option<&Value>| value?.as_u64().and_then(|i| usize::try_from(i).ok());
    let mut wanted: Vec<(usize, Vec<usize>)> = Vec::with_capacity(regions.len());
    for region in regions {
        if region.get("kind").and_then(Value::as_str) != Some("loops") {
            return None;
        }
        let holes = match region.get("holes").and_then(Value::as_array) {
            Some(holes) => holes
                .iter()
                .map(|hole| index(Some(hole)))
                .collect::<Option<Vec<_>>>()?,
            None => Vec::new(),
        };
        wanted.push((index(region.get("outer"))?, holes));
    }
    let row = ctx.row("sketches", sketch)?;
    let entities = sketch_entities(ctx, sketch);
    let mut loops: Vec<usize> = wanted
        .iter()
        .flat_map(|(outer, holes)| std::iter::once(*outer).chain(holes.iter().copied()))
        .collect();
    loops.sort_unstable();
    loops.dedup();
    if loops.len() < 2 {
        return None;
    }
    // Which selected loops lie directly inside each loop.
    let inside = |outer: usize| -> Vec<usize> {
        let within: Vec<usize> = loops
            .iter()
            .copied()
            .filter(|&other| {
                other != outer
                    && super::crossing::nesting(row, &entities, &[outer, other])
                        .is_some_and(|nest| nest.contains(&(outer, vec![other])))
            })
            .collect();
        within
            .iter()
            .copied()
            .filter(|&child| {
                !within.iter().any(|&between| {
                    between != child
                        && super::crossing::nesting(row, &entities, &[between, child])
                            .is_some_and(|nest| nest.contains(&(between, vec![child])))
                })
            })
            .collect()
    };
    let mut out: Vec<(usize, Vec<usize>)> = Vec::with_capacity(wanted.len());
    let mut changed = false;
    let mut pending = wanted;
    // Each step moves to loops strictly inside the one before, so this ends.
    while let Some((outer, holes)) = pending.pop() {
        let children = if holes.is_empty() {
            inside(outer)
        } else {
            Vec::new()
        };
        if children.is_empty() {
            if !out.contains(&(outer, holes.clone())) {
                out.push((outer, holes));
            }
            continue;
        }
        changed = true;
        pending.extend(children.iter().map(|&child| (child, Vec::new())));
        let ring = (outer, children);
        if !out.contains(&ring) {
            out.push(ring);
        }
    }
    if !changed {
        return None;
    }
    out.reverse();
    Some(
        out.into_iter()
            .map(|(outer, holes)| json!({"kind": "loops", "outer": outer, "holes": holes}))
            .collect(),
    )
}

/// The curves of a sketch, and which of them are written as construction.
fn demoted_curves<'a>(
    row: &Value,
    ctx: &'a Context,
    sketch: &str,
) -> (Vec<&'a Value>, super::crossing::Demoted) {
    let entities = sketch_entities(ctx, sketch);
    let demoted = super::crossing::demoted(
        row,
        &entities,
        ctx.arena("features"),
        crate::VersionGate::PinchedRegion.supported(ctx.target_version),
    );
    (entities, demoted)
}

/// Whether a loop of these whole-loop regions (outer or hole) runs along part of a line of the
/// sketch that is written solid.
fn shares_an_edge(regions: &[Value], ctx: &Context, sketch: &str) -> bool {
    let Some(row) = ctx.row("sketches", sketch) else {
        return false;
    };
    let (entities, demoted) = demoted_curves(row, ctx, sketch);
    let demoted: BTreeSet<String> = demoted.crossing.into_iter().chain(demoted.stray).collect();
    regions.iter().any(|region| {
        let holes = region
            .get("holes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        region
            .get("outer")
            .into_iter()
            .chain(holes)
            .filter_map(|index| source_members(ctx, sketch, index).ok())
            .any(|members| super::crossing::shares_an_edge(members, &entities, &demoted))
    })
}

/// Whether two loops of one whole-loop region (outer or holes) cross each other. SolidCraft
/// then bounds the region by their union, which no single loop of the source is.
fn loops_cross(regions: &[Value], ctx: &Context, sketch: &str) -> bool {
    let entities = sketch_entities(ctx, sketch);
    regions.iter().any(|region| {
        let holes = region
            .get("holes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let rings: Vec<Vec<P2>> = region
            .get("outer")
            .into_iter()
            .chain(holes)
            .filter_map(|index| source_members(ctx, sketch, index).ok())
            .filter_map(|members| super::crossing::loop_ring(members, &entities))
            .collect();
        rings.iter().enumerate().any(|(i, a)| {
            rings
                .iter()
                .skip(i + 1)
                .any(|b| super::crossing::rings_cross(a, b))
        })
    })
}

/// Whether two different loops among the picked whole-loop regions use one curve or cross each
/// other. SolidCraft then splits them where they meet, so the regions are named by points.
fn picked_loops_touch(regions: &[Value], ctx: &Context, sketch: &str) -> bool {
    let entities = sketch_entities(ctx, sketch);
    let loops: Vec<&Value> = regions
        .iter()
        .filter_map(|region| region.get("outer"))
        .collect();
    let members: Vec<Option<&[Value]>> = loops
        .iter()
        .map(|index| source_members(ctx, sketch, index).ok())
        .collect();
    let ids = |members: &[Value]| -> BTreeSet<String> {
        members
            .iter()
            .filter_map(|member| member.get("entity").and_then(Value::as_str))
            .map(str::to_owned)
            .collect()
    };
    for (i, a) in members.iter().enumerate() {
        let Some(a) = *a else { continue };
        for (j, b) in members.iter().enumerate().skip(i + 1) {
            let Some(b) = *b else { continue };
            if loops.get(i) == loops.get(j) {
                continue;
            }
            if !ids(a).is_disjoint(&ids(b)) {
                return true;
            }
            if let (Some(ra), Some(rb)) = (
                super::crossing::loop_ring(a, &entities),
                super::crossing::loop_ring(b, &entities),
            ) {
                if super::crossing::rings_cross(&ra, &rb) {
                    return true;
                }
            }
        }
    }
    false
}

/// Each region named by a point strictly inside its trimmed boundary, clear of holes
/// and of the possible chord error. A boundary that does not resolve is refused.
fn region_points(
    regions: &[Value],
    ctx: &Context,
    sketch: &str,
    mapped: &Mapped,
) -> Option<Vec<P2>> {
    let original = region_points_at(regions, ctx, sketch, mapped, false, false);
    if let Some(points) = &original {
        if let Some(points) = points.iter().copied().collect::<Option<Vec<_>>>() {
            return Some(points);
        }
    }
    // Only a boundary no plain polygon closes is read by how its pieces meet, so every region
    // that had a point keeps it.
    let branched = crate::VersionGate::BranchedRegion.supported(ctx.target_version);
    let refined = [(true, false), (true, true), (false, true)]
        .into_iter()
        .filter(|(_, settle)| branched || !settle)
        .find_map(|(refined, settle)| {
            region_points_at(regions, ctx, sketch, mapped, refined, settle)
        })?;
    refined
        .into_iter()
        .enumerate()
        .map(|(index, point)| {
            original
                .as_ref()
                .and_then(|points| points.get(index).copied().flatten())
                .or(point)
        })
        .collect()
}

/// The outer boundary of a trimmed region and then its holes, each with what may touch it.
fn trimmed_rims(region: &Value, gate: bool) -> Option<Vec<(&[Value], Rim)>> {
    let rim = |rim: Rim| if gate { rim } else { Rim::Plain };
    let outer = region.get("outer_boundary")?.as_array()?;
    std::iter::once(Some((outer.as_slice(), rim(Rim::Outer))))
        .chain(
            region
                .get("hole_boundaries")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|hole| Some((hole.as_array()?.as_slice(), rim(Rim::Hole)))),
        )
        .collect()
}

/// Which case keeps these regions from being named by points, for the refusal.
fn unsettled_case(regions: &[Value], ctx: &Context, sketch: &str) -> Unsettled {
    let entities = sketch_entities(ctx, sketch);
    let read = |rims: &[(&[Value], Rim)], refined: bool, settle: bool| {
        let (uses, rims): (Vec<&[Value]>, Vec<Rim>) = rims.iter().copied().unzip();
        super::crossing::sampled_trimmed_rings(&uses, &entities, refined, &rims, settle)
    };
    let newer = !crate::VersionGate::BranchedRegion.supported(ctx.target_version);
    let mut all = Vec::new();
    for region in regions
        .iter()
        .filter(|region| region.get("kind").and_then(Value::as_str) == Some("trimmed"))
    {
        // The case is the boundary's own, whatever the target release can select.
        let Some(rims) = trimmed_rims(region, true) else {
            return Unsettled::Unread;
        };
        for (uses, rim) in &rims {
            if let Some(case) = super::crossing::unsettled(uses, &entities, *rim) {
                return case;
            }
        }
        if newer {
            let closes = read(&rims, false, false).or_else(|| read(&rims, true, false));
            let Some((rings, _)) = closes else {
                return Unsettled::OldTarget;
            };
            if let Some((outer, holes)) = rings.split_first() {
                if holes
                    .iter()
                    .any(|hole| super::crossing::rings_cross(outer, hole))
                {
                    return Unsettled::OldTarget;
                }
            }
        }
        all.extend(rims);
    }
    if read(&all, false, true).is_none() {
        return Unsettled::Charts;
    }
    Unsettled::NoPoint
}

/// `settle` also reads a boundary whose plain polygon doesn't close by how its pieces meet.
fn region_points_at(
    regions: &[Value],
    ctx: &Context,
    sketch: &str,
    mapped: &Mapped,
    refined: bool,
    settle: bool,
) -> Option<Vec<Option<P2>>> {
    let entities = sketch_entities(ctx, sketch);
    let gate = crate::VersionGate::PinchedRegion.supported(ctx.target_version);
    let (boundaries, rims): (Vec<&[Value]>, Vec<Rim>) = regions
        .iter()
        .filter(|region| region.get("kind").and_then(Value::as_str) == Some("trimmed"))
        .map(|region| trimmed_rims(region, gate))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .flatten()
        .unzip();
    let mut used: BTreeSet<&str> = boundaries
        .iter()
        .flat_map(|uses| uses.iter())
        .filter_map(|use_| use_.get("entity").and_then(Value::as_str))
        .collect();
    for region in regions
        .iter()
        .filter(|region| region.get("kind").and_then(Value::as_str) == Some("loops"))
    {
        for index in region.get("outer").into_iter().chain(
            region
                .get("holes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        ) {
            for member in source_members(ctx, sketch, index).ok()? {
                used.insert(member.get("entity")?.as_str()?);
            }
        }
    }
    let used_entities: Vec<&Value> = entities
        .iter()
        .copied()
        .filter(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| used.contains(id))
        })
        .collect();
    let (resolved, mut error) = if boundaries.is_empty() {
        (Vec::new(), 0.0)
    } else {
        super::crossing::sampled_trimmed_rings(&boundaries, &entities, refined, &rims, settle)?
    };
    if !refined {
        // Ends joined at the point between them moved by what the reading itself measured.
        let read = if settle { error } else { 0.0 };
        error = super::crossing::boundary_error(&used_entities)? + read;
    }
    let mut resolved = resolved.into_iter();
    let mut rings = Vec::with_capacity(regions.len());
    let mut holes = Vec::with_capacity(regions.len());
    for region in regions {
        match region.get("kind").and_then(Value::as_str) {
            Some("trimmed") => {
                rings.push(resolved.next()?);
                holes.push(
                    region
                        .get("hole_boundaries")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|_| resolved.next())
                        .collect::<Option<Vec<_>>>()?,
                );
            }
            Some("loops") => {
                let members = source_members(ctx, sketch, region.get("outer")?).ok()?;
                let (ring, bound) =
                    super::crossing::sampled_loop_ring(members, &entities, refined)?;
                if refined {
                    error = error.max(bound);
                }
                rings.push(ring);
                holes.push(
                    region
                        .get("holes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|hole| {
                            let members = source_members(ctx, sketch, hole).ok()?;
                            let (ring, bound) =
                                super::crossing::sampled_loop_ring(members, &entities, refined)?;
                            if refined {
                                error = error.max(bound);
                            }
                            Some(ring)
                        })
                        .collect::<Option<Vec<_>>>()?,
                );
            }
            _ => return None,
        }
    }
    // A line moves by at most the largest defining-point displacement, a circle by its
    // center's, and a spline by its poles'.
    // An arc's center moves by d and its radius by at most 2d (both its center
    // and endpoint can move). Thus 3d bounds the emitted boundary displacement,
    // including endpoint-reference merges farther apart than the position tolerance.
    // Add this to sampling/closure error, rather than taking their maximum.
    if refined || settle {
        let displacement = mapped.point_displacement * 3.0;
        if !displacement.is_finite() || displacement < 0.0 {
            return None;
        }
        error += displacement;
    }
    let frame = sketch_to_mapped(ctx.row("sketches", sketch)?, mapped)?;
    let mut points = Vec::with_capacity(rings.len());
    for (ring, holes) in rings.iter().zip(&holes) {
        // Design regions can state a touching hole separately from the outer ring.
        // That has the same pinched topology as a single perimeter traversing the
        // junction twice, and needs the same writer version gate.
        if !gate
            && holes
                .iter()
                .any(|hole| super::crossing::rings_cross(ring, hole))
        {
            return None;
        }
        // Regions can overlap: one stored with no hole can cover a smaller one selected beside
        // it. Its point stays out of the smaller one, which has its own.
        let area = super::crossing::ring_area(ring);
        let mut others: Vec<&[P2]> = holes.iter().map(Vec::as_slice).collect();
        others.extend(
            rings
                .iter()
                .filter(|other| super::crossing::ring_area(other) < area)
                .map(Vec::as_slice),
        );
        let point = if refined || settle {
            super::crossing::narrow_interior_point(ring, &others, error)
        } else {
            super::crossing::interior_point(ring, &others, error)
        };
        points.push(point.map(&frame));
    }
    Some(points)
}

/// Bounds of the selected trimmed exteriors in a coordinate of the written sketch.
/// Whole carriers cannot prove the side of a revolve whose region trims across its axis.
pub(super) fn trimmed_bounds(
    reference: Option<&Value>,
    ctx: &Context,
    mapped: &Mapped,
    at: impl Fn(P2) -> f64,
) -> Option<(f64, f64)> {
    let reference = reference?;
    if reference.get("kind")?.as_str()? != "sketch_regions" {
        return None;
    }
    let value = reference.get("value")?;
    let sketch = value.get("sketch")?.as_str()?;
    let entities = sketch_entities(ctx, sketch);
    let frame = sketch_to_mapped(ctx.row("sketches", sketch)?, mapped)?;
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for region in value.get("regions")?.as_array()? {
        if region.get("kind")?.as_str()? != "trimmed" {
            return None;
        }
        let (a, b) = super::crossing::trimmed_bounds(
            region.get("outer_boundary")?.as_array()?,
            &entities,
            |p| at(frame(p)),
        )?;
        low = low.min(a);
        high = high.max(b);
    }
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

/// Sketch coordinates as the source stores them, in the written sketch's coordinates: the same,
/// unless the written sketch's plane was turned or moved. Without a stored frame, the same.
fn sketch_to_mapped<'a>(sketch: &Value, mapped: &'a Mapped) -> Option<impl Fn(P2) -> P2 + 'a> {
    let frame = sketch.pointer("/placement/frame");
    let v3 = |name: &str| {
        let row = frame?.get(name)?;
        Some([
            row.get("x")?.as_f64()?,
            row.get("y")?.as_f64()?,
            row.get("z")?.as_f64()?,
        ])
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let source = match (v3("origin"), v3("normal"), v3("u_axis")) {
        (Some(origin), Some(n), Some(u)) => {
            let length = dot(u, u).sqrt();
            let u = [u[0] / length, u[1] / length, u[2] / length];
            let scale = dot(n, n).sqrt();
            let n = [n[0] / scale, n[1] / scale, n[2] / scale];
            let v = [
                n[1] * u[2] - n[2] * u[1],
                n[2] * u[0] - n[0] * u[2],
                n[0] * u[1] - n[1] * u[0],
            ];
            Some((origin, u, v))
        }
        _ => None,
    };
    Some(move |point: P2| {
        let Some((origin, u, v)) = source else {
            return point;
        };
        let world = [
            origin[0] + point[0] * u[0] + point[1] * v[0],
            origin[1] + point[0] * u[1] + point[1] * v[1],
            origin[2] + point[0] * u[2] + point[1] * v[2],
        ];
        let from = [
            world[0] - mapped.origin[0],
            world[1] - mapped.origin[1],
            world[2] - mapped.origin[2],
        ];
        [
            from[0] * mapped.x_dir[0] + from[1] * mapped.x_dir[1] + from[2] * mapped.x_dir[2],
            from[0] * mapped.y_dir[0] + from[1] * mapped.y_dir[1] + from[2] * mapped.y_dir[2],
        ]
    })
}

/// Profiles bounded by the selected curves: each connected group of them is one loop.
fn entities(entities: Option<&Value>, mapped: &Mapped) -> Result<Value, String> {
    curves(
        groups(entities, mapped)?
            .into_iter()
            .map(|(_, curves)| curves)
            .collect(),
    )
}

/// The open curve chains a surface feature's profile picks, as SolidCraft curve ids, when it
/// picks sketch entities that form only open chains; `None` when it picks a closed profile or
/// anything else. A pick mixing open chains and closed loops is refused.
pub(super) fn open_chains(
    profile: Option<&Value>,
    ctx: &Context,
) -> Result<Option<(String, Vec<String>)>, String> {
    let Some(profile) = profile.map(planar) else {
        return Ok(None);
    };
    if profile.get("kind").and_then(Value::as_str) != Some("sketch_entities") {
        return Ok(None);
    }
    let value = profile.get("value").unwrap_or(&Value::Null);
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or("reading this profile sketch reference is not supported yet")?;
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("its sketch is not an earlier mapped sketch")?;
    let groups = groups(value.get("entities"), mapped)?;
    // A chain is closed when each of its end points joins two of its curves; a closed curve
    // (a circle) has no end points.
    let closed = |points: &[usize]| {
        points
            .iter()
            .all(|p| points.iter().filter(|q| *q == p).count() == 2)
    };
    let open = groups.iter().filter(|(points, _)| !closed(points)).count();
    if open == 0 {
        return Ok(None);
    }
    if open < groups.len() {
        return Err(
            "a profile mixing open curve chains and closed loops is not mapped yet".to_owned(),
        );
    }
    let curves = groups.into_iter().flat_map(|(_, curves)| curves).collect();
    Ok(Some((sketch.to_owned(), curves)))
}

/// A chain of picked curves: its end point indices (one per curve end) and its SolidCraft
/// curve ids, in selection order.
type Chain = (Vec<usize>, Vec<String>);

/// The picked entities, joined into chains where they share end points.
fn groups(entities: Option<&Value>, mapped: &Mapped) -> Result<Vec<Chain>, String> {
    let entities = entities
        .and_then(Value::as_array)
        .ok_or("its profile entities are malformed")?;
    let mut groups: Vec<Chain> = Vec::new();
    for entity in entities {
        let id = entity
            .as_str()
            .ok_or("its profile entities are malformed")?;
        let curve = mapped
            .curve(id)
            .ok_or("its profile uses a curve the sketch does not carry")?;
        let points: Vec<usize> = [curve.start, curve.end].into_iter().flatten().collect();
        // The curve joins the first group it touches; any other group it touches joins that
        // one too. Curves keep their selection order.
        let touching: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, (group, _))| points.iter().any(|p| group.contains(p)))
            .map(|(index, _)| index)
            .collect();
        match touching.split_first() {
            None => groups.push((points, curve.ids())),
            Some((&first, others)) => {
                for &other in others.iter().rev() {
                    if other < groups.len() {
                        let (other_points, other_curves) = groups.remove(other);
                        if let Some(group) = groups.get_mut(first) {
                            group.0.extend(other_points);
                            group.1.extend(other_curves);
                        }
                    }
                }
                if let Some(group) = groups.get_mut(first) {
                    group.0.extend(points);
                    group.1.extend(curve.ids());
                }
            }
        }
    }
    Ok(groups)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::history::sketch::{Curve, Shape};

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

    #[test]
    fn outside_points_resolve_loops_and_refuse_boundary_or_missing_regions() {
        let mut entities = Vec::new();
        let mut loops = Vec::new();
        for (i, [x, y, w, h]) in [
            [1.0, 1.0, 4.0, 6.0],
            [2.0, 2.0, 1.0, 2.0],
            [7.0, 2.0, 2.0, 3.0],
        ]
        .into_iter()
        .enumerate()
        {
            let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            let mut members = Vec::new();
            for j in 0..4 {
                let id = format!("edge-{}", i * 4 + j);
                members.push(json!({"entity":id,"reversed":false}));
                let [u, v] = corners[j];
                let [a, b] = corners[(j + 1) % 4];
                entities.push(json!({"id":id,"geometry":{"kind":"line","start":{"u":u,"v":v},"end":{"u":a,"v":b}}}));
            }
            loops.push(members);
        }
        let source = json!({"profiles":loops});
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let (_, mapped) = super::super::sketch::synthesized(1, "Test", frame, &entities).unwrap();
        let selected = outside_loops(
            &source,
            &entities,
            &mapped,
            &json!({"type":"points","points":[[1.5,1.5],[8.0,3.0]]}),
        )
        .unwrap();
        assert_eq!(selected["profiles"].as_array().unwrap().len(), 3);
        let inside_hole = outside_loops(
            &source,
            &entities,
            &mapped,
            &json!({"type":"points","points":[[2.5,3.0]]}),
        )
        .unwrap();
        assert_eq!(inside_hole["profiles"].as_array().unwrap().len(), 1);
        for point in [[1.0, 1.0], [20.0, 20.0]] {
            assert!(outside_loops(
                &source,
                &entities,
                &mapped,
                &json!({"type":"points","points":[point]})
            )
            .unwrap_err()
            .contains("exactly one region"));
        }
    }

    #[test]
    fn sketch_spline_chain_selection_reverses_piece_order() {
        let mut mapped = mapped();
        let Shape::Curve(mut whole) = line(0, 1, 3) else {
            return;
        };
        let Shape::Curve(a) = line(0, 1, 2) else {
            return;
        };
        let Shape::Curve(b) = line(1, 2, 3) else {
            return;
        };
        whole.kind = "compound_spline";
        whole.pieces = vec![a, b];
        mapped
            .shapes
            .insert("chain".to_owned(), Shape::Curve(whole));
        assert_eq!(
            curve_ids(Some(&json!("chain")), &mapped, false).unwrap(),
            vec!["l1", "l2"]
        );
        assert_eq!(
            curve_ids(Some(&json!("chain")), &mapped, true).unwrap(),
            vec!["l2", "l1"]
        );
        assert_eq!(
            mapped.boundaries(vec![vec!["chain".to_owned()]]).unwrap(),
            vec![vec!["l1", "l2"]]
        );
    }

    /// Two separate triangles (curves l1–l3 and l4–l6) and a circle c1.
    fn mapped() -> Mapped {
        let mut shapes = BTreeMap::new();
        for (i, (a, b)) in [(1, 2), (2, 3), (3, 1), (4, 5), (5, 6), (6, 4)]
            .into_iter()
            .enumerate()
        {
            shapes.insert(format!("e{i}"), line(i, a, b));
        }
        shapes.insert(
            "circle".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 6,
                id: "c1".to_owned(),
                kind: "circle",
                start: None,
                end: None,
                center: Some(7),
            }),
        );
        Mapped {
            feature: 1,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0; 3],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: Vec::new(),
            shapes,
        }
    }

    fn model() -> Value {
        json!({"sketches": [{"id": "s", "profiles": [
            [{"entity": "e0", "reversed": false}, {"entity": "e1", "reversed": false}, {"entity": "e2", "reversed": false}],
            [{"entity": "circle", "reversed": false}],
        ]}]})
    }

    fn select(model: &Value, profile: Value) -> Result<Value, String> {
        let mut ctx = Context::testing(model);
        ctx.sketches.insert("s".to_owned(), mapped());
        super::profile(Some(&profile), &ctx).map(|(_, selection)| selection)
    }

    /// `model` with the first triangle's loop also running over the left-out line `z`.
    fn with_left_out_line(at: usize) -> Value {
        let mut model = model();
        model["sketches"][0]["profiles"][0]
            .as_array_mut()
            .unwrap()
            .insert(at, json!({"entity": "z", "reversed": false}));
        model
    }

    fn select_left_out(model: &Value, missing: Option<&str>) -> Result<Value, String> {
        let mut mapped = mapped();
        mapped.shapes.insert("z".to_owned(), Shape::Collapsed(2));
        if let Some(entity) = missing {
            mapped.shapes.insert(entity.to_owned(), Shape::Collapsed(2));
        }
        let mut ctx = Context::testing(model);
        ctx.sketches.insert("s".to_owned(), mapped);
        super::profile(
            Some(&json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0]}})),
            &ctx,
        )
        .map(|(_, selection)| selection)
    }

    #[test]
    fn a_picked_loop_goes_on_without_a_line_of_no_length() {
        let plain = select(
            &model(),
            json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0]}}),
        )
        .unwrap();
        for at in 0..=3 {
            assert_eq!(
                select_left_out(&with_left_out_line(at), None).unwrap(),
                plain
            );
        }
    }

    #[test]
    fn a_picked_loop_left_open_by_a_line_of_no_length_is_refused() {
        // Only two straight lines remain.
        let why = select_left_out(&with_left_out_line(1), Some("e1")).unwrap_err();
        assert!(why.contains("do not close"), "{why}");
        // The loop skips one of its sides.
        let mut open = with_left_out_line(1);
        open["sketches"][0]["profiles"][0][3] = json!({"entity": "e3", "reversed": false});
        let why = select_left_out(&open, None).unwrap_err();
        assert!(why.contains("do not close"), "{why}");
        // A sketch with this one loop takes every region, which must not hide the gap.
        open["sketches"][0]["profiles"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        let mut mapped = mapped();
        mapped.shapes.insert("z".to_owned(), Shape::Collapsed(2));
        let mut ctx = Context::testing(&open);
        ctx.sketches.insert("s".to_owned(), mapped);
        let region = json!({"kind": "sketch_regions", "value": {"sketch": "s", "regions": [
            {"kind": "loops", "outer": 0, "holes": []}]}});
        let why = super::profile(Some(&region), &ctx).unwrap_err();
        assert!(why.contains("do not close"), "{why}");
    }

    #[test]
    fn a_whole_pick_names_each_region_once_and_stays_within_what_solidcraft_loads() {
        let ring = json!({"outer": ["l2", "l1"], "holes": [["c1"], ["c1"]]});
        let picked = sorted_whole(json!({"type": "whole_boundaries", "profiles": [
            ring, {"outer": ["c1"], "holes": []}, ring,
        ]}))
        .unwrap();
        assert_eq!(
            picked,
            json!({"type": "whole_boundaries", "profiles": [
                {"outer": ["l1", "l2"], "holes": [["c1"]]},
                {"outer": ["c1"], "holes": []},
            ]})
        );

        let regions = |count: usize| -> Vec<Value> {
            (0..count)
                .map(|index| json!({"outer": [format!("c{index}")], "holes": []}))
                .collect()
        };
        assert!(sorted_whole(
            json!({"type": "whole_boundaries", "profiles": regions(MAX_WHOLE_PROFILES)})
        )
        .is_ok());
        let why = sorted_whole(
            json!({"type": "whole_boundaries", "profiles": regions(MAX_WHOLE_PROFILES + 1)}),
        )
        .unwrap_err();
        assert!(why.contains("129 regions"), "{why}");

        let holes: Vec<Value> = (0..=MAX_WHOLE_PROFILES)
            .map(|index| json!([format!("c{index}")]))
            .collect();
        let why = sorted_whole(json!({"type": "whole_boundaries", "profiles": [
            {"outer": ["l1", "l2"], "holes": holes},
        ]}))
        .unwrap_err();
        assert!(why.contains("129 holes"), "{why}");
    }

    #[test]
    fn whole_loop_regions_keep_their_holes() {
        let model = model();
        let selection = select(
            &model,
            json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "loops", "outer": 0, "holes": [1]}]}}),
        );
        assert_eq!(
            selection.unwrap(),
            json!({"type": "whole_boundaries", "profiles": [
                {"outer": ["l1", "l2", "l3"], "holes": [["c1"]]}
            ]})
        );
    }

    #[test]
    fn a_region_picked_twice_is_written_once() {
        let model = model();
        let selection = select(
            &model,
            json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "loops", "outer": 0, "holes": [1]},
                        {"kind": "loops", "outer": 0, "holes": [1]}]}}),
        );
        assert_eq!(
            selection.unwrap(),
            json!({"type": "whole_boundaries", "profiles": [
                {"outer": ["l1", "l2", "l3"], "holes": [["c1"]]}
            ]})
        );
    }

    const BIG: f64 = 20.0;
    const SMALL: f64 = 1.0;
    const PIN: f64 = 7.0;

    /// A large circle and a small one crossing at its top. A stored parameter can run against
    /// the sketch's angle, so taken at face value the small arc would lie outside the large
    /// circle, a bump.
    fn crossing_circles() -> (Value, Mapped) {
        let circle = |id: &str, center: [f64; 2], radius: f64| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "circle",
                "center": {"u": center[0], "v": center[1]}, "radius": radius}, "endpoint_refs": [], "construction": false})
        };
        let model = json!({
            "sketches": [{"id": "s", "profiles": [], "placement": {"kind": "resolved", "frame": {
                "origin": {"x": 0.0, "y": 0.0, "z": 0.0}, "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}}}],
            "sketch_entities": [circle("big", [0.0, 0.0], BIG), circle("small", [0.0, BIG], SMALL),
                circle("pin", [0.0, 0.0], PIN)],
        });
        let mut shapes = BTreeMap::new();
        for (index, (entity, id)) in [("big", "c1"), ("small", "c2"), ("pin", "c3")]
            .into_iter()
            .enumerate()
        {
            shapes.insert(
                entity.to_owned(),
                Shape::Curve(Curve {
                    pieces: Vec::new(),
                    index,
                    id: id.to_owned(),
                    kind: "circle",
                    start: None,
                    end: None,
                    center: None,
                }),
            );
        }
        let mut mapped = mapped();
        mapped.shapes = shapes;
        mapped.origin = [0.0, 0.0, 0.0];
        mapped.x_dir = [1.0, 0.0, 0.0];
        mapped.y_dir = [0.0, 1.0, 0.0];
        (model, mapped)
    }

    fn notch_region() -> Value {
        // Where the circles cross, by geometry: the big circle's top is cut away, closed by the
        // small circle's lower half. The parameters are minus the sketch's angle.
        let (big, small, centre) = (BIG, SMALL, BIG);
        let along = (centre * centre + big * big - small * small) / (2.0 * centre);
        let height = (big * big - along * along).sqrt();
        let delta = height.atan2(along);
        let epsilon = (centre - along).atan2(height);
        let half_pi = std::f64::consts::FRAC_PI_2;
        let pi = std::f64::consts::PI;
        json!({"kind": "trimmed", "outer_boundary": [
            {"entity": "big", "parameter_range": [delta - half_pi, 3.0 * half_pi - delta], "reversed": false},
            {"entity": "small", "parameter_range": [epsilon, pi - epsilon], "reversed": true}], "hole_boundaries": []})
    }

    fn selected(model: &Value, mapped: Mapped, regions: Value) -> Value {
        let mut ctx = Context::testing(model);
        ctx.sketches.insert("s".to_owned(), mapped);
        super::profile(
            Some(&json!({"kind": "sketch_regions", "value": {"sketch": "s", "regions": regions}})),
            &ctx,
        )
        .unwrap()
        .1
    }

    #[test]
    fn a_notch_is_named_by_a_point_in_the_notched_region_and_not_the_bump() {
        let (model, mapped) = crossing_circles();
        let selection = selected(&model, mapped, json!([notch_region()]));
        assert_eq!(selection["type"], "points", "{selection}");
        let point = &selection["points"][0];
        let (x, y) = (point[0].as_f64().unwrap(), point[1].as_f64().unwrap());
        assert!(x.hypot(y) < BIG, "inside the big circle: {selection}");
        assert!(
            x.hypot(y - BIG) > SMALL,
            "outside the small one: {selection}"
        );
    }

    #[test]
    fn a_shared_circle_chart_does_not_mirror_an_unrelated_directed_semicircle() {
        let (mut model, mut mapped) = crossing_circles();
        model["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "diameter", "sketch": "s", "geometry": {"kind": "line",
                "start": {"u": -BIG, "v": 0.0}, "end": {"u": BIG, "v": 0.0}}, "endpoint_refs": [], "construction": false}));
        mapped.shapes.insert(
            "diameter".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 3,
                id: "l1".to_owned(),
                kind: "line",
                start: None,
                end: None,
                center: None,
            }),
        );
        let half = json!({"kind": "trimmed", "outer_boundary": [
            {"entity": "diameter", "parameter_range": [0.0, 1.0], "reversed": false},
            {"entity": "big", "parameter_range": [0.0, std::f64::consts::PI], "reversed": false}], "hole_boundaries": []});
        // The diameter alone closes against either semicircle. The notch fixes the reading
        // of their shared circle, so both selected regions have one resolved shape.
        let picked = selected(&model, mapped, json!([notch_region(), half]));
        assert_eq!(picked["type"], "points", "{picked}");
        assert!(picked["points"][1][1].as_f64().unwrap() < 0.0, "{picked}");

        let (mut model, mut mapped) = crossing_circles();
        model["sketch_entities"].as_array_mut().unwrap().extend([
            json!({"id": "diameter", "sketch": "s", "geometry": {"kind": "line",
                "start": {"u": -PIN, "v": 0.0}, "end": {"u": PIN, "v": 0.0}}, "endpoint_refs": [], "construction": false}),
        ]);
        mapped.shapes.insert(
            "diameter".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 3,
                id: "l1".to_owned(),
                kind: "line",
                start: None,
                end: None,
                center: None,
            }),
        );
        let unrelated = json!({"kind": "trimmed", "outer_boundary": [
            {"entity": "diameter", "parameter_range": [0.0, 1.0], "reversed": false},
            {"entity": "pin", "parameter_range": [0.0, std::f64::consts::PI], "reversed": false}], "hole_boundaries": []});
        let picked = selected(&model, mapped, json!([notch_region(), unrelated]));
        assert_eq!(picked["type"], "points", "{picked}");
        assert!(picked["points"][1][1].as_f64().unwrap() > 0.0, "{picked}");
    }

    #[test]
    fn a_legacy_chart_with_two_different_closed_half_discs_is_refused() {
        let (mut model, mut mapped) = crossing_circles();
        model["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "diameter", "sketch": "s", "geometry": {"kind": "line",
                    "start": {"u": 0.0, "v": -PIN}, "end": {"u": 0.0, "v": PIN}}, "endpoint_refs": [], "construction": false}));
        mapped.shapes.insert(
            "diameter".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 3,
                id: "l1".to_owned(),
                kind: "line",
                start: None,
                end: None,
                center: None,
            }),
        );
        let reference = json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "trimmed", "outer_boundary": [
                {"entity": "diameter", "parameter_range": [0.0, 1.0], "reversed": false},
                {"entity": "pin", "parameter_range": [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2], "reversed": false}], "hole_boundaries": []}]}});
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), mapped);
        assert!(super::profile(Some(&reference), &ctx)
            .unwrap_err()
            .contains("does not close unambiguously"));
    }

    #[test]
    fn overlapping_regions_each_get_a_point_of_their_own() {
        // A region stored with no hole covers the disc selected beside it.
        let (model, mapped) = crossing_circles();
        let half = |from: f64, to: f64| json!({"entity": "pin", "parameter_range": [from, to], "reversed": false});
        let pi = std::f64::consts::PI;
        let selection = selected(
            &model,
            mapped,
            json!([notch_region(), {"kind": "trimmed", "outer_boundary": [
                half(0.0, pi), half(pi, 2.0 * pi)], "hole_boundaries": []}]),
        );
        let at = |n: usize| {
            let p = &selection["points"][n];
            (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())
        };
        assert!(
            at(0).0.hypot(at(0).1) > PIN,
            "the ring, not the disc: {selection}"
        );
        assert!(at(1).0.hypot(at(1).1) < PIN, "the disc: {selection}");
    }

    #[test]
    fn an_unclosed_or_unplaced_trimmed_boundary_is_refused() {
        let (model, mapped) = crossing_circles();
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), mapped);
        let profile = json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "trimmed", "outer_boundary": [
                {"entity": "big", "parameter_range": [0.0, 1.0], "reversed": false},
                {"entity": "small", "parameter_range": [0.0, 1.0], "reversed": false}], "hole_boundaries": []}]}});
        assert!(super::profile(Some(&profile), &ctx)
            .unwrap_err()
            .contains("does not close unambiguously"));
        let boundary =
            |e: &str| json!({"entity": e, "parameter_range": [0.0, 1.0], "reversed": false});
        let selection = select(
            &self::model(),
            json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "trimmed", "outer_boundary": [
                boundary("e0"), boundary("e1"), boundary("e2"), boundary("e0")], "hole_boundaries": []}]}}),
        );
        assert!(selection
            .unwrap_err()
            .contains("does not close unambiguously"));
    }

    /// A sketch of these lines and circles, every one solid, on the ground plane.
    fn drawing(curves: &[(&str, Value)]) -> (Value, Mapped) {
        let entities: Vec<Value> = curves
            .iter()
            .map(|(id, geometry)| {
                json!({"id": id, "sketch": "s", "geometry": geometry, "endpoint_refs": [],
                    "construction": false})
            })
            .collect();
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let (_, mapped) = super::super::sketch::synthesized(1, "Test", frame, &entities).unwrap();
        let model = json!({
            "sketches": [{"id": "s", "profiles": [], "placement": {"kind": "resolved", "frame": {
                "origin": {"x": 0.0, "y": 0.0, "z": 0.0}, "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}}}],
            "sketch_entities": entities,
        });
        (model, mapped)
    }

    fn straight(a: P2, b: P2) -> Value {
        json!({"kind": "line", "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}})
    }

    fn round(center: P2, radius: f64) -> Value {
        json!({"kind": "circle", "center": {"u": center[0], "v": center[1]}, "radius": radius})
    }

    fn along_line(id: &str) -> Value {
        json!({"entity": id, "parameter_range": [0.0, 1.0], "reversed": false})
    }

    fn back_along(id: &str) -> Value {
        json!({"entity": id, "parameter_range": [0.0, 1.0], "reversed": true})
    }

    fn turn(id: &str, from: f64, to: f64) -> Value {
        json!({"entity": id, "parameter_range": [from, to], "reversed": false})
    }

    /// What one trimmed region of this sketch is named by: its point, or the refusal.
    fn picked_for(
        curves: &[(&str, Value)],
        outer: &[Value],
        holes: &[Vec<Value>],
        target: &str,
    ) -> Result<P2, String> {
        let (model, mapped) = drawing(curves);
        let mut ctx = Context::testing(&model);
        ctx.target_version = target.parse().unwrap();
        ctx.sketches.insert("s".to_owned(), mapped);
        let (_, selection) = super::profile(
            Some(
                &json!({"kind": "sketch_regions", "value": {"sketch": "s", "regions": [
                {"kind": "trimmed", "outer_boundary": outer, "hole_boundaries": holes}]}}),
            ),
            &ctx,
        )?;
        let points = selection["points"].as_array().unwrap();
        assert_eq!(points.len(), 1, "{selection}");
        Ok([
            points[0][0].as_f64().unwrap(),
            points[0][1].as_f64().unwrap(),
        ])
    }

    fn picked(
        curves: &[(&str, Value)],
        outer: &[Value],
        holes: &[Vec<Value>],
    ) -> Result<P2, String> {
        picked_for(curves, outer, holes, "0.69.0")
    }

    const PI: f64 = std::f64::consts::PI;

    /// A 20 mm square whose left and right sides are divided halfway up.
    fn divided_square() -> Vec<(&'static str, Value)> {
        vec![
            ("bottom", straight([0.0, 0.0], [20.0, 0.0])),
            ("right low", straight([20.0, 0.0], [20.0, 10.0])),
            ("right high", straight([20.0, 10.0], [20.0, 20.0])),
            ("top", straight([20.0, 20.0], [0.0, 20.0])),
            ("left high", straight([0.0, 20.0], [0.0, 10.0])),
            ("left low", straight([0.0, 10.0], [0.0, 0.0])),
        ]
    }

    #[test]
    fn pieces_that_overshoot_their_corner_within_tolerance_close_there() {
        let square = |over: f64| {
            vec![
                ("bottom", straight([0.0, 0.0], [10.0 + over, 0.0])),
                ("right", straight([10.0, -over], [10.0, 10.0])),
                ("top", straight([10.0, 10.0], [0.0, 10.0])),
                ("left", straight([0.0, 10.0], [0.0, 0.0])),
            ]
        };
        let around = ["bottom", "right", "top", "left"].map(along_line);
        let [x, y] = picked(&square(0.0005), &around, &[]).unwrap();
        assert!(x > 0.0 && x < 10.0 && y > 0.0 && y < 10.0, "{x} {y}");
        let why = picked(&square(0.005), &around, &[]).unwrap_err();
        assert!(why.contains("doesn't start where the one before"), "{why}");
    }

    #[test]
    fn two_holes_that_each_touch_the_outer_boundary_once_leave_one_region() {
        let mut curves = divided_square();
        curves.push(("east", round([16.0, 10.0], 4.0)));
        curves.push(("west", round([4.0, 10.0], 4.0)));
        let around = [
            along_line("bottom"),
            along_line("right low"),
            turn("east", 0.0, 2.0 * PI),
            along_line("right high"),
            along_line("top"),
            along_line("left high"),
            turn("west", PI, 3.0 * PI),
            along_line("left low"),
        ];
        let [x, y] = picked(&curves, &around, &[]).unwrap();
        assert!(x > 0.0 && x < 20.0 && y > 0.0 && y < 20.0, "{x} {y}");
        assert!((x - 16.0).hypot(y - 10.0) > 4.0, "{x} {y}");
        assert!((x - 4.0).hypot(y - 10.0) > 4.0, "{x} {y}");
        for older in ["0.53.0", "0.59.0"] {
            let why = picked_for(&curves, &around, &[], older).unwrap_err();
            assert!(why.contains("choose SolidCraft 0.60 or newer"), "{why}");
        }
    }

    #[test]
    fn a_curve_with_the_region_on_both_sides_leaves_its_region_whole() {
        // A line that ends inside the square: the boundary runs along it and back.
        let mut curves = divided_square();
        curves.push(("cut", straight([20.0, 10.0], [8.0, 10.0])));
        let around = |cut: [Value; 2]| {
            let [there, back] = cut;
            vec![
                along_line("bottom"),
                along_line("right low"),
                there,
                back,
                along_line("right high"),
                along_line("top"),
                along_line("left high"),
                along_line("left low"),
            ]
        };
        let both = around([along_line("cut"), back_along("cut")]);
        let [x, y] = picked(&curves, &both, &[]).unwrap();
        assert!(x > 0.0 && x < 20.0 && y > 0.0 && y < 20.0, "{x} {y}");
        assert!((y - 10.0).abs() > 1e-3 || x < 8.0, "on the cut: {x} {y}");

        // The same line outside the square borders nothing of it.
        curves.pop();
        curves.push(("cut", straight([20.0, 10.0], [32.0, 10.0])));
        let why = picked(&curves, &both, &[]).unwrap_err();
        assert!(why.contains("region on both sides"), "{why}");
    }

    #[test]
    fn a_line_that_joins_a_hole_to_the_outer_boundary_keeps_the_hole_out() {
        let mut curves = divided_square();
        curves.push(("bridge", straight([20.0, 10.0], [14.0, 10.0])));
        curves.push(("hole", round([10.0, 10.0], 4.0)));
        let around = [
            along_line("bottom"),
            along_line("right low"),
            along_line("bridge"),
            turn("hole", 0.0, 2.0 * PI),
            back_along("bridge"),
            along_line("right high"),
            along_line("top"),
            along_line("left high"),
            along_line("left low"),
        ];
        let [x, y] = picked(&curves, &around, &[]).unwrap();
        assert!(x > 0.0 && x < 20.0 && y > 0.0 && y < 20.0, "{x} {y}");
        assert!((x - 10.0).hypot(y - 10.0) > 4.0, "{x} {y}");
    }

    #[test]
    fn two_holes_that_touch_each_other_are_one_hole_boundary() {
        let mut curves = divided_square();
        curves.push(("near", round([7.0, 10.0], 3.0)));
        curves.push(("far", round([13.0, 10.0], 3.0)));
        let around = [
            "bottom",
            "right low",
            "right high",
            "top",
            "left high",
            "left low",
        ]
        .map(along_line);
        let holes = [vec![turn("near", 0.0, 2.0 * PI), turn("far", PI, 3.0 * PI)]];
        let [x, y] = picked(&curves, &around, &holes).unwrap();
        assert!(x > 0.0 && x < 20.0 && y > 0.0 && y < 20.0, "{x} {y}");
        assert!((x - 7.0).hypot(y - 10.0) > 3.0, "{x} {y}");
        assert!((x - 13.0).hypot(y - 10.0) > 3.0, "{x} {y}");
        // As an outer boundary the same two circles go around two separate areas.
        let why = picked(&curves, &holes[0], &[]).unwrap_err();
        assert!(why.contains("separate areas"), "{why}");
    }

    #[test]
    fn a_hole_that_divides_its_region_stays_refused() {
        // The circle touches both long sides: what is left is two areas, and nothing says which.
        let curves = [
            ("bottom", straight([0.0, 0.0], [20.0, 0.0])),
            ("right low", straight([20.0, 0.0], [20.0, 20.0])),
            ("right high", straight([20.0, 20.0], [20.0, 40.0])),
            ("top", straight([20.0, 40.0], [0.0, 40.0])),
            ("left high", straight([0.0, 40.0], [0.0, 20.0])),
            ("left low", straight([0.0, 20.0], [0.0, 0.0])),
            ("circle", round([10.0, 20.0], 10.0)),
        ];
        let around = [
            along_line("bottom"),
            along_line("right low"),
            turn("circle", 0.0, PI),
            turn("circle", PI, 2.0 * PI),
            along_line("right high"),
            along_line("top"),
            along_line("left high"),
            along_line("left low"),
        ];
        let why = picked(&curves, &around, &[]).unwrap_err();
        assert!(why.contains("touch in more than one point"), "{why}");
    }

    #[test]
    fn pieces_of_two_curves_that_run_along_each_other_stay_refused() {
        // The right side goes past the corner, and another line comes back over it.
        let curves = [
            ("bottom", straight([0.0, 0.0], [10.0, 0.0])),
            ("right", straight([10.0, 0.0], [10.0, 14.0])),
            ("over", straight([10.0, 14.0], [10.0, 10.0])),
            ("top", straight([10.0, 10.0], [0.0, 10.0])),
            ("left", straight([0.0, 10.0], [0.0, 0.0])),
        ];
        let around = ["bottom", "right", "over", "top", "left"].map(along_line);
        let why = picked(&curves, &around, &[]).unwrap_err();
        assert!(why.contains("run along each other"), "{why}");
    }

    #[test]
    fn selected_entities_group_into_connected_loops() {
        let model = model();
        let selection = select(
            &model,
            json!({"kind": "sketch_entities", "value": {"sketch": "s",
            "entities": ["e0", "e3", "e1", "e4", "e2", "e5", "circle"]}}),
        )
        .unwrap();
        assert_eq!(
            selection,
            json!({"type": "curves", "loops": [["l1", "l2", "l3"], ["l4", "l5", "l6"], ["c1"]]})
        );
    }

    #[test]
    fn a_crossed_profile_without_solved_geometry_is_refused() {
        // The first triangle with a curve inside it, which its loop runs along both ways (as a
        // rectangle with its diagonals drawn comes from Fusion), and the circle.
        let model = json!({"sketches": [{"id": "s", "profiles": [
            [{"entity": "e0", "reversed": false}, {"entity": "e3", "reversed": false}, {"entity": "e1", "reversed": false},
             {"entity": "e3", "reversed": true}, {"entity": "e2", "reversed": false}],
            [{"entity": "circle", "reversed": false}],
        ]}]});
        let every = select(
            &model,
            json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [1, 0]}}),
        );
        assert_eq!(every.unwrap(), json!({"type": "all"}));
        let some = select(
            &model,
            json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0]}}),
        );
        assert_eq!(
            some.unwrap_err(),
            "a profile crossed by its own sketch's curves is not mapped yet"
        );
        // A loop that uses each curve once is selected by its curves, as before.
        let plain = select(
            &model,
            json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [1]}}),
        );
        assert_eq!(plain.unwrap(), json!({"type": "curves", "loops": [["c1"]]}));
    }

    #[test]
    fn a_missing_profile_table_needs_one_complete_simple_line_region() {
        let square = |offset: f64| {
            let points = [
                [offset, 0.0],
                [offset + 1.0, 0.0],
                [offset + 1.0, 1.0],
                [offset, 1.0],
            ];
            (0..4)
                .map(|i| {
                    let a = points[i];
                    let b = points[(i + 1) % 4];
                    json!({"id":format!("line-{offset}-{i}"),"geometry":{"kind":"line",
                        "start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}})
                })
                .collect::<Vec<_>>()
        };
        let mut entities = square(0.0);
        assert!(super::only_line_region(
            &entities.iter().collect::<Vec<_>>()
        ));
        entities.extend(square(3.0));
        assert!(!super::only_line_region(
            &entities.iter().collect::<Vec<_>>()
        ));
        let _ = entities.pop();
        assert!(!super::only_line_region(
            &entities.iter().collect::<Vec<_>>()
        ));
        entities.clear();
        entities.push(json!({"id":"opaque","geometry":{"kind":"native"}}));
        assert!(!super::only_line_region(
            &entities.iter().collect::<Vec<_>>()
        ));
    }

    #[test]
    fn a_selection_cadmpeg_keeps_native_is_the_profile_of_a_one_profile_sketch() {
        let one = json!({"sketches": [{"id": "s", "profiles": [
            [{"entity": "e0", "reversed": false}, {"entity": "e1", "reversed": false}, {"entity": "e2", "reversed": false}],
        ]}]});
        let native = json!({"kind": "sketch_selection",
            "value": {"sketch": "s", "selections": ["native#1"]}});
        assert_eq!(
            select(&one, native.clone()).unwrap(),
            json!({"type": "all"})
        );
        assert_eq!(
            select(&model(), native).unwrap_err(),
            "a profile cadmpeg does not resolve, in a sketch of 2 profiles, is not mapped yet"
        );
    }

    #[test]
    fn a_native_selection_in_a_one_profile_sketch_divided_by_a_chain_is_refused() {
        // One line across the loop is written as construction (`crossing`); a chain of two,
        // each ending inside the loop, stays solid and divides it in SolidCraft.
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "line",
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}, "endpoint_refs": [], "construction": false})
        };
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let square = |chain: bool| {
            let mut entities: Vec<Value> = (0..4)
                .map(|i| line(&format!("e{i}"), corners[i], corners[(i + 1) % 4]))
                .collect();
            if chain {
                entities.push(line("e4", [4.0, 0.0], [5.0, 8.0]));
                entities.push(line("e5", [5.0, 8.0], [6.0, 10.0]));
            }
            json!({
                "sketches": [{"id": "s", "profiles": [
                    [{"entity": "e0", "reversed": false}, {"entity": "e1", "reversed": false}, {"entity": "e2", "reversed": false}, {"entity": "e3", "reversed": false}],
                ], "placement": {"kind": "resolved", "frame": {
                    "origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                    "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                    "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}}}],
                "sketch_entities": entities,
            })
        };
        let mut points = corners.to_vec();
        points.extend([[4.0, 0.0], [6.0, 10.0], [5.0, 8.0]]);
        let drawing = || {
            drawn(
                &points,
                &[
                    ("s1", "line", 0, 1, None),
                    ("s2", "line", 1, 2, None),
                    ("s3", "line", 2, 3, None),
                    ("s4", "line", 3, 0, None),
                    ("s5", "line", 4, 6, None),
                    ("s6", "line", 6, 5, None),
                ],
            )
        };
        let pick = |model: &Value| {
            let mut ctx = Context::testing(model);
            ctx.sketches.insert("s".to_owned(), drawing());
            let native = json!({"kind": "sketch_selection",
                "value": {"sketch": "s", "selections": ["native#1"]}});
            super::profile(Some(&native), &ctx).map(|(_, selection)| selection)
        };
        assert_eq!(pick(&square(false)).unwrap(), json!({"type": "all"}));
        assert_eq!(
            pick(&square(true)).unwrap_err(),
            "a profile cadmpeg does not resolve, in a sketch whose curves divide its one \
             profile into several regions, is not mapped yet"
        );
    }

    #[test]
    fn a_pick_that_needs_a_body_check_is_never_read_from_the_sketch_alone() {
        let one = json!({"sketches": [{"id": "s", "profiles": [
            [{"entity": "e0", "reversed": false}, {"entity": "e1", "reversed": false}, {"entity": "e2", "reversed": false}],
        ]}]});
        let pick = json!({"kind": "sketch_selection",
            "value": {"sketch": "s", "selections": ["unnamed"], "needs_body_check": true}});
        assert_eq!(select(&one, pick).unwrap_err(), super::UNSETTLED_PARTS);
    }

    #[test]
    fn unknown_or_missing_references_stop_the_history() {
        let model = model();
        assert!(select(&model, json!({"kind": "native", "value": "x"})).is_err());
        assert!(select(
            &model,
            json!({"kind": "sketch_entities",
            "value": {"sketch": "s", "entities": ["nope"]}})
        )
        .is_err());
        assert!(select(
            &model,
            json!({"kind": "sketch_profiles",
            "value": {"sketch": "s", "profiles": [7]}})
        )
        .is_err());
    }

    /// A mapped sketch from point positions and curves (id, kind, start, end, center).
    fn drawn(
        points: &[[f64; 2]],
        curves: &[(&str, &'static str, usize, usize, Option<usize>)],
    ) -> Mapped {
        let mut mapped = mapped();
        mapped.points = points
            .iter()
            .enumerate()
            .map(|(i, at)| (format!("p{i}"), *at))
            .collect();
        mapped.shapes = curves
            .iter()
            .enumerate()
            .map(|(index, (id, kind, start, end, center))| {
                (
                    format!("e{index}"),
                    Shape::Curve(Curve {
                        pieces: Vec::new(),
                        index,
                        id: (*id).to_owned(),
                        kind,
                        start: Some(*start),
                        end: Some(*end),
                        center: *center,
                    }),
                )
            })
            .collect();
        mapped
    }

    fn ring(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    // Each case is one SolidCraft opens; every other order of the same loop it refuses as a
    // damaged design ("invalid analytic offset topology or boundary reference").
    #[test]
    fn whole_boundaries_run_counter_clockwise_from_the_leftmost_point() {
        // A half disc right of its diameter: the arc runs up from (0, -10).
        let d = drawn(
            &[[0.0, 0.0], [0.0, -10.0], [0.0, 10.0]],
            &[("l1", "line", 1, 2, None), ("a1", "arc", 1, 2, Some(0))],
        );
        assert_eq!(canonical_loop(ring(&["l1", "a1"]), &d), ring(&["a1", "l1"]));
        assert_eq!(canonical_loop(ring(&["a1", "l1"]), &d), ring(&["a1", "l1"]));
        // Mirrored: the arc's own middle is the leftmost point.
        let mirrored = drawn(
            &[[0.0, 0.0], [0.0, -5.0], [0.0, 5.0]],
            &[("l1", "line", 1, 2, None), ("a1", "arc", 2, 1, Some(0))],
        );
        assert_eq!(
            canonical_loop(ring(&["l1", "a1"]), &mirrored),
            ring(&["a1", "l1"])
        );
        // A square, from any curve and in either direction, starts at its lower left corner.
        let square = drawn(
            &[[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]],
            &[
                ("s1", "line", 0, 1, None),
                ("s2", "line", 1, 2, None),
                ("s3", "line", 2, 3, None),
                ("s4", "line", 3, 0, None),
            ],
        );
        for order in [
            ["s3", "s4", "s1", "s2"],
            ["s4", "s3", "s2", "s1"],
            ["s2", "s1", "s4", "s3"],
        ] {
            assert_eq!(
                canonical_loop(ring(&order), &square),
                ring(&["s1", "s2", "s3", "s4"])
            );
        }
        // The leftmost vertex, not the lowest one, starts a triangle.
        let triangle = drawn(
            &[[0.0, 0.0], [10.0, -5.0], [5.0, 10.0]],
            &[
                ("e2", "line", 1, 2, None),
                ("e3", "line", 2, 0, None),
                ("e1", "line", 0, 1, None),
            ],
        );
        assert_eq!(
            canonical_loop(ring(&["e3", "e2", "e1"]), &triangle),
            ring(&["e1", "e2", "e3"])
        );
    }

    #[test]
    fn whole_boundaries_order_their_holes_the_same_way() {
        let mut points = vec![[0.0, 0.0], [0.0, -5.0], [0.0, 5.0]];
        points.extend([[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]]);
        let mut mapped = drawn(
            &points,
            &[
                ("l1", "line", 1, 2, None),
                ("a1", "arc", 1, 2, Some(0)),
                ("s1", "line", 3, 4, None),
                ("s2", "line", 4, 5, None),
                ("s3", "line", 5, 6, None),
                ("s4", "line", 6, 3, None),
            ],
        );
        assert_eq!(
            canonical_loop(ring(&["l1", "a1"]), &mapped),
            ring(&["a1", "l1"])
        );
        // Curves it cannot place, or a loop that does not close, keep their source order.
        mapped.points.clear();
        assert_eq!(
            canonical_loop(ring(&["l1", "a1"]), &mapped),
            ring(&["l1", "a1"])
        );
        let open = drawn(
            &points,
            &[("s1", "line", 3, 4, None), ("s3", "line", 5, 6, None)],
        );
        assert_eq!(
            canonical_loop(ring(&["s3", "s1"]), &open),
            ring(&["s3", "s1"])
        );
    }

    #[test]
    fn the_whole_loop_of_a_one_loop_sketch_is_every_profile() {
        let one_loop = json!({"sketches": [{"id": "s", "profiles": [
            [{"entity": "e0", "reversed": false}, {"entity": "e1", "reversed": false}, {"entity": "e2", "reversed": false}],
        ]}]});
        let whole = json!({"kind": "sketch_regions", "value": {"sketch": "s",
            "regions": [{"kind": "loops", "outer": 0, "holes": []}]}});
        assert_eq!(select(&one_loop, whole).unwrap(), json!({"type": "all"}));
        // With two loops in the sketch, the region names its boundary.
        let two = select(
            &model(),
            json!({"kind": "sketch_regions", "value": {"sketch": "s",
                "regions": [{"kind": "loops", "outer": 0, "holes": []}]}}),
        );
        assert_eq!(two.unwrap()["type"], "whole_boundaries");
    }

    #[test]
    fn whole_boundaries_break_a_leftmost_tie_by_point_index() {
        // Left corners at the same x: the top one has the lower point index.
        let rectangle = drawn(
            &[[7.5, -2.5], [7.5, -7.5], [12.5, -7.5], [12.5, -2.5]],
            &[
                ("l1", "line", 0, 1, None),
                ("l4", "line", 1, 2, None),
                ("l5", "line", 2, 3, None),
                ("l6", "line", 3, 0, None),
            ],
        );
        assert_eq!(
            canonical_loop(ring(&["l4", "l5", "l6", "l1"]), &rectangle),
            ring(&["l1", "l4", "l5", "l6"])
        );
    }

    /// Concentric circles c1 (radius 3) and c2 (radius 6) as the sketch of a shim.
    fn rings() -> (Value, Mapped) {
        let mut mapped = mapped();
        mapped.shapes.insert(
            "outer".to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index: 7,
                id: "c2".to_owned(),
                kind: "circle",
                start: None,
                end: None,
                center: Some(7),
            }),
        );
        let circle = |id: &str, radius: f64| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "circle",
                "center": {"u": 0.0, "v": 0.0}, "radius": radius}, "endpoint_refs": [], "construction": false})
        };
        let model = json!({
            "sketches": [{"id": "s", "profiles": [
                [{"entity": "outer", "reversed": false}], [{"entity": "circle", "reversed": false}],
            ]}],
            "sketch_entities": [circle("outer", 6.0), circle("circle", 3.0)],
        });
        (model, mapped)
    }

    fn letters(id: &str) -> Value {
        json!({"id": id, "sketch": "s", "construction": false, "geometry": {"kind": "text",
            "text": "Ab", "font_family": "Any", "height": 2.0,
            "placement": {"anchor": {"u": 1.0, "v": 1.0}, "rotation": 0.0}}})
    }

    #[test]
    fn a_sketch_of_only_text_is_taken_whole_and_text_with_other_curves_is_not() {
        let whole = json!({"kind": "sketch", "value": "s"});
        let only = json!({"sketches": [{"id": "s", "profiles": []}],
            "sketch_entities": [letters("t")]});
        assert_eq!(
            select(&only, whole.clone()).unwrap(),
            json!({"type": "all"})
        );
        let (mut mixed, mapped) = rings();
        mixed["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(letters("t"));
        let mut ctx = Context::testing(&mixed);
        ctx.sketches.insert("s".to_owned(), mapped);
        assert!(super::profile(Some(&whole), &ctx)
            .unwrap_err()
            .contains("together with other curves"));
        // A native pick could be the letters.
        let native = json!({"kind": "sketch_selection",
            "value": {"sketch": "s", "selections": ["native#1"]}});
        assert!(super::profile_beside_text(Some(&native), &ctx)
            .unwrap_err()
            .contains("could be the letters"));
    }

    #[test]
    fn a_region_picked_beside_text_uses_a_copy_of_the_sketch_without_it() {
        let (mut model, mapped) = rings();
        let pick = json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [1, 0]}});
        let own = |id: u64, links: bool| {
            let mut row = json!({"id": id, "type": "sketch", "name": "Label",
                "sketch": {"points": [], "curves": [{"id": "c1"}], "constraints": []}});
            if links {
                row["sketch"]["links"] = json!([{"id": "j1", "kind": "text"}]);
                row["sketch"]["counters"] = json!({"j": 1});
            }
            row
        };
        let feature = json!({"name": "Boss"});
        // Without a text the step keeps its sketch.
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), mapped.clone());
        let id = mapped.feature;
        let before = super::profile(Some(&pick), &ctx).unwrap();
        let none = super::without_text(
            &feature,
            Some(&pick),
            "s",
            None,
            &mut ctx,
            &[own(id, false)],
        );
        assert_eq!(none.unwrap(), None);
        assert!(ctx.extra.is_empty());

        model["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(letters("t"));
        let mut ctx = Context::testing(&model);
        ctx.next_id = id + 1;
        ctx.sketches.insert("s".to_owned(), mapped);
        assert!(super::profile(Some(&pick), &ctx)
            .unwrap_err()
            .contains("only an extrude"));
        // The same regions are picked as without the text.
        assert_eq!(
            super::profile_beside_text(Some(&pick), &ctx).unwrap(),
            before
        );
        let preceding = [own(id, true)];
        let copy = super::without_text(&feature, Some(&pick), "s", None, &mut ctx, &preceding)
            .unwrap()
            .unwrap();
        assert_ne!(copy, id);
        assert_eq!(ctx.extra.len(), 1);
        assert_eq!(ctx.extra[0]["id"], copy);
        assert_eq!(ctx.extra[0]["sketch"], own(id, false)["sketch"]);
        // The second side of a two-sided extrude shares it, and a copy made for another
        // reason loses the text too.
        let again = super::without_text(&feature, Some(&pick), "s", None, &mut ctx, &preceding);
        assert_eq!(again.unwrap(), Some(copy));
        assert_eq!(ctx.extra.len(), 1);
        ctx.extra.push(own(77, true));
        let kept = super::without_text(&feature, Some(&pick), "s", Some(77), &mut ctx, &preceding);
        assert_eq!(kept.unwrap(), Some(77));
        assert!(ctx.extra[1]["sketch"].get("links").is_none());
        // A whole-sketch pick is the letters themselves.
        let whole = json!({"kind": "sketch", "value": "s"});
        let kept = super::without_text(&feature, Some(&whole), "s", None, &mut ctx, &preceding);
        assert_eq!(kept.unwrap(), None);
    }

    #[test]
    fn drawn_letters_keep_their_holes_and_an_unproved_nesting_is_refused() {
        let (mut model, mapped) = rings();
        let whole = json!({"kind": "sketch", "value": "s"});
        let pick = |model: &Value| {
            let mut ctx = Context::testing(model);
            ctx.sketches.insert("s".to_owned(), mapped.clone());
            super::profile(Some(&whole), &ctx).map(|(_, selection)| selection)
        };
        model["sketches"][0]["letter_loops"] = json!(true);
        assert_eq!(
            pick(&model).unwrap(),
            json!({"type": "whole_boundaries", "profiles": [
                {"outer": ["c2"], "holes": [["c1"]]}
            ]})
        );
        // Two loops in one place have no nesting, and `all` would guess one.
        let first = model["sketch_entities"][0]["geometry"].clone();
        for entity in model["sketch_entities"].as_array_mut().unwrap() {
            entity["geometry"] = first.clone();
        }
        assert!(pick(&model).unwrap_err().contains("is not proved"));
    }

    #[test]
    fn concentric_loops_taken_together_are_a_ring() {
        let (model, mapped) = rings();
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert("s".to_owned(), mapped);
        let by_index =
            json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [1, 0]}});
        let whole = super::profile(Some(&by_index), &ctx).unwrap().1;
        assert_eq!(
            whole,
            json!({"type": "whole_boundaries", "profiles": [
                {"outer": ["c2"], "holes": [["c1"]]}
            ]})
        );
        // The whole sketch is the same two loops.
        let sketch = json!({"kind": "sketch", "value": "s"});
        assert_eq!(super::profile(Some(&sketch), &ctx).unwrap().1, whole);
        // The inner loop alone, or loops that do not nest, are not a ring.
        let inner = json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [1]}});
        assert_eq!(
            super::profile(Some(&inner), &ctx).unwrap().1,
            json!({"type": "curves", "loops": [["c1"]]})
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod through_next_bounds_tests {
    use super::*;
    fn arc() -> Value {
        json!({"kind":"arc","center":{"u":0.0,"v":0.0},"radius":2.0,"start_angle":0.0,"end_angle":std::f64::consts::PI})
    }
    fn spline() -> Value {
        json!({"kind":"nurbs","curve":{"degree":2,"periodic":false,"knots":[0,0,0,1,1,1],"poles":{"kind":"polynomial","points":[{"u":0,"v":0},{"u":1,"v":3},{"u":2,"v":0}]}}})
    }
    #[test]
    fn through_next_arc_extrema_include_the_bulge() {
        let points = curve_enclosure(&arc()).unwrap();
        assert!(
            points.contains(&[0.0, 2.0])
                || points.iter().any(|p| p[0].abs() < 1e-12 && p[1] == 2.0)
        );
        assert!(points.iter().all(|p| p[1] >= -1e-12));
        // A face boundary at v=1 crosses the bulge, although neither endpoint reaches it.
        assert!(points[0][1] < 1.0 && points[1][1] < 1.0);
        assert!(points.iter().any(|p| p[1] > 1.0));
    }
    #[test]
    fn through_next_ellipse_uses_rotated_extrema() {
        let g = json!({"kind":"ellipse","center":{"u":0,"v":0},"major_radius":4,"minor_radius":2,"major_angle":std::f64::consts::FRAC_PI_2});
        let points = curve_enclosure(&g).unwrap();
        assert!((points[1][0] - 2.0).abs() < 1e-12);
        assert!((points[1][1] - 4.0).abs() < 1e-12);
    }
    #[test]
    fn through_next_spline_uses_control_polygon() {
        assert_eq!(
            curve_enclosure(&spline()).unwrap(),
            vec![[0.0, 0.0], [1.0, 3.0], [2.0, 0.0]]
        );
    }
    #[test]
    fn through_next_rational_spline_requires_positive_weights() {
        let mut g = spline();
        g["curve"]["poles"] = json!({"kind":"rational","points":[{"point":{"u":0,"v":0},"weight":1},{"point":{"u":1,"v":3},"weight":0.5},{"point":{"u":2,"v":0},"weight":1}]});
        assert!(curve_enclosure(&g).is_some());
        for weight in [0.0, -1.0] {
            g["curve"]["poles"]["points"][1]["weight"] = json!(weight);
            assert!(curve_enclosure(&g).is_none());
        }
    }
    fn enclosure(geometries: Vec<Value>) -> Result<Vec<super::super::sketch::V3>, String> {
        let entities: Vec<_> = geometries
            .into_iter()
            .map(|g| json!({"sketch":"s","geometry":g}))
            .collect();
        let model = json!({"sketches":[{"id":"s","placement":{"kind":"resolved","frame":{"origin":{"x":0,"y":0,"z":0},"normal":{"x":0,"y":0,"z":1},"u_axis":{"x":1,"y":0,"z":0}}}}],"sketch_entities":entities});
        through_next_enclosure(
            Some(&json!({"kind":"sketch","value":"s"})),
            &Context::testing(&model),
        )
    }
    #[test]
    fn through_next_projected_curve_names_its_refusal() {
        assert!(enclosure(vec![json!({"kind":"projected"})])
            .unwrap_err()
            .contains("projected"));
    }
    #[test]
    fn only_a_sketch_of_texts_is_text_alone() {
        let letters = json!({"geometry":{"kind":"text"}});
        let line = json!({"geometry":{"kind":"line"}});
        assert!(super::only_text(&[&letters]));
        assert!(!super::only_text(&[&letters, &line]));
        assert!(!super::only_text(&[]));
    }
    #[test]
    fn through_next_text_names_its_refusal() {
        assert!(enclosure(vec![json!({"kind":"text"})])
            .unwrap_err()
            .contains("text"));
    }
    #[test]
    fn through_next_mixed_curves_enclose_all_extremes() {
        let points=enclosure(vec![arc(),spline(),json!({"kind":"ellipse","center":{"u":0,"v":0},"major_radius":4,"minor_radius":2,"major_angle":0})]).unwrap();
        assert!(points.iter().any(|p| p[0] == 4.0 && p[1] == 3.0));
    }
    #[test]
    fn through_next_existing_arc_keeps_original_enclosure() {
        let points = enclosure(vec![arc()]).unwrap();
        assert!(points.iter().any(|p| p[1] == -2.0));
    }
}
