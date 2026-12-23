//! The solved sketch geometry of `sketches.json`.
//!
//! `features.json` states a sketch as it was at its last manual edit. When a variable or an
//! earlier feature changes afterwards, Onshape solves the sketch again and states the result
//! only in `sketches.json`. Every later reader of a sketch entity sees the solved numbers,
//! because they replace the outdated ones in the feature list before it is read.
//!
//! Where the solved sketch shows that the listed one is wrong and Dutchman cannot read it whole,
//! the sketch is stopped as well as named: outdated sizes are not the design's.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use serde_json::{Map, Value};

use super::{boolean_field, coordinate, number, rows, sketch, suppression, text, Mapping};
use crate::{Report, Severity};

/// How far two statements of one position can lie apart and still agree, in meters. Angles and
/// directions use the same number.
const AGREEMENT: f64 = 1e-9;
/// Bundle coordinates are meters; history rows are in millimeters.
const MM: f64 = 1000.0;
/// How far two readings of a history row can lie apart and still agree, in millimeters.
const ROW_AGREEMENT: f64 = AGREEMENT * MM;
/// How far the sweep between an arc's solved ends can lie from its solved sweep, in radians.
const SWEEP_AGREEMENT: f64 = 1e-6;

/// The entity rows of one solved sketch. A row whose id repeats is not usable.
type Solved<'a> = BTreeMap<&'a str, Option<&'a Value>>;

type Fields = Vec<(&'static str, f64)>;

/// Writes the solved geometry of `response` over the outdated geometry in `history`. Ids, roles,
/// constraints, and construction state stay as the feature list states them. Returns why each
/// sketch that must not be rebuilt is stopped, by feature id.
pub(super) fn apply(
    history: &mut Value,
    response: &Value,
    report: &mut Report,
) -> BTreeMap<String, String> {
    let mut stopped = BTreeMap::new();
    let Ok(sketches) = rows(response, "sketches") else {
        return stopped;
    };
    let mut solved = BTreeMap::<&str, Option<Solved<'_>>>::new();
    for sketch in sketches {
        // A row with a placement alone states no solution.
        let (Ok(native), Ok(entities)) = (text(sketch, "featureId"), rows(sketch, "entities"))
        else {
            continue;
        };
        let mut by_id = Solved::new();
        for row in entities {
            if let Ok(id) = text(row, "sketchEntityId") {
                by_id
                    .entry(id)
                    .and_modify(|repeated| *repeated = None)
                    .or_insert(Some(row));
            }
        }
        solved
            .entry(native)
            .and_modify(|repeated| *repeated = None)
            .or_insert(Some(by_id));
    }
    if solved.is_empty() {
        return stopped;
    }
    let features = history.get_mut("features").and_then(Value::as_array_mut);
    for feature in features.into_iter().flatten() {
        if feature.get("btType").and_then(Value::as_str) == Some("BTMSketch-151") {
            if let Some((native, reason)) = apply_sketch(feature, &solved, report) {
                stopped.insert(native, reason);
            }
        }
    }
    stopped
}

fn apply_sketch(
    feature: &mut Value,
    solved: &BTreeMap<&str, Option<Solved<'_>>>,
    report: &mut Report,
) -> Option<(String, String)> {
    let Ok(native) = text(feature, "featureId").map(str::to_owned) else {
        return None;
    };
    let suppressed = suppression(feature) == Ok(true);
    let subject = text(feature, "name").map_or_else(|_| native.clone(), str::to_owned);
    let stored = solved.get(native.as_str());
    let solution = stored.and_then(Option::as_ref);
    let mut stop = match (stored, solution) {
        (Some(None), _) => {
            Some("the solved sketch is stored more than once; fetch a new bundle".to_owned())
        }
        (_, Some(solution)) => solution
            .iter()
            .find(|(_, row)| row.is_none())
            .map(|(id, _)| {
                format!("the solved sketch states entity {id} more than once; fetch a new bundle")
            }),
        _ => None,
    };
    let mut moved = false;
    let mut unproved = None;
    let mut unread = BTreeMap::<String, BTreeSet<String>>::new();
    let entities = feature.get_mut("entities").and_then(Value::as_array_mut);
    for entity in entities.into_iter().flatten() {
        let id = text(entity, "entityId")
            .unwrap_or("an entity without an id")
            .to_owned();
        let result = solution
            .ok_or_else(|| "the solved sketch is missing or repeated".to_owned())
            .and_then(|solution| solve(entity, find(solution, &id)?, solution));
        // An entity whose listed form is not supported yet keeps its own reason.
        let readable = sketch::geometry(entity).ok();
        let row = solution.and_then(|solution| Some((find(solution, &id).ok()?, solution)));
        let away = readable
            .as_ref()
            .zip(row)
            .is_some_and(|(geometry, (row, solution))| {
                contradicted(entity, geometry, row, solution)
            });
        match result {
            Ok(changed) => {
                if away {
                    stop.get_or_insert_with(|| {
                        unsupported(&id, "its solved curve and solved points disagree")
                    });
                }
                moved |= changed && readable.is_some();
                // A solved spline states no control points, so only its ends are proven.
                if spline_entity(entity) && readable.is_some() {
                    unproved.get_or_insert(id);
                }
            }
            Err(reason) => {
                if away {
                    stop.get_or_insert_with(|| unsupported(&id, &reason));
                } else if readable.is_some() {
                    unproved.get_or_insert_with(|| id.clone());
                }
                unread.entry(reason).or_default().insert(id);
            }
        }
    }
    // Solved and listed curves in one sketch would no longer meet.
    if let (None, true, Some(id)) = (&stop, moved, &unproved) {
        stop = Some(format!(
            "the solved sketch differs from the drawn one, and the solved form of entity {id} is \
             missing or not supported yet"
        ));
    }
    // Onshape does not solve a suppressed sketch.
    if suppressed {
        return None;
    }
    for (reason, ids) in unread {
        report.push_coded(
            Severity::Degraded,
            subject.as_str(),
            "onshape/sketch.solution-unread",
            format!(
                "{reason}; kept the geometry of the last manual edit, which can be out of date, for {}. Compare these with the sketch in Onshape",
                ids.into_iter().collect::<Vec<_>>().join(", ")
            ),
        );
    }
    stop.map(|reason| (native, reason))
}

fn unsupported(id: &str, reason: &str) -> String {
    format!("the solved form of sketch entity {id} is not supported yet: {reason}")
}

fn spline_entity(entity: &Value) -> bool {
    matches!(
        entity.pointer("/geometry/btType").and_then(Value::as_str),
        Some("BTCurveGeometrySpline-118" | "BTCurveGeometryControlPointSpline-2197")
    )
}

fn find<'a>(solution: &Solved<'a>, id: &str) -> Mapping<&'a Value> {
    match solution.get(id) {
        Some(Some(row)) => Ok(*row),
        Some(None) => Err("the solved sketch repeats the entity".into()),
        None => Err("the solved sketch does not state the entity".into()),
    }
}

