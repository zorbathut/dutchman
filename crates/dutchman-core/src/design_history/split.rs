//! Onshape splits: the body or faces, the tool plane or surface, and the kept side.
//!
//! Onshape names the split body and its tool by their ids in the stored shape before the
//! step, and can keep one side only. The kept side is carried as a direction in model space,
//! so the writer never has to know which way the source's tool was oriented.

use super::body::{combine_selection, earlier_results, historical, input_bodies};
use super::json::{kind, literal, payload, text, vector, xyz};
use super::ops::{refuse_stated, stated};
use super::{sketch::Sketches, Plan};
use serde_json::{json, Value};
use std::borrow::Cow;

type Projection = Result<(Value, Vec<String>), String>;
type V = [f64; 3];

/// Set on a split whose source uses up its surface tool; the design layer states every split
/// tool as unchanged and reports the difference as a loss.
pub(crate) const CONSUMED: &str = "dutchman:split_tools_consumed";
/// The loss that says so.
pub(crate) const CONSUMED_CODE: &str = "onshape/split.consumed-tool-retained";

/// Whether a split states its body, tool, method and kept pieces.
pub(super) fn states_completely(operation: &Value) -> bool {
    let mode = operation.pointer("/value/mode").unwrap_or(&Value::Null);
    kind(operation) == Some("split")
        && kind(mode) == Some("by_tools")
        && ["targets", "tools", "method", "kept"]
            .iter()
            .all(|key| mode.get(*key).is_some_and(stated))
}

/// What cuts the body.
struct Tool {
    row: Value,
    /// The tool's oriented normal, or why it has no single one.
    normal: Result<V, String>,
    dependencies: Vec<String>,
    /// The sheet body picked as the tool, as a generated-body selection.
    sheet: Option<Value>,
}

pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Projection {
    let value = payload(operation);
    refuse_stated(value, &["mode", "native_options", "source_settings"], &[])?;
    if value.get("native_options").is_some_and(stated) {
        return Err("it has split options that are not supported yet".into());
    }
    let settings = value.get("source_settings").and_then(Value::as_object);
    if settings.is_some_and(|fields| {
        fields
            .keys()
            .any(|key| key != CONSUMED && !super::json::records_dependencies(key))
    }) {
        return Err("it has split settings that are not supported yet".into());
    }
    let consumed = settings
        .and_then(|fields| fields.get(CONSUMED))
        .and_then(|option| literal(payload(option)))
        == Some(&Value::Bool(true));

    let mode = value.get("mode").ok_or("its split mode is not stated")?;
    match kind(mode) {
        Some("by_tools") => {}
        Some("mutual") => {
            return Err("trimming surfaces against each other is not supported yet".into())
        }
        _ => return Err("its split mode is not stated".into()),
    }
    refuse_stated(mode, &["kind", "targets", "tools", "method", "kept"], &[])?;
    let state = input_state(feature, plan)?;
    let state = state.as_deref();
    if cuts_faces(mode, state) {
        if consumed {
            return Err("splitting faces by a surface it uses up is not supported yet".into());
        }
        return face_split(mode, feature, plan, sketches, state);
    }
    match mode.get("method").and_then(kind) {
        Some("intersect") => {}
        Some("project") => {
            return Err("splitting faces along a projected curve is not supported yet".into())
        }
        _ => return Err("how its tool meets the body is not stated".into()),
    }
    let other_side = kept(mode.get("kept"), "bodies")?;
    let (targets, mut dependencies) = target(mode.get("targets"), feature, plan, state)?;
    let tool = tool(mode.get("tools"), feature, plan, sketches, state)?;
    dependencies.extend(tool.dependencies);
    let mut row = json!({"targets": targets, "tool": tool.row});
    if let Some(fields) = row.as_object_mut() {
        if let Some(other) = other_side {
            let normal = tool.normal?;
            let toward = if other { normal.map(|n| -n) } else { normal };
            fields.insert("kept".into(), xyz(toward));
        }
        if consumed {
            let sheet = tool
                .sheet
                .ok_or("the surface it uses up is not matched to an earlier step")?;
            fields.insert("consumed".into(), sheet);
        }
    }
    dependencies.sort();
    dependencies.dedup();
    Ok((json!({"kind": "split_body", "value": row}), dependencies))
}

