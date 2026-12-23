//! How Onshape closes the corner where two walls of one flange step meet.
//!
//! With `autoMiter`, each wall runs past the end of its bend until it is the sheet's
//! `minimalClearance` short of the plane of the other wall's inner face. The corner relief is a
//! circle or square around the point where the two bends' center lines cross in the flat sheet.
use serde_json::{json, Value};

use super::super::json::{kind, payload};
use super::super::Plan;

/// The stored value of the native option `onshape:<name>` when its kind is `expected`.
fn option<'a>(sheet: &'a Value, name: &str, expected: &str) -> Option<&'a Value> {
    let option = sheet
        .get("native_options")?
        .get(format!("onshape:{name}"))
        .filter(|option| kind(option) == Some(expected))?;
    (kind(payload(option)) == Some("literal")).then(|| payload(payload(option)))
}

/// A length the source stores as an expression without variables, in mm.
fn length(sheet: &Value, name: &str, what: &str) -> Result<f64, String> {
    let stored = option(sheet, name, "text")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            format!("walls that meet at a corner whose {what} is not stated are not supported yet")
        })?;
    millimetres(stored)
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| format!("walls that meet at a corner whose {what} is not a plain positive length are not supported yet"))
}

#[cfg(feature = "onshape")]
fn millimetres(expression: &str) -> Option<f64> {
    crate::onshape::plain_length(expression).ok()
}

/// A build without the Onshape reader has no expression evaluator, so no length is read.
#[cfg(not(feature = "onshape"))]
fn millimetres(_: &str) -> Option<f64> {
    None
}

/// The one sheet-metal start whose rule the flange uses.
fn start<'a>(sheet: &Value, plan: &Plan<'a>) -> Result<&'a Value, String> {
    let unread = "walls that meet at a corner need the corner settings of their sheet, which are not read; this is not supported yet";
    let rule = sheet
        .pointer("/kind/value/rule")
        .and_then(Value::as_str)
        .ok_or(unread)?;
    let mut starts = plan
        .features
        .values()
        .filter_map(|record| record.pointer("/definition/operation"))
        .filter(|operation| kind(operation) == Some("sheet_metal"))
        .map(payload)
        .filter(|start| {
            matches!(
                start.pointer("/kind/kind").and_then(Value::as_str),
                Some("wall" | "contour_flange" | "convert")
            ) && start.pointer("/kind/value/rule").and_then(Value::as_str) == Some(rule)
        });
    match (starts.next(), starts.next()) {
        (Some(start), None) => Ok(start),
        _ => Err(unread.into()),
    }
}

/// The gap and relief of the corners of the flange `sheet`, whose rule operands `row` holds:
/// `{"gap": mm, "relief": null or {"shape": "round" | "rectangular", "size": mm}}`.
pub(super) fn read(sheet: &Value, row: &Value, plan: &Plan) -> Result<Value, String> {
    let flag = |name: &str| option(sheet, name, "bool").and_then(Value::as_bool);
    if flag("autoMiter") != Some(true) || flag("holdAdjacentEdges") != Some(false) {
        return Err("walls that meet at a corner without Onshape's automatic miter, or with held adjacent edges, are not supported yet".into());
    }
    let start = start(sheet, plan)?;
    // cadmpeg keeps this control only at a value other than zero, whose effect isn't established.
    if start.pointer("/native_options/onshape:clearance").is_some() {
        return Err(
            "walls that meet at a corner of a sheet with an extra clearance are not supported yet"
                .into(),
        );
    }
    let gap = length(start, "minimalClearance", "minimal gap")?;
    let number = |key: &str| row.get(key).and_then(Value::as_f64);
    let (Some(thickness), Some(radius), Some(factor)) = (
        number("thickness"),
        number("bend_radius"),
        number("neutral_factor"),
    ) else {
        return Err("walls that meet at a corner need a stated thickness, bend radius, and K-factor; this is not supported yet".into());
    };
    // Half the flat length of a right-angle bend: how far the relief's center lies past each
    // bend's start. The writer refuses corners of other angles.
    let half = std::f64::consts::FRAC_PI_4 * (radius + factor * thickness);
    let style = option(start, "defaultCornerStyle", "text").and_then(Value::as_str);
    let relief = match style {
        Some("SIMPLE") => Value::Null,
        Some("SIZED_ROUND") => {
            let size = length(start, "defaultRoundReliefDiameter", "corner relief size")?;
            // Onshape leaves out a circle that doesn't reach the corner of the sheet. SolidCraft
            // would still trim the walls with it.
            if size / 2.0 <= half * std::f64::consts::SQRT_2 {
                Value::Null
            } else {
                json!({"shape": "round", "size": size})
            }
        }
        Some("SIZED_RECTANGLE") => {
            let size = length(start, "defaultSquareReliefWidth", "corner relief size")?;
            if size / 2.0 <= half {
                return Err("walls that meet at a corner whose square relief is too small to reach the sheet are not supported yet".into());
            }
            json!({"shape": "rectangular", "size": size})
        }
        _ => {
            return Err(
                "walls that meet at a corner with this corner relief style are not supported yet"
                    .into(),
            )
        }
    };
    Ok(json!({"gap": gap, "relief": relief}))
}
