//! Thin walls along picked sketch regions, and their starts.
use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::super::sketch::{Curve, Mapped, Shape};
use super::super::Context;
use super::map;

/// An outer rectangle (curves `a0` to `a3`) with an inner one (`b0` to `b3`).
fn model() -> Value {
    let ring = |prefix: &str| -> Vec<Value> {
        (0..4)
            .map(|i| json!({"entity": format!("{prefix}{i}")}))
            .collect()
    };
    json!({"sketches": [{"id": "s", "profiles": [ring("a"), ring("b")]}]})
}

fn sketched(mut ctx: Context<'_>) -> Context<'_> {
    let mut shapes = BTreeMap::new();
    for (index, name) in ["a0", "a1", "a2", "a3", "b0", "b1", "b2", "b3"]
        .into_iter()
        .enumerate()
    {
        shapes.insert(
            name.to_owned(),
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index,
                id: format!("line-{name}"),
                kind: "line",
                start: None,
                end: None,
                center: None,
            }),
        );
    }
    ctx.sketches.insert(
        "s".to_owned(),
        Mapped {
            feature: 1,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0; 3],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: Vec::new(),
            shapes,
        },
    );
    ctx
}

fn stated_ring(prefix: &str) -> Vec<Value> {
    (0..4)
        .map(|i| json!({"entity": format!("{prefix}{i}")}))
        .collect()
}

fn pick(outer: Vec<Value>, holes: Vec<Vec<Value>>) -> Value {
    json!({"target": {"kind": "sketch_region", "value": {"sketch": "s",
        "region": {"outer": outer, "holes": holes}}}})
}

fn design(picks: Vec<Value>, thickness: Value) -> Value {
    json!({"features": [{"id": "f", "definition": {"operation": {"kind": "extrude", "value": {
        "origin": {"kind": "profile_plane"},
        "direction": {"kind": "profile_normal", "reversed": {"kind": "literal", "value": false}},
        "span": {"kind": "between", "start": {"kind": "at_origin"},
            "end": {"kind": "amount", "value": {"kind": "literal", "value": 5.0}}},
        "output": {"body": {"kind": "thin", "thickness": thickness},
            "boolean": {"kind": "new_body"}},
        "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}},
        "source_settings": {}
    }}}}]})
}

fn one_side(side: &str) -> Value {
    json!({"kind": "one_side", "value": {"side": {"kind": side},
        "value": {"kind": "literal", "value": 1.0}}})
}

/// The model-history row with the regions as the projection resolves them.
fn row(profile: Value, start: Value) -> Value {
    json!({"id": "f", "name": "Wall", "definition": {"kind": "operation", "value": {
    "kind": "extrude", "value": {
        "profile": {"kind": "planar", "value": profile},
        "direction": {"kind": "profile_normal"},
        "start": start,
        "extent": {"kind": "one_sided",
            "side": {"termination": {"kind": "blind", "length": 5.0}}},
        "op": "new_body"
    }}}})
}

fn rectangle() -> Value {
    json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0]}})
}

fn ring() -> Value {
    json!({"kind": "sketch_regions", "value": {"sketch": "s", "regions": [
        {"kind": "loops", "outer": 0, "holes": [1]}]}})
}

fn on_plane() -> Value {
    json!({"kind": "profile_plane"})
}

fn curves(names: &[&str]) -> Value {
    json!(names
        .iter()
        .map(|name| format!("line-{name}"))
        .collect::<Vec<_>>())
}

#[test]
fn a_rectangle_region_maps_inside_and_outside() {
    let model = model();
    for side in ["inside", "outside"] {
        let design = design(vec![pick(stated_ring("a"), vec![])], one_side(side));
        let mut ctx = sketched(Context::testing(&model));
        ctx.design = &design;
        let thin = map(&row(rectangle(), on_plane()), &ctx).unwrap().unwrap();
        assert_eq!(thin.thin["curves"], curves(&["a0", "a1", "a2", "a3"]));
        assert_eq!(thin.thin["side"], side);
        assert!(!thin.prove_sides);
    }
}

