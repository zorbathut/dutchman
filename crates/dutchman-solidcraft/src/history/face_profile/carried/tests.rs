use std::collections::BTreeMap;

use super::super::super::{delete_face, extrude, infer, move_face, shell};
use super::*;
use crate::history::{prove_blends, History, Mapping};
use dutchman_core::{FeatureOutcome, FeatureStatus, Report};

/// An axis-aligned box as SolidCraft replays it, its faces named `{tag}{axis}{0|1}`.
fn block(tag: &str, low: V3, high: V3) -> (Vec<ReplayedEdge>, Vec<ReplayedFace>) {
    let at = |axis: usize, side: usize| if side == 0 { low[axis] } else { high[axis] };
    let name = |axis: usize, side: usize| format!("{tag}{}{side}", ["x", "y", "z"][axis]);
    let mut faces = Vec::new();
    let mut edges = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for side in 0..2 {
            let mut normal = [0.0; 3];
            normal[axis] = if side == 0 { -1.0 } else { 1.0 };
            let mut point = low;
            point[axis] = at(axis, side);
            faces.push(ReplayedFace {
                name: name(axis, side),
                area: (high[u] - low[u]) * (high[v] - low[v]),
                normal: Some(normal),
                cylinder: None,
                point,
            });
        }
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let (mut start, mut end) = (low, high);
            start[u] = at(u, i);
            end[u] = at(u, i);
            start[v] = at(v, j);
            end[v] = at(v, j);
            edges.push(ReplayedEdge {
                start,
                end,
                mid: scale(add(start, end), 0.5),
                length: high[axis] - low[axis],
                name: format!("{}|{}", name(u, i), name(v, j)),
                index: None,
                circle: None,
            });
        }
    }
    (edges, faces)
}

/// A box by its tag and its low and high corners.
type Block<'a> = (&'a str, V3, V3);

