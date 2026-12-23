#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::json;

use super::super::review::members;
use super::*;

const CODE: &str = "onshape/sketch.solution-unread";
const FIXTURE: &[u8] =
    include_bytes!("../../../tests/fixtures/onshape-plate-fillet.onshape-bundle");
const FEATURES: &str = "partstudios/studio/features.json";
const SKETCHES: &str = "partstudios/studio/sketches.json";

fn point(id: &str, x: f64, y: f64) -> Value {
    json!({"sketchEntityType":"skPoint","sketchEntityId":id,"position2d":{"x":x,"y":y}})
}

fn segment(shape: &str, start: f64, end: f64, geometry: &Value) -> Value {
    json!({"sketchEntityType":shape,"sketchEntityId":"curve","startPointId":"curve.start",
        "endPointId":"curve.end","startParameter":start,"endParameter":end,"geometry":geometry})
}

fn listed_segment(start: f64, end: f64, geometry: &Value) -> Value {
    json!({"btType":"BTMSketchCurveSegment-155","entityId":"curve","startPointId":"curve.start",
        "endPointId":"curve.end","startParam":start,"endParam":end,"isConstruction":true,
        "geometry":geometry})
}

fn circle(radius: f64) -> Value {
    json!({"btType":"BTMSketchCurve-4","entityId":"curve","centerId":"curve.center",
        "isConstruction":true,"geometry":{"btType":"BTCurveGeometryCircle-115","clockwise":false,
        "radius":radius,"xCenter":0.0,"yCenter":0.004,"xDir":1.0,"yDir":0.0}})
}

fn solved_circle(radius: f64) -> Value {
    json!({"sketchEntityType":"skCircle","sketchEntityId":"curve",
        "geometry":{"clockWise":false,"center2d":{"x":0.001,"y":0.003},"radius":radius}})
}

fn applied(listed: &Value, solved: &[Value], suppressed: bool) -> (Value, Report) {
    let mut history = json!({"features":[{"btType":"BTMSketch-151","featureId":"sketch",
        "suppressed":suppressed,"entities":[listed]}]});
    let response = json!({"sketches":[{"featureId":"sketch","entities":solved}]});
    let mut report = Report::default();
    apply(&mut history, &response, &mut report);
    (history["features"][0]["entities"][0].clone(), report)
}

fn close(value: &Value, expected: f64) -> bool {
    (value.as_f64().unwrap() - expected).abs() < 1e-12
}

fn unread(report: &Report) -> Vec<&str> {
    report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(CODE))
        .map(|loss| loss.detail.as_str())
        .collect()
}

#[test]
fn a_circle_takes_the_solved_center_and_radius_and_keeps_its_role() {
    for listed in [0.0, 0.012] {
        let (entity, report) = applied(&circle(listed), &[solved_circle(0.002)], false);
        assert!(close(&entity["geometry"]["radius"], 0.002));
        assert!(close(&entity["geometry"]["xCenter"], 0.001));
        assert!(close(&entity["geometry"]["yCenter"], 0.003));
        assert_eq!(entity["isConstruction"], true);
        assert!(unread(&report).is_empty());
    }
}

#[test]
fn a_line_and_a_point_take_the_solved_position() {
    let line = json!({"btType":"BTCurveGeometryLine-117","pntX":0.0,"pntY":0.0,"dirX":1.0});
    let solved = json!({"position2d":{"x":0.001,"y":0.002},"direction2d":{"x":0.0,"y":1.0}});
    let (entity, _) = applied(
        &listed_segment(0.0, 0.02, &line),
        &[segment("skLineSegment", -0.01, 0.03, &solved)],
        false,
    );
    let geometry = &entity["geometry"];
    assert!(close(&geometry["pntX"], 0.001) && close(&geometry["pntY"], 0.002));
    assert!(close(&geometry["dirX"], 0.0) && close(&geometry["dirY"], 1.0));
    assert!(close(&entity["startParam"], -0.01) && close(&entity["endParam"], 0.03));

    let listed = json!({"btType":"BTMSketchPoint-158","entityId":"curve","x":0.0});
    let (entity, _) = applied(&listed, &[point("curve", 0.004, -0.005)], false);
    assert!(close(&entity["x"], 0.004) && close(&entity["y"], -0.005));
}

#[test]
fn an_arc_takes_its_angles_from_the_solved_ends_in_both_senses() {
    for clockwise in [false, true] {
        let sense = if clockwise { -1.0 } else { 1.0 };
        let axis = PI / 2.0;
        let angles = [200.0_f64, 430.0].map(f64::to_radians);
        let [[ax, ay], [bx, by]] = angles.map(|angle| {
            let angle = axis + sense * angle;
            [0.01 + 0.005 * angle.cos(), 0.02 + 0.005 * angle.sin()]
        });
        let listed = json!({"btType":"BTCurveGeometryCircle-115","clockwise":clockwise,
            "radius":0.004,"xCenter":0.0,"yCenter":0.0,"xDir":0.0,"yDir":1.0});
        let solved = json!({"center2d":{"x":0.01,"y":0.02},"radius":0.005,"clockWise":clockwise});
        let (entity, report) = applied(
            &listed_segment(190.0_f64.to_radians(), 400.0_f64.to_radians(), &listed),
            &[
                point("curve.start", ax, ay),
                point("curve.end", bx, by),
                // The solved parameters count from another axis.
                segment("skArc", 0.0, angles[1] - angles[0], &solved),
            ],
            false,
        );
        assert!(close(&entity["startParam"], angles[0]), "{entity}");
        assert!(close(&entity["endParam"], angles[1]), "{entity}");
        assert!(close(&entity["geometry"]["radius"], 0.005));
        assert!(unread(&report).is_empty());
    }
}

