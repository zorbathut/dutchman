//! Sheet-metal operands carried over from the design-first sheet reader.
use serde_json::{json, Value};

use super::json::{kind, payload, text};
use super::parameters::Binder;
use super::pick::{states_only, NAME_AND_WITNESS};
use super::sketch::Sketches;
use super::Plan;

mod chain;
mod onshape_corner;

const RADIUS_ASSUMED: &str = "the bend radius of its sheet-metal rule is taken as the inside radius; the file doesn't say which radius it is";
const RULE_RELIEF_DROPPED: &str =
    "the bend relief of its sheet-metal rule isn't kept; a bend over a whole edge has no notch";
const RELIEF_DROPPED: &str =
    "its bend relief isn't kept; a flange over a whole edge has no notch at its ends";
const PARTIAL_RELIEF: &str = "the reliefs beside the ends where its flange stops short are the ones SolidCraft cuts by its sheet rule; the source's reliefs there are not read";
/// Onshape cuts the sheet back to the bend line along the whole edge, not only under the flange,
/// and sizes the reliefs by scales whose length basis isn't established.
const ONSHAPE_PARTIAL: &str = "a flange over only part of its edge is not supported yet for Onshape: Onshape also trims the rest of that edge back to the bend and cuts its own bend reliefs, which a SolidCraft flange doesn't do";
const FACTOR_DROPPED: &str = "its neutral factor isn't kept, because it is not a number from 0 to 1; the flat pattern uses SolidCraft's default";
const ATTACHED_FACTOR_DROPPED: &str =
    "its own neutral factor isn't kept; its bends unfold by the rule of the sheet it is attached to";
const TWO_SIDED_WIDTH: &str = "its width runs to both sides of the profile, so it is written as one sweep from a copy of the profile at the far side; a later change of the profile sketch doesn't change the copy";

