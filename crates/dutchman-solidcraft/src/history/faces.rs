//! Body and face appearances of written geometry, as SolidCraft looks.
//!
//! SolidCraft finds a face look's face by its body and a point on the face. A replayed body is
//! built where the source's final body is, so a point inside the source face finds the same
//! face. Analytic picks handle planes and simple round faces; bounded trim charts
//! provide interior picks on other resolved surfaces, while respecting holes.

mod uv;

use dutchman_core::AppearanceLoss;
use serde_json::{json, Value};

use super::sketch::{dot, v3, V3};
use super::Context;

/// A single planar face, as a SolidCraft pick: a resolved face on an earlier named body, or a
/// face of `feature`'s own input topology rebuilt from its boundary. Native and generated
/// selections need their own topology resolver. A face at a slant to the sketch is accepted
/// when `slanted` (SolidCraft 0.44 extrudes from and to one); the returned flag says whether
/// the picked face is slanted. A face along the travel is always refused.
pub(super) fn pick(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
    normal: V3,
    slanted: bool,
) -> Result<(V3, bool), String> {
    planar_pick(ctx, feature, selection, normal, slanted).map(|(point, tilted, _)| (point, tilted))
}

/// [`pick`], with the unit normal of the picked face in model space. The normal is `None` when
/// the body's placement does not give one.
fn planar_pick(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
    normal: V3,
    slanted: bool,
) -> Result<(V3, bool, Option<V3>), String> {
    let selection = selection.ok_or("its face selection is missing")?;
    if selection.get("kind").and_then(Value::as_str) == Some("historical") {
        let (point, face_normal) = super::face_profile::planar_face(
            feature,
            selection.get("value").unwrap_or(&Value::Null),
            ctx,
        )?;
        let tilted = flat_face(face_normal, normal, slanted)?;
        return Ok((point, tilted, super::sketch::unit(face_normal)));
    }
    let ids = match selection.get("kind").and_then(Value::as_str) {
        Some("faces") => selection.get("value"),
        Some("resolved") => selection.pointer("/value/faces"),
        other => return Err(super::unsupported_selection("face", other)),
    }
    .and_then(Value::as_array)
    .ok_or("its face selection is malformed")?;
    if ids.len() != 1 {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    }
    let id = ids
        .first()
        .and_then(Value::as_str)
        .ok_or("its face is missing")?;
    let face = ctx.row("faces", id).ok_or("its selected face is missing")?;
    let surface = face
        .get("surface")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("surfaces", id))
        .ok_or("its face surface is missing")?;
    if surface
        .pointer("/geometry/value/kind")
        .and_then(Value::as_str)
        != Some("plane")
    {
        return Err(
            "a nonplanar extrude terminating or starting face is not supported yet".to_owned(),
        );
    }
    let face_normal = v3(surface.pointer("/geometry/value/normal"))
        .and_then(super::sketch::unit)
        .ok_or("its face normal is missing")?;
    let body = ctx
        .named_bodies
        .iter()
        .find_map(|(body, _)| {
            ctx.row("bodies", body).filter(|body| {
                faces(ctx, body)
                    .iter()
                    .any(|face| face.get("id").and_then(Value::as_str) == Some(id))
            })
        })
        .ok_or("its selected face is not on an earlier named body")?;
    // Preserve the polygon picker for straight boundaries. Circular trims need
    // evaluated boundary samples; their vertices alone do not define the interior.
    // Replay still compares the resulting body with the source checkpoint.
    let classified = face.pointer("/loops/kind").and_then(Value::as_str) == Some("classified");
    let outer = if classified {
        let inner = face
            .pointer("/loops/inner")
            .and_then(Value::as_array)
            .ok_or("its face inner loops are missing")?;
        if !inner.is_empty() {
            return Err("a terminating face with holes is not supported yet".to_owned());
        }
        face.pointer("/loops/outer").and_then(Value::as_str)
    } else {
        face.pointer("/loops/loops")
            .and_then(Value::as_array)
            .filter(|loops| loops.len() == 1)
            .ok_or("a terminating face with holes is not supported yet")?
            .first()
            .and_then(Value::as_str)
    }
    .ok_or("its face loop is missing")?;
    let lp = ctx.row("loops", outer).ok_or("its face loop is missing")?;
    let boundary = lp
        .pointer("/boundary/coedges")
        .and_then(Value::as_array)
        .ok_or("its face boundary is missing")?;
    let mut curved = false;
    for coedge in boundary {
        let edge = coedge
            .as_str()
            .and_then(|id| ctx.row("coedges", id))
            .and_then(|row| row.get("edge"))
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("edges", id))
            .ok_or("its face edge is missing")?;
        let curve = edge
            .pointer("/carrier/curve")
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("curves", id))
            .ok_or("its face curve is missing")?;
        match curve
            .pointer("/geometry/value/kind")
            .and_then(Value::as_str)
        {
            Some("line") => {}
            Some("circle") => curved = true,
            _ => {
                return Err(
                    "an extrude face boundary other than lines and circles is not supported yet"
                        .to_owned(),
                )
            }
        }
    }
    if curved || classified {
        if boundary.len() > 128 {
            return Err(
                "an extrude face with more than 128 boundary edges is not supported yet".to_owned(),
            );
        }
        if !crate::VersionGate::CircularFaceExtent.supported(ctx.target_version) {
            return Err(if curved {
                "a circular extrude face boundary needs SolidCraft 0.52 or newer as the target"
            } else {
                "a classified extrude face boundary needs SolidCraft 0.52 or newer as the target"
            }
            .to_owned());
        }
        let placed_face = placed_normal(body, face_normal)
            .ok_or("its selected face has no resolved placed normal")?;
        let tilted = flat_face(placed_face, normal, slanted)?;
        return surface
            .get("geometry")
            .and_then(|geometry| uv::point(ctx, face, geometry))
            .and_then(|point| placed(body, point))
            .map(|point| (point, tilted, Some(placed_face)))
            .ok_or_else(|| {
                if curved {
                    "its circular face boundary has no resolved planar interior point"
                } else {
                    "its classified face boundary has no resolved planar interior point"
                }
                .to_owned()
            });
    }
    let tilted = flat_face(face_normal, normal, slanted)?;
    point_on(ctx, face)
        .map(|point| (point, tilted, placed_normal(body, face_normal)))
        .ok_or_else(|| "its face has no resolved planar interior point".to_owned())
}

/// The surface an extrude ends at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum EndSurface {
    /// A flat face, with its unit normal in model space where the source gives one.
    Flat(Option<V3>),
    Curved,
}

/// To Object can terminate on analytic curved surfaces in SolidCraft 0.52.
/// Unlike a start, an end needs no single flat start height. Never substitute
/// the vertex-only appearance fallback for an unresolved curved trim. The returned surface
/// says what an offset from the face can be measured against.
pub(super) fn end_pick(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
    normal: V3,
    slanted: bool,
) -> Result<(V3, EndSurface), String> {
    let why = match planar_pick(ctx, feature, selection, normal, slanted) {
        Ok((point, _, face)) => return Ok((point, EndSurface::Flat(face))),
        Err(why) => why,
    };
    let selection = selection.ok_or_else(|| why.clone())?;
    let ids = match selection.get("kind").and_then(Value::as_str) {
        Some("faces") => selection.get("value"),
        Some("resolved") => selection.pointer("/value/faces"),
        _ => return Err(why),
    }
    .and_then(Value::as_array)
    .filter(|ids| ids.len() == 1)
    .ok_or_else(|| why.clone())?;
    let id = ids
        .first()
        .and_then(Value::as_str)
        .ok_or_else(|| why.clone())?;
    let face = ctx.row("faces", id).ok_or_else(|| why.clone())?;
    let geometry = face
        .get("surface")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("surfaces", id))
        .and_then(|s| s.get("geometry"))
        .ok_or_else(|| why.clone())?;
    match geometry.pointer("/value/kind").and_then(Value::as_str) {
        Some("plane") => return Err(why),
        Some("cylinder" | "cone" | "sphere" | "torus") => {}
        Some(kind) => {
            return Err(format!(
                "an extrude ending on a {kind} surface is not supported yet"
            ))
        }
        None => return Err(why),
    }
    if !crate::VersionGate::CurvedTerminalFace.supported(ctx.target_version) {
        return Err(
            "a curved extrude terminating face needs SolidCraft 0.52 or newer as the target"
                .to_owned(),
        );
    }
    // A shared face can occur on multiple placed bodies. A model-space point
    // must identify the selected instance, so do not choose the first owner.
    let mut owners = ctx.named_bodies.iter().filter_map(|(body, _)| {
        ctx.row("bodies", body).filter(|body| {
            faces(ctx, body)
                .iter()
                .any(|f| f.get("id").and_then(Value::as_str) == Some(id))
        })
    });
    let body = owners
        .next()
        .ok_or("its selected face is not on an earlier named body")?;
    if owners.next().is_some() {
        return Err("a curved terminating face shared by multiple earlier bodies is not supported yet; select a face on one body".to_owned());
    }
    uv::point(ctx, face, geometry)
        .and_then(|point| placed(body, point))
        .map(|point| (point, EndSurface::Curved))
        .ok_or_else(|| "its curved terminating face has no resolved interior trim point".to_owned())
}

