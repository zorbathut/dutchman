//! Dress-up operands projected onto their own stored input topology.
use super::json::{at_input, kind, payload, state_input_after};
use super::ops::refuse_stated;
use super::parameters::Binder;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// The extrude that made the body a shell meets.
pub(super) struct Producer<'p> {
    pub(super) id: &'p str,
    /// What the fillets and chamfers after it can have trimmed from each of its faces (mm),
    /// and whether that holds only where its faces meet at right angles. `None` when one of
    /// their sizes is not read.
    pub(super) trim: Option<(f64, bool)>,
}

/// Refuses an offset that is not the plain one-wall offset solid. Trimming neighboring
/// offset faces only is that solid wherever the source could build it, since
/// it has no valid result where faces that are not adjacent meet.
fn shell_offset(op: &Value) -> Result<(), String> {
    match op.get("face_meeting").map(Value::as_str) {
        None | Some(Some("neighbours")) => {}
        Some(Some("all")) => {
            return Err("a shell that intersects every offset face is not supported yet".to_owned())
        }
        _ => return Err("this shell offset mode is not supported yet".to_owned()),
    }
    let Some(mode) = op.pointer("/source_settings/fcstd:Mode") else {
        return Ok(());
    };
    match mode
        .get("value")
        .and_then(super::json::literal)
        .and_then(Value::as_i64)
    {
        Some(0) => Ok(()),
        Some(1) => Err("the Pipe shell mode is not supported yet".to_owned()),
        Some(2) => Err("the two-sided (RectoVerso) shell mode is not supported yet".to_owned()),
        _ => Err("this shell offset mode is not supported yet".to_owned()),
    }
}

