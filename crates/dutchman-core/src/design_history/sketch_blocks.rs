//! Expand design block entities without interpreting native bytes.
use super::*;

const LIMIT: usize = 100_000;
/// How far two statements of one position or number may differ, relative to their size.
const SAME: f64 = 1e-6;

pub(super) fn is_instance(entity: &Value) -> bool {
    entity
        .pointer("/definition/value/form/kind")
        .and_then(Value::as_str)
        == Some("block_instance")
}

fn number(design: &Value, dimension: Option<&Value>, label: &str) -> Result<f64, String> {
    let dimension = dimension.ok_or_else(|| {
        format!("the block's {label} is not stated; expansion is not supported yet")
    })?;
    let value = match kind(dimension) {
        Some("literal") => payload(dimension).as_f64(),
        Some("parameter" | "negated") => rows(design, "parameters")
            .find(|p| p.get("id") == Some(payload(dimension)))
            .and_then(|p| p.pointer("/value/value"))
            .and_then(Value::as_f64)
            .map(|v| {
                if kind(dimension) == Some("negated") {
                    -v
                } else {
                    v
                }
            }),
        _ => None,
    };
    value.filter(|v| v.is_finite()).ok_or_else(|| {
        format!("the block's {label} has no resolved number; expansion is not supported yet")
    })
}