/// A point inside the trim of the stored face `id`.
pub(super) fn interior_point(ctx: &Context, id: &str) -> Option<V3> {
    appearance_point(ctx, ctx.row("faces", id)?)
}

/// Whether `selection` names exactly one face whose surface the source states and is not a
/// plane. Only such an end may be replaced by the feature's stored result when refused.
pub(super) fn curved(ctx: &Context, feature: &Value, selection: Option<&Value>) -> bool {
    let Some(selection) = selection else {
        return false;
    };
    if selection.get("kind").and_then(Value::as_str) == Some("historical") {
        return historical_surface(ctx, feature, selection.get("value"))
            .is_some_and(|kind| kind != "plane");
    }
    let ids = match selection.get("kind").and_then(Value::as_str) {
        Some("faces") => selection.get("value"),
        Some("resolved") => selection.pointer("/value/faces"),
        _ => None,
    }
    .and_then(Value::as_array);
    let Some([id]) = ids.map(Vec::as_slice) else {
        return false;
    };
    id.as_str()
        .and_then(|id| ctx.row("faces", id))
        .and_then(|face| face.get("surface"))
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("surfaces", id))
        .and_then(|surface| surface.pointer("/geometry/value/kind"))
        .and_then(Value::as_str)
        .is_some_and(|kind| kind != "plane")
}

/// The surface kind (`plane`, `cylinder`, `cone`, `sphere`, `torus`, `nurbs`) the source states
/// for the one face a historical selection `value` names, from the carrier rows of `feature`'s
/// own input topology. `None` when the selection names other than one face, the state is not
/// uniquely this feature's input, or the face has no single stated carrier.
pub(super) fn historical_surface<'a>(
    ctx: &'a Context,
    feature: &Value,
    value: Option<&Value>,
) -> Option<&'a str> {
    historical_carrier(ctx, feature, value)?
        .pointer("/surface/kind")?
        .as_str()
}

/// The row that states the surface of the one face a historical selection `value` names.
pub(super) fn historical_carrier<'a>(
    ctx: &'a Context,
    feature: &Value,
    value: Option<&Value>,
) -> Option<&'a Value> {
    let value = value?;
    let [id] = value.get("faces")?.as_array()?.as_slice() else {
        return None;
    };
    id.as_str()?;
    let state_id = value.get("state")?.as_str()?;
    let states = ctx.arena("feature_input_topologies");
    if states.len() > 10_000 {
        return None;
    }
    let mut states = states
        .iter()
        .filter(|state| state.get("id").and_then(Value::as_str) == Some(state_id));
    let state = states.next()?;
    if states.next().is_some()
        || feature.get("id").is_none()
        || state.get("input_of") != feature.get("id")
    {
        return None;
    }
    let members = state
        .get("faces")?
        .as_array()
        .filter(|ids| ids.len() <= 10_000)?;
    if members.iter().filter(|member| *member == id).count() != 1 {
        return None;
    }
    let rows = dutchman_core::state_parts::list(ctx.model, state, "face_geometry")
        .filter(|rows| rows.len() <= 10_000)?;
    let mut rows = rows.into_iter().filter(|row| row.get("face") == Some(id));
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    Some(row)
}

/// A start needs only its explicitly stated input plane, even when its trim is split.
pub(super) fn start_plane(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
) -> Result<(V3, V3), String> {
    let selection = selection
        .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
        .ok_or("its start face plane is not given; not supported yet")?;
    let ids = selection
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .ok_or("its start face selection has no faces")?;
    if ids.is_empty() || ids.len() > 256 {
        return Err("its start face selection is empty or exceeds the face limit".into());
    }
    if ids.len() > 1 {
        let mut common = None;
        for id in ids {
            let mut single = selection.clone();
            let faces = single
                .get_mut("value")
                .and_then(|v| v.get_mut("faces"))
                .ok_or("its start face selection has no faces")?;
            *faces = json!([id]);
            let (origin, normal) = start_plane(ctx, feature, Some(&single))?;
            if let Some((first_origin, first_normal)) = common {
                let [x, y, z]: V3 = origin;
                let [a, b, c]: V3 = first_origin;
                if dot(normal, first_normal) < 1.0 - 1e-12
                    || dot([x - a, y - b, z - c], first_normal).abs() > 1e-9
                {
                    return Err(
                        "its start faces do not state the same plane with the same orientation"
                            .into(),
                    );
                }
            } else {
                common = Some((origin, normal));
            }
        }
        return common.ok_or_else(|| "its start face selection has no planes".into());
    }
    let row = historical_carrier(ctx, feature, selection.get("value"))
        .ok_or("its start face has no unique stored surface in its own input state")?;
    let surface = row
        .get("surface")
        .ok_or("its start face plane is not given")?;
    if surface.get("kind").and_then(Value::as_str) != Some("plane") {
        return Err("a nonplanar start face is not supported yet".to_owned());
    }
    let origin = v3(surface.get("origin")).ok_or("its start face plane origin is not given")?;
    let normal = v3(surface.get("normal"))
        .and_then(super::sketch::unit)
        .ok_or("its start face plane normal is not given")?;
    Ok((
        origin,
        if row.get("reversed").and_then(Value::as_bool) == Some(true) {
            normal.map(|c| -c)
        } else {
            normal
        },
    ))
}

/// The plane, as a point and a normal in model space, of the one target of an end that runs on
/// to its whole surface. Only the stated surface is read, never the face's trim.
pub(super) fn target_plane(
    ctx: &Context,
    feature: &Value,
    selection: Option<&Value>,
) -> Result<(V3, V3), String> {
    let curved = |kind: &str| {
        format!(
            "an extrude extended to a curved ({kind}) surface is not supported yet: SolidCraft \
             has no end that runs past a curved face's bounds"
        )
    };
    let ids =
        match selection
            .and_then(|s| s.get("kind"))
            .and_then(Value::as_str)
        {
            Some("historical") => {
                let value = selection.and_then(|s| s.get("value"));
                if let Some(kind) =
                    historical_surface(ctx, feature, value).filter(|kind| *kind != "plane")
                {
                    return Err(curved(kind));
                }
                return start_plane(ctx, feature, selection).map_err(|_| {
                    "its extended target face has no one stated plane in its own input topology; \
                 this is not supported yet"
                        .to_owned()
                });
            }
            Some("faces") => selection.and_then(|s| s.get("value")),
            Some("resolved") => selection.and_then(|s| s.pointer("/value/faces")),
            _ => return Err(
                "its extended target is not a resolved face; a datum plane or an unread pick is \
                 not supported yet"
                    .to_owned(),
            ),
        };
    let Some([id]) = ids.and_then(Value::as_array).map(Vec::as_slice) else {
        return Err("an extended target without exactly one face is not supported yet".to_owned());
    };
    let id = id.as_str().ok_or("its face is missing")?;
    let geometry = ctx
        .row("faces", id)
        .and_then(|face| face.get("surface"))
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("surfaces", id))
        .and_then(|surface| surface.pointer("/geometry/value"))
        .ok_or("its face surface is missing")?;
    match geometry.get("kind").and_then(Value::as_str) {
        Some("plane") => {}
        Some(kind) => return Err(curved(kind)),
        None => return Err("its face surface is missing".to_owned()),
    }
    let mut owners = ctx.named_bodies.iter().filter_map(|(body, _)| {
        ctx.row("bodies", body).filter(|body| {
            faces(ctx, body)
                .iter()
                .any(|f| f.get("id").and_then(Value::as_str) == Some(id))
        })
    });
    let body = owners
        .next()
        .ok_or("its selected face is not on an earlier named body")?;
    if owners.next().is_some() {
        return Err(
            "an extended target face shared by multiple earlier bodies is not supported yet"
                .to_owned(),
        );
    }
    let origin = v3(geometry.get("origin"))
        .and_then(|origin| placed(body, origin))
        .ok_or("its face plane origin is missing")?;
    let normal = v3(geometry.get("normal"))
        .and_then(|normal| placed_normal(body, normal))
        .ok_or("its face plane normal is missing")?;
    Ok((origin, normal))
}