pub(super) fn project(
    family: &str,
    op: &Value,
    feature: &str,
    topologies: &[Value],
    unevaluated: bool,
    sole_extrude: Option<&Producer<'_>>,
    binder: &Binder<'_>,
) -> Result<(Value, Vec<String>), String> {
    let faces = match family {
        "shell" => op.get("removed"),
        "draft" => op.pointer("/sets/0/faces"),
        _ => None,
    };
    if faces
        .is_some_and(|faces| faces.pointer("/at/kind").and_then(Value::as_str) == Some("current"))
    {
        return Err(match family {
            "shell" => "shell requires faces from its own input topology",
            _ => "a draft requires faces from its own input topology",
        }
        .into());
    }
    let mut states = topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    // A design that stores no state may still state each face's plane, for the writer to find
    // the face by. A draft also needs its neutral face's outward side, which only a state gives.
    let carried = |selection: Option<&Value>| super::carrier::faces(selection?);
    // A face the extrude before it made can also be found by its surface, curved or plane.
    let by_producer = || {
        sole_extrude
            .zip(op.get("removed"))
            .is_some_and(|(producer, removed)| produced_faces(removed, producer).is_ok())
    };
    let by_plane = unevaluated
        && match family {
            // The plane of a face on the rebuilt body decides first. Where the planes cannot
            // say which face is meant, the extrude that made it still can.
            "shell" => {
                carried(op.get("removed")).is_some_and(|faces| faces.is_ok() || !by_producer())
            }
            "offset" => carried(op.pointer("/sets/0/faces")).is_some(),
            _ => false,
        };
    let state = states.next();
    // A shell without a stored input state can still name its faces by their producer.
    let producer = sole_extrude.filter(|_| family == "shell" && state.is_none() && !by_plane);
    let missing_state = || match family {
        "draft" => "a draft requires faces from its own input topology".to_owned(),
        "shell" => "shell requires faces from its own input topology".to_owned(),
        _ => "its dress-up input state is missing".to_owned(),
    };
    let unread = state.is_none() && !by_plane && producer.is_none();
    // An offset keeps its type, with the selection the source states.
    if unread && family != "offset" {
        return Err(missing_state());
    }
    if states.next().is_some() {
        return Err("its historical input topology is ambiguous".into());
    }
    // A Creo pick states its plane and no boundary. A point on the face of the extrude that
    // made it needs no rebuilt body, so it is tried first, with the plane kept for where no
    // such point can be picked.
    let preferred = sole_extrude
        .filter(|_| by_plane && family == "shell" && feature.starts_with("creo:"))
        .zip(op.get("removed"))
        .and_then(|(producer, removed)| {
            let faces = produced_faces(removed, producer).ok()?;
            Some((producer, faces))
        });
    let producer = producer.or(preferred.as_ref().map(|(producer, _)| *producer));
    let select = |selection: Option<&Value>| {
        if let Some(faces) = by_plane.then(|| carried(selection)).flatten() {
            let Some((_, produced)) = &preferred else {
                return faces;
            };
            let mut produced = produced.clone();
            if let (Ok(carrier), Some(fields)) = (
                faces,
                produced.get_mut("value").and_then(Value::as_object_mut),
            ) {
                fields.insert("carrier".to_owned(), carrier);
            }
            return Ok(produced);
        }
        if family == "shell"
            && producer.is_none()
            && selection.is_some_and(|s| {
                s.pointer("/picks/kind").and_then(Value::as_str) == Some("named")
                    && s.pointer("/picks/value")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
                    && s.get("at").is_some_and(|at| {
                        at_input(at, state_input_after(state.unwrap_or(&Value::Null)))
                    })
            })
        {
            refuse_stated(
                selection.ok_or("its input faces are not given")?,
                &["at", "picks"],
                &[],
            )?;
            return Ok(
                json!({"kind":"historical","value":{"state":format!("{feature}:design-input"),"faces":[],"native":"design input faces"}}),
            );
        }
        let selection = selection.ok_or("its input faces are not given")?;
        if unread {
            return Ok(json!({"kind":"unresolved","value":{
                "operand":"faces", "reason":missing_state(), "source":selection
            }}));
        }
        match (state, producer) {
            (None, Some(producer)) => produced_faces(selection, producer),
            (state, _) => selection_ids(selection, "face", state.unwrap_or(&Value::Null), feature),
        }
    };
    let row = match family {
        "shell" => {
            refuse_stated(
                op,
                &[
                    "removed",
                    "bodies",
                    "thickness",
                    "faces",
                    "join",
                    "face_meeting",
                    "native_options",
                    "source_settings",
                ],
                &[],
            )?;
            shell_offset(op)?;
            let thickness = op
                .get("thickness")
                .ok_or("its shell thickness is not resolved")?;
            let mut row = match kind(thickness) {
                Some("symmetric") => json!({"removed_faces": select(op.get("removed"))?,
                    "thickness": binder.number(payload(thickness))?,
                    "mode": "both_sides"}),
                Some("one_side") => {
                    let thickness = payload(thickness);
                    let outward = match thickness.get("side").and_then(kind) {
                        Some("inside") => json!(false),
                        Some("outside") => json!(true),
                        None | Some("native") => match shell_side(
                            state.unwrap_or(&Value::Null),
                            &select(op.get("removed"))?,
                            binder.number(
                                thickness
                                    .get("value")
                                    .ok_or("its shell thickness is not resolved")?,
                            )?,
                        ) {
                            Ok(side) => json!(side),
                            // SolidWorks states no side; the writer tries both against the shape.
                            Err(_) if feature.starts_with("sldprt:") => Value::Null,
                            Err(why) => return Err(why),
                        },
                        _ => return Err("this shell side rule is not supported yet".into()),
                    };
                    let mut row = json!({"removed_faces": select(op.get("removed"))?, "thickness": binder.number(thickness.get("value").ok_or("its shell thickness is not resolved")?)?, "outward": outward});
                    if outward.is_null() {
                        if let Some(fields) = row.as_object_mut() {
                            fields.insert("direction_unstated".into(), json!(true));
                        }
                    }
                    row
                }
                _ => return Err("this shell offset mode is not supported yet".into()),
            };
            // Equal overrides state the same wall as the default. Still prove
            // their selections; an unresolved face must not disappear here.
            if let Some(overrides) = op.get("faces") {
                let overrides = overrides
                    .as_array()
                    .filter(|faces| faces.len() <= 10_000)
                    .ok_or("its shell face thicknesses are not resolved")?;
                for face in overrides {
                    refuse_stated(face, &["faces", "thickness"], &[])?;
                    select(face.get("faces"))?;
                    let value = binder.number(
                        face.get("thickness")
                            .ok_or("its face shell thickness is not resolved")?,
                    )?;
                    if row.get("thickness").and_then(Value::as_f64) != Some(value) {
                        return Err("variable shell thickness is not supported yet".into());
                    }
                }
            }
            if let Some(join) = op.get("join") {
                if kind(join) != Some("sharp") {
                    return Err("a shell with rounded corners is not supported yet".into());
                }
                row.as_object_mut()
                    .ok_or("its shell is malformed")?
                    .insert("join".into(), json!("intersection"));
            }
            if let Some(bodies) = op.get("bodies") {
                let state = state.ok_or("its shell target body is not in a stored input state")?;
                row.as_object_mut().ok_or("its shell is malformed")?.insert(
                    "bodies".into(),
                    selection_ids(bodies, "body", state, feature)?,
                );
            }
            row
        }
        "offset" => {
            refuse_stated(
                op,
                &["sets", "result", "native_options", "source_settings"],
                &[],
            )?;
            if op.get("result").and_then(kind) != Some("move") {
                return Err("only face offsets are supported by this internal reader yet".into());
            }
            let set = single_set(op)?;
            refuse_stated(set, &["faces", "distance"], &[])?;
            json!({"faces": select(set.get("faces"))?, "motion": {"kind": "offset", "distance": binder.number(set.get("distance").ok_or("the distance its faces move is not resolved")?)?}})
        }
        "draft" => {
            refuse_stated(
                op,
                &[
                    "sets",
                    "pull",
                    "neutral",
                    "native_options",
                    "source_settings",
                ],
                &[],
            )?;
            let set = single_set(op)?;
            refuse_stated(set, &["faces", "angle"], &[])?;
            let angle = set.get("angle").ok_or("its draft angle is not resolved")?;
            if kind(angle) != Some("one") {
                return Err("a two-sided or symmetric draft is not supported yet".into());
            }
            let angle = binder.angle(payload(angle))?;
            let neutral = op.get("neutral").ok_or("its neutral plane is not given")?;
            let inputs = neutral
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or("its neutral plane is not given")?;
            let [input] = inputs.as_slice() else {
                return Err("only fixed-plane drafts are supported yet".into());
            };
            let plane = input
                .pointer("/reference/value")
                .filter(|_| {
                    input.pointer("/reference/kind").and_then(Value::as_str) == Some("picks")
                })
                .ok_or("only fixed-plane drafts are supported yet")?;
            // A pull with an independent direction cannot use the mapper's implicit-normal rule.
            let pull = op
                .get("pull")
                .ok_or("its draft direction is not resolved")?;
            if pull
                .get("inputs")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                return Err("a draft with a pull direction of its own is not supported yet".into());
            }
            let plane_row = select(Some(plane))?;
            let faces = plane_row
                .pointer("/value/faces")
                .and_then(Value::as_array)
                .ok_or("its neutral face is not given")?;
            let [face] = faces.as_slice() else {
                return Err(
                    "a neutral plane named by more than one face is not supported yet".into(),
                );
            };
            let state = state.ok_or("a draft requires faces from its own input topology")?;
            let geometry = state
                .get("face_geometry")
                .and_then(Value::as_array)
                .ok_or("its neutral face's side is not stated by its input topology")?;
            let mut matches = geometry.iter().filter(|row| row.get("face") == Some(face));
            let geometry = matches
                .next()
                .ok_or("its neutral face's side is not stated by its input topology")?;
            if matches.next().is_some() {
                return Err("its historical input topology is ambiguous".into());
            }
            match geometry.pointer("/surface/kind").and_then(Value::as_str) {
                Some("plane") => {}
                // A surface the decode does not state says nothing about the face's side.
                None | Some("unknown") => {
                    return Err(
                        "its neutral face's side is not stated by its input topology".into(),
                    )
                }
                Some(_) => {
                    return Err("a neutral face that is not planar is not supported yet".into())
                }
            }
            let mut normal = geometry
                .pointer("/surface/normal")
                .and_then(super::json::vector)
                .ok_or("its draft direction is not resolved")?;
            match geometry.get("reversed").and_then(Value::as_bool) {
                Some(true) => {
                    for component in &mut normal {
                        *component = -*component;
                    }
                }
                Some(false) => {}
                None => {
                    return Err(
                        "its neutral face's side is not stated by its input topology".into(),
                    )
                }
            }
            let direction =
                if let Some(direction) = pull.get("resolved").and_then(super::json::vector) {
                    direction
                } else {
                    // A perpendicular construction on this neutral plane states the
                    // implicit pull even when no cached direction was stored.
                    let inputs = pull
                        .get("inputs")
                        .and_then(Value::as_array)
                        .ok_or("its draft direction is not resolved")?;
                    let [input] = inputs.as_slice() else {
                        return Err("its draft direction is not resolved".into());
                    };
                    if input.pointer("/role/subject").and_then(Value::as_str) != Some("whole")
                        || input.pointer("/role/relation/kind").and_then(Value::as_str)
                            != Some("perpendicular")
                        || input.pointer("/reference/kind").and_then(Value::as_str) != Some("built")
                        || input
                            .pointer("/reference/value/kind")
                            .and_then(Value::as_str)
                            != Some("plane")
                        || input.pointer("/reference/value/inputs") != neutral.get("inputs")
                    {
                        return Err("its draft direction is not resolved".into());
                    }
                    let mut direction = normal;
                    if input.get("reversed").and_then(Value::as_bool) == Some(true) {
                        for component in &mut direction {
                            *component = -*component;
                        }
                    }
                    direction
                };
            let same = normal == direction;
            let opposite = normal.iter().zip(direction.iter()).all(|(a, b)| *a == -*b);
            if !same && !opposite {
                return Err("a draft with a pull direction of its own is not supported yet".into());
            }
            json!({"faces": select(set.get("faces"))?, "angle": angle, "outward": opposite ^ (angle < 0.0), "anchor": {"kind": "neutral_plane", "plane": select(Some(plane))?}})
        }
        _ => return Err(format!("a {family} is not projected yet")),
    };
    Ok((
        json!({"kind": if family == "offset" { "move_face" } else { family }, "value": row}),
        producer.map(|p| p.id.to_owned()).into_iter().collect(),
    ))
}