/// The numbers that the solved sketch states for one entity.
#[derive(Default)]
struct Changes {
    entity: Fields,
    geometry: Fields,
}

/// Writes the solved numbers into `entity`, and says whether any of them changed.
fn solve(entity: &mut Value, row: &Value, solution: &Solved<'_>) -> Mapping<bool> {
    let changes = changes(entity, row, solution)?;
    let agrees = |listed: Option<&Value>, fields: &Fields| {
        fields.iter().all(|(key, value)| {
            listed.is_some_and(|listed| {
                coordinate(listed, key).is_ok_and(|listed| (listed - value).abs() <= AGREEMENT)
            })
        })
    };
    // A sketch that was not solved again keeps every stored digit.
    if agrees(Some(&*entity), &changes.entity)
        && (changes.geometry.is_empty() || agrees(entity.get("geometry"), &changes.geometry))
    {
        return Ok(false);
    }
    let entity = entity
        .as_object_mut()
        .ok_or("the sketch entity is not an object")?;
    if !changes.geometry.is_empty() {
        let geometry = entity
            .get_mut("geometry")
            .and_then(Value::as_object_mut)
            .ok_or("the feature list states no geometry")?;
        write(geometry, changes.geometry);
    }
    write(entity, changes.entity);
    Ok(true)
}

/// `Changes` holds finite numbers only.
fn write(row: &mut Map<String, Value>, fields: Fields) {
    for (key, value) in fields {
        row.insert(key.to_owned(), Value::from(value));
    }
}

