//! Shells selected on the feature's historical input, never on its final faces.

use serde_json::{json, Value};

use super::live::Slot;
use super::sketch::number;
use super::{face_profile, name, Context};

pub(super) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    let selection = definition
        .get("removed_faces")
        .ok_or("its removed faces are not given")?;
    let mut carried = false;
    let points = match selection.get("kind").and_then(Value::as_str) {
        Some("historical") => face_profile::interior_points(feature,
            selection.get("value").unwrap_or(&Value::Null), ctx)?,
        Some("carrier_face") => {
            queue_carried(definition, selection, ctx)?;
            carried = true;
            Vec::new()
        }
        found @ Some("native" | "unresolved") => return Err(super::unsupported_selection("face", found)),
        Some("historical_partial") => return Err("some shell input faces are not resolved yet".to_owned()),
        Some("produced") => {
            let value = selection.get("value").unwrap_or(&Value::Null);
            match super::produced::points(value, ctx) {
                Ok(points) => points,
                // Where no point can be picked, the face may still be found by its plane on
                // the rebuilt body.
                Err(why) => {
                    let Some(carrier) = value.get("carrier") else {
                        return Err(why);
                    };
                    queue_carried(definition, carrier, ctx).map_err(|_| why)?;
                    carried = true;
                    Vec::new()
                }
            }
        }
        _ => return Err("shell requires faces from its own input topology; final-body faces are not supported yet".to_owned()),
    };
    let thickness = number(definition.get("thickness"))
        .filter(|v| *v > 0.0)
        .ok_or("its shell thickness is not resolved")?;
    // Unstated SolidWorks directions reach here only after infer measured both readings.
    // BothSides states the direction itself; the one-sided outward flag is
    // optional in CADIR and must never be defaulted when no mode states it.
    let direction = match definition.get("mode").and_then(Value::as_str) {
        Some("both_sides") => "both",
        None | Some("skin") => match definition.get("outward").and_then(Value::as_bool) {
            Some(true) => "outside",
            Some(false) => "inside",
            None => return Err("its shell direction is not resolved".to_owned()),
        },
        _ => return Err("this shell offset mode is not supported yet".to_owned()),
    };
    if definition
        .get("join")
        .is_some_and(|v| !v.is_null() && v.as_str() != Some("intersection"))
    {
        return Err("this shell corner continuation is not supported yet".to_owned());
    }
    let body = if carried {
        // The rebuilt body its faces are found on, written once they are.
        None
    } else if let Some(selection) = definition.get("bodies").filter(|v| !v.is_null()) {
        let names = super::modify::body_names(feature, selection, ctx)?;
        match names.as_slice() {
            [name] => Some(name.clone()),
            _ => return Err("shelling several bodies at once is not supported yet".to_owned()),
        }
    } else {
        // SolidCraft can choose the unique earlier body. With several it needs an
        // explicit source scope so an overlapping face cannot select another body.
        let names: std::collections::BTreeSet<_> = ctx
            .named_bodies
            .iter()
            .map(|(_, name)| name)
            .chain(ctx.generated_bodies.iter().map(|(_, name)| name))
            .collect();
        match names.into_iter().collect::<Vec<_>>().as_slice() {
            [name] => Some((*name).clone()),
            // No name to state, and no other body that could be meant.
            [] if on_the_only_body(selection, ctx, preceding) => None,
            _ => return Err("its shell target is not a unique earlier named body".to_owned()),
        }
    };
    let offered = super::live::expression(ctx, feature, Slot::ShellThickness, thickness);
    let id = ctx.id();
    let mut out = json!({"id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Shell{id}")),
        "type": "shell", "suppressed": false, "faces": points,
        "thickness": format!("{thickness} mm"),
        "direction": direction, "tangent_chain": false});
    if let (Some(body), Some(fields)) = (body, out.as_object_mut()) {
        fields.insert("body".to_owned(), json!(body));
    }
    if let (Some(name), Some(fields)) = (offered, out.as_object_mut()) {
        super::live::offer(fields, "thickness", name);
    }
    Ok(out)
}

/// Whether a Creo shell whose removed faces are named by their extrude can only mean the body of
/// that extrude. Creo files don't say which body a step makes, so the extrude leaves its body
/// without a name. Its profile must be one region, and nothing else before the shell may make,
/// join, cut or split a body.
fn on_the_only_body(selection: &Value, ctx: &Context, preceding: &[Value]) -> bool {
    if !super::sheet::from_creo(ctx)
        || selection.get("kind").and_then(Value::as_str) != Some("produced")
    {
        return false;
    }
    let value = selection.get("value").unwrap_or(&Value::Null);
    let Some(extrude) = value
        .get("feature")
        .and_then(Value::as_str)
        .and_then(|id| ctx.feature_ids.get(id))
    else {
        return false;
    };
    let mut made = false;
    for step in preceding {
        match step.get("type").and_then(Value::as_str) {
            Some("fillet" | "chamfer") => {}
            Some("extrude")
                if !made
                    && step.get("id").and_then(Value::as_u64) == Some(*extrude)
                    && step.get("operation").and_then(Value::as_str) == Some("new_body")
                    && step.get("suppressed").and_then(Value::as_bool) != Some(true) =>
            {
                made = true;
            }
            _ if super::keeps_bodies(step) => {}
            _ => return false,
        }
    }
    made && super::produced::one_region(value, ctx)
}

/// Queues the faces of a `carrier_face` selection for a shell.
fn queue_carried(definition: &Value, selection: &Value, ctx: &mut Context) -> Result<(), String> {
    // The body is the one the faces are found on; a stated one could not be checked.
    if definition.get("bodies").is_some_and(|v| !v.is_null()) {
        return Err("a shell that names its bodies and states its faces only by their planes is not supported yet".to_owned());
    }
    face_profile::carried::queue(
        selection,
        ctx,
        face_profile::carried::Fill::Faces { body: true },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_no_point_can_be_picked_on_is_found_by_its_plane() {
        let shell = |carrier: bool| {
            let mut ctx = Context::testing(&Value::Null);
            ctx.target_version = crate::SolidCraftVersion::V0_69_0;
            // Its extrude was not rebuilt here, so no point can be picked.
            let mut definition = json!({"removed_faces": {"kind": "produced",
                "value": {"feature": "block", "surfaces": []}},
                "thickness": 1.0, "outward": false});
            if carrier {
                definition["removed_faces"]["value"]["carrier"] = json!({"kind": "carrier_face",
                    "value": {"faces": [{"plane": {
                        "origin": {"x": 0.0, "y": 0.0, "z": 4.0},
                        "normal": {"x": 0.0, "y": 0.0, "z": 1.0}}}]}});
            }
            let mapped = map(&json!({}), &definition, &mut ctx, &[]);
            (mapped, ctx.blends.len())
        };
        let (mapped, queued) = shell(true);
        assert_eq!(mapped.unwrap()["faces"], json!([]));
        assert_eq!(queued, 1);
        let (mapped, queued) = shell(false);
        assert!(mapped.unwrap_err().contains("was not rebuilt"));
        assert_eq!(queued, 0);
    }
}