pub(super) fn project(
    sheet: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Result<(Value, Vec<String>), String> {
    // The reader keeps an Inventor corner seam in its native form, with its gap, overlap, and
    // relief as options. Name the seam before the option checks list those keys.
    if sheet.pointer("/kind/kind").and_then(Value::as_str) == Some("native")
        && sheet.pointer("/kind/value").and_then(Value::as_str)
            == Some("inventor:SheetMetalCornerSeam")
    {
        return Err("Inventor corner seams aren't supported yet".into());
    }
    let (governed, inherited_unread) = governed(sheet, feature, plan, binder)?;
    let sheet = &governed;
    let source_settings = unread_source_settings(sheet, plan);
    if source_settings > 0 && !defers_options(sheet) {
        return Err("sheet-metal source_settings are not supported yet; their construction has no established SolidCraft equivalent".into());
    }
    let mut row = if sheet.pointer("/kind/kind").and_then(Value::as_str) == Some("flange") {
        flange(sheet, feature, plan, binder)?
    } else {
        operation(sheet, feature, sketches, binder, plan)?
    };
    if let (Some(shape), Some(fields)) = (
        unread_bend_relief(sheet, feature, plan),
        row.get_mut("value").and_then(Value::as_object_mut),
    ) {
        fields.insert("unread_bend_relief".into(), json!(shape));
    }
    let read = row
        .get_mut("value")
        .and_then(Value::as_object_mut)
        .and_then(|fields| fields.get(READ_OPTIONS).cloned())
        .unwrap_or(Value::Null);
    if inherited_unread || unread_options(sheet, &read, plan) || source_settings > 0 {
        if let Some(fields) = row.get_mut("value").and_then(Value::as_object_mut) {
            fields.insert("unread_sheet_options".into(), json!(true));
            if source_settings > 0 {
                fields.insert(
                    "unread_source_settings_count".into(),
                    json!(source_settings),
                );
            }
        }
    }
    let mut dependencies = Vec::new();
    if let Some(sketch) = row
        .pointer("/value/profile/value")
        .and_then(Value::as_str)
        .or_else(|| {
            row.pointer("/value/profile/value/sketch")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            row.pointer("/value/construction/profile/value/sketch")
                .and_then(Value::as_str)
        })
        .or_else(|| row.pointer("/value/line/sketch").and_then(Value::as_str))
    {
        dependencies.push(super::ops::carrier(sketch, feature, plan, sketches)?.to_owned());
    }
    Ok((row, dependencies))
}

// These codec options duplicate typed operands. Compare the complete representation,
// including selection order, provenance and witnesses; resolving to the same geometry
// is not evidence that a different recipe means the same thing.
pub(super) fn checked_attachment_options(sheet: &Value) -> Result<Value, String> {
    let mut checked = sheet.clone();
    let operation = sheet.pointer("/kind/kind").and_then(Value::as_str);
    if !matches!(operation, Some("attached_plate" | "attached_bend")) {
        return Ok(checked);
    }
    let Some(options) = sheet.get("native_options").and_then(Value::as_object) else {
        return Ok(checked);
    };
    for (name, option) in options {
        let expected = match name.as_str() {
            "inventor:attachment_edges" => sheet
                .pointer("/kind/value/attachment")
                .filter(|v| !v.is_null())
                .map(|v| json!({"kind":"ordered_selection","value":v})),
            "inventor:attachment" if operation == Some("attached_bend") => sheet
                .pointer("/kind/value/attachment/native")
                .and_then(Value::as_array)
                .filter(|v| v.len() == 1)
                .and_then(|v| v.first())
                .and_then(Value::as_str)
                .map(|v| json!({"kind":"text","value":{"kind":"literal","value":v}})),
            "inventor:paired_plate" if operation == Some("attached_bend") => sheet
                .pointer("/kind/value/plate")
                .and_then(Value::as_str)
                .map(|v| json!({"kind":"text","value":{"kind":"literal","value":v}})),
            _ if operation == Some("attached_bend") => {
                let path = match name.as_str() {
                    "inventor:minimum_remnant" => "/kind/value/relief/minimum_remnant",
                    "inventor:relief_depth" => "/kind/value/relief/depth",
                    "inventor:relief_width" => "/kind/value/relief/width",
                    "inventor:seam_gap" => "/kind/value/relief/seam_gap",
                    "inventor:transition_radius" => "/kind/value/transition_radius",
                    _ => "",
                };
                if path.is_empty() {
                    None
                } else {
                    sheet
                        .pointer(path)
                        .filter(|v| !v.is_null())
                        .map(|v| json!({"kind":"length","value":v}))
                }
            }
            _ => None,
        };
        let expected = expected.ok_or_else(|| format!(
            "sheet-metal native option {name} is not supported yet; it has no matching typed operand"
        ))?;
        if *option != expected {
            return Err(format!(
                "sheet-metal native option {name} is not supported yet; it differs from its typed operand"
            ));
        }
    }
    if let Some(options) = checked
        .get_mut("native_options")
        .and_then(Value::as_object_mut)
    {
        options.clear();
    }
    Ok(checked)
}

/// `sheet` with the rule that governs it (`governing_sheet`), and whether applying that rule
/// left options unread. The rule is copied as values, so what it left unread is found here.
fn governed(
    sheet: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<(Value, bool), String> {
    let governed = governing_sheet(sheet, feature, plan, binder)?;
    if governed == *sheet {
        return Ok((governed, false));
    }
    // `governing_sheet` passes at most one application before this step.
    let mut unread = false;
    for id in plan
        .order
        .scopes
        .iter()
        .find(|scope| scope.members.iter().any(|id| id == feature))
        .into_iter()
        .flat_map(|scope| scope.members.iter().take_while(|id| id.as_str() != feature))
    {
        let Some(record) = plan.features.get(id) else {
            continue;
        };
        let Some(application) = record
            .pointer("/definition/operation")
            .filter(|operation| kind(operation) == Some("sheet_metal"))
            .map(payload)
            .filter(|sheet| {
                sheet.pointer("/kind/kind").and_then(Value::as_str) == Some("apply_rule")
            })
        else {
            continue;
        };
        if super::suppressed(record)? == Some(true) {
            continue;
        }
        unread |= unread_options(application, &Value::Null, plan)
            || unread_source_settings(application, plan) > 0;
    }
    Ok((governed, unread))
}

// A rule applies only within its own ordered scope. Multiple preceding applications
// cannot be assigned to a body without an explicit rule reference.
fn governing_sheet(
    sheet: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let mut sheet = sheet.clone();
    let is_flange = sheet.pointer("/kind/kind").and_then(Value::as_str) == Some("flange");
    if !matches!(
        sheet.pointer("/kind/kind").and_then(Value::as_str),
        Some("wall" | "flange" | "bend" | "attached_bend")
    ) || sheet
        .pointer("/kind/value/rule")
        .is_some_and(|v| !v.is_null())
    {
        return Ok(sheet);
    }
    let scope = plan
        .order
        .scopes
        .iter()
        .find(|scope| scope.members.iter().any(|id| id == feature));
    let mut candidates = Vec::new();
    if let Some(scope) = scope {
        for id in scope.members.iter().take_while(|id| id.as_str() != feature) {
            let Some(record) = plan.features.get(id) else {
                continue;
            };
            if super::suppressed(record)? == Some(true) {
                continue;
            }
            let Some(operation) = record.pointer("/definition/operation") else {
                continue;
            };
            if kind(operation) == Some("sheet_metal")
                && payload(operation)
                    .pointer("/kind/kind")
                    .and_then(Value::as_str)
                    == Some("apply_rule")
            {
                if plan.owners.get(id) != plan.owners.get(feature) {
                    return Err("a sheet-metal rule is applied in another component, and the file does not state whether it governs this step".into());
                }
                candidates.push((id, payload(operation)));
            }
        }
    }
    if candidates.len() > 1 {
        return Err(
            "its governing sheet-metal rule is ambiguous; state one rule for this body".into(),
        );
    }
    if let Some((id, candidate)) = candidates.first() {
        let operands = applied_rule(candidate, id, plan, binder)?;
        if let Some(data) = sheet
            .pointer_mut("/kind/value")
            .and_then(Value::as_object_mut)
        {
            if is_flange {
                data.entry("bend")
                    .or_insert_with(|| json!({"radius_side":"inside"}));
            }
            data.insert(
                "rule".into(),
                json!({
                    "thickness": {"kind":"literal","value":operands.get("thickness")},
                    "bend_radius": {"kind":"literal","value":operands.get("bend_radius")},
                    "k_factor": {"kind":"literal","value":operands.get("neutral_factor")}
                }),
            );
            if matches!(data.get("inside_radius"), None | Some(Value::Null))
                && data.contains_key("plate")
            {
                data.insert(
                    "inside_radius".into(),
                    json!({"kind":"literal","value":operands.get("bend_radius")}),
                );
            }
        }
    }
    Ok(sheet)
}

// A rule that is applied by itself, or handed to another step, states no reading of its own,
// so one that needs an assumption is refused here.
fn stated_rule(
    data: &Value,
    feature: &str,
    row: &mut Value,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<(), String> {
    let assumed = rule(data, feature, row, plan, binder)?;
    if assumed.contains(&RADIUS_ASSUMED) {
        return Err("its sheet-metal rule radius side is not supported yet".into());
    }
    if !assumed.is_empty() {
        return Err("its sheet-metal rule bend relief is not supported yet".into());
    }
    Ok(())
}

fn applied_rule(
    sheet: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let data = sheet
        .pointer("/kind/value")
        .ok_or("its sheet-metal rule operands are missing")?;
    super::ops::refuse_stated(
        data,
        &["rule"],
        &[("bodies", "sheet-metal rule body selection")],
    )?;
    if data.get("rule").is_none_or(Value::is_null) {
        return Err("its sheet-metal rule is missing".into());
    }
    let mut operands = json!({});
    stated_rule(data, feature, &mut operands, plan, binder)?;
    for name in ["thickness", "bend_radius", "neutral_factor"] {
        if operands.get(name).is_none() {
            return Err(format!("its sheet-metal rule {name} is missing"));
        }
    }
    Ok(operands)
}

/// The field of a projected row that lists the native options its operands came from.
pub(super) const READ_OPTIONS: &str = "read_sheet_options";

/// Whether the list `read` of used native options holds `key`.
pub(super) fn is_read(read: &Value, key: &str) -> bool {
    read.as_array()
        .is_some_and(|read| read.iter().any(|used| used.as_str() == Some(key)))
}

/// Whether options that are not read can wait. A step that only applies a rule builds nothing
/// itself: the SolidWorks reader keeps its own dimensions there, and they reach every step the
/// rule governs.
fn defers_options(sheet: &Value) -> bool {
    checked_construction(sheet)
        || sheet.pointer("/kind/kind").and_then(Value::as_str) == Some("apply_rule")
}

// Only constructions whose rebuilt geometry can be checked may defer option maps.
fn checked_construction(sheet: &Value) -> bool {
    matches!(
        sheet.pointer("/kind/kind").and_then(Value::as_str),
        Some("wall" | "contour_flange" | "flange")
    )
}

fn unread_options(sheet: &Value, read: &Value, plan: &Plan) -> bool {
    let nonempty = |value: &Value| {
        value
            .get("native_options")
            .and_then(Value::as_object)
            .is_some_and(|fields| !fields.is_empty())
    };
    sheet
        .get("native_options")
        .and_then(Value::as_object)
        .is_some_and(|fields| fields.keys().any(|key| !is_read(read, key)))
        || sheet.pointer("/kind/value/rule").is_some_and(|rule| {
            nonempty(rule)
                || rule.as_str().is_some_and(|id| {
                    super::json::rows(plan.design, "sheet_metal_rules")
                        .any(|rule| text(rule, "id") == Some(id) && nonempty(rule))
                })
        })
}

// An Onshape rule names only the shape of its bend relief, its size being a ratio the
// design layer doesn't carry. No bend of a base sheet or of a full-edge flange is cut by it,
// and rebuilt geometry is checked, so the shape is reported rather than stopping the sheet.
fn unread_bend_relief(sheet: &Value, feature: &str, plan: &Plan) -> Option<String> {
    if !feature.starts_with("onshape:") {
        return None;
    }
    let rule = sheet.pointer("/kind/value/rule")?.as_str()?;
    let relief = super::json::rows(plan.design, "sheet_metal_rules")
        .find(|row| text(row, "id") == Some(rule))?
        .pointer("/bend/relief")?;
    let shape = relief.get("shape")?;
    kind(shape).or_else(|| shape.as_str()).map(str::to_owned)
}

// NativeOption states value types, not codec-key semantics. Typed shape operands
// still pass through their own checks before any opaque settings can be deferred.
fn unread_source_settings(sheet: &Value, plan: &Plan) -> usize {
    let count = |value: &Value| {
        value
            .get("source_settings")
            .and_then(Value::as_object)
            .map_or(0, |fields| fields.len())
    };
    let rule_count = sheet.pointer("/kind/value/rule").map_or(0, |rule| {
        if let Some(id) = rule.as_str() {
            super::json::rows(plan.design, "sheet_metal_rules")
                .find(|rule| text(rule, "id") == Some(id))
                .map_or(0, count)
        } else {
            count(rule)
        }
    });
    count(sheet).saturating_add(rule_count)
}

// Rules are operands, not opaque native settings. Keep unknown settings visible.
// Returns the readings of the rule that the source does not state.
fn rule(
    data: &Value,
    feature: &str,
    row: &mut Value,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Vec<&'static str>, String> {
    let mut assumed = Vec::new();
    let Some(rule) = data.get("rule").filter(|v| !v.is_null()) else {
        return Ok(assumed);
    };
    let resolved;
    let rule = if rule.is_object() {
        rule
    } else {
        let id = rule
            .as_str()
            .ok_or("its sheet-metal rule is not resolved yet")?;
        let rules = plan
            .design
            .get("sheet_metal_rules")
            .and_then(Value::as_array)
            .filter(|rows| rows.len() <= 100_000)
            .ok_or("its sheet-metal rule is not resolved yet")?;
        let mut matches = rules.iter().filter(|rule| text(rule, "id") == Some(id));
        let rule = matches
            .next()
            .ok_or("its sheet-metal rule is not resolved yet")?;
        if matches.next().is_some() {
            return Err("its sheet-metal rule identity is ambiguous".into());
        }
        super::ops::refuse_stated(
            rule,
            &[
                "id",
                "scope",
                "name",
                "thickness",
                "bend",
                "allowance",
                "native_ref",
                "native_options",
                "source_settings",
            ],
            &[],
        )?;
        let bend = rule
            .get("bend")
            .ok_or("its sheet-metal rule bend is missing")?;
        // An Onshape relief may state its shape, which `unread_bend_relief` reports; a stated
        // width or depth there is a number that would be lost. The relief of another source
        // is dropped as an assumption.
        let onshape = feature.starts_with("onshape:");
        super::ops::refuse_stated(bend, &["radius", "radius_side", "relief"], &[])?;
        if let Some(relief) = bend.get("relief").filter(|v| !v.is_null()) {
            if onshape {
                super::ops::refuse_stated(relief, &["shape"], &[])
                    .map_err(|why| format!("its sheet-metal rule bend relief: {why}"))?;
            }
        }
        if bend.get("radius").is_some_and(super::ops::stated) {
            match bend.get("radius_side").filter(|v| !v.is_null()) {
                None => assumed.push(RADIUS_ASSUMED),
                Some(side) if side.as_str() == Some("inside") => {}
                Some(_) => {
                    return Err("its sheet-metal rule radius side is not supported yet".into())
                }
            }
        }
        // A bend over a whole edge has no notch. A partial flange takes this out again.
        if !onshape && bend.get("relief").is_some_and(super::ops::stated) {
            assumed.push(RULE_RELIEF_DROPPED);
        }
        let allowance = rule.get("allowance").filter(|v| !v.is_null());
        if allowance.is_some_and(|v| kind(v) != Some("k_factor")) {
            return Err("its sheet-metal rule allowance is not supported yet".into());
        }
        resolved = json!({"thickness":rule.get("thickness"), "bend_radius":bend.get("radius"),
        "k_factor":allowance.map(payload)});
        &resolved
    };
    super::ops::refuse_stated(rule, &["thickness", "bend_radius", "k_factor"], &[])
        .map_err(|why| format!("its sheet-metal rule: {why}"))?;
    for (source, target) in [
        ("thickness", "thickness"),
        ("bend_radius", "bend_radius"),
        ("k_factor", "neutral_factor"),
    ] {
        // An operation can state a bend radius of its own in place of its rule's.
        if source == "bend_radius" && row.get(target).is_some() {
            continue;
        }
        if let Some(value) = rule.get(source).filter(|v| !v.is_null()) {
            let value = match source {
                "k_factor" => binder.plain(value),
                _ => binder.number(value),
            }
            .map_err(|why| format!("its sheet-metal rule {source}: {why}"))?;
            if (source == "thickness" && value <= 0.0)
                || (source == "bend_radius" && value < 0.0)
                || (source == "k_factor" && !(0.0..=1.0).contains(&value))
            {
                return Err(format!(
                    "its sheet-metal rule {source} is outside the supported range"
                ));
            }
            if row
                .get(target)
                .is_some_and(|old| old.as_f64() != Some(value))
            {
                return Err(format!(
                    "its sheet-metal rule {source} conflicts with the operation"
                ));
            }
            if let Some(fields) = row.as_object_mut() {
                fields.insert(target.into(), json!(value));
            }
        }
    }
    Ok(assumed)
}

/// Records the readings that the source does not state on a projected row. The writer keeps
/// such a feature only when the rebuilt body matches the stored one.
fn assume(row: &mut Value, assumed: &[&str]) {
    if assumed.is_empty() {
        return;
    }
    if let Some(fields) = row.get_mut("value").and_then(Value::as_object_mut) {
        fields.insert("assumptions".into(), json!(assumed));
    }
}

fn operation(
    sheet: &Value,
    feature: &str,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
    plan: &Plan,
) -> Result<Value, String> {
    super::ops::refuse_stated(sheet, &["kind", "native_options", "source_settings"], &[])?;
    for key in ["native_options", "source_settings"] {
        if defers_options(sheet) && sheet.get(key).is_some_and(Value::is_object) {
            continue;
        }
        if sheet
            .get(key)
            .and_then(Value::as_object)
            .is_none_or(|v| !v.is_empty())
        {
            let names = sheet
                .get(key)
                .and_then(Value::as_object)
                .map(|fields| {
                    fields
                        .keys()
                        .take(8)
                        .map(|key| key.chars().take(128).collect::<String>())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "unresolved fields".into());
            return Err(format!("sheet-metal {key} ({names}) are not supported yet; their construction has no established SolidCraft equivalent"));
        }
    }
    let operation = sheet.get("kind").ok_or("a sheet-metal kind is missing")?;
    let data = payload(operation);
    match kind(operation) {
        Some("apply_rule") => {
            let operands = applied_rule(sheet, feature, plan, binder)?;
            Ok(json!({"kind":"sheet_metal_rule", "value":operands}))
        }
        Some("hem") => {
            let reason = if data.get("side").is_none() {
                "a hem with unresolved fold direction is not supported yet"
            } else {
                match kind(data.get("form").unwrap_or(&Value::Null)) {
                    Some("rolled") => "a rolled hem is not supported yet",
                    Some("teardrop") => "a teardrop hem is not supported yet",
                    Some("native") if data.pointer("/form/value").and_then(Value::as_str) == Some("gap_length") => "an unresolved flat-or-open hem is not supported yet",
                    Some("native") if data.pointer("/form/value").and_then(Value::as_str).is_some_and(|v| matches!(v, "flat developed length" | "open developed length")) => "a hem specified by developed length is not supported yet; SolidCraft requires length to the outer face",
                    _ => "this hem form is not supported yet",
                }
            };
            Err(reason.into())
        }
        Some("wall") => {
            super::ops::refuse_stated(data, &["profile", "thickness", "side", "rule"], &[])?;
            let mut rule_operands = json!({});
            rule(data, feature, &mut rule_operands, plan, binder)?;
            let profile = profile(
                data.get("profile").ok_or("its profile is missing")?,
                feature,
                plan,
                sketches,
            )?;
            let mut row = json!({"profile":profile});
            if let Some(v) = data.get("thickness") {
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("thickness".into(), json!(binder.number(v)?));
                }
            }
            if let Some(v) = data.get("side") {
                let side = match v.as_str() {
                    Some("along") => "forward",
                    Some("against") => "reverse",
                    Some("symmetric") => "symmetric",
                    _ => return Err("its sheet thickness side is not supported yet".into()),
                };
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("side".into(), json!(side));
                }
            }
            let assumed = rule(data, feature, &mut row, plan, binder)?;
            let mut row = json!({"kind":"sheet_metal_base_flange", "value":row});
            assume(&mut row, &assumed);
            Ok(row)
        }
        Some("contour_flange") => contour_flange(sheet, data, feature, sketches, binder, plan),
        Some("attached_plate") => {
            super::ops::refuse_stated(data, &["profile", "thickness", "side", "attachment"], &[])?;
            let profile = profile(
                data.get("profile")
                    .ok_or("its attached-plate profile is missing")?,
                feature,
                plan,
                sketches,
            )?;
            let side = match text(data, "side") {
                Some("along") => "forward",
                Some("against") => "reverse",
                Some("symmetric") => "symmetric",
                _ => {
                    return Err(
                        "its attached-plate thickness side is missing or not supported yet".into(),
                    )
                }
            };
            let attachment = attachment(data, feature, plan)?;
            Ok(json!({"kind":"sheet_metal_attached_plate","value":{
                "profile":profile,"thickness":binder.number(data.get("thickness").ok_or("its attached-plate thickness is missing")?)?,
                "side":side,"attachment":attachment}}))
        }
        Some("bend") if data.get("line").is_some() => fold(data, feature, sketches, binder, plan),
        Some("bend") | Some("attached_bend") => {
            super::ops::refuse_stated(
                data,
                &[
                    "plate",
                    "rule",
                    "attachment",
                    "inside_radius",
                    "relief",
                    "transition",
                    "transition_form",
                    "transition_radius",
                ],
                &[],
            )?;
            stated_rule(data, feature, &mut json!({}), plan, binder)?;
            let plate =
                text(data, "plate").ok_or("its attached bend plate reference is missing")?;
            let attachment = match attachment(data, feature, plan) {
                Ok(edges) => edges,
                Err(reason) => plate_attachment(plate, feature, plan).ok_or(reason)?,
            };
            let mut row = json!({"plate":plate,"attachment":attachment,
                "inside_radius":binder.number(data.get("inside_radius").ok_or("its attached bend inside_radius is missing")?)?});
            if data.get("transition_form").is_some() || data.get("transition_radius").is_some() {
                let mut transition = serde_json::Map::new();
                if let Some(form) = data.get("transition_form") {
                    transition.insert("form".into(), form.clone());
                }
                if let Some(radius) = data.get("transition_radius") {
                    transition.insert("radius".into(), json!(binder.number(radius)?));
                }
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("transition".into(), Value::Object(transition));
                }
            }
            for key in ["relief", "transition"] {
                if let Some(value) = data.get(key) {
                    let mut value = value.clone();
                    let allowed: &[&str] = if key == "relief" {
                        &["form", "width", "depth", "minimum_remnant", "seam_gap"]
                    } else {
                        &["form", "radius"]
                    };
                    super::ops::refuse_stated(&value, allowed, &[])?;
                    if let Some(fields) = value.as_object_mut() {
                        for (name, operand) in fields.iter_mut() {
                            if name != "form" {
                                *operand = json!(binder.number(operand)?);
                            }
                        }
                    }
                    if let Some(fields) = row.as_object_mut() {
                        fields.insert(key.into(), value);
                    }
                }
            }
            Ok(json!({"kind":"sheet_metal_bend","value":row}))
        }
        Some("unchanged_corner") => unchanged_corner(data, feature, plan),
        Some("break_corner") => break_corner(data, feature, plan, binder),
        Some("flange") => {
            Err("its edge flange needs complete historical input edge geometry".into())
        }
        Some("flat_pattern") => {
            super::ops::refuse_stated(data, &[], &[])?;
            Ok(json!({"kind":"native", "value":{"kind":"FlatPattern","parameters":{}}}))
        }
        Some(other) => Err(format!(
            "sheet-metal {other} operands are not supported yet"
        )),
        None => Err("a sheet-metal kind is missing".into()),
    }
}

// Use the same complete named selection and input-state membership proof as a flange.
fn attachment(data: &Value, feature: &str, plan: &Plan) -> Result<Value, String> {
    let edges = data
        .get("attachment")
        .ok_or("its attached sheet attachment selection is missing")?;
    sheet_edges(edges, feature, plan)
}

/// A contour flange: a sheet of its own along an extent, or one attached to edges of an
/// earlier sheet.
fn contour_flange(
    sheet: &Value,
    data: &Value,
    feature: &str,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
    plan: &Plan,
) -> Result<Value, String> {
    super::ops::refuse_stated(
        data,
        &[
            "profile",
            "edges",
            "width",
            "extent",
            "thickness",
            "bend",
            "rule",
        ],
        &[("vertex_bends", "vertex bends")],
    )?;
    let attached = data.get("edges").filter(|v| !v.is_null());
    let mut assumed = Vec::new();
    let mut read = Vec::new();
    // A side code of the source says nothing until its reader states the side it means.
    let (thickness, side) = one_sided(
        data.get("thickness")
            .filter(|v| !v.is_null())
            .ok_or("its contour thickness is missing: the file doesn't state which side of its profile the sheet is on")?,
        binder,
    )?;
    let bend = data.get("bend").ok_or("its contour bend is missing")?;
    if attached.is_some() && bend.get("relief").is_some_and(super::ops::stated) {
        super::ops::refuse_stated(bend, &["radius", "radius_side", "relief"], &[])?;
        assumed.push(RELIEF_DROPPED);
    } else {
        super::ops::refuse_stated(bend, &["radius", "radius_side"], &[])?;
    }
    if text(bend, "radius_side") != Some("inside") {
        return Err("its contour inside radius is not stated".into());
    }
    let radius = binder.number(bend.get("radius").ok_or("its contour radius is missing")?)?;
    let (sketch, entities) = contour_profile(
        data.get("profile")
            .ok_or("its contour profile is missing")?,
        sketches,
    )?;
    let mut construction = json!({
        "profile":{"kind":"sketch_entities","value":{"sketch":sketch,"entities":entities}},
        "thickness":thickness,"inside_radius":radius,"side":side
    });
    let fields = construction
        .as_object_mut()
        .ok_or("its contour construction is malformed")?;
    let own_factor = native_option(sheet, "neutral_factor");
    if let Some(edges) = attached {
        if data.get("extent").is_some_and(super::ops::stated) {
            return Err(
                "it states both attached edges and an extent of its own; this is not supported yet"
                    .into(),
            );
        }
        match data.get("width").and_then(kind) {
            Some("full") => {}
            Some(_) => {
                return Err(
                    "a contour flange along only part of its edges is not supported yet".into(),
                )
            }
            None => return Err("how far it runs along its edges is not stated".into()),
        }
        // A bend of the feature may differ from the bend its rule suggests, so only the
        // thickness must agree with the rule.
        let mut operands = json!({"thickness":thickness});
        rule(data, feature, &mut operands, plan, binder)?;
        if own_factor.is_some() {
            assumed.push(ATTACHED_FACTOR_DROPPED);
        }
        fields.insert("edges".into(), sheet_edges(edges, feature, plan)?);
    } else {
        if data.get("width").is_some_and(super::ops::stated) {
            return Err(
                "it states a width along an edge but no edge; this is not supported yet".into(),
            );
        }
        let (extent, reversed) = super::extent::extrude(
            data.get("extent").ok_or("its contour extent is missing")?,
            binder,
        )?;
        let (record, _, _) = sketches.build(&sketch)?;
        let direction = record
            .pointer("/placement/frame/normal")
            .and_then(super::json::vector)
            .ok_or("its contour travel frame is not resolved")?;
        let direction = if reversed {
            direction.map(|n| -n)
        } else {
            direction
        };
        if extent.get("kind").and_then(Value::as_str) == Some("two_sided") {
            assumed.push(TWO_SIDED_WIDTH);
        }
        fields.insert("extent".into(), extent);
        fields.insert("direction".into(), super::json::xyz(direction));
        let mut operands = json!({"thickness":thickness,"bend_radius":radius});
        assumed.extend(rule(data, feature, &mut operands, plan, binder)?);
        if let Some(factor) = operands.get("neutral_factor") {
            fields.insert("neutral_factor".into(), factor.clone());
        } else if let Some((key, value)) = own_factor {
            match binder.number(value) {
                Ok(factor) if (0.0..=1.0).contains(&factor) => {
                    fields.insert("neutral_factor".into(), json!(factor));
                    read.push(key);
                }
                _ => assumed.push(FACTOR_DROPPED),
            }
        }
    }
    let mut row =
        json!({"kind":"sheet_metal_contour_flange","value":{"construction":construction}});
    if !read.is_empty() {
        if let Some(fields) = row.get_mut("value").and_then(Value::as_object_mut) {
            fields.insert(READ_OPTIONS.into(), json!(read));
        }
    }
    assume(&mut row, &assumed);
    Ok(row)
}

/// The thickness and the side of a sheet that lies on one side of its profile.
fn one_sided(thickness: &Value, binder: &Binder<'_>) -> Result<(f64, &'static str), String> {
    if kind(thickness) == Some("symmetric") {
        return Err("its contour thickness is centered on its profile".into());
    }
    if kind(thickness) != Some("one_side") {
        return Err("its contour thickness is not on one side".into());
    }
    let thickness = payload(thickness);
    let side = match thickness.get("side").and_then(kind) {
        Some("left") => "left",
        Some("right") => "right",
        None => return Err("its contour thickness side is not stated".into()),
        _ => return Err("its contour thickness side is not supported yet".into()),
    };
    let value = binder.number(
        thickness
            .get("value")
            .ok_or("its contour thickness is missing")?,
    )?;
    Ok((value, side))
}

/// The key and value of the native option whose name ends in `name`.
fn native_option<'a>(sheet: &'a Value, name: &str) -> Option<(&'a str, &'a Value)> {
    sheet
        .get("native_options")
        .and_then(Value::as_object)?
        .iter()
        .find(|(key, _)| key.rsplit(':').next() == Some(name))
        .map(|(key, option)| (key.as_str(), payload(option)))
}

