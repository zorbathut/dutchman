use super::*;
use crate::design_history::restates_note;
use crate::design_history::tests::{
    blind, construction, datum, design_only, extrude, feature, feature_id, new_body,
};
use crate::Report;

const NOTE: &str =
    "splitPart features are not supported yet; kept their stored result; subject: Split";
const SPLIT: &str = "onshape:model:feature#9";
const BLOCK: &str = "onshape:model:feature#2";
const WALL: &str = "onshape:model:feature#4";

fn lit(value: Value) -> Value {
    json!({"kind": "literal", "value": value})
}

fn native(id: &str) -> Value {
    json!({"codec": "onshape", "value": {"kind": "text", "value": id}})
}

/// One pick as the reader states it: a target and the source's own id.
fn picks(target: Value, id: &str) -> Value {
    json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
        {"target": target, "native": native(id)},
    ]}})
}

fn open() -> Value {
    json!({"kind": "native", "value": {}})
}

fn split(tools: Value, kept: Value) -> Value {
    json!({"kind": "split", "value": {
        "mode": {"kind": "by_tools", "targets": picks(open(), "BLOCK"), "tools": tools,
            "method": {"kind": "intersect"}, "kept": kept},
        "native_options": {}, "source_settings": {},
    }})
}

fn all() -> Value {
    json!({"kind": "all", "value": {}})
}

fn side(other: bool) -> Value {
    json!({"kind": "side", "value": {"side": lit(json!(other))}})
}

fn datum_tool() -> Value {
    json!({"kind": "geometry", "tools": picks(
        json!({"kind": "native", "value": {
            "within": {"kind": "feature", "value": "onshape:model:feature#3"}}}), "PLANE"),
        "extend": {"kind": "extended"}})
}

fn wall_tool(extend: &str) -> Value {
    json!({"kind": "geometry", "tools": picks(open(), "WALL"), "extend": {"kind": extend}})
}

fn point(u: f64, v: f64) -> Value {
    json!({"u": u, "v": v})
}

/// A 40 × 20 × 10 block, a plane at x = 10 facing +x, and a wall: the surface extrude of the
/// open sketch line x = 25 from y = 0 to y = 20. The wall's face is stored facing -x.
fn design() -> Value {
    let sheet = {
        let mut value = extrude(2, Some(blind(10.0)), new_body());
        value["value"]["output"]["body"] = json!({"kind": "sheet"});
        value["value"]["profile"] = json!({"at": {"kind": "input"}, "picks": {"kind": "named",
            "value": [{"target": {"kind": "sketch_entity", "value": "wall-line"}}]}});
        value
    };
    let plane = datum(
        3,
        "Plane",
        "plane",
        construction(
            json!({"origin": xyz([10.0, 0.0, 0.0]), "normal": xyz([1.0, 0.0, 0.0]),
            "x_axis": xyz([0.0, 1.0, 0.0])}),
        ),
    );
    let features = [
        feature(
            1,
            "Wall sketch",
            json!({"kind": "sketch", "value": "wall-sketch"}),
        ),
        feature(2, "Block", extrude(1, Some(blind(10.0)), new_body())),
        plane,
        feature(4, "Wall", sheet),
        feature(9, "Split", split(datum_tool(), all())),
    ];
    let members: Vec<Value> = features
        .iter()
        .map(|row| json!({"kind": "feature", "value": row["id"]}))
        .collect();
    let design = json!({
        "scopes": [{"definition": "part", "roots": ["root"]}],
        "containers": [{"kind": "ordered", "value": {"id": "root", "kind": "timeline",
            "members": members}}],
        "features": features,
        "sketches": [{"id": "wall-sketch"}],
        "sketch_entities": [{"id": "wall-line", "sketch": "wall-sketch", "construction": false,
            "definition": {"kind": "free", "value": {"kind": "line", "value": {
                "start": point(25.0, 0.0), "end": point(25.0, 20.0)}}}}],
    });
    let text = serde_json::to_string(&design).unwrap();
    serde_json::from_str(&text.replace("test:design:", "onshape:model:")).unwrap()
}

