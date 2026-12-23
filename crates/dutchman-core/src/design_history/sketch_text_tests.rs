#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::super::super::tests::{
    blind, design_only, extrude, feature, new_body, sketch_id, square_sketch, whole_sketch,
};
use super::*;
use crate::{Report, Severity};

const TEXT: &str = "test:design:sketch-entity#text";

fn literal(value: impl Into<Value>) -> Value {
    json!({"kind": "literal", "value": value.into()})
}

fn entity(id: &str, definition: Value) -> Value {
    json!({"id": id, "sketch": sketch_id(1), "definition": definition, "roles": [],
        "construction": false, "native_options": {}, "source_settings": {}})
}

fn full() -> Value {
    json!({"content": "Ab", "font": "Any", "height": literal(4.0), "angle": literal(0.5)})
}

/// A text of the first sketch and the point that anchors it.
fn stated(content: Value) -> Vec<Value> {
    let form = json!({"kind": "text", "value": {"text": content}});
    let mut anchor = entity(
        "test:design:sketch-entity#anchor",
        json!({"kind": "free", "value": {"kind": "point", "value": {"u": 1.0, "v": 2.0}}}),
    );
    anchor["construction"] = json!(true);
    anchor["roles"] = json!([{"of": TEXT, "role": {"kind": "anchor"}}]);
    vec![
        entity(TEXT, json!({"kind": "defined", "value": {"form": form}})),
        anchor,
    ]
}

fn design(entities: Vec<Value>) -> Value {
    let (sketch, _) = square_sketch(1, 1);
    json!({"sketches": [sketch], "sketch_entities": entities})
}

fn text_rows(design: &Value) -> Vec<Value> {
    let (_, rows, _) = Sketches::new(design).build(&sketch_id(1)).unwrap();
    rows.into_iter()
        .filter(|row| row["geometry"]["kind"] == "text")
        .collect()
}

fn left_out(design: &Value) -> String {
    assert!(text_rows(design).is_empty());
    let sketches = Sketches::new(design);
    let mut texts = sketches.texts(&sketch_id(1));
    assert_eq!(texts.len(), 1);
    let Fate::LeftOut(reason) = texts.pop().unwrap().1 else {
        panic!("the text is written")
    };
    // A step that takes the letters is refused for the same reason.
    let refusal = whole(design).unwrap_err();
    assert!(
        refusal.contains(TEXT) && refusal.contains(&reason),
        "{refusal}"
    );
    reason
}

fn whole(design: &Value) -> Result<Value, String> {
    Sketches::new(design).profile_selection(&whole_sketch(1), &sketch_id(1))
}

#[test]
fn a_text_with_every_field_becomes_the_row_the_writer_reads() {
    let mut content = full();
    content["width_factor"] = literal(0.8);
    content["horizontal"] = json!({"kind": "center"});
    content["vertical"] = json!({"kind": "end"});
    let mut entities = stated(content);
    entities[0]["native_options"] =
        json!({"test:font_weight": {"kind": "integer", "value": literal(700)}});
    let rows = text_rows(&design(entities));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], TEXT);
    assert_eq!(rows[0]["construction"], false);
    assert_eq!(
        rows[0]["geometry"],
        json!({"kind": "text", "text": "Ab", "font_family": "Any", "font_weight": 700.0,
            "height": 4.0, "width_factor": 0.8,
            "placement": {"anchor": {"u": 1.0, "v": 2.0}, "rotation": 0.5},
            "horizontal_alignment": {"kind": "center"}, "vertical_alignment": {"kind": "top"}})
    );
    // A text that states no angle or alignment runs along the sketch's x axis.
    let mut plain = full();
    plain.as_object_mut().unwrap().remove("angle");
    let rows = text_rows(&design(stated(plain)));
    assert_eq!(rows[0]["geometry"]["placement"]["rotation"], 0.0);
    assert!(rows[0]["geometry"].get("vertical_alignment").is_none());
}

#[test]
fn a_missing_field_is_named_and_nothing_is_guessed() {
    for (key, reason) in [
        ("content", "states no content"),
        ("font", "states no font"),
        ("height", "states no height"),
    ] {
        let mut content = full();
        content.as_object_mut().unwrap().remove(key);
        assert_eq!(left_out(&design(stated(content))), reason);
    }
    let mut entities = stated(full());
    let anchor = entities.pop().unwrap();
    assert_eq!(left_out(&design(entities.clone())), "states no position");
    // Two positions leave none.
    let mut other = anchor.clone();
    other["id"] = json!("test:design:sketch-entity#other");
    entities.extend([anchor, other]);
    assert_eq!(left_out(&design(entities)), "states no position");
    let mut blank = full();
    blank["font"] = json!(" ");
    assert_eq!(left_out(&design(stated(blank))), "states no font");
}