/// Whether the split cuts faces of a body, which stays whole: it states that its pieces are
/// faces, or each of its targets is a face of the stored shape before it.
fn cuts_faces(mode: &Value, state: Option<&Value>) -> bool {
    if let Some(form) = mode.pointer("/kept/value/form").and_then(Value::as_str) {
        return form == "faces";
    }
    let picks = mode
        .pointer("/targets/picks/value")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    state.is_some_and(|state| {
        !picks.is_empty()
            && picks.iter().all(|pick| {
                held(pick, state, "body").is_none() && held(pick, state, "face").is_some()
            })
    })
}

/// A split of faces. It changes no volume, so targets or a tool that can't be used are handed
/// on as such: the writer leaves the step out with its reason and the history goes on.
fn face_split(
    mode: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    state: Option<&Value>,
) -> Projection {
    if kept(mode.get("kept"), "faces")?.is_some() {
        return Err("keeping one side of split faces is not supported yet".into());
    }
    let targets = historical(mode.get("targets"), feature, plan)
        .unwrap_or_else(|_| json!({"kind": "unresolved"}));
    let tools = mode.get("tools").unwrap_or(&Value::Null);
    let (tool, dependencies, whole) = match tool(Some(tools), feature, plan, sketches, state) {
        Ok(tool) if kind(&tool.row) == Some("plane") => (tool.row, tool.dependencies, true),
        // A picked face cuts along its whole plane only where the source extends it.
        Ok(tool) if kind(&tool.row) == Some("frame") => (
            json!({"kind": "plane", "value": {"frame": payload(&tool.row)}}),
            tool.dependencies,
            kind(tools) == Some("plane") || tools.get("extend").and_then(kind) == Some("extended"),
        ),
        _ => (json!({"kind": "unresolved"}), Vec::new(), true),
    };
    let method = match mode.get("method").and_then(kind) {
        Some("intersect") => json!({"kind": "surface_intersection", "extend": whole}),
        _ => json!({"kind": "projection"}),
    };
    Ok((
        json!({"kind": "split_face", "value": {
            "targets": targets, "tool": tool, "method": method, "pieces": "all",
        }}),
        dependencies,
    ))
}

/// `None` keeps every piece, in the stated `form`. `Some(false)` keeps the side the tool's normal points to and
/// `Some(true)` the other side.
fn kept(value: Option<&Value>, form: &str) -> Result<Option<bool>, String> {
    let value = value.ok_or("which pieces it keeps is not stated")?;
    match kind(value) {
        Some("all")
            if payload(value)
                .get("form")
                .is_none_or(|stated| stated.is_null() || stated.as_str() == Some(form)) =>
        {
            Ok(None)
        }
        Some("side") => match payload(value).get("side").and_then(literal) {
            Some(Value::Bool(other)) => Ok(Some(*other)),
            _ => Err("which side it keeps is not a fixed value".into()),
        },
        _ => Err("the pieces it keeps are not supported yet".into()),
    }
}

/// The stored shape just before a step, with every list in place, when the source has exactly
/// one.
pub(super) fn input_state<'a>(
    feature: &str,
    plan: &'a Plan,
) -> Result<Option<Cow<'a, Value>>, String> {
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = states.next();
    if states.next().is_some() {
        return Err("its input topology is ambiguous".into());
    }
    Ok(state.map(|state| plan.whole(state)))
}

/// The one pick of a selection in the state before the split.
fn one_pick<'a>(
    selection: Option<&'a Value>,
    what: &str,
    several: &str,
) -> Result<&'a Value, String> {
    let selection = selection.ok_or_else(|| format!("its {what} is not stated"))?;
    refuse_stated(selection, &["at", "picks"], &[])?;
    if selection.get("at").and_then(kind) != Some("input") {
        return Err(format!("its {what} is not picked in the shape before it"));
    }
    let picks = selection.get("picks").unwrap_or(&Value::Null);
    let pick = match (kind(picks), payload(picks).as_array().map(Vec::as_slice)) {
        (Some("named"), Some([pick])) => pick,
        (Some("named"), Some([_, _, ..])) => return Err(several.to_owned()),
        _ => return Err(format!("its {what} is not a named pick")),
    };
    refuse_stated(pick, &["target", "native", "witness", "resolved"], &[])?;
    Ok(pick)
}