/// A body's trim chart is local, while feature picks and sketch normals are in
/// model space. Transform two tangent directions to handle affine placements too.
fn placed_normal(body: &Value, normal: V3) -> Option<V3> {
    use super::sketch::{cross, unit};
    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))?;
    let u = unit(cross(helper, normal))?;
    let v = cross(normal, u);
    let origin = placed(body, [0.0; 3])?;
    let direction = |p| {
        let [x, y, z] = placed(body, p)?;
        let [ox, oy, oz] = origin;
        Some([x - ox, y - oy, z - oz])
    };
    unit(cross(direction(u)?, direction(v)?))
}

/// Parallel input planes on the same earlier body, for a circular start whose
/// decoded reference disagrees with the source result. These are candidates,
/// never a replacement selection without a unique complete replay comparison.
pub(super) fn circular_start_candidates(feature: &Value, ctx: &Context) -> Option<Vec<Value>> {
    if !crate::VersionGate::CircularFaceExtent.supported(ctx.target_version) {
        return None;
    }
    let definition = super::operation(feature);
    if super::operation_kind(feature) != Some("extrude")
        || definition.get("op").and_then(Value::as_str) != Some("new_body")
        || definition.pointer("/start/kind").and_then(Value::as_str) != Some("from_face")
        || definition.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
        || definition
            .pointer("/extent/side/termination/kind")
            .and_then(Value::as_str)
            != Some("blind")
    {
        return None;
    }
    let selection = definition.pointer("/start/face")?;
    let ids = match selection.get("kind").and_then(Value::as_str)? {
        "faces" => selection.get("value"),
        "resolved" => selection.pointer("/value/faces"),
        _ => return None,
    }?
    .as_array()?;
    let [id] = ids.as_slice() else { return None };
    let id = id.as_str()?;
    let face = ctx.row("faces", id)?;
    let surface = ctx.row("surfaces", face.get("surface")?.as_str()?)?;
    if surface
        .pointer("/geometry/value/kind")
        .and_then(Value::as_str)
        != Some("plane")
    {
        return None;
    }
    let normal = v3(surface.pointer("/geometry/value/normal")).and_then(super::sketch::unit)?;
    let outer = face
        .pointer("/loops/outer")
        .and_then(Value::as_str)
        .or_else(|| face.pointer("/loops/loops")?.as_array()?.first()?.as_str())?;
    let circular = ctx
        .row("loops", outer)?
        .pointer("/boundary/coedges")?
        .as_array()?
        .iter()
        .take(128)
        .any(|id| {
            (|| {
                let edge = ctx.row("coedges", id.as_str()?)?.get("edge")?.as_str()?;
                let curve = ctx
                    .row("edges", edge)?
                    .pointer("/carrier/curve")?
                    .as_str()?;
                ctx.row("curves", curve)?
                    .pointer("/geometry/value/kind")?
                    .as_str()
            })() == Some("circle")
        });
    if !circular {
        return None;
    }
    let body = ctx.named_bodies.iter().find_map(|(body, _)| {
        ctx.row("bodies", body).filter(|body| {
            faces(ctx, body)
                .iter()
                .any(|face| face.get("id").and_then(Value::as_str) == Some(id))
        })
    })?;
    let mut candidates = vec![feature.clone()];
    for face in faces(ctx, body) {
        let Some(other) = face
            .get("id")
            .and_then(Value::as_str)
            .filter(|other| *other != id)
        else {
            continue;
        };
        let Some(surface) = face
            .get("surface")
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("surfaces", id))
        else {
            continue;
        };
        if surface
            .pointer("/geometry/value/kind")
            .and_then(Value::as_str)
            != Some("plane")
        {
            continue;
        }
        let Some(other_normal) =
            v3(surface.pointer("/geometry/value/normal")).and_then(super::sketch::unit)
        else {
            continue;
        };
        if dot(normal, other_normal).abs() < 1.0 - 1e-8 {
            continue;
        }
        let mut candidate = feature.clone();
        let path = if feature.pointer("/definition/kind").and_then(Value::as_str)
            == Some("post_process")
        {
            "/definition/value/operation/value/start/face"
        } else {
            "/definition/value/value/start/face"
        };
        let target = candidate.pointer_mut(path)?;
        *target = json!({"kind":"faces", "value":[other]});
        candidates.push(candidate);
        // A ninth entry marks an incomplete set. The recorded reference may
        // still pass, but an inference must never use the truncated candidates.
        if candidates.len() > super::infer::EXTENT_PLANES {
            break;
        }
    }
    Some(candidates)
}

/// How close to the sketch normal (as a cosine) a face's normal must be for the face to count as
/// parallel to the sketch.
pub(super) const PARALLEL_FACE: f64 = 1.0 - 1e-9;

/// Whether a flat face is at a slant to the sketch, refusing what the target cannot reach.
fn flat_face(face_normal: V3, normal: V3, slanted: bool) -> Result<bool, String> {
    let along = dot(face_normal, normal).abs();
    if along >= PARALLEL_FACE {
        return Ok(false);
    }
    if !slanted {
        return Err(
            "an extrude face not parallel to its sketch needs SolidCraft 0.44 or newer as the target"
                .to_owned(),
        );
    }
    // A face nearly along the travel is never crossed by the sweep at one place.
    if along < 1e-6 {
        return Err(
            "an extrude face not parallel to its sketch runs along the travel; it is not supported yet"
                .to_owned(),
        );
    }
    Ok(true)
}

/// The writer stores looks on shared component geometry, with no occurrence override.
fn scoped_appearance_reason(binding: &Value) -> Option<&'static str> {
    let target = binding.get("target")?;
    if target.get("state").is_some_and(|value| !value.is_null()) {
        Some("appearance bindings for an evaluation state are not supported yet")
    } else if target.get("path").is_some_and(|value| !value.is_null()) {
        Some("appearance bindings for one placed instance are not supported yet")
    } else {
        None
    }
}

/// Preserve only a complete, representable opaque PBR response. Source shader
/// property names other than these neutral names have no established equivalence.
fn pbr(properties: Option<&Value>) -> Option<Value> {
    let get = |key: &str, min: f64, max: f64| {
        properties?
            .get(key)?
            .as_f64()
            .filter(|v| v.is_finite() && (min..=max).contains(v))
    };
    Some(json!({
        "metallic": get("metallic", 0.0, 1.0)?,
        "roughness": get("roughness", 0.045, 1.0)?,
        "dielectric_ior": get("dielectric_ior", 1.0, 3.0)?,
    }))
}

fn asset_look(appearance: &Value) -> Option<Value> {
    let mut look = super::extrude::look(appearance.get("base_color")?)?;
    let name = appearance
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| {
            !name.is_empty() && name.chars().count() <= 128 && !name.chars().any(char::is_control)
        });
    if let (Some(name), Some(fields)) = (name, look.as_object_mut()) {
        fields.insert("name".to_owned(), json!(name));
    }
    // Parts-package properties are a Dutchman-defined pair, not native shader values.
    // Keep that format's existing IOR and SolidCraft roughness floor, then use the
    // same response mapping as decoded appearances. The package reader supplies
    // defaults for an omitted member of the pair; an unpainted surface has no pair.
    let package_properties = appearance
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| id.starts_with("dutchman:parts:appearance#"))
        .and_then(|_| {
            let properties = appearance.get("properties")?;
            let metallic = properties.get("metallic")?.as_f64()?;
            let roughness = properties.get("roughness")?.as_f64()?;
            if !(0.0..=1.0).contains(&metallic) || !(0.0..=1.0).contains(&roughness) {
                return None;
            }
            Some(json!({
                "metallic": metallic,
                "roughness": roughness.max(0.045),
                "dielectric_ior": 1.5,
            }))
        });
    let properties = package_properties
        .as_ref()
        .or_else(|| appearance.get("properties"));
    let response = (look.get("opacity").and_then(Value::as_f64) == Some(1.0))
        .then(|| pbr(properties))
        .flatten();
    if let (Some(response), Some(fields)) = (response, look.as_object_mut()) {
        fields.insert("pbr".to_owned(), response);
    }
    Some(look)
}