pub(super) fn expand(
    sketches: &Sketches<'_>,
    design: &Value,
    instance: &Value,
    host: &str,
    depth: usize,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    if depth >= 32 {
        return Err("block nesting exceeds 32 levels; expansion is not supported yet".into());
    }
    let id = text(instance, "id").ok_or("the block instance has no id")?;
    let form = instance
        .pointer("/definition/value/form/value")
        .ok_or("the block instance has no definition")?;
    let block = text(form, "block").ok_or("the block instance has no block definition")?;
    let record = sketches
        .sketches
        .get(block)
        .ok_or("the block definition is missing; expansion is not supported yet")?;
    if record.pointer("/plane/kind").and_then(Value::as_str) != Some("block") {
        return Err(
            "the block definition is not a block sketch; expansion is not supported yet".into(),
        );
    }
    let source = text(instance, "sketch").ok_or("the block instance has no host sketch")?;
    let mut insertions = sketches
        .entities
        .get(source)
        .into_iter()
        .flatten()
        .filter(|e| {
            rows(e, "roles").any(|r| {
                text(r, "of") == Some(id) && r.get("role").and_then(kind) == Some("insertion")
            })
        });
    let insertion = match insertions.next() {
        Some(point) => {
            let row = entity_row(point, source)?
                .ok_or("the block insertion point has no solved position")?;
            let origin = row
                .pointer("/geometry/position")
                .ok_or("the block insertion is not a solved point")?;
            Some((scalar(origin, "u")?, scalar(origin, "v")?))
        }
        None => None,
    };
    if insertions.next().is_some() {
        return Err(
            "the block has more than one insertion point; expansion is not supported yet".into(),
        );
    }
    let mut entities = Vec::new();
    let mut constraints = super::constraints_base(design, &[json!({"id":block})]);
    for relation in rows(design, "sketch_constraints").filter(|r| text(r, "sketch") == Some(block))
    {
        if !constraints
            .iter()
            .any(|c| c.get("id") == relation.get("id"))
        {
            return Err("an internal block constraint has no complete projection; expansion is not supported yet".into());
        }
    }
    let nested_ids: Vec<&str> = sketches
        .entities
        .get(block)
        .into_iter()
        .flatten()
        .filter(|e| is_instance(e))
        .filter_map(|e| text(e, "id"))
        .collect();
    for entity in sketches.entities.get(block).into_iter().flatten() {
        // The nested placement writes the members this definition shows of it.
        if entity
            .pointer("/definition/value/form/value/instance")
            .and_then(Value::as_str)
            .is_some_and(|nested| !is_instance(entity) && nested_ids.contains(&nested))
        {
            continue;
        }
        if is_instance(entity) {
            let (nested, relations) = expand(sketches, design, entity, block, depth + 1)?;
            entities.extend(nested);
            constraints.extend(relations);
        } else if super::letters::is_text(entity) {
            // Only curves are moved: a copied text would stay where the definition has it.
            return Err(
                "the block definition holds a sketch text; expansion is not supported yet".into(),
            );
        } else {
            entities.push(
                entity_row(entity, block)?.ok_or(
                    "a block member has no solved geometry; expansion is not supported yet",
                )?,
            );
        }
        if entities.len() > LIMIT || constraints.len() > LIMIT {
            return Err("block expansion exceeds 100000 records".into());
        }
    }
    loci::bindings(
        sketches.entities.get(block).map_or(&[][..], Vec::as_slice),
        &mut entities,
    );
    if entities.is_empty() {
        return Err(
            "the block definition has no solved entities; expansion is not supported yet".into(),
        );
    }
    let shown: Vec<(&str, &Value)> = sketches
        .entities
        .get(source)
        .into_iter()
        .flatten()
        .filter(|e| {
            e.pointer("/definition/value/form/kind")
                .and_then(Value::as_str)
                == Some("instanced")
                && e.pointer("/definition/value/form/value/instance")
                    .and_then(Value::as_str)
                    == Some(id)
        })
        .filter_map(|e| Some((e.pointer("/definition/value/form/value/of")?.as_str()?, *e)))
        .collect();
    let mut placed: BTreeMap<&str, &Value> = BTreeMap::new();
    for (of, entity) in shown {
        if placed.insert(of, entity).is_some() {
            return Err(
                "the sketch shows one entity of the block twice; expansion is not supported yet"
                    .into(),
            );
        }
    }
    let mut names = BTreeMap::new();
    for entity in &entities {
        let old = text(entity, "id").ok_or("a block member has no id")?;
        let new = placed
            .get(old)
            .and_then(|e| text(e, "id"))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{id}/{}:{old}", old.len()));
        names.insert(old.to_owned(), new);
    }
    if placed.keys().any(|of| !names.contains_key(*of)) {
        return Err(
            "the sketch shows an entity its block definition does not have; expansion is not supported yet"
                .into(),
        );
    }
    // With every member shown by the sketch, the curves are the source's own solved ones and no
    // placement moves them. A constraint would still rest on the placement, so there is none.
    let shown_only = constraints.is_empty()
        && insertion.is_some()
        && number(design, form.get("angle"), "rotation").is_ok()
        && number(design, form.get("scale"), "uniform scale").is_ok_and(|scale| scale != 0.0)
        && names.keys().all(|old| placed.contains_key(old.as_str()));
    let (angle, scale, tx, ty) = match placement(design, form, insertion) {
        Ok(found) => found,
        Err(_) if shown_only => (0.0, 1.0, 0.0, 0.0),
        Err(why) => return Err(why),
    };
    let moved =
        angle.sin().abs() > 1e-12 || angle.cos() < 0.0 || scale != 1.0 || tx != 0.0 || ty != 0.0;
    // The sketch's origin and axes, and model geometry, stay where they are when a block moves.
    if moved
        && rows(design, "sketch_constraints")
            .filter(|r| text(r, "sketch") == Some(block))
            .filter_map(|r| r.get("relation"))
            .any(|relation| {
                // An angle to an axis is measured from its direction, which a half turn reverses.
                let reversed =
                    kind(relation) == Some("angle") && angle.cos() < 0.0 && leaves_block(relation);
                reversed || moves_off(relation, angle, tx, ty)
            })
    {
        return Err(
            "a constraint inside the block holds it to something outside it (the sketch's axes or origin, or model geometry) that the placement moves it off; expansion is not supported yet"
                .into(),
        );
    }
    // Axis relations remain exact at quarter turns. Other rotations need an
    // explicit reference direction, which this projection does not yet emit.
    for constraint in &mut constraints {
        if let Some(definition) = constraint
            .get_mut("definition")
            .and_then(Value::as_object_mut)
        {
            let relation = definition
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if matches!(
                relation.as_str(),
                "horizontal" | "vertical" | "horizontal_distance" | "vertical_distance"
            ) {
                let (sin, cos) = angle.sin_cos();
                if sin.abs() < 1e-12
                    && (cos > 0.0 || matches!(relation.as_str(), "horizontal" | "vertical"))
                {
                    // Preserve the source sketch axis.
                } else if cos.abs() < 1e-12
                    && matches!(relation.as_str(), "horizontal" | "vertical")
                {
                    definition.insert(
                        "kind".into(),
                        json!(if relation == "horizontal" {
                            "vertical"
                        } else {
                            "horizontal"
                        }),
                    );
                } else {
                    return Err("the block's rotated axis constraint is not supported yet".into());
                }
            }
        }
    }
    // Only relations independent of sketch axes and scale can be copied unchanged.
    // Refuse rather than silently dropping a dimension or rotating an axis constraint.
    for constraint in &constraints {
        let definition = constraint.get("definition").unwrap_or(&Value::Null);
        if !matches!(
            kind(definition),
            Some(
                "horizontal"
                    | "vertical"
                    | "coincident_loci"
                    | "parallel"
                    | "perpendicular"
                    | "concentric"
                    | "collinear"
                    | "tangent"
                    | "tangent_loci"
                    | "curvature"
                    | "equal"
                    | "angle"
                    | "fixed"
                    | "disabled"
            )
        ) {
            if scale == 1.0
                && matches!(
                    kind(definition),
                    Some(
                        "distance"
                            | "distance_loci"
                            | "horizontal_distance"
                            | "vertical_distance"
                            | "radius"
                            | "diameter"
                            | "angle"
                    )
                )
            {
                continue;
            }
            return Err(format!(
                "the block's {} constraint under placement is not supported yet",
                kind(definition).unwrap_or("unresolved")
            ));
        }
    }
    for entity in &mut entities {
        let cached = text(entity, "id").and_then(|old| placed.get(old)).copied();
        let geometry = entity
            .get_mut("geometry")
            .ok_or("a block member has no geometry")?;
        if let Some(cached) = cached {
            let row =
                entity_row(cached, source)?.ok_or("an instanced member has no solved geometry")?;
            let stated = row
                .get("geometry")
                .ok_or("an instanced member has no geometry")?;
            // A curve that can't be moved here is taken as the sketch states it.
            let mut drawn = geometry.clone();
            if !shown_only
                && transform(&mut drawn, angle, scale, tx, ty).is_ok()
                && !same_curve("", stated, &drawn)
            {
                return Err(
                    "a curve the sketch shows is not where the block's placement puts it; expansion is not supported yet"
                        .into(),
                );
            }
            *geometry = stated.clone();
        } else {
            transform(geometry, angle, scale, tx, ty)?;
        }
        rebind(entity, &names);
        if let Some(object) = entity.as_object_mut() {
            object.insert("sketch".into(), json!(host));
            if instance.get("construction").and_then(Value::as_bool) == Some(true) {
                object.insert("construction".into(), json!(true));
            }
        }
    }
    for constraint in &mut constraints {
        let cid = text(constraint, "id")
            .ok_or("a block constraint has no id")?
            .to_owned();
        rebind(constraint, &names);
        if let Some(object) = constraint.as_object_mut() {
            object.insert("id".into(), json!(format!("{id}/{}:{cid}", cid.len())));
            object.insert("sketch".into(), json!(host));
        }
    }
    Ok((entities, constraints))
}