/// The body or face of the stored state that a pick names, by its resolved identity or by the
/// source's own id for it.
pub(super) fn held<'a>(pick: &'a Value, state: &'a Value, what: &str) -> Option<&'a str> {
    if let Some(resolved) = pick.get("resolved").and_then(Value::as_array) {
        let [entity] = resolved.as_slice() else {
            return None;
        };
        return (kind(entity) == Some(what))
            .then(|| payload(entity).as_str())
            .flatten()
            .filter(|id| holds(state, id, what));
    }
    let native = pick.get("native").filter(|name| !name.is_null())?;
    let mut named = state
        .get("entity_names")?
        .as_array()?
        .iter()
        .filter(|row| {
            row.get("native") == Some(native)
                && row.pointer("/entity/kind").and_then(Value::as_str) == Some(what)
        })
        .filter_map(|row| row.pointer("/entity/value").and_then(Value::as_str));
    let id = named.next()?;
    (named.next().is_none() && holds(state, id, what)).then_some(id)
}

fn holds(state: &Value, id: &str, what: &str) -> bool {
    match what {
        "body" => state
            .get("bodies")
            .and_then(Value::as_array)
            .is_some_and(|bodies| bodies.iter().any(|body| body.as_str() == Some(id))),
        _ => owner(state, id).is_some(),
    }
}

/// The body a face of the stored state belongs to.
fn owner<'a>(state: &'a Value, face: &str) -> Option<&'a str> {
    state
        .get("face_owners")?
        .as_array()?
        .iter()
        .find(|row| text(row, "face") == Some(face))
        .and_then(|row| text(row, "body"))
}

fn faces_of<'a>(state: &'a Value, body: &str) -> Vec<&'a str> {
    state
        .get("face_owners")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| text(row, "body") == Some(body))
        .filter_map(|row| text(row, "face"))
        .collect()
}

fn target(
    selection: Option<&Value>,
    feature: &str,
    plan: &Plan,
    state: Option<&Value>,
) -> Projection {
    let pick = one_pick(
        selection,
        "split body",
        "splitting several bodies at once is not supported yet",
    )?;
    if let Some(body) = state.and_then(|state| held(pick, state, "body")) {
        return earlier_results(vec![body.to_owned()], feature, plan)
            .map_err(|_| "its split body has no single earlier step that made it".to_owned());
    }
    combine_selection(selection, feature, plan, input_bodies)
        .map_err(|_| "its split body is not in the stored shape before it".to_owned())
}

fn tool(
    tools: Option<&Value>,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    state: Option<&Value>,
) -> Result<Tool, String> {
    let tools = tools.ok_or("its splitting tool is not stated")?;
    match kind(tools) {
        Some("plane") => constructed_plane(tools, feature, plan, state),
        Some("geometry") => {
            refuse_stated(tools, &["kind", "tools", "extend"], &[])?;
            let extend = match tools.get("extend") {
                Some(extend) if kind(extend) == Some("off") => false,
                Some(extend)
                    if kind(extend) == Some("extended")
                        && extend.get("method").is_none_or(Value::is_null) =>
                {
                    true
                }
                Some(_) => return Err("how its splitting tool extends is not supported yet".into()),
                None => return Err("whether its splitting tool extends is not stated".into()),
            };
            let pick = one_pick(
                tools.get("tools"),
                "splitting tool",
                "splitting by several tools at once is not supported yet",
            )?;
            if let Some(plane) = plane_pick(pick, feature, plan)? {
                return Ok(plane);
            }
            surface(pick, extend, feature, plan, sketches, state)
        }
        Some("silhouette") => Err("splitting along an outline is not supported yet".into()),
        _ => Err("its splitting tool is not supported yet".into()),
    }
}