/// The sketch and the ordered curves of a contour profile: the curves the source lists, or
/// every curve of the one whole sketch it names.
fn contour_profile(
    selection: &Value,
    sketches: &Sketches<'_>,
) -> Result<(String, Vec<String>), String> {
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || selection.get("native").is_some()
    {
        return Err("its contour profile has no complete input selection".into());
    }
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 10_000)
        .ok_or("its contour profile picks are missing or too numerous")?;
    let whole = match picks.as_slice() {
        [pick] if pick.as_object().is_some_and(|v| v.len() == 1) => pick
            .get("target")
            .filter(|target| kind(target) == Some("sketch")),
        _ => None,
    };
    if let Some(target) = whole {
        let sketch = payload(target)
            .as_str()
            .ok_or("its contour sketch identity is missing")?;
        let (_, rows, _) = sketches.build(sketch)?;
        let entities = chain::ordered(&rows)?;
        return solved_contour(sketch, entities, sketches);
    }
    let mut sketch = None;
    let mut entities = Vec::new();
    for pick in picks {
        let target = pick.get("target").ok_or("its contour target is missing")?;
        if kind(target) != Some("sketch_entity") || !states_only(pick, NAME_AND_WITNESS) {
            return Err("its contour profile is not an ordered sketch-entity chain".into());
        }
        let id = payload(target)
            .as_str()
            .ok_or("its contour entity identity is missing")?;
        let owner = sketches
            .sketch_of(id)
            .ok_or("its contour entity is missing")?;
        if sketch.is_some_and(|s| s != owner) {
            return Err("its contour entities belong to different sketches".into());
        }
        sketch = Some(owner);
        entities.push(id.to_owned());
    }
    let sketch = sketch.ok_or("its contour sketch is missing")?;
    solved_contour(sketch, entities, sketches)
}