#[test]
fn an_elliptical_arc_moves_only_while_the_listed_radii_reach_its_solved_ends() {
    for (minor, moves) in [(0.002, true), (0.0025, false)] {
        let listed = json!({"btType":"BTCurveGeometryEllipse-1189","clockwise":false,
            "radius":0.004,"minorRadius":minor,"xCenter":0.0,"yCenter":0.0,"xDir":1.0});
        let listed = listed_segment(0.0, 1.0, &listed);
        let solved = json!({"center2d":{"x":0.01,"y":0.02},"majorAxis2d":{"x":1.0,"y":0.0}});
        let (entity, report) = applied(
            &listed,
            &[
                point("curve.start", 0.014, 0.02),
                point("curve.end", 0.01, 0.022),
                segment("skEllipticalArc", 0.0, PI / 2.0, &solved),
            ],
            false,
        );
        if moves {
            assert!(close(&entity["geometry"]["xCenter"], 0.01));
            assert!(close(&entity["endParam"], PI / 2.0));
        } else {
            assert_eq!(entity, listed);
        }
        assert_eq!(unread(&report).len(), usize::from(!moves));
    }
}

#[test]
fn a_spline_whose_solved_end_moved_keeps_its_control_points_and_is_named() {
    for (end, moved) in [(0.01, false), (0.011, true)] {
        let listed = json!({"btType":"BTCurveGeometrySpline-118",
            "controlPoints":[0.0,0.0,0.005,0.004,0.01,0.0]});
        let listed = listed_segment(0.0, 1.0, &listed);
        let (entity, report) = applied(
            &listed,
            &[
                point("curve.start", 0.0, 0.0),
                point("curve.end", end, 0.0),
                segment("skSplineSegment", 0.0, 1.0, &Value::Null),
            ],
            false,
        );
        assert_eq!(entity, listed);
        assert_eq!(unread(&report).len(), usize::from(moved));
    }
}

#[test]
fn an_entity_without_a_usable_solution_is_named_unless_its_sketch_is_suppressed() {
    let listed = circle(0.012);
    for solved in [
        vec![],
        vec![solved_circle(0.002), solved_circle(0.003)],
        vec![solved_circle(0.0)],
        vec![point("curve", 0.0, 0.0)],
        vec![json!({"sketchEntityType":"skCircle","sketchEntityId":"curve","geometry":{}})],
    ] {
        for suppressed in [false, true] {
            let (entity, report) = applied(&listed, &solved, suppressed);
            assert_eq!(entity, listed);
            let named = unread(&report);
            assert_eq!(named.len(), usize::from(!suppressed), "{solved:?}");
            assert!(named.iter().all(|detail| detail.contains("for curve.")));
        }
    }
}

#[test]
fn a_sketch_that_was_not_solved_again_keeps_every_stored_digit() {
    let mut solved = solved_circle(0.012 + 1e-13);
    solved["geometry"]["center2d"] = json!({"x":1e-14,"y":0.004});
    let (entity, report) = applied(&circle(0.012), &[solved], false);
    assert_eq!(entity, circle(0.012));
    assert!(unread(&report).is_empty());
}

fn with_member(bytes: &[u8], path: &str, value: &Value) -> Vec<u8> {
    members(bytes, |members| {
        members.insert(path.into(), serde_json::to_vec(value).unwrap());
    })
}