/// Rotation, scale and insertion point of a placement: from the whole placement when the source
/// states it, else from the three parts. Statements that disagree are refused.
fn placement(
    design: &Value,
    form: &Value,
    insertion: Option<(f64, f64)>,
) -> Result<(f64, f64, f64, f64), String> {
    let stated = |field: &str, label: &str| {
        form.get(field)
            .filter(|value| !value.is_null())
            .map(|value| number(design, Some(value), label))
            .transpose()
    };
    let angle = stated("angle", "rotation")?;
    let scale = stated("scale", "uniform scale")?;
    let Some(whole) = form.get("placement").filter(|value| !value.is_null()) else {
        let mut angle = number(design, form.get("angle"), "rotation")?;
        let mut scale = number(design, form.get("scale"), "uniform scale")?;
        if scale == 0.0 {
            return Err("a collapsed block is not supported yet".into());
        }
        if scale < 0.0 {
            scale = -scale;
            angle += std::f64::consts::PI;
        }
        let (tx, ty) = insertion
            .ok_or("the block insertion point is not stated; expansion is not supported yet")?;
        return Ok((angle, scale, tx, ty));
    };
    let [[xx, xy, u], [yx, yy, v]] = serde_json::from_value::<[[f64; 3]; 2]>(whole.clone())
        .map_err(|_| "the block's placement is not readable; expansion is not supported yet")?;
    let size = xx.hypot(yx);
    if !size.is_finite() || size <= 1e-12 {
        return Err("a collapsed block is not supported yet".into());
    }
    if (xx - yy).abs() > SAME * size || (xy + yx).abs() > SAME * size {
        return Err("a mirrored or unevenly scaled block is not supported yet".into());
    }
    let agrees = angle.is_none_or(|angle| {
        let turn = scale.unwrap_or(size);
        (turn * angle.cos() - xx).abs() <= SAME * size
            && (turn * angle.sin() - yx).abs() <= SAME * size
    }) && scale.is_none_or(|scale| (scale.abs() - size).abs() <= SAME * size)
        && insertion.is_none_or(|(a, b)| near(a, u) && near(b, v));
    if !agrees {
        return Err(
            "the block's placement disagrees with its rotation, scale, or insertion point; expansion is not supported yet"
                .into(),
        );
    }
    let size = if (size - 1.0).abs() <= 1e-12 {
        1.0
    } else {
        size
    };
    Ok((yx.atan2(xx), size, u, v))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME * (1.0 + a.abs().max(b.abs()))
}