fn solved_contour(
    sketch: &str,
    entities: Vec<String>,
    sketches: &Sketches<'_>,
) -> Result<(String, Vec<String>), String> {
    if !super::sketch::unsolved_entities(sketches, sketch).is_empty() {
        return Err(
            "its contour sketch has curves without solved geometry; this is not supported yet"
                .into(),
        );
    }
    Ok((sketch.to_owned(), entities))
}

/// The edges a bend joins, proven in the input state of its plate. A source can store the plate
/// and its bend as one change: the state between them then holds the finished flange, and the
/// edge both attach to is gone. Only a bend that follows its plate directly and states the
/// plate's own selection takes them.
fn plate_attachment(plate: &str, feature: &str, plan: &Plan) -> Option<Value> {
    if plan.input_after(feature) != Some(plate) {
        return None;
    }
    let stated = |id: &str, expected: &str| {
        let record = plan.features.get(id)?;
        let sheet = record.pointer("/definition/operation/value/kind")?;
        (matches!(super::suppressed(record), Ok(None | Some(false)))
            && kind(sheet) == Some(expected))
        .then(|| sheet.pointer("/value/attachment"))
        .flatten()
    };
    let selection = stated(plate, "attached_plate")?;
    if stated(feature, "attached_bend") != Some(selection) {
        return None;
    }
    let data = super::native_picks::normalize(
        &json!({"attachment":selection}),
        plate,
        &plan.whole_inputs(plate),
    );
    attachment(&data, plate, plan).ok()
}