/// Describe each source field we cannot carry, even when its base color survives.
fn dropped_fields(appearance: &Value, look: &Value) -> Vec<String> {
    let mut fields = Vec::new();
    if let Some(properties) = appearance.get("properties").and_then(Value::as_object) {
        for key in properties.keys() {
            if !(look.get("pbr").is_some()
                && matches!(key.as_str(), "metallic" | "roughness" | "dielectric_ior"))
            {
                fields.push(format!("property {key}"));
            }
        }
    }
    for key in [
        "asset_guid",
        "library_id",
        "visual_guid",
        "physical_token",
        "schema",
        "category",
        "native_ref",
    ] {
        if appearance.get(key).is_some_and(|v| !v.is_null()) {
            fields.push(key.to_owned());
        }
    }
    if appearance
        .get("textures")
        .and_then(Value::as_array)
        .is_some_and(|v| !v.is_empty())
    {
        fields.push("textures".to_owned());
    }
    if appearance
        .get("name")
        .is_some_and(|name| name != &Value::Null && Some(name) != look.get("name"))
    {
        fields.push("name".to_owned());
    }
    fields
}

/// Body and face bindings override inline colors. Uniform, fully painted bodies need only
/// one body look; mixed bodies retain point-selected face looks in definition coordinates.
pub(crate) fn looks(ctx: &mut Context, report: &mut dutchman_core::Report) -> Vec<Value> {
    use std::collections::{BTreeMap, BTreeSet};

    prove_unnamed_bodies_unwritable(ctx);

    let mut bound: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for binding in ctx.arena("appearance_bindings") {
        if let Some(reason) = scoped_appearance_reason(binding) {
            report.push_appearance(
                AppearanceLoss::Other,
                format!(
                    "Appearance binding {} is left out: {reason}",
                    binding
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("unnamed")
                ),
            );
            continue;
        }
        if let Some(id) = binding
            .pointer("/target/entity/value")
            .and_then(Value::as_str)
        {
            bound.entry(id).or_default().push(binding);
        }
    }
    let wire_edges: BTreeSet<&str> = ctx
        .arena("shells")
        .iter()
        .filter_map(|shell| shell.get("members").and_then(Value::as_array))
        .flatten()
        .filter(|member| member.get("kind").and_then(Value::as_str) == Some("wire_edge"))
        .filter_map(|member| member.get("id").and_then(Value::as_str))
        .collect();
    let mut applied = BTreeSet::new();
    let mut named = BTreeSet::new();
    let resolve = |row: &Value| -> Option<Value> {
        let id = row.get("id")?.as_str()?;
        if let Some(bindings) = bound.get(id) {
            let first = bindings.first()?.get("appearance")?.as_str()?;
            if bindings
                .iter()
                .any(|b| b.get("appearance").and_then(Value::as_str) != Some(first))
            {
                return None;
            }
            let appearance = ctx.row("appearances", first)?;
            asset_look(appearance)
        } else {
            row.get("color").and_then(super::extrude::look)
        }
    };
    let mut body_looks = BTreeMap::new();
    let mut out = Vec::new();
    for (body_id, name) in &ctx.named_bodies {
        let Some(body) = ctx.row("bodies", body_id) else {
            continue;
        };
        named.insert(body_id.as_str());
        let body_look = resolve(body);
        if let Some(look) = &body_look {
            body_looks.insert(name.clone(), look.clone());
            applied.insert(body_id.as_str());
        }
        let faces = if let Some(region) = ctx.imported_regions.get(name) {
            ctx.row("regions", region)
                .map_or_else(Vec::new, |region| region_faces(ctx, region))
        } else {
            faces(ctx, body)
        };
        let painted: Vec<_> = faces.iter().map(|face| resolve(face)).collect();
        named.extend(
            faces
                .iter()
                .filter_map(|face| face.get("id").and_then(Value::as_str)),
        );
        let uniform = painted.first().and_then(Option::as_ref).filter(|first| {
            !bound.contains_key(body_id.as_str())
                && painted.iter().all(|look| look.as_ref() == Some(*first))
        });
        if let Some(look) = uniform {
            body_looks.insert(name.clone(), look.clone());
            for face in &faces {
                if let Some(id) = face.get("id").and_then(Value::as_str) {
                    applied.insert(id);
                }
            }
            continue;
        }
        for (face, look) in faces.iter().zip(painted) {
            let Some(look) = look else { continue };
            let written = if Some(&look) == body_look.as_ref() {
                true
            } else if let Some(point) = appearance_point(ctx, face).and_then(|p| placed(body, p)) {
                out.push(json!({"body": name, "point": point, "look": look}));
                true
            } else {
                if face
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !bound.contains_key(id))
                {
                    report.push_appearance(
                        AppearanceLoss::FacePickMissed,
                        format!(
                            "Face {} has no resolved interior point; its color is left out",
                            face.get("id").unwrap_or(&Value::Null)
                        ),
                    );
                }
                false
            };
            if written {
                if let Some(id) = face.get("id").and_then(Value::as_str) {
                    applied.insert(id);
                }
            }
        }
    }
    for binding in ctx.arena("appearance_bindings") {
        if scoped_appearance_reason(binding).is_some() {
            continue;
        }
        let target = binding
            .pointer("/target/entity/value")
            .and_then(Value::as_str);
        if !target.is_some_and(|id| applied.contains(id)) {
            let kind = binding
                .pointer("/target/entity/kind")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let appearance = binding
                .get("appearance")
                .and_then(Value::as_str)
                .and_then(|id| ctx.row("appearances", id));
            let owner = target.and_then(|id| {
                if kind == "body" {
                    return Some(id);
                }
                let shell = ctx.row("faces", id)?.get("shell")?.as_str()?;
                let region = ctx.row("shells", shell)?.get("region")?.as_str()?;
                ctx.row("regions", region)?.get("body")?.as_str()
            });
            let wire = owner
                .and_then(|id| ctx.row("bodies", id))
                .is_some_and(|body| body.get("kind").and_then(Value::as_str) == Some("wire"))
                || (kind == "edge" && target.is_some_and(|id| wire_edges.contains(id)));
            let (cause, reason) = if wire {
                (
                    AppearanceLoss::Wire,
                    "its target is a wire body or saved free edge",
                )
            } else if !matches!(kind, "body" | "face") {
                (
                    AppearanceLoss::Other,
                    "its target kind is not supported yet",
                )
            } else if target
                .and_then(|id| ctx.row(if kind == "body" { "bodies" } else { "faces" }, id))
                .is_none()
            {
                (
                    AppearanceLoss::TargetAbsent,
                    "its target is absent from the decoded model",
                )
            } else if appearance.is_none() {
                (AppearanceLoss::Other, "its appearance does not exist")
            } else if appearance
                .and_then(|a| a.get("base_color"))
                .and_then(super::extrude::look)
                .is_none()
            {
                (
                    AppearanceLoss::Other,
                    "its appearance has no resolved base color",
                )
            } else if target.and_then(|id| bound.get(id)).is_some_and(|bindings| {
                bindings
                    .iter()
                    .any(|b| b.get("appearance") != binding.get("appearance"))
            }) {
                (
                    AppearanceLoss::Other,
                    "its target has conflicting appearance bindings",
                )
            } else if owner.is_some_and(|id| ctx.unwritten_bodies.contains(id)) {
                (
                    AppearanceLoss::UnwritableBody,
                    "its body has no geometry the STEP writer can write",
                )
            } else if !target.is_some_and(|id| named.contains(id)) {
                (AppearanceLoss::Other, "its target has no written body name")
            } else {
                (
                    AppearanceLoss::FacePickMissed,
                    "its face has no resolved interior point",
                )
            };
            report.push_appearance(
                cause,
                format!(
                    "Appearance binding {} to {kind} {} is left out: {reason}",
                    binding
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("unnamed"),
                    target.unwrap_or("unnamed")
                ),
            );
        }
    }
    let mut reported = BTreeSet::new();
    for binding in ctx.arena("appearance_bindings") {
        let target = binding
            .pointer("/target/entity/value")
            .and_then(Value::as_str);
        if !target.is_some_and(|id| applied.contains(id))
            || scoped_appearance_reason(binding).is_some()
        {
            continue;
        }
        let Some(id) = binding.get("appearance").and_then(Value::as_str) else {
            continue;
        };
        if !reported.insert(id) {
            continue;
        }
        let Some(appearance) = ctx.row("appearances", id) else {
            continue;
        };
        let Some(look) = asset_look(appearance) else {
            continue;
        };
        let fields = dropped_fields(appearance, &look);
        if !fields.is_empty() {
            report.push_appearance(AppearanceLoss::Other, format!(
                "Appearance {id} keeps its resolved look; these source fields are not supported yet: {}",
                fields.join(", ")
            ));
        }
    }
    ctx.looks.extend(body_looks);
    out
}

