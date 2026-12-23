//! Faces moved along their normal, as SolidCraft's offset-face feature.
//!
//! CADIR gives the faces as faces of the feature's own input topology, known by the geometry of
//! the edges around them ([`super::face_profile`]). SolidCraft picks a face by a point on it, on
//! the body as it rebuilds it before the feature, so each face is written as a point inside it.
//! Its offset is a distance along the outward normal, which is the motion CADIR calls an offset.
//! For current targets, the unique earlier named body in this part scopes the pick so an
//! overlapping local face in another part cannot capture it. Ambiguous ownership is refused.
//! SolidCraft 0.52 adds translation and rotation of one proven planar or whole cylindrical face.
//! Several whole cylinders that move apart from each other are translated one step each.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

use super::sketch::{number, unit, v3};
use super::{face_profile, name, Context};

const TRANSLATE_REFUSAL: &str = "translating faces along a direction is not supported yet; only a move along the face normal is";
const ROTATE_REFUSAL: &str = "rotating faces is not supported yet";
const UNNAMED: &str =
    "its faces' owner body is not one body an earlier feature named; this is not supported yet";

/// The body whose faces move.
#[derive(Debug, PartialEq, Eq)]
enum Owner {
    /// The input state holds no other body.
    Only,
    /// One body of several, by its written name.
    Named(String),
    /// One body of several that no earlier step names.
    Unnamed,
}

pub(super) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    written: &[Value],
) -> Result<Value, String> {
    // A target that cannot move faces this way has one reason for all of them. A target that
    // can says what stops these faces.
    let supported = crate::VersionGate::TransformFace.supported(ctx.target_version);
    let refusal = match definition.pointer("/motion/kind").and_then(Value::as_str) {
        _ if supported => None,
        Some("translate") => Some(TRANSLATE_REFUSAL),
        Some("rotate") => Some(ROTATE_REFUSAL),
        _ => None,
    };
    map_motion(feature, definition, ctx, written)
        .map_err(|reason| refusal.map_or(reason, str::to_owned))
}