/// Whether two statements of a curve agree. Angles may differ by whole turns.
fn same_curve(field: &str, stated: &Value, drawn: &Value) -> bool {
    match (stated, drawn) {
        (Value::Number(_), Value::Number(_)) => match (stated.as_f64(), drawn.as_f64()) {
            (Some(a), Some(b)) if field.ends_with("_angle") => {
                let turn = std::f64::consts::TAU;
                let off = (a - b).rem_euclid(turn);
                off.min(turn - off) <= SAME
            }
            (Some(a), Some(b)) => near(a, b),
            _ => false,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_curve("", a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_curve(key, a, b)))
        }
        _ => stated == drawn,
    }
}

/// Whether the placement moves the block off something a relation holds it to outside it. A
/// relation to the sketch's origin still holds when the origin stays put, and one to an axis
/// when the placement maps that axis onto itself. Model geometry can't be checked.
fn moves_off(value: &Value, angle: f64, tx: f64, ty: f64) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|v| moves_off(v, angle, tx, ty)),
        Value::Object(fields) => match kind(value) {
            Some("model") => true,
            Some("frame") => {
                let straight = angle.sin().abs() <= 1e-12;
                !match payload(value).as_str() {
                    Some("origin") => tx == 0.0 && ty == 0.0,
                    Some("x_axis") => straight && ty == 0.0,
                    Some("y_axis") => straight && tx == 0.0,
                    _ => false,
                }
            }
            _ => fields.values().any(|v| moves_off(v, angle, tx, ty)),
        },
        _ => false,
    }
}

/// Whether a relation has an operand that doesn't move with the block: an axis or the origin of
/// the sketch, or model geometry.
fn leaves_block(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(leaves_block),
        Value::Object(fields) => {
            matches!(kind(value), Some("frame" | "model")) || fields.values().any(leaves_block)
        }
        _ => false,
    }
}

