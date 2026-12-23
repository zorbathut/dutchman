#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use serde_json::json;

fn point(p: V3) -> Value {
    json!({"x": p[0], "y": p[1], "z": p[2]})
}

/// A block 10 mm square from `low` to `high`, with faces `<name>:bottom`, `<name>:top` and
/// `<name>:side0` to `<name>:side3`.
fn block(name: &str, low: f64, high: f64) -> Value {
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let face = |which: &str| format!("{name}:{which}");
    let mut edges = Vec::new();
    let mut line = |a: V3, b: V3, beside: [String; 2]| {
        edges.push(json!({"edge": format!("{name}:edge{}", edges.len()),
            "start": point(a), "end": point(b), "interior": point(scale(add(a, b), 0.5)),
            "tangent": point(unit(sub(b, a)).unwrap()), "faces": beside}));
    };
    for k in 0..4 {
        let ((x, y), (u, v)) = (corners[k], corners[(k + 1) % 4]);
        let side = face(&format!("side{k}"));
        line([x, y, low], [u, v, low], [face("bottom"), side.clone()]);
        line([x, y, high], [u, v, high], [face("top"), side.clone()]);
        let previous = face(&format!("side{}", (k + 3) % 4));
        line([x, y, low], [x, y, high], [side, previous]);
    }
    let mut geometry = Vec::new();
    let mut flat = |which: &str, origin: V3, normal: V3| {
        geometry.push(json!({"face": face(which), "reversed": false, "surface":
            {"kind": "plane", "origin": point(origin), "normal": point(normal)}}));
    };
    flat("bottom", [0.0, 0.0, low], [0.0, 0.0, -1.0]);
    flat("top", [0.0, 0.0, high], [0.0, 0.0, 1.0]);
    flat("side0", [0.0, 0.0, low], [0.0, -1.0, 0.0]);
    flat("side1", [10.0, 0.0, low], [1.0, 0.0, 0.0]);
    flat("side2", [10.0, 10.0, low], [0.0, 1.0, 0.0]);
    flat("side3", [0.0, 10.0, low], [-1.0, 0.0, 0.0]);
    let faces: Vec<&Value> = geometry.iter().map(|row| &row["face"]).collect();
    json!({"bodies": [name], "solid_bodies": [name], "faces": faces,
        "edge_geometry": edges, "face_geometry": geometry})
}

fn both(mut a: Value, b: &Value) -> Value {
    for (key, rows) in a.as_object_mut().unwrap() {
        rows.as_array_mut()
            .unwrap()
            .extend(b[key].as_array().unwrap().clone());
    }
    a
}

fn blind(length: f64) -> Value {
    json!({"kind": "one_sided", "side": {"termination": {"kind": "blind", "length": length}}})
}

fn extrude(op: &str, extent: Value) -> Value {
    json!({"op": op, "extent": extent})
}

fn settle(kind: &str, definition: &Value, pick: &[&str], before: &Value, after: &Value) -> String {
    judge(
        kind,
        definition,
        &pick.iter().copied().collect(),
        before,
        after,
    )
    .err()
    .unwrap_or_default()
}

#[test]
fn a_join_settles_the_face_whose_outline_its_new_end_repeats() {
    let (before, after) = (block("a", 0.0, 10.0), block("b", 0.0, 15.0));
    let join = extrude("join", blind(5.0));
    let try_face = |face: &str| settle("extrude", &join, &[face], &before, &after);
    assert_eq!(try_face("a:top"), "");
    for wrong in ["a:bottom", "a:side0"] {
        assert_eq!(try_face(wrong), CONTRADICTED);
    }
    assert_eq!(try_face("b:top"), UNREAD);
    // Two picks, of which the shapes show one.
    let two = ["a:top", "a:side0"];
    assert_eq!(settle("extrude", &join, &two, &before, &after), NOT_SHOWN);
}

#[test]
fn a_cut_settles_the_face_it_lowers() {
    let (before, after) = (block("a", 0.0, 10.0), block("a", 0.0, 7.0));
    let cut = extrude("cut", blind(3.0));
    let shown = settle("extrude", &cut, &["a:top"], &before, &after);
    assert_eq!(shown, "");
}

