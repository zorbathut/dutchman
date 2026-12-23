//! Extrudes and revolves whose profile is several whole sketches in one plane.
//!
//! The source has one feature. It becomes one row: the sweep of the first sketch, with the
//! sweeps of the other sketches in `additional_sweeps`. One row keeps the count of source
//! features, the suppression and the owner of the parameters.
use serde_json::{json, Value};

use super::json::{kind, payload};
use super::parameters::Binder;
use super::sketch::Sketches;
use super::Plan;

const MAX_SKETCHES: usize = 256;

/// The row of `operation` when its profile names two or more different whole sketches;
/// `None` for every other operation.
pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Option<super::ops::Projection> {
    if !matches!(kind(operation), Some("extrude" | "revolve")) {
        return None;
    }
    let picks = operation
        .pointer("/value/profile/picks/value")?
        .as_array()?;
    let mut named: Vec<&Value> = Vec::new();
    for pick in picks {
        if pick.pointer("/target/kind").and_then(Value::as_str) != Some("sketch") {
            continue;
        }
        // A sketch picked twice is swept once.
        if named
            .iter()
            .all(|known| known.get("target") != pick.get("target"))
        {
            named.push(pick);
        }
        if named.len() > MAX_SKETCHES {
            return Some(Err(
                "its profile names too many whole sketches; not supported yet".into(),
            ));
        }
    }
    if named.len() < 2 {
        return None;
    }
    let plain = picks.iter().all(|pick| {
        pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch")
            && pick.as_object().is_some_and(|fields| fields.len() == 1)
    });
    if !plain {
        return Some(Err(
            "a profile of whole sketches together with other picks is not supported yet".into(),
        ));
    }
    Some(sweeps(operation, &named, feature, plan, sketches, binder))
}

