//! Design body and face operands adapted to the history mapper rows.
use super::json::{kind, number, payload, text, vector, xyz};
use super::{parameters::Binder, sketch::Sketches, Plan};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

mod entries;
mod moves;
mod touched;
pub(super) use moves::{needs_states, stated_motion};
pub(super) use touched::reads_touched_bodies;

type Projection = Result<(Value, Vec<String>), String>;

pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    _binder: &Binder<'_>,
) -> Projection {
    let label = kind(operation).ok_or("its body operation is missing")?;
    let value = payload(operation);
    let mut dependencies = Vec::new();
    let row = match label {
        "split" if feature.starts_with("onshape:") => {
            return super::split::project(operation, feature, plan, sketches);
        }
        // Only SolidWorks. Elsewhere an unstated method or kept side is a value the reader
        // did not read, and no stored result has been shown to stand in for it.
        "split" if feature.starts_with("sldprt:") && leaves_result_unstated(value) => {
            let (row, used) = cut_by_stored_result(value, feature, plan, sketches)?;
            dependencies.extend(used);
            row
        }
        "split" if feature.starts_with("sldprt:") && projects_a_sketch(value) => {
            let (row, used) = projected_split_line(value, feature, plan, sketches)?;
            dependencies.extend(used);
            row
        }
        "combine" | "split" => {
            let normalized = normalize_unread(operation)?;
            let label = kind(&normalized).ok_or("its split kind is missing")?;
            let mut row = payload(&normalized).clone();
            if label == "combine" {
                let (target, target_dependencies) = combine_selection(
                    row.pointer("/operands/target"),
                    feature,
                    plan,
                    input_bodies,
                )?;
                let (tools, tool_dependencies) = combine_selection(
                    row.pointer("/operands/tools"),
                    feature,
                    plan,
                    input_body_list,
                )?;
                dependencies.extend(target_dependencies);
                dependencies.extend(tool_dependencies);
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("operands".into(), json!({"target":target,"tools":tools}));
                }
            } else {
                // Splitting input faces only partitions them, so a selection the mapper
                // cannot use is handed on: the mapper leaves the step out with its reason.
                let targets = if label == "split_face" {
                    historical(row.get("targets"), feature, plan)
                        .unwrap_or_else(|_| json!({"kind":"unresolved"}))
                } else if row.get("kept").is_none_or(Value::is_null)
                    && row.pointer("/targets/picks/value").and_then(Value::as_array).is_some_and(|picks| {
                        matches!(picks.as_slice(), [pick] if kind(pick.get("target").unwrap_or(&Value::Null)) == Some("native") && pick.get("resolved").is_none())
                    })
                {
                    json!({"kind":"native"})
                } else if row.get("kept").is_some_and(|kept| !kept.is_null())
                    && row
                    .pointer("/targets/picks/value")
                    .and_then(Value::as_array)
                    .is_some_and(|picks| {
                        matches!(picks.as_slice(), [pick]
                        if kind(pick.get("target").unwrap_or(&Value::Null)) == Some("native")
                            && pick.as_object().is_some_and(|fields| fields.keys().all(|key| matches!(key.as_str(), "target" | "resolved" | "native" | "witness"))))
                    })
                {
                    // Even a resolved native pick needs the shared timeline proof.
                    // Never infer an input body's existence from final geometry.
                    super::ops::refuse_stated(row.get("targets").ok_or("its split targets are missing")?, &["at", "picks"], &[])?;
                    if row.pointer("/targets/at") != Some(&json!({"kind":"input"})) {
                        return Err("its split target is not selected at input".into());
                    }
                    if plan.input_topologies.iter().any(|state| {
                        super::implicit_input_of(state, feature)
                            && state
                                .get("bodies")
                                .and_then(Value::as_array)
                                .is_some_and(|bodies| bodies.len() != 1)
                    }) || !super::ops::single_body_proof(feature, plan)?
                    {
                        return Err(
                            "its native split target is not proven to be the one input body".into(),
                        );
                    }
                    json!({"kind":"only_body"})
                } else if row.pointer("/targets/picks/kind").and_then(Value::as_str)
                    == Some("unread")
                {
                    if row.get("targets") != Some(&json!({"at":{"kind":"input"},"picks":{"kind":"unread"}})) {
                        return Err("its unread split target has unsupported selection settings".into());
                    }
                    if plan.input_topologies.iter().any(|state| {
                        super::implicit_input_of(state, feature)
                            && state
                                .get("bodies")
                                .and_then(Value::as_array)
                                .is_some_and(|bodies| bodies.len() != 1)
                    }) || !super::ops::single_body_proof(feature, plan)?
                    {
                        return Err(
                            "its split target is unread and one input body is not proven".into(),
                        );
                    }
                    json!({"kind":"only_body"})
                } else if row.get("kept").is_some_and(|kept| !kept.is_null())
                    && row
                    .pointer("/targets/picks/value")
                    .and_then(Value::as_array)
                    .is_some_and(|picks| {
                        picks.iter().any(|pick| {
                            pick.pointer("/target/kind").and_then(Value::as_str)
                                == Some("feature_result")
                        })
                    })
                {
                    let selection = row.get("targets").ok_or("its split targets are missing")?;
                    let resolved = producer_bodies(selection, feature, plan)
                        .ok_or("its split producer target is not a plain pick of an earlier feature with one stored body")?;
                    let (targets, deps) =
                        combine_selection(Some(&resolved), feature, plan, input_bodies)?;
                    dependencies.extend(deps);
                    targets
                } else {
                    // A body with the source's own record beside it counts only when it is
                    // in this split's input state.
                    let bodies = selection(row.get("targets")).or_else(|why| {
                        row.get("targets")
                            .and_then(|targets| input_bodies(targets, feature, plan).ok())
                            .ok_or(why)
                    })?;
                    if let Some(state) = plan.input_topologies.iter().find(|state| {
                        super::implicit_input_of(state, feature)
                            && bodies.iter().all(|id| {
                                state
                                    .get("bodies")
                                    .and_then(Value::as_array)
                                    .is_some_and(|held| held.iter().any(|v| v.as_str() == Some(id)))
                            })
                    }) {
                        json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}})
                    } else {
                        json!({"kind":"bodies","value":bodies})
                    }
                };
                // Splits whose kept pieces are not stated keep the outcome they had.
                let all = text(&row, "pieces") == Some("all");
                // cadmpeg marks a feature of which it states only a part.
                if all
                    && plan
                        .features
                        .get(feature)
                        .is_some_and(|split| split.get("unstated").is_some())
                {
                    return Err("part of its split is not read".into());
                }
                let tool = row
                    .get("tool")
                    .ok_or("its splitting tool is not resolved")?;
                let tool = match kind(tool) {
                    // An origin plane is no feature: its frame is all there is to it.
                    Some("plane") if tool.pointer("/value/frame").is_some() => tool.clone(),
                    Some("plane") => {
                        let id = tool
                            .pointer("/value/plane")
                            .and_then(Value::as_str)
                            .ok_or("its splitting datum identity is missing")?;
                        if row.get("kept").is_some_and(|kept| !kept.is_null())
                            && !plan
                                .positions
                                .get(id)
                                .zip(plan.positions.get(feature))
                                .is_some_and(|(a, b)| a < b)
                        {
                            return Err("its splitting plane is not an earlier datum".into());
                        }
                        let datum = plan
                            .features
                            .get(id)
                            .ok_or("its splitting datum is missing")?;
                        if datum
                            .pointer("/definition/operation/kind")
                            .and_then(Value::as_str)
                            != Some("datum")
                        {
                            return Err("its splitting feature is not a datum plane".into());
                        }
                        // A datum's frame is in its own component's coordinates. One that the
                        // part took over from another component is the part's own by now, with
                        // its frame moved.
                        if all && plan.component(id) != plan.component(feature) {
                            return Err(
                                "splitting by a plane of another component is not supported yet"
                                    .into(),
                            );
                        }
                        if all {
                            dependencies.push(id.to_owned());
                        }
                        tool.clone()
                    }
                    Some("body") => {
                        json!({"kind":"body","value":{"kind":"bodies","value":selection(Some(payload(tool)))?}})
                    }
                    Some("faces") if label == "split_face" => {
                        match historical(Some(payload(tool)), feature, plan) {
                            Ok(faces) => json!({"kind":"faces","value":faces}),
                            Err(reason) if reason == "its input topology is missing" => {
                                json!({"kind":"faces","value":{"kind":"unresolved"}})
                            }
                            Err(_) => {
                                json!({"kind":"faces","value":{"kind":"historical_partial"}})
                            }
                        }
                    }
                    Some("faces")
                        if tool.pointer("/value/at/kind").and_then(Value::as_str)
                            == Some("current") =>
                    {
                        return Err(
                            "a splitting face selection in this form is not supported yet".into(),
                        );
                    }
                    Some("faces") => {
                        let extend = row.get("extend") == Some(&json!(true));
                        json!({"kind":"faces","value":historical(Some(payload(tool)), feature, plan).map_err(|reason| {
                            let reason = if reason == "its input topology is missing" {
                                "a splitting face selection in this form is not supported yet".to_owned()
                            } else { reason };
                            if extend {
                                format!("its face tool with \"Extend Splitting Tool\" on cannot be placed: {reason}; the final shape is kept")
                            } else { reason }
                        })?})
                    }
                    Some("sketch") if label == "split_face" => {
                        json!({"kind":"path","value":tool})
                    }
                    Some("path") if label == "split_face" => {
                        let selection = payload(tool);
                        let picks = selection
                            .pointer("/picks/value")
                            .and_then(Value::as_array)
                            .filter(|picks| {
                                picks.len() <= 1000
                                    && selection.pointer("/at/kind").and_then(Value::as_str)
                                        == Some("input")
                                    && selection.pointer("/picks/kind").and_then(Value::as_str)
                                        == Some("named")
                            });
                        let path = picks.and_then(|picks| picks.first()).and_then(|pick| {
                            let target = pick.get("target")?;
                            match kind(target)? {
                                "sketch_entity" => {
                                    let sketch = sketches.sketch_of(payload(target).as_str()?)?;
                                    let curves: Option<Vec<_>> = picks?.iter().map(|pick| {
                                        let target = pick.get("target")?;
                                        let id = payload(target).as_str()?;
                                        (kind(target) == Some("sketch_entity")
                                            && pick.as_object().is_some_and(|fields| fields.len() == 1)).then_some(id)
                                    }).collect();
                                    Some(json!({"kind":"sketch_curves","value":{"sketch":sketch,"curves":curves?}}))
                                }
                                "native" => Some(json!({"kind":"native"})),
                                _ => None,
                            }
                        }).unwrap_or_else(|| json!({"kind":"unresolved"}));
                        json!({"kind":"path","value":path})
                    }
                    Some("sketch") => {
                        let sketch = payload(tool)
                            .as_str()
                            .ok_or("its splitting sketch is not resolved")?;
                        let carrier = super::ops::carrier(sketch, feature, plan, sketches)?;
                        return Ok((
                            json!({"kind":label,"value":{"targets":targets,"tool":tool,"method":row.get("method")}}),
                            vec![carrier.to_owned()],
                        ));
                    }
                    _ if label == "split_face" => json!({"kind":"unresolved"}),
                    _ => return Err("its splitting tool is not resolved".into()),
                };
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("targets".into(), targets);
                    fields.insert("tool".into(), tool);
                }
            }
            json!({"kind":label,"value":row})
        }
        "delete_bodies" => {
            super::ops::refuse_stated(
                value,
                &["bodies", "retain", "native_options", "source_settings"],
                &[],
            )?;
            match text(value, "retain") {
                Some("delete_selected") => {}
                Some(mode) => return Err(format!("body removal mode {mode} is not supported yet")),
                None => return Err("its body removal retain mode is missing".into()),
            }
            let picked = value
                .get("bodies")
                .ok_or("its removed bodies are not given")?;
            let bodies = input_bodies(picked, feature, plan).or_else(|reason| {
                removed_as_picked(picked, feature, plan)
                    .map(<[String]>::to_vec)
                    .ok_or_else(|| {
                        if !removes_an_unread_body(operation) {
                            return reason;
                        }
                        match plan.removed_bodies.get(feature) {
                            Some(removed) => format!(
                                "{reason}; the stored states show {} bodies removed by this step, which does not match its picks",
                                removed.len()
                            ),
                            None => format!(
                                "{reason}; the stored states on each side of this step do not show which bodies it removed"
                            ),
                        }
                    })
            })?;
            let state = plan
                .input_topologies
                .iter()
                .find(|state| super::implicit_input_of(state, feature))
                .ok_or("its input topology is missing")?;
            json!({"kind":"delete_body","value":{
                "mode":"delete_selected","bodies":{"kind":"historical",
                    "value":{"state":state.get("id"),"bodies":bodies}}}})
        }
        "transform_bodies" => {
            super::ops::refuse_stated(
                value,
                &[
                    "bodies",
                    "transformation",
                    "mode",
                    "native_options",
                    "source_settings",
                ],
                &[],
            )?;
            let picked = value.get("bodies");
            let native = picked
                .and_then(|bodies| bodies.pointer("/picks/value"))
                .and_then(Value::as_array)
                .is_some_and(|picks| {
                    picks.iter().any(|pick| {
                        pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
                    })
                });
            // A pick the source resolves can name a body by an identity other than its
            // stored one; the mapper matches it to a live body. Any other pick needs the
            // body to be proven in this feature's input state.
            let (bodies, proven) = match (moved_bodies(picked, feature, plan), picked) {
                (Ok(bodies), _) => (bodies, native),
                (Err(_), Some(picked)) if native => (input_bodies(picked, feature, plan)?, true),
                (Err(reason), picked) => (
                    picked
                        .and_then(|picked| input_bodies(picked, feature, plan).ok())
                        .ok_or(reason)?,
                    true,
                ),
            };
            let mode = value
                .get("mode")
                .ok_or("its move or copy mode is not resolved")?;
            let copies = match kind(mode) {
                Some("move") => 0.0,
                Some("copy") => {
                    if number(
                        mode.get("divisions")
                            .ok_or("its copy divisions are not resolved")?,
                    )? != 1.0
                    {
                        return Err("divided body copies are not supported yet".into());
                    }
                    let n = number(mode.get("count").ok_or("its copy count is not resolved")?)?;
                    if n.fract() != 0.0 || !(1.0..=100_000.0).contains(&n) {
                        return Err("its copy count is not supported yet".into());
                    }
                    n
                }
                _ => return Err("its move or copy mode is not resolved".into()),
            };
            let (translation, rotation) = motion(
                value
                    .get("transformation")
                    .ok_or("its body transform is absent")?,
            )?;
            let mut selection = json!({"kind":"bodies","value":bodies});
            // A sole captured input, or a body proven in the input state, can carry a local
            // identity distinct from its producer's result. Keep that state binding for the
            // body mapper.
            if let Some(state) = plan.input_topologies.iter().find(|state| {
                super::implicit_input_of(state, feature)
                    && (proven
                        || state
                            .get("bodies")
                            .and_then(Value::as_array)
                            .is_some_and(|held| {
                                held.len() == 1
                                    && bodies.len() == 1
                                    && held.first().and_then(Value::as_str)
                                        == bodies.first().map(String::as_str)
                            }))
            }) {
                selection =
                    json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}});
            }
            let mut row =
                json!({"bodies":selection,"copies":copies as u64,"translation":xyz(translation)});
            if let (Some(rotation), Some(fields)) = (rotation, row.as_object_mut()) {
                fields.insert("rotation".into(), rotation);
            }
            json!({"kind":"move_body","value":row})
        }
        "move_faces" => {
            super::ops::refuse_stated(
                value,
                &[
                    "faces",
                    "transformation",
                    "native_options",
                    "source_settings",
                ],
                &[],
            )?;
            let (translation, rotation) = motion(
                value
                    .get("transformation")
                    .ok_or("the motion of its faces is not given")?,
            )?;
            let motion = if let Some(rotation) = rotation {
                if translation.iter().any(|n| *n != 0.0) {
                    return Err(
                        "its face motion both rotates and translates, which is not supported yet"
                            .into(),
                    );
                }
                json!({"kind":"rotate","axis_origin":rotation.get("origin"),"axis_dir":rotation.get("direction"),"angle":rotation.get("angle")})
            } else {
                let [x, y, z] = translation;
                let distance = x.hypot(y).hypot(z);
                if distance == 0.0 {
                    return Err("its face motion moves its faces no distance".into());
                }
                json!({"kind":"translate","direction":xyz(translation.map(|n| n / distance)),"distance":distance})
            };
            json!({"kind":"move_face","value":{"faces":historical_or_carried(value.get("faces"), feature, plan)?,"motion":motion}})
        }
        "delete_faces" => {
            super::ops::refuse_stated(
                value,
                &["faces", "heal", "native_options", "source_settings"],
                &[],
            )?;
            let heal = match value.get("heal").and_then(kind) {
                Some("open") => false,
                Some("extend") => true,
                _ => return Err("whether it heals the gap is not given".into()),
            };
            json!({"kind":"delete_face","value":{"faces":super::unresolved_topology(historical_or_carried(value.get("faces"), feature, plan), value.get("faces"), "faces")?,"heal":heal}})
        }
        "replace_faces" => {
            super::ops::refuse_stated(
                value,
                &["faces", "replacement", "native_options", "source_settings"],
                &[],
            )?;
            json!({"kind":"replace_face","value":{
                "faces":historical(value.get("faces"), feature, plan)?,
                "replacement":historical(value.get("replacement"), feature, plan)?}})
        }
        _ => return Err(format!("a {label} is not projected yet")),
    };
    dependencies.sort();
    dependencies.dedup();
    Ok((row, dependencies))
}
pub(super) fn historical(
    selection: Option<&Value>,
    feature: &str,
    plan: &Plan,
) -> Result<Value, String> {
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| super::implicit_input_of(s, feature));
    let state = states.next().ok_or("its input topology is missing")?;
    if states.next().is_some() {
        return Err("its input topology is ambiguous".into());
    }
    let state = plan.whole(state);
    let state: &Value = &state;
    // The source record of a pick is provenance. Its resolved face or its unique surface
    // witness, both at the input state, identify the operand.
    let recorded = |pick: &Value| {
        pick.get("target").and_then(kind) == Some("native")
            || ["witness", "native"]
                .iter()
                .any(|key| pick.get(*key).is_some_and(super::ops::stated))
    };
    if let Some(selection) = selection.filter(|selection| {
        selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .is_some_and(|picks| picks.iter().any(recorded))
    }) {
        let row = super::extent::input_faces(selection, feature, std::slice::from_ref(state))
            .or_else(|reason| {
                // Several faces on the picked surface: the picked point tells which one.
                let settled = super::picked_face::settle(selection, state).ok_or(reason)?;
                super::extent::input_faces(&settled, feature, std::slice::from_ref(state))
            })
            .map_err(|_| {
                "one of its face picks has neither a resolved input face nor a surface that only one input face has"
                    .to_owned()
            })?;
        let differs = selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .is_some_and(|picks| picks.iter().any(|pick| cached_surface_differs(pick, state)));
        if differs {
            return Err(
                "the surface the source cached for a picked face differs from that face in its input topology"
                    .into(),
            );
        }
        return Ok(row);
    }
    let faces = named_with_resolved_native(
        selection,
        "face",
        true,
        super::json::state_input_after(state),
        false,
    )?;
    let held = state
        .get("faces")
        .and_then(Value::as_array)
        .ok_or("its input faces are missing")?;
    if faces
        .iter()
        .any(|id| !held.iter().any(|v| v.as_str() == Some(id)))
    {
        return Err("some of its faces are not resolved in its input topology".into());
    }
    Ok(
        json!({"kind":"historical","value":{"state":state.get("id"),"faces":faces,"native":"design input faces"}}),
    )
}
/// The picked input faces, or, where the design stores no state at all, the planes the picks
/// state for the writer to find the faces by.
fn historical_or_carried(
    selection: Option<&Value>,
    feature: &str,
    plan: &Plan,
) -> Result<Value, String> {
    match selection
        .filter(|_| plan.unevaluated.contains(feature))
        .and_then(super::carrier::faces)
    {
        Some(faces) => faces,
        None => historical(selection, feature, plan),
    }
}

