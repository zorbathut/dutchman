use super::*;

// A box 10 wide, deep and high. Its front top edge runs along x at y = 0, its back top edge at
// y = 10. A fillet of radius 2 replaces an edge with a round face and a rail on each side.

fn at(x: f64, y: f64, z: f64) -> Value {
    json!({"x": x, "y": y, "z": z})
}

fn line(id: &str, start: [f64; 3], end: [f64; 3], faces: [&str; 2]) -> Value {
    let [a, b, c] = start;
    let [d, e, f] = end;
    json!({"edge": id, "curve_kind": "line", "start": at(a, b, c), "end": at(d, e, f),
        "interior": at((a + d) / 2.0, (b + e) / 2.0, (c + f) / 2.0), "faces": faces})
}

fn plane(face: &str, origin: [f64; 3], normal: [f64; 3]) -> Value {
    let [a, b, c] = origin;
    let [d, e, f] = normal;
    json!({"face": face, "surface": {"kind": "plane", "origin": at(a, b, c),
        "normal": at(d, e, f)}})
}

fn round(face: &str, y: f64) -> Value {
    json!({"face": face, "surface": {"kind": "cylinder", "origin": at(0.0, y, 8.0),
        "axis": at(1.0, 0.0, 0.0), "radius": 2.0}})
}