/// A tool stated as a plane construction: a datum or origin plane it coincides with, or the
/// frame the source resolved.
fn constructed_plane(
    construction: &Value,
    feature: &str,
    plan: &Plan,
    state: Option<&Value>,
) -> Result<Tool, String> {
    if construction.get("resolved_in").is_some_and(stated) {
        return Err(
            "a splitting plane that depends on the configuration is not supported yet".into(),
        );
    }
    let inputs = construction
        .get("inputs")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if let ([input], false) = (
        inputs,
        ["after", "mode", "solution"]
            .iter()
            .any(|key| construction.get(*key).is_some_and(stated)),
    ) {
        let coincident = input.get("value").is_none_or(Value::is_null)
            && input
                .pointer("/role/relation/kind")
                .and_then(Value::as_str)
                .is_none_or(|relation| relation == "coincident");
        let reference = input.get("reference").unwrap_or(&Value::Null);
        let found = match kind(reference) {
            _ if !coincident => None,
            Some("picks") => {
                let pick = one_pick(
                    Some(payload(reference)),
                    "splitting plane",
                    "splitting by several planes at once is not supported yet",
                )?;
                match plane_pick(pick, feature, plan)? {
                    Some(plane) => Some(plane),
                    None => state
                        .and_then(|state| held(pick, state, "face").map(|face| (state, face)))
                        .map(|(state, face)| flat_face(state, face))
                        .transpose()?,
                }
            }
            Some("built") if kind(payload(reference)) == Some("plane") => {
                payload(reference).get("resolved").map(frame).transpose()?
            }
            _ => None,
        };
        if let Some(mut plane) = found {
            if input.get("reversed").and_then(Value::as_bool) == Some(true) {
                plane.normal = plane.normal.map(|normal| normal.map(|n| -n));
            }
            return Ok(plane);
        }
    }
    construction
        .get("resolved")
        .ok_or_else(|| "its splitting plane is not resolved".to_owned())
        .and_then(frame)
}

/// The step a pick's target names, which can be a datum.
pub(super) fn named_datum(target: &Value) -> Option<&str> {
    match kind(target)? {
        "datum" => text(payload(target), "feature"),
        "feature" | "feature_result" => payload(target).as_str(),
        "native" => target
            .pointer("/value/within")
            .filter(|within| kind(within) == Some("feature"))
            .and_then(|within| payload(within).as_str()),
        _ => None,
    }
}

/// The datum or origin plane a pick names, `None` when it names something else.
fn plane_pick(pick: &Value, feature: &str, plan: &Plan) -> Result<Option<Tool>, String> {
    let target = pick.get("target").unwrap_or(&Value::Null);
    match kind(target) {
        Some("datum") if payload(target).get("part").is_some_and(stated) => {
            return Err("splitting by one part of a datum is not supported yet".into());
        }
        Some("principal") => return principal(payload(target)).map(Some),
        _ => {}
    }
    let Some((id, row)) = named_datum(target).and_then(|id| Some((id, plan.features.get(id)?)))
    else {
        return Ok(None);
    };
    if row
        .pointer("/definition/operation/kind")
        .and_then(Value::as_str)
        != Some("datum")
    {
        return Ok(None);
    }
    if !plan
        .positions
        .get(id)
        .zip(plan.positions.get(feature))
        .is_some_and(|(before, current)| before < current)
    {
        return Err("its splitting plane does not come before it".into());
    }
    let datum = super::datum::project_in(row, plan)
        .map_err(|why| format!("its splitting plane is not placed: {why}"))?;
    if kind(&datum) != Some("datum_plane") {
        return Err("its splitting datum is not a plane".into());
    }
    Ok(Some(Tool {
        row: json!({"kind": "plane", "value": {"plane": id}}),
        normal: datum
            .pointer("/value/frame/normal")
            .and_then(vector)
            .and_then(unit)
            .ok_or_else(|| "its splitting plane has no normal".to_owned()),
        dependencies: vec![id.to_owned()],
        sheet: None,
    }))
}

