//! Exact planar loops selected from a spatial sketch, for an extrusion or a loft section.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::super::sketch::{
    cross, distance, dot, number, synthesized, unit, v3, COINCIDENT, PARALLEL, V3,
};
use super::Context;

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a.get(i).copied().unwrap_or(0.0) - b.get(i).copied().unwrap_or(0.0))
}

struct Frame {
    origin: V3,
    normal: V3,
    x: V3,
    y: V3,
}

impl Frame {
    fn point(&self, value: Option<&Value>) -> Result<Value, String> {
        let point = v3(value).ok_or("its 3D profile has a missing point")?;
        let d = sub(point, self.origin);
        if dot(d, self.normal).abs() > COINCIDENT {
            return Err("its 3D sketch profile boundary is not planar".to_owned());
        }
        Ok(json!({"u":dot(d,self.x),"v":dot(d,self.y)}))
    }

    /// An exact 2D geometry and whether its stored traversal reverses the source curve.
    fn geometry(&self, geometry: &Value) -> Result<(Value, bool), String> {
        let kind = geometry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let out = match kind {
            "line" => {
                json!({"kind":"line","start":self.point(geometry.get("start"))?,"end":self.point(geometry.get("end"))?})
            }
            "circle" | "arc" => {
                let normal = v3(geometry.get("normal"))
                    .and_then(unit)
                    .ok_or("its 3D profile curve has no normal")?;
                let sign = dot(normal, self.normal);
                if sign.abs() < 1.0 - PARALLEL {
                    return Err("its 3D sketch profile boundary is not planar".to_owned());
                }
                let center = self.point(geometry.get("center"))?;
                let radius =
                    number(geometry.get("radius")).ok_or("its 3D profile curve has no radius")?;
                if kind == "circle" {
                    return Ok((
                        json!({"kind":"circle","center":center,"radius":radius}),
                        false,
                    ));
                }
                let reference = v3(geometry.get("reference_direction"))
                    .and_then(unit)
                    .ok_or("its 3D profile arc has no reference direction")?;
                let zero = dot(reference, self.y).atan2(dot(reference, self.x));
                let a = number(geometry.get("start_angle"))
                    .ok_or("its 3D profile arc has no start angle")?;
                let b = number(geometry.get("end_angle"))
                    .ok_or("its 3D profile arc has no end angle")?;
                let turn = std::f64::consts::TAU;
                if a == b || ((b - a).abs() - turn).abs() <= PARALLEL {
                    return Ok((
                        json!({"kind":"circle","center":center,"radius":radius}),
                        false,
                    ));
                }
                if (b - a).abs() > turn + PARALLEL {
                    return Err("multi-turn 3D profile arcs are not supported yet".to_owned());
                }
                let (start, end) = if sign > 0.0 {
                    (zero + a, zero + b)
                } else {
                    (zero - b, zero - a)
                };
                return Ok((
                    json!({"kind":"arc","center":center,"radius":radius,"start_angle":start,"end_angle":end}),
                    sign < 0.0,
                ));
            }
            "nurbs" => {
                let mut curve = geometry
                    .get("curve")
                    .cloned()
                    .ok_or("its 3D profile spline has no curve")?;
                let rational =
                    curve.pointer("/poles/kind").and_then(Value::as_str) == Some("rational");
                let points = curve
                    .pointer_mut("/poles/points")
                    .and_then(Value::as_array_mut)
                    .ok_or("its 3D profile spline has no poles")?;
                for point in points {
                    if rational {
                        let at = self.point(point.get("point"))?;
                        point
                            .as_object_mut()
                            .ok_or("its 3D profile spline pole is missing")?
                            .insert("point".to_owned(), at);
                    } else {
                        *point = self.point(Some(point))?;
                    }
                }
                json!({"kind":"nurbs","curve":curve})
            }
            // The 3D sketch is written without this curve.
            "not_carried" | "native" => {
                let why = match geometry.get("why").and_then(Value::as_str) {
                    Some(why) => why.to_owned(),
                    None => {
                        let native = geometry.get("native_kind").and_then(Value::as_str);
                        format!(
                            "source geometry \"{}\" has no neutral form",
                            native.unwrap_or("unknown")
                        )
                    }
                };
                return Err(format!(
                    "its 3D profile uses a curve the 3D sketch does not carry: {why}"
                ));
            }
            _ => {
                return Err(format!(
                    "a 3D sketch profile with {kind} geometry is not supported yet"
                ))
            }
        };
        Ok((out, false))
    }
}