// Require named, local sketch operands before using the shared region proof.
fn profile(
    value: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<Value, String> {
    let picks = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| !picks.is_empty() && picks.len() <= 10_000)
        .ok_or("its sheet profile needs a bounded set of named sketch picks")?;
    if picks.iter().any(|pick| {
        !matches!(
            pick.pointer("/target/kind").and_then(Value::as_str),
            Some("sketch" | "sketch_region" | "sketch_loop_region" | "sketch_entity")
        )
    }) {
        let selected = super::sheet_boundary::prove(value, sketches)?;
        let sketch = selected
            .pointer("/value/sketch")
            .and_then(Value::as_str)
            .ok_or("its sheet boundary sketch is missing")?;
        super::ops::carrier(sketch, feature, plan, sketches)?;
        return Ok(selected);
    }
    // `profile` proves membership and availability, including owned stored-state
    // copies only when they have a preceding history carrier.
    let (sketch, _) = super::ops::profile(Some(value), feature, plan, sketches)?;
    if !super::sketch::unsolved_entities(sketches, sketch).is_empty() {
        return Err(
            "its sheet sketch has curves without solved geometry; this is not supported yet".into(),
        );
    }
    let (selected, _) = super::ops::swept_profile(Some(value), feature, plan, sketches, false)?;
    Ok(selected)
}

fn unstated(selection: &Value) -> bool {
    selection.pointer("/at/kind").and_then(Value::as_str) == Some("input")
        && selection.pointer("/picks/kind").and_then(Value::as_str) == Some("unread")
        && selection.get("native").is_none()
}

/// The end points of straight edges that the source stores with each pick, in place of a
/// topology identity. `None` when a pick names or resolves an edge. The writer must find each
/// one as a whole edge of the body it rebuilds.
fn stored_edges(picks: &[Value]) -> Result<Option<Value>, String> {
    let native = |pick: &Value| {
        pick.get("target").and_then(kind) == Some("native")
            && pick.get("resolved").is_none_or(|v| !super::ops::stated(v))
    };
    if !picks.iter().all(native) {
        return Ok(None);
    }
    let unread = "its flange edge is stored without both end points of a straight edge, which is not supported yet";
    let mut edges = Vec::new();
    for pick in picks {
        super::ops::refuse_stated(pick, &["target", "native", "witness", "resolved"], &[])?;
        let witness = pick.get("witness").ok_or(unread)?;
        // A curved edge states its curve; only a straight edge is given by its ends alone.
        if witness.get("curves").is_some_and(super::ops::stated)
            || witness
                .get("direction")
                .and_then(super::json::vector)
                .is_none()
        {
            return Err(unread.into());
        }
        let [start, end] = witness
            .get("endpoints")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .ok_or(unread)?
        else {
            return Err(unread.into());
        };
        for point in [start, end] {
            super::json::vector(point).ok_or(unread)?;
        }
        let edge = json!({"start": start, "end": end});
        if edges.contains(&edge) {
            return Err("its flange edge is repeated".into());
        }
        edges.push(edge);
    }
    Ok(Some(json!({"kind":"stored_edges","value":edges})))
}

/// The picked edges as members of the feature's own input state.
fn historical_edges(picks: &[Value], feature: &str, plan: &Plan) -> Result<Value, String> {
    // `None` is an Onshape pick that only its witness places in the input state.
    let mut named = Vec::new();
    for pick in picks {
        let target = pick
            .get("target")
            .ok_or("its flange edge target is missing")?;
        if feature.starts_with("onshape:")
            && kind(target) == Some("native")
            && pick.get("resolved").is_none()
            && pick.pointer("/native/codec").and_then(Value::as_str) == Some("onshape")
        {
            named.push((pick, None));
            continue;
        }
        let edge = if let Some(resolved) = pick.get("resolved") {
            // A native target's name and witness are checked against the input state below.
            let native = kind(target) == Some("native");
            let known: &[&str] = if native {
                super::pick::WITH_RESOLVED
            } else {
                &["target", "resolved"]
            };
            super::ops::refuse_stated(pick, known, &[])?;
            let [identity] = resolved
                .as_array()
                .map(Vec::as_slice)
                .ok_or("its flange edge identities are malformed")?
            else {
                return Err("its flange needs one identity per input edge".into());
            };
            if !(native || super::body::topology_target(target, "edge"))
                || kind(identity) != Some("edge")
            {
                return Err("its flange does not select whole named input edges".into());
            }
            payload(identity)
        } else {
            if kind(target) != Some("edge") || !states_only(pick, NAME_AND_WITNESS) {
                return Err("its flange does not select whole named input edges".into());
            }
            payload(target)
        }
        .as_str()
        .ok_or("its flange input edge identity is missing")?;
        named.push((pick, Some(edge)));
    }
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| super::implicit_input_of(s, feature));
    let state = states
        .next()
        .ok_or("its flange input state is missing; it needs this feature's input edge geometry")?;
    if states.next().is_some() {
        return Err("its flange input state is ambiguous".into());
    }
    let state = plan.whole(state);
    let state: &Value = &state;
    let state = plan.whole(state);
    let state: &Value = &state;
    let members = state
        .get("edges")
        .and_then(Value::as_array)
        .ok_or("its flange input names are missing")?;
    if members.is_empty() {
        return Err("its flange input topology has no edges".into());
    }
    let mut edges = Vec::new();
    for (pick, edge) in named {
        let edge = match edge {
            Some(edge) => edge,
            None => super::ops::witnessed_edge(pick, state, members)?,
        };
        if edges.contains(&edge) {
            return Err("its flange edge is repeated".into());
        }
        edges.push(edge);
    }
    if !edges
        .iter()
        .all(|e| members.iter().any(|m| m.as_str() == Some(e)))
    {
        return Err("its selected flange edge does not belong to its input body".into());
    }
    for (pick, edge) in picks.iter().zip(&edges) {
        // An Onshape pick without a stated identity was placed by its witness alone; its
        // native id names no producing feature and can't be compared.
        let witnessed_only = feature.starts_with("onshape:")
            && pick.get("resolved").is_none()
            && pick.pointer("/native/codec").and_then(Value::as_str) == Some("onshape");
        if !witnessed_only
            && pick.get("target").and_then(kind) == Some("native")
            && super::native_picks::resolve(pick, state, Some("edge"))
                != Some(json!({"kind":"edge","value":edge}))
        {
            return Err(super::native_picks::DISAGREEMENT.into());
        }
    }
    if state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
    {
        return Err("its flange input topology has no edge geometry".into());
    }
    // A curved carrier can now have a sample, but that does not prove a straight
    // flange attachment. Preserve the refusal for these newly sampled edges.
    if state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter().any(|row| {
                text(row, "edge").is_some_and(|id| edges.contains(&id))
                    && matches!(text(row, "curve_kind"), Some("ellipse" | "nurbs"))
            })
        })
    {
        return Err("its flange input topology has no edge geometry".into());
    }
    let state_id = state
        .get("id")
        .ok_or("its flange input state is missing; it needs this feature's input edge geometry")?;
    Ok(
        json!({"kind":"historical","value":{"state":state_id,"edges":edges,"native":"design input edges"}}),
    )
}