fn changes(entity: &Value, row: &Value, solution: &Solved<'_>) -> Mapping<Changes> {
    let stored = entity.get("btType").and_then(Value::as_str);
    let shape = row.get("sketchEntityType").and_then(Value::as_str);
    if (stored, shape) == (Some("BTMSketchPoint-158"), Some("skPoint")) {
        let [x, y] = pair(row, "position2d")?;
        return finite(Changes {
            entity: vec![("x", x), ("y", y)],
            geometry: Vec::new(),
        });
    }
    let listed = entity
        .get("geometry")
        .ok_or("the feature list states no geometry")?;
    let curve = listed.get("btType").and_then(Value::as_str);
    let segment = stored == Some("BTMSketchCurveSegment-155");
    if matches!(
        curve,
        Some("BTCurveGeometrySpline-118" | "BTCurveGeometryControlPointSpline-2197")
    ) && shape.is_some_and(|shape| shape.contains("Spline"))
    {
        spline(entity, listed, row, solution)?;
        return Ok(Changes::default());
    }
    let geometry = row
        .get("geometry")
        .ok_or("the solved sketch states no geometry for the entity")?;
    finite(match (curve, shape, segment) {
        (Some("BTCurveGeometryLine-117"), Some("skLineSegment"), true) => {
            let [x, y] = pair(geometry, "position2d")?;
            let [dx, dy] = pair(geometry, "direction2d")?;
            Changes {
                entity: parameters(row)?,
                geometry: vec![("pntX", x), ("pntY", y), ("dirX", dx), ("dirY", dy)],
            }
        }
        (Some("BTCurveGeometryCircle-115"), Some("skCircle"), false) => {
            let [x, y] = pair(geometry, "center2d")?;
            Changes {
                entity: Vec::new(),
                geometry: vec![
                    ("xCenter", x),
                    ("yCenter", y),
                    ("radius", radius(geometry)?),
                ],
            }
        }
        (Some("BTCurveGeometryCircle-115"), Some("skArc"), true) => {
            arc(entity, listed, row, geometry, solution)?
        }
        (Some("BTCurveGeometryEllipse-1189"), Some("skEllipticalArc"), true) => {
            ellipse(entity, listed, row, geometry, solution)?
        }
        _ => return Err("the solved form of the entity is not supported yet".into()),
    })
}

fn finite(changes: Changes) -> Mapping<Changes> {
    if changes
        .entity
        .iter()
        .chain(&changes.geometry)
        .all(|(_, value)| value.is_finite())
    {
        Ok(changes)
    } else {
        Err("a solved value is not finite".into())
    }
}

fn radius(geometry: &Value) -> Mapping<f64> {
    Some(number(geometry, "radius")?)
        .filter(|radius| *radius > 0.0)
        .ok_or_else(|| "the solved radius is not positive".into())
}

/// The solved parameters of an arc count from an axis that the solved sketch does not state, so
/// the solved end points give the angles from the listed axis.
fn arc(
    entity: &Value,
    listed: &Value,
    row: &Value,
    geometry: &Value,
    solution: &Solved<'_>,
) -> Mapping<Changes> {
    let clockwise = boolean_field(listed, "clockwise")?;
    if clockwise != boolean_field(geometry, "clockWise")? {
        return Err("the solved arc turns the other way".into());
    }
    let sense = if clockwise { -1.0 } else { 1.0 };
    let [x, y] = pair(geometry, "center2d")?;
    let [start, end] = ends(entity, row, solution)?;
    let axis = coordinate(listed, "yDir")?.atan2(coordinate(listed, "xDir")?);
    let angle = |[px, py]: [f64; 2]| sense * ((py - y).atan2(px - x) - axis);
    let first = nearest_turn(angle(start), coordinate(entity, "startParam")?);
    let span = coordinate(row, "endParameter")? - coordinate(row, "startParameter")?;
    let sweep = nearest_turn(angle(end) - first, span);
    if (sweep - span).abs() > SWEEP_AGREEMENT {
        return Err("its solved ends and solved sweep disagree".into());
    }
    Ok(Changes {
        entity: vec![("startParam", first), ("endParam", first + sweep)],
        geometry: vec![
            ("xCenter", x),
            ("yCenter", y),
            ("radius", radius(geometry)?),
        ],
    })
}

/// The angle that equals `angle` up to whole turns and lies nearest `reference`.
fn nearest_turn(angle: f64, reference: f64) -> f64 {
    reference + (angle - reference + PI).rem_euclid(TAU) - PI
}

/// The solved sketch states no radii for an elliptical arc, so the listed ones hold only where
/// they reach the solved end points.
fn ellipse(
    entity: &Value,
    listed: &Value,
    row: &Value,
    geometry: &Value,
    solution: &Solved<'_>,
) -> Mapping<Changes> {
    let sense = if boolean_field(listed, "clockwise")? {
        -1.0
    } else {
        1.0
    };
    let [x, y] = pair(geometry, "center2d")?;
    let [dx, dy] = pair(geometry, "majorAxis2d")?;
    let (major, minor) = (number(listed, "radius")?, number(listed, "minorRadius")?);
    let span = parameters(row)?;
    for ((_, parameter), point) in span.iter().zip(ends(entity, row, solution)?) {
        let (sine, cosine) = parameter.sin_cos();
        let (u, v) = (major * cosine, minor * sense * sine);
        if !meets([x + u * dx - v * dy, y + u * dy + v * dx], point) {
            return Err("the solved ellipse has other radii, which it does not state".into());
        }
    }
    Ok(Changes {
        entity: span,
        geometry: vec![("xCenter", x), ("yCenter", y), ("xDir", dx), ("yDir", dy)],
    })
}

