//! A hole whose picked points lie in several sketches of one plane.
//!
//! The source has one step. It becomes one row: the hole at the points of the first sketch,
//! with the holes of the other sketches in `additional_holes`. One row keeps the count of
//! source features, the suppression and the owner of the parameters.

use serde_json::{json, Map, Value};

use super::super::json::{kind, payload};
use super::super::ops::stated;
use super::super::parameters::Binder;
use super::super::sketch::Sketches;
use super::super::whole_sketches::{same_plane, Plane};
use super::super::Plan;
use super::{direction, recipe, restates_sketch_plane, settle, starts_on_its_sketch, Projection};

const PICKS: &str = "/positions/value/points/picks/value";
const MAX_SKETCHES: usize = 256;
const MAX_POINTS: usize = 1024;

/// The row of a hole whose picks are points of two or more sketches; `None` for every other
/// hole, a pick of a whole sketch included.
pub(in super::super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Option<Projection> {
    if operation.pointer("/positions/kind").and_then(Value::as_str) != Some("points") {
        return None;
    }
    let picks = operation.pointer(PICKS)?.as_array()?;
    let mut groups: Vec<(&str, Vec<&Value>)> = Vec::new();
    for pick in picks {
        let target = pick
            .get("target")
            .filter(|target| kind(target) == Some("sketch_entity"))?;
        let sketch = sketches.sketch_of(payload(target).as_str()?)?;
        match groups.iter_mut().find(|(known, _)| *known == sketch) {
            Some((_, picks)) => picks.push(pick),
            None => groups.push((sketch, vec![pick])),
        }
        if groups.len() > MAX_SKETCHES {
            return Some(Err(
                "its points lie in too many sketches; not supported yet".to_owned(),
            ));
        }
    }
    if groups.len() < 2 {
        return None;
    }
    if picks.len() > MAX_POINTS {
        return Some(Err(
            "it has too many points in several sketches; not supported yet".to_owned(),
        ));
    }
    Some(holes(operation, &groups, feature, plan, sketches, binder))
}

fn holes(
    operation: &Value,
    groups: &[(&str, Vec<&Value>)],
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    if super::both_sides(operation)? {
        return Err("a hole to both sides of several sketches is not supported yet".to_owned());
    }
    if direction(operation.get("direction"))?.is_none() {
        return Err(
            "its points lie in several sketches and its drilling direction is not stated; not supported yet"
                .to_owned(),
        );
    }
    // Another end can meet what an earlier hole of the same step left.
    if !matches!(
        operation.pointer("/extent/kind").and_then(Value::as_str),
        Some("amount" | "through_all")
    ) {
        return Err("its points lie in several sketches, which is supported only for a stated depth or a hole through all yet".to_owned());
    }
    let mut plane: Option<Plane> = None;
    for (sketch, _) in groups {
        let frame = sketches
            .origin(sketch)
            .zip(sketches.normal(sketch))
            .ok_or("the plane of a sketch that holds its points is not resolved")?;
        if !same_plane(*plane.get_or_insert(frame), frame) {
            return Err("its points lie in several sketches that are not in one plane with the same normal; not supported yet".to_owned());
        }
    }
    let mut singles = Vec::new();
    for (_, picks) in groups {
        let mut single = operation.clone();
        *single
            .pointer_mut(PICKS)
            .ok_or("its points are not a named pick")? = json!(picks);
        singles.push(single);
    }
    // One plane holds all the points, so a start on the plane of any of these sketches says
    // nothing more.
    if let Some(start) = operation.get("start").filter(|start| stated(start)) {
        let known = singles
            .iter()
            .filter_map(|single| single.get("positions"))
            .any(|positions| {
                starts_on_its_sketch(start, positions, sketches)
                    || restates_sketch_plane(start, positions, feature)
            });
        if !known {
            return Err("its points lie in several sketches and it starts somewhere other than on their plane; not supported yet".to_owned());
        }
    }
    let mut rows = Vec::new();
    let mut dependencies = Vec::new();
    let mut change = None;
    for single in &mut singles {
        if let Some(fields) = single.as_object_mut() {
            fields.remove("start");
        }
        let (row, reads, changed) = recipe(single, feature, plan, sketches, binder)?;
        rows.push(row);
        dependencies.extend(reads);
        change = changed;
    }
    apart(&rows, sketches)?;
    // The stored states hold the walls of all the holes together.
    settle(&mut rows, change, sketches)?;
    let mut rows = rows.into_iter();
    let mut first = rows.next().ok_or("its points are empty")?;
    let more: Vec<Value> = rows
        .map(|row| json!({"kind": "hole", "value": row}))
        .collect();
    first.insert("additional_holes".to_owned(), Value::Array(more));
    dependencies.sort();
    dependencies.dedup();
    Ok((json!({"kind": "hole", "value": first}), dependencies))
}

/// Refuses holes of different sketches that touch: the holes are cut one after the other, and
/// the entry of a later one could then lie at the bottom of an earlier one.
fn apart(rows: &[Map<String, Value>], sketches: &Sketches<'_>) -> Result<(), String> {
    const UNKNOWN: &str =
        "its points lie in several sketches and its size or a position is not known; not supported yet";
    let mut width: f64 = 0.0;
    let mut spots: Vec<Vec<[f64; 3]>> = Vec::new();
    for row in rows {
        let shape = row.get("shape").ok_or(UNKNOWN)?;
        let bore = shape
            .get("diameter")
            .and_then(Value::as_f64)
            .filter(|diameter| diameter.is_finite() && *diameter > 0.0)
            .ok_or(UNKNOWN)?;
        let head = shape
            .pointer("/construction/value/kind/diameter")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        width = width.max(bore).max(head);
        let points = row
            .get("profile")
            .and_then(|profile| profile.pointer("/value/entities"))
            .and_then(Value::as_array)
            .ok_or(UNKNOWN)?
            .iter()
            .map(|entity| sketches.point_in_model(entity.as_str()?))
            .collect::<Option<Vec<_>>>()
            .ok_or(UNKNOWN)?;
        spots.push(points);
    }
    for (index, points) in spots.iter().enumerate() {
        let later = spots.iter().skip(index.saturating_add(1)).flatten();
        for other in later {
            for point in points {
                let square: f64 = point
                    .iter()
                    .zip(other)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum();
                let gap = square.sqrt() - width;
                if !gap.is_finite() || gap <= 1e-6 {
                    return Err("its points lie in several sketches and two of its holes touch each other; not supported yet".to_owned());
                }
            }
        }
    }
    Ok(())
}