fn replay(bodies: &[(&str, &[Block<'_>])]) -> Replay {
    let mut out = Replay::default();
    for (body, blocks) in bodies {
        let (mut edges, mut faces) = (Vec::new(), Vec::new());
        for (tag, low, high) in *blocks {
            let (e, f) = block(tag, *low, *high);
            edges.extend(e);
            faces.extend(f);
        }
        out.bodies.push(((*body).to_owned(), edges));
        out.faces.push(faces);
    }
    out
}

fn cube() -> Replay {
    replay(&[("Block", &[("", [0.0; 3], [10.0; 3])])])
}

/// One body whose tops at 10 mm are two separate faces.
fn two_tops() -> Replay {
    replay(&[(
        "Block",
        &[
            ("a", [0.0; 3], [10.0; 3]),
            ("b", [20.0, 0.0, 0.0], [30.0, 10.0, 10.0]),
        ],
    )])
}

/// A round hole of radius 2 through the top of the cube.
fn drilled() -> Replay {
    let mut out = cube();
    let circle = |z: f64, name: &str| ReplayedEdge {
        start: [7.0, 5.0, z],
        end: [7.0, 5.0, z],
        mid: [3.0, 5.0, z],
        length: TAU * 2.0,
        name: name.to_owned(),
        index: None,
        circle: Some(crate::verify::ReplayedCircle {
            center: [5.0, 5.0, z],
            axis: [0.0, 0.0, 1.0],
            radius: 2.0,
            length: TAU * 2.0,
            whole: true,
        }),
    };
    out.bodies[0]
        .1
        .extend([circle(10.0, "z1|wall"), circle(0.0, "z0|wall")]);
    for face in &mut out.faces[0] {
        if face.name.starts_with('z') {
            face.area -= std::f64::consts::PI * 4.0;
        }
    }
    out
}

fn xyz(v: V3) -> Value {
    json!({"x": v[0], "y": v[1], "z": v[2]})
}

fn plane_row(origin: V3, normal: V3) -> Value {
    json!({"plane": {"origin": xyz(origin), "normal": xyz(normal)}})
}

/// The cube's top, by a point of its plane that is not on the face.
fn top() -> Value {
    plane_row([50.0, -20.0, 10.0], [0.0, 0.0, 1.0])
}

fn side_x() -> Value {
    plane_row([10.0, 0.0, 0.0], [-1.0, 0.0, 0.0])
}

fn picks(rows: &[Value]) -> Value {
    json!({"kind": "carrier_face", "value": {"faces": rows}})
}

fn offset(rows: &[Value]) -> Value {
    json!({"faces": picks(rows), "motion": {"kind": "offset", "distance": 2.0}})
}

fn extruded(row: Value) -> Value {
    json!({"profile": {"kind": "planar", "value": picks(&[row])},
        "direction": {"kind": "profile_normal"}, "start": {"kind": "profile_plane"},
        "extent": {"kind": "one_sided", "side": {"termination": {"kind": "blind", "length": 5.0}}},
        "op": "join"})
}

/// Maps `definition` with the step's own mapper after a block, proves it on `before`, and gives
/// the written features, or the reason the history stops at the step.
fn written(kind: &str, definition: &Value, before: &Replay) -> Result<Vec<Value>, String> {
    written_in(&json!({}), kind, definition, before)
}

/// [`written`] for a step of `model`.
fn written_in(
    model: &Value,
    kind: &str,
    definition: &Value,
    before: &Replay,
) -> Result<Vec<Value>, String> {
    let mut ctx = Context::testing(model);
    ctx.target_version = "0.69.0".parse().unwrap();
    ctx.builds = true;
    let feature = json!({"id": "step", "name": "Step"});
    let first = json!({"id": 1000, "name": "Block", "type": "extrude"});
    let main = match kind {
        "offset" | "move" => {
            move_face::map(&feature, definition, &mut ctx, std::slice::from_ref(&first))
        }
        "delete" => delete_face::map(&feature, definition, &mut ctx),
        "shell" => shell::map(&feature, definition, &mut ctx, std::slice::from_ref(&first)),
        _ => extrude::map(&feature, definition, &mut ctx, std::slice::from_ref(&first)),
    }?;
    let mut features = vec![first];
    features.append(&mut ctx.extra);
    features.push(main);
    let mut blends = std::mem::take(&mut ctx.blends);
    // Faces an input state resolves are proven on their own when they turn or slide.
    let proofs = 1 + usize::from(kind == "move" && definition["faces"]["kind"] == "historical");
    assert_eq!(blends.len(), proofs);
    for blend in &mut blends {
        blend.feature = features.len() - 1;
        blend.outcome = 1;
    }
    let sources: BTreeMap<u64, usize> = features
        .iter()
        .enumerate()
        .map(|(at, row)| (row["id"].as_u64().unwrap(), at.min(1)))
        .collect();
    let outcome = |kind: &str| FeatureOutcome {
        body_unchecked: false,
        source_id: None,
        selected_face_ids: Vec::new(),
        fillet_order_evidence: None,
        blend_diagnostics: Vec::new(),
        output: Default::default(),
        name: None,
        kind: kind.to_owned(),
        status: FeatureStatus::Mapped,
        reason: None,
        ordinal: None,
        variant: None,
        profile_unverified: false,
        reapplied: false,
        final_body: false,
        inferred: None,
        stated: None,
    };
    let mut mapping = Mapping {
        withdrawn: Vec::new(),
        notes: Report::default(),
        result: Ok(History {
            features,
            sources,
            blends,
            next_id: 1001,
            ..History::default()
        }),
        features: vec![outcome("extrude"), outcome(kind)],
        references: History::default(),
        keep_sketches: true,
    };
    prove_blends(
        &mut mapping,
        |_, after, faces| {
            assert!(faces, "finding a face needs the rebuilt faces");
            Ok(after.iter().map(|_| Ok(before.clone())).collect())
        },
        |_, _| infer::Fit::Unknown,
        |_, _, _, _| Ok(infer::Fit::Unknown),
        |_, _, _| Ok(infer::Fit::Unknown),
        |_, _| Err(String::new()),
    );
    let history = mapping.result.unwrap();
    match mapping.features[1].reason.clone() {
        Some(reason) => {
            assert_eq!(history.features.len(), 1, "{:?}", history.features);
            assert!(history.stop.is_some());
            Err(reason)
        }
        None => Ok(history.features),
    }
}

fn refused(kind: &str, definition: &Value, before: &Replay, expected: &str) {
    let reason = written(kind, definition, before).unwrap_err();
    assert!(reason.contains(expected), "{kind}: {reason}");
}

fn point(value: &Value) -> V3 {
    let row = value.as_array().unwrap();
    std::array::from_fn(|k| row[k].as_f64().unwrap())
}

#[test]
fn an_offset_finds_every_face_of_its_set_by_its_plane() {
    let features = written("offset", &offset(&[top(), side_x()]), &cube()).unwrap();
    let step = features.last().unwrap();
    assert_eq!(step["type"], "offset_face");
    assert_eq!(step["body"], "Block");
    assert_eq!(step["distance"], "2 mm");
    let faces = step["faces"].as_array().unwrap();
    assert_eq!(faces.len(), 2);
    let (a, b) = (point(&faces[0]), point(&faces[1]));
    assert!(
        (a[2] - 10.0).abs() < 1e-9 && a[0] > 0.1 && a[0] < 9.9,
        "{a:?}"
    );
    assert!(
        (b[0] - 10.0).abs() < 1e-9 && b[2] > 0.1 && b[2] < 9.9,
        "{b:?}"
    );
}

#[test]
fn an_offset_stops_unless_each_plane_holds_one_face() {
    let one = "more than one rebuilt face lies on the plane";
    refused("offset", &offset(&[top()]), &two_tops(), one);
    // One face that is not proven stops the whole set.
    refused("offset", &offset(&[side_x(), top()]), &two_tops(), one);
    let away = plane_row([0.0, 0.0, 10.01], [0.0, 0.0, 1.0]);
    let none = "no rebuilt face lies on the plane";
    refused("offset", &offset(&[away]), &cube(), none);
    let tilted = plane_row([0.0, 0.0, 10.0], [0.0, 0.1, 1.0]);
    refused("offset", &offset(&[tilted]), &cube(), none);
    let twice = "repeats a rebuilt face";
    refused("offset", &offset(&[top(), top()]), &cube(), twice);
}

#[test]
fn as_many_picks_of_one_plane_as_there_are_faces_on_it_take_them_all() {
    // The two tops are at x 0 to 10 and x 20 to 30; the picks may state different points.
    let other = plane_row([-5.0, 3.0, 10.0], [0.0, 0.0, 1.0]);
    let features = written("offset", &offset(&[top(), other.clone()]), &two_tops()).unwrap();
    let faces = features.last().unwrap()["faces"].as_array().unwrap();
    assert_eq!(faces.len(), 2);
    let (a, b) = (point(&faces[0]), point(&faces[1]));
    assert!((a[2] - 10.0).abs() < 1e-9 && (b[2] - 10.0).abs() < 1e-9);
    assert!((a[0] < 10.0) != (b[0] < 10.0), "{a:?} {b:?}");
    // A third pick of the plane has no face left to take.
    let twice = "repeats a rebuilt face";
    refused(
        "offset",
        &offset(&[top(), other, top()]),
        &two_tops(),
        twice,
    );
}

#[test]
fn a_flat_face_held_as_another_surface_is_not_passed_over() {
    let mut replay = two_tops();
    let top_of_b = replay.faces[0]
        .iter_mut()
        .find(|face| face.name == "bz1")
        .unwrap();
    top_of_b.normal = None;
    let unread = "does not give as a plane";
    refused("offset", &offset(&[top()]), &replay, unread);
    // A face elsewhere is no matter.
    assert!(written("offset", &offset(&[side_x()]), &replay).is_ok());
}

#[test]
fn an_extrude_that_needs_the_side_before_the_face_is_found_is_refused() {
    let mut from_plane = extruded(top());
    from_plane["start"] = json!({"kind": "from_plane",
        "plane": {"origin": xyz([0.0, 0.0, 12.0]), "normal": xyz([0.0, 0.0, 1.0])}});
    refused("extrude", &from_plane, &cube(), "starting at a plane");
    let through = json!({"termination": {"kind": "through_all"}});
    let mut split = extruded(top());
    split["extent"] = json!({"kind": "two_sided", "first": through, "second": through});
    refused("extrude", &split, &cube(), "not a set distance");
}

#[test]
fn a_shell_that_names_its_bodies_is_refused() {
    let shelled = json!({"removed_faces": picks(&[top()]), "thickness": 1.0, "outward": false,
        "bodies": {"kind": "bodies", "value": ["body"]}});
    refused("shell", &shelled, &cube(), "names its bodies");
}

#[test]
fn a_stated_side_must_be_the_rebuilt_faces_outward_side() {
    let mut face = top();
    face["side"] = xyz([0.0, 0.0, -1.0]);
    refused(
        "offset",
        &offset(&[face.clone()]),
        &cube(),
        "faces the other way",
    );
    face["side"] = xyz([0.0, 0.0, 1.0]);
    assert!(written("offset", &offset(&[face.clone()]), &cube()).is_ok());
    face["side"] = xyz([1.0, 0.0, 0.0]);
    refused(
        "offset",
        &offset(&[face]),
        &cube(),
        "not square to its plane",
    );
    // The plane's own normal is no side: the other sign finds the same face.
    let flipped = plane_row([0.0, 0.0, 10.0], [0.0, 0.0, -1.0]);
    assert!(written("offset", &offset(&[flipped]), &cube()).is_ok());
}

#[test]
fn stated_boundary_curves_must_be_the_faces_own() {
    let line = |origin: V3, along: V3| {
        json!({"kind": "line", "origin": xyz(origin),
            "direction": xyz(along)})
    };
    let around = |low: f64, high: f64| {
        let mut face = top();
        face["curves"] = json!([
            line([low, 0.0, 10.0], [0.0, 1.0, 0.0]),
            line([high, 0.0, 10.0], [0.0, 1.0, 0.0]),
            line([0.0, 0.0, 10.0], [1.0, 0.0, 0.0]),
            line([0.0, 10.0, 10.0], [1.0, 0.0, 0.0]),
        ]);
        face
    };
    let features = written("offset", &offset(&[around(20.0, 30.0)]), &two_tops()).unwrap();
    let found = point(&features.last().unwrap()["faces"][0]);
    assert!(found[0] > 20.0 && found[0] < 30.0, "{found:?}");
    let other = "has the boundary the pick states";
    refused("offset", &offset(&[around(0.0, 9.0)]), &cube(), other);
    let mut part = around(0.0, 10.0);
    part["curves"].as_array_mut().unwrap().pop();
    refused("offset", &offset(&[part]), &cube(), other);
}

#[test]
fn faces_of_several_bodies_are_told_apart_by_their_planes() {
    let apart = replay(&[
        ("Low", &[("", [0.0; 3], [10.0; 3])]),
        ("High", &[("", [20.0, 0.0, 0.0], [30.0, 10.0, 15.0])]),
    ]);
    let high = plane_row([0.0, 0.0, 15.0], [0.0, 0.0, 1.0]);
    let features = written("offset", &offset(std::slice::from_ref(&high)), &apart).unwrap();
    assert_eq!(features.last().unwrap()["body"], "High");
    refused("offset", &offset(&[top(), high]), &apart, "several bodies");
    let level = plane_row([0.0; 3], [0.0, 0.0, 1.0]);
    refused(
        "offset",
        &offset(&[level]),
        &apart,
        "more than one rebuilt face",
    );

    // Two touching bodies share a plane; only a step that names its body may use one of them.
    let stacked = replay(&[
        ("Low", &[("", [0.0; 3], [10.0; 3])]),
        ("High", &[("", [0.0, 0.0, 10.0], [10.0, 10.0, 15.0])]),
    ]);
    let mut face = top();
    face["side"] = xyz([0.0, 0.0, 1.0]);
    let features = written("offset", &offset(&[face.clone()]), &stacked).unwrap();
    assert_eq!(features.last().unwrap()["body"], "Low");
    let deleted = json!({"faces": picks(&[face]), "heal": true});
    refused("delete", &deleted, &stacked, "cannot name its body");
}

/// A model whose step has the top of a block, `low` to `high`, as its face, in an input state of
/// two bodies that no step names.
fn unnamed_owner(low: [f64; 2], high: [f64; 2], z: f64) -> Value {
    let corners = [
        [low[0], low[1], z],
        [high[0], low[1], z],
        [high[0], high[1], z],
        [low[0], high[1], z],
    ];
    let edges: Vec<Value> = (0..4)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            json!({"edge": format!("edge{k}"), "faces": ["top"], "start": xyz(a), "end": xyz(b),
                "interior": xyz(scale(add(a, b), 0.5)), "tangent": xyz(sub(b, a))})
        })
        .collect();
    json!({"feature_input_topologies": [{"id": "before", "input_of": "step",
        "bodies": ["body:4", "body:6"], "faces": ["top"], "edge_geometry": edges,
        "face_owners": [{"face": "top", "body": "body:6"}]}]})
}

#[test]
fn a_moved_face_of_a_body_no_step_names_finds_that_body_by_its_boundary() {
    let faces = json!({"kind": "historical", "value": {"state": "before", "faces": ["top"]}});
    let along = json!({"faces": faces, "motion": {"kind": "offset", "distance": 2.0}});
    let across = json!({"faces": faces, "motion": {"kind": "translate",
        "direction": xyz([1.0, 0.0, 0.0]), "distance": 3.0}});
    let apart = replay(&[
        ("Low", &[("", [0.0; 3], [10.0; 3])]),
        ("High", &[("", [20.0, 0.0, 0.0], [34.0, 10.0, 10.0])]),
    ]);
    let model = unnamed_owner([20.0, 0.0], [34.0, 10.0], 10.0);
    for (kind, definition, step) in [
        ("offset", &along, "offset_face"),
        ("move", &across, "transform_face"),
    ] {
        let features = written_in(&model, kind, definition, &apart).unwrap();
        let written = features.last().unwrap();
        assert_eq!(written["type"], step);
        assert_eq!(written["body"], "High", "{written}");
    }
    let refused = |model: &Value, before: &Replay, expected: &str| {
        let reason = written_in(model, "offset", &along, before).unwrap_err();
        assert!(
            reason.contains("not one body an earlier feature named") && reason.contains(expected),
            "{reason}"
        );
    };
    // No rebuilt face has the stored boundary.
    refused(&unnamed_owner([20.0, 0.0], [33.0, 10.0], 10.0), &apart, "");
    // Two touching bodies have the same face, so neither is proven to be the owner.
    let stacked = replay(&[
        ("Low", &[("", [0.0; 3], [10.0; 3])]),
        ("High", &[("", [0.0, 0.0, 10.0], [10.0, 10.0, 15.0])]),
    ]);
    refused(
        &unnamed_owner([0.0; 2], [10.0; 2], 10.0),
        &stacked,
        "matches several faces",
    );
}

#[test]
fn deleted_moved_and_shelled_faces_are_found_the_same_way() {
    let deleted = json!({"faces": picks(&[top()]), "heal": true});
    let features = written("delete", &deleted, &drilled()).unwrap();
    let step = features.last().unwrap();
    assert_eq!(step["type"], "delete_face");
    assert!(step.get("body").is_none());
    let at = point(&step["faces"][0]);
    let from_hole = (at[0] - 5.0).hypot(at[1] - 5.0);
    assert!(from_hole > 2.0 && (at[2] - 10.0).abs() < 1e-9, "{at:?}");
    refused(
        "delete",
        &deleted,
        &two_tops(),
        "more than one rebuilt face",
    );

    let moved = |rows: &[Value]| {
        json!({"faces": picks(rows), "motion": {"kind": "translate",
            "direction": xyz([1.0, 0.0, 0.0]), "distance": 3.0}})
    };
    let features = written("move", &moved(&[top()]), &cube()).unwrap();
    let step = features.last().unwrap();
    assert_eq!(step["type"], "transform_face");
    assert_eq!(step["body"], "Block");
    assert_eq!(point(&step["face"])[2], 10.0);
    refused(
        "move",
        &moved(&[top()]),
        &two_tops(),
        "more than one rebuilt face",
    );
    assert!(written("move", &moved(&[top(), side_x()]), &cube()).is_err());

    let shelled = json!({"removed_faces": picks(&[top()]), "thickness": 1.0, "outward": false});
    let features = written("shell", &shelled, &cube()).unwrap();
    let step = features.last().unwrap();
    assert_eq!(step["type"], "shell");
    assert_eq!(step["body"], "Block");
    assert_eq!(step["faces"].as_array().unwrap().len(), 1);
    refused("shell", &shelled, &two_tops(), "more than one rebuilt face");
}

#[test]
fn an_extrude_takes_the_whole_face_with_its_holes() {
    let features = written("extrude", &extruded(top()), &drilled()).unwrap();
    assert_eq!(features.len(), 3);
    let (sketch, step) = (&features[1], &features[2]);
    assert_eq!(sketch["type"], "sketch");
    assert_eq!(step["sketch"], sketch["id"]);
    assert_eq!(step["operation"], "join");
    let curves = sketch["sketch"]["curves"].as_array().unwrap();
    let count = |kind: &str| curves.iter().filter(|curve| curve["type"] == kind).count();
    assert_eq!((count("line"), count("circle")), (4, 1), "{curves:?}");
    // Taken whole, the sketch would fill the hole.
    let circle = curves.iter().find(|curve| curve["type"] == "circle");
    let [profile] = step["profiles"]["profiles"].as_array().unwrap().as_slice() else {
        panic!("{step}");
    };
    assert_eq!(step["profiles"]["type"], "whole_boundaries", "{step}");
    assert_eq!(profile["outer"].as_array().unwrap().len(), 4, "{step}");
    assert_eq!(profile["holes"], json!([[circle.unwrap()["id"]]]), "{step}");
    // The profile runs along the outward side, whichever way the stated normal points.
    let bottom = plane_row([0.0; 3], [0.0, 0.0, 1.0]);
    for (face, z) in [(top(), 1.0), (bottom, -1.0)] {
        let features = written("extrude", &extruded(face), &cube()).unwrap();
        assert_eq!(features[2]["profiles"], json!({"type": "all"}));
        let plane = &features[1]["plane"]["plane"];
        let (x, y) = (point(&plane["x_dir"]), point(&plane["y_dir"]));
        assert!((cross(x, y)[2] - z).abs() < 1e-9, "{plane}");
    }
}

#[test]
fn older_targets_keep_the_original_geometry_with_a_reason() {
    let model = json!({});
    let mut ctx = Context::testing(&model);
    ctx.target_version = "0.68.0".parse().unwrap();
    let definition = json!({"faces": picks(&[top()]), "heal": true});
    let reason = delete_face::map(&json!({}), &definition, &mut ctx).unwrap_err();
    assert!(
        reason.contains("needs SolidCraft 0.69 or newer"),
        "{reason}"
    );
    assert!(ctx.blends.is_empty());
}

#[test]
fn an_extrude_without_one_proven_face_leaves_no_sketch_behind() {
    refused(
        "extrude",
        &extruded(top()),
        &two_tops(),
        "more than one rebuilt face",
    );
    let away = plane_row([0.0, 0.0, 11.0], [0.0, 0.0, 1.0]);
    refused(
        "extrude",
        &extruded(away),
        &cube(),
        "no rebuilt face lies on the plane",
    );
    // A face whose edges do not enclose its area is not read, so it is not a profile.
    let mut open = cube();
    for face in &mut open.faces[0] {
        face.area *= 0.5;
    }
    refused("extrude", &extruded(top()), &open, "can't be read as lines");
}

#[test]
fn an_arc_of_the_boundary_keeps_its_turn_whichever_way_its_axis_points() {
    // A half disc of radius 4 at z = 0: its chord and its arc.
    for axis in [1.0, -1.0] {
        let face = ReplayedFace {
            name: "cap".to_owned(),
            area: std::f64::consts::PI * 8.0,
            normal: Some([0.0, 0.0, 1.0]),
            cylinder: None,
            point: [0.0; 3],
        };
        let chord = ReplayedEdge {
            start: [-4.0, 0.0, 0.0],
            end: [4.0, 0.0, 0.0],
            mid: [0.0; 3],
            length: 8.0,
            name: "cap|flat".to_owned(),
            index: None,
            circle: None,
        };
        let arc = ReplayedEdge {
            start: [4.0, 0.0, 0.0],
            end: [-4.0, 0.0, 0.0],
            mid: [0.0, 4.0, 0.0],
            length: TAU * 2.0,
            name: "cap|round".to_owned(),
            index: None,
            circle: Some(crate::verify::ReplayedCircle {
                center: [0.0; 3],
                axis: [0.0, 0.0, axis],
                radius: 4.0,
                length: TAU * 2.0,
                whole: false,
            }),
        };
        let (boundary, _) = whole_boundary(&face, &[chord, arc]).unwrap();
        let Some(Edge::Arc { axis, .. }) = boundary.edges.last() else {
            panic!("{boundary:?}");
        };
        assert!(axis[2] > 0.0);
    }
}