/// The solved sketch states no control points for a spline, so the listed ones hold only where
/// both ends are still in place.
fn spline(entity: &Value, listed: &Value, row: &Value, solution: &Solved<'_>) -> Mapping<()> {
    let controls = rows(listed, "controlPoints")?
        .iter()
        .map(|value| value.as_f64().ok_or("a spline control point is no number"))
        .collect::<Result<Vec<_>, _>>()?;
    let ([x0, y0, ..], [.., x1, y1]) = (controls.as_slice(), controls.as_slice()) else {
        return Err("the spline has no control points".into());
    };
    let [start, end] = ends(entity, row, solution)?;
    if meets([*x0, *y0], start) && meets([*x1, *y1], end) {
        Ok(())
    } else {
        Err("the solved spline has other control points, which it does not state".into())
    }
}

/// The solved start and end point of a curve segment.
fn ends(entity: &Value, row: &Value, solution: &Solved<'_>) -> Mapping<[[f64; 2]; 2]> {
    let end = |key: &str| {
        let id = text(row, key)?;
        if text(entity, key).is_ok_and(|listed| listed != id) {
            return Err("the solved curve ends at another point".to_owned());
        }
        let point =
            find(solution, id).map_err(|_| "the solved end points are missing".to_owned())?;
        pair(point, "position2d")
    };
    Ok([end("startPointId")?, end("endPointId")?])
}

fn meets(at: [f64; 2], point: [f64; 2]) -> bool {
    (at[0] - point[0]).hypot(at[1] - point[1]) <= AGREEMENT
}

fn parameters(row: &Value) -> Mapping<Fields> {
    Ok(vec![
        ("startParam", coordinate(row, "startParameter")?),
        ("endParam", coordinate(row, "endParameter")?),
    ])
}

fn pair(row: &Value, key: &str) -> Mapping<[f64; 2]> {
    let vector = row
        .get(key)
        .filter(|vector| vector.is_object())
        .ok_or_else(|| format!("the solved {key} is missing"))?;
    Ok([coordinate(vector, "x")?, coordinate(vector, "y")?])
}

/// Whether a solved point, or a solved ellipse radius, is away from where `geometry` has it.
fn contradicted(entity: &Value, geometry: &Value, row: &Value, solution: &Solved<'_>) -> bool {
    let at = |point: Option<&Value>| Some([number(point?, "u").ok()?, number(point?, "v").ok()?]);
    let clockwise = entity
        .pointer("/geometry/clockwise")
        .and_then(Value::as_bool)
        == Some(true);
    let [start, end] = match geometry.get("kind").and_then(Value::as_str) {
        Some("line") => [at(geometry.get("start")), at(geometry.get("end"))],
        Some("arc") => {
            let [a, b] = [
                arc_end(geometry, "start_angle"),
                arc_end(geometry, "end_angle"),
            ];
            // A clockwise arc is stated from Onshape's end point to its start point.
            if clockwise {
                [b, a]
            } else {
                [a, b]
            }
        }
        Some("nurbs") => {
            let poles = geometry
                .pointer("/curve/poles/points")
                .and_then(Value::as_array);
            [
                at(poles.and_then(|poles| poles.first())),
                at(poles.and_then(|poles| poles.last())),
            ]
        }
        _ => [None, None],
    };
    let points = [
        ("startPointId", start),
        ("endPointId", end),
        ("centerId", at(geometry.get("center"))),
    ];
    let away = points.into_iter().any(|(key, stated)| {
        let solved = text(entity, key)
            .ok()
            .and_then(|key| find(solution, key).ok())
            .and_then(|point| pair(point, "position2d").ok());
        matches!((stated, solved), (Some([u, v]), Some([x, y]))
            if (u - x * MM).abs() > ROW_AGREEMENT || (v - y * MM).abs() > ROW_AGREEMENT)
    });
    let resized = [("major_radius", "radius"), ("minor_radius", "minorRadius")]
        .into_iter()
        .any(|(key, stored)| {
            matches!(
                (number(geometry, key), row.get("geometry").map(|g| number(g, stored))),
                (Ok(a), Some(Ok(b))) if (a - b * MM).abs() > ROW_AGREEMENT
            )
        });
    away || resized
}

/// Where the arc `geometry` is at its angle `key`.
fn arc_end(geometry: &Value, key: &str) -> Option<[f64; 2]> {
    let angle = number(geometry, key).ok()?;
    let radius = number(geometry, "radius").ok()?;
    let center = geometry.get("center")?;
    Some([
        number(center, "u").ok()? + radius * angle.cos(),
        number(center, "v").ok()? + radius * angle.sin(),
    ])
}

#[cfg(test)]
mod tests;