/// Prefer the actual trim chart: vertices alone cannot distinguish a long
/// cylindrical arc from its complement, or exclude a hole in a planar face.
fn appearance_point(ctx: &Context, face: &Value) -> Option<V3> {
    let geometry = ctx
        .row("surfaces", face.get("surface")?.as_str()?)?
        .get("geometry")?;
    uv::point(ctx, face, geometry).or_else(|| point_on(ctx, face))
}

/// `p`, given in a body's own frame, moved by the body's row-major 3x4 transform; unchanged
/// when the body has none. `None` when an entry is not a number or the result is not finite.
/// Rows past the third and columns past the fourth are not read, and a missing row leaves its
/// coordinate at zero, so a caller that cannot trust the shape checks it first.
pub(super) fn placed(body: &Value, p: V3) -> Option<V3> {
    let Some(rows) = body.get("transform").and_then(Value::as_array) else {
        return Some(p);
    };
    let mut out = [0.0; 3];
    for (value, row) in out.iter_mut().zip(rows) {
        let row = row.as_array()?;
        *value = row.get(3)?.as_f64()?;
        for (coefficient, coordinate) in row.iter().take(3).zip(p) {
            *value += coefficient.as_f64()? * coordinate;
        }
    }
    out.iter().all(|v| v.is_finite()).then_some(out)
}

// Import naming may only see surviving bodies (for example, a stored feature
// imported before its unwritable sibling). Absence of a name is not itself a
// proof of omission: use the same bounded restatement proof as import_names.
fn prove_unnamed_bodies_unwritable(ctx: &mut Context) {
    if ctx.arena("appearance_bindings").is_empty() {
        return;
    }
    let Some(source) = ctx.source else { return };
    let named: std::collections::BTreeSet<&str> =
        ctx.named_bodies.iter().map(|(id, _)| id.as_str()).collect();
    let candidates: Vec<String> = ctx
        .arena("bodies")
        .iter()
        .filter(|body| {
            matches!(
                body.get("kind").and_then(Value::as_str),
                Some("solid" | "sheet")
            )
        })
        .filter_map(|body| body.get("id").and_then(Value::as_str))
        .filter(|id| !ctx.unwritten_bodies.contains(*id) && !named.contains(*id))
        .take(33)
        .map(str::to_owned)
        .collect();
    if candidates.len() > 32 {
        return;
    }
    for body in candidates {
        let Ok(part) = dutchman_core::with_bodies(source, &[body.as_str()], source.name.clone())
        else {
            continue;
        };
        let omitted = match crate::step::restate(&part, &mut dutchman_core::Report::default()) {
            Ok(step) => shape_count(&step) == 0,
            Err(dutchman_core::Error::NoGeometry(_)) => true,
            Err(_) => false,
        };
        if omitted {
            ctx.unwritten_bodies.insert(body);
        }
    }
}

/// STEP emits one surface/solid shape per region, in arena order. Only name that
/// sequence when its shape count agrees, so an omitted region cannot shift a look.
pub(super) fn import_names(ctx: &mut Context, ids: &[&str], step: Option<&str>) -> Vec<String> {
    let mut named = Vec::new();
    let mut taken: std::collections::BTreeSet<_> = ctx
        .named_bodies
        .iter()
        .map(|(_, name)| name.clone())
        .collect();
    let mut regions = std::collections::BTreeMap::new();
    let mut defaults = false;
    for region in ctx.arena("regions") {
        let Some(body_id) = region
            .get("body")
            .and_then(Value::as_str)
            .filter(|id| ids.contains(id))
        else {
            continue;
        };
        // STEP emits no shape for a region without shells (including an empty
        // exterior/void region). It must not consume a name in the import order.
        if region
            .get("shells")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            continue;
        }
        let Some(body) = ctx.row("bodies", body_id) else {
            continue;
        };
        match body.get("kind").and_then(Value::as_str) {
            // Saved free edges are carried beside solids in STEP, but do not
            // produce SolidCraft solid/surface bodies or consume their names.
            Some("wire") => {
                defaults = true;
                continue;
            }
            Some("solid" | "sheet") => {}
            _ => return Vec::new(),
        }
        let base = body.get("name").and_then(Value::as_str).unwrap_or("Body");
        let mut name = base.to_owned();
        let mut n = 2;
        while !taken.insert(name.clone()) {
            name = format!("{base} ({n})");
            n += 1;
        }
        if let Some(region_id) = region.get("id").and_then(Value::as_str) {
            regions.insert(name.clone(), region_id.to_owned());
        }
        named.push((body_id.to_owned(), name));
    }
    if let Some(step) = step {
        let shapes = shape_count(step);
        if shapes != named.len() {
            defaults = true;
            // A sibling can have topology that STEP cannot write at all. Prove
            // each body's shape count using the same guarded restatement before
            // omitting its name; never shift colors by guessing which vanished.
            let Some(source) = ctx.source else {
                return Vec::new();
            };
            let bodies: std::collections::BTreeSet<_> =
                named.iter().map(|(id, _)| id.as_str()).collect();
            if bodies.len() > 32 {
                return Vec::new();
            }
            let mut omitted = std::collections::BTreeSet::new();
            for body in bodies {
                // Shell members hold free edges and vertices. Faces name their
                // shell through Face.shell, so an empty members list alone does
                // not mean that a solid shell is empty.
                let empty_shells = ctx
                    .arena("regions")
                    .iter()
                    .filter(|region| region.get("body").and_then(Value::as_str) == Some(body))
                    .flat_map(|region| {
                        region
                            .get("shells")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                    })
                    .map(|shell| shell.as_str().and_then(|id| ctx.row("shells", id)))
                    .collect::<Vec<_>>();
                if !empty_shells.is_empty()
                    && empty_shells.iter().all(|shell| {
                        shell.is_some_and(|shell| {
                            shell
                                .get("members")
                                .and_then(Value::as_array)
                                .is_some_and(Vec::is_empty)
                                && !ctx.arena("faces").iter().any(|face| {
                                    face.get("shell").and_then(Value::as_str)
                                        == shell.get("id").and_then(Value::as_str)
                                })
                        })
                    })
                {
                    omitted.insert(body.to_owned());
                    continue;
                }
                let Ok(part) = dutchman_core::with_bodies(source, &[body], source.name.clone())
                else {
                    return Vec::new();
                };
                let count = match crate::step::restate(&part, &mut dutchman_core::Report::default())
                {
                    Ok(text) => shape_count(&text),
                    Err(dutchman_core::Error::NoGeometry(_)) => 0,
                    Err(_) => return Vec::new(),
                };
                if count == 0 {
                    omitted.insert(body.to_owned());
                } else if count != named.iter().filter(|(id, _)| id == body).count() {
                    return Vec::new();
                }
            }
            named.retain(|(body, _)| !omitted.contains(body));
            if shapes != named.len() {
                return Vec::new();
            }
            let retained: std::collections::BTreeSet<_> =
                named.iter().map(|(_, name)| name.as_str()).collect();
            regions.retain(|name, _| retained.contains(name.as_str()));
            ctx.unwritten_bodies.extend(omitted);
        }
    }
    if defaults {
        // These imports previously had no explicit CADIR names. Keep the STEP
        // product names SolidCraft already gave their surviving shapes, while
        // still recording the correspondence needed by body and face looks.
        let Some(base) = step.and_then(crate::step::import_name) else {
            return Vec::new();
        };
        let mut old_regions = std::mem::take(&mut regions);
        let mut taken: std::collections::BTreeSet<_> = ctx
            .named_bodies
            .iter()
            .map(|(_, name)| name.clone())
            .collect();
        for (_, name) in &mut named {
            let mut new = base.clone();
            let mut n = 2;
            while !taken.insert(new.clone()) {
                new = format!("{base} ({n})");
                n += 1;
            }
            if let Some(region) = old_regions.remove(name) {
                regions.insert(new.clone(), region);
            }
            *name = new.clone();
            ctx.default_bodies.insert(new, base.clone());
        }
    }
    let names = named.iter().map(|(_, name)| name.clone()).collect();
    ctx.imported_regions.extend(regions);
    ctx.named_bodies.extend(named);
    names
}