/// Faces that the source names only by the extrude that made them. The name states no cap or
/// side, so each pick carries the surface the source states for it. The writer matches that
/// surface against the faces of the rebuilt extrude.
fn produced_faces(selection: &Value, producer: &Producer<'_>) -> Result<Value, String> {
    const UNNAMED: &str = "shell requires faces from its own input topology";
    super::ops::refuse_stated(selection, &["at", "picks", "native"], &[])?;
    let picks = selection
        .get("picks")
        .filter(|picks| {
            selection.get("at").is_some_and(|at| at_input(at, None)) && kind(picks) == Some("named")
        })
        .and_then(|picks| payload(picks).as_array())
        .filter(|picks| !picks.is_empty() && picks.len() <= 16)
        .ok_or(UNNAMED)?;
    let mut surfaces = Vec::new();
    for pick in picks {
        super::ops::refuse_stated(pick, &["target", "native", "witness"], &[])?;
        let name = pick
            .get("target")
            .filter(|target| kind(target) == Some("entity"))
            .map(payload)
            .filter(|name| kind(name) == Some("generated"))
            .map(payload)
            .ok_or(UNNAMED)?;
        // A role or an index would pick one face in a way this does not read.
        if name.as_object().is_none_or(|fields| {
            fields
                .keys()
                .any(|key| !matches!(key.as_str(), "kind" | "feature"))
        }) || kind(name) != Some("face")
        {
            return Err(UNNAMED.into());
        }
        if name.get("feature").and_then(Value::as_str) != Some(producer.id) {
            return Err("its removed face was not made by the extrude before it".into());
        }
        let surface = pick
            .pointer("/witness/surface")
            .filter(|surface| matches!(kind(surface), Some("plane" | "cylinder")))
            .ok_or(
                "its removed face has no stated plane or cylinder to tell it from the other faces \
                 of its extrude",
            )?;
        surfaces.push(surface.clone());
    }
    let (reach, square_only) = producer.trim.ok_or(
        "a fillet or chamfer between its extrude and it has a size that is not read, so its \
         removed face cannot be found by its surface",
    )?;
    Ok(
        json!({"kind":"produced","value":{"feature":producer.id,"surfaces":surfaces,
        "reach":reach,"square_only":square_only}}),
    )
}
fn single_set(op: &Value) -> Result<&Value, String> {
    match op.get("sets").and_then(Value::as_array).map(Vec::as_slice) {
        Some([set]) => Ok(set),
        _ => Err("several dress-up sets are not supported yet".into()),
    }
}