fn principal(target: &Value) -> Result<Tool, String> {
    if target.get("container").is_some_and(stated) {
        return Err("splitting by another component's origin plane is not supported yet".into());
    }
    let normal = match text(target, "entity") {
        Some("xy_plane") => [0.0, 0.0, 1.0],
        Some("yz_plane") => [1.0, 0.0, 0.0],
        Some("xz_plane") => [0.0, 1.0, 0.0],
        _ => return Err("its splitting tool is not a plane".into()),
    };
    let mut plane = placed([0.0; 3], normal);
    if text(target, "entity") == Some("xz_plane") {
        // The reference names the plane, not which way it faces.
        plane.normal = Err("which way its origin plane faces is not stated".into());
    }
    Ok(plane)
}

fn frame(resolved: &Value) -> Result<Tool, String> {
    let origin = resolved.get("origin").and_then(vector);
    let normal = resolved.get("normal").and_then(vector).and_then(unit);
    match (origin, normal) {
        (Some(origin), Some(normal)) => Ok(placed(origin, normal)),
        _ => Err("its splitting plane is not placed".into()),
    }
}

fn placed(origin: V, normal: V) -> Tool {
    Tool {
        row: json!({"kind": "frame", "value": {"origin": xyz(origin), "normal": xyz(normal)}}),
        normal: Ok(normal),
        dependencies: Vec::new(),
        sheet: None,
    }
}

fn unit(v: V) -> Option<V> {
    let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    (length.is_finite() && length > 1e-12).then(|| v.map(|c| c / length))
}

/// The plane of a flat face of the stored state, facing the way the face does.
fn flat_face(state: &Value, face: &str) -> Result<Tool, String> {
    const CURVED: &str = "splitting by a curved surface is supported only for the surface extrude of a sketch; this one is not supported yet";
    let row = state
        .get("face_geometry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| text(row, "face") == Some(face))
        .ok_or("the shape of its splitting face is not stored")?;
    let surface = row.get("surface").unwrap_or(&Value::Null);
    if kind(surface) != Some("plane") {
        return Err(CURVED.into());
    }
    let mut plane = frame(surface)?;
    if row.get("reversed").and_then(Value::as_bool) == Some(true) {
        plane.normal = plane.normal.map(|normal| normal.map(|n| -n));
    }
    Ok(plane)
}

/// A face or a surface body as the tool. The surface extrude of a sketch stays tied to its
/// sketch; any other flat face splits along its plane.
fn surface(
    pick: &Value,
    extend: bool,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    state: Option<&Value>,
) -> Result<Tool, String> {
    let state =
        state.ok_or("the shape before it is not stored, so its splitting tool is unknown")?;
    let picked_body = held(pick, state, "body");
    let picked_face = held(pick, state, "face");
    let Some(body) = picked_body.or_else(|| picked_face.and_then(|face| owner(state, face))) else {
        return omitted_sheet(pick, extend, feature, plan, sketches, state)?
            .ok_or_else(|| "its splitting tool is not in the stored shape before it".into());
    };
    let faces = faces_of(state, body);
    let sole_face = match faces.as_slice() {
        [face] => Some(*face),
        _ => None,
    };
    let flat = picked_face.or(sole_face).map(|face| flat_face(state, face));
    let made = earlier_results(vec![body.to_owned()], feature, plan);
    // One face of a surface with several is not the whole swept sketch.
    let whole = picked_body.is_some() || faces.len() == 1;
    let maker = made
        .as_ref()
        .ok()
        .and_then(|(_, makers)| makers.first())
        .filter(|maker| {
            let native = source_id(state, body);
            let names = [Some(maker.as_str()), Some(body), native];
            whole && untouched(maker, &names, feature, plan)
        });
    let swept = match maker.and_then(|maker| Some((maker, sheet_extrude(maker, plan)?))) {
        Some((maker, extrude)) => Some(swept_sketch(extrude, extend, maker, plan, sketches)?),
        None => None,
    };
    let mut tool = match (swept, flat) {
        (Some(mut swept), flat) => {
            if let Some(Ok(plane)) = flat {
                swept.normal = plane.normal;
            }
            swept
        }
        (None, Some(plane)) => plane?,
        (None, None) => {
            return Err("splitting by this kind of surface is not supported yet".into());
        }
    };
    if let (Some(_), Ok((selection, makers))) = (picked_body, made) {
        tool.sheet = Some(selection);
        tool.dependencies.extend(makers);
    }
    Ok(tool)
}

/// The sheet of a surface extrude that the stored shape leaves out. The source's pick names
/// the extrude that made it, so the sheet is what that extrude sweeps from its one curve.
/// `None` when the pick proves no such sheet.
fn omitted_sheet(
    pick: &Value,
    extend: bool,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    state: &Value,
) -> Result<Option<Tool>, String> {
    let target = pick.get("target").unwrap_or(&Value::Null);
    let maker = payload(target)
        .get("within")
        .filter(|within| kind(within) == Some("feature"))
        .and_then(|within| payload(within).as_str());
    let native = pick.pointer("/native/value/value").and_then(Value::as_str);
    let (Some("native"), Some(maker), Some(native)) = (kind(target), maker, native) else {
        return Ok(None);
    };
    // A shape that names this id holds it as something else than a sheet of this step.
    let named = state
        .get("entity_names")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .any(|row| row.get("native") == pick.get("native"))
        });
    let earlier = plan
        .positions
        .get(maker)
        .zip(plan.positions.get(feature))
        .is_some_and(|(before, current)| before < current);
    let Some(extrude) = sheet_extrude(maker, plan) else {
        return Ok(None);
    };
    // Several curves can sweep several sheets, and the pick names only one of them.
    let one_curve = picked_curves(extrude.get("profile")).is_some_and(|curves| curves.len() == 1);
    let names = [Some(maker), Some(native)];
    if named || !earlier || !one_curve || !untouched(maker, &names, feature, plan) {
        return Ok(None);
    }
    if unattributed_between(maker, feature, plan) {
        return Err(
            "a step between its splitting surface and it picks geometry whose source step is not \
             stated, so the surface may have changed, which is not supported yet"
                .into(),
        );
    }
    let mut tool = swept_sketch(extrude, extend, maker, plan, sketches)?;
    tool.dependencies.push(maker.to_owned());
    Ok(Some(tool))
}