/// The stored shape before the split: the block with one flat face, and the wall.
fn state() -> Value {
    let named = |kind: &str, id: &str, name: &str| json!({"entity": {"kind": kind, "value": id}, "native": native(name)});
    let plane = |normal: [f64; 3], origin: [f64; 3]| json!({"kind": "plane", "origin": xyz(origin), "normal": xyz(normal)});
    json!({"id": "before", "input_of": SPLIT, "bodies": ["block", "wall"],
        "entity_names": [named("body", "block", "BLOCK"), named("body", "wall", "WALL"),
            named("face", "top", "TOP"), named("face", "round", "ROUND")],
        "face_owners": [{"face": "top", "body": "block"}, {"face": "round", "body": "block"},
            {"face": "wall-face", "body": "wall"}],
        "face_geometry": [
            {"face": "top", "reversed": true,
                "surface": plane([0.0, 0.0, 2.0], [0.0, 0.0, 4.0])},
            {"face": "round", "reversed": false, "surface": {"kind": "cylinder"}},
            {"face": "wall-face", "reversed": true,
                "surface": plane([1.0, 0.0, 0.0], [25.0, 0.0, 0.0])}]})
}

fn run_with(
    operation: &Value,
    design: &Value,
    change: impl FnOnce(&mut Plan),
) -> Result<(Value, Vec<String>), String> {
    let mut plan = Plan::new(design).unwrap();
    plan.input_topologies = vec![state()];
    plan.result_topologies = [(BLOCK, "block"), (WALL, "wall")]
        .map(|(feature, body)| {
            json!({"output_of": feature, "members": [{"kind": "body", "id": body}]})
        })
        .to_vec();
    change(&mut plan);
    project(operation, SPLIT, &plan, &Sketches::new(design))
}

fn run(operation: &Value) -> Result<(Value, Vec<String>), String> {
    run_with(operation, &design(), |_| {})
}

#[test]
fn a_datum_plane_split_keeps_its_plane_its_body_and_every_piece() {
    let (row, dependencies) = run(&split(datum_tool(), all())).unwrap();
    assert_eq!(
        row,
        json!({"kind": "split_body", "value": {
            "targets": {"kind": "generated", "value": {"bodies": [
                {"feature": BLOCK, "local_id": "block"}]}},
            "tool": {"kind": "plane", "value": {"plane": "onshape:model:feature#3"}},
        }})
    );
    assert_eq!(dependencies, [BLOCK, "onshape:model:feature#3"]);
}

#[test]
fn a_plane_construction_names_the_same_datum() {
    let tool = json!({"kind": "plane", "inputs": [{"role": {"subject": "whole",
            "relation": {"kind": "coincident"}},
        "reference": {"kind": "picks", "value": {"at": {"kind": "input"}, "picks": {
            "kind": "named", "value": [{"target": {"kind": "datum",
                "value": {"feature": "onshape:model:feature#3"}}}]}}}}],
        "after": [], "resolved_in": {}});
    let (row, _) = run(&split(tool, side(false))).unwrap();
    assert_eq!(
        row["value"]["tool"],
        json!({"kind": "plane", "value": {"plane": "onshape:model:feature#3"}})
    );
    assert_eq!(row["value"]["kept"], xyz([1.0, 0.0, 0.0]));
}

#[test]
fn a_one_sided_split_carries_the_direction_of_the_kept_side() {
    // The plane faces +x. The flag says whether the other side stays.
    for (other, x) in [(false, 1.0), (true, -1.0)] {
        let (row, _) = run(&split(datum_tool(), side(other))).unwrap();
        assert_eq!(vector(&row["value"]["kept"]), Some([x, 0.0, 0.0]));
    }
}

#[test]
fn a_flat_face_splits_along_its_own_plane() {
    let tool = |id: &str| json!({"kind": "geometry", "tools": picks(open(), id), "extend": {"kind": "extended"}});
    let (row, dependencies) = run(&split(tool("TOP"), side(false))).unwrap();
    assert_eq!(row["value"]["tool"]["kind"], "frame");
    assert_eq!(
        row["value"]["tool"]["value"]["origin"],
        xyz([0.0, 0.0, 4.0])
    );
    // The face is reversed on its surface, whose normal is +z.
    assert_eq!(vector(&row["value"]["kept"]), Some([0.0, 0.0, -1.0]));
    assert_eq!(dependencies, [BLOCK]);
    assert!(run(&split(tool("ROUND"), all()))
        .unwrap_err()
        .contains("curved surface"));
}