fn map_motion(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    written: &[Value],
) -> Result<Value, String> {
    let motion = definition
        .get("motion")
        .ok_or("the motion of its faces is not given")?;
    let kind = motion.get("kind").and_then(Value::as_str);
    let affine = matches!(kind, Some("translate" | "rotate"))
        && crate::VersionGate::TransformFace.supported(ctx.target_version);
    let distance = match motion.get("kind").and_then(Value::as_str) {
        Some("offset") => {
            number(motion.get("distance")).ok_or("the distance its faces move is not resolved")?
        }
        Some("translate" | "rotate") if affine => 0.0,
        Some("translate") => return Err(TRANSLATE_REFUSAL.to_owned()),
        Some("rotate") => return Err(ROTATE_REFUSAL.to_owned()),
        _ => return Err("the motion of its faces is not resolved".to_owned()),
    };
    let selection = definition.get("faces").ok_or("its faces are not given")?;
    let carried = selection.get("kind").and_then(Value::as_str) == Some("carrier_face");
    let owner = if ctx.target_version >= crate::SolidCraftVersion::V0_45_0 {
        owner_body(feature, selection, written, ctx)?
    } else {
        Owner::Only
    };
    let points = match selection.get("kind").and_then(Value::as_str) {
        Some("carrier_face") => {
            // Its points and body are those of the faces found on the rebuilt body.
            face_profile::carried::queue(
                selection,
                ctx,
                if affine {
                    face_profile::carried::Fill::Face
                } else {
                    face_profile::carried::Fill::Faces { body: true }
                },
            )?;
            Vec::new()
        }
        Some("historical") if affine => {
            let value = selection.get("value").unwrap_or(&Value::Null);
            face_profile::transform_points(feature, value, ctx)?
        }
        Some("historical") => face_profile::offset_points(
            feature,
            selection.get("value").unwrap_or(&Value::Null),
            ctx,
        )?,
        found @ Some("native" | "unresolved") => {
            return Err(super::unsupported_selection("face", found))
        }
        Some("historical_partial") => {
            return Err("some of its faces are not resolved in its input topology".to_owned())
        }
        _ => return Err("moved faces must come from the feature's own input topology".to_owned()),
    };
    // A part's local coordinates can overlap another part evaluated earlier. Scope
    // the pick to its live historical body, never to a body inferred from the point
    // or the feature's final output. Older targets retain their existing encoding.
    let body = if ctx.target_version >= crate::SolidCraftVersion::V0_45_0 {
        match owner {
            Owner::Named(name) => Some(name),
            Owner::Only if carried => None,
            // One body owns the faces, but no earlier step names it: it is the rebuilt body that
            // has exactly these faces.
            Owner::Unnamed => {
                face_profile::carried::queue_owner(
                    feature,
                    selection.get("value").unwrap_or(&Value::Null),
                    UNNAMED,
                    ctx,
                )?;
                None
            }
            Owner::Only => {
                // Import and historical source IDs can name the same live written body.
                // Keep those aliases for identity resolution, but count each body once.
                let live: BTreeSet<_> = ctx
                    .named_bodies
                    .iter()
                    .map(|(_, name)| name)
                    .chain(ctx.generated_bodies.iter().map(|(_, name)| name))
                    .collect();
                let mut live = live.into_iter();
                match (live.next(), live.next()) {
            (Some(name), None) => Some(name.clone()),
            _ => return Err("its offset face target is not a unique earlier named body; selecting among several input bodies is not supported yet".to_owned()),
        }
            }
        }
    } else {
        None
    };
    if affine {
        let points = if !points.is_empty() {
            points
        } else if carried {
            vec![[0.0; 3]]
        } else {
            return Err("its faces are not given".into());
        };
        // SolidCraft's Transform Face takes one face, so several are moved one at a time.
        let several = points.len() > 1;
        if several && kind != Some("translate") {
            return Err("rotating several faces is not supported yet".into());
        }
        if several && body.is_none() {
            return Err(
                "moving several faces of a body no earlier step names is not supported yet".into(),
            );
        }
        let mut fields = Map::new();
        fields.insert("translate".into(), json!(["0 mm", "0 mm", "0 mm"]));
        fields.insert("rotate_axis".into(), json!([0.0, 0.0, 1.0]));
        fields.insert("origin".into(), json!([0.0, 0.0, 0.0]));
        fields.insert("angle".into(), json!("0 rad"));
        if kind == Some("translate") {
            let direction = v3(motion.get("direction"))
                .and_then(unit)
                .ok_or("the direction its faces move is not resolved")?;
            let distance = number(motion.get("distance"))
                .ok_or("the distance its faces move is not resolved")?;
            let translate = direction.map(|v| v * distance);
            if translate.iter().any(|v| !v.is_finite()) {
                return Err("its face translation exceeds finite coordinates".into());
            }
            if several {
                let value = selection.get("value").unwrap_or(&Value::Null);
                face_profile::moves_apart(feature, value, ctx, translate)?;
            }
            fields.insert(
                "translate".into(),
                json!(translate.map(|v| format!("{v} mm"))),
            );
        } else {
            let axis = v3(motion.get("axis_dir"))
                .and_then(unit)
                .ok_or("its rotation axis is not resolved")?;
            let origin =
                v3(motion.get("axis_origin")).ok_or("its rotation pivot is not resolved")?;
            let angle = number(motion.get("angle")).ok_or("its rotation angle is not resolved")?;
            fields.insert("rotate_axis".into(), json!(axis));
            fields.insert("origin".into(), json!(origin));
            fields.insert("angle".into(), json!(format!("{angle} rad")));
        }
        if !carried {
            let value = selection.get("value").unwrap_or(&Value::Null);
            let what = if kind == Some("rotate") {
                "its face rotation is not proven"
            } else {
                "its face translation is not proven"
            };
            if several {
                for face in value
                    .get("faces")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let one = json!({"state": value.get("state"), "faces": [face]});
                    face_profile::transform_proof(feature, &one, ctx, what)?;
                    // Every face is proven on the body before the first of the steps.
                    if let Some(pending) = ctx.blends.last_mut() {
                        pending.extra = Some(0);
                    }
                }
            } else {
                face_profile::transform_proof(feature, value, ctx, what)?;
            }
        }
        let mut steps = Vec::new();
        for point in points {
            let mut step = fields.clone();
            let id = ctx.id();
            step.insert("id".into(), json!(id));
            step.insert("type".into(), json!("transform_face"));
            step.insert(
                "name".into(),
                json!(name(feature)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("MoveFace{id}"))),
            );
            step.insert("suppressed".into(), json!(false));
            step.insert("face".into(), json!(point));
            step.insert("body".into(), json!(body));
            steps.push(Value::Object(step));
        }
        let last = steps.pop().ok_or("its faces are not given")?;
        ctx.extra.extend(steps);
        return Ok(last);
    }
    let id = ctx.id();
    let mut out = Map::new();
    out.insert("type".to_owned(), json!("offset_face"));
    out.insert("suppressed".to_owned(), json!(false));
    out.insert("faces".to_owned(), json!(points));
    if let Some(body) = body {
        out.insert("body".to_owned(), json!(body));
    }
    out.insert("distance".to_owned(), json!(format!("{distance} mm")));
    out.insert("id".to_owned(), json!(id));
    out.insert(
        "name".to_owned(),
        json!(name(feature)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("MoveFace{id}"))),
    );
    Ok(Value::Object(out))
}