/// The edges of an earlier sheet that a flange grows from.
fn sheet_edges(selection: &Value, feature: &str, plan: &Plan) -> Result<Value, String> {
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its edge pick can't be matched to the model before it".into());
    }
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || selection.get("native").is_some()
    {
        return Err("its flange edges need a complete named input selection".into());
    }
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 4)
        .ok_or("a flange needs one to four resolved input edges")?;
    // An Onshape pick is matched against the input state by its witness, never taken from
    // its stored ends.
    if !feature.starts_with("onshape:") {
        if let Some(edges) = stored_edges(picks)? {
            return Ok(edges);
        }
    }
    historical_edges(picks, feature, plan)
}

/// The setback (mm) up to which an Onshape flange between two bounds covers its whole edge.
const ONSHAPE_WHOLE_EDGE: f64 = 1e-6;

/// A width set back from the two ends of one edge. CADIR measures `first` from the first end
/// point of the edge's witness and `second` from the other. A `selection` has to state that
/// witness; without one, the edge itself orders its ends.
fn from_ends(
    width: &Value,
    selection: Option<&Value>,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let mut row = json!({"kind":"from_ends",
        "start":setback(payload(width), "first", binder)?,
        "end":setback(payload(width), "second", binder)?});
    let Some(selection) = selection else {
        return Ok(row);
    };
    let Some([pick]) = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err("a partial flange on several edges is not supported yet".into());
    };
    let first_end = pick
        .pointer("/witness/endpoints/0")
        .filter(|point| super::json::vector(point).is_some())
        .ok_or("its setbacks are measured from an end that its edge pick does not state")?;
    if let Some(row) = row.as_object_mut() {
        row.insert("first_end".into(), first_end.clone());
    }
    Ok(row)
}

fn flange(sheet: &Value, feature: &str, plan: &Plan, binder: &Binder<'_>) -> Result<Value, String> {
    super::ops::refuse_stated(sheet, &["kind", "native_options", "source_settings"], &[])?;
    for key in ["native_options", "source_settings"] {
        if defers_options(sheet) && sheet.get(key).is_some_and(Value::is_object) {
            continue;
        }
        if sheet
            .get(key)
            .and_then(Value::as_object)
            .is_none_or(|v| !v.is_empty())
        {
            let names = sheet
                .get(key)
                .and_then(Value::as_object)
                .map(|fields| {
                    fields
                        .keys()
                        .take(8)
                        .map(|key| key.chars().take(128).collect::<String>())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "unresolved fields".into());
            return Err(format!("sheet-metal {key} ({names}) are not supported yet; their construction has no established SolidCraft equivalent"));
        }
    }
    if sheet
        .pointer("/native_options/f3d:flange_flipped")
        .is_some()
    {
        return Err(
            "its flange is flipped to the other side of the sheet; this is not supported yet"
                .into(),
        );
    }
    let data = sheet
        .pointer("/kind/value")
        .ok_or("its flange operands are missing")?;
    super::ops::refuse_stated(
        data,
        &[
            "rule",
            "edges",
            "height",
            "angle",
            "width",
            "bend",
            "height_datum",
            "position",
        ],
        &[],
    )?;
    let selection = data.get("edges").ok_or("its flange edges are missing")?;
    // An edge pick not read at all is left to the mapper, which keeps an edge only when
    // the rebuilt body matches the original. A partial or native selection is refused.
    let edges = if unstated(selection) {
        json!({"kind":"unread"})
    } else {
        sheet_edges(selection, feature, plan)?
    };
    let mut row = serde_json::Map::new();
    row.insert("edges".into(), edges);
    if let Some(height) = data.get("height") {
        if kind(height) != Some("distance") {
            return Err("a flange height ending at an object is not supported yet".into());
        }
        row.insert(
            "height".into(),
            json!({"kind":"distance","value":binder.number(payload(height))?}),
        );
    }
    if let Some(angle) = data.get("angle") {
        row.insert("angle".into(), json!(binder.angle(angle)?));
    }
    let mut partial = false;
    if let Some(width) = data.get("width") {
        let width = match kind(width) {
            Some("full") => json!({"kind":"full_edge"}),
            Some("from_ends") if feature.starts_with("onshape:") => {
                let ends = from_ends(width, None, binder)?;
                let short = |end: &str| {
                    ends.get(end)
                        .and_then(Value::as_f64)
                        .is_none_or(|setback| setback > ONSHAPE_WHOLE_EDGE)
                };
                if short("start") || short("end") {
                    return Err(ONSHAPE_PARTIAL.into());
                }
                json!({"kind":"full_edge"})
            }
            Some("from_ends") => {
                partial = !feature.starts_with("fcstd:");
                from_ends(width, partial.then_some(selection), binder)?
            }
            _ => return Err("a flange spanning only part of its edge is not supported yet".into()),
        };
        row.insert("width".into(), width);
    } else if feature.starts_with("onshape:") {
        // cadmpeg types only an Onshape flange its source states is not partial, and states no
        // width for it.
        row.insert("width".into(), json!({"kind":"full_edge"}));
    }
    if let Some(datum) = text(data, "height_datum") {
        row.insert(
            "height_datum".into(),
            json!(match datum {
                "outer_sharp" => "outer_faces",
                "inner_sharp" => "inner_faces",
                _ => return Err("its flange height datum is not supported yet".into()),
            }),
        );
    }
    if let Some(position) = text(data, "position") {
        row.insert(
            "bend_position".into(),
            json!(match position {
                "material_inside" => "inside",
                // The wall's inner face is at the edge. A bend that starts at the edge is another
                // place, one inside radius (times the tangent of half the angle) further out.
                "material_outside" => "material_outside",
                "at_edge" => "at_edge",
                "tangent_to_side" => "tangent_to_side",
                _ => return Err("its flange bend position is not supported yet".into()),
            }),
        );
    }
    let bend = data.get("bend").ok_or("its flange bend is missing")?;
    let mut assumed = Vec::new();
    // The notches lie past the ends of the flange, so past the sheet for a whole edge.
    let whole = data.get("width").and_then(kind) == Some("full");
    if let Some(relief) = bend.get("relief").filter(|relief| freecad_relief(relief)) {
        // The writer cuts it or reports it, so its shape and size have to be known.
        super::ops::refuse_stated(bend, &["radius", "radius_side", "relief"], &[])?;
        row.insert("relief".into(), bend_relief(relief, binder)?);
    } else if whole && bend.get("relief").is_some_and(super::ops::stated) {
        super::ops::refuse_stated(bend, &["radius", "radius_side", "relief"], &[])?;
        assumed.push(RELIEF_DROPPED);
    } else {
        super::ops::refuse_stated(bend, &["radius", "radius_side"], &[])?;
    }
    if let Some(radius) = bend.get("radius") {
        if text(bend, "radius_side") != Some("inside") {
            return Err("its flange inside radius is not stated".into());
        }
        row.insert("bend_radius".into(), json!(binder.number(radius)?));
    } else if sheet.pointer("/native_options/f3d:bend_radius").is_some() {
        // cadmpeg names a radius of the flange's own here when it is 0. The rule's isn't used.
        return Err("its flange has a sharp bend (radius 0); this is not supported yet".into());
    }
    let mut row = Value::Object(row);
    assumed.extend(rule(data, feature, &mut row, plan, binder)?);
    freecad_wall_options(sheet, &mut row, binder)?;
    let several = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| picks.len() > 1);
    if several && feature.starts_with("onshape:") {
        // Only the writer knows whether the edges meet, so a corner that can't be read is a
        // refusal only there.
        let (key, value) = match onshape_corner::read(sheet, &row, plan) {
            Ok(corner) => ("corner", corner),
            Err(reason) => ("corner_refusal", json!(reason)),
        };
        if let Some(fields) = row.as_object_mut() {
            fields.insert(key.into(), value);
        }
    }
    if partial {
        assumed.retain(|why| *why != RULE_RELIEF_DROPPED);
        assumed.push(PARTIAL_RELIEF);
    }
    let mut row = json!({"kind":"sheet_metal_edge_flange","value":row});
    assume(&mut row, &assumed);
    Ok(row)
}