fn rebind(value: &mut Value, names: &BTreeMap<String, String>) {
    match value {
        Value::String(s) => {
            if let Some(new) = names.get(s) {
                *s = new.clone();
            }
        }
        Value::Array(a) => {
            for v in a {
                rebind(v, names);
            }
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                rebind(v, names);
            }
        }
        _ => {}
    }
}

fn transform(geometry: &mut Value, angle: f64, scale: f64, tx: f64, ty: f64) -> Result<(), String> {
    let shape = kind(geometry).unwrap_or("").to_owned();
    if shape == "nurbs" {
        let rational = geometry
            .pointer("/curve/poles/kind")
            .and_then(Value::as_str)
            == Some("rational");
        let points = geometry
            .pointer_mut("/curve/poles/points")
            .and_then(Value::as_array_mut)
            .ok_or("the block spline has no poles")?;
        if points.len() > LIMIT {
            return Err("block spline exceeds 100000 poles".into());
        }
        for pole in points {
            let position = if rational {
                pole.get_mut("point")
                    .ok_or("a rational block pole has no position")?
            } else {
                pole
            };
            let mut point = json!({"kind":"point","position":position.clone()});
            transform(&mut point, angle, scale, tx, ty)?;
            *position = point
                .get("position")
                .ok_or("a transformed block pole has no position")?
                .clone();
        }
        return Ok(());
    }
    let points: &[&str] = match shape.as_str() {
        "point" => &["position"],
        "line" => &["start", "end"],
        "circle" | "arc" | "ellipse" | "hyperbola" => &["center"],
        "parabola" => &["vertex"],
        "reference_line" => &["origin"],
        _ => {
            return Err(format!(
                "the block's {shape} curve under placement is not supported yet"
            ))
        }
    };
    let object = geometry
        .as_object_mut()
        .ok_or("a block curve has no fields")?;
    let (sin, cos) = angle.sin_cos();
    for key in points {
        let p = object.get(*key).ok_or("a block curve has no point")?;
        let (u, v) = (scalar(p, "u")?, scalar(p, "v")?);
        let (u, v) = (
            scale * (cos * u - sin * v) + tx,
            scale * (sin * u + cos * v) + ty,
        );
        if !u.is_finite() || !v.is_finite() {
            return Err("block placement exceeds finite coordinates".into());
        }
        object.insert((*key).into(), json!({"u":u,"v":v}));
    }
    for key in ["radius", "major_radius", "minor_radius", "focal_length"] {
        if let Some(v) = object.get(key).and_then(Value::as_f64) {
            let value = v * scale;
            if !value.is_finite() {
                return Err("block placement exceeds finite curve size".into());
            }
            object.insert(key.into(), json!(value));
        }
    }
    // A parabola's bounds are distances from its axis, so they grow with the block. Those of
    // ellipses and hyperbolas are angles about their own axes.
    if shape == "parabola" {
        if let Some(bounds) = object.get_mut("bounds").and_then(Value::as_array_mut) {
            for bound in bounds {
                let value = bound
                    .as_f64()
                    .map(|v| v * scale)
                    .filter(|v| v.is_finite())
                    .ok_or("a block parabola has no readable range")?;
                *bound = json!(value);
            }
        }
    }
    for key in ["start_angle", "end_angle", "major_angle", "axis_angle"] {
        if let Some(v) = object.get(key).and_then(Value::as_f64) {
            let value = v + angle;
            if !value.is_finite() {
                return Err("block placement exceeds finite angles".into());
            }
            object.insert(key.into(), json!(value));
        }
    }
    if let Some(p) = object.get("direction") {
        let (u, v) = (scalar(p, "u")?, scalar(p, "v")?);
        object.insert("direction".into(), json!({"u":cos*u-sin*v,"v":sin*u+cos*v}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design() -> Value {
        json!({"sketches":[{"id":"host"},{"id":"block","plane":{"kind":"block"}}],
            "sketch_entities":[
                {"id":"instance","sketch":"host","construction":false,"definition":{"kind":"defined","value":{
                    "form":{"kind":"block_instance","value":{"block":"block","angle":{"kind":"literal","value":std::f64::consts::FRAC_PI_2},"scale":{"kind":"literal","value":2.0}}}}}},
                {"id":"insertion","sketch":"host","construction":true,"roles":[{"of":"instance","role":{"kind":"insertion"}}],
                    "definition":{"kind":"free","value":{"kind":"point","value":{"u":10.0,"v":20.0}}}},
                {"id":"a","sketch":"block","construction":false,"definition":{"kind":"free","value":{"kind":"circle","value":{"center":{"u":1.0,"v":0.0},"radius":3.0}}}},
                {"id":"b","sketch":"block","construction":true,"definition":{"kind":"free","value":{"kind":"circle","value":{"center":{"u":1.0,"v":0.0},"radius":1.0}}}}
            ],"sketch_constraints":[{"id":"relation","sketch":"block","relation":{"kind":"concentric","value":{
                "a":{"kind":"entity","value":"a"},"b":{"kind":"entity","value":"b"}}}}]})
    }

    #[test]
    fn rotated_scaled_block_keeps_geometry_and_internal_constraint() {
        let design = design();
        let sketches = Sketches::new(&design);
        let (sketch, entities, _) = sketches.build("host").unwrap();
        assert_eq!(entities.len(), 3);
        assert_eq!(
            entities[0]["geometry"]["center"],
            json!({"u":10.0,"v":22.0})
        );
        assert_eq!(entities[0]["geometry"]["radius"], 6.0);
        assert_eq!(entities[1]["construction"], true);
        assert!(sketch["block_expansion_note"]
            .as_str()
            .unwrap()
            .contains("expanded"));
        let constraints = super::super::constraints(&design, &[sketch]);
        assert_eq!(constraints.len(), 1);
        assert_eq!(constraints[0]["definition"]["first"], entities[0]["id"]);
        assert_eq!(constraints[0]["definition"]["second"], entities[1]["id"]);
    }

    #[test]
    fn a_block_that_holds_a_text_is_refused_instead_of_leaving_the_text_unmoved() {
        let mut design = design();
        design["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"words","sketch":"block","construction":false,
                "definition":{"kind":"defined","value":{"form":{"kind":"text","value":{}}}}}));
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("holds a sketch text"));
    }

    #[test]
    fn missing_definition_and_unread_placement_name_the_gap() {
        let mut design = design();
        design["sketch_entities"][0]["definition"]["value"]["form"]["value"]["block"] =
            json!("missing");
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("definition is missing"));
        design["sketch_entities"][0]["definition"]["value"]["form"]["value"]["block"] =
            json!("block");
        design["sketch_entities"][0]["definition"]["value"]["form"]["value"]
            .as_object_mut()
            .unwrap()
            .remove("angle");
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("rotation is not stated"));
    }

    #[test]
    fn placed_members_keep_their_existing_ids_without_duplicate_geometry() {
        let mut design = design();
        design["sketch_entities"].as_array_mut().unwrap().push(json!({"id":"placed-a","sketch":"host","construction":false,
            "definition":{"kind":"defined","value":{"form":{"kind":"instanced","value":{"instance":"instance","of":"a"}},
            "solved":{"kind":"circle","value":{"center":{"u":10.0,"v":22.0},"radius":6.0}}}}}));
        let (_, entities, _) = Sketches::new(&design).build("host").unwrap();
        assert_eq!(entities.len(), 3);
        assert_eq!(entities[0]["id"], "placed-a");
        let constraints = super::super::constraints(&design, &[json!({"id":"host"})]);
        assert_eq!(constraints[0]["definition"]["first"], "placed-a");
    }

    #[test]
    fn a_stated_whole_placement_is_used_and_must_agree() {
        let mut stated = design();
        let form = &mut stated["sketch_entities"][0]["definition"]["value"]["form"]["value"];
        form.as_object_mut().unwrap().remove("angle");
        form.as_object_mut().unwrap().remove("scale");
        form["placement"] = json!([[0.0, -2.0, 10.0], [2.0, 0.0, 20.0]]);
        let (_, entities, _) = Sketches::new(&stated).build("host").unwrap();
        assert_eq!(entities[0]["geometry"]["radius"], 6.0);
        for (placement, why) in [
            (json!([[0.0, 2.0, 10.0], [2.0, 0.0, 20.0]]), "mirrored"),
            (json!([[0.0, -2.0, 11.0], [2.0, 0.0, 20.0]]), "disagrees"),
            (json!([[2.0, 0.0, 10.0], [0.0, 2.0, 20.0]]), "disagrees"),
        ] {
            let mut design = design();
            design["sketch_entities"][0]["definition"]["value"]["form"]["value"]["placement"] =
                placement;
            assert!(Sketches::new(&design)
                .build("host")
                .unwrap_err()
                .contains(why));
        }
    }

    #[test]
    fn a_shown_curve_must_be_where_the_placement_puts_it() {
        for (of, u, why) in [
            ("a", 11.0, "is not where"),
            ("missing", 10.0, "does not have"),
        ] {
            let mut design = design();
            design["sketch_entities"].as_array_mut().unwrap().push(json!({"id":"shown","sketch":"host","construction":false,
                "definition":{"kind":"defined","value":{"form":{"kind":"instanced","value":{"instance":"instance","of":of}},
                "solved":{"kind":"circle","value":{"center":{"u":u,"v":22.0},"radius":6.0}}}}}));
            assert!(Sketches::new(&design)
                .build("host")
                .unwrap_err()
                .contains(why));
        }
    }

    #[test]
    fn a_moved_block_held_to_the_sketch_axes_is_refused() {
        let mut design = design();
        design["sketch_constraints"][0]["relation"]["value"]["b"] =
            json!({"kind":"frame","value":"origin"});
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("outside it"));
    }

    #[test]
    fn a_block_held_to_an_axis_or_origin_it_stays_on_converts() {
        for (operand, angle, u, v, holds) in [
            ("origin", std::f64::consts::FRAC_PI_2, 0.0, 0.0, true),
            ("origin", 0.0, 10.0, 0.0, false),
            ("x_axis", 0.0, 10.0, 0.0, true),
            ("x_axis", 0.0, 0.0, 20.0, false),
            ("x_axis", std::f64::consts::FRAC_PI_2, 0.0, 0.0, false),
            ("y_axis", std::f64::consts::PI, 0.0, 20.0, true),
            ("y_axis", 0.0, 10.0, 0.0, false),
        ] {
            let mut design = design();
            design["sketch_entities"][0]["definition"]["value"]["form"]["value"]["angle"]
                ["value"] = json!(angle);
            design["sketch_entities"][1]["definition"]["value"]["value"] = json!({"u":u,"v":v});
            design["sketch_constraints"][0]["relation"]["value"]["b"] =
                json!({"kind":"frame","value":operand});
            let built = Sketches::new(&design).build("host");
            match built {
                Ok(_) => assert!(holds, "{operand} {angle} {u} {v}"),
                Err(why) => assert!(!holds && why.contains("moves it off"), "{operand}: {why}"),
            }
        }
    }

    #[test]
    fn a_block_shown_whole_without_constraints_keeps_its_shown_curves() {
        // Mirrored: no placement read here could draw it.
        let mut design = design();
        design["sketch_entities"][0]["definition"]["value"]["form"]["value"]["placement"] =
            json!([[0.0, 2.0, 10.0], [2.0, 0.0, 20.0]]);
        for (of, radius) in [("a", 6.0), ("b", 2.0)] {
            design["sketch_entities"].as_array_mut().unwrap().push(json!({"id":format!("shown-{of}"),"sketch":"host","construction":false,
                "definition":{"kind":"defined","value":{"form":{"kind":"instanced","value":{"instance":"instance","of":of}},
                "solved":{"kind":"circle","value":{"center":{"u":10.0,"v":18.0},"radius":radius}}}}}));
        }
        // A constraint still rests on the placement, which is not one that can be read.
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("mirrored"));
        design["sketch_constraints"] = json!([]);
        let (_, entities, _) = Sketches::new(&design).build("host").unwrap();
        // Both members and the insertion point.
        assert_eq!(entities.len(), 3);
        assert_eq!(
            entities[0]["geometry"]["center"],
            json!({"u":10.0,"v":18.0})
        );
        // One member left to the placement is a guess.
        design["sketch_entities"].as_array_mut().unwrap().pop();
        assert!(Sketches::new(&design)
            .build("host")
            .unwrap_err()
            .contains("mirrored"));
    }

    #[test]
    fn parabola_bounds_grow_with_the_block() {
        let mut curve = json!({"kind":"parabola","vertex":{"u":0.0,"v":0.0},"axis_angle":0.0,
            "focal_length":1.0,"bounds":[-2.0,3.0]});
        transform(&mut curve, 0.0, 2.0, 0.0, 0.0).unwrap();
        assert_eq!(curve["focal_length"], 2.0);
        assert_eq!(curve["bounds"], json!([-4.0, 6.0]));
    }

    #[test]
    fn a_block_definition_is_a_row_that_draws_nothing() {
        use super::super::super::tests::{design_only, feature, sketch_id, square_sketch};
        let (mut block, square) = square_sketch(1, 1);
        block["plane"] = json!({"kind": "block"});
        let ir = design_only(
            vec![feature(
                1,
                "Block1",
                json!({"kind": "sketch", "value": sketch_id(1)}),
            )],
            vec![(block, square)],
            None,
        );
        let (rows, _) =
            super::super::super::project(&ir, &mut crate::report::Report::default()).unwrap();
        assert_eq!(
            rows["features"][0]["definition"]["value"]["kind"],
            "sketch_block_definition"
        );
    }

    #[test]
    fn arc_placement_preserves_angular_travel() {
        let mut arc = json!({"kind":"arc","center":{"u":1.0,"v":2.0},"radius":4.0,"start_angle":0.2,"end_angle":-0.3});
        transform(&mut arc, 0.5, 2.0, 3.0, 4.0).unwrap();
        assert_eq!(arc["radius"], 8.0);
        assert!(
            (arc["end_angle"].as_f64().unwrap() - arc["start_angle"].as_f64().unwrap() + 0.5).abs()
                < 1e-12
        );
    }

    #[test]
    fn schema_retains_block_placement_fields() {
        use cadmpeg_ir::design::ops::sketch::BlockInstance;
        let value = json!({"block":"test:design:sketch#1","angle":{"kind":"literal","value":0.4},"scale":{"kind":"literal","value":2.0}});
        let typed: BlockInstance = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), value);
    }
}

#[cfg(test)]
mod nesting_tests {
    use super::*;

    #[test]
    fn nesting_limit_refuses_without_recursing_further() {
        let design = json!({});
        let sketches = Sketches::new(&design);
        assert!(expand(&sketches, &design, &json!({}), "host", 32)
            .unwrap_err()
            .contains("32 levels"));
    }

    #[test]
    fn spline_weights_and_knots_survive_uniform_placement() {
        let mut curve = json!({"kind":"nurbs","curve":{"knots":[0.0,1.0],"poles":{"kind":"rational","points":[
            {"point":{"u":1.0,"v":2.0},"weight":0.5}]}}});
        transform(&mut curve, 0.0, 2.0, 10.0, 20.0).unwrap();
        assert_eq!(
            curve["curve"]["poles"]["points"][0]["point"],
            json!({"u":12.0,"v":24.0})
        );
        assert_eq!(curve["curve"]["poles"]["points"][0]["weight"], 0.5);
        assert_eq!(curve["curve"]["knots"], json!([0.0, 1.0]));
    }
}