/// SolidCraft extrudes planar sketch curves, so keep the 3D source and make an exact planar
/// profile copy. Its body must pass the existing source comparison before it is retained.
pub(in crate::history) fn map(
    reference: &Value,
    ctx: &mut Context,
) -> Result<(String, Value), String> {
    map_limited(reference, ctx, super::constraints::MAX_CONSTRAINTS)
}

/// Share the spatial relation allocation budget with the separate planar copy.
fn map_limited(
    reference: &Value,
    ctx: &mut Context,
    constraint_limit: usize,
) -> Result<(String, Value), String> {
    if ctx.target_version < crate::SolidCraftVersion::V0_44_0 {
        return Err("its sketch is not an earlier mapped sketch".to_owned());
    }
    let value = reference
        .get("value")
        .ok_or("its 3D profile selection is missing")?;
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or("its 3D profile sketch is missing")?;
    if !ctx.spatial.contains_key(sketch) {
        return Err("its sketch is not an earlier mapped 3D sketch".to_owned());
    }
    let profiles = ctx
        .row("spatial_sketches", sketch)
        .and_then(|s| s.get("profiles"))
        .and_then(Value::as_array)
        .ok_or("its 3D sketch has no resolved profiles")?;
    let selected = value
        .get("profiles")
        .and_then(Value::as_array)
        .filter(|p| !p.is_empty() && p.len() <= 256)
        .ok_or("its 3D profile selection is empty or exceeds the profile limit")?;
    let selected = selected
        .iter()
        .map(|index| {
            index
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| profiles.get(i))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("its 3D profile is missing")?;
    copy(
        sketch,
        &selected,
        "3D sketch extrude profile",
        ctx,
        constraint_limit,
    )
}

/// The most curves one loft section takes from a 3D sketch.
const MAX_SECTION: usize = 1000;

/// A loft section of curves picked in a 3D sketch. SolidCraft lofts the profiles of planar
/// sketches, so the curves are copied exactly to one, as for an extrude. The picks state neither
/// a plane nor an order: both follow from the solved curves, which must form one closed loop
/// in one plane.
pub(in crate::history) fn section(
    value: Option<&Value>,
    ctx: &mut Context,
) -> Result<(String, Value), String> {
    let malformed = || "its loft section in a 3D sketch is malformed".to_owned();
    let value = value.ok_or_else(malformed)?;
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let picked = value
        .get("curves")
        .and_then(Value::as_array)
        .filter(|curves| !curves.is_empty())
        .ok_or_else(malformed)?;
    if picked.len() > MAX_SECTION {
        return Err(format!(
            "a loft section of more than {MAX_SECTION} 3D sketch curves is not supported yet"
        ));
    }
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err("a loft section drawn in a 3D sketch needs SolidCraft 0.69 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    let mapped = ctx
        .spatial
        .get(sketch)
        .ok_or("its loft section's sketch is not an earlier mapped 3D sketch")?;
    let mut curves = Vec::with_capacity(picked.len());
    for id in picked {
        let id = id.as_str().ok_or_else(malformed)?;
        let geometry = ctx
            .row("spatial_sketch_entities", id)
            .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch))
            .and_then(|row| row.get("geometry"))
            .filter(|_| mapped.wires.contains_key(id))
            .ok_or("its loft section uses a curve the 3D sketch does not carry")?;
        if !matches!(
            geometry.get("kind").and_then(Value::as_str),
            Some("line" | "arc" | "circle" | "nurbs")
        ) {
            return Err("its loft section picks a 3D sketch entity that is not a curve".to_owned());
        }
        curves.push((id, geometry));
    }
    let ends = curves
        .iter()
        .map(|(_, geometry)| {
            let ends = super::ends(geometry)?;
            Ok(ends.map(|[start, end]| [start.at, end.at]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let boundary: Vec<Value> = closed_loop(&ends)?
        .into_iter()
        .filter_map(|(index, reversed)| {
            let (id, _) = curves.get(index)?;
            Some(json!({"entity": id, "reversed": reversed}))
        })
        .collect();
    let geometries: Vec<&Value> = curves.iter().map(|(_, geometry)| *geometry).collect();
    let (origin, normal, x) = plane_of(&geometries, &ends)?;
    let row = json!({"origin": xyz(origin), "normal": xyz(normal), "u_axis": xyz(x),
        "boundary": boundary});
    copy(
        sketch,
        &[&row],
        "3D sketch loft section",
        ctx,
        super::constraints::MAX_CONSTRAINTS,
    )
}

fn xyz([x, y, z]: V3) -> Value {
    json!({"x": x, "y": y, "z": z})
}

fn length(v: V3) -> f64 {
    dot(v, v).sqrt()
}

/// The order in which curves with these ends run around one closed loop, each with whether the
/// loop runs against it. `None` for ends is a curve that closes on itself.
fn closed_loop(ends: &[Option<[V3; 2]>]) -> Result<Vec<(usize, bool)>, String> {
    let meet = |a: V3, b: V3| length(sub(a, b)) <= COINCIDENT;
    if let [only] = ends {
        return match only {
            Some([start, end]) if !meet(*start, *end) => Err(OPEN.to_owned()),
            _ => Ok(vec![(0, false)]),
        };
    }
    let ends: Vec<[V3; 2]> = ends
        .iter()
        .map(|ends| ends.filter(|[start, end]| !meet(*start, *end)))
        .collect::<Option<_>>()
        .ok_or(BRANCHED)?;
    // The one other curve end that meets each curve end.
    let mut joined = Vec::with_capacity(ends.len());
    for (index, curve) in ends.iter().enumerate() {
        let mut both = [None, None];
        for (slot, point) in both.iter_mut().zip(curve) {
            for (other, points) in ends.iter().enumerate() {
                for (side, at) in points.iter().enumerate() {
                    if other != index && meet(*point, *at) && slot.replace((other, side)).is_some()
                    {
                        return Err(BRANCHED.to_owned());
                    }
                }
            }
        }
        let [Some(before), Some(after)] = both else {
            return Err(OPEN.to_owned());
        };
        joined.push([before, after]);
    }
    // Enter each curve at one end and leave it at the other, back to the first.
    let mut order = vec![(0, false)];
    let mut at = joined.first().map(|[_, after]| *after);
    while let Some((curve, entered)) = at.filter(|(curve, _)| *curve != 0) {
        if order.len() >= ends.len() {
            return Err(BRANCHED.to_owned());
        }
        order.push((curve, entered == 1));
        at = joined
            .get(curve)
            .map(|[before, after]| if entered == 0 { *after } else { *before });
    }
    if order.len() == ends.len() {
        Ok(order)
    } else {
        Err(BRANCHED.to_owned())
    }
}

const OPEN: &str = "its loft section in a 3D sketch is not closed: a curve end meets no other \
picked curve; lofts through open curves are not supported yet";

const BRANCHED: &str = "its loft section in a 3D sketch is not one closed loop: the picked curves \
branch or form several loops, which is not supported yet";

/// The plane that a closed loop of solved curves lies in, as its origin, normal and an axis.
/// Whether every curve lies in it is checked where the curves are copied.
fn plane_of(curves: &[&Value], ends: &[Option<[V3; 2]>]) -> Result<(V3, V3, V3), String> {
    const FLAT: &str = "its loft section in a 3D sketch encloses no area";
    let mut points: Vec<V3> = ends.iter().flatten().flatten().copied().collect();
    let mut normal = None;
    for curve in curves {
        match curve.get("kind").and_then(Value::as_str) {
            Some("circle" | "arc") => {
                normal = normal.or_else(|| v3(curve.get("normal")).and_then(unit));
                if let (Some(center), Some(reference)) = (
                    v3(curve.get("center")),
                    v3(curve.get("reference_direction")),
                ) {
                    points.push(center);
                    points.push(sub(center, reference));
                }
            }
            Some("nurbs") => points.extend(
                curve
                    .pointer("/curve/poles/points")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|pole| v3(pole.get("point").or(Some(pole)))),
            ),
            _ => {}
        }
    }
    let origin = *points.first().ok_or(FLAT)?;
    let longest = |vectors: &mut dyn Iterator<Item = V3>| {
        vectors.max_by(|a, b| length(*a).total_cmp(&length(*b)))
    };
    let span = longest(&mut points.iter().map(|point| sub(*point, origin)))
        .and_then(unit)
        .ok_or(FLAT)?;
    let normal = match normal {
        Some(normal) => normal,
        None => longest(&mut points.iter().map(|point| cross(span, sub(*point, origin))))
            .filter(|normal| length(*normal) > COINCIDENT)
            .and_then(unit)
            .ok_or(FLAT)?,
    };
    let off = dot(span, normal);
    let x = unit(sub(span, normal.map(|part| part * off)))
        .ok_or("its 3D sketch profile boundary is not planar")?;
    Ok((origin, normal, x))
}

/// A planar sketch named `title` that holds exact copies of the boundaries `selected` of the 3D
/// sketch `sketch`, each a row with its plane and the curves it runs along.
fn copy(
    sketch: &str,
    selected: &[&Value],
    title: &str,
    ctx: &mut Context,
    constraint_limit: usize,
) -> Result<(String, Value), String> {
    let first_profile = selected.first().ok_or("its 3D profile is missing")?;
    let origin = v3(first_profile.get("origin")).ok_or("its 3D profile origin is missing")?;
    let normal = v3(first_profile.get("normal"))
        .and_then(unit)
        .ok_or("its 3D profile normal is missing")?;
    let x = v3(first_profile.get("u_axis"))
        .and_then(unit)
        .ok_or("its 3D profile axis is missing")?;
    let y = unit(cross(normal, x)).ok_or("its 3D profile axes are parallel")?;
    let mut rings = Vec::new();
    let mut ids = BTreeSet::new();
    let frame = Frame {
        origin,
        normal,
        x,
        y,
    };
    let mut entities = Vec::new();
    for profile in selected {
        let ring = profile
            .get("boundary")
            .and_then(Value::as_array)
            .filter(|r| !r.is_empty() && r.len() <= 2000)
            .ok_or("its 3D profile is not a resolved bounded loop")?;
        // SolidCraft 0.44 profile detection admits at most 2,000 lifted edges.
        if entities.len().saturating_add(ring.len()) > 2000 {
            return Err("its 3D profile selection exceeds SolidCraft’s 2000-edge limit".to_owned());
        }
        let mut boundary = Vec::new();
        for use_ in ring {
            let entity = use_
                .get("entity")
                .and_then(Value::as_str)
                .ok_or("its 3D profile boundary is missing")?;
            let row = ctx
                .row("spatial_sketch_entities", entity)
                .filter(|e| e.get("sketch").and_then(Value::as_str) == Some(sketch))
                .ok_or("its 3D profile uses a missing sketch curve")?;
            let geometry = row
                .get("geometry")
                .ok_or("its 3D profile curve has no geometry")?;
            let (geometry, flipped) = frame.geometry(geometry)?;
            boundary.push((
                entity.to_owned(),
                use_.get("reversed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    ^ flipped,
            ));
            if ids.insert(entity.to_owned()) {
                entities.push(json!({"id":entity,"construction":false,"geometry":geometry}));
            }
        }
        rings.push(boundary);
    }
    let id = ctx.id();
    let (mut feature, mapped) = synthesized(id, title, (origin, x, y), &entities)?;
    // Check the source traversal after exact curve conversion, including chains of spline pieces.
    for ring in &rings {
        let mut first = None;
        let mut previous = None;
        for (entity, reversed) in ring {
            let curve = mapped
                .curve(entity)
                .ok_or("its 3D profile curve cannot be expressed exactly")?;
            if curve.kind == "circle" && ring.len() == 1 {
                continue;
            }
            let (a, b) = curve
                .start
                .zip(curve.end)
                .and_then(|(a, b)| mapped.points.get(a).zip(mapped.points.get(b)))
                .ok_or("its 3D profile curve has no resolved ends")?;
            let (from, to) = if *reversed { (b.1, a.1) } else { (a.1, b.1) };
            if previous.is_some_and(|p| distance(from, p) > COINCIDENT) {
                return Err("its 3D profile boundary is not closed".to_owned());
            }
            first.get_or_insert(from);
            previous = Some(to);
        }
        if first
            .zip(previous)
            .is_some_and(|(a, b)| distance(a, b) > COINCIDENT)
        {
            return Err("its 3D profile boundary is not closed".to_owned());
        }
    }
    let mut constraints = Vec::new();
    for row in ctx
        .arena("spatial_sketch_constraints")
        .iter()
        .filter(|r| r.get("sketch").and_then(Value::as_str) == Some(sketch))
    {
        let Some(definition) = row.get("definition") else {
            continue;
        };
        let kind = definition.get("kind").and_then(Value::as_str);
        // Borrow a slice: repeated relations may contain arbitrarily many occurrences.
        let entities = match kind {
            Some("line_length" | "parallel_to_direction") => definition
                .get("entity")
                .map(std::slice::from_ref)
                .unwrap_or_default(),
            Some("repeated_line_length") => definition
                .get("entities")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            _ => continue,
        };
        for entity in entities {
            let Some(curve) = entity.as_str().and_then(|e| mapped.curve(e)) else {
                continue;
            };
            if curve.kind != "line" {
                continue;
            }
            let constraint = if kind == Some("parallel_to_direction") {
                let Some(direction) = v3(definition.get("direction")).and_then(unit) else {
                    continue;
                };
                let kind = if dot(direction, x).abs() >= 1.0 - 1e-9 {
                    "horizontal"
                } else if dot(direction, y).abs() >= 1.0 - 1e-9 {
                    "vertical"
                } else {
                    continue;
                };
                json!({"type": kind, "l": curve.index})
            } else {
                let Some(param) = definition
                    .get("parameter")
                    .and_then(Value::as_str)
                    .and_then(|p| ctx.params.get(p))
                else {
                    continue;
                };
                let Some((a, b)) = curve
                    .start
                    .zip(curve.end)
                    .and_then(|(a, b)| mapped.points.get(a).zip(mapped.points.get(b)))
                else {
                    continue;
                };
                json!({"type": "length", "l": curve.index, "value": distance(a.1,b.1), "param": param})
            };
            if constraints.len() == constraint_limit {
                return Err(format!(
                    "its planar 3D sketch profile exceeds the {constraint_limit}-constraint copy limit; reduce repeated relations and convert again"
                ));
            }
            constraints.push(constraint);
        }
    }
    for (index, constraint) in constraints.iter_mut().enumerate() {
        if let Some(fields) = constraint.as_object_mut() {
            fields.insert("id".to_owned(), json!(format!("k{}", index + 1)));
        }
    }
    if let Some(sketch) = feature.get_mut("sketch").and_then(Value::as_object_mut) {
        sketch.insert("constraints".to_owned(), json!(constraints));
    }
    let loops = mapped.boundaries(
        rings
            .into_iter()
            .map(|ring| ring.into_iter().map(|(entity, _)| entity).collect())
            .collect(),
    )?;
    let key = format!("spatial-profile-{id}");
    ctx.extra.push(feature);
    ctx.sketches.insert(key.clone(), mapped);
    Ok((key, json!({"type": "curves", "loops": loops})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            origin: [2.0, 3.0, 4.0],
            normal: [0.0, 1.0, 0.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 0.0, -1.0],
        }
    }

    fn square(relations: Vec<Value>) -> Value {
        let corners = [
            [0.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [5.0, 5.0, 0.0],
            [0.0, 5.0, 0.0],
        ];
        let xyz = |[x, y, z]: V3| json!({"x":x,"y":y,"z":z});
        json!({
            "spatial_sketches":[{"id":"s","profiles":[{
                "origin":xyz(corners[0]),"normal":xyz([0.0,0.0,1.0]),"u_axis":xyz([1.0,0.0,0.0]),
                "boundary":(0..4).map(|i| json!({"entity":format!("e{i}"),"reversed":false})).collect::<Vec<_>>()
            }]}],
            "spatial_sketch_entities":(0..4).map(|i| json!({"id":format!("e{i}"),"sketch":"s","geometry":{
                "kind":"line","start":xyz(corners[i]),"end":xyz(corners[(i+1)%4])
            }})).collect::<Vec<_>>(),
            "spatial_sketch_constraints":relations
        })
    }

    #[test]
    fn a_profile_names_the_curve_its_3d_sketch_left_out() {
        let why = "ellipses and elliptical arcs in a 3D sketch are not supported yet";
        let reason = frame()
            .geometry(&json!({"kind":"not_carried","why":why}))
            .unwrap_err();
        assert_eq!(
            reason,
            format!("its 3D profile uses a curve the 3D sketch does not carry: {why}")
        );
    }

    #[test]
    fn profile_copy_bounds_repeated_entities_and_the_total_across_rows() {
        let repeated = |entities: Vec<Value>| {
            json!({"sketch":"s","definition":{
                "kind":"repeated_line_length","entities":entities,"parameter":"p"
            }})
        };
        let four: Vec<_> = (0..4).map(|i| json!(format!("e{i}"))).collect();
        let reference = json!({"value":{"sketch":"s","profiles":[0]}});
        for (rows, accepted) in [
            (vec![repeated(four.clone())], true),
            (vec![repeated(vec![json!("e0"); 100_000])], false),
            (vec![repeated(four.clone()), repeated(four.clone())], false),
            (
                vec![
                    repeated(four),
                    json!({"sketch":"s","definition":{
                        "kind":"parallel_to_direction","entity":"e0","direction":{"x":1.0,"y":0.0,"z":0.0}
                    }}),
                ],
                false,
            ),
        ] {
            let source = square(rows);
            let mut ctx = Context::testing(&source);
            ctx.target_version = crate::SolidCraftVersion::V0_44_0;
            ctx.spatial.insert(
                "s".to_owned(),
                super::super::Mapped {
                    feature: 1,
                    wires: Default::default(),
                },
            );
            ctx.params.insert("p".to_owned(), "length".to_owned());
            let result = map_limited(&reference, &mut ctx, 4);
            if accepted {
                assert!(result.is_ok(), "{result:?}");
                let constraints = ctx.extra[0]["sketch"]["constraints"].as_array().unwrap();
                assert_eq!(constraints.len(), 4);
                assert_eq!(constraints[3]["id"], "k4");
                assert_eq!(constraints[3]["param"], "length");
            } else {
                assert!(result.unwrap_err().contains("4-constraint copy limit"));
                assert!(ctx.extra.is_empty());
                assert!(ctx.sketches.is_empty());
            }
        }
    }

    #[test]
    fn tilted_profiles_preserve_positions_and_refuse_out_of_plane_points() {
        assert_eq!(
            frame()
                .point(Some(&json!({"x":7.0,"y":3.0,"z":-2.0})))
                .unwrap(),
            json!({"u":5.0,"v":6.0})
        );
        assert!(frame()
            .point(Some(&json!({"x":7.0,"y":4.0,"z":-2.0})))
            .unwrap_err()
            .contains("not planar"));
    }

    #[test]
    fn sketch_arc_projection_keeps_both_senses_with_opposite_normals() {
        for normal in [-1.0, 1.0] {
            for sweep in [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2] {
                let (geometry, reversed) = frame()
                    .geometry(&json!({"kind":"arc",
                    "center":{"x":2.0,"y":3.0,"z":4.0},"normal":{"x":0.0,"y":normal,"z":0.0},
                    "reference_direction":{"x":1.0,"y":0.0,"z":0.0},"radius":5.0,
                    "start_angle":0.0,"end_angle":sweep}))
                    .unwrap();
                assert_eq!(reversed, normal < 0.0);
                let start = geometry["start_angle"].as_f64().unwrap();
                let end = geometry["end_angle"].as_f64().unwrap();
                assert!((end - start - sweep).abs() < 1e-9);
                let midpoint = (start + end) / 2.0;
                assert!((midpoint.cos() - (sweep / 2.0).cos()).abs() < 1e-9);
                assert!((midpoint.sin() - normal * (sweep / 2.0).sin()).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn opposite_arc_normals_reverse_the_boundary_use() {
        let (arc,reversed) = frame().geometry(&json!({"kind":"arc","center":{"x":2.0,"y":3.0,"z":4.0},"normal":{"x":0.0,"y":-1.0,"z":0.0},"reference_direction":{"x":1.0,"y":0.0,"z":0.0},"radius":5.0,"start_angle":0.0,"end_angle":std::f64::consts::FRAC_PI_2})).unwrap();
        assert!(reversed);
        assert_eq!(arc["center"], json!({"u":0.0,"v":0.0}));
        assert_eq!(arc["start_angle"], -std::f64::consts::FRAC_PI_2);
        assert_eq!(arc["end_angle"], 0.0);
    }

    #[test]
    fn projected_rational_splines_keep_weights_and_refuse_nonplanar_poles() {
        let mut source = json!({"kind":"nurbs","curve":{"degree":2,"knots":[0.0,0.0,0.0,1.0,1.0,1.0],"poles":{"kind":"rational","points":[{"point":{"x":2.0,"y":3.0,"z":4.0},"weight":1.0},{"point":{"x":5.0,"y":3.0,"z":0.0},"weight":0.5},{"point":{"x":8.0,"y":3.0,"z":4.0},"weight":1.0}]}}});
        let (curve, reversed) = frame().geometry(&source).unwrap();
        assert!(!reversed);
        assert_eq!(
            curve["curve"]["poles"]["points"][1],
            json!({"point":{"u":3.0,"v":4.0},"weight":0.5})
        );
        assert_eq!(curve["curve"]["knots"], source["curve"]["knots"]);
        source["curve"]["poles"]["points"][1]["point"]["y"] = json!(4.0);
        assert!(frame()
            .geometry(&source)
            .unwrap_err()
            .contains("not planar"));
    }

    /// A 3D sketch `s` of lines between `corners`, one for each pair of `edges`.
    fn wireframe(corners: &[V3], edges: &[[usize; 2]]) -> Value {
        json!({
            "spatial_sketches":[{"id":"s","profiles":[]}],
            "spatial_sketch_entities":edges.iter().enumerate().map(|(i, [a, b])| json!({
                "id":format!("e{i}"),"sketch":"s","geometry":{"kind":"line",
                    "start":xyz(corners[*a]),"end":xyz(corners[*b])}})).collect::<Vec<_>>(),
            "spatial_sketch_constraints":[]
        })
    }

    fn sectioned(source: &Value, picked: &[&str]) -> (Result<(String, Value), String>, Vec<Value>) {
        let mut ctx = Context::testing(source);
        ctx.target_version = crate::SolidCraftVersion::V0_69_0;
        let wires = source["spatial_sketch_entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["id"].as_str().unwrap().to_owned(), vec!["w".to_owned()]))
            .collect();
        ctx.spatial
            .insert("s".to_owned(), super::super::Mapped { feature: 1, wires });
        let result = section(Some(&json!({"sketch":"s","curves":picked})), &mut ctx);
        (result, ctx.extra)
    }

    const CORNERS: [V3; 6] = [
        [0.0, 0.0, 2.0],
        [6.0, 0.0, 2.0],
        [6.0, 0.0, 7.0],
        [0.0, 0.0, 7.0],
        [9.0, 0.0, 9.0],
        [6.0, 3.0, 7.0],
    ];

    #[test]
    fn a_loft_section_orders_the_curves_of_one_closed_loop() {
        // Drawn in either direction and picked out of order, in the plane y = 0.
        let source = wireframe(&CORNERS, &[[0, 1], [3, 2], [2, 1], [3, 0], [2, 4]]);
        let (result, extra) = sectioned(&source, &["e0", "e1", "e2", "e3"]);
        let (_, profiles) = result.unwrap();
        assert_eq!(profiles["type"], "curves");
        assert_eq!(profiles["loops"][0].as_array().unwrap().len(), 4);
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0]["name"], "3D sketch loft section");
        assert_eq!(extra[0]["sketch"]["curves"].as_array().unwrap().len(), 4);

        let mut circle = wireframe(&CORNERS, &[[0, 1]]);
        circle["spatial_sketch_entities"][0]["geometry"] = json!({"kind":"circle",
            "center":xyz([1.0, 2.0, 3.0]),"normal":xyz([0.0, 1.0, 0.0]),
            "reference_direction":xyz([1.0, 0.0, 0.0]),"radius":2.0});
        assert!(sectioned(&circle, &["e0"]).0.is_ok());
    }

    #[test]
    fn a_loft_section_that_is_no_closed_planar_loop_is_refused() {
        let ring = [[0, 1], [1, 2], [2, 3], [3, 0], [2, 4], [2, 5], [5, 3]];
        let mut source = wireframe(&CORNERS, &ring);
        for (picked, reason) in [
            (&["e0"][..], "not closed"),
            (&["e0", "e1", "e2"][..], "not closed"),
            (&["e0", "e1", "e2", "e3", "e4"][..], "branch"),
            (&["e0", "e1", "e5", "e6", "e3"][..], "not planar"),
            (&["e9"][..], "does not carry"),
        ] {
            let (result, extra) = sectioned(&source, picked);
            let refusal = result.unwrap_err();
            assert!(refusal.contains(reason), "{picked:?}: {refusal}");
            assert!(extra.is_empty());
        }
        source["spatial_sketch_entities"][3]["geometry"] =
            json!({"kind":"native","native_kind":"unread"});
        let refusal = sectioned(&source, &["e0", "e1", "e2", "e3"]).0.unwrap_err();
        assert!(refusal.contains("not a curve"), "{refusal}");
    }

    #[test]
    fn two_separate_loops_are_not_one_section() {
        let at = |x: f64, z: f64| [x, 0.0, z];
        let corners = [
            at(0.0, 0.0),
            at(1.0, 0.0),
            at(0.0, 1.0),
            at(5.0, 0.0),
            at(6.0, 0.0),
            at(5.0, 1.0),
        ];
        let source = wireframe(&corners, &[[0, 1], [1, 2], [2, 0], [3, 4], [4, 5], [5, 3]]);
        let refusal = sectioned(&source, &["e0", "e1", "e2", "e3", "e4", "e5"])
            .0
            .unwrap_err();
        assert!(refusal.contains("one closed loop"), "{refusal}");
    }
}
