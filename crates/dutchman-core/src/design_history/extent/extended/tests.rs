use super::super::{extrude_between, input_faces, vector};
use super::*;
use crate::design_history::parameters::Binder;

fn plane(z: f64) -> Value {
    json!({"kind":"plane","origin":{"x":0.0,"y":0.0,"z":z},
        "normal":{"x":0.0,"y":0.0,"z":1.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0}})
}

/// The input of `f`: a solid whose faces `base` and `wall` have no readable bounds.
fn state() -> Value {
    json!({"id":"input","input_of":"f","faces":["top"],"solid_bodies":["disc"],
        "face_geometry":[{"face":"top","surface":plane(9.0)}],
        "face_owners":[{"face":"top","body":"disc"},{"face":"base","body":"disc"},
            {"face":"wall","body":"disc"}],
        "unsampled_faces":[{"face":"base","surface":plane(4.0)},
            {"face":"wall","surface":{"kind":"cylinder"}}]})
}

fn pick(face: &str, z: f64) -> Value {
    json!({"target":{"kind":"native"},"native":{"token":"synthetic"},
        "resolved":[{"kind":"face","value":face}],
        "witness":{"point":{"x":3.0,"y":-2.0,"z":z},"direction":{"x":0.0,"y":0.0,"z":-1.0},
            "curves":[]}})
}

fn end(state: &Value, pick: Value, extend: bool) -> Result<Value, String> {
    let mut to = json!({"target":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}}});
    if extend {
        to["extend"] = json!({"kind":"literal","value":true});
    }
    let span = json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"to_geometry","value":to}});
    let design = json!({});
    let states = std::slice::from_ref(state);
    let (extent, _) = extrude_between(
        &span,
        &Binder::new(&design),
        |selection| input_faces(selection, "f", states),
        |selection| plane_in(selection, "f", states),
    )?;
    Ok(extent["side"]["termination"].clone())
}

#[test]
fn an_extended_end_uses_the_stored_plane_of_a_face_without_readable_bounds() {
    let termination = end(&state(), pick("base", 4.0), true).unwrap();
    assert_eq!(termination["kind"], "to_plane");
    assert_eq!(
        vector(&termination["plane"]["origin"]),
        Some([0.0, 0.0, 4.0])
    );
    // The id alone names the face too.
    let mut bare = pick("base", 4.0);
    bare.as_object_mut().unwrap().remove("witness");
    assert_eq!(end(&state(), bare, true).unwrap(), termination);
    // A face with readable bounds stays a face.
    let face = end(&state(), pick("top", 9.0), true).unwrap();
    assert_eq!(face["kind"], "to_face");
    assert_eq!(face["face"]["value"]["faces"], json!(["top"]));
}

#[test]
fn an_extended_end_without_proof_keeps_its_reason() {
    let unread = "its pick records no surface";
    let refused = |state: &Value, pick: Value, extend: bool, why: &str| {
        let reason = end(state, pick, extend).unwrap_err();
        assert!(reason.contains(why), "{why}: {reason}");
    };
    // An end inside the bounds of the face needs the bounds.
    refused(&state(), pick("base", 4.0), false, unread);
    refused(&state(), pick("gone", 4.0), true, unread);
    refused(
        &state(),
        pick("base", 5.0),
        true,
        "does not lie on the plane",
    );
    refused(&state(), pick("wall", 4.0), true, "curved (cylinder)");
    let mut partial = pick("base", 4.0);
    partial["witness"].as_object_mut().unwrap().remove("point");
    refused(&state(), partial, true, "only part of a plane");
    // A face stored twice, one on a moved or open body, and one of another step's input.
    let mut twice = state();
    twice["unsampled_faces"][1] = twice["unsampled_faces"][0].clone();
    refused(&twice, pick("base", 4.0), true, unread);
    let mut moved = state();
    moved["solid_bodies"] = json!([]);
    refused(&moved, pick("base", 4.0), true, unread);
    let mut other = state();
    other["input_of"] = json!("g");
    refused(&other, pick("base", 4.0), true, "input topology is missing");
}