#[test]
fn a_surface_extrude_splits_with_its_sketch_and_the_right_side() {
    // The wall's face is reversed on a surface facing +x, so its own side is -x.
    for (kept, toward) in [
        (all(), None),
        (side(false), Some([-1.0, 0.0, 0.0])),
        (side(true), Some([1.0, 0.0, 0.0])),
    ] {
        let (row, dependencies) = run(&split(wall_tool("extended"), kept)).unwrap();
        assert_eq!(
            row["value"]["tool"],
            json!({"kind": "sketch", "value": {
                "sketch": "wall-sketch", "curves": ["wall-line"], "extend": true}})
        );
        assert_eq!(row["value"].get("kept").and_then(vector), toward);
        assert_eq!(dependencies, ["onshape:model:feature#1", BLOCK, WALL]);
    }
    let (row, _) = run(&split(wall_tool("off"), all())).unwrap();
    assert_eq!(row["value"]["tool"]["value"]["extend"], false);
}

#[test]
fn a_surface_the_source_uses_up_is_named_for_removal() {
    let mut operation = split(wall_tool("extended"), all());
    operation["value"]["source_settings"][CONSUMED] =
        json!({"kind": "bool", "value": lit(json!(true))});
    let (row, _) = run(&operation).unwrap();
    assert_eq!(
        row["value"]["consumed"],
        json!({"kind": "generated", "value": {"bodies": [
            {"feature": WALL, "local_id": "wall"}]}})
    );
    let mut operation = split(datum_tool(), all());
    operation["value"]["source_settings"][CONSUMED] =
        json!({"kind": "bool", "value": lit(json!(true))});
    assert!(run(&operation).unwrap_err().contains("uses up"));
}

#[test]
fn a_surface_changed_after_its_sketch_was_swept_is_not_taken_from_the_sketch() {
    let mut changed = design();
    let row = feature(
        5,
        "Trim",
        json!({"kind": "native", "value": {"picked": "WALL"}}),
    );
    let mut row = row;
    row["id"] = json!("onshape:model:feature#5");
    changed["features"].as_array_mut().unwrap().push(row);
    changed["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .insert(
            4,
            json!({"kind": "feature", "value": "onshape:model:feature#5"}),
        );
    let (row, _) = run_with(&split(wall_tool("extended"), all()), &changed, |_| {}).unwrap();
    // Its one stored face is flat, so the split still has that plane.
    assert_eq!(row["value"]["tool"]["kind"], "frame");
}