/// The sketch curves that Dutchman's own reader states for `bytes`.
fn curves(bytes: &[u8]) -> (Vec<Value>, Report) {
    let mut report = Report::default();
    let model = crate::decode::read_onshape_in_tree(
        std::path::Path::new("synthetic.onshape-bundle"),
        bytes,
        &mut report,
    )
    .unwrap();
    let wire = crate::ir_wire::to_value(&model.ir).unwrap();
    let curves = wire["model"]["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entity| entity["geometry"].clone())
        .collect();
    (curves, report)
}

#[test]
fn a_bundle_converts_with_the_sizes_of_its_solved_sketch() {
    let mut features = Value::Null;
    members(FIXTURE, |members| {
        features = serde_json::from_slice(&members[FEATURES]).unwrap();
    });
    // The listed circle was never given a size: the variable that sizes it came later.
    let sketch = &mut features["features"][0];
    sketch["entities"].as_array_mut().unwrap().push(circle(0.0));
    let mut rows: Vec<Value> = sketch["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entity| entity["btType"] == "BTMSketchCurveSegment-155")
        .map(|entity| {
            let line = &entity["geometry"];
            // The plate grew by half.
            let grown = |value: &Value| value.as_f64().unwrap() * 1.5;
            json!({"sketchEntityType":"skLineSegment","sketchEntityId":entity["entityId"],
                "startParameter":grown(&entity["startParam"]),
                "endParameter":grown(&entity["endParam"]),
                "geometry":{"position2d":{"x":grown(&line["pntX"]),"y":grown(&line["pntY"])},
                    "direction2d":{"x":line["dirX"],"y":line["dirY"]}}})
        })
        .collect();
    rows.push(solved_circle(0.002));
    let native = sketch["featureId"].clone();
    let bundle = with_member(FIXTURE, FEATURES, &features);
    let solution = |rows: &[Value]| json!({"sketches":[{"featureId":native,"entities":rows}]});

    let (solved, report) = curves(&with_member(&bundle, SKETCHES, &solution(&rows)));
    let line = solved.iter().find(|curve| curve["kind"] == "line").unwrap();
    assert!((line["end"]["u"].as_f64().unwrap() - 30.0).abs() < 1e-9);
    let circle = solved.iter().find(|curve| curve["kind"] == "circle");
    assert!((circle.unwrap()["radius"].as_f64().unwrap() - 2.0).abs() < 1e-9);
    assert!(unread(&report).is_empty());

    // Without its solved row the first line keeps the listed size, and the report names it.
    let id = rows.remove(0)["sketchEntityId"].clone();
    let (partial, report) = curves(&with_member(&bundle, SKETCHES, &solution(&rows)));
    // The other lines grew, so the listed one no longer meets them: the sketch is stopped.
    assert!(partial.iter().all(|curve| curve["kind"] != "line"));
    assert!(report.losses().iter().any(|loss| loss
        .detail
        .contains("the solved sketch differs from the drawn one")));
    let named = unread(&report);
    assert_eq!(named.len(), 1);
    assert!(named[0].contains(&format!("for {}.", id.as_str().unwrap())));
}

fn stops(entities: &[Value], solved: &[Value]) -> Option<String> {
    let mut history = json!({"features":[{"btType":"BTMSketch-151","featureId":"sketch",
        "entities":entities}]});
    let response = json!({"sketches":[{"featureId":"sketch","entities":solved}]});
    apply(&mut history, &response, &mut Report::default()).remove("sketch")
}

#[test]
fn an_arc_whose_solved_sweep_contradicts_its_solved_ends_stops_its_sketch() {
    let listed = json!({"btType":"BTCurveGeometryCircle-115","clockwise":false,
        "radius":0.0025,"xCenter":0.001,"yCenter":0.002,"xDir":1.0,"yDir":0.0});
    let solved = json!({"center2d":{"x":0.001,"y":0.002},"radius":0.005,"clockWise":false});
    for (sweep, stopped) in [(PI / 2.0, false), (1.0, true)] {
        let reason = stops(
            &[listed_segment(0.0, PI / 2.0, &listed)],
            &[
                point("curve.start", 0.006, 0.002),
                point("curve.end", 0.001, 0.007),
                segment("skArc", 0.0, sweep, &solved),
            ],
        );
        assert_eq!(reason.is_some(), stopped, "{reason:?}");
        assert!(reason.is_none_or(|reason| reason.contains("sweep")));
    }
}

#[test]
fn a_moved_sketch_that_cannot_be_read_whole_is_stopped_not_mixed() {
    let oval = json!({"btType":"BTMSketchCurve-4","entityId":"oval",
        "geometry":{"btType":"BTCurveGeometryEllipse-1189","radius":0.01,
        "minorRadius":0.005,"xDir":1.0,"yDir":0.0,"xCenter":0.0,"yCenter":0.0}});
    // Beside a circle that did not move, the listed oval stays.
    let mut same = solved_circle(0.012);
    same["geometry"]["center2d"] = json!({"x":0.0,"y":0.004});
    assert_eq!(stops(&[oval.clone(), circle(0.012)], &[same]), None);
    let reason = stops(&[oval, circle(0.012)], &[solved_circle(0.002)]);
    assert!(reason.is_some_and(|reason| reason.contains("oval")));
}

#[test]
fn a_sketch_or_entity_solved_twice_is_stopped() {
    let twice = [solved_circle(0.002), solved_circle(0.002)];
    let reason = stops(&[circle(0.012)], &twice);
    assert!(reason.is_some_and(|reason| reason.contains("more than once")));

    let row = json!({"featureId":"sketch","entities":[solved_circle(0.002)]});
    let mut history = json!({"features":[{"btType":"BTMSketch-151","featureId":"sketch",
        "entities":[circle(0.012)]}]});
    let response = json!({"sketches":[row, row]});
    let stopped = apply(&mut history, &response, &mut Report::default());
    assert!(stopped["sketch"].contains("more than once"));
}