/// Whether a pick resolves to one face of the input and caches another surface than the
/// state holds for it. A witness the native pick proof accepts does not differ.
fn cached_surface_differs(pick: &Value, state: &Value) -> bool {
    let Some(cached) = pick
        .pointer("/witness/surface")
        .filter(|surface| !surface.is_null())
    else {
        return false;
    };
    let face = match pick
        .get("resolved")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        Some([face]) if kind(face) == Some("face") => payload(face).as_str(),
        _ => None,
    };
    face.is_some_and(|face| {
        state
            .get("faces")
            .and_then(Value::as_array)
            .is_some_and(|held| held.iter().any(|v| v.as_str() == Some(face)))
            && input_surface(state, face).is_some_and(|held| !same_surface(cached, held))
    }) && super::native_picks::resolve_members(pick, state, Some("face"), true).is_none()
}

/// The surface the input topology states for `face`, where it states one.
fn input_surface<'a>(state: &'a Value, face: &str) -> Option<&'a Value> {
    state
        .get("face_geometry")?
        .as_array()?
        .iter()
        .find(|row| text(row, "face") == Some(face))?
        .get("surface")
        .filter(|surface| !matches!(kind(surface), None | Some("unknown")))
}

/// How far the normals of two statements of one plane may differ, per cross component.
const SAME_NORMAL: f64 = 1e-8;
/// How far, in millimeters, the origin of one statement may lie from the plane of the other.
/// Rounding in a normal grows with the distance between the origins.
const SAME_OFFSET: f64 = 1e-6;

/// Planes agree as planes: parallel normals of either sense, and one passing through the
/// other's origin. Any other surface must be stated identically.
fn same_surface(first: &Value, second: &Value) -> bool {
    if kind(first) != Some("plane") || kind(second) != Some("plane") {
        return first == second;
    }
    let read = |surface: &Value, key: &str| surface.get(key).and_then(vector);
    let (Some(origin), Some(normal), Some(other_origin), Some(other_normal)) = (
        read(first, "origin"),
        read(first, "normal"),
        read(second, "origin"),
        read(second, "normal"),
    ) else {
        return false;
    };
    let [a, b, c] = normal;
    let [d, e, f] = other_normal;
    let cross = [b * f - c * e, c * d - a * f, a * e - b * d];
    let offset: f64 = origin
        .iter()
        .zip(other_origin)
        .zip(other_normal)
        .map(|((here, there), along)| (here - there) * along)
        .sum();
    cross.iter().all(|part| part.abs() <= SAME_NORMAL) && offset.abs() <= SAME_OFFSET
}

/// Refuses a face profile with a face the input topology states as curved.
pub(super) fn require_planar(selection: &Value, feature: &str, plan: &Plan) -> Result<(), String> {
    let state = plan
        .input_topologies
        .iter()
        .find(|state| text(state, "input_of") == Some(feature))
        .map(|state| plan.whole(state));
    let curved = selection
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|face| input_surface(state.as_deref()?, face))
        .any(|surface| {
            matches!(
                kind(surface),
                Some("cylinder" | "cone" | "sphere" | "torus" | "nurbs")
            )
        });
    if curved {
        return Err("a face profile that is not planar is not supported yet".into());
    }
    Ok(())
}

/// The moved bodies by the one identity the source resolves each pick to.
fn moved_bodies(value: Option<&Value>, feature: &str, plan: &Plan) -> Result<Vec<String>, String> {
    let value = value.ok_or("its moved bodies are not given")?;
    if value.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its moved bodies are not selected at input".into());
    }
    if value.get("native").is_some() {
        return Err("its moved bodies state a source record, which is not read".into());
    }
    let picks = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .ok_or("its moved bodies are not given")?;
    check_count(picks)?;
    let mut bodies = Vec::new();
    let mut repeats = Repeats::default();
    for pick in picks {
        super::ops::refuse_stated(
            pick,
            &[
                "target",
                "resolved",
                "native",
                "witness",
                "context",
                "domain",
                "resolution",
            ],
            &[],
        )?;
        if pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
            && pick.get("resolved").is_none()
        {
            return Err("a native body reference is not supported yet".into());
        }
        if pick.get("context").is_some() || pick.get("domain").is_some() {
            return Err("moved body instances are not supported yet".into());
        }
        let resolved = pick
            .get("resolved")
            .and_then(Value::as_array)
            .filter(|v| !v.is_empty())
            .ok_or("its moved body identities are not resolved")?;
        let [body] = resolved.as_slice() else {
            return Err("its body pick must resolve to one identity".into());
        };
        if kind(body) != Some("body") {
            return Err("its selection does not resolve only to bodies".into());
        }
        let id = payload(body)
            .as_str()
            .ok_or("its moved body identity is absent")?;
        if repeats.repeats(pick, id)? {
            continue;
        }
        bodies.push(id.to_owned());
    }
    // Existing generated references are proved against earlier named bodies by
    // the writer. Newly admitted native picks need their own stored input state.
    let native = picks.iter().any(|pick| {
        pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
            || pick.get("native").is_some_and(|value| !value.is_null())
    });
    if !native {
        return Ok(bodies);
    }
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = states
        .next()
        .ok_or("its moved bodies have no resolved input state")?;
    if states.next().is_some() {
        return Err("its moved body input state is ambiguous".into());
    }
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 10_000)
        .ok_or("its input bodies are missing")?;
    if !bodies.iter().all(|id| {
        held.iter()
            .filter(|member| member.as_str() == Some(id))
            .count()
            == 1
    }) {
        return Err("its moved bodies are not members of its own input state".into());
    }
    Ok(bodies)
}
/// The feature a body pick names by its result, when the pick states no identity of its own.
pub(super) fn named_feature(pick: &Value) -> Option<&str> {
    let target = pick.get("target")?;
    (kind(target) == Some("feature_result") && pick.get("resolved").is_none())
        .then(|| payload(target).as_str())
        .flatten()
}