/// The source's own id of a body of the stored state.
fn source_id<'a>(state: &'a Value, body: &str) -> Option<&'a str> {
    state
        .get("entity_names")?
        .as_array()?
        .iter()
        .find(|row| row.pointer("/entity/value").and_then(Value::as_str) == Some(body))?
        .pointer("/native/value/value")?
        .as_str()
}

/// The operands of an undrafted surface extrude along its sketch's normal.
fn sheet_extrude<'a>(maker: &str, plan: &'a Plan) -> Option<&'a Value> {
    let operation = plan.features.get(maker)?.pointer("/definition/operation")?;
    let value = payload(operation);
    (kind(operation) == Some("extrude")
        && value.pointer("/output/body/kind").and_then(Value::as_str) == Some("sheet")
        && value.get("direction").and_then(kind) == Some("profile_normal")
        && !value.get("draft").is_some_and(stated))
    .then_some(value)
}

/// Whether no step between `maker` and the split names the surface by any of `names`, so it
/// still is what its sketch sweeps.
fn untouched(maker: &str, names: &[Option<&str>], feature: &str, plan: &Plan) -> bool {
    between(maker, feature, plan).is_some_and(|operations| {
        !operations.into_iter().any(|operation| {
            let mut stated = Vec::new();
            crate::assembly::strings(operation, &mut stated);
            stated.iter().any(|name| names.contains(&Some(*name)))
        })
    })
}

/// The operations between `maker` and `feature` that can change a body, or `None` when the
/// place of either step is not known.
fn between<'a>(maker: &str, feature: &str, plan: &'a Plan) -> Option<Vec<&'a Value>> {
    let (made, used) = (plan.positions.get(maker)?, plan.positions.get(feature)?);
    Some(
        plan.features
            .iter()
            .filter(|(id, _)| {
                plan.positions
                    .get(*id)
                    .is_some_and(|position| position > made && position < used)
            })
            .filter_map(|(_, row)| row.pointer("/definition/operation"))
            .filter(|operation| !matches!(kind(operation), Some("sketch" | "datum")))
            .collect(),
    )
}

