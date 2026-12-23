use super::*;

/// The termination of the plane `z = height + slope * x`.
fn plane(height: f64, slope: f64) -> Value {
    let length = slope.hypot(1.0);
    json!({"termination": {"kind": "to_plane", "plane": {
        "origin": {"x": 0.0, "y": 0.0, "z": height},
        "normal": {"x": -slope / length, "y": 0.0, "z": 1.0 / length},
        "u_axis": {"x": 1.0 / length, "y": 0.0, "z": slope / length}}}})
}

/// The origin of the plane of `side`, as SolidCraft takes a point.
fn origin(side: &Value) -> Value {
    json!(v3(side.pointer("/termination/plane/origin")))
}

fn base(forward: bool) -> Base {
    Base {
        normal: [0.0, 0.0, 1.0],
        forward,
        unfit: None,
    }
}

fn square() -> Option<Vec<V3>> {
    Some(vec![
        [2.0, 2.0, 0.0],
        [6.0, 2.0, 0.0],
        [6.0, 6.0, 0.0],
        [2.0, 6.0, 0.0],
    ])
}

fn mapped(extent_row: &Value, base: &Base) -> Result<Option<Map<String, Value>>, String> {
    extent(
        Some(extent_row),
        base,
        crate::SolidCraftVersion::V0_69_0,
        square,
    )
}

fn between(first: Value, second: Value) -> Value {
    json!({"kind": "two_sided", "first": first, "second": second})
}

#[test]
fn two_slanted_planes_become_from_and_to_object_in_either_order() {
    for (first, second) in [
        (plane(9.0, -0.25), plane(1.0, 0.25)),
        (plane(1.0, 0.25), plane(9.0, -0.25)),
    ] {
        let out = mapped(&between(first.clone(), second.clone()), &base(true))
            .unwrap()
            .unwrap();
        assert_eq!(out["to"], origin(&first));
        assert_eq!(out["from"], origin(&second));
        assert_eq!(out["to_ref"]["type"], "plane");
        assert_eq!(out["from_ref"]["plane"]["type"], "custom");
    }
}

#[test]
fn planes_that_meet_at_the_profile_edge_are_kept_and_crossing_ones_are_refused() {
    // The planes meet at x = 2, the edge of the profile.
    let touching = between(plane(0.5, 0.75), plane(1.0, 0.5));
    assert!(mapped(&touching, &base(true)).unwrap().is_some());
    // These meet at x = 4, in the middle of it.
    let crossing = between(plane(0.0, 0.75), plane(1.0, 0.5));
    let why = mapped(&crossing, &base(true)).unwrap_err();
    assert!(why.contains("cross over the profile"), "{why}");
}

#[test]
fn one_slanted_plane_must_lie_along_the_extrude_side() {
    let extent = json!({"kind": "one_sided", "side": plane(5.0, 0.25)});
    let out = mapped(&extent, &base(true)).unwrap().unwrap();
    assert_eq!(out["direction"], "positive");
    assert!(!out.contains_key("from_ref"));
    let why = mapped(&extent, &base(false)).unwrap_err();
    assert!(why.contains("not along"), "{why}");
}

#[test]
fn parallel_planes_are_left_to_the_ordinary_mapping() {
    let extent = between(plane(5.0, 0.0), plane(1.0, 0.0));
    assert!(mapped(&extent, &base(true)).unwrap().is_none());
}