const NOT_EARLIER: &str = "its target body is named by a feature that does not come earlier";
const NO_RESULT: &str = "its target body is named by a feature without a stored result";
const NO_NEW_BODY: &str = "its target body is named by a feature that made no new body";
const CONSUMED: &str =
    "its target body no longer exists before this feature: an earlier feature consumed it";

fn comes_earlier(producer: &str, feature: &str, plan: &Plan) -> bool {
    matches!(
        (plan.positions.get(producer), plan.positions.get(feature)),
        (Some(producer), Some(feature)) if producer < feature
    )
}

/// The one body an earlier feature made, while the consumer's input still holds it.
pub(super) fn feature_body<'a>(
    producer: &str,
    feature: &str,
    held: &[Value],
    plan: &'a Plan,
) -> Result<&'a str, String> {
    if !comes_earlier(producer, feature, plan) {
        return Err(NOT_EARLIER.into());
    }
    let made = plan.target_producers.get(producer).ok_or(NO_RESULT)?;
    let body = match made.as_slice() {
        [body] => body,
        [] => return Err(NO_NEW_BODY.into()),
        _ => {
            return Err(format!(
            "its target body is named by a feature that made {} bodies; exactly one is supported",
            made.len()
        ))
        }
    };
    if !held.iter().any(|v| v.as_str() == Some(body)) {
        return Err(CONSUMED.into());
    }
    Ok(body)
}

/// The most features whose bodies are matched to the input bodies of one selection.
const MAX_MATCHED_PRODUCERS: usize = 16;

/// Proves that a selection is every input body when a feature it names cannot be told apart by
/// its own result: each pick names a different earlier feature, and the picks can be assigned
/// one to one to all the input bodies. Which body belongs to which feature stays unknown.
/// `None` when this proof does not apply, so the reason from [`input_bodies`] stands.
pub(super) fn every_body_by_producer(
    value: &Value,
    feature: &str,
    plan: &Plan,
) -> Option<Result<(), String>> {
    let (_, held, picks) = input_picks(value, feature, plan).ok()?;
    let producers = picks
        .iter()
        .map(|pick| {
            super::ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[])
                .ok()?;
            named_feature(pick).filter(|_| pick.get("witness").is_none())
        })
        .collect::<Option<Vec<_>>>()?;
    let known = |producer: &&str| {
        plan.target_producers
            .get(*producer)
            .is_some_and(|made| made.len() == 1)
    };
    if producers.iter().all(known) {
        return None;
    }
    Some(match_producers(&producers, feature, held, plan))
}

/// Whether the stored states speak against a pick that names a body only by its feature: the
/// feature does not come earlier, its body is gone, or it made none or several and the picks
/// cannot tell which. The design record must not name such a body again. `false` when nothing
/// is stored to judge the picks by.
pub(super) fn producer_picks_refuted(picks: &[Value], feature: &str, plan: &Plan) -> bool {
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| super::implicit_input_of(s, feature));
    let Some(state) = states.next() else {
        return false;
    };
    let Some(held) = state.get("bodies").and_then(Value::as_array) else {
        return false;
    };
    let identities: BTreeSet<_> = held.iter().filter_map(Value::as_str).collect();
    if states.next().is_some() || identities.len() != held.len() {
        return true;
    }
    let mut named = BTreeSet::new();
    picks.iter().any(|pick| {
        let Some(producer) = named_feature(pick) else {
            return false;
        };
        let repeated = !named.insert(producer);
        if plan.positions.contains_key(producer) && !comes_earlier(producer, feature, plan) {
            return true;
        }
        if plan.target_producers.contains_key(producer) {
            return feature_body(producer, feature, held, plan).is_err()
                && !result_body(pick, feature, plan)
                    .is_some_and(|body| identities.contains(body.as_str()));
        }
        plan.target_windows
            .get(producer)
            .filter(|window| comes_earlier(&window.stored_after, feature, plan))
            .is_some_and(|window| {
                repeated
                    || !window
                        .bodies
                        .iter()
                        .any(|body| identities.contains(body.as_str()))
            })
    })
}

fn match_producers(
    producers: &[&str],
    feature: &str,
    held: &[Value],
    plan: &Plan,
) -> Result<(), String> {
    if producers.len() > MAX_MATCHED_PRODUCERS {
        return Err(format!(
            "its targets are named by {} features; at most {MAX_MATCHED_PRODUCERS} can be matched to their bodies",
            producers.len()
        ));
    }
    if producers.iter().collect::<BTreeSet<_>>().len() != producers.len() {
        return Err("its body selection names one feature twice, and the bodies that feature made cannot be told apart".into());
    }
    let mut candidates = Vec::with_capacity(producers.len());
    for &producer in producers {
        if !comes_earlier(producer, feature, plan) {
            return Err(NOT_EARLIER.into());
        }
        let made = match plan.target_producers.get(producer).map(Vec::as_slice) {
            Some(known @ [_]) => known,
            _ => {
                let window = plan
                    .target_windows
                    .get(producer)
                    .filter(|window| comes_earlier(&window.stored_after, feature, plan))
                    .ok_or(NO_RESULT)?;
                if window.bodies.is_empty() {
                    return Err(NO_NEW_BODY.into());
                }
                window.bodies.as_slice()
            }
        };
        let made: BTreeSet<&str> = made.iter().map(String::as_str).collect();
        let still_held: Vec<usize> = held
            .iter()
            .enumerate()
            .filter(|(_, body)| body.as_str().is_some_and(|id| made.contains(id)))
            .map(|(at, _)| at)
            .collect();
        if still_held.is_empty() {
            return Err(CONSUMED.into());
        }
        candidates.push(still_held);
    }
    if producers.len() != held.len() {
        return Err(format!(
            "its targets are named by {} features and its input holds {} bodies; a Boolean targeting only some input bodies is not supported yet",
            producers.len(),
            held.len()
        ));
    }
    let mut taken = vec![None; held.len()];
    for pick in 0..candidates.len() {
        if !assign(pick, &candidates, &mut vec![false; held.len()], &mut taken) {
            return Err(
                "its target bodies cannot be matched one to one with the features that name them"
                    .into(),
            );
        }
    }
    Ok(())
}

/// The bodies of a Boolean whose targets name a feature that made several bodies: those the
/// stored states show the step changed, when each pick is a different one of them. A step
/// changes only its targets, so as many changed bodies as picks are all of the targets.
/// `Ok(None)` is every input body, which needs no list. `None` when this proof does not apply.
pub(super) fn changed_targets(
    value: &Value,
    feature: &str,
    plan: &Plan,
) -> Option<Result<Option<Vec<String>>, String>> {
    let changed = plan.step_changes.get(feature)?;
    let mut selection = value.clone();
    if let Some(fields) = selection.as_object_mut() {
        if fields.get("kind").and_then(Value::as_str) == Some("selected") {
            fields.remove("kind");
        }
    }
    let (_, held, picks) = input_picks(&selection, feature, plan).ok()?;
    let producers = picks
        .iter()
        .map(|pick| {
            super::ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[])
                .ok()?;
            named_feature(pick).filter(|_| pick.get("witness").is_none())
        })
        .collect::<Option<Vec<_>>>()?;
    let several = producers
        .iter()
        .filter_map(|producer| plan.target_producers.get(*producer))
        .map(Vec::len)
        .find(|made| *made > 1)?;
    Some(
        match_changed(&producers, changed, feature, held, plan).map_err(|why| {
            format!("its target body is named by a feature that made {several} bodies, and {why}")
        }),
    )
}

fn match_changed(
    producers: &[&str],
    changed: &Result<Vec<String>, String>,
    feature: &str,
    held: &[Value],
    plan: &Plan,
) -> Result<Option<Vec<String>>, String> {
    let changed = changed.as_ref().map_err(Clone::clone)?;
    if producers.len() > MAX_MATCHED_PRODUCERS {
        return Err(format!(
            "at most {MAX_MATCHED_PRODUCERS} targets can be matched to their bodies"
        ));
    }
    if producers.len() != changed.len() {
        return Err(format!(
            "its targets name {} bodies while the stored states show {} changed by this step",
            producers.len(),
            changed.len()
        ));
    }
    if !changed
        .iter()
        .all(|body| held.iter().any(|v| v.as_str() == Some(body)))
    {
        return Err("a body this step changed is not in its input".into());
    }
    let mut candidates = Vec::with_capacity(producers.len());
    for &producer in producers {
        if !comes_earlier(producer, feature, plan) {
            return Err("that feature does not come earlier".into());
        }
        let made = plan
            .target_producers
            .get(producer)
            .ok_or("another feature it names has no stored result")?;
        candidates.push(
            changed
                .iter()
                .enumerate()
                .filter(|(_, body)| made.contains(body))
                .map(|(at, _)| at)
                .collect::<Vec<_>>(),
        );
    }
    let mut taken = vec![None; changed.len()];
    for pick in 0..candidates.len() {
        if !assign(
            pick,
            &candidates,
            &mut vec![false; changed.len()],
            &mut taken,
        ) {
            return Err("the bodies this step changed are not the ones its targets name".into());
        }
    }
    Ok((changed.len() != held.len()).then(|| changed.clone()))
}

/// One augmenting path of a bipartite matching: gives `pick` a body, moving earlier picks to
/// other bodies of their own where needed.
fn assign(
    pick: usize,
    candidates: &[Vec<usize>],
    tried: &mut [bool],
    taken: &mut [Option<usize>],
) -> bool {
    for &body in candidates.get(pick).map(Vec::as_slice).unwrap_or_default() {
        if tried
            .get_mut(body)
            .is_none_or(|seen| std::mem::replace(seen, true))
        {
            continue;
        }
        let free = match taken.get(body).copied().flatten() {
            None => true,
            Some(other) => assign(other, candidates, tried, taken),
        };
        if free {
            if let Some(slot) = taken.get_mut(body) {
                *slot = Some(pick);
            }
            return true;
        }
    }
    false
}

/// Admits the one source record that lists the bodies of a selection, beside picks that name each
/// of them. Any other record statement is refused.
fn one_source_record(selection: &Value) -> Result<(), String> {
    let Some(records) = selection.get("native").filter(|v| super::ops::stated(v)) else {
        return Ok(());
    };
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named") {
        return Err("its body selection states only a source record, which is not read".into());
    }
    match records.as_array().map(Vec::as_slice) {
        Some([Value::String(record)]) if !record.trim().is_empty() => Ok(()),
        _ => Err("its body selection does not state exactly one source record".into()),
    }
}

/// The consumer's one input state with its bodies, and the named picks of a selection at it.
fn input_picks<'a>(
    value: &'a Value,
    feature: &str,
    plan: &'a Plan,
) -> Result<(&'a Value, &'a [Value], &'a [Value]), String> {
    super::ops::refuse_stated(value, &["at", "picks", "native"], &[])?;
    one_source_record(value)?;
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| super::implicit_input_of(s, feature));
    let state = states.next().ok_or("its input topology is missing")?;
    if states.next().is_some() {
        return Err("its input topology is ambiguous".into());
    }
    if !value
        .get("at")
        .is_some_and(|at| super::json::at_input(at, super::json::state_input_after(state)))
    {
        return Err("its body selection is not at its input state".into());
    }
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .filter(|v| v.len() <= 10_000)
        .ok_or("its input bodies are missing")?;
    if value.pointer("/picks/kind").and_then(Value::as_str) != Some("named") {
        return Err("its body picks are not resolved".into());
    }
    let picks = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .ok_or("its body picks are missing")?;
    check_count(picks)?;
    Ok((state, held.as_slice(), picks.as_slice()))
}

fn check_count(picks: &[Value]) -> Result<(), String> {
    match picks.len() {
        0 => Err("its body selection is empty".into()),
        1..=10_000 => Ok(()),
        _ => Err("its body selection holds more than 10000 picks".into()),
    }
}

/// Whether a pick names a body only by the source's own id.
fn is_unread(pick: &Value) -> bool {
    pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
        && ["resolved", "witness", "context", "domain"]
            .iter()
            .all(|key| !pick.get(*key).is_some_and(super::ops::stated))
        && pick.get("native").is_some_and(super::ops::stated)
}