/// The input face of one pick that states its source record or a surface witness.
fn recorded_face(
    pick: &Value,
    selection: &Value,
    topology: &Value,
    feature: &str,
) -> Result<String, String> {
    let single = json!({"at": selection.get("at"), "picks": {"kind": "named", "value": [pick]}});
    super::extent::input_faces(&single, feature, std::slice::from_ref(topology))
        .ok()
        .and_then(|faces| Some(faces.pointer("/value/faces/0")?.as_str()?.to_owned()))
        .ok_or_else(|| {
            "its face pick has neither a resolved input face nor a surface that only one input face has"
                .to_owned()
        })
}

/// Preserve selection order; reject instances, partial rules and picks at another state.
pub(super) fn selection_ids(
    selection: &Value,
    target_kind: &str,
    topology: &Value,
    feature: &str,
) -> Result<Value, String> {
    // The source's record of the whole selection is provenance, as for a blend: every pick
    // below is proven against the input state on its own.
    super::ops::refuse_stated(selection, &["at", "picks", "native"], &[])?;
    if !selection
        .get("at")
        .is_some_and(|at| at_input(at, state_input_after(topology)))
    {
        return Err(format!(
            "its {target_kind} pick can't be matched to the model before it"
        ));
    }
    let picks = selection
        .get("picks")
        .ok_or("its dress-up picks are missing")?;
    let seeds;
    let picks = match kind(picks) {
        Some("named") => payload(picks).as_array(),
        Some("rule") => match payload(picks).get("resolved").and_then(Value::as_array) {
            Some(resolved) => Some(resolved),
            None => {
                seeds = explicit_seeds(payload(picks));
                seeds.as_ref()
            }
        },
        _ => None,
    }
    .filter(|p| !p.is_empty() && p.len() <= 10_000)
    .ok_or("its dress-up picks are not completely resolved")?;
    let arena = if target_kind == "face" {
        "faces"
    } else {
        "bodies"
    };
    let members = topology
        .get(arena)
        .and_then(Value::as_array)
        .ok_or("its input topology is missing")?;
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    for pick in picks {
        if let Some(resolved) =
            super::native_picks::resolve_members(pick, topology, Some(target_kind), true)
        {
            for identity in &resolved {
                let id = payload(identity)
                    .as_str()
                    .ok_or("its dress-up target has no id")?;
                if !seen.insert(id.to_owned()) {
                    return Err(
                        "its dress-up picks are not unique members of its input topology".into(),
                    );
                }
                ids.push(id.to_owned());
            }
            continue;
        }

        super::ops::refuse_stated(pick, super::pick::WITH_RESOLVED, &[])?;
        let target = pick.get("target").ok_or("its dress-up target is missing")?;
        // The source record is provenance. The resolved face or the unique surface witness,
        // both at the input state, identify the operand.
        if target_kind == "face"
            && (kind(target) == Some("native")
                || ["witness", "native"]
                    .iter()
                    .any(|key| pick.get(*key).is_some_and(super::ops::stated)))
        {
            // A point and a direction state the surface of the face; a stated surface
            // must match an input surface exactly.
            let id = if pick.pointer("/witness/point").is_some() {
                witnessed_face(pick, topology)?.to_owned()
            } else {
                recorded_face(pick, selection, topology, feature)?
            };
            let id = members
                .iter()
                .filter_map(Value::as_str)
                .find(|member| *member == id)
                .filter(|id| seen.insert((*id).to_owned()))
                .ok_or("its dress-up picks are not unique members of its input topology")?;
            ids.push(id.to_owned());
            continue;
        }
        let identity = if let Some(resolved) = pick.get("resolved") {
            let [identity] = resolved
                .as_array()
                .map(Vec::as_slice)
                .ok_or("its dress-up identities are malformed")?
            else {
                return Err("its dress-up selection needs one identity per pick".into());
            };
            if kind(target) != Some("native") && !super::body::topology_target(target, target_kind)
            {
                return Err("its dress-up selection is not a feature result".into());
            }
            identity
        } else {
            target
        };
        let id = payload(identity)
            .as_str()
            .ok_or("its dress-up target has no id")?;
        if kind(identity) != Some(target_kind)
            || !members.iter().any(|member| member.as_str() == Some(id))
            || !seen.insert(id.to_owned())
        {
            return Err("its dress-up picks are not unique members of its input topology".into());
        }
        ids.push(id.to_owned());
    }
    if target_kind == "body" {
        Ok(json!({"kind":"bodies","value":ids}))
    } else {
        Ok(
            json!({"kind":"historical","value":{"state":format!("{feature}:design-input"),"faces":ids,"native":"design input faces"}}),
        )
    }
}