/// Whether a step between `maker` and `feature` picks something by the source's own id alone.
/// Such a pick can be the surface under another of its ids: a body has one, each of its faces
/// has its own, and no stored shape says which belong together.
fn unattributed_between(maker: &str, feature: &str, plan: &Plan) -> bool {
    between(maker, feature, plan)
        .is_none_or(|operations| operations.into_iter().any(picks_unattributed))
}

fn picks_unattributed(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(picks_unattributed),
        Value::Object(fields) => {
            let unattributed = fields.get("target").is_some_and(|target| {
                kind(target) == Some("native")
                    && payload(target).get("within").is_none_or(Value::is_null)
            }) && fields
                .get("resolved")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
            unattributed || fields.values().any(picks_unattributed)
        }
        _ => false,
    }
}

/// The sketch curves a surface extrude sweeps, as a tool of their own.
fn swept_sketch(
    extrude: &Value,
    extend: bool,
    maker: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<Tool, String> {
    let profile = extrude.get("profile");
    let curves = picked_curves(profile);
    // The curves name their sketch; a picked open curve is no boundary to prove here.
    let whole = match curves.as_ref() {
        Some(curves) => {
            let mut owners = curves.iter().map(|curve| sketches.sketch_of(curve));
            let sketch = owners
                .next()
                .flatten()
                .ok_or("the curve of its splitting surface is not in a sketch")?;
            if owners.any(|owner| owner != Some(sketch)) {
                return Err("its splitting surface is swept from several sketches".into());
            }
            Some(sketch_profile(sketch))
        }
        None => None,
    };
    let (sketch, carrier) = super::ops::profile(whole.as_ref().or(profile), maker, plan, sketches)?;
    let (sketch, carrier) = (sketch.to_owned(), carrier.to_owned());
    let mut value = json!({"sketch": sketch, "extend": extend});
    if let (Some(curves), Some(fields)) = (curves, value.as_object_mut()) {
        fields.insert("curves".into(), json!(curves));
    }
    Ok(Tool {
        row: json!({"kind": "sketch", "value": value}),
        normal: Err("which side of a bent splitting surface is kept is not supported yet".into()),
        dependencies: vec![carrier],
        sheet: None,
    })
}

/// The sketch curves a profile picks, when it picks curves only.
fn picked_curves(profile: Option<&Value>) -> Option<Vec<&str>> {
    let picks = profile?.pointer("/picks/value")?.as_array()?;
    if picks.is_empty() {
        return None;
    }
    picks
        .iter()
        .map(|pick| {
            let target = pick.get("target")?;
            (kind(target) == Some("sketch_entity"))
                .then(|| payload(target).as_str())
                .flatten()
        })
        .collect()
}

fn sketch_profile(sketch: &str) -> Value {
    json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
        {"target": {"kind": "sketch", "value": sketch}},
    ]}})
}

/// The whole sketch as the profile, when a surface extrude picks its every drawn curve one by
/// one. An open curve bounds no region, so such an extrude is written from its whole sketch.
pub(super) fn whole_sheet_profile(operation: &Value, sketches: &Sketches<'_>) -> Option<Value> {
    if operation
        .pointer("/output/body/kind")
        .and_then(Value::as_str)
        != Some("sheet")
    {
        return None;
    }
    let mut picked = picked_curves(operation.get("profile"))?;
    let sketch = sketches.sketch_of(picked.first()?)?;
    let (_, entities, _) = sketches.build(sketch).ok()?;
    let mut drawn: Vec<&str> = entities
        .iter()
        .filter(|row| {
            row.get("construction").and_then(Value::as_bool) != Some(true)
                && row.get("geometry").and_then(kind) != Some("point")
        })
        .filter_map(|row| text(row, "id"))
        .collect();
    drawn.sort_unstable();
    picked.sort_unstable();
    (drawn == picked).then(|| sketch_profile(sketch))
}

#[cfg(test)]
mod tests;