/// Whether an operation removes picked bodies, at least one of which the source leaves unread.
pub(super) fn removes_an_unread_body(operation: &Value) -> bool {
    kind(operation) == Some("delete_bodies")
        && operation
            .pointer("/value/bodies/picks/value")
            .and_then(Value::as_array)
            .is_some_and(|picks| picks.iter().any(is_unread))
}

/// The bodies a removal took out of the model, when its picks name as many different bodies and
/// say nothing else about them. A pick then can only be one of these, and their order is of no
/// use to a removal.
fn removed_as_picked<'a>(value: &Value, feature: &str, plan: &'a Plan) -> Option<&'a [String]> {
    let removed = plan.removed_bodies.get(feature)?;
    let (_, held, picks) = input_picks(value, feature, plan).ok()?;
    let distinct: BTreeSet<String> = picks
        .iter()
        .filter(|pick| is_unread(pick))
        .filter_map(|pick| pick.get("native").map(Value::to_string))
        .collect();
    (distinct.len() == picks.len()
        && picks.len() == removed.len()
        && removed
            .iter()
            .all(|id| held.iter().any(|body| body.as_str() == Some(id))))
    .then_some(removed.as_slice())
}

/// Resolve operands against the consumer's exact stored evaluation. Native text is
/// provenance; only resolved topology or an edge/face witness can prove ownership.
/// Each pick must lead to one body, in however many entries it resolves to.
pub(super) fn input_bodies(
    value: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<Vec<String>, String> {
    picked_bodies(value, feature, plan, false)
}

/// [`input_bodies`] for an operand that takes a list of bodies: one pick may name several.
pub(super) fn input_body_list(
    value: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<Vec<String>, String> {
    picked_bodies(value, feature, plan, true)
}

const NATIVE_UNRESOLVED: &str = "a native body reference is not supported yet: its body is not resolved in this feature's earlier input evaluation; provide a resolved input body or face/edge witness";

const ABSENT: &str = "its body pick names a body that this step's input does not hold";

/// The picked bodies: as the picks resolve, or else as the states around the step prove them.
fn picked_bodies(
    value: &Value,
    feature: &str,
    plan: &Plan,
    list: bool,
) -> Result<Vec<String>, String> {
    resolved_bodies(value, feature, plan, list).or_else(|reason| {
        // Only a move is settled where a pick states a body its input does not hold.
        if reason != NATIVE_UNRESOLVED && !(reason == ABSENT && moves_bodies(feature, plan)) {
            return Err(reason);
        }
        match touched::proven(value, feature, plan) {
            Some(proof) => proof.map_err(|missing| format!("{reason}; {missing}")),
            None => Err(reason),
        }
    })
}

fn moves_bodies(feature: &str, plan: &Plan) -> bool {
    plan.features
        .get(feature)
        .and_then(|row| row.pointer("/definition/operation"))
        .and_then(kind)
        == Some("transform_bodies")
}

/// The picked bodies in the order the selection states them.
fn resolved_bodies(
    value: &Value,
    feature: &str,
    plan: &Plan,
    list: bool,
) -> Result<Vec<String>, String> {
    let (row, held, picks) = input_picks(value, feature, plan)?;
    let state = plan.whole(row);
    let state: &Value = &state;
    let refusal = NATIVE_UNRESOLVED;
    let mut bodies = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |body: &str| {
        if seen.insert(body.to_owned()) {
            bodies.push(body.to_owned());
        }
    };
    let mut repeats = Repeats::default();
    for stated in picks {
        let pick = without_alias(stated, picks);
        let pick = pick.as_ref();
        super::ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[])?;
        // An instance pick stays one even where it states nothing further.
        if ["context", "domain"]
            .iter()
            .any(|key| pick.get(*key).is_some_and(|value| !value.is_null()))
        {
            return Err("body instances are not supported yet".into());
        }
        if let Some(producer) = named_feature(pick).filter(|_| pick.get("witness").is_none()) {
            // A producer that made no new body can still state one body as its result.
            let body = match feature_body(producer, feature, held, plan) {
                Ok(body) => body.to_owned(),
                Err(why) => result_body(pick, feature, plan)
                    .filter(|body| held.iter().any(|v| v.as_str() == Some(body.as_str())))
                    .ok_or(why)?,
            };
            repeats.repeats(pick, &body)?;
            add(&body);
            continue;
        }
        let resolved = pick.get("resolved").and_then(Value::as_array);
        let entity = match resolved.map(Vec::as_slice) {
            Some([entity]) => Some(entity),
            Some(several) => {
                let found = entries::bodies(several, state, held)?;
                if found.len() > 1 && !list {
                    return Err(format!(
                        "its body pick resolves to {} different bodies where one is expected; this is not supported yet",
                        found.len()
                    ));
                }
                for body in found {
                    repeats.repeats(pick, body)?;
                    add(body);
                }
                continue;
            }
            None => pick.get("target"),
        }
        .ok_or(refusal)?;
        let mut body = (kind(entity) == Some("body"))
            .then(|| payload(entity).as_str())
            .flatten()
            .filter(|id| held.iter().any(|v| v.as_str() == Some(id)));
        if kind(entity) == Some("native")
            && pick.pointer("/native/codec").and_then(Value::as_str) == Some("onshape")
            && entity.pointer("/value/within/kind").and_then(Value::as_str) != Some("feature")
        {
            return Err("its native body has no proved producer; an explicit producer contradicts stored topology or remains unresolved".into());
        }
        // A native pick names the body by the source's own id in the input state's names.
        if body.is_none() && kind(entity) == Some("native") {
            if let Some(native) = pick.get("native").filter(|name| !name.is_null()) {
                let named: Vec<&str> = state
                    .get("entity_names")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|row| {
                        row.pointer("/entity/kind").and_then(Value::as_str) == Some("body")
                            && row.get("native") == Some(native)
                    })
                    .filter_map(|row| row.pointer("/entity/value").and_then(Value::as_str))
                    .filter(|id| held.iter().any(|v| v.as_str() == Some(id)))
                    .collect();
                if let [id] = named.as_slice() {
                    body = Some(*id);
                }
            }
        }
        if body.is_none() && kind(entity) == Some("face") {
            body = sole_owner(state, Some(payload(entity)));
        }
        if body.is_none() {
            let face_selection =
                json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
            if let Ok(faces) = super::extent::plan_input_faces(&face_selection, feature, plan) {
                body = faces
                    .pointer("/value/faces/0")
                    .and_then(|face| sole_owner(state, Some(face)));
            }
        }
        if body.is_none() {
            let edges = state
                .get("edges")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if let Ok(edge) = super::ops::resolve_blend_edge(pick, state, edges) {
                body = entries::edge_body(edge, state);
            }
        }
        let Some(body) = body.filter(|id| held.iter().any(|v| v.as_str() == Some(id))) else {
            return Err(if kind(entity) == Some("body") {
                ABSENT.into()
            } else {
                refusal.into()
            });
        };
        let mut producers: Vec<String> = entity
            .pointer("/value/within/value")
            .and_then(Value::as_str)
            .map(|id| vec![id.to_owned()])
            .unwrap_or_default();
        if feature.starts_with("onshape:") {
            if let Some(operations) = plan.features.get(feature)
                .and_then(|row| row.pointer("/definition/operation/value/source_settings/onshape:dependency_operation_ids/value"))
                .and_then(Value::as_array)
            {
                for operation in operations.iter().take(10_000) {
                    if let Some((native, _)) = operation.pointer("/value/value").and_then(Value::as_str).and_then(|op| op.rsplit_once('.')) {
                        let id = format!("onshape:model:feature#{}", cadmpeg_ir::ids::IdentityKey::encode_key_text(native));
                        if plan.features.get(&id).is_some_and(|row| !super::timeline::independent_group_feature(row)) {
                            if !plan.creation_proofs.contains(body) {
                                return Err("its explicit producer contradicts stored topology: the body's creation transition is ambiguous".into());
                            }
                            producers.push(id);
                        }
                    }
                }
            }
        }
        for producer in producers {
            if let (Some(created), Some(current)) =
                (plan.positions.get(&producer), plan.positions.get(feature))
            {
                // Other programs' states can leave out bodies a step doesn't touch.
                if feature.starts_with("onshape:")
                    && plan.input_topologies.iter().any(|earlier| {
                        text(earlier, "input_of")
                            .and_then(|id| plan.positions.get(id))
                            .is_some_and(|position| position > created && position < current)
                            && earlier
                                .get("bodies")
                                .and_then(Value::as_array)
                                .is_some_and(|held| {
                                    !held.iter().any(|id| id.as_str() == Some(body))
                                })
                    })
                {
                    return Err("its explicit producer contradicts stored topology: the body disappeared before this input".into());
                }
            }
        }
        repeats.repeats(pick, body)?;
        add(body);
    }
    Ok(bodies)
}

/// The body the stored result of the pick's producer states, when it states exactly one.
fn result_body(pick: &Value, feature: &str, plan: &Plan) -> Option<String> {
    let one = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
    producer_bodies(&one, feature, plan)?
        .pointer("/picks/value/0/resolved/0/value")?
        .as_str()
        .map(str::to_owned)
}

/// The one body every ownership row of `face` names.
fn sole_owner<'a>(state: &'a Value, face: Option<&Value>) -> Option<&'a str> {
    let mut owners = state
        .get("face_owners")?
        .as_array()?
        .iter()
        .filter(|row| row.get("face") == face)
        .filter_map(|row| text(row, "body"));
    let first = owners.next()?;
    owners.all(|owner| owner == first).then_some(first)
}

/// A reused native identity or a snapshot gap cannot establish a created body.
pub(super) fn body_creation_producer(body: &str, plan: &Plan, states: &[Value]) -> Option<String> {
    let mut absent = None;
    for state in states {
        let Some(position) = text(state, "input_of").and_then(|id| plan.positions.get(id)) else {
            continue;
        };
        let Some(bodies) = state.get("bodies").and_then(Value::as_array) else {
            continue;
        };
        if !bodies.iter().any(|id| id.as_str() == Some(body)) {
            absent = Some(*position);
            continue;
        }
        let start = absent?;
        let count = position.checked_sub(start)?;
        let candidates: Vec<_> = plan
            .order
            .members
            .iter()
            .skip(start)
            .take(count)
            .filter(|id| {
                plan.features.get(*id).is_some_and(|feature| {
                    !super::timeline::independent_group_feature(feature)
                        && feature
                            .pointer("/definition/operation/kind")
                            .and_then(Value::as_str)
                            != Some("datum")
                })
            })
            .collect();
        return match candidates.as_slice() {
            [producer] => Some((*producer).clone()),
            _ => None,
        };
    }
    None
}

pub(super) fn selection(value: Option<&Value>) -> Result<Vec<String>, String> {
    named(value, "body")
}
fn named(value: Option<&Value>, expected: &str) -> Result<Vec<String>, String> {
    named_with_resolved_native(value, expected, false, None, false)
}

const AMBIGUOUS_REPEAT: &str =
    "its body selection is ambiguous: a named body resolves to a different body";

/// The body identities picked so far by an operand that is a set, so several picks of
/// one body count once. Every pick is checked on its own before it is recorded here.
#[derive(Default)]
struct Repeats(BTreeMap<String, bool>);

impl Repeats {
    /// Whether an earlier pick already named `id`. A repeat is refused when any of its
    /// picks names one body and resolves to another.
    fn repeats(&mut self, pick: &Value, id: &str) -> Result<bool, String> {
        let other = pick.pointer("/target/kind").and_then(Value::as_str) == Some("body")
            && pick.pointer("/target/value").and_then(Value::as_str) != Some(id);
        match self.0.entry(id.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(other);
                Ok(false)
            }
            Entry::Occupied(entry) if other || *entry.get() => Err(AMBIGUOUS_REPEAT.into()),
            Entry::Occupied(_) => Ok(true),
        }
    }
}

/// The decoder marks a pick it proved to repeat another pick's entity. In a set the mark
/// adds nothing, so it is dropped when that other pick is in the same list.
pub(super) fn without_alias<'a>(pick: &'a Value, picks: &[Value]) -> Cow<'a, Value> {
    let proven = pick.get("resolution") == Some(&json!({"kind":"alias"}))
        && pick.get("resolved").is_some_and(|resolved| {
            picks.iter().any(|other| {
                other.get("resolution").is_none() && other.get("resolved") == Some(resolved)
            })
        });
    if !proven {
        return Cow::Borrowed(pick);
    }
    let mut pick = pick.clone();
    if let Some(fields) = pick.as_object_mut() {
        fields.remove("resolution");
    }
    Cow::Owned(pick)
}