pub(crate) fn shape_count(step: &str) -> usize {
    step.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(id, definition)| {
            id.trim()
                .strip_prefix('#')
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                && [
                    "MANIFOLD_SOLID_BREP(",
                    "BREP_WITH_VOIDS(",
                    "SHELL_BASED_SURFACE_MODEL(",
                ]
                .iter()
                .any(|kind| definition.trim_start().starts_with(kind))
        })
        .count()
}

/// The faces of `body`.
fn faces<'a>(ctx: &Context<'a>, body: &Value) -> Vec<&'a Value> {
    let Some(body) = body.get("id").and_then(Value::as_str) else {
        return Vec::new();
    };
    ctx.children("regions", "body", body)
        .iter()
        .flat_map(|region| region_faces(ctx, region))
        .collect()
}

/// The faces of one imported region, without fabricating a body membership list.
fn region_faces<'a>(ctx: &Context<'a>, region: &Value) -> Vec<&'a Value> {
    region
        .get("shells")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .flat_map(|shell| ctx.children("faces", "shell", shell).iter().copied())
        .collect()
}

/// A point inside a planar face, from its outer loop.
fn point_on(ctx: &Context, face: &Value) -> Option<V3> {
    let surface = ctx.row("surfaces", face.get("surface")?.as_str()?)?;
    let geometry = surface.pointer("/geometry/value")?;
    if matches!(geometry.get("kind")?.as_str()?, "cylinder" | "cone") {
        return cylinder_point(ctx, face, geometry);
    }
    if geometry.get("kind")?.as_str()? != "plane" {
        return None;
    }
    let normal = v3(geometry.get("normal"))?;
    let u = v3(geometry.get("u_axis"))?;
    let v = [
        normal[1] * u[2] - normal[2] * u[1],
        normal[2] * u[0] - normal[0] * u[2],
        normal[0] * u[1] - normal[1] * u[0],
    ];
    let outer = face
        .pointer("/loops/loops")?
        .as_array()?
        .first()?
        .as_str()?;
    let lp = ctx.row("loops", outer)?;
    let mut corners: Vec<V3> = Vec::new();
    for coedge in lp.pointer("/boundary/coedges")?.as_array()? {
        let coedge = ctx.row("coedges", coedge.as_str()?)?;
        let edge = ctx.row("edges", coedge.get("edge")?.as_str()?)?;
        let reversed = coedge.get("sense").and_then(Value::as_str) == Some("reversed");
        let vertex = edge
            .get("ends")?
            .get(if reversed { "end" } else { "start" })?
            .as_str()?;
        let point = ctx.row(
            "points",
            ctx.row("vertices", vertex)?.get("point")?.as_str()?,
        )?;
        corners.push(v3(point.get("position"))?);
    }
    if corners.len() < 3 {
        return None;
    }
    let flat: Vec<[f64; 2]> = corners.iter().map(|p| [dot(*p, u), dot(*p, v)]).collect();
    let n = flat.len();
    (0..n)
        .find_map(|i| {
            let a = *corners.get((i + n - 1) % n)?;
            let b = *corners.get(i)?;
            let c = *corners.get((i + 1) % n)?;
            let centre = [
                (a[0] + b[0] + c[0]) / 3.0,
                (a[1] + b[1] + c[1]) / 3.0,
                (a[2] + b[2] + c[2]) / 3.0,
            ];
            let degenerate = {
                let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let cross = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                dot(cross, cross) < 1e-18
            };
            (!degenerate && inside(&flat, [dot(centre, u), dot(centre, v)])).then_some(centre)
        })
        .filter(|p| p.iter().all(|c| c.is_finite()))
}

/// A point on a cylindrical face, from where its boundary meets the cylinder: at the middle of
/// its height, and at the angle opposite the seam of a face that goes all the way round, or the
/// middle of the shorter way between its two sides. Faces whose corners leave that unclear
/// (a hole in the cylinder, sides half a turn apart, corners all round) give none.
fn cylinder_point(ctx: &Context, face: &Value, geometry: &Value) -> Option<V3> {
    let origin = v3(geometry.get("origin"))?;
    let axis = super::sketch::unit(v3(geometry.get("axis"))?)?;
    let reference = v3(geometry.get("ref_direction"))?;
    let cone = geometry.get("kind").and_then(Value::as_str) == Some("cone");
    let radius = geometry.get("radius")?.as_f64().filter(|r| *r >= 0.0)?;
    let growth = if cone {
        geometry.get("half_angle")?.as_f64()?.tan()
    } else {
        0.0
    };
    let ratio = if cone {
        geometry.get("ratio")?.as_f64()?
    } else {
        1.0
    };
    if !growth.is_finite() || !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let side = super::sketch::unit(super::sketch::cross(axis, reference))?;
    let reference = super::sketch::unit(super::sketch::cross(side, axis))?;
    let loops = face.pointer("/loops/loops")?.as_array()?;
    if loops.is_empty() || loops.len() > 2 {
        return None;
    }
    let mut heights = Vec::new();
    let mut angles: Vec<f64> = Vec::new();
    for lp in loops {
        let lp = ctx.row("loops", lp.as_str()?)?;
        for coedge in lp.pointer("/boundary/coedges")?.as_array()? {
            let coedge = ctx.row("coedges", coedge.as_str()?)?;
            let edge = ctx.row("edges", coedge.get("edge")?.as_str()?)?;
            let vertex = edge.pointer("/ends/start")?.as_str()?;
            let point = ctx.row(
                "points",
                ctx.row("vertices", vertex)?.get("point")?.as_str()?,
            )?;
            let p = v3(point.get("position"))?;
            let d = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
            let height = dot(d, axis);
            let radial = [
                d[0] - height * axis[0],
                d[1] - height * axis[1],
                d[2] - height * axis[2],
            ];
            heights.push(height);
            if dot(radial, radial) > 1e-16 {
                angles.push((dot(radial, side) / ratio).atan2(dot(radial, reference)));
            }
        }
    }
    let low = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let high = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !(high - low).is_finite() || high - low <= 1e-6 {
        return None;
    }
    let tau = std::f64::consts::TAU;
    angles.iter_mut().for_each(|a| *a = a.rem_euclid(tau));
    angles.sort_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    // The empty stretches between neighboring corner angles, going round.
    let n = angles.len();
    let mut widest = (0.0, 0.0);
    for i in 0..n {
        let from = *angles.get(i)?;
        let to = *angles.get((i + 1) % n)?;
        let gap = if n == 1 {
            tau
        } else {
            (to - from).rem_euclid(tau)
        };
        if gap > widest.0 {
            widest = (gap, from);
        }
    }
    let (gap, from) = widest;
    let middle = if n == 1 {
        from + std::f64::consts::PI
    } else if gap > std::f64::consts::PI + 1e-6 {
        // The face is the shorter way round, opposite the widest empty stretch.
        from + gap + (tau - gap) / 2.0
    } else {
        return None;
    };
    let mid_height = (low + high) / 2.0;
    let radius = radius + mid_height * growth;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let p = [0, 1, 2].map(|i| {
        origin.get(i).copied().unwrap_or(0.0)
            + mid_height * axis.get(i).copied().unwrap_or(0.0)
            + radius
                * (middle.cos() * reference.get(i).copied().unwrap_or(0.0)
                    + ratio * middle.sin() * side.get(i).copied().unwrap_or(0.0))
    });
    p.iter().all(|c| c.is_finite()).then_some(p)
}