/// The seed picks of a rule that lists its seeds and takes nothing else: every term is an explicit
/// list with no propagation (or propagation off), and nothing is excluded. Such a rule selects
/// exactly its seeds, in order.
fn explicit_seeds(rule: &Value) -> Option<Vec<Value>> {
    if rule
        .get("excluded")
        .is_some_and(|e| e.as_array().is_none_or(|e| !e.is_empty()))
    {
        return None;
    }
    let mut seeds = Vec::new();
    for term in rule.get("terms")?.as_array()? {
        if term.get("rule").and_then(kind) != Some("explicit")
            || term
                .get("propagation")
                .is_some_and(|p| kind(p) != Some("off"))
        {
            return None;
        }
        seeds.extend(term.get("seeds")?.as_array()?.iter().cloned());
    }
    Some(seeds)
}

/// The input face of a pick that the source names only by its own identity. The pick's witness
/// states a point and a direction of the face's surface: a plane and its normal, or a
/// cylinder's axis. Exactly one input face must lie on that plane or axis.
fn witnessed_face<'a>(pick: &Value, topology: &'a Value) -> Result<&'a str, String> {
    super::ops::refuse_stated(pick, &["target", "native", "witness", "resolved"], &[])?;
    let (point, direction) = pick
        .get("witness")
        .and_then(|witness| {
            Some((
                super::json::vector(witness.get("point")?)?,
                unit(super::json::vector(witness.get("direction")?)?)?,
            ))
        })
        .ok_or("its face pick states no resolved input face or surface witness")?;
    let members = topology
        .get("faces")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 10_000)
        .ok_or("its input topology is missing")?;
    let geometry = topology
        .get("face_geometry")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 10_000)
        .ok_or("its input face geometry is missing")?;
    let lies_on = |row: &&Value| {
        row.get("surface")
            .is_some_and(|surface| on_surface(surface, point, direction))
    };
    // The witness cannot tell a face the state could not sample from a sampled one beside it.
    if super::json::rows(topology, "unsampled_faces").any(|row| lies_on(&row)) {
        return Err("its face witness also matches an input face that could not be sampled".into());
    }
    let mut matches = geometry
        .iter()
        .filter(lies_on)
        .filter_map(|row| row.get("face").and_then(Value::as_str))
        .filter(|id| members.iter().any(|member| member.as_str() == Some(id)));
    let id = matches
        .next()
        .ok_or("its face witness matches no face of its input topology")?;
    if matches.next().is_some() {
        return Err("its face witness matches more than one input face".into());
    }
    Ok(id)
}