/// Read a selection with the typed reader. It refuses a pick stated twice in one list,
/// so for an operand that is a set, `each` pick is read on its own.
pub(super) fn readable(selection: &Value, each: bool) -> Result<(), String> {
    let read = |value: Value| {
        serde_json::from_value::<cadmpeg_ir::design::selection::OrderedSelection>(value)
            .map(drop)
            .map_err(|error| format!("its body selection is not completely readable: {error}"))
    };
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| each && (2..=10_000).contains(&picks.len()));
    let Some(picks) = picks else {
        return read(selection.clone());
    };
    let mut empty = selection.clone();
    if let Some(list) = empty.pointer_mut("/picks/value") {
        *list = json!([]);
    }
    for pick in picks {
        let mut single = empty.clone();
        if let Some(list) = single.pointer_mut("/picks/value") {
            *list = json!([pick]);
        }
        read(single)?;
    }
    Ok(())
}
fn named_with_resolved_native(
    value: Option<&Value>,
    expected: &str,
    allow_native: bool,
    input_after: Option<&str>,
    set_of_bodies: bool,
) -> Result<Vec<String>, String> {
    let value = value.ok_or("its body selection is missing")?;
    if value.as_object().is_none_or(|fields| {
        fields
            .keys()
            .any(|key| !matches!(key.as_str(), "at" | "picks"))
    }) {
        return Err("body selection options are not supported yet".into());
    }
    if !value
        .get("at")
        .is_some_and(|at| super::json::at_input(at, input_after))
        || value.get("native").is_some()
    {
        return Err("its body selection is not at its input state".into());
    }
    // Preserve a plain-language duplicate reason even when the typed selection
    // reader rejects repeated resolved identities before projection can inspect them.
    if let Some(picks) = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| !set_of_bodies && picks.len() <= 10_000)
    {
        let mut seen = BTreeSet::new();
        for pick in picks {
            if let Some(resolved) = pick
                .get("resolved")
                .and_then(Value::as_array)
                .filter(|rows| rows.len() == 1)
            {
                for target in resolved
                    .iter()
                    .filter(|target| kind(target) == Some(expected))
                {
                    if let Some(id) = payload(target).as_str() {
                        if !seen.insert(id) {
                            return Err("its body selection repeats a body".into());
                        }
                    }
                }
            }
        }
    }
    readable(value, set_of_bodies)?;
    let picks = value.get("picks").ok_or("its body picks are missing")?;
    if value
        .get("at")
        .and_then(Value::as_object)
        .is_none_or(|v| v.len() != 1)
        || picks.as_object().is_none_or(|v| v.len() != 2)
        || kind(picks) != Some("named")
    {
        return Err("its body picks are not resolved".into());
    }
    let picks = payload(picks)
        .as_array()
        .ok_or("its body picks are missing")?;
    check_count(picks)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut repeats = Repeats::default();
    for stated in picks {
        let pick = if set_of_bodies {
            without_alias(stated, picks)
        } else {
            Cow::Borrowed(stated)
        };
        let pick = pick.as_ref();
        let target = pick.get("target").ok_or("its body target is missing")?;
        // The source's own name for a pick sits beside it on a body pick. It is provenance: the
        // resolved identity alone binds the pick. Cached geometry is allowed on native face picks
        // only, whose caller proves the face is in the input state and compares the two: nothing
        // here compares a body with its witness.
        let known: &[&str] = match (allow_native && kind(target) == Some("native"), expected) {
            (true, "face") => &["target", "resolved", "native", "witness"],
            (true, _) | (false, "body") => &["target", "resolved", "native"],
            (false, _) => &["target", "resolved"],
        };
        super::ops::refuse_stated(pick, known, &[])?;
        if kind(target) == Some("native") && !(allow_native && pick.get("resolved").is_some()) {
            return Err(format!(
                "a native {expected} reference is not supported yet"
            ));
        }
        let identities: Vec<&Value> = if let Some(resolved) = pick.get("resolved") {
            resolved
                .as_array()
                .filter(|rows| !rows.is_empty() && rows.len() <= 256)
                .ok_or("its selection identities are malformed")?
                .iter()
                .collect()
        } else {
            vec![target]
        };
        if set_of_bodies && identities.len() != 1 {
            return Err("its selection must resolve to one identity per pick".into());
        }
        // One pick that states a body twice is malformed.
        let mut within = BTreeSet::new();
        for identity in identities {
            if kind(identity) != Some(expected) {
                return Err("its selection resolves to another topology kind".into());
            }
            let id = payload(identity)
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("its body identity is missing")?;
            if !within.insert(id) {
                return Err("its body selection repeats a body".into());
            }
            if set_of_bodies {
                if repeats.repeats(pick, id)? {
                    continue;
                }
            } else if !seen.insert(id.to_owned()) {
                return Err("its body selection repeats a body".into());
            }
            out.push(id.to_owned());
        }
    }
    Ok(out)
}

/// A producer target with a resolved topology identity. The caller still proves
/// that identity belongs to the selected state.
pub(super) fn topology_target(target: &Value, expected: &str) -> bool {
    kind(target) == Some("feature_result")
        || (kind(target) == Some("entity")
            && target.pointer("/value/kind").and_then(Value::as_str) == Some("generated")
            && target.pointer("/value/value/kind").and_then(Value::as_str) == Some(expected))
}

// Resolved topology identifies the operand; the target may name its producer.
fn selection_kind(pick: &Value) -> Option<&Value> {
    match pick.get("resolved") {
        Some(value) => {
            let [entity] = value.as_array()?.as_slice() else {
                return None;
            };
            entity.get("kind")
        }
        None => pick.pointer("/target/kind"),
    }
}

/// Consume the understood Inventor control before any unread-options handling.
fn normalize_inventor_options(operation: &Value) -> Result<Value, String> {
    let mut result = operation.clone();
    let Some(control) = payload(operation).pointer("/native_options/inventor:property_6_boolean")
    else {
        return Ok(result);
    };
    let refusal = "its Inventor split side control is not supported yet";
    if kind(operation) != Some("split")
        || payload(operation)
            .pointer("/mode/kind")
            .and_then(Value::as_str)
            != Some("by_tools")
    {
        return Err(refusal.into());
    }
    let flag = [false, true]
        .into_iter()
        .find(|flag| control == &json!({"kind":"bool","value":{"kind":"literal","value":flag}}))
        .ok_or(refusal)?;
    let kept = payload(operation)
        .pointer("/mode/kept")
        .ok_or("its Inventor split kept pieces are not stated")?;
    match kind(kept) {
        Some("all") => {}
        Some("side") => {
            let side = kept
                .pointer("/value/side/value")
                .and_then(Value::as_bool)
                .filter(|_| {
                    kept.pointer("/value/side/kind").and_then(Value::as_str) == Some("literal")
                })
                .ok_or(refusal)?;
            if side == flag {
                return Err("its Inventor split Boolean contradicts the stated kept side".into());
            }
        }
        _ => return Err(refusal.into()),
    }
    if let Some(options) = result
        .pointer_mut("/value/native_options")
        .and_then(Value::as_object_mut)
    {
        options.remove("inventor:property_6_boolean");
    }
    Ok(result)
}

/// [`normalize`], also taking a body split with native options or source settings that are not
/// read. Its row names them in `unread_options`, and a writer keeps the split only when its own
/// check of the result proves which pieces the source kept. Every other form with them is refused.
fn normalize_unread(operation: &Value) -> Result<Value, String> {
    let names = |key: &str| -> Vec<String> {
        payload(operation)
            .get(key)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            // [`normalize`] reads the setting that extends the tool, and ignores identities.
            .filter(|(name, option)| {
                key == "native_options"
                    || name.as_str() != EXTEND_TOOL && !dependency_identities(name, option)
            })
            .map(|(name, _)| name.clone())
            .collect()
    };
    let options = names("native_options");
    let settings = names("source_settings");
    // [`normalize`] reads the Inventor side control itself.
    let inventor = options
        .iter()
        .any(|name| name == "inventor:property_6_boolean");
    if kind(operation) != Some("split") || inventor || (options.is_empty() && settings.is_empty()) {
        return normalize(operation);
    }
    let refusal = || match settings.first() {
        Some(name) if options.is_empty() => {
            format!("split source_settings is not supported yet: {name}")
        }
        _ => "split native_options is not supported yet".to_owned(),
    };
    let mut stated = operation.clone();
    for (key, unread) in [("native_options", &options), ("source_settings", &settings)] {
        if let Some(fields) = stated
            .pointer_mut(&format!("/value/{key}"))
            .and_then(Value::as_object_mut)
        {
            fields.retain(|name, _| !unread.contains(name));
        }
    }
    let mut row = normalize(&stated).map_err(|_| refusal())?;
    if kind(&row) != Some("split_body")
        || row.pointer("/value/tool/kind").and_then(Value::as_str) == Some("sketch")
    {
        return Err(refusal());
    }
    let unread: Vec<String> = options.iter().chain(&settings).cloned().collect();
    row.get_mut("value")
        .and_then(Value::as_object_mut)
        .ok_or_else(refusal)?
        .insert("unread_options".into(), json!(unread));
    Ok(row)
}

/// Whether a split states no native options or source settings. One that does is left to the
/// rules for unread options.
fn states_no_options(value: &Value) -> bool {
    ["native_options", "source_settings"].iter().all(|key| {
        value
            .get(*key)
            .and_then(Value::as_object)
            .is_some_and(serde_json::Map::is_empty)
    })
}

/// The first pick of a selection.
fn first_pick(selection: Option<&Value>) -> Option<&Value> {
    selection?.pointer("/picks/value")?.as_array()?.first()
}

/// A selection of input entities without its source record names, which are provenance.
fn input_selection(selection: Option<&Value>) -> Result<Value, String> {
    let selection = selection.ok_or("its selection is missing")?;
    super::ops::refuse_stated(selection, &["at", "picks", "native"], &[])?;
    Ok(json!({"at":selection.get("at"),"picks":selection.get("picks")}))
}

/// Whether a split of bodies states its tools but neither how they meet the bodies nor which
/// pieces it keeps, as a SolidWorks Split and a surface cut do.
fn leaves_result_unstated(value: &Value) -> bool {
    let Some(mode) = value
        .get("mode")
        .filter(|mode| kind(mode) == Some("by_tools") && states_no_options(value))
    else {
        return false;
    };
    let tools = mode.get("tools").unwrap_or(&Value::Null);
    mode.get("kept").is_none()
        && mode.get("method").is_none()
        && match kind(tools) {
            Some("plane") => true,
            Some("geometry") => tools.get("extend").is_none(),
            _ => false,
        }
        && first_pick(mode.get("targets"))
            .and_then(selection_kind)
            .and_then(Value::as_str)
            != Some("face")
}

