//! Synthetic text outlines, stated as the SolidWorks reader states them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::super::tests::{
    blind, design_only, extrude, feature, new_body, project, sketch_id, square_sketch,
};
use super::*;
use crate::Report;

fn line(a: P, b: P) -> Value {
    json!({"kind":"line","value":{"start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}}})
}

fn square(low: P, high: P) -> Vec<Value> {
    let corners = [low, (high.0, low.1), high, (low.0, high.1)];
    (0..4)
        .map(|k| line(corners[k], corners[(k + 1) % 4]))
        .collect()
}

/// A square of side 10 whose right side is a cubic spline of two spans. The spline reaches
/// u = 12.5; its poles reach u = 13.
fn round_letter() -> Vec<Value> {
    let mut ring = square((0.0, 0.0), (10.0, 10.0));
    let points: Vec<Value> = [(10., 0.), (12., 2.), (13., 5.), (12., 8.), (10., 10.)]
        .iter()
        .map(|(u, v)| json!({"u":u,"v":v}))
        .collect();
    ring[1] = json!({"kind":"nurbs","value":{"degree":3,"periodic":false,
        "knots":[0.,0.,0.,0.,1.,2.,2.,2.,2.],"poles":{"kind":"polynomial","points":points}}});
    ring
}

fn entity(id: &str, definition: Value, roles: Value) -> Value {
    json!({"id":format!("test:design:sketch-entity#{id}"),"sketch":sketch_id(1),
        "definition":definition,"roles":roles,"native_options":{},"source_settings":{}})
}

/// A text on a path and the curves of its outline.
fn outlined(id: &str, words: &str, loops: &[Vec<Value>]) -> Vec<Value> {
    let mut stated = entity(
        id,
        json!({"kind":"defined","value":{"form":{"kind":"native","value":"sldprt:text"}}}),
        json!([]),
    );
    stated["native_options"] = json!({"sldprt:text_content":
        {"kind":"text","value":{"kind":"literal","value":words}}});
    let of = stated["id"].clone();
    let mut out = vec![stated];
    for (ring, curves) in loops.iter().enumerate() {
        for (segment, curve) in curves.iter().enumerate() {
            out.push(entity(
                &format!("{id}:outline:{ring}:{segment}"),
                json!({"kind":"defined","value":{
                    "form":{"kind":"native","value":"sldprt:text_outline"},"solved":curve}}),
                json!([{"of":of,"role":{"kind":"native",
                    "value":format!("sldprt:text_outline:{ring}:{segment}")}}]),
            ));
        }
    }
    out
}

fn circle(id: &str, center: P, radius: f64) -> Value {
    entity(
        id,
        json!({"kind":"free","value":{"kind":"circle","value":{
            "center":{"u":center.0,"v":center.1},"radius":radius}}}),
        json!([]),
    )
}

fn letter_o() -> Vec<Vec<Value>> {
    vec![round_letter(), square((3.0, 3.0), (7.0, 7.0))]
}

/// The model rows and the report of a sketch and an extrude of it.
fn convert(entities: Vec<Value>, picks: Option<Value>) -> (Value, Report) {
    let (sketch, _) = square_sketch(1, 1);
    let mut pad = extrude(1, Some(blind(2.0)), new_body());
    if let Some(picks) = picks {
        pad["value"]["profile"]["picks"]["value"] = picks;
    }
    let mut ir = design_only(
        vec![
            feature(1, "Label", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Raised", pad),
        ],
        vec![(sketch, entities)],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    (
        crate::ir_wire::to_value(&ir).unwrap()["model"].clone(),
        report,
    )
}

/// The profile of the extrude.
fn profile(model: &Value) -> Value {
    let features = model["features"].as_array().unwrap();
    let raised = features.iter().find(|row| row["name"] == "Raised").unwrap();
    raised["definition"]["value"]["value"]["profile"]["value"].clone()
}

/// The curves of a loop in the sketch's table, by the part of their id after the `#`.
fn loop_names(model: &Value, index: &Value) -> Vec<String> {
    let at = usize::try_from(index.as_u64().unwrap()).unwrap();
    model["sketches"][0]["profiles"][at]
        .as_array()
        .unwrap()
        .iter()
        .map(|edge| {
            let id = edge["entity"].as_str().unwrap();
            id.split_once('#').unwrap().1.to_owned()
        })
        .collect()
}

/// The first curve of each region's outer loop, and of its holes.
fn regions(model: &Value) -> Vec<(String, Vec<String>)> {
    let profile = profile(model);
    let first = |index: &Value| loop_names(model, index)[0].clone();
    if profile["kind"] == "sketch_profiles" {
        return profile["value"]["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|index| (first(index), vec![]))
            .collect();
    }
    assert_eq!(profile["kind"], "sketch_regions", "{profile}");
    profile["value"]["regions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|region| {
            let holes = region["holes"].as_array().unwrap();
            (first(&region["outer"]), holes.iter().map(first).collect())
        })
        .collect()
}

/// Why the extrude is refused.
fn refusal(entities: Vec<Value>) -> String {
    let (_, report) = convert(entities, None);
    report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(super::super::super::CODE_FEATURE))
        .unwrap()
        .detail
        .clone()
}

fn own(name: &str) -> String {
    name.to_owned()
}

#[test]
fn a_letter_keeps_its_hole_and_stays_curves() {
    let (model, report) = convert(outlined("t", "O", &letter_o()), None);
    assert_eq!(
        regions(&model),
        [(own("t:outline:0:0"), vec![own("t:outline:1:0")])]
    );
    // The curves only: the text would be a second solid profile.
    assert_eq!(model["sketch_entities"].as_array().unwrap().len(), 8);
    assert_eq!(
        loop_names(&model, &json!(0)),
        [0, 1, 2, 3].map(|n| format!("t:outline:0:{n}"))
    );
    let note = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(super::super::super::CODE_TEXT_OUTLINE))
        .unwrap();
    assert!(note.detail.contains(r#"the text "O""#), "{}", note.detail);
}

#[test]
fn a_text_with_its_own_form_is_not_written_beside_its_outline() {
    let mut entities = outlined("t", "O", &letter_o());
    entities[0]["definition"]["value"]["form"] =
        json!({"kind":"text","value":{"text":{"content":"O"}}});
    entities[0]["native_options"] = json!({});
    let (model, _) = convert(entities, None);
    assert_eq!(regions(&model).len(), 1);
    assert_eq!(model["sketch_entities"].as_array().unwrap().len(), 8);
}

#[test]
fn two_letters_two_texts_and_a_circle_are_each_a_region() {
    let mut loops = letter_o();
    loops.push(square((20.0, 0.0), (25.0, 10.0)));
    let mut entities = outlined("a", "OI", &loops);
    entities.extend(outlined("b", "I", &[square((30.0, 0.0), (35.0, 10.0))]));
    entities.push(circle("c", (50.0, 0.0), 3.0));
    let (model, _) = convert(entities, None);
    assert_eq!(
        regions(&model),
        [
            (own("a:outline:0:0"), vec![own("a:outline:1:0")]),
            (own("a:outline:2:0"), vec![]),
            (own("b:outline:0:0"), vec![]),
            (own("c"), vec![]),
        ]
    );
}

#[test]
fn a_drawn_circle_around_a_letter_takes_the_letter_as_its_hole() {
    let mut entities = outlined("t", "O", &letter_o());
    entities.push(circle("c", (5.0, 5.0), 40.0));
    let (model, _) = convert(entities, None);
    assert_eq!(
        regions(&model),
        [
            (own("t:outline:1:0"), vec![]),
            (own("c"), vec![own("t:outline:0:0")]),
        ]
    );
}

#[test]
fn loops_that_cross_are_refused_and_name_the_text() {
    // One square crosses the straight side, the other only the bulge of the spline.
    for low in [(9.0, -5.0), (12.4, 4.0)] {
        let other = square(low, (20.0, 6.0));
        let reason = refusal(outlined("t", "OK", &[round_letter(), other]));
        assert!(
            reason.contains(r#"the outline of the text "OK" touches or crosses another"#),
            "{reason}"
        );
    }
    // Inside the box of the spline's poles, but clear of the spline.
    let beside = square((12.6, 4.0), (20.0, 6.0));
    let (model, _) = convert(outlined("t", "OK", &[round_letter(), beside]), None);
    assert_eq!(regions(&model).len(), 2);
    let bow_tie = [(0., 0.), (10., 10.), (0., 10.), (10., 0.)];
    let bow_tie: Vec<Value> = (0..4)
        .map(|k| line(bow_tie[k], bow_tie[(k + 1) % 4]))
        .collect();
    let reason = refusal(outlined("t", "X", &[bow_tie]));
    assert!(reason.contains("crosses itself"), "{reason}");
}

#[test]
fn an_outline_with_a_part_missing_is_refused_and_names_the_text() {
    let whole = || outlined("t", "O", &letter_o());
    let without = |at: usize| {
        let mut entities = whole();
        entities.remove(at);
        entities
    };
    let mut unnumbered = whole();
    unnumbered[2]["roles"][0]["role"]["value"] = json!("sldprt:text_outline:0");
    let mut twice = whole();
    twice[2]["roles"][0]["role"]["value"] = json!("sldprt:text_outline:0:0");
    let mut open = whole();
    open[1]["definition"]["value"]["solved"]["value"]["start"]["u"] = json!(0.01);
    let mut lost_loop = whole();
    lost_loop.drain(1..5);
    for (entities, why) in [
        (without(2), "has no segment 1"),
        // Without its last segment, a loop shows the gap as an open end.
        (without(4), "does not close"),
        (unnumbered, "has no loop and segment number"),
        (twice, "state segment 0 of loop 0"),
        (open, "does not close"),
        (lost_loop, "has no loop 0"),
    ] {
        let reason = refusal(entities);
        assert!(
            reason.contains(why) && reason.contains(r#"the text "O""#),
            "{reason}"
        );
    }
}

#[test]
fn a_picked_circle_leaves_the_outline_out() {
    let region = json!([{"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),
        "region":{"outer":[{"entity":"test:design:sketch-entity#c"}],"holes":[]}}}}]);
    let mut entities = outlined("t", "O", &letter_o());
    entities.push(circle("c", (50.0, 0.0), 3.0));
    let (model, _) = convert(entities, Some(region.clone()));
    assert_eq!(regions(&model), [(own("c"), vec![])]);
    // An outline that cannot be a profile does not stop a step that does not take it.
    let mut entities = outlined("t", "O", &letter_o());
    entities.remove(2);
    entities.push(circle("c", (50.0, 0.0), 3.0));
    let (model, _) = convert(entities, Some(region));
    assert_eq!(regions(&model), [(own("c"), vec![])]);
}

#[test]
fn what_the_whole_sketch_means_must_be_known() {
    let with = |extra: Value| {
        let mut entities = outlined("t", "O", &letter_o());
        entities.push(extra);
        entities
    };
    let mut unread = outlined("u", "Unread", &[]);
    let reason = refusal(with(unread.remove(0)));
    assert!(reason.contains(r#"the text "Unread""#), "{reason}");
    let mut path = entity(
        "path",
        json!({"kind":"free","value":line((0.0, -5.0), (30.0, -5.0))}),
        json!([]),
    );
    let reason = refusal(with(path.clone()));
    assert!(reason.contains("do not form closed loops"), "{reason}");
    path["construction"] = json!(true);
    let (model, _) = convert(with(path), None);
    assert_eq!(regions(&model).len(), 1);
}

#[test]
fn a_sketch_without_an_outline_does_not_change() {
    let (_, entities) = square_sketch(1, 1);
    let (model, _) = convert(entities, None);
    assert_eq!(
        profile(&model),
        json!({"kind":"sketch","value":sketch_id(1)})
    );
    let mut entities = outlined("t", "O", &[]);
    entities.push(circle("c", (50.0, 0.0), 3.0));
    let reason = refusal(entities);
    assert!(reason.contains("which states no position"), "{reason}");
}

#[test]
fn drawn_curves_of_every_supported_kind_become_exact_pieces() {
    let quarter = json!({"kind":"arc","center":{"u":1.,"v":2.},"radius":3.,
        "start_angle":-0.5,"end_angle":2.5});
    let oval = json!({"kind":"ellipse","center":{"u":1.,"v":2.},"major_angle":0.7,
        "major_radius":5.,"minor_radius":2.});
    for (geometry, on) in [
        (quarter, None),
        (oval, Some((0.7_f64.cos(), 0.7_f64.sin()))),
    ] {
        let run = pieces(&geometry).unwrap();
        for pair in run.windows(2) {
            assert!(near(pair[0].end, pair[1].start));
        }
        for piece in &run {
            let (u, v) = (piece.end.0 - 1.0, piece.end.1 - 2.0);
            let radius = match on {
                None => u.hypot(v) / 3.0,
                Some((cos, sin)) => ((u * cos + v * sin) / 5.0).hypot((v * cos - u * sin) / 2.0),
            };
            assert!((radius - 1.0).abs() < 1e-12, "{radius}");
        }
    }
}