#[test]
fn a_native_text_names_what_it_does_not_state() {
    let native = |options: Value| {
        let mut entity = entity(
            TEXT,
            json!({"kind": "defined", "value": {"form": {"kind": "native", "value": "sldprt:text"}}}),
        );
        entity["native_options"] = options;
        design(vec![entity])
    };
    let content = json!({"sldprt:text_content": {"kind": "text", "value": literal("Ab")}});
    assert_eq!(left_out(&native(content)), "states no position");
    let blank = json!({"sldprt:text_content": {"kind": "blank", "value": " "}});
    assert_eq!(left_out(&native(blank)), "states no content");
}

#[test]
fn a_height_bound_to_a_parameter_uses_its_one_stored_number() {
    let mut content = full();
    content["height"] = json!({"kind": "parameter", "value": "p"});
    let mut design = design(stated(content));
    assert_eq!(left_out(&design), "states no height");
    let parameter = json!({"id": "p", "value": {"kind": "number", "value": 3.0}});
    design["parameters"] = json!([parameter]);
    assert_eq!(text_rows(&design)[0]["geometry"]["height"], 3.0);
    design["parameters"] = json!([parameter, parameter]);
    assert_eq!(left_out(&design), "states no height");
}

#[test]
fn a_nominal_height_is_written_with_a_note_but_no_step_takes_it() {
    let mut content = full();
    content.as_object_mut().unwrap().remove("height");
    let mut entities = stated(content);
    entities[0]["native_options"] =
        json!({"test:text_height": {"kind": "length", "value": literal(4.0)}});
    let design = design(entities);
    assert_eq!(text_rows(&design)[0]["geometry"]["height"], 4.0);
    assert!(whole(&design).unwrap_err().contains("nominal height"));
}

#[test]
fn a_step_takes_letters_only_when_they_are_all_its_sketch_draws() {
    let only = design(stated(full()));
    let picked = whole_sketch(1);
    assert_eq!(whole(&only).unwrap(), picked);
    // Picking the text itself is the same step.
    let text_pick = json!({"at": {"kind": "input"}, "picks": {"kind": "named",
        "value": [{"target": {"kind": "sketch_entity", "value": TEXT}}]}});
    let select =
        |design: &Value| Sketches::new(design).profile_selection(&text_pick, &sketch_id(1));
    assert_eq!(select(&only).unwrap(), picked);

    let (_, mut entities) = square_sketch(1, 1);
    entities.extend(stated(full()));
    let mixed = design(entities);
    assert!(whole(&mixed)
        .unwrap_err()
        .contains("together with other curves"));
    assert!(select(&mixed).unwrap_err().contains("not everything"));

    for (key, value, why) in [
        ("width_factor", literal(0.8), "width scaling"),
        ("tracking", literal(0.1), "letter spacing"),
        ("oblique", literal(0.1), "slant"),
        ("filled", literal(false), "without an inside"),
    ] {
        let mut content = full();
        content[key] = value;
        assert!(whole(&design(stated(content))).unwrap_err().contains(why));
    }
}

#[test]
fn a_region_picked_beside_a_text_is_unchanged() {
    let (_, square) = square_sketch(1, 1);
    let boundary: Vec<Value> = square
        .iter()
        .map(|edge| json!({"entity": edge["id"], "reversed": false}))
        .collect();
    let pick = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{"target":
        {"kind": "sketch_region", "value": {"sketch": sketch_id(1),
            "region": {"outer": boundary, "holes": []}}}}]}});
    let select = |entities: Vec<Value>| {
        let mut design = design(entities);
        design["features"] = json!([{"definition": {"operation":
            {"kind": "extrude", "value": {"profile": pick}}}}]);
        let sketches = Sketches::new(&design);
        let selection = sketches.profile_selection(&pick, &sketch_id(1)).unwrap();
        sketches.selected(&selection, &sketch_id(1))
    };
    let mut beside = square.clone();
    beside.extend(stated(full()));
    let picked = select(beside);
    assert_eq!(picked["value"]["regions"][0]["outer"], 0);
    assert_eq!(picked, select(square));
}

#[test]
fn a_block_instance_stays_refused() {
    let block = entity(
        "test:design:sketch-entity#block",
        json!({"kind": "defined", "value": {"form": {"kind": "block_instance",
            "value": {"block": sketch_id(9)}}}}),
    );
    let design = design(vec![block]);
    let reason = Sketches::new(&design).build(&sketch_id(1)).unwrap_err();
    assert!(reason.contains("block definition is missing"), "{reason}");
}