/// A split of one body by one tool whose result only the stored states show. The row names the
/// body and the tool; `kept` tells the mapper to read the pieces from the state after the step.
fn cut_by_stored_result(
    value: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Projection {
    let mode = value.get("mode").ok_or("its split mode is missing")?;
    if first_pick(mode.get("targets")).is_none() {
        return Err("the source does not state which bodies it cuts".into());
    }
    let bodies = input_bodies(&input_selection(mode.get("targets"))?, feature, plan)?;
    let [body] = bodies.as_slice() else {
        return Err("splitting several bodies at once is not supported yet".into());
    };
    let state = super::split::input_state(feature, plan)?.ok_or("its input topology is missing")?;
    let tools = mode.get("tools").ok_or("its splitting tools are missing")?;
    let (tool, used) = cutting_tool(tools, feature, plan, sketches)?;
    Ok((
        json!({"kind":"split_body","value":{
            "targets":{"kind":"historical","value":{"state":state.get("id"),"bodies":[body]}},
            "tool":tool,"kept":{"kind":"stored_result"}}}),
        used,
    ))
}

/// The one plane, planar sketch or input face that cuts, with the features it depends on.
fn cutting_tool(
    tools: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<(Value, Vec<String>), String> {
    let selection = if kind(tools) == Some("plane") {
        coincident_pick(tools)?
    } else {
        tools
            .get("tools")
            .ok_or("its splitting selection is missing")?
    };
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| !picks.is_empty())
        .ok_or("the source does not state what cuts the body")?;
    let [pick] = picks.as_slice() else {
        let all = |expected: &str| {
            picks
                .iter()
                .all(|pick| pick.pointer("/target/kind").and_then(Value::as_str) == Some(expected))
        };
        return Err(if all("datum") {
            "multiple splitting datum planes are not supported yet"
        } else if all("sketch") {
            "multiple splitting sketches are not supported yet"
        } else {
            "cutting a body with several faces or planes at once is not supported yet"
        }
        .into());
    };
    let input = input_selection(Some(selection))?;
    let target = pick.get("target").unwrap_or(&Value::Null);
    match kind(target) {
        Some("datum") => {
            super::ops::refuse_stated(pick, &["target", "native"], &[])?;
            super::ops::refuse_stated(
                payload(target),
                &["feature"],
                &[("part", "one part of a datum as its cutting plane")],
            )?;
            let id = text(payload(target), "feature")
                .ok_or("its splitting datum identity is missing")?;
            let datum = plan
                .features
                .get(id)
                .ok_or("its splitting datum is missing")?;
            if datum
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                != Some("datum")
            {
                return Err("its splitting feature is not a datum plane".into());
            }
            if !matches!(
                (plan.positions.get(id), plan.positions.get(feature)),
                (Some(datum), Some(split)) if datum < split
            ) {
                return Err("its splitting plane does not come before it".into());
            }
            Ok((
                json!({"kind":"plane","value":{"plane":id}}),
                vec![id.to_owned()],
            ))
        }
        Some("sketch") => {
            super::ops::refuse_stated(pick, &["target", "native"], &[])?;
            let sketch = payload(target)
                .as_str()
                .ok_or("its splitting sketch is not resolved")?;
            let carrier = super::ops::carrier(sketch, feature, plan, sketches)?;
            Ok((
                json!({"kind":"sketch","value":sketch}),
                vec![carrier.to_owned()],
            ))
        }
        _ => {
            let faces = super::extent::input_faces(&input, feature, &plan.input_topologies)
                .map_err(|_| {
                    "its splitting face is not resolved to one face of the state before it; this is not supported yet"
                        .to_owned()
                })?;
            Ok((json!({"kind":"faces","value":faces}), Vec::new()))
        }
    }
}

/// The selection a plane construction lies on, when that alone is the construction.
fn coincident_pick(construction: &Value) -> Result<&Value, String> {
    let refusal = "its splitting plane is not one stated datum plane; this is not supported yet";
    let empty = |key: &str| {
        construction.get(key).is_none_or(|v| {
            v.as_array().is_some_and(Vec::is_empty)
                || v.as_object().is_some_and(serde_json::Map::is_empty)
        })
    };
    if construction.get("solution").is_some()
        || construction.get("mode").is_some()
        || !empty("after")
        || !empty("resolved_in")
    {
        return Err(refusal.into());
    }
    let Some([input]) = construction
        .get("inputs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err(refusal.into());
    };
    super::ops::refuse_stated(input, &["role", "reference"], &[])?;
    if input.get("role") != Some(&json!({"subject":"whole","relation":{"kind":"coincident"}})) {
        return Err(refusal.into());
    }
    input
        .get("reference")
        .filter(|reference| kind(reference) == Some("picks"))
        .map(payload)
        .ok_or_else(|| refusal.into())
}

/// Whether a split projects a sketch onto input faces along the sketch's normal and keeps every
/// piece, as a SolidWorks projected split line does.
fn projects_a_sketch(value: &Value) -> bool {
    let Some(mode) = value
        .get("mode")
        .filter(|mode| kind(mode) == Some("by_tools") && states_no_options(value))
    else {
        return false;
    };
    let tools = mode.get("tools").unwrap_or(&Value::Null);
    mode.get("kept")
        .is_some_and(|kept| kind(kept) == Some("all") && payload(kept).get("form").is_none())
        && mode.get("method") == Some(&json!({"kind":"project","value":{"kind":"sketch_normal"}}))
        && kind(tools) == Some("geometry")
        && tools.get("extend").is_none()
        && first_pick(mode.get("targets"))
            .and_then(selection_kind)
            .and_then(Value::as_str)
            == Some("face")
        && first_pick(tools.get("tools"))
            .and_then(|pick| pick.pointer("/target/kind"))
            .and_then(Value::as_str)
            == Some("sketch")
}

/// A projected split line as a face split by its sketch. The source does not state whether it
/// projects one way or both. That changes nothing on a flat face, which the projection meets
/// once; `flat_targets` tells the mapper whether every target is one. Operands that are not
/// resolved are handed on: the mapper leaves the step out with its reason.
fn projected_split_line(
    value: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Projection {
    let mode = value.get("mode").ok_or("its split mode is missing")?;
    let targets = input_selection(mode.get("targets"))
        .and_then(|picks| super::extent::input_faces(&picks, feature, &plan.input_topologies));
    let state = super::split::input_state(feature, plan).ok().flatten();
    let geometry = state
        .as_deref()
        .and_then(|state| state.get("face_geometry"))
        .and_then(Value::as_array);
    let flat = targets
        .as_ref()
        .ok()
        .and_then(|targets| targets.pointer("/value/faces"))
        .and_then(Value::as_array)
        .is_some_and(|faces| {
            faces.iter().all(|face| {
                geometry
                    .and_then(|rows| rows.iter().find(|row| row.get("face") == Some(face)))
                    .and_then(|row| row.get("surface"))
                    .and_then(kind)
                    == Some("plane")
            })
        });
    let picks = mode
        .pointer("/tools/tools/picks/value")
        .and_then(Value::as_array)
        .map(Vec::as_slice);
    let sketch = match picks {
        Some([pick]) => pick
            .pointer("/target/value")
            .and_then(Value::as_str)
            .and_then(|sketch| {
                let carrier = super::ops::carrier(sketch, feature, plan, sketches).ok()?;
                Some((sketch, carrier.to_owned()))
            }),
        _ => None,
    };
    let (path, used) = match sketch {
        Some((sketch, carrier)) => (json!({"kind":"sketch","value":sketch}), vec![carrier]),
        None => (json!({"kind":"unresolved"}), Vec::new()),
    };
    Ok((
        json!({"kind":"split_face","value":{
            "targets":targets.unwrap_or_else(|_| json!({"kind":"unresolved"})),
            "tool":{"kind":"path","value":path},
            "method":{"kind":"sketch_projection","flat_targets":flat}}}),
        used,
    ))
}

fn normalize(operation: &Value) -> Result<Value, String> {
    let inventor = payload(operation)
        .pointer("/native_options/inventor:property_6_boolean")
        .is_some();
    let operation = normalize_inventor_options(operation)?;
    let value = payload(&operation);
    // Split replay does not prove kept-side semantics. The writer uses stored
    // vertices only to name both pieces; that is not a rebuilt-result check.
    // Keep opaque options refused even when their values look like typed facts.
    let by_plane = kind(&operation) == Some("split")
        && value.pointer("/mode/tools/kind").and_then(Value::as_str) == Some("plane");
    for key in ["native_options", "source_settings"] {
        let options = value
            .get(key)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("split {key} is not supported yet"))?;
        // A split takes a setting only when its meaning is known. A Boolean's other source
        // settings have no design effect, so whatever they hold is ignored.
        if let Some((name, _)) = options.iter().find(|(name, option)| {
            if key == "native_options" {
                return true;
            }
            if name.as_str() == EXTEND_TOOL {
                return !(by_plane && extends_plane(name, option));
            }
            kind(&operation) == Some("split") && !dependency_identities(name, option)
        }) {
            if key == "source_settings" && name == EXTEND_TOOL {
                return Err(if by_plane {
                    "its \"Extend Splitting Tool\" setting is not supported yet: it is not simply on or off; set it to one of the two in Fusion and convert again"
                } else {
                    "an \"Extend Splitting Tool\" setting stated apart from a splitting tool that is not a plane is not supported yet; split by a construction plane in Fusion and convert again"
                }
                .into());
            }
            return Err(format!("split {key} is not supported yet: {name}"));
        }
    }
    if kind(&operation) == Some("combine") {
        if value.get("new_component").is_some() {
            return Err("a Boolean destination is not supported yet".into());
        }
        let keep = match text(value, "tools_after") {
            Some("kept") => true,
            Some("consumed") => false,
            _ => return Err("its Boolean tool disposition is not supported yet".into()),
        };
        return Ok(
            json!({"kind":"combine","value":{"operands":{"target":value.get("target"),"tools":value.get("tools")},"op":value.get("op").and_then(kind),"keep_tools":keep}}),
        );
    }
    let mode = value.get("mode").ok_or("its split mode is missing")?;
    const PIECES: &str = "its split mode or kept pieces are not supported yet";
    if kind(mode) != Some("by_tools") {
        return Err(PIECES.into());
    }
    // Only a source that keeps every piece, and says what the pieces are, needs no side.
    let pieces = match mode.get("kept") {
        None => None,
        // Inventor states its kept side; the checks below read it.
        Some(_) if inventor => None,
        Some(kept) if kind(kept) == Some("all") => match text(payload(kept), "form") {
            Some("bodies") => Some("split_body"),
            Some("faces") => Some("split_face"),
            _ => return Err(PIECES.into()),
        },
        Some(_) => return Err(PIECES.into()),
    };
    let targets = mode.get("targets").ok_or("its split targets are missing")?;
    let picks = targets
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let target_kind = picks
        .first()
        .and_then(selection_kind)
        .and_then(Value::as_str)
        .or_else(|| {
            (inventor && targets.pointer("/picks/kind").and_then(Value::as_str) == Some("unread"))
                .then_some("native")
        })
        .ok_or("its split target kind is missing")?;
    let label = match (target_kind, pieces) {
        ("native", Some(pieces)) => pieces,
        ("body", None | Some("split_body")) | ("native", None) => "split_body",
        ("feature_result", None) if inventor => "split_body",
        ("face", None | Some("split_face")) => "split_face",
        ("body" | "face", Some(_)) => return Err(PIECES.into()),
        _ => return Err("its split targets are not supported yet".into()),
    };
    if let Some(kept) = mode.get("kept").filter(|_| inventor) {
        let all = kept == &json!({"kind":"all","value":{}})
            || kept == &json!({"kind":"all","value":{"form":"bodies"}});
        let side = [false, true].into_iter().any(|flag| {
            kept == &json!({"kind":"side","value":{"side":{"kind":"literal","value":flag}}})
        });
        if label != "split_body" || !(all || side) {
            return Err("its split kept pieces or piece form are not supported yet".into());
        }
    }
    let tools = mode.get("tools").ok_or("its splitting tools are missing")?;
    if inventor && kind(tools) == Some("plane") {
        let mut construction = tools.clone();
        if let Some(fields) = construction.as_object_mut() {
            fields.remove("kind");
        }
        let id = construction
            .pointer("/inputs/0/reference/value/picks/value/0/target/value/feature")
            .and_then(Value::as_str)
            .ok_or("its splitting datum identity is missing")?;
        let expected = json!({"inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"datum","value":{"feature":id}}}]}}}}],"after":[],"resolved_in":{}});
        // Deserialize and serialize to normalize omitted empty/default construction fields.
        type Plane = cadmpeg_ir::design::construction::Construction<
            cadmpeg_ir::design::construction::kinds::Plane,
        >;
        let canonical = |v: &Value| -> Result<Value, String> {
            let plane: Plane = serde_json::from_value(v.clone())
                .map_err(|_| "its splitting plane construction is not supported yet".to_owned())?;
            serde_json::to_value(plane)
                .map_err(|_| "its splitting plane cannot be represented".to_owned())
        };
        if canonical(&construction)? != canonical(&expected)? {
            return Err("its splitting plane construction is not supported yet".into());
        }
        if mode.get("method") != Some(&json!({"kind":"intersect"})) {
            return Err("its split method is not supported yet".into());
        }
        let mut row = json!({"targets":targets,"tool":{"kind":"plane","value":{"plane":id}},"kept":mode.get("kept")});
        if label == "split_face" {
            if let Some(fields) = row.as_object_mut() {
                fields.insert(
                    "method".into(),
                    json!({"kind":"surface_intersection","extend":false}),
                );
            }
        }
        return Ok(json!({"kind":label,"value":row}));
    }
    if mode
        .get("kept")
        .is_some_and(|kept| kind(kept) == Some("side"))
    {
        return Err("keeping one split side requires a resolved datum plane".into());
    }
    let intersects = mode.get("method") == Some(&json!({"kind":"intersect"}));
    // Fusion states a method for a body split only when a sketch curve is the tool; any other
    // tool crosses the body. A trim states no method either, but not that every piece stays.
    let crosses =
        intersects || (pieces.is_some() && label == "split_body" && mode.get("method").is_none());
    if by_plane {
        // A trim by a plane is stated like a split whose kept side was not read.
        if pieces.is_none() {
            return Err("which pieces its split keeps is not read".into());
        }
        if !crosses {
            return Err("its split method is not supported yet".into());
        }
        let mut mapped = json!({"targets":targets,"tool":split_plane(tools)?});
        if let Some(fields) = mapped.as_object_mut() {
            if label == "split_face" {
                // A plane has no end, so it always cuts as an extended tool does.
                fields.insert(
                    "method".into(),
                    json!({"kind":"surface_intersection","extend":true}),
                );
            }
            // Both pieces stay, so the writer may choose which one keeps the name.
            fields.insert("pieces".into(), json!("all"));
        }
        return Ok(json!({"kind":label,"value":mapped}));
    }
    if kind(tools) != Some("geometry") {
        return Err("its splitting tool is not supported yet".into());
    }
    let selection = tools
        .get("tools")
        .ok_or("its splitting selection is missing")?;
    let tool_picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .ok_or("its splitting tools are not named")?;
    let tool_kind = tool_picks
        .first()
        .and_then(selection_kind)
        .and_then(Value::as_str)
        .ok_or("its splitting tool kind is missing")?;
    let tool = match tool_kind {
        "body" => json!({"kind":"body","value":selection}),
        // An unresolved native tool may be faces: keep it, so the writer names the native
        // reference it cannot resolve instead of an opaque unsupported tool.
        "face" => json!({"kind":"faces","value":selection}),
        "native" if label != "split_face" => json!({"kind":"faces","value":selection}),
        "feature_result" => {
            let planes = named(Some(selection), "feature_result")?;
            if planes.len() != 1 {
                return Err("multiple splitting datum planes are not supported yet".into());
            }
            json!({"kind":"plane","value":{"plane":planes.first()}})
        }
        "sketch_entity" | "edge" if label == "split_face" => {
            json!({"kind":"path","value":selection})
        }
        "native" if label == "split_face" => json!({"kind":"path","value":selection}),
        "sketch" => {
            let sketches = named(Some(selection), "sketch")?;
            if sketches.len() != 1 {
                return Err("multiple splitting sketches are not supported yet".into());
            }
            json!({"kind":"sketch","value":sketches.first()})
        }
        _ if label == "split_face" => json!({"kind":"unsupported"}),
        "sketch_entity" => {
            return Err("splitting a body by sketch curves is not supported yet, only by planes and flat faces; the final shape is kept".into())
        }
        _ => return Err("its splitting tool is not supported yet".into()),
    };
    // A projected split states no extension, so its method is what stops it.
    if !crosses {
        return Err("its split method is not supported yet".into());
    }
    let extend = match tools.get("extend") {
        Some(v) if v == &json!({"kind":"extended"}) => true,
        Some(v) if v == &json!({"kind":"off"}) => false,
        _ => {
            return Err(
                "its \"Extend Splitting Tool\" setting is not supported yet: it is not read as on or off"
                    .into(),
            )
        }
    };
    let mut mapped = json!({"targets":targets,"tool":tool});
    if let Some(fields) = mapped.as_object_mut() {
        if pieces.is_some() {
            fields.insert("pieces".into(), json!("all"));
        } else if let Some(kept) = mode.get("kept") {
            fields.insert("kept".into(), kept.clone());
        }
    }
    if label == "split_face" {
        if let Some(fields) = mapped.as_object_mut() {
            fields.insert(
                "method".into(),
                json!({"kind":"surface_intersection","extend":extend}),
            );
        }
    } else if extend {
        match tool_kind {
            // An extended flat face cuts along its whole plane, so the writer splits by it.
            "face" | "native" => {
                if let Some(fields) = mapped.as_object_mut() {
                    fields.insert("extend".into(), json!(true));
                }
            }
            // A datum plane has no end, so extending it changes nothing.
            "feature_result" => {}
            "body" => return Err(extension_refused("a surface body")),
            "sketch" => return Err(extension_refused("sketch curves")),
            _ => return Err(extension_refused("this tool")),
        }
        // As for a plane tool: a trim states no kept pieces.
        if pieces.is_none() && mode.get("kept").is_none() {
            return Err("which pieces its split keeps is not read".into());
        }
    }
    Ok(json!({"kind":label,"value":mapped}))
}

/// Why a body split by `tool` with "Extend Splitting Tool" on stops.
fn extension_refused(tool: &str) -> String {
    format!("splitting a body by {tool} with \"Extend Splitting Tool\" on is not supported yet, only by planes and flat faces; the final shape is kept")
}

/// Fusion's "Extend Splitting Tool", as cadmpeg names it.
const EXTEND_TOOL: &str = "f3d:extend_splitting_tool";

/// Whether the source setting `name` only says that a plane tool is extended. A plane has no
/// end, so the setting changes nothing there: Fusion splits alike with it on and off.
fn extends_plane(name: &str, option: &Value) -> bool {
    name == EXTEND_TOOL
        && kind(option) == Some("bool")
        && super::json::literal(payload(option)).is_some_and(Value::is_boolean)
}

/// Whether the source setting `name` only lists the identities of the features the split
/// depends on, as cadmpeg states them for Onshape. They say where the operands come from; the
/// stated targets and tool alone decide what is cut.
fn dependency_identities(name: &str, option: &Value) -> bool {
    matches!(
        name,
        "onshape:dependency_feature_ids" | "onshape:dependency_operation_ids"
    ) && kind(option) == Some("list")
        && payload(option)
            .as_array()
            .is_some_and(|items| items.iter().all(|item| kind(item) == Some("text")))
}

/// The tool of a split by one whole plane: a datum feature by its id, or an origin plane of
/// the definition by its frame.
fn split_plane(tools: &Value) -> Result<Value, String> {
    const PLANE: &str = "its splitting plane is not one whole datum or origin plane";
    let mut plane = tools.clone();
    if let Some(pick) = plane
        .pointer_mut("/inputs/0/reference/value/picks/value/0")
        .and_then(Value::as_object_mut)
    {
        // Fusion states the record it read beside the target, which alone names the plane.
        pick.remove("native");
        if pick.get("resolution").is_some_and(|v| !v.is_null()) {
            return Err(PLANE.into());
        }
    }
    let target = super::datum::coincident_target(&plane).ok_or(PLANE)?;
    let value = payload(target);
    let stated = |key: &str| value.get(key).is_some_and(|v| !v.is_null());
    match kind(target) {
        Some("datum") if !stated("part") => {
            Ok(json!({"kind":"plane","value":{"plane":text(value, "feature").ok_or(PLANE)?}}))
        }
        Some("principal") if !stated("container") => {
            let (normal, u) = match text(value, "entity") {
                Some("xy_plane") => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                Some("xz_plane") => ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
                Some("yz_plane") => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                _ => return Err(PLANE.into()),
            };
            Ok(json!({"kind":"plane","value":{"frame":{
                "origin":xyz([0.0; 3]),"normal":xyz(normal),"u_axis":xyz(u)}}}))
        }
        _ => Err(PLANE.into()),
    }
}

/// The resolved construction of the part of a motion that `what` names.
fn resolved<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a Value, String> {
    let value = value.ok_or_else(|| format!("{what} of its body transform is not given"))?;
    if value
        .get("resolved_in")
        .and_then(Value::as_object)
        .is_some_and(|v| !v.is_empty())
    {
        return Err("configured body transforms are not supported yet".into());
    }
    value
        .get("resolved")
        .ok_or_else(|| format!("{what} of its body transform is not resolved"))
}
fn point(value: &Value) -> Result<[f64; 3], String> {
    vector(value)
        .filter(|v| v.iter().all(|n| n.is_finite()))
        .ok_or_else(|| "its body transform has no finite coordinates".into())
}
/// How far a stored matrix entry may be from the value it is checked against.
const MATRIX_TOLERANCE: f64 = 1e-9;

/// The three rows of a stored placement, each its turn and then its translation.
type Placement = [[f64; 4]; 3];

/// A turn: its axis direction and its angle in radians.
type Turn = ([f64; 3], f64);

fn placement(value: &Value) -> Result<Placement, String> {
    let malformed = "its fixed body transform is not a finite 3 by 4 matrix";
    let rows = value.as_array().filter(|rows| rows.len() == 3);
    let mut out = [[0.0; 4]; 3];
    for (row, stated) in out.iter_mut().zip(rows.ok_or(malformed)?) {
        let stated = stated.as_array().filter(|row| row.len() == 4);
        for (entry, stated) in row.iter_mut().zip(stated.ok_or(malformed)?) {
            *entry = stated
                .as_f64()
                .filter(|entry| entry.is_finite())
                .ok_or(malformed)?;
        }
    }
    Ok(out)
}

/// The turn about `direction` through `origin` by `angle`, followed by `translation`.
fn turned(
    origin: [f64; 3],
    direction: [f64; 3],
    angle: f64,
    translation: [f64; 3],
) -> Option<Placement> {
    let [x, y, z] = direction;
    let norm = x.hypot(y).hypot(z);
    if norm == 0.0 || !norm.is_finite() || !angle.is_finite() {
        return None;
    }
    let [x, y, z] = direction.map(|n| n / norm);
    let (sin, cos) = angle.sin_cos();
    let rest = 1.0 - cos;
    let turn = [
        [
            cos + x * x * rest,
            x * y * rest - z * sin,
            x * z * rest + y * sin,
        ],
        [
            y * x * rest + z * sin,
            cos + y * y * rest,
            y * z * rest - x * sin,
        ],
        [
            z * x * rest - y * sin,
            z * y * rest + x * sin,
            cos + z * z * rest,
        ],
    ];
    let mut out = [[0.0; 4]; 3];
    for (((row, [a, b, c]), pivot), moved) in out.iter_mut().zip(turn).zip(origin).zip(translation)
    {
        let [px, py, pz] = origin;
        *row = [a, b, c, moved + pivot - (a * px + b * py + c * pz)];
    }
    Some(out)
}

/// Whether two placements put a body in the same place. Lengths grow with the distance from
/// the origin, so their tolerance does too.
fn same_placement(a: &Placement, b: &Placement) -> bool {
    a.iter().zip(b).all(|([ax, ay, az, at], [bx, by, bz, bt])| {
        [(ax, bx), (ay, by), (az, bz)]
            .iter()
            .all(|(a, b)| (**a - **b).abs() <= MATRIX_TOLERANCE)
            && (at - bt).abs() <= MATRIX_TOLERANCE * at.abs().max(bt.abs()).max(1.0)
    })
}

/// A stored placement as a translation after a turn about an axis through the origin. A
/// matrix that scales, shears or mirrors is no such motion and is refused.
fn fixed_motion(matrix: &Placement) -> Result<([f64; 3], Option<Turn>), String> {
    let [[a, b, c, x], [d, e, f, y], [g, h, i, z]] = *matrix;
    let rows = [[a, b, c], [d, e, f], [g, h, i]];
    let mut others = rows.iter();
    while let Some(row) = others.next() {
        let dot = |other: &[f64; 3]| row.iter().zip(other).map(|(a, b)| a * b).sum::<f64>();
        if (dot(row) - 1.0).abs() > MATRIX_TOLERANCE
            || others
                .clone()
                .any(|other| dot(other).abs() > MATRIX_TOLERANCE)
        {
            return Err("a fixed body transform that scales or shears is not supported yet".into());
        }
    }
    if a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g) < 0.0 {
        return Err("a fixed body transform that mirrors is not supported yet".into());
    }
    let translation = [x, y, z];
    let still = [a - 1.0, b, c, d, e - 1.0, f, g, h, i - 1.0];
    // Below this the turn is the rounding of a matrix that only translates.
    if still.iter().all(|entry| entry.abs() <= 1e-12) {
        return Ok((translation, None));
    }
    let skew = [h - f, c - g, d - b];
    let [sx, sy, sz] = skew;
    let sin = sx.hypot(sy).hypot(sz);
    let cos = a + e + i - 1.0;
    let angle = sin.atan2(cos);
    let axis = if cos >= 0.0 {
        skew
    } else {
        // Near half a turn the skew part vanishes. The symmetric part is then a multiple of
        // the axis times each of its own coordinates: read its longest row.
        let turn = 0.5 * cos;
        let symmetric = [
            [a - turn, 0.5 * (b + d), 0.5 * (c + g)],
            [0.5 * (b + d), e - turn, 0.5 * (f + h)],
            [0.5 * (c + g), 0.5 * (f + h), i - turn],
        ];
        let length = |row: &[f64; 3]| row.iter().map(|n| n * n).sum::<f64>();
        let axis = symmetric
            .into_iter()
            .max_by(|a, b| length(a).total_cmp(&length(b)))
            .unwrap_or(skew);
        let along = axis.iter().zip(skew).map(|(a, b)| a * b).sum::<f64>();
        axis.map(|n| if along < 0.0 { -n } else { n })
    };
    let [x, y, z] = axis;
    let norm = x.hypot(y).hypot(z);
    let axis = axis.map(|n| n / norm);
    if !turned([0.0; 3], axis, angle, translation)
        .is_some_and(|written| same_placement(&written, matrix))
    {
        return Err("the turn of its fixed body transform is not supported yet".into());
    }
    Ok((translation, Some((axis, angle))))
}

fn motion(value: &Value) -> Result<([f64; 3], Option<Value>), String> {
    let (translation, rotation) = stepped_motion(value)?;
    // The stored result of the steps is only a check on them: it never replaces a step.
    if let Some(stated) = value.get("resolved").filter(|stated| !stated.is_null()) {
        let stated = placement(stated)?;
        let turn = rotation.as_ref().map(|turn: &Value| {
            Some((
                turn.get("origin").and_then(vector)?,
                turn.get("direction").and_then(vector)?,
                turn.get("angle").and_then(Value::as_f64)?,
            ))
        });
        let composed = match turn {
            None => turned([0.0; 3], [0.0, 0.0, 1.0], 0.0, translation),
            Some(turn) => turn.and_then(|(origin, direction, angle)| {
                turned(origin, direction, angle, translation)
            }),
        };
        if !composed.is_some_and(|composed| same_placement(&composed, &stated)) {
            return Err(
                "its body transform steps and their stored result disagree, which is not supported yet"
                    .into(),
            );
        }
    }
    Ok((translation, rotation))
}

/// The motion the steps state, one after another.
fn stepped_motion(value: &Value) -> Result<([f64; 3], Option<Value>), String> {
    let steps = value
        .get("steps")
        .and_then(Value::as_array)
        .ok_or("its transform steps are absent")?;
    if steps.is_empty() {
        return Err("its body transform is not resolved".into());
    }
    let mut translation = [0.0; 3];
    let mut rotation = None;
    for step in steps {
        let v = payload(step);
        let delta = match kind(step) {
            Some("translate") => {
                let direction = point(resolved(v.get("direction"), "the direction")?)?;
                let [x, y, z] = direction;
                let norm = x.hypot(y).hypot(z);
                if norm == 0.0 || !norm.is_finite() {
                    return Err("its body direction is not resolved".into());
                }
                let distance = number(
                    v.get("distance")
                        .ok_or("its body distance is not resolved")?,
                )?;
                // The typed construction already requires a unit direction. Preserve
                // its stored coefficients rather than normalizing them a second time.
                direction.map(|n| n * distance)
            }
            Some("components") => {
                let frame = resolved(v.get("frame"), "the frame")?;
                let axes = ["x_axis", "y_axis", "z_axis"]
                    .map(|key| point(frame.get(key).unwrap_or(&Value::Null)));
                let [x_axis, y_axis, z_axis] = axes;
                let axes = [x_axis?, y_axis?, z_axis?];
                let mut basis = axes.iter();
                while let Some(axis) = basis.next() {
                    let norm = axis.iter().map(|n| n * n).sum::<f64>();
                    if (norm - 1.0).abs() > 1e-9
                        || basis.clone().any(|other| {
                            axis.iter()
                                .zip(other)
                                .map(|(a, b)| a * b)
                                .sum::<f64>()
                                .abs()
                                > 1e-9
                        })
                    {
                        return Err("its body component frame is not orthonormal".into());
                    }
                }
                let values = v
                    .get("delta")
                    .and_then(Value::as_array)
                    .ok_or("its body components are absent")?;
                let [x, y, z] = values.as_slice() else {
                    return Err("its body components are not three values".into());
                };
                let mut delta = [0.0; 3];
                for (axis, length) in axes.iter().zip([number(x)?, number(y)?, number(z)?]) {
                    for (d, a) in delta.iter_mut().zip(axis) {
                        *d += a * length;
                    }
                }
                delta
            }
            Some("point_to_point") => {
                let from = point(resolved(v.get("from"), "the start point")?)?;
                let to = point(resolved(v.get("to"), "the end point")?)?;
                let mut delta = [0.0; 3];
                for ((d, t), f) in delta.iter_mut().zip(to).zip(from) {
                    *d = t - f;
                }
                delta
            }
            Some("rotate") if rotation.is_none() && translation.iter().all(|n| *n == 0.0) => {
                let axis = resolved(v.get("axis"), "the axis")?;
                let origin = point(
                    axis.get("origin")
                        .ok_or("its rotation pivot is not resolved")?,
                )?;
                let direction = point(
                    axis.get("direction")
                        .ok_or("its rotation axis is not resolved")?,
                )?;
                let angle = number(v.get("angle").ok_or("its rotation angle is not resolved")?)?;
                rotation =
                    Some(json!({"origin":xyz(origin),"direction":xyz(direction),"angle":angle}));
                [0.0; 3]
            }
            Some("fixed") => {
                let (delta, turn) = fixed_motion(&placement(v)?)?;
                if let Some((direction, angle)) = turn {
                    if rotation.is_some() || translation.iter().any(|n| *n != 0.0) {
                        return Err(
                            "a fixed body transform that turns the body after an earlier step is not supported yet"
                                .into(),
                        );
                    }
                    rotation = Some(
                        json!({"origin":xyz([0.0; 3]),"direction":xyz(direction),"angle":angle}),
                    );
                }
                delta
            }
            Some(other) => return Err(format!("a {other} body transform is not supported yet")),
            None => return Err("its body transform kind is absent".into()),
        };
        for (t, d) in translation.iter_mut().zip(delta) {
            *t += d;
        }
    }
    if translation.iter().any(|n| !n.is_finite()) {
        return Err("its body transform exceeds finite coordinates".into());
    }
    Ok((translation, rotation))
}

#[cfg(test)]
mod topology_target_tests {
    use super::*;

    #[test]
    fn generated_targets_keep_their_topology_kind() {
        let face = json!({"kind":"entity","value":{"kind":"generated","value":{
            "kind":"face","feature":"test:design:feature#1","index":0}}});
        let _: cadmpeg_ir::design::selection::SetSelection = serde_json::from_value(json!({
            "at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":face,"resolved":[{"kind":"face","value":"test:geometry:face#1"}]}]}
        }))
        .unwrap();
        assert!(topology_target(&face, "face"));
        assert!(!topology_target(&face, "body"));
        assert!(!topology_target(&face, "edge"));
        assert!(!topology_target(
            &json!({"kind":"native","value":{}}),
            "face"
        ));
    }
}