/// The body that owns every selected face, when the input state holds several bodies. The
/// state's `face_owners` bind each face to one body; faces of two bodies and an unowned face
/// refuse. A body that no earlier step names, and that is not the only one left without a name,
/// is found by its faces on the replay.
fn owner_body(
    feature: &Value,
    selection: &Value,
    written: &[Value],
    ctx: &Context,
) -> Result<Owner, String> {
    let Some(state) = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .and_then(|state| ctx.row("feature_input_topologies", state))
    else {
        return Ok(Owner::Only);
    };
    let state = ctx.whole(state);
    let state: &Value = &state;
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if held.len() < 2 {
        return Ok(Owner::Only);
    }
    let faces = selection
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .filter(|faces| !faces.is_empty())
        .ok_or("its face selection is empty")?;
    let owners = state
        .get("face_owners")
        .and_then(Value::as_array)
        .filter(|owners| !owners.is_empty())
        .ok_or("its offset face input topology holds several bodies without face ownership; this is not supported yet")?;
    let mut owner: Option<&Value> = None;
    for face in faces {
        let mut found = owners
            .iter()
            .filter(|row| row.get("face") == Some(face))
            .filter_map(|row| row.get("body"));
        let (Some(body), None) = (found.next(), found.next()) else {
            return Err("one of its faces has no single owner body in its input topology; this is not supported yet".to_owned());
        };
        if owner.is_some_and(|known| known != body) {
            return Err("its faces belong to several bodies; moving faces of several bodies is not supported yet".to_owned());
        }
        owner = Some(body);
    }
    let owner = owner.ok_or("its face selection is empty")?;
    Ok(
        super::modify::held_body_name(feature, state, held, owner, written, ctx)
            .map_or(Owner::Unnamed, Owner::Named),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unresolved_face_transform_says_what_stops_it_where_the_target_has_the_motion() {
        let model = json!({});
        for (motion, expected) in [
            (json!({"kind": "rotate", "axis_origin": {"x":0.0,"y":0.0,"z":0.0},
                "axis_dir": {"x":0.0,"y":0.0,"z":1.0}, "angle":0.1}),
                "rotating faces is not supported yet"),
            (json!({"kind": "translate", "direction": {"x":1.0,"y":0.0,"z":0.0}, "distance":2.0}),
                "translating faces along a direction is not supported yet; only a move along the face normal is"),
        ] {
            let definition =
                json!({"motion": motion, "faces": {"kind": "native", "value": "synthetic"}});
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_51_2;
            assert_eq!(
                map(&json!({}), &definition, &mut ctx, &[]),
                Err(expected.to_owned())
            );
            ctx.target_version = crate::SolidCraftVersion::V0_52_0;
            assert_eq!(
                map(&json!({}), &definition, &mut ctx, &[]),
                Err(super::super::unsupported_selection("face", Some("native")))
            );
        }
    }

    /// Two bodies in the input of an offset of a face of `one`, each made by its own step.
    fn two_bodies(results: Value) -> Value {
        json!({"features": [{"id": "f:one", "ordinal": 1, "outputs": ["end-one"]},
                {"id": "f:two", "ordinal": 2, "outputs": ["end-two"]},
                {"id": "f:offset", "ordinal": 3, "outputs": []}],
            "bodies": [{"id": "end-one"}, {"id": "end-two"}],
            "feature_input_topologies": [{"id": "s", "input_of": "f:offset",
                "bodies": ["one", "two"], "faces": ["top", "side"], "face_owners": [
                    {"face": "top", "body": "one"}, {"face": "side", "body": "two"}]}],
            "feature_result_topologies": results})
    }

    fn made(by: &str, body: &str) -> Value {
        json!({"id": format!("r:{by}"), "output_of": by,
            "members": [{"kind": "body", "id": body}]})
    }

    fn owner(
        model: &Value,
        named: &[(&str, &str)],
        unnamed: bool,
    ) -> Result<Option<String>, String> {
        owner_after(model, named, unnamed, &[])
    }

    fn owner_after(
        model: &Value,
        named: &[(&str, &str)],
        unnamed: bool,
        written: &[Value],
    ) -> Result<Option<String>, String> {
        // A source whose stored states show no body consumed.
        let source = dutchman_core::Model {
            preview: None,
            ir: cadmpeg_ir::CadIr::empty().into(),
            fidelity: None,
            name: "Synthetic".to_owned(),
            source_file: None,
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        };
        let mut ctx = Context::testing(model);
        ctx.set_source(&source);
        for step in ["f:one", "f:two"] {
            ctx.feature_names.insert(step.into(), step.into());
        }
        for (id, name) in named {
            ctx.named_bodies.push(((*id).into(), (*name).into()));
        }
        ctx.unnamed_bodies = unnamed;
        let faces = json!({"kind": "historical", "value": {"state": "s", "faces": ["top"]}});
        let feature = json!({"id": "f:offset", "ordinal": 3});
        match owner_body(&feature, &faces, written, &ctx)? {
            Owner::Named(name) => Ok(Some(name)),
            Owner::Only => Ok(None),
            Owner::Unnamed => Err("not one body an earlier feature named".to_owned()),
        }
    }

    const NAMED: [(&str, &str); 2] = [("end-one", "Body 1"), ("end-two", "Body 2")];

    #[test]
    fn the_owner_of_offset_faces_is_named_by_the_one_step_that_made_it() {
        let model = two_bodies(json!([made("f:one", "one"), made("f:two", "two")]));
        assert_eq!(owner(&model, &NAMED, false), Ok(Some("Body 1".to_owned())));
        // Two steps that may have made it, and no name for the other body either.
        let twice = two_bodies(json!([made("f:one", "one"), made("f:two", "one")]));
        assert!(owner(&twice, &NAMED, false)
            .unwrap_err()
            .contains("not one body an earlier feature named"));
    }

    #[test]
    fn the_owner_of_offset_faces_is_the_only_body_left_without_a_name() {
        // The first step's result lists two bodies, so it alone names neither.
        let pair = json!({"id": "r:f:one", "output_of": "f:one",
            "members": [{"kind": "body", "id": "one"}, {"kind": "body", "id": "spare"}]});
        let model = two_bodies(json!([pair, made("f:two", "two")]));
        assert_eq!(owner(&model, &NAMED, false), Ok(Some("Body 1".to_owned())));
        let refused = |model: &Value, named: &[(&str, &str)], unnamed: bool| {
            owner(model, named, unnamed)
                .unwrap_err()
                .contains("not one body an earlier feature named")
        };
        // Two names are left, a body has no name, or neither body has a known maker.
        let three = [NAMED[0], NAMED[1], ("end-three", "Body 3")];
        assert!(refused(&model, &three, false));
        assert!(refused(&model, &NAMED, true));
        assert!(refused(&two_bodies(json!([])), &NAMED, false));
        // Another step than the one behind the name left made the owner.
        let mut other = two_bodies(json!([made("f:two", "two"), made("f:zero", "one")]));
        other["features"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "f:zero", "ordinal": 0, "outputs": []}));
        assert!(refused(&other, &NAMED, false));
    }

    #[test]
    fn a_leftover_name_without_a_maker_settles_unless_its_body_may_be_gone() {
        // No history slots and no result lists the owner: the one name left is its own.
        let model = two_bodies(json!([made("f:two", "two")]));
        assert_eq!(owner(&model, &NAMED, false), Ok(Some("Body 1".to_owned())));
        for taken in [
            json!({"type": "combine", "target": "Body 2", "tools": ["Body 1"],
                "keep_tools": false}),
            json!({"type": "remove", "bodies": ["Body 1"]}),
        ] {
            assert!(owner_after(&model, &NAMED, false, &[taken]).is_err());
        }
        let kept = json!({"type": "combine", "target": "Body 2", "tools": ["Body 1"],
            "keep_tools": true});
        assert!(owner_after(&model, &NAMED, false, &[kept]).is_ok());
        // Two bodies are left without a name.
        let mut three = two_bodies(json!([made("f:two", "two")]));
        three["feature_input_topologies"][0]["bodies"] = json!(["one", "two", "spare"]);
        let named = [NAMED[0], NAMED[1], ("end-three", "Body 3")];
        assert!(owner(&three, &named, false).is_err());
    }

    #[test]
    fn a_moved_face_takes_the_body_the_step_that_made_it_named() {
        let state = json!({"id": "before", "input_of": "move", "bodies": ["body:4", "body:6"],
            "face_owners": [{"face": "face", "body": "body:6"}]});
        let model = json!({"feature_input_topologies": [state]});
        let feature = json!({"id": "move", "ordinal": 3});
        let selection = json!({"kind": "historical",
            "value": {"state": "before", "faces": ["face"]}});
        let mut ctx = Context::testing(&model);
        assert_eq!(
            owner_body(&feature, &selection, &[], &ctx),
            Ok(Owner::Unnamed)
        );
        let made = |step: &str, body: &str, name: &str| {
            ((step.to_owned(), body.to_owned()), name.to_owned())
        };
        ctx.generated_bodies = vec![made("a", "body:4", "Low"), made("b", "body:6", "High")];
        assert_eq!(
            owner_body(&feature, &selection, &[], &ctx),
            Ok(Owner::Named("High".to_owned()))
        );
        // Two steps that list the body leave its name open.
        ctx.generated_bodies.push(made("c", "body:6", "Other"));
        assert_eq!(
            owner_body(&feature, &selection, &[], &ctx),
            Ok(Owner::Unnamed)
        );
    }

    /// The two rims of a hole of radius 2 along z, centered at `x`.
    fn hole(face: &str, x: f64) -> [Value; 2] {
        [0.0, 5.0].map(|z| {
            let at = |x: f64| json!({"x": x, "y": 0.0, "z": z});
            json!({"edge": format!("{face}{z}"), "faces": [face], "start": at(x + 2.0),
                "end": at(x + 2.0), "interior": at(x - 2.0),
                "tangent": {"x": 0.0, "y": -1.0, "z": 0.0}})
        })
    }

    #[test]
    fn holes_that_move_apart_from_each_other_move_one_step_each() {
        for (second, along, apart) in [
            (20.0, [0.0, 1.0, 0.0], true),
            (20.0, [1.0, 0.0, 0.0], true),
            // The first hole passes over the second.
            (8.0, [1.0, 0.0, 0.0], false),
            (3.0, [0.0, 1.0, 0.0], false),
        ] {
            let edges = [hole("a", 0.0), hole("b", second)].concat();
            let model = json!({"feature_input_topologies": [{"id": "s", "input_of": "move",
                "bodies": ["one"], "faces": ["a", "b"], "edge_geometry": edges}]});
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_52_0;
            ctx.named_bodies.push(("one".into(), "Body 1".into()));
            let definition = json!({"motion": {"kind": "translate", "distance": 6.0,
                    "direction": {"x": along[0], "y": along[1], "z": along[2]}},
                "faces": {"kind": "historical", "value": {"state": "s", "faces": ["a", "b"]}}});
            let found = map(&json!({"id": "move"}), &definition, &mut ctx, &[]);
            if !apart {
                assert!(found.unwrap_err().contains("too near each other"));
                continue;
            }
            let last = found.unwrap();
            assert_eq!(ctx.extra.len(), 1);
            assert_eq!(last["type"], "transform_face");
            assert_eq!(ctx.extra[0]["type"], "transform_face");
            assert_ne!(ctx.extra[0]["face"], last["face"]);
            assert_eq!(ctx.extra[0]["translate"], last["translate"]);
            assert_eq!(ctx.blends.len(), 2);
            assert!(ctx.blends.iter().all(|pending| pending.extra == Some(0)));
        }
    }

    #[test]
    fn affine_face_moves_are_never_written_as_normal_offsets() {
        // A raw matrix has no decoded motion or pivot. Do not infer a normal
        // offset or decompose the matrix here, even on a target with Transform Face.
        // A body Move would move unrelated faces too.
        for transform in [
            json!([
                [1.0, 2e-31, 0.0, -7.0],
                [-2e-31, 1.0, 0.0, 3.0],
                [0.0, 0.0, 1.0, 0.0]
            ]),
            json!([
                [0.0, -1.0, 0.0, -7.0],
                [1.0, 0.0, 0.0, 3.0],
                [0.0, 0.0, 1.0, 0.0]
            ]),
        ] {
            let model = json!({});
            let mut ctx = Context::testing(&model);
            let definition = json!({"motion": {"kind": "transform", "transform": transform}});
            assert_eq!(
                map(&json!({}), &definition, &mut ctx, &[]),
                Err("the motion of its faces is not resolved".to_owned())
            );
        }
    }
}