// A CADIR `bend` with a line folds a flat sheet along it. It is not an attached bend: it
// names no plate. SolidCraft's `sheet.fold` takes all of these, so say which ones the source
// leaves out instead of choosing a fold for it.
fn fold_missing(data: &Value) -> Vec<&'static str> {
    let stated = |pointer: &str| data.pointer(pointer).is_some_and(|value| !value.is_null());
    let mut missing = Vec::new();
    if data
        .pointer("/line/picks/value")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        missing.push("which sketch line or edge it folds along");
    }
    // A rolled bend states the flat length it takes up in place of its angle.
    if !stated("/angle") && !stated("/flat_length") {
        missing.push("its angle");
    }
    // A radius the bend leaves out is the governing rule's.
    if !stated("/radius") && !stated("/rule/bend_radius/value") {
        missing.push("its radius");
    }
    if stated("/radius") && !stated("/radius_side") {
        missing.push("which side of the sheet its radius is measured on");
    }
    for (pointer, what) in [
        ("/zone", "where the bend lies against the line"),
        ("/line_face", "which face of the sheet holds the line"),
        ("/fixed_side", "which side of the line stays put"),
    ] {
        if !stated(pointer) {
            missing.push(what);
        }
    }
    missing
}

// The row keeps CADIR's words; the writer turns them into directions from the base sheet.
fn fold(
    data: &Value,
    feature: &str,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
    plan: &Plan,
) -> Result<Value, String> {
    let missing = fold_missing(data);
    if !missing.is_empty() {
        return Err(format!(
            "a fold of a sheet along a line is not supported yet, and the source does not state {}",
            missing.join(", ")
        ));
    }
    super::ops::refuse_stated(
        data,
        &[
            "line",
            "angle",
            "radius",
            "radius_side",
            "flat_length",
            "zone",
            "line_face",
            "fixed_side",
            "rule",
        ],
        &[],
    )?;
    if data.get("flat_length").is_some_and(|v| !v.is_null()) {
        return Err("a rolled bend stated by its flat length is not supported yet".into());
    }
    let word = |key: &str, known: &[&str], what: &str| {
        text(data, key)
            .filter(|word| known.contains(word))
            .map(str::to_owned)
            .ok_or_else(|| format!("its fold {what} is not supported yet"))
    };
    let zone = word(
        "zone",
        &["moving_side", "centered", "fixed_side"],
        "position against the line",
    )?;
    let line_face = word("line_face", &["inner", "outer"], "line face")?;
    let fixed_side = word("fixed_side", &["left", "right"], "fixed side")?;
    let line = data.get("line").ok_or("its fold line is missing")?;
    let pick = line
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .and_then(|picks| match picks.as_slice() {
            [pick] => Some(pick),
            _ => None,
        })
        .ok_or("a fold along more than one line is not supported yet")?;
    if line.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || line.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || line.get("native").is_some()
    {
        return Err("its fold line has no complete input selection".into());
    }
    let target = pick
        .get("target")
        .ok_or("its fold line target is missing")?;
    if kind(target) != Some("sketch_entity") || !states_only(pick, NAME_AND_WITNESS) {
        return Err(
            "its fold line is not one sketch line; a fold along an edge is not supported yet"
                .into(),
        );
    }
    let entity = payload(target)
        .as_str()
        .ok_or("its fold line identity is missing")?;
    let sketch = sketches
        .sketch_of(entity)
        .ok_or("its fold line is not in a sketch of this design")?;
    let mut operands = json!({});
    rule(data, feature, &mut operands, plan, binder)?;
    let angle = binder.number(data.get("angle").ok_or("its fold angle is missing")?)?;
    let (radius, radius_side) = match data.get("radius").filter(|v| !v.is_null()) {
        Some(radius) => (
            binder.number(radius)?,
            word("radius_side", &["inside", "outside"], "radius side")?,
        ),
        // A sheet rule's radius is an inside radius.
        None => (
            operands
                .get("bend_radius")
                .and_then(Value::as_f64)
                .ok_or("its fold radius is missing")?,
            "inside".to_owned(),
        ),
    };
    let mut row = json!({
        "line": {"sketch": sketch, "entity": entity},
        "angle": angle,
        "radius": radius,
        "radius_side": radius_side,
        "zone": zone,
        "line_face": line_face,
        "fixed_side": fixed_side,
    });
    if let Some(fields) = row.as_object_mut() {
        for name in ["thickness", "neutral_factor"] {
            if let Some(value) = operands.get(name) {
                fields.insert(name.into(), value.clone());
            }
        }
    }
    Ok(json!({"kind":"sheet_fold","value":row}))
}

/// How far a flange stops short of one end of its edge.
fn setback(ends: &Value, end: &str, binder: &Binder<'_>) -> Result<f64, String> {
    let value = ends
        .get(end)
        .filter(|v| !v.is_null())
        .ok_or("its flange states no distance from an end of its edge")?;
    Some(binder.number(value)?)
        .filter(|distance| *distance >= 0.0)
        .ok_or_else(|| "its flange runs past an end of its edge; this is not supported yet".into())
}

/// Whether a bend relief names its shape in FreeCAD's own words.
fn freecad_relief(relief: &Value) -> bool {
    relief
        .get("shape")
        .filter(|shape| kind(shape) == Some("native"))
        .and_then(|shape| payload(shape).as_str())
        .is_some_and(|shape| shape.starts_with("fcstd:"))
}

/// The bend relief a FreeCAD wall states. It is cut only where the wall stops short of its
/// edge's end, which the writer decides. Other relief shapes keep their refusal.
fn bend_relief(relief: &Value, binder: &Binder<'_>) -> Result<Value, String> {
    super::ops::refuse_stated(relief, &["shape", "width", "depth"], &[])
        .map_err(|why| format!("its bend relief: {why}"))?;
    let shape = relief
        .get("shape")
        .filter(|shape| kind(shape) == Some("native"))
        .and_then(|shape| payload(shape).as_str());
    let shape = match shape {
        Some("fcstd:Rectangle") => "rectangle",
        Some("fcstd:Round") => "round",
        _ => return Err("its bend relief shape is not supported yet".into()),
    };
    let mut row = json!({"shape":shape});
    for key in ["width", "depth"] {
        if let (Some(value), Some(fields)) = (
            relief.get(key).filter(|v| !v.is_null()),
            row.as_object_mut(),
        ) {
            fields.insert(key.into(), json!(binder.number(value)?));
        }
    }
    Ok(row)
}

/// Reads the settings a FreeCAD wall keeps as native options and SolidCraft has a field for:
/// the K-factor, and the gap of walls mitered at a common corner. The options read are listed,
/// so the report names only the others.
fn freecad_wall_options(sheet: &Value, row: &mut Value, binder: &Binder<'_>) -> Result<(), String> {
    let Some(options) = sheet.get("native_options").and_then(Value::as_object) else {
        return Ok(());
    };
    let Some(fields) = row.as_object_mut() else {
        return Ok(());
    };
    let mut read = Vec::new();
    if let Some(option) = options
        .get("fcstd:kfactor")
        .filter(|option| kind(option) == Some("real"))
    {
        let factor = binder.number(payload(option))?;
        if (0.0..=1.0).contains(&factor) && !fields.contains_key("neutral_factor") {
            fields.insert("neutral_factor".into(), json!(factor));
            read.push("fcstd:kfactor");
        }
    }
    let mitered = options
        .get("fcstd:AutoMiter")
        .filter(|option| kind(option) == Some("bool"))
        .is_some_and(|option| payload(payload(option)) == &json!(true));
    if let Some(gap) = options
        .get("fcstd:minGap")
        .filter(|option| mitered && kind(option) == Some("length"))
    {
        fields.insert("miter_gap".into(), json!(binder.number(payload(gap))?));
        read.extend(["fcstd:AutoMiter", "fcstd:minGap"]);
    }
    if !read.is_empty() {
        fields.insert(READ_OPTIONS.into(), json!(read));
    }
    Ok(())
}

// This variant proves geometry and topology unchanged. The bend is provenance,
// not a recipe requiring replay or correspondence with a newly built bend.
fn unchanged_corner(data: &Value, feature: &str, plan: &Plan) -> Result<Value, String> {
    super::ops::refuse_stated(data, &["bend"], &[])?;
    if plan.input_topologies.iter().any(|state| {
        super::implicit_input_of(state, feature)
            && state.get("corner_changes").and_then(Value::as_bool) == Some(true)
    }) {
        return Err(
            "its corner is read as changing no shape, but the body stored after it differs".into(),
        );
    }
    let bend = text(data, "bend").ok_or("its unchanged corner names no bend")?;
    Ok(json!({"kind":"sheet_metal_corner","value":{"bend":bend,"effect":"unchanged"}}))
}