/// Whether `point` and the unit `direction` describe the plane or the cylinder axis of `surface`.
fn on_surface(surface: &Value, point: [f64; 3], direction: [f64; 3]) -> bool {
    let vector = |key: &str| surface.get(key).and_then(super::json::vector);
    let axis = match kind(surface) {
        Some("plane") => vector("normal"),
        Some("cylinder") => vector("axis"),
        _ => None,
    };
    let (Some(origin), Some(axis)) = (vector("origin"), axis.and_then(unit)) else {
        return false;
    };
    if dot(axis, direction).abs() < 1.0 - 1e-9 {
        return false;
    }
    let between = [
        point[0] - origin[0],
        point[1] - origin[1],
        point[2] - origin[2],
    ];
    let along = dot(between, axis);
    if kind(surface) == Some("plane") {
        along.abs() <= 1e-6
    } else {
        let off = [
            between[0] - along * axis[0],
            between[1] - along * axis[1],
            between[2] - along * axis[2],
        ];
        dot(off, off).sqrt() <= 1e-6
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(v, v).sqrt();
    (length.is_finite() && length > 1e-9).then(|| v.map(|c| c / length))
}

#[cfg(test)]
mod tests;

/// Keep the thin-wall payload in design for the writer bridge, while projecting its
/// ordinary extrusion operands through the same reader as a solid extrusion.
pub(super) fn thin_operands(
    op: &Value,
    feature: &str,
    plan: &super::Plan,
    sketches: &super::sketch::Sketches<'_>,
) -> Result<(Value, Option<Value>), String> {
    let mut operands = op.clone();
    let fields = operands
        .as_object_mut()
        .ok_or("its operation is malformed")?;
    let output = fields
        .get_mut("output")
        .and_then(Value::as_object_mut)
        .ok_or("its output is not stated")?;
    output.insert("body".into(), json!({"kind": "solid"}));
    let selection = op.get("profile").ok_or("it states no profile")?;
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || selection.get("native").is_some()
    {
        return Err("its profile is read in a state other than its input".into());
    }
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|p| !p.is_empty() && p.len() <= 10_000)
        .ok_or("its profile is not a named pick")?;
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named") {
        return Err("its profile is not a named pick".into());
    }
    if picks
        .iter()
        .all(|p| p.pointer("/target/kind").and_then(Value::as_str) == Some("sketch"))
    {
        return Ok((operands, None));
    }
    // Picked regions are resolved as a solid extrude's are.
    if picks
        .iter()
        .all(|p| p.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_region"))
    {
        for pick in picks {
            refuse_stated(pick, &["target", "native"], &[])?;
        }
        return Ok((operands, None));
    }
    let mut ids = Vec::new();
    let mut sketch = None;
    let mut seen = BTreeSet::new();
    for pick in picks {
        // The source's record of a curve pick is provenance: the target names the curve.
        refuse_stated(pick, &["target", "native"], &[])?;
        let target = pick.get("target").ok_or("its profile target is missing")?;
        if kind(target) != Some("sketch_entity") {
            return Err("its thin profile is not a sketch curve selection".into());
        }
        let id = payload(target)
            .as_str()
            .ok_or("its profile entity is missing")?;
        let owner = sketches
            .sketch_of(id)
            .ok_or("its profile entity has no sketch")?;
        if sketch.is_some_and(|s| s != owner) || !seen.insert(id) {
            return Err("its thin profile is not unique curves of one sketch".into());
        }
        sketch = Some(owner);
        ids.push(id);
    }
    let sketch = sketch.ok_or("its thin profile selects no curves")?;
    super::ops::carrier(sketch, feature, plan, sketches)?;
    fields.insert("profile".into(), json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":sketch}}]}}));
    Ok((
        operands,
        Some(
            json!({"kind":"planar","value":{"kind":"sketch_entities","value":{"sketch":sketch,"entities":ids}}}),
        ),
    ))
}

/// Every retained surface needs both an unchanged wall and an oppositely
/// oriented offset wall. Analytic surfaces only; volume is no evidence.
fn shell_side(state: &Value, removed: &Value, thickness: f64) -> Result<bool, String> {
    if state.get("shell_complete").and_then(Value::as_bool) != Some(true) {
        return Err("its shell input surfaces are incomplete".into());
    }
    let result = state
        .get("shell_result")
        .ok_or("its shell direction is not resolved: no complete stored result at this step")?;
    let read = |s: &Value| -> Result<Vec<Value>, String> {
        let faces = s
            .get("faces")
            .and_then(Value::as_array)
            .ok_or("its shell face inventory is missing")?;
        let geometry = s
            .get("face_geometry")
            .and_then(Value::as_array)
            .ok_or("its shell surfaces are missing")?;
        if faces.is_empty()
            || faces.len() > 2000
            || geometry.len() != faces.len()
            || s.get("bodies").and_then(Value::as_array).map(Vec::len) != Some(1)
        {
            return Err("its shell needs complete geometry for one body".into());
        }
        for face in faces {
            if geometry
                .iter()
                .filter(|g| g.get("face") == Some(face))
                .count()
                != 1
            {
                return Err("its shell face surfaces are missing or ambiguous".into());
            }
        }
        Ok(geometry.clone())
    };
    let before = read(state)?;
    let after = read(result)?;
    let removed = removed
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .ok_or("its removed shell faces are missing")?;
    if !thickness.is_finite() || thickness <= 0.0 {
        return Err("its shell needs a positive finite thickness to prove its side".into());
    }
    let retained: Vec<_> = before
        .iter()
        .filter(|g| !removed.contains(g.get("face").unwrap_or(&Value::Null)))
        .collect();
    if retained.is_empty() {
        return Err("its shell has no retained faces to prove its side".into());
    }
    // Thinner than this, both walls of a face are the same surface to the comparison below.
    if thickness < 1e3 * WALL_TOLERANCE {
        return Err("its shell is too thin to prove its side".into());
    }
    let walls: Vec<Option<Wall>> = after.iter().map(Wall::read).collect();
    let fits = |outward: bool| -> bool {
        let mut used = BTreeSet::new();
        let mut offsets = 0;
        for face in &retained {
            let Some(wall) = Wall::read(face) else {
                return false;
            };
            let mut find = |wanted: &Wall| {
                let found: Vec<usize> = walls
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.as_ref().is_some_and(|g| g.matches(wanted)))
                    .map(|(index, _)| index)
                    .collect();
                used.extend(found.iter().copied());
                !found.is_empty()
            };
            // The stated face is the outer wall of an inside shell and the inner wall, facing
            // the hollow, of an outside one.
            if !find(&if outward { wall.flipped() } else { wall }) {
                return false;
            }
            // A rounding no larger than the wall has no second wall: its corner is sharp.
            if let Some(moved) = wall.moved(if outward { thickness } else { -thickness }) {
                if !find(&if outward { moved } else { moved.flipped() }) {
                    return false;
                }
                offsets += 1;
            }
        }
        // Remaining walls can only be the planar rims at removed faces.
        offsets > 0
            && walls.iter().enumerate().all(|(i, wall)| {
                used.contains(&i)
                    || wall.as_ref().is_some_and(|wall| {
                        matches!(wall.shape, Shape::Plane)
                            && before
                                .iter()
                                .filter(|old| {
                                    removed.contains(old.get("face").unwrap_or(&Value::Null))
                                })
                                .filter_map(Wall::read)
                                .any(|old| old.matches(wall))
                    })
            })
    };
    match (fits(false), fits(true)) {
        (true, false) => Ok(false),
        (false, true) => Ok(true),
        (false, false) => Err("its shell direction is not resolved: retained surfaces and offset wall sides do not prove either side".into()),
        (true, true) => Err("its shell direction is not resolved: both wall sides fit the stored geometry".into()),
    }
}