fn sweeps(
    operation: &Value,
    named: &[&Value],
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> super::ops::Projection {
    let extrude = kind(operation) == Some("extrude");
    let mut rows = Vec::new();
    let mut dependencies = Vec::new();
    let mut plane = None;
    for pick in named {
        let mut single = operation.clone();
        *single
            .pointer_mut("/value/profile/picks/value")
            .ok_or("its profile picks are missing")? = json!([pick]);
        let operands = payload(&single);
        let (id, _) = super::ops::profile(operands.get("profile"), feature, plan, sketches)?;
        let frame = sketches
            .origin(id)
            .zip(sketches.normal(id))
            .ok_or("its profile plane is not resolved")?;
        let first = *plane.get_or_insert(frame);
        if !same_plane(first, frame) {
            return Err(
                "its whole-sketch profiles are not in one plane with the same normal; not supported yet"
                    .into(),
            );
        }
        if operands
            .pointer("/output/body/kind")
            .and_then(Value::as_str)
            != Some("solid")
            || operands.get("draft").is_some_and(super::ops::stated)
        {
            return Err(
                "thin, sheet, or tapered sweeps of several sketches are not supported yet".into(),
            );
        }
        let (mut row, reads) = if extrude {
            super::ops::extrude(operands, feature, plan, sketches, binder)?
        } else {
            super::ops::revolve(operands, feature, plan, sketches, binder)?
        };
        let value = row.get_mut("value").ok_or("its sweep recipe is missing")?;
        let op = value.get("op").and_then(Value::as_str);
        // The intersection with each sweep in turn is not the intersection with all of them.
        if !matches!(op, Some("join" | "cut" | "new_body")) {
            return Err(
                "an intersection or an unread operation with several sketches is not supported yet"
                    .into(),
            );
        }
        let new_body = op == Some("new_body");
        let extent = value.get("extent").filter(|_| extrude);
        if extent.is_some_and(ends_next) {
            if op != Some("cut") {
                return Err("a join or a new body from several sketches that ends at the next face is not supported yet; only a cut is".into());
            }
        } else if extrude && !extent.is_some_and(independent) {
            return Err("sweeps of several sketches need a blind, symmetric, or through-all extent, or for a cut the next face; other ends are not supported yet".into());
        }
        // One source feature makes one body: the later sweeps join the body of the first.
        if new_body && !rows.is_empty() {
            if let Some(op) = value.get_mut("op") {
                *op = json!("join");
            }
        }
        rows.push(row);
        dependencies.extend(reads);
    }
    let mut rows = rows.into_iter();
    let mut first = rows.next().ok_or("its profile names no sketch")?;
    first
        .get_mut("value")
        .and_then(Value::as_object_mut)
        .ok_or("its sweep recipe is missing")?
        .insert("additional_sweeps".into(), Value::Array(rows.collect()));
    dependencies.sort();
    dependencies.dedup();
    Ok((first, dependencies))
}

/// Whether every side of a sweep ends at the next face. The writer proves such cuts together:
/// each must meet a wall that no other sketch of the feature cuts.
fn ends_next(extent: &Value) -> bool {
    let sides: &[&str] = match kind(extent) {
        Some("one_sided") => &["side"],
        Some("two_sided") => &["first", "second"],
        _ => return false,
    };
    sides.iter().all(|side| {
        extent
            .pointer(&format!("/{side}/termination/kind"))
            .and_then(Value::as_str)
            == Some("through_next")
    })
}

/// Whether the end of a sweep does not depend on the sweeps before it. A face end can meet the
/// material of an earlier sweep of the same feature.
fn independent(extent: &Value) -> bool {
    matches!(kind(extent), Some("one_sided" | "symmetric"))
        && matches!(
            extent
                .pointer("/side/termination/kind")
                .and_then(Value::as_str),
            Some("blind" | "through_all")
        )
}

pub(super) type Plane = ([f64; 3], [f64; 3]);

/// Whether two planes, each an origin and a normal, are one plane seen from the same side.
/// Only roundoff is allowed.
pub(super) fn same_plane((a, m): Plane, (b, n): Plane) -> bool {
    let dot = |x: [f64; 3], y: [f64; 3]| x.into_iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let (p, q) = (dot(m, m).sqrt(), dot(n, n).sqrt());
    p.is_finite()
        && q.is_finite()
        && p > 0.0
        && q > 0.0
        && dot(m, n) / p / q >= 1.0 - 1e-12
        && ((dot(b, m) - dot(a, m)) / p).abs() <= 1e-9
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::super::tests::{
        blind, extrude, feature_id, new_body, revolve, sketch_id, square_sketch, whole_sketch,
    };
    use super::*;

    /// The projection of `operation` over two squares in separate sketches of one plane.
    fn run(mut operation: Value, picks: &[Value], lift: f64) -> super::super::ops::Projection {
        let (a, mut entities) = square_sketch(1, 1);
        let (mut b, mut other) = square_sketch(2, 2);
        b["plane"]["resolved"]["origin"]["z"] = json!(lift);
        for entity in &mut other {
            for end in ["start", "end"] {
                let u = &mut entity["definition"]["value"]["value"][end]["u"];
                *u = json!(u.as_f64().unwrap() + 20.0);
            }
        }
        entities.extend(other);
        operation["value"]["profile"]["picks"]["value"] = json!(picks);
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)},
                {"kind":"feature","value":feature_id(3)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"sketch","value":sketch_id(2)}}},
                {"id":feature_id(3),"definition":{"operation":operation}}],
            "sketches":[a,b],"sketch_entities":entities});
        super::super::ops::project(
            &operation,
            &feature_id(3),
            &Plan::new(&design).unwrap(),
            &Sketches::new(&design),
            &Binder::new(&Value::Null),
        )
    }

    fn pick(n: u32) -> Value {
        whole_sketch(n)["picks"]["value"][0].clone()
    }

    fn apply(op: &str) -> Value {
        json!({"kind":"apply","op":{"kind":op},"targets":{"kind":"all"}})
    }

    #[test]
    fn whole_sketches_share_the_extent_and_the_operation() {
        for (boolean, ops) in [
            (new_body(), ["new_body", "join"]),
            (apply("join"), ["join", "join"]),
            (apply("cut"), ["cut", "cut"]),
        ] {
            for span in [
                blind(3.0),
                json!({"kind":"symmetric","amount":{"kind":"literal","value":3.0},"measure":"whole"}),
                json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"through_all"}}),
            ] {
                let operation = extrude(1, Some(span), boolean.clone());
                // The repeated pick of the first sketch adds no sweep.
                let (row, dependencies) =
                    run(operation, &[pick(1), pick(2), pick(1)], 0.0).unwrap();
                assert_eq!(dependencies, [feature_id(1), feature_id(2)]);
                let more = row["value"]["additional_sweeps"].as_array().unwrap();
                assert_eq!(more.len(), 1);
                assert_eq!(more[0]["kind"], "extrude");
                assert_eq!(more[0]["value"]["extent"], row["value"]["extent"]);
                assert_eq!(more[0]["value"]["direction"], row["value"]["direction"]);
                assert_ne!(more[0]["value"]["profile"], row["value"]["profile"]);
                assert_eq!([&row["value"]["op"], &more[0]["value"]["op"]], ops);
            }
        }
    }

    #[test]
    fn cuts_to_the_next_face_keep_every_side_of_every_sketch() {
        let next = json!({"termination":{"kind":"through_next"}});
        for (start, extent) in [
            (
                json!({"kind":"at_origin"}),
                json!({"kind":"one_sided","side":next}),
            ),
            (
                json!({"kind":"next"}),
                json!({"kind":"two_sided","first":next,"second":next}),
            ),
        ] {
            let span = json!({"kind":"between","start":start,"end":{"kind":"next"}});
            let operation = extrude(1, Some(span), apply("cut"));
            let (row, _) = run(operation, &[pick(1), pick(2)], 0.0).unwrap();
            let more = &row["value"]["additional_sweeps"][0];
            assert_eq!(row["value"]["extent"], extent);
            assert_eq!(more["value"]["extent"], extent);
            assert_eq!(more["value"]["op"], "cut");
        }
    }

    #[test]
    fn every_sweep_states_the_open_profile_side() {
        let mut operation = extrude(1, Some(blind(3.0)), apply("cut"));
        operation["value"]["native_options"]["solidedge:open-profile-side"] =
            json!({"kind":"text","value":{"kind":"literal","value":"right"}});
        let (row, _) = run(operation, &[pick(1), pick(2)], 0.0).unwrap();
        assert_eq!(row["value"]["open_side"], "right");
        let more = &row["value"]["additional_sweeps"][0];
        assert_eq!(more["value"]["open_side"], "right");
    }

    #[test]
    fn revolves_share_the_axis() {
        let turn = blind(std::f64::consts::TAU);
        let (row, _) = run(revolve(1, turn), &[pick(1), pick(2)], 0.0).unwrap();
        let more = &row["value"]["additional_sweeps"][0];
        assert_eq!(more["kind"], "revolve");
        assert_eq!(
            more["value"]["construction"]["value"]["axis"],
            row["value"]["construction"]["value"]["axis"]
        );
        assert_eq!(more["value"]["op"], "join");
    }

    #[test]
    fn one_sketch_keeps_its_ordinary_row() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let native = json!({"target":{"kind":"native"},"native":"a stored record"});
        for picks in [vec![pick(1)], vec![pick(1), pick(1)], vec![pick(1), native]] {
            let mut operation = extrude(1, Some(blind(3.0)), new_body());
            operation["value"]["profile"]["picks"]["value"] = json!(picks);
            assert!(project(
                &operation,
                &feature_id(3),
                &Plan::new(&design).unwrap(),
                &Sketches::new(&design),
                &Binder::new(&Value::Null),
            )
            .is_none());
        }
    }

    #[test]
    fn unproven_combinations_are_refused_by_name() {
        let both = [pick(1), pick(2)];
        let refused = |operation: Value, picks: &[Value], lift: f64, reason: &str| {
            let why = run(operation, picks, lift).unwrap_err();
            assert!(why.contains(reason), "{why}");
        };
        let block = || extrude(1, Some(blind(3.0)), new_body());
        refused(
            extrude(1, Some(blind(3.0)), apply("intersect")),
            &both,
            0.0,
            "intersection",
        );
        refused(block(), &both, 1.0, "not in one plane");
        let mut mixed = both.to_vec();
        mixed.push(
            json!({"target":{"kind":"sketch_entity","value":"test:design:sketch-entity#10"}}),
        );
        refused(block(), &mixed, 0.0, "other picks");
        let next = json!({"kind":"next"});
        let span =
            |start: &Value, end: &Value| Some(json!({"kind":"between","start":start,"end":end}));
        for boolean in [new_body(), apply("join")] {
            refused(
                extrude(1, span(&next, &next), boolean),
                &both,
                0.0,
                "only a cut",
            );
        }
        // One end at the next face and one of another kind have no shared proof.
        refused(
            extrude(1, span(&next, &json!({"kind":"through_all"})), apply("cut")),
            &both,
            0.0,
            "other ends",
        );
        let mut sheet = block();
        sheet["value"]["output"]["body"] = json!({"kind":"sheet"});
        refused(sheet, &both, 0.0, "sheet");
    }

    #[test]
    fn a_plane_seen_from_the_other_side_is_another_plane() {
        let up = ([0.0; 3], [0.0, 0.0, 1.0]);
        assert!(same_plane(up, ([5.0, 3.0, 0.0], [0.0, 0.0, 2.0])));
        assert!(!same_plane(up, ([0.0; 3], [0.0, 0.0, -1.0])));
        assert!(!same_plane(up, ([0.0, 0.0, 1.0], [0.0, 0.0, 1.0])));
        assert!(!same_plane(up, ([0.0; 3], [0.0; 3])));
    }
}