/// How far, in millimeters, a corner's length may be from the thickness of its sheet.
const CORNER_LENGTH: f64 = 1e-6;

/// A corner break is a round or an equal-leg chamfer of the edge across the sheet's thickness,
/// so it is projected as that blend and proven on the rebuilt body like any other. Both ends of
/// such an edge lie on the sheet's faces, which it is square to, so no tangent chain leaves it.
fn break_corner(
    data: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    super::ops::refuse_stated(data, &["corners", "size", "shape"], &[])?;
    let shape = data.get("shape").and_then(kind);
    if !matches!(shape, Some("round" | "chamfer")) {
        return Err("its corner break is neither a round nor a chamfer with equal legs, which is not supported yet".into());
    }
    let corners = data
        .get("corners")
        .ok_or("its corner break names no corner")?;
    let edges = corner_edges(corners, feature, plan, binder)?;
    let size = binder.number(
        data.get("size")
            .filter(|v| !v.is_null())
            .ok_or("its corner break states no size")?,
    )?;
    if !size.is_finite() || size <= 0.0 {
        return Err("its corner break size is not a positive length".into());
    }
    Ok(if shape == Some("round") {
        json!({"kind":"fillet","value":{"groups":[
            {"edges":edges,"radius":{"kind":"constant","radius":size}}]}})
    } else {
        json!({"kind":"chamfer","value":{"flip_direction":false,"groups":[
            {"edges":edges,"spec":{"kind":"distance","distance":size}}]}})
    })
}

/// The input edges a corner break picks, each proven to run across a sheet's thickness.
fn corner_edges(
    corners: &Value,
    feature: &str,
    plan: &Plan,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    if corners.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || corners.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || corners.get("native").is_some_and(|v| !v.is_null())
    {
        return Err("its corners need a complete named input selection".into());
    }
    let picks = corners
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 256)
        .ok_or("its corner break names no corner, or more than 256")?;
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| text(s, "input_of") == Some(feature) && s.get("selection_at").is_none());
    let state = states
        .next()
        .ok_or("its corner break has no stored model before it to find its corners in")?;
    if states.next().is_some() {
        return Err("the stored model before its corner break is ambiguous".into());
    }
    let state = plan.whole(state);
    let members = state
        .get("edges")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty())
        .ok_or("the stored model before its corner break has no edges")?;
    let samples = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .ok_or("the stored model before its corner break has no edge geometry")?;
    let thicknesses = sheet_thicknesses(feature, plan, binder);
    if thicknesses.is_empty() {
        return Err("no sheet with a known thickness comes before its corner break".into());
    }
    let mut edges = Vec::new();
    for pick in picks {
        let edge = corner_edge(pick, &state, members)?;
        let mut found = samples.iter().filter(|s| text(s, "edge") == Some(edge));
        let (Some(sample), None) = (found.next(), found.next()) else {
            return Err("its corner has no single stored edge geometry".into());
        };
        let point = |key: &str| sample.get(key).and_then(super::json::vector);
        let length = point("start").zip(point("end")).map(|(a, b)| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>()
                .sqrt()
        });
        if text(sample, "curve_kind") != Some("line")
            || length.is_none_or(|length| {
                !thicknesses
                    .iter()
                    .any(|t| (t - length).abs() <= CORNER_LENGTH)
            })
        {
            return Err("its corner pick is an edge that doesn't run straight across the sheet's thickness, so it names no single corner, which is not supported yet".into());
        }
        if !edges.contains(&edge) {
            edges.push(edge);
        }
    }
    let id = state
        .get("id")
        .ok_or("the stored model before its corner break has no id")?;
    Ok(json!({"kind":"historical","value":{
        "state":id,"edges":edges,"native":"design input edges"}}))
}

/// The one input edge a corner pick names. Onshape names a corner by its stored id alone, which
/// the input state repeats beside the edge it belongs to, and can state that edge in the pick.
fn corner_edge<'a>(
    pick: &Value,
    state: &'a Value,
    members: &'a [Value],
) -> Result<&'a str, String> {
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err("its corner pick is not a whole edge, which is not supported yet".into());
    }
    let native = pick.get("native").filter(|v| !v.is_null());
    let (Some("native"), Some(native)) = (pick.get("target").and_then(kind), native) else {
        return super::ops::resolve_blend_edge(pick, state, members);
    };
    let mut named: Vec<&Value> = Vec::new();
    for row in super::json::rows(state, "entity_names") {
        if let (Some(found), Some(entity)) = (row.get("native"), row.get("entity")) {
            if found == native && !named.contains(&entity) {
                named.push(entity);
            }
        }
    }
    // The source can also state the entity beside the name. The two must then be the same one.
    if let Some(stated) = pick.get("resolved").filter(|v| !v.is_null()) {
        let stated = stated.as_array().map_or(&[][..], Vec::as_slice);
        let [entity] = stated else {
            return Err(
                "its corner pick states no single entity, so it names no single corner".into(),
            );
        };
        if named.is_empty() {
            named.push(entity);
        } else if named != [entity] {
            return Err(super::native_picks::DISAGREEMENT.into());
        }
    }
    match named.as_slice() {
        [entity] if kind(entity) == Some("edge") => {
            let id = payload(entity).as_str();
            members
                .iter()
                .filter_map(Value::as_str)
                .find(|member| Some(*member) == id)
                .ok_or_else(|| "its corner is not an edge of the model before it".into())
        }
        [entity] => Err(format!(
            "its corner pick is a {}, not the edge across the sheet's thickness, which is not supported yet",
            kind(entity).unwrap_or("nameless entity")
        )),
        [] if pick.get("witness").is_some_and(|v| !v.is_null()) => {
            super::ops::witnessed_edge(pick, state, members)
        }
        [] => Err("its corner pick names nothing in the model before it".into()),
        _ => Err("its corner pick names more than one entity of the model before it, so it names no single corner".into()),
    }
}

/// The thicknesses of the sheets made before `feature`, where the design states them.
fn sheet_thicknesses(feature: &str, plan: &Plan, binder: &Binder<'_>) -> Vec<f64> {
    let Some(at) = plan.positions.get(feature) else {
        return Vec::new();
    };
    plan.features
        .iter()
        .filter(|(id, _)| plan.positions.get(*id).is_some_and(|before| before < at))
        .filter_map(|(_, row)| {
            let operation = row.pointer("/definition/operation")?;
            if kind(operation) != Some("sheet_metal") {
                return None;
            }
            let sheet = payload(operation).get("kind")?;
            let data = payload(sheet);
            let stated = match kind(sheet)? {
                "wall" => data.get("thickness"),
                "contour_flange" => data.pointer("/thickness/value/value"),
                _ => return None,
            }
            .filter(|v| !v.is_null());
            let ruled = || {
                let rule = data.get("rule")?;
                match rule.as_str() {
                    None => rule.get("thickness"),
                    Some(id) => super::json::rows(plan.design, "sheet_metal_rules")
                        .find(|row| text(row, "id") == Some(id))?
                        .get("thickness"),
                }
            };
            binder.peek(stated.or_else(ruled)?).ok()
        })
        .filter(|t| t.is_finite() && *t > 0.0)
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod profile_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    #[test]
    fn wall_keeps_a_proven_region_and_refuses_unknown_boundaries() {
        let (sketch, entities) = square_sketch(1, 1);
        let edges: Vec<_> = entities.iter().map(|e| json!({"entity":e["id"]})).collect();
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"sheet_metal","value":{"kind":{"kind":"wall","value":{"profile":{"picks":{"value":[{"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":{"outer":edges,"holes":[]}}}}]}}}}}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let mut sheet = json!({"native_options":{},"source_settings":{},"kind":{"kind":"wall","value":{
            "thickness":{"kind":"literal","value":1.0},"side":"along",
            "profile":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":{"outer":edges,"holes":[]}}}}]}}}}});
        let binder = Binder::new(&d);
        let (row, dependencies) =
            project(&sheet, &feature_id(2), &plan, &sketches, &binder).unwrap();
        assert_eq!(row["value"]["profile"]["kind"], "sketch_profiles");
        assert_eq!(dependencies, [feature_id(1)]);
        sheet["kind"]["value"]["profile"]["picks"]["value"][0]["target"]["value"]["region"]
            ["outer"][0]["entity"] = json!("missing");
        assert!(project(&sheet, &feature_id(2), &plan, &sketches, &binder).is_err());
        sheet["kind"]["value"]["profile"]["at"]["kind"] = json!("output");
        assert!(project(&sheet, &feature_id(2), &plan, &sketches, &binder).is_err());
    }
}