#[test]
fn a_native_pick_beside_an_unwritten_text_is_refused() {
    let pick = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{"target":
        {"kind": "native", "value": {"value": {"kind": "text", "value": "region"}}}}]}});
    let selected = |content: Value| {
        let (_, mut entities) = square_sketch(1, 1);
        entities.extend(stated(content));
        Sketches::new(&design(entities)).selected(&pick, &sketch_id(1))
    };
    // A written text is refused by the writer, which sees it in the sketch.
    assert_eq!(selected(full())["kind"], "sketch_selection");
    let mut content = full();
    content.as_object_mut().unwrap().remove("font");
    let region = &selected(content)["value"]["regions"][0];
    assert_eq!(region["kind"], "unresolved");
    assert!(region["reason"]
        .as_str()
        .unwrap()
        .contains("could be the letters"));
}

/// Two loops of straight curves, as a source draws the letters of one text.
fn drawn() -> Vec<Value> {
    let mut entities = stated(full());
    for (ring, (low, high)) in [(0.0, 9.0), (3.0, 6.0)].into_iter().enumerate() {
        let corners = [[low, low], [high, low], [high, high], [low, high]];
        for step in 0..4 {
            let (a, b): ([f64; 2], [f64; 2]) = (corners[step], corners[(step + 1) % 4]);
            let mut row = entity(
                &format!("test:design:sketch-entity#{ring}-{step}"),
                json!({"kind": "defined", "value": {
                    "form": {"kind": "native", "value": "test:text_outline"},
                    "solved": {"kind": "line", "value": {"start": {"u": a[0], "v": a[1]},
                        "end": {"u": b[0], "v": b[1]}}}}}),
            );
            row["roles"] = json!([{"of": TEXT, "role": {"kind": "native",
                "value": format!("test:text_outline:{ring}:{step}")}}]);
            entities.push(row);
        }
    }
    entities
}

#[test]
fn letters_the_source_draws_replace_the_text_loop_by_loop() {
    let complete = design(drawn());
    assert!(text_rows(&complete).is_empty());
    assert!(matches!(
        Sketches::new(&complete).texts(&sketch_id(1))[0].1,
        Fate::Drawn
    ));
    assert_eq!(whole(&complete).unwrap(), whole_sketch(1));
    let (row, rows, _) = Sketches::new(&complete).build(&sketch_id(1)).unwrap();
    assert_eq!(rows.len(), 9);
    assert_eq!(row["letter_loops"], true);
    let loops = row["profiles"].as_array().unwrap();
    assert_eq!(loops.len(), 2);
    assert_eq!(loops[1][3]["entity"], "test:design:sketch-entity#1-3");

    // A curve that is missing in the middle of a loop, or another curve beside the letters.
    let mut gap = drawn();
    gap.remove(4);
    let mut beside = drawn();
    beside.extend(square_sketch(1, 1).1);
    for entities in [gap, beside] {
        let design = design(entities);
        assert!(whole(&design).unwrap_err().contains("drawn letters"));
        let (row, _, _) = Sketches::new(&design).build(&sketch_id(1)).unwrap();
        assert!(row.get("letter_loops").is_none());
    }
}

/// The history of one extrude of the first sketch, holding `entities`.
fn history(entities: Vec<Value>) -> (usize, Value, Report) {
    let (sketch, _) = square_sketch(1, 1);
    let ir = design_only(
        vec![feature(
            1,
            "Raised",
            extrude(1, Some(blind(2.0)), new_body()),
        )],
        vec![(sketch, entities)],
        None,
    );
    let mut report = Report::default();
    let (_, written) = super::super::super::project(&ir, &mut report).unwrap();
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    (written.unprojected, wire["model"].clone(), report)
}

#[test]
fn a_history_keeps_an_extruded_text_and_stops_at_one_without_a_font() {
    let (unprojected, model, report) = history(stated(full()));
    assert_eq!(unprojected, 0, "{:?}", report.losses());
    let texts = model["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["geometry"]["kind"] == "text")
        .count();
    assert_eq!(texts, 1);

    let mut content = full();
    content.as_object_mut().unwrap().remove("font");
    let (unprojected, _, report) = history(stated(content));
    assert_eq!(unprojected, 1);
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.severity == Severity::Degraded
            && loss
                .detail
                .contains("states no font, so its letters are left out")));

    // A sketch without a text says nothing about one.
    let (unprojected, _, report) = history(square_sketch(1, 1).1);
    assert_eq!(unprojected, 0);
    assert!(report
        .losses()
        .iter()
        .all(|loss| !loss.detail.contains("text")));
}