#[test]
fn two_faces_that_fit_equally_stay_open() {
    // The new block grows 5 mm from the top of `a`, or from the bottom of `b`.
    let new = extrude("new_body", blind(5.0));
    let settled = |gap_end: f64| {
        let before = both(block("a", 0.0, 10.0), &block("b", gap_end, 40.0));
        let after = both(before.clone(), &block("c", 10.0, 15.0));
        settle("extrude", &new, &["a:top"], &before, &after)
    };
    assert_eq!(settled(20.0), SEVERAL);
    assert_eq!(settled(30.0), "");
}

#[test]
fn an_extrude_to_an_object_needs_its_face_used_up() {
    let open = |op: &str| {
        extrude(
            op,
            json!({"kind": "one_sided", "side": {"termination": {"kind": "to_next"}}}),
        )
    };
    let (before, after) = (block("a", 0.0, 10.0), block("a", 0.0, 15.0));
    let shown = settle("extrude", &open("join"), &["a:top"], &before, &after);
    assert_eq!(shown, "");
    // A new body leaves both ends of `a` in place, and its far end repeats either of them.
    let after = both(before.clone(), &block("c", 10.0, 15.0));
    let shown = settle("extrude", &open("new_body"), &["a:top"], &before, &after);
    assert_eq!(shown, SEVERAL);
}

#[test]
fn an_extrude_without_a_repeated_outline_is_not_settled() {
    let (before, after) = (block("a", 0.0, 10.0), block("a", 0.0, 15.0));
    let shown = |definition: &Value| settle("extrude", definition, &["a:top"], &before, &after);
    // The new end is not where the extrude states.
    assert_eq!(shown(&extrude("join", blind(4.0))), NOT_SHOWN);
    let mut drafted = extrude("join", blind(5.0));
    drafted["extent"]["side"]["draft"] = json!(0.1);
    assert!(shown(&drafted).contains("drafted"));
    let mut away = extrude("join", blind(5.0));
    away["start"] = json!({"kind": "offset_profile_plane", "offset": 1.0});
    assert!(shown(&away).contains("starts away"));
    // A symmetric extrude states its whole length.
    let mut symmetric = extrude("join", blind(10.0));
    symmetric["extent"]["kind"] = json!("symmetric");
    assert_eq!(shown(&symmetric), "");
}

#[test]
fn a_moved_or_deleted_face_is_the_one_that_left_its_surface() {
    let (before, after) = (block("a", 0.0, 10.0), block("b", 0.0, 12.0));
    for kind in ["move_face", "delete_face"] {
        let shown = |pick: &[&str], after: &Value| settle(kind, &Value::Null, pick, &before, after);
        assert_eq!(shown(&["a:top"], &after), "");
        assert_eq!(shown(&["a:side2"], &after), CONTRADICTED);
        assert_eq!(shown(&["a:top"], &before), NOT_SHOWN);
        // Both ends moved, and only one is picked.
        assert_eq!(shown(&["a:top"], &block("b", -1.0, 12.0)), SEVERAL);
        // A body stored at a placement of its own states its surfaces elsewhere.
        let mut placed = after.clone();
        placed["solid_bodies"] = json!([]);
        assert_eq!(shown(&["a:top"], &placed), NOT_SHOWN);
    }
}

#[test]
fn round_surfaces_match_from_any_point_of_their_axis() {
    let round = |origin: V3, radius: f64| {
        json!({"kind": "cylinder", "origin": point(origin),
        "axis": point([0.0, 0.0, 1.0]), "radius": radius})
    };
    let base = round([1.0, 2.0, 0.0], 3.0);
    assert!(same_carrier(&base, &round([1.0, 2.0, 8.0], 3.0)));
    assert!(!same_carrier(&base, &round([1.5, 2.0, 0.0], 3.0)));
    assert!(!same_carrier(&base, &round([1.0, 2.0, 0.0], 3.1)));
}

#[test]
fn a_step_without_stored_shapes_keeps_its_refusal() {
    let feature = json!({"id": "f", "definition": {"kind": "operation", "value": {
        "kind": "extrude", "value": {"op": "join", "extent": blind(5.0), "profile": {
            "kind": "historical_faces", "value": {"state": "s", "faces": ["a:top"]}}}}}});
    let model = json!({});
    let why = check(&feature, &Context::testing(&model)).unwrap_err();
    assert!(why.contains("stores no shapes"), "{why}");
}