#[cfg(test)]
mod tests;

/// Bind combine operands to stored result identities, never to display names or
/// a guessed single output. The downstream mapper proves the producer replayed. `resolve`
/// reads the operand from the input state: [`input_bodies`] for the one target,
/// [`input_body_list`] for the tools.
pub(super) fn combine_selection(
    value: Option<&Value>,
    feature: &str,
    plan: &Plan,
    resolve: fn(&Value, &str, &Plan) -> Result<Vec<String>, String>,
) -> Result<(Value, Vec<String>), String> {
    let refusal = "a named combine body has no unique earlier stored result";
    let value = value.ok_or(refusal)?;
    if value.pointer("/at/kind").and_then(Value::as_str) == Some("pinned") {
        return super::pattern::generated_seeds(value, feature, plan, true)
            .map(|(selection, _)| (selection, Vec::new()));
    }
    // Preserve every operand accepted before named-body support was added.
    // In particular, final IDs and pinned producer selections keep their original
    // tool naming, retention and version gates in the SolidCraft mapper.
    // A pick with a witness states geometry of the input state, so only the input state can
    // prove its body. Without that proof it stays refused, like before witnesses were read.
    let witnessed = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| picks.iter().any(|pick| pick.get("witness").is_some()));
    if !witnessed {
        if let Ok(bodies) = named_with_resolved_native(Some(value), "body", false, None, true) {
            return Ok((json!({"kind":"bodies","value":bodies}), Vec::new()));
        }
    }
    // Read the neutral resolved identities without replacing a native target with
    // a topology reference (topology references are not typed selection targets).
    let names_a_feature = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| picks.iter().any(|pick| named_feature(pick).is_some()));
    let resolved = resolve(value, feature, plan);
    if let Err(reason) = &resolved {
        // The fallback below reads one identity per pick and only typed targets, so it
        // cannot restate these reasons. A pick that names its body only by a feature has no
        // other reading below, so the reason about that feature stands as well.
        // Where the states were read for this step, the reason says what they leave open.
        if reason == AMBIGUOUS_REPEAT
            || entries::several(value)
            || (names_a_feature && !witnessed)
            || (reason.starts_with(NATIVE_UNRESOLVED) && plan.touched_bodies.contains_key(feature))
        {
            return Err(reason.clone());
        }
    }
    if let Ok(bodies) = resolved {
        let state = plan
            .input_topologies
            .iter()
            .find(|s| super::implicit_input_of(s, feature))
            .ok_or("its input topology is missing")?;
        return Ok((
            json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}}),
            Vec::new(),
        ));
    }
    if witnessed {
        return Err(
            "its body pick states a witness, but the body is not in this step's input".into(),
        );
    }
    let bodies = named_with_resolved_native(Some(value), "body", true, None, true)
        .map_err(|reason| {
            if reason == AMBIGUOUS_REPEAT {
                reason
            } else {
                "a native body reference is not supported yet: no resolved body in an earlier evaluation".to_owned()
            }
        })?;
    earlier_results(bodies, feature, plan)
}