/// Whether `p` lies inside the polygon `poly` (even-odd rule).
fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn historical_curved_surface_requires_unique_members_and_carriers() {
        let feature = json!({"id": "feature"});
        let selection = json!({"state": "input", "faces": ["face"]});
        let mut model = json!({"feature_input_topologies": [{
            "id": "input", "input_of": "feature", "faces": ["face"],
            "face_geometry": [{"face": "face", "surface": {"kind": "torus"}}]
        }]});
        assert_eq!(
            historical_surface(&Context::testing(&model), &feature, Some(&selection)),
            Some("torus")
        );

        // Duplicate members cannot pass the design arena reader. Exercise the
        // lookup's defensive check directly, without serializing an arena.
        model["feature_input_topologies"][0]["faces"] = json!(["face", "face"]);
        assert_eq!(
            historical_surface(&Context::testing(&model), &feature, Some(&selection)),
            None
        );

        model["feature_input_topologies"][0]["faces"] = json!(["face"]);
        let carrier = model["feature_input_topologies"][0]["face_geometry"][0].clone();
        model["feature_input_topologies"][0]["face_geometry"] = json!([carrier, carrier]);
        assert_eq!(
            historical_surface(&Context::testing(&model), &feature, Some(&selection)),
            None
        );
    }

    #[test]
    fn appearance_response_is_exact_and_opaque() {
        let mut asset = json!({
            "name": "Source finish",
            "base_color": {"r": 0.2, "g": 0.4, "b": 0.6, "a": 1.0},
            "properties": {"metallic": 0.7, "roughness": 0.25, "dielectric_ior": 1.7}
        });
        let look = asset_look(&asset).unwrap();
        assert_eq!(look["name"], "Source finish");
        assert_eq!(look["pbr"], asset["properties"]);
        assert!(dropped_fields(&asset, &look).is_empty());
        asset["base_color"]["a"] = json!(0.4);
        let look = asset_look(&asset).unwrap();
        assert_eq!(look["opacity"], 0.4);
        assert!(look.get("pbr").is_none());
        assert_eq!(dropped_fields(&asset, &look).len(), 3);
    }

    #[test]
    fn package_response_keeps_its_defaults_without_defaulting_native_appearances() {
        let mut asset = json!({
            "id": "dutchman:parts:appearance#synthetic",
            "base_color": {"r": 0.2, "g": 0.4, "b": 0.6, "a": 1.0},
            "properties": {"metallic": 0.7, "roughness": 0.0}
        });
        let look = asset_look(&asset).unwrap();
        assert_eq!(
            look["pbr"],
            json!({
                "metallic": 0.7, "roughness": 0.045, "dielectric_ior": 1.5
            })
        );
        assert!(dropped_fields(&asset, &look).is_empty());
        asset["id"] = json!("native:appearance#synthetic");
        assert!(asset_look(&asset).unwrap().get("pbr").is_none());
        asset["id"] = json!("dutchman:parts:appearance#plain");
        asset["properties"] = json!({});
        assert!(asset_look(&asset).unwrap().get("pbr").is_none());
    }

    #[test]
    fn appearance_response_never_invents_or_clamps_properties() {
        assert!(pbr(Some(&json!({"metallic": 0.5, "roughness": 0.2}))).is_none());
        for response in [
            json!({"metallic": 0.5, "roughness": 0.0, "dielectric_ior": 1.5}),
            json!({"metallic": 2.0, "roughness": 0.5, "dielectric_ior": 1.5}),
            json!({"metallic": 0.5, "roughness": 0.5, "dielectric_ior": 3.1}),
        ] {
            assert!(pbr(Some(&response)).is_none());
        }
        let asset = json!({
            "base_color": {"r": 1, "g": 0, "b": 0, "a": 1},
            "library_id": "source-library", "physical_token": "source-material",
            "properties": {"generic_glossiness": 0.7}
        });
        assert_eq!(
            dropped_fields(&asset, &asset_look(&asset).unwrap()),
            vec![
                "property generic_glossiness",
                "library_id",
                "physical_token"
            ]
        );
    }

    fn binding_looks(
        scope: Option<(&str, Value)>,
    ) -> (BTreeMap<String, Value>, dutchman_core::Report) {
        let mut target = json!({"entity": {"kind": "body", "value": "body"}});
        if let Some((key, value)) = scope {
            target[key] = value;
        }
        let wire = json!({
            "bodies": [{"id": "body", "kind": "solid"}],
            "appearances": [{"id": "red", "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}}],
            "appearance_bindings": [{"id": "paint", "target": target, "appearance": "red"}]
        });
        let mut ctx = Context::testing(&wire);
        ctx.named_bodies.push(("body".into(), "Block".into()));
        let mut report = dutchman_core::Report::default();
        assert!(looks(&mut ctx, &mut report).is_empty());
        (ctx.looks, report)
    }

    #[test]
    fn definition_appearance_uses_the_entity_inside_its_target() {
        let (looks, report) = binding_looks(None);
        assert_eq!(looks["Block"]["color"], json!([255, 0, 0]));
        assert!(report.losses().is_empty());
    }

    #[test]
    fn occurrence_appearance_is_not_written_as_a_shared_body_look() {
        let (looks, report) = binding_looks(Some((
            "path",
            json!([
                {"occurrence": {"kind": "occurrence", "value": "test:model:occurrence#one"}}
            ]),
        )));
        assert!(looks.is_empty());
        assert_eq!(report.losses().len(), 1);
        assert!(report.losses()[0]
            .detail
            .ends_with("appearance bindings for one placed instance are not supported yet"));
    }

    #[test]
    fn state_appearance_is_not_written_as_a_current_body_look() {
        let (looks, report) = binding_looks(Some((
            "state",
            json!({
                "of": {"kind": "tool", "value": "test:design:feature#earlier"}
            }),
        )));
        assert!(looks.is_empty());
        assert_eq!(report.losses().len(), 1);
        assert!(report.losses()[0]
            .detail
            .ends_with("appearance bindings for an evaluation state are not supported yet"));
    }

    /// A model whose feature `f` has an input topology holding one rectangular face
    /// `x0..x1` by `y0..y1` on the plane `z`, given only by its sampled boundary.
    fn input_face(corners: [[f64; 3]; 4]) -> Value {
        let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
        let rows: Vec<Value> = (0..4)
            .map(|k| {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                let mid = [
                    (a[0] + b[0]) / 2.0,
                    (a[1] + b[1]) / 2.0,
                    (a[2] + b[2]) / 2.0,
                ];
                let tangent = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                json!({"edge": format!("e{k}"), "start": p(a), "end": p(b),
                    "interior": p(mid), "tangent": p(tangent), "faces": ["face"]})
            })
            .collect();
        json!({"feature_input_topologies": [
            {"id": "st", "input_of": "f", "faces": ["face"], "edge_geometry": rows, "bodies": [], "edges": [], "vertices": []}]})
    }

    fn historical() -> Value {
        json!({"kind": "historical", "value": {"state": "st", "faces": ["face"], "native": "n"}})
    }

    #[test]
    fn an_extrude_starts_from_a_face_of_its_own_input_topology() {
        let z = -30.0;
        let model = input_face([
            [10.0, -14.0, z],
            [14.0, -14.0, z],
            [14.0, 14.0, z],
            [10.0, 14.0, z],
        ]);
        let ctx = Context::testing(&model);
        let feature = json!({"id": "f"});
        let (point, slanted) =
            pick(&ctx, &feature, Some(&historical()), [0.0, 0.0, 1.0], false).unwrap();
        assert!(!slanted);
        assert!((point[2] - z).abs() < 1e-9, "{point:?}");
        assert!(
            point[0] > 10.0 && point[0] < 14.0 && point[1].abs() < 14.0,
            "{point:?}"
        );

        let wall = input_face([
            [-14.0, -14.0, -30.0],
            [-14.0, 14.0, -30.0],
            [-14.0, 14.0, 2.0],
            [-14.0, -14.0, 2.0],
        ]);
        let ctx = Context::testing(&wall);
        assert_eq!(
            pick(&ctx, &feature, Some(&historical()), [0.0, 0.0, 1.0], false).unwrap_err(),
            "an extrude face not parallel to its sketch needs SolidCraft 0.44 or newer as the target"
        );
        let other = json!({"id": "g"});
        assert!(pick(&ctx, &other, Some(&historical()), [0.0, 0.0, 1.0], false).is_err());
    }

    #[test]
    fn points_inside_a_concave_outline() {
        // An L shape: its corner-triangle at (2, 2) is a notch; others lie inside.
        let l = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 4.0],
            [0.0, 4.0],
        ];
        assert!(inside(&l, [1.0, 1.0]));
        assert!(!inside(&l, [3.0, 3.0]));
    }

    /// A cylinder face (radius 5 about z, from z 0 to 10) whose loops start at `corners`; each
    /// loop is the next `per_loop` corners.
    fn cylinder_face(corners: &[[f64; 3]], per_loop: usize) -> (Value, Value) {
        let mut points = Vec::new();
        let mut vertices = Vec::new();
        let mut edges = Vec::new();
        let mut coedges = Vec::new();
        for (k, corner) in corners.iter().enumerate() {
            let next = k / per_loop * per_loop + (k + 1) % per_loop;
            points.push(json!({"id": format!("p{k}"),
                "position": {"x": corner[0], "y": corner[1], "z": corner[2]}}));
            vertices.push(json!({"id": format!("v{k}"), "point": format!("p{k}")}));
            edges.push(json!({"id": format!("e{k}"), "ends": {"start": format!("v{k}"), "end": format!("v{next}")}}));
            coedges.push(json!({"id": format!("c{k}"), "edge": format!("e{k}")}));
        }
        let loops: Vec<Value> = corners
            .chunks(per_loop)
            .enumerate()
            .map(|(l, chunk)| {
                let ids: Vec<String> = (0..chunk.len())
                    .map(|k| format!("c{}", l * per_loop + k))
                    .collect();
                json!({"id": format!("l{l}"), "boundary": {"coedges": ids}})
            })
            .collect();
        let ids: Vec<String> = (0..loops.len()).map(|l| format!("l{l}")).collect();
        let model = json!({
            "surfaces": [{"id": "s", "geometry": {"kind":"solved", "value": {"kind": "cylinder",
                "origin": {"x": 0.0, "y": 0.0, "z": 0.0}, "axis": {"x": 0.0, "y": 0.0, "z": 1.0},
                "ref_direction": {"x": 1.0, "y": 0.0, "z": 0.0}, "radius": 5.0}}}],
            "faces": [{"id": "f", "surface": "s", "loops": {"loops": ids}}],
            "loops": loops, "coedges": coedges, "edges": edges,
            "vertices": vertices, "points": points,
        });
        let face = model["faces"][0].clone();
        (model, face)
    }

    #[test]
    fn curved_end_picks_require_one_earlier_body_owner() {
        let (mut model, _) = cylinder_face(&[[5.0, 0.0, 0.0], [5.0, 0.0, 10.0]], 1);
        model["faces"][0]["shell"] = json!("shared");
        model["bodies"] = json!([{"id":"a"}, {"id":"b"}]);
        model["regions"] = json!([
            {"id":"ra","body":"a","shells":["shared"]},
            {"id":"rb","body":"b","shells":["shared"]}
        ]);
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_52_0;
        ctx.named_bodies = vec![("a".into(), "A".into()), ("b".into(), "B".into())];
        let selection = json!({"kind":"faces","value":["f"]});
        let reason =
            end_pick(&ctx, &json!({}), Some(&selection), [0.0, 0.0, 1.0], true).unwrap_err();
        assert!(
            reason.contains("shared by multiple earlier bodies"),
            "{reason}"
        );
        ctx.named_bodies.clear();
        let reason =
            end_pick(&ctx, &json!({}), Some(&selection), [0.0, 0.0, 1.0], true).unwrap_err();
        assert!(reason.contains("not on an earlier named body"), "{reason}");
    }

    #[test]
    fn a_full_cylinder_gets_a_point_opposite_its_seam() {
        let (model, face) = cylinder_face(&[[5.0, 0.0, 0.0], [5.0, 0.0, 10.0]], 1);
        let ctx = Context::testing(&model);
        let p = point_on(&ctx, &face).unwrap();
        assert!((p[0] + 5.0).abs() < 1e-9 && p[1].abs() < 1e-9 && (p[2] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_conical_appearance_uses_the_radius_at_the_picked_height() {
        let (mut model, face) = cylinder_face(&[[5.0, 0.0, 0.0], [10.0, 0.0, 10.0]], 1);
        model["surfaces"][0]["geometry"]["value"]["kind"] = json!("cone");
        model["surfaces"][0]["geometry"]["value"]["half_angle"] = json!(0.5_f64.atan());
        model["surfaces"][0]["geometry"]["value"]["ratio"] = json!(1.0);
        let ctx = Context::testing(&model);
        let p = point_on(&ctx, &face).unwrap();
        assert!((p[0] + 7.5).abs() < 1e-9 && p[1].abs() < 1e-9 && (p[2] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_quarter_cylinder_gets_a_point_in_the_middle_of_its_arc() {
        let corners = [
            [5.0, 0.0, 0.0],
            [0.0, 5.0, 0.0],
            [0.0, 5.0, 10.0],
            [5.0, 0.0, 10.0],
        ];
        let (model, face) = cylinder_face(&corners, 4);
        let ctx = Context::testing(&model);
        let p = point_on(&ctx, &face).unwrap();
        let half = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
        assert!((p[0] - half).abs() < 1e-9 && (p[1] - half).abs() < 1e-9);
        assert!((p[2] - 5.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod flat_face_tests {
    use super::flat_face;

    #[test]
    fn slanted_faces_need_the_gate_and_faces_along_the_travel_are_refused() {
        let up = [0.0, 0.0, 1.0];
        let slant = [0.0, 0.6, 0.8];
        assert_eq!(flat_face(up, up, false), Ok(false));
        assert_eq!(flat_face([0.0, 0.0, -1.0], up, false), Ok(false));
        assert!(flat_face(slant, up, false).is_err_and(|why| why.contains("SolidCraft 0.44")));
        assert_eq!(flat_face(slant, up, true), Ok(true));
        assert!(
            flat_face([1.0, 0.0, 0.0], up, true).is_err_and(|why| why.contains("along the travel"))
        );
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn wire_regions_do_not_consume_or_discard_solid_names() {
        let model = json!({
            "bodies": [{"id": "wire", "name": "Body", "kind": "wire"},
                       {"id": "a", "name": "Body", "kind": "solid"},
                       {"id": "b", "name": "Body", "kind": "sheet"}],
            "regions": [{"id": "rw", "body": "wire", "shells": ["sw"]},
                        {"id": "ra", "body": "a", "shells": ["sa"]},
                        {"id": "rw2", "body": "wire", "shells": ["sw2"]},
                        {"id": "rb", "body": "b", "shells": ["sb"]}]
        });
        let mut ctx = Context::testing(&model);
        let step = "#1=MANIFOLD_SOLID_BREP('',#2);\n#3=SHELL_BASED_SURFACE_MODEL('',(#4));\n#5=PRODUCT('Block','Block','',());";
        assert_eq!(
            import_names(&mut ctx, &["wire", "a", "b"], Some(step)),
            ["Block", "Block (2)"]
        );
        assert_eq!(
            ctx.named_bodies,
            [
                ("a".into(), "Block".into()),
                ("b".into(), "Block (2)".into())
            ]
        );
    }

    #[test]
    fn source_body_names_win_over_the_design_default_and_stay_unique() {
        for (second, expected) in [("Bracket", "Bracket"), ("Panel", "Panel (2)")] {
            let geometry = json!({
                "bodies": [{"id": "a", "name": "Panel", "kind": "solid"},
                           {"id": "b", "name": second, "kind": "solid"}],
                "regions": [{"id": "ra", "body": "a", "shells": ["sa"]},
                            {"id": "rb", "body": "b", "shells": ["sb"]}]
            });
            let mut ctx = Context::testing(&geometry);
            let step = "#1=PRODUCT('Workshop','Workshop','',());\n\
                        #2=MANIFOLD_SOLID_BREP('a',#3);\n\
                        #4=MANIFOLD_SOLID_BREP('b',#5);";
            assert_eq!(
                import_names(&mut ctx, &["a", "b"], Some(step)),
                ["Panel", expected]
            );
            assert!(ctx.default_bodies.is_empty());
        }
    }

    #[test]
    fn import_names_validate_before_committing_and_skip_empty_regions() {
        let model = json!({
            "bodies": [{"id": "a", "name": "Body", "kind": "solid"},
                       {"id": "b", "name": "Body", "kind": "solid"}],
            "regions": [{"id": "empty", "body": "a", "shells": []},
                        {"id": "ra", "body": "a", "shells": ["sa"]},
                        {"id": "rb", "body": "b", "shells": ["sb"]}]
        });
        let mut ctx = Context::testing(&model);
        let one = "#1=MANIFOLD_SOLID_BREP('a',#2);";
        assert!(import_names(&mut ctx, &["a", "b"], Some(one)).is_empty());
        assert!(ctx.named_bodies.is_empty());
        assert!(ctx.imported_regions.is_empty());
        let two = format!("{one}\n#3=MANIFOLD_SOLID_BREP('b',#4);");
        assert_eq!(
            import_names(&mut ctx, &["a", "b"], Some(&two)),
            ["Body", "Body (2)"]
        );
        assert_eq!(
            ctx.imported_regions.get("Body").map(String::as_str),
            Some("ra")
        );
        assert_eq!(
            ctx.imported_regions.get("Body (2)").map(String::as_str),
            Some("rb")
        );
    }
}