fn walls() -> Vec<Value> {
    vec![
        plane("top", [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]),
        plane("front", [0.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        plane("back", [0.0, 10.0, 0.0], [0.0, 1.0, 0.0]),
    ]
}

fn front_edge() -> Value {
    line(
        "front-edge",
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        ["top", "front"],
    )
}

fn back_edge() -> Value {
    line(
        "back-edge",
        [0.0, 10.0, 10.0],
        [10.0, 10.0, 10.0],
        ["top", "back"],
    )
}

fn front_rails() -> [Value; 2] {
    [
        line("r1", [0.0, 2.0, 10.0], [10.0, 2.0, 10.0], ["top", "round"]),
        line("r2", [0.0, 0.0, 8.0], [10.0, 0.0, 8.0], ["front", "round"]),
    ]
}

fn back_rails() -> [Value; 2] {
    [
        line("r3", [0.0, 8.0, 10.0], [10.0, 8.0, 10.0], ["top", "round2"]),
        line(
            "r4",
            [0.0, 10.0, 8.0],
            [10.0, 10.0, 8.0],
            ["back", "round2"],
        ),
    ]
}

/// The shape after a fillet of the front top edge only.
fn front_filleted() -> Value {
    let mut faces = walls();
    faces.push(round("round", 2.0));
    let mut edges = front_rails().to_vec();
    edges.push(back_edge());
    json!({"face_geometry": faces, "edge_geometry": edges})
}

fn state(edges: Vec<Value>, after: Option<Value>) -> Value {
    let ids: Vec<_> = edges.iter().map(|edge| edge["edge"].clone()).collect();
    let mut state = json!({"id": "input", "input_of": "f", "edges": ids,
        "face_geometry": walls(), "edge_geometry": edges});
    if let Some(after) = after {
        state[RESULT] = after;
    }
    state
}

fn unresolved(candidates: &[&str]) -> Value {
    let reason = if candidates.is_empty() {
        "not_found"
    } else {
        "multiple_candidates"
    };
    let candidates: Vec<_> = candidates
        .iter()
        .map(|edge| json!({"kind": "edge", "value": edge}))
        .collect();
    json!({"target": {"kind": "native", "value": {}},
        "resolution": {"kind": "unresolved", "reason": reason, "candidates": candidates}})
}

fn fillet(picks: Vec<Value>) -> Value {
    json!({"kind": "fillet", "value": {"sets": [{"edges":
        {"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}}}]}})
}

/// The edges the settled picks name, or the refusal of the one still open.
fn read(operation: &Value, state: &Value) -> Result<Vec<String>, String> {
    let settled = settle(operation, "f", std::slice::from_ref(state));
    let selection = &settled.as_ref().unwrap_or(operation)["value"]["sets"][0]["edges"];
    Ok(crate::design_history::ops::blend_picks(selection)?
        .into_iter()
        .map(|pick| {
            pick["resolved"][0]["value"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect())
}

#[test]
fn the_shape_after_a_fillet_says_which_candidate_it_replaced() {
    let state = state(vec![front_edge(), back_edge()], Some(front_filleted()));
    let operation = fillet(vec![unresolved(&["front-edge", "back-edge"])]);
    assert!(needed(&operation));
    assert_eq!(read(&operation, &state).unwrap(), ["front-edge"]);
}

#[test]
fn a_pick_with_no_candidate_takes_the_one_consumed_edge_left() {
    let state = state(vec![front_edge(), back_edge()], Some(front_filleted()));
    let operation = fillet(vec![unresolved(&[])]);
    assert_eq!(read(&operation, &state).unwrap(), ["front-edge"]);
}

#[test]
fn a_split_edge_is_read_whole_when_every_piece_was_consumed() {
    let pieces = vec![
        line("a", [0.0, 0.0, 10.0], [4.0, 0.0, 10.0], ["top", "front"]),
        line("b", [4.0, 0.0, 10.0], [10.0, 0.0, 10.0], ["top", "front"]),
        back_edge(),
    ];
    let state = state(pieces, Some(front_filleted()));
    let operation = fillet(vec![unresolved(&["a", "b"])]);
    assert_eq!(read(&operation, &state).unwrap(), ["a", "b"]);
}

#[test]
fn two_candidates_that_both_fit_are_refused_with_their_number() {
    let mut faces = walls();
    faces.push(round("round", 2.0));
    faces.push(round("round2", 8.0));
    let mut edges = front_rails().to_vec();
    edges.extend(back_rails());
    let after = json!({"face_geometry": faces, "edge_geometry": edges});
    let state = state(vec![front_edge(), back_edge()], Some(after));
    let operation = fillet(vec![unresolved(&["front-edge", "back-edge"])]);
    let refusal = read(&operation, &state).unwrap_err();
    assert!(refusal.contains("(2 candidates)"), "{refusal}");
    // Two picks with the same two candidates are both of them.
    let operation = fillet(vec![
        unresolved(&["front-edge", "back-edge"]),
        unresolved(&["front-edge", "back-edge"]),
    ]);
    assert_eq!(
        read(&operation, &state).unwrap(),
        ["back-edge", "front-edge"]
    );
}

#[test]
fn without_the_shape_after_the_step_nothing_is_settled() {
    let state = state(vec![front_edge(), back_edge()], None);
    let operation = fillet(vec![unresolved(&["front-edge", "back-edge"])]);
    assert!(settle(&operation, "f", std::slice::from_ref(&state)).is_none());
    let refusal = read(&operation, &state).unwrap_err();
    assert!(refusal.contains("(2 candidates)"), "{refusal}");
}

#[test]
fn a_named_pick_the_shapes_show_was_kept_refuses_the_comparison() {
    let state = state(vec![front_edge(), back_edge()], Some(front_filleted()));
    let kept = json!({"target": {"kind": "edge", "value": "back-edge"},
        "resolved": [{"kind": "edge", "value": "back-edge"}]});
    let operation = fillet(vec![kept, unresolved(&[])]);
    assert!(settle(&operation, "f", std::slice::from_ref(&state)).is_none());
}

#[test]
fn an_arc_is_replaced_by_rails_about_its_axis() {
    let arc = |id: &str, radius: f64, z: f64, faces: [&str; 2]| {
        let half = std::f64::consts::FRAC_1_SQRT_2 * radius;
        json!({"edge": id, "curve_kind": "circle", "start": at(radius, 0.0, z),
            "end": at(0.0, radius, z), "interior": at(half, half, z), "faces": faces,
            "carrier": {"curve": {"kind": "circle", "center": at(0.0, 0.0, z),
                "axis": at(0.0, 0.0, 1.0), "radius": radius}}})
    };
    let lid = plane("lid", [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]);
    let side = json!({"face": "side", "surface": {"kind": "cylinder", "radius": 5.0}});
    let torus = json!({"face": "torus", "surface": {"kind": "torus"}});
    let before = json!({"id": "input", "input_of": "f", "edges": ["arc"],
        "face_geometry": [lid, side], "edge_geometry": [arc("arc", 5.0, 10.0, ["lid", "side"])],
        RESULT: {"face_geometry": [lid, side, torus], "edge_geometry": [
            arc("r1", 3.0, 10.0, ["lid", "torus"]), arc("r2", 5.0, 8.0, ["side", "torus"])]}});
    let operation = fillet(vec![unresolved(&[])]);
    assert_eq!(read(&operation, &before).unwrap(), ["arc"]);
}

fn owned(faces: &[(&str, &str)]) -> Value {
    faces
        .iter()
        .map(|(face, body)| json!({"face": face, "body": body}))
        .collect()
}

/// Two boxes that touch along the front top edge: each body has an edge there. The step fillets
/// the edge of the first. Returns the state with, or without, the bodies of the faces.
fn touching(bodies: bool) -> Value {
    let twin = line(
        "twin",
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        ["twin-top", "twin-front"],
    );
    let twin_walls = [
        plane("twin-top", [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]),
        plane("twin-front", [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    let mut after = front_filleted();
    after["face_geometry"]
        .as_array_mut()
        .unwrap()
        .extend(twin_walls.clone());
    after["edge_geometry"]
        .as_array_mut()
        .unwrap()
        .push(twin.clone());
    let mut faces = vec![
        ("top", "box"),
        ("front", "box"),
        ("back", "box"),
        ("twin-top", "other"),
        ("twin-front", "other"),
    ];
    let before = owned(&faces);
    faces.push(("round", "box"));
    if bodies {
        after["face_owners"] = owned(&faces);
    }
    let mut state = state(vec![front_edge(), back_edge(), twin], Some(after));
    state["face_geometry"]
        .as_array_mut()
        .unwrap()
        .extend(twin_walls);
    if bodies {
        state["face_owners"] = before;
    }
    state
}

#[test]
fn an_edge_of_a_touching_body_does_not_stand_for_the_picked_one() {
    let operation = fillet(vec![unresolved(&["front-edge", "back-edge"])]);
    assert_eq!(read(&operation, &touching(true)).unwrap(), ["front-edge"]);
    // The edge of the touching body was not replaced.
    let operation = fillet(vec![unresolved(&["twin", "front-edge"])]);
    assert_eq!(read(&operation, &touching(true)).unwrap(), ["front-edge"]);
    // Without the bodies the edge still there may be either.
    let refusal = read(&operation, &touching(false)).unwrap_err();
    assert!(refusal.contains("(2 candidates)"), "{refusal}");
}

/// Both top edges are gone, but the new face at the back has a rail on the top face only.
fn half_shown() -> Value {
    let mut faces = walls();
    faces.push(round("round", 2.0));
    faces.push(round("round2", 8.0));
    let mut edges = front_rails().to_vec();
    edges.extend(back_rails().into_iter().take(1));
    json!({"face_geometry": faces, "edge_geometry": edges})
}

#[test]
fn as_many_picks_as_candidates_take_all_when_none_is_left() {
    let state = state(vec![front_edge(), back_edge()], Some(half_shown()));
    let both = || unresolved(&["front-edge", "back-edge"]);
    let operation = fillet(vec![both(), both()]);
    assert_eq!(
        read(&operation, &state).unwrap(),
        ["back-edge", "front-edge"]
    );
    // One pick may be either: the other edge may have gone with it.
    let refusal = read(&fillet(vec![both()]), &state).unwrap_err();
    assert!(refusal.contains("(2 candidates)"), "{refusal}");
    // A pick without candidates takes no edge that is only gone.
    assert!(read(&fillet(vec![unresolved(&[]), unresolved(&[])]), &state).is_err());
}

#[test]
fn an_edge_with_no_new_face_beside_it_is_not_known() {
    let mut after = half_shown();
    after["edge_geometry"].as_array_mut().unwrap().pop();
    let state = state(vec![front_edge(), back_edge()], Some(after));
    let both = || unresolved(&["front-edge", "back-edge"]);
    assert!(read(&fillet(vec![both(), both()]), &state).is_err());
}

/// An edge on a spline with the given carrier range, between two faces.
fn spline(id: &str, x: f64, range: [f64; 2], faces: [&str; 2]) -> Value {
    let mut edge = line(id, [x, 0.0, 5.0], [x, 10.0, 5.0], faces);
    edge["curve_kind"] = json!("nurbs");
    edge["carrier"] = json!({"curve": {"kind": "nurbs", "poles": x}, "range": range});
    edge
}

#[test]
fn spline_edges_are_gone_when_a_new_face_parts_their_two_faces() {
    let before = || {
        vec![
            spline("s1", 1.0, [0.0, 1.0], ["top", "front"]),
            spline("s2", 9.0, [0.0, 1.0], ["top", "front"]),
        ]
    };
    let mut faces = walls();
    faces.push(json!({"face": "blend", "surface": {"kind": "nurbs", "poles": 1}}));
    let after = |extra: Option<Value>| {
        let mut edges = vec![
            spline("r1", 2.0, [0.0, 1.0], ["top", "blend"]),
            spline("r2", 3.0, [0.0, 1.0], ["front", "blend"]),
        ];
        edges.extend(extra);
        json!({"face_geometry": faces, "edge_geometry": edges})
    };
    let both = || unresolved(&["s1", "s2"]);
    let operation = fillet(vec![both(), both()]);
    let gone = state(before(), Some(after(None)));
    assert_eq!(read(&operation, &gone).unwrap(), ["s1", "s2"]);
    // A shortened stretch of the second one's curve that holds its middle keeps it.
    let short = spline("s3", 9.0, [0.0, 0.8], ["top", "front"]);
    let kept = state(before(), Some(after(Some(short))));
    assert!(read(&operation, &kept).is_err());
    // Another edge between the same faces may be what is left of either.
    let rest = spline("s4", 5.0, [0.0, 1.0], ["top", "front"]);
    let open = state(before(), Some(after(Some(rest))));
    assert!(read(&operation, &open).is_err());
}

#[test]
fn an_unread_face_after_the_step_only_matters_beside_the_edge() {
    let operation = fillet(vec![unresolved(&["front-edge", "back-edge"])]);
    let with = |unread: Value| {
        let mut after = front_filleted();
        after["unsampled_faces"] = json!([unread]);
        state(vec![front_edge(), back_edge()], Some(after))
    };
    let far = with(plane("far", [0.0, 0.0, -5.0], [0.0, 0.0, 1.0]));
    assert_eq!(read(&operation, &far).unwrap(), ["front-edge"]);
    let beside = with(plane("front2", [0.0, 0.0, 0.0], [0.0, -1.0, 0.0]));
    assert!(read(&operation, &beside).is_err());
}