#[test]
fn an_incomplete_split_names_what_is_missing() {
    let without = |key: &str| {
        let mut operation = split(datum_tool(), all());
        operation["value"]["mode"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        operation
    };
    for (key, reason) in [
        ("targets", "split body is not stated"),
        ("tools", "splitting tool is not stated"),
        ("method", "how its tool meets the body"),
        ("kept", "which pieces it keeps"),
    ] {
        let why = run(&without(key)).unwrap_err();
        assert!(why.contains(reason), "{key}: {why}");
    }
    let bound = json!({"kind": "side", "value": {"side": {"kind": "parameter", "value": "p"}}});
    assert!(run(&split(datum_tool(), bound))
        .unwrap_err()
        .contains("not a fixed value"));
    // Without the stored shape before it, neither the body nor the wall is known.
    assert!(
        run_with(&split(wall_tool("extended"), all()), &design(), |plan| {
            plan.input_topologies.clear();
        })
        .is_err()
    );
}

#[test]
fn only_a_complete_split_outlives_the_replay_note() {
    let row = |operation: Value| feature(9, "Split", operation);
    let whole = row(split(datum_tool(), all()));
    assert!(restates_note(NOTE, &whole));
    // Another step's note, or a split that states less, keeps the refusal.
    assert!(!restates_note(
        "helix features are not supported yet; kept their stored result; subject: Split",
        &whole
    ));
    let mut partial = whole.clone();
    partial["definition"]["operation"]["value"]["mode"]
        .as_object_mut()
        .unwrap()
        .remove("tools");
    assert!(!restates_note(NOTE, &partial));
    let mut unread = whole.clone();
    unread["unstated"] = json!("members");
    assert!(!restates_note(NOTE, &unread));
}

#[test]
fn an_incomplete_split_still_stops_the_history_with_the_note() {
    let mut operation = split(datum_tool(), all());
    operation["value"]["mode"]
        .as_object_mut()
        .unwrap()
        .remove("kept");
    let ir = design_only(vec![feature(9, "Split", operation)], vec![], None);
    let mut report = Report::default();
    report.push_coded(
        crate::Severity::Degraded,
        "history",
        "onshape/history.not-supported",
        NOTE,
    );
    let (rows, projected) = crate::design_history::project(&ir, &mut report).unwrap();
    assert_eq!(projected.unprojected, 1);
    let text = rows.to_string();
    assert!(text.contains(&feature_id(9)));
    assert!(
        text.contains("splitPart features are not supported yet"),
        "{text}"
    );
}

#[test]
fn a_split_of_a_face_partitions_it_and_keeps_its_body_whole() {
    let faces = |plan: &mut Plan| {
        plan.input_topologies[0]["faces"] = json!(["top", "round", "wall-face"]);
    };
    let of = |tools: Value, target: &str, kept: Value| {
        let mut operation = split(tools, kept);
        operation["value"]["mode"]["targets"] = picks(open(), target);
        operation
    };
    let as_faces = json!({"kind": "all", "value": {"form": "faces"}});
    let expected = |tool: Value| {
        json!({"kind": "split_face", "value": {
            "targets": {"kind": "historical", "value": {"state": "before", "faces": ["top"], "native": "design input faces"}},
            "tool": tool,
            "method": {"kind": "surface_intersection", "extend": true}, "pieces": "all",
        }})
    };
    let plane = json!({"kind": "plane", "value": {"plane": "onshape:model:feature#3"}});
    // The source's own words decide; without them, what the pick names.
    for kept in [all(), as_faces.clone()] {
        let (row, dependencies) =
            run_with(&of(datum_tool(), "TOP", kept), &design(), faces).unwrap();
        assert_eq!(row, expected(plane.clone()));
        assert_eq!(dependencies, ["onshape:model:feature#3"]);
    }
    // A tool or a target that is not matched is handed on, never replaced by the body.
    let (row, _) = run_with(
        &of(wall_tool("off"), "TOP", as_faces.clone()),
        &design(),
        faces,
    )
    .unwrap();
    assert_eq!(row["value"]["tool"], json!({"kind": "unresolved"}));
    let (row, _) = run_with(&of(datum_tool(), "GONE", as_faces), &design(), faces).unwrap();
    assert_eq!(row["kind"], "split_face");
    assert_eq!(row["value"]["targets"], json!({"kind": "unresolved"}));
    let one_side = of(datum_tool(), "TOP", side(false));
    assert!(run_with(&one_side, &design(), faces)
        .unwrap_err()
        .contains("one side of split faces"));
}

#[test]
fn a_split_into_bodies_says_so_or_says_nothing() {
    let whole = run(&split(datum_tool(), all())).unwrap();
    let stated = json!({"kind": "all", "value": {"form": "bodies"}});
    assert_eq!(run(&split(datum_tool(), stated)).unwrap(), whole);
    let regions = json!({"kind": "all", "value": {"form": "regions"}});
    assert!(run(&split(datum_tool(), regions)).is_err());
}

#[test]
fn a_flat_face_is_found_in_a_state_that_shares_its_lists() {
    let operation = split(
        json!({"kind": "geometry", "tools": picks(open(), "TOP"),
            "extend": {"kind": "extended"}}),
        all(),
    );
    let (row, _) = run_with(&operation, &design(), |plan| {
        for state in &mut plan.input_topologies {
            plan.parts.share(state);
        }
    })
    .unwrap();
    // The face lies at z = 4.
    assert_eq!(row["value"]["tool"]["value"]["origin"]["z"], 4.0);
}

/// The body the split cuts, as its row names it.
fn cut_body(change: impl FnOnce(&mut Plan)) -> Result<Value, String> {
    run_with(&split(datum_tool(), all()), &design(), change)
        .map(|(row, _)| row["value"]["targets"]["value"]["bodies"].clone())
}

#[test]
fn a_split_body_is_named_by_the_step_that_made_it_not_by_one_that_changed_it() {
    // The later step's result lists the block too, and so does the shape before that step.
    let listed = |plan: &mut Plan| {
        plan.result_topologies[1]["members"] =
            json!([{"kind": "body", "id": "block"}, {"kind": "body", "id": "wall"}]);
    };
    let bodies = cut_body(|plan| {
        listed(plan);
        plan.input_topologies
            .push(json!({"id": "earlier", "input_of": WALL, "bodies": ["block"]}));
    });
    assert_eq!(
        bodies.unwrap(),
        json!([{"feature": BLOCK, "local_id": "block"}])
    );
    // Without that shape, either step can have made it.
    assert!(cut_body(listed)
        .unwrap_err()
        .contains("no single earlier step that made it"));
}

#[test]
fn a_split_body_is_named_by_the_step_where_it_first_appears() {
    // One earlier step made two bodies, and its stored result lists only the other one.
    let unlisted = |plan: &mut Plan| {
        plan.result_topologies =
            vec![json!({"output_of": BLOCK, "members": [{"kind": "body", "id": "other half"}]})];
    };
    let bodies = cut_body(|plan| {
        unlisted(plan);
        plan.creation_producers
            .insert("block".to_owned(), BLOCK.to_owned());
    });
    assert_eq!(
        bodies.unwrap(),
        json!([{"feature": BLOCK, "local_id": "block"}])
    );
    assert!(cut_body(unlisted)
        .unwrap_err()
        .contains("no single earlier step that made it"));
    // A step after the split can't have made it.
    assert!(cut_body(|plan| {
        unlisted(plan);
        plan.creation_producers
            .insert("block".to_owned(), SPLIT.to_owned());
    })
    .is_err());
}

/// The wall as the source states it when the stored shape holds no sheet: the tool pick names
/// the step that made it.
fn omitted_wall(id: &str) -> Value {
    json!({"kind": "geometry", "tools": picks(
        json!({"kind": "native", "value": {"within": {"kind": "feature", "value": WALL}}}), id),
        "extend": {"kind": "off"}})
}

#[test]
fn a_sheet_the_stored_shape_leaves_out_is_swept_from_the_step_the_pick_names() {
    let (row, dependencies) = run(&split(omitted_wall("SHEET"), all())).unwrap();
    assert_eq!(
        row["value"]["tool"],
        json!({"kind": "sketch", "value": {
            "sketch": "wall-sketch", "curves": ["wall-line"], "extend": false}})
    );
    assert_eq!(dependencies, ["onshape:model:feature#1", BLOCK, WALL]);
    // Which side of the sheet stays is not stated by a shape that does not hold it.
    assert!(run(&split(omitted_wall("SHEET"), side(false))).is_err());
    // Without a named step, or with an id the shape gives to something else, nothing is proven.
    let unnamed = json!({"kind": "geometry", "tools": picks(open(), "SHEET"),
        "extend": {"kind": "off"}});
    for tool in [unnamed, omitted_wall("TOP2")] {
        let result = run_with(&split(tool, all()), &design(), |plan| {
            plan.input_topologies[0]["entity_names"]
                .as_array_mut()
                .unwrap()
                .push(json!({"entity": {"kind": "edge", "value": "e"}, "native": native("TOP2")}));
        });
        assert!(result.is_err(), "an unproven sheet was swept");
    }
}

#[test]
fn a_step_that_picks_by_an_unattributed_id_stops_a_split_by_an_omitted_sheet() {
    // The split names a face of the sheet, and the step between them names something by an id
    // of its own. That id can be the sheet's body, so the sheet may have been moved.
    let between = |target: Value| {
        let mut changed = design();
        let mut row = feature(
            5,
            "Move",
            json!({"kind": "native", "value": {"bodies": picks(target, "MOVED")}}),
        );
        row["id"] = json!("onshape:model:feature#5");
        changed["features"].as_array_mut().unwrap().push(row);
        changed["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .insert(
                4,
                json!({"kind": "feature", "value": "onshape:model:feature#5"}),
            );
        run_with(&split(omitted_wall("SHEET-FACE"), all()), &changed, |_| {})
    };
    let of = |step: &str| json!({"kind": "native", "value": {"within": {"kind": "feature", "value": step}}});
    let stop = between(open()).unwrap_err();
    assert!(stop.contains("may have changed"), "{stop}");
    // A pick that names another step is not the sheet; one that names the sheet's step is.
    assert!(between(of(BLOCK)).is_ok());
    assert!(between(of(WALL)).is_err());
}