/// Millimeters two stored walls may differ by and still be one surface. Rounding in the source
/// stays far below it.
const WALL_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy)]
enum Shape {
    Plane,
    Cylinder,
    Sphere,
    /// With its major radius.
    Torus(f64),
}

/// An analytic face as geometry, without the way its source happens to state it.
#[derive(Clone, Copy)]
struct Wall {
    shape: Shape,
    /// A point of a plane, a point of a cylinder's axis, or a center.
    point: [f64; 3],
    /// A plane's normal out of the material, or an axis, of length one.
    direction: [f64; 3],
    /// The radius of a cylinder, a sphere, or a torus's tube.
    radius: f64,
    /// Whether the material lies inside that radius.
    convex: bool,
}

impl Wall {
    fn read(face: &Value) -> Option<Self> {
        let reversed = face.get("reversed")?.as_bool()?;
        let surface = face.get("surface")?;
        // An offset wall can be stated by its construction with its solved form beside it.
        let surface = surface.get("cache").unwrap_or(surface);
        let vector = |key: &str| super::json::vector(surface.get(key)?);
        let unit = |key: &str| {
            let v = vector(key)?;
            let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            ((length - 1.0).abs() < 1e-6).then(|| v.map(|x| x / length))
        };
        let number = |key: &str| surface.get(key)?.as_f64().filter(|r| r.is_finite());
        let radius = |key: &str| number(key).filter(|r| *r > 0.0);
        let (shape, point, direction, radius) = match kind(surface)? {
            "plane" => {
                let normal = unit("normal")?;
                let out = if reversed { normal.map(|x| -x) } else { normal };
                (Shape::Plane, vector("origin")?, out, 0.0)
            }
            "cylinder" => (
                Shape::Cylinder,
                vector("origin")?,
                unit("axis")?,
                radius("radius")?,
            ),
            "sphere" => (
                Shape::Sphere,
                vector("center")?,
                [0.0; 3],
                radius("radius")?,
            ),
            "torus" => {
                let (major, minor) = (radius("major_radius")?, radius("minor_radius")?);
                if minor >= major {
                    return None;
                }
                (Shape::Torus(major), vector("center")?, unit("axis")?, minor)
            }
            _ => return None,
        };
        point.iter().all(|x| x.is_finite()).then_some(Self {
            shape,
            point,
            direction,
            radius,
            convex: !reversed,
        })
    }

