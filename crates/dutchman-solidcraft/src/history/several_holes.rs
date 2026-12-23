//! One source hole at points of several sketches, written as one hole for each sketch.
//!
//! A SolidCraft hole takes its points from one sketch. The source's points stay linked to the
//! sketches that hold them only when each sketch has a hole of its own.
use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::{describe, extrude, hole, name, operation_enum, operation_kind, Context};

const MAX_HOLES: usize = 256;
const MALFORMED: &str = "its holes at points of several sketches are malformed";

/// Maps the row and each of its `additional_holes`. The last hole is returned and keeps the
/// source name; the others go to `ctx.extra`, which is written before it.
pub(super) fn map(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
) -> Result<Value, String> {
    if feature.pointer("/definition/kind").and_then(Value::as_str) != Some("operation")
        || operation_kind(feature) != Some("hole")
    {
        return Err(MALFORMED.to_owned());
    }
    let mut first = operation_enum(feature).clone();
    let more = first
        .get_mut("value")
        .and_then(Value::as_object_mut)
        .and_then(|fields| fields.remove("additional_holes"))
        .ok_or(MALFORMED)?;
    let Value::Array(more) = more else {
        return Err(MALFORMED.to_owned());
    };
    if more.is_empty() || more.len() >= MAX_HOLES {
        return Err("its number of sketches with hole points is not supported yet".to_owned());
    }
    let mut recipes = vec![first];
    recipes.extend(more);
    let label = name(feature).unwrap_or("Hole");
    let count = recipes.len();
    for (index, recipe) in recipes.into_iter().enumerate() {
        let definition = recipe
            .get("value")
            .filter(|_| recipe.get("kind").and_then(Value::as_str) == Some("hole"))
            .ok_or(MALFORMED)?;
        let mut source = feature.clone();
        *source.pointer_mut("/definition/value").ok_or(MALFORMED)? = recipe.clone();
        let number = index.saturating_add(1);
        let proofs = ctx.blends.len();
        // The holes differ only in their points: what is said of the last holds for all.
        let mut notes = Report::default();
        let last = number == count;
        let mut hole = hole::map(
            &source,
            definition,
            ctx,
            if last { &mut *report } else { &mut notes },
        )?;
        if last {
            report.push(
                Severity::Info,
                describe(feature),
                format!(
                    "its points lie in {count} sketches, so Dutchman wrote one hole for each sketch"
                ),
            );
            return Ok(hole);
        }
        if let Some(fields) = hole.as_object_mut() {
            fields.insert(
                "name".to_owned(),
                json!(format!("{label} (sketch {number})")),
            );
        }
        let proofs = proofs..ctx.blends.len();
        extrude::prove_next_extra(ctx, proofs);
        ctx.extra.push(hole);
    }
    Err(MALFORMED.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::several_sketches;
    use super::super::sketch::{Mapped, Shape};
    use super::*;

    /// A sketch 10 mm up on XY with one point.
    fn sketch(feature: u64, at: [f64; 2]) -> Mapped {
        Mapped {
            feature,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 10.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: vec![("origin".to_owned(), [0.0, 0.0]), ("p1".to_owned(), at)],
            shapes: BTreeMap::from([("point".to_owned(), Shape::Point(1))]),
        }
    }

    fn recipe(sketch: &str) -> Value {
        json!({"kind": "hole", "value": {
            "profile": {"kind": "sketch_entities", "value": {"sketch": sketch, "entities": ["point"]}},
            "profile_filter": "all", "infer_target_body": true,
            "direction": {"x": 0.0, "y": 0.0, "z": -1.0},
            "shape": {"construction": {"kind": "form", "value": {"kind": {"kind": "simple"}}},
                "diameter": 4.0},
            "extent": {"kind": "blind", "length": 6.0}, "bottom": {"kind": "flat"}}})
    }

    fn feature(more: Value) -> Value {
        let mut first = recipe("a");
        first["value"]["additional_holes"] = more;
        json!({"id": "drill", "name": "Hole", "ordinal": 3,
            "definition": {"kind": "operation", "value": first}})
    }

    fn context(model: &Value) -> Context<'_> {
        let mut ctx = Context::testing(model);
        ctx.sketches.insert("a".to_owned(), sketch(7, [2.0, 3.0]));
        ctx.sketches.insert("b".to_owned(), sketch(8, [6.0, 5.0]));
        ctx
    }

    #[test]
    fn each_sketch_gets_a_hole_and_later_steps_find_all_of_them() {
        let model = json!({});
        let mut ctx = context(&model);
        let mut report = Report::default();
        let feature = feature(json!([recipe("b")]));
        let last = map(&feature, &mut ctx, &mut report).unwrap();
        let [first] = ctx.extra.as_slice() else {
            panic!("one hole is written before the last");
        };
        assert_eq!(first["name"], "Hole (sketch 1)");
        assert_eq!(first["points"], json!({"sketch": 7, "ids": ["p1"]}));
        assert_eq!(first["position"], json!([2.0, 3.0, 10.0]));
        assert_eq!(last["name"], "Hole");
        assert_eq!(last["points"], json!({"sketch": 8, "ids": ["p1"]}));
        assert_eq!(last["position"], json!([6.0, 5.0, 10.0]));
        for key in ["diameter", "depth", "direction", "hole"] {
            assert_eq!(first[key], last[key], "{key}");
        }
        assert_ne!(first["id"], last["id"]);
        // Each hole proves its own body, on the state just before it.
        let extras: Vec<_> = ctx.blends.iter().map(|pending| pending.extra).collect();
        assert_eq!(extras, [Some(0), None]);
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("one hole for each sketch")));

        // A pattern repeats both; a step that would reach only one of them is refused.
        let written = [ctx.extra[0].clone(), last];
        several_sketches::note(&feature, &written, &mut ctx);
        assert_eq!(ctx.pattern_features["drill"], ["Hole (sketch 1)", "Hole"]);
        let step = |kind: &str| {
            json!({"definition": {"kind": "operation", "value": {
                "kind": kind, "value": {"source": "drill"}}}})
        };
        assert!(several_sketches::refuse_dependent(&step("pattern"), &ctx).is_ok());
        assert!(several_sketches::refuse_dependent(&step("move_body"), &ctx).is_err());
    }

    #[test]
    fn a_missing_sketch_or_a_malformed_list_is_refused() {
        let model = json!({});
        for more in [
            json!([]),
            json!([{"kind": "extrude", "value": {}}]),
            json!([recipe("missing")]),
        ] {
            let mut ctx = context(&model);
            assert!(map(&feature(more), &mut ctx, &mut Report::default()).is_err());
        }
    }
}