#[test]
fn a_ring_region_walls_both_boundaries() {
    let model = model();
    let picks = vec![pick(stated_ring("a"), vec![stated_ring("b")])];
    for (thickness, prove) in [
        (one_side("inside"), true),
        (
            json!({"kind": "symmetric", "value": {"kind": "literal", "value": 1.0}}),
            false,
        ),
    ] {
        let design = design(picks.clone(), thickness);
        let mut ctx = sketched(Context::testing(&model));
        ctx.design = &design;
        let thin = map(&row(ring(), on_plane()), &ctx).unwrap().unwrap();
        assert_eq!(
            thin.thin["curves"],
            curves(&["a0", "a1", "a2", "a3", "b0", "b1", "b2", "b3"])
        );
        // One side around a hole is not settled by the source.
        assert_eq!(thin.prove_sides, prove);
    }
}

#[test]
fn the_picked_regions_must_be_the_resolved_ones() {
    let model = model();
    let loops = json!({"kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0, 1]}});
    let ring_pick = design(
        vec![pick(stated_ring("a"), vec![stated_ring("b")])],
        one_side("inside"),
    );
    let mut ctx = sketched(Context::testing(&model));
    ctx.design = &ring_pick;
    // One picked ring resolved as two regions.
    let why = map(&row(loops.clone(), on_plane()), &ctx).err().unwrap();
    assert!(why.contains("don't match"), "{why}");

    // Two picked regions of which one is resolved.
    let two = design(
        vec![
            pick(stated_ring("a"), vec![]),
            pick(stated_ring("b"), vec![]),
        ],
        one_side("inside"),
    );
    ctx.design = &two;
    let why = map(&row(rectangle(), on_plane()), &ctx).err().unwrap();
    assert!(why.contains("don't match"), "{why}");
    assert!(map(&row(loops, on_plane()), &ctx).is_ok());

    // A hole the source states needs the proof, even resolved as a plain region.
    ctx.design = &ring_pick;
    let thin = map(&row(rectangle(), on_plane()), &ctx).unwrap().unwrap();
    assert!(thin.prove_sides);
}

#[test]
fn an_offset_start_is_the_projected_one() {
    let model = model();
    let mut design = design(vec![pick(stated_ring("a"), vec![])], one_side("inside"));
    design["features"][0]["definition"]["operation"]["value"]["origin"] =
        json!({"kind": "offset", "value": {"kind": "literal", "value": 2.0}});
    let start = json!({"kind": "offset_profile_plane", "offset": 2.0});
    let feature = row(rectangle(), start.clone());
    let mut ctx = sketched(Context::testing(&model));
    ctx.design = &design;
    let thin = map(&feature, &ctx).unwrap().unwrap();
    assert_eq!(thin.definition["start"], start);
    let out =
        super::super::extrude::map(&feature, super::super::operation(&feature), &mut ctx, &[])
            .unwrap();
    assert_eq!(out["extent"]["start_offset"], "2 mm", "{out}");

    // Without a projected start, the origin is refused by name.
    let why = map(&row(rectangle(), json!({"kind": "unresolved"})), &ctx)
        .err()
        .unwrap();
    assert!(why.contains("start/origin"), "{why}");
}

#[test]
fn an_unstated_side_is_refused() {
    let model = model();
    let design = design(
        vec![pick(stated_ring("a"), vec![])],
        json!({"kind": "one_side", "value": {"value": {"kind": "literal", "value": 1.0}}}),
    );
    let mut ctx = sketched(Context::testing(&model));
    ctx.design = &design;
    let why = map(&row(rectangle(), on_plane()), &ctx).err().unwrap();
    assert!(why.contains("side is not resolved"), "{why}");
}

#[test]
fn regions_that_share_an_edge_and_partial_curves_are_refused() {
    let model = model();
    let mut neighbor = stated_ring("b");
    neighbor.push(json!({"entity": "a0"}));
    let shared = design(
        vec![pick(stated_ring("a"), vec![]), pick(neighbor, vec![])],
        one_side("inside"),
    );
    let single = design(vec![pick(stated_ring("a"), vec![])], one_side("inside"));
    let mut ctx = sketched(Context::testing(&model));
    ctx.design = &shared;
    let why = map(&row(rectangle(), on_plane()), &ctx).err().unwrap();
    assert!(why.contains("share an edge"), "{why}");

    ctx.design = &single;
    let trimmed = json!({"kind": "sketch_regions", "value": {"sketch": "s", "regions": [
        {"kind": "trimmed", "hole_boundaries": [], "outer_boundary": [
            {"entity": "a0", "reversed": false, "parameter_range": [0.0, 0.5]}]}]}});
    let why = map(&row(trimmed, on_plane()), &ctx).err().unwrap();
    assert!(why.contains("part of a sketch curve"), "{why}");
}