/// Each body as the result of the one earlier feature that made it, and those features.
pub(super) fn earlier_results(
    bodies: Vec<String>,
    feature: &str,
    plan: &Plan,
) -> Result<(Value, Vec<String>), String> {
    let refusal = "a named combine body has no unique earlier stored result";
    let consumer = plan.positions.get(feature).ok_or(refusal)?;
    let mut references = Vec::new();
    let mut dependencies = Vec::new();
    for body in bodies {
        let mut producers = BTreeSet::new();
        for state in &plan.result_topologies {
            let Some(producer) = state.get("output_of").and_then(Value::as_str) else {
                continue;
            };
            if plan
                .positions
                .get(producer)
                .is_some_and(|position| position < consumer)
                && state
                    .get("members")
                    .and_then(Value::as_array)
                    .is_some_and(|members| {
                        members.iter().any(|member| {
                            member.get("kind").and_then(Value::as_str) == Some("body")
                                && member.get("id").and_then(Value::as_str) == Some(body.as_str())
                        })
                    })
            {
                producers.insert(producer);
            }
        }
        // A step's result also lists the bodies it only changed. The one that made this body
        // is the one that did not have it before.
        if producers.len() > 1 {
            producers.retain(|producer| !held_before(&body, producer, plan));
        }
        // One split or pattern can make several bodies, and its result need not list each.
        // The stored states around it can still prove the step where this one first appears.
        if producers.is_empty() {
            producers.extend(
                plan.creation_producers
                    .get(&body)
                    .map(String::as_str)
                    .filter(|producer| {
                        plan.positions
                            .get(*producer)
                            .is_some_and(|position| position < consumer)
                    }),
            );
        }
        if producers.len() != 1 {
            return Err(refusal.into());
        }
        let producer = producers.into_iter().next().ok_or(refusal)?;
        references.push(json!({"feature":producer,"local_id":body}));
        dependencies.push(producer.to_owned());
    }
    Ok((
        json!({"kind":"generated","value":{"bodies":references}}),
        dependencies,
    ))
}

/// Whether the stored shape before `feature` already holds `body`.
fn held_before(body: &str, feature: &str, plan: &Plan) -> bool {
    plan.input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature))
        .filter_map(|state| state.get("bodies").and_then(Value::as_array))
        .flatten()
        .any(|held| held.as_str() == Some(body))
}

/// Resolve an earlier producer to its unique stored body.
pub(super) fn producer_bodies(
    selection: &Value,
    feature: &str,
    plan: &super::Plan,
) -> Option<Value> {
    let position = plan.positions.get(feature)?;
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
    {
        return None;
    }
    let mut result = selection.clone();
    let picks = result.pointer_mut("/picks/value")?.as_array_mut()?;
    if picks.is_empty() || picks.len() > 256 {
        return None;
    }
    for pick in picks {
        let fields = pick.as_object()?;
        if fields
            .keys()
            .any(|key| !matches!(key.as_str(), "target" | "resolved"))
            || pick.pointer("/target/kind").and_then(Value::as_str) != Some("feature_result")
        {
            return None;
        }
        let producer = pick.pointer("/target/value")?.as_str()?;
        if plan.positions.get(producer)? >= position
            || plan.owners.get(producer) != plan.owners.get(feature)
        {
            return None;
        }
        let mut states = plan
            .result_topologies
            .iter()
            .filter(|state| text(state, "output_of") == Some(producer));
        let state = states.next()?;
        if states.next().is_some() {
            return None;
        }
        let members = state.get("members")?.as_array()?;
        if members.len() > 10_000 {
            return None;
        }
        let mut bodies = members.iter().filter(|member| kind(member) == Some("body"));
        let body = bodies.next()?.get("id")?.as_str()?;
        if body.is_empty() || bodies.next().is_some() {
            return None;
        }
        let resolved = json!([{"kind":"body","value":body}]);
        if pick
            .get("resolved")
            .is_some_and(|stated| stated != &resolved)
        {
            return None;
        }
        pick.as_object_mut()?.insert("resolved".into(), resolved);
    }
    Some(result)
}