    /// The same surface with the material on its other side.
    fn flipped(mut self) -> Self {
        match self.shape {
            Shape::Plane => self.direction = self.direction.map(|x| -x),
            _ => self.convex = !self.convex,
        }
        self
    }

    /// The surface `distance` further out of the material, or `None` where none is left.
    fn moved(mut self, distance: f64) -> Option<Self> {
        if matches!(self.shape, Shape::Plane) {
            for (at, along) in self.point.iter_mut().zip(self.direction) {
                *at += along * distance;
            }
            return Some(self);
        }
        self.radius += if self.convex { distance } else { -distance };
        (self.radius > WALL_TOLERANCE).then_some(self)
    }

    fn matches(&self, other: &Self) -> bool {
        let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let near = |a: f64, b: f64| (a - b).abs() <= WALL_TOLERANCE;
        let mut between = other.point;
        for (to, from) in between.iter_mut().zip(self.point) {
            *to -= from;
        }
        let along = dot(between, self.direction);
        let apart = dot(between, between).sqrt();
        let across = (dot(between, between) - along * along).max(0.0).sqrt();
        // How far the two directions lean apart, whichever way an axis is stated.
        let cosine = dot(self.direction, other.direction);
        let mut lean = other.direction;
        for (to, from) in lean.iter_mut().zip(self.direction) {
            *to -= from * cosine;
        }
        let parallel = dot(lean, lean).sqrt() <= 1e-9;
        let round = self.convex == other.convex && near(self.radius, other.radius);
        match (self.shape, other.shape) {
            (Shape::Plane, Shape::Plane) => parallel && cosine > 0.0 && near(along, 0.0),
            (Shape::Cylinder, Shape::Cylinder) => round && parallel && near(across, 0.0),
            (Shape::Sphere, Shape::Sphere) => round && near(apart, 0.0),
            (Shape::Torus(a), Shape::Torus(b)) => {
                round && parallel && near(apart, 0.0) && near(a, b)
            }
            _ => false,
        }
    }
}
