//! Synthetic solids with one wrong copy of an edge, or with too little left to prove which copy
//! is wrong.

use cadmpeg_core::decode::DecodeDepth;
use cadmpeg_ir::examples::unit_cube;
use cadmpeg_ir::geometry::analytic::{CircleCurve, CylinderSurface, LineCurve, PlaneSurface};
use cadmpeg_ir::geometry::nurbs::{NurbsCurve, NurbsPoles3};
use cadmpeg_ir::geometry::pcurve::{LinePcurve, Pcurve, PcurveGeometry, PcurveMetadata};
use cadmpeg_ir::geometry::{CurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry};
use cadmpeg_ir::ids::{CoedgeId, DeclaredMeasureId, PcurveId};
use cadmpeg_ir::math::{Point2, Vector3};
use cadmpeg_ir::topology::{
    CoedgeUseCurve, Face, FaceLoops, IncreasingParameterInterval, Loop, LoopBoundary, LoopRing,
    ParameterInterval, PcurveUse,
};

use super::*;
use crate::decode::{policy, validate_decoded};
use crate::Error;

const EDGE: &str = "synthetic:cube:edge#0";
/// The two uses of `EDGE`: along it on the front face, against it on the bottom face.
const FRONT: &str = "synthetic:cube:coedge#front:0";
const BOTTOM: &str = "synthetic:cube:coedge#bottom:0";

fn id<T>(text: impl Into<String>) -> T
where
    T: TryFrom<String>,
    T::Error: std::fmt::Debug,
{
    T::try_from(text.into()).unwrap()
}

fn edge<'a>(ir: &'a mut CadIr, name: &str) -> &'a mut Edge {
    let edges = &mut ir.geometry.edges;
    edges
        .iter_mut()
        .find(|row| row.id.as_str() == name)
        .unwrap()
}

fn coedge<'a>(ir: &'a mut CadIr, name: &str) -> &'a mut Coedge {
    let coedges = &mut ir.geometry.coedges;
    coedges
        .iter_mut()
        .find(|row| row.id.as_str() == name)
        .unwrap()
}

fn line(origin: Point3, direction: Vector3) -> CurveGeometry {
    CurveGeometry::Solved(SolvedCurveGeometry::Line(
        LineCurve::try_new(origin, direction).unwrap(),
    ))
}

fn new_curve(name: &str, geometry: CurveGeometry) -> Curve {
    Curve {
        id: id(name),
        geometry,
        parameter_range: None,
        source_object: None,
    }
}

/// Give a use a straight curve on its face from `from` to `to`, over [0, 10]. The interval runs
/// as the use does, so `from` is where the use starts.
fn add_pcurve(ir: &mut CadIr, at: &str, from: [f64; 2], to: [f64; 2]) {
    let pcurve: PcurveId = id(at.replace("coedge", "pcurve"));
    ir.geometry.pcurves.push(Pcurve {
        id: pcurve.clone(),
        geometry: PcurveGeometry::Line(
            LinePcurve::try_new(
                Point2::new(from[0], from[1]),
                Point2::new((to[0] - from[0]) / 10.0, (to[1] - from[1]) / 10.0),
            )
            .unwrap(),
        ),
        metadata: PcurveMetadata::default(),
    });
    coedge(ir, at).pcurves.push(PcurveUse {
        pcurve,
        isoparametric: None,
        parameter_range: Some(
            cadmpeg_ir::geometry::procedural_curves::DirectedParameterRange::new([0.0, 10.0])
                .unwrap(),
        ),
    });
    ir.finalize();
}

/// Give a use on a planar face a curve that runs along its edge as the use does, `off` mm beside
/// it.
fn add_face_curve(ir: &mut CadIr, at: &str, off: f64) {
    let ([from, to], sense) = {
        let policy = policy();
        let arena = DecodeArena::new();
        let ctx = DecodeContext::for_loaded_input(&arena, &policy, 0).unwrap();
        let lookup = Lookup::new(ir);
        let row = &ir.geometry.coedges[lookup.coedges[at]];
        let edge = &ir.geometry.edges[lookup.edges[row.edge.as_str()]];
        let surface = &lookup.face(row).unwrap().surface;
        let point = |u, v| {
            model_surface_point_by_id(
                EvaluationAdmission::Decode(&ctx),
                &lookup.index,
                surface,
                u,
                v,
            )
            .unwrap()
            .get()
        };
        let (origin, u, v) = (point(0.0, 0.0), point(1.0, 0.0), point(0.0, 1.0));
        let along = |p: Point3, axis: Point3| {
            (p.x - origin.x) * (axis.x - origin.x)
                + (p.y - origin.y) * (axis.y - origin.y)
                + (p.z - origin.z) * (axis.z - origin.z)
        };
        let ends = Ends::of(&lookup, edge, None).unwrap();
        (
            [ends.start, ends.end].map(|p| [along(p, u), along(p, v)]),
            row.sense,
        )
    };
    // A quarter turn of the edge's unit direction, so the whole curve lies `off` beside the edge.
    let beside = [
        -(to[1] - from[1]) / 10.0 * off,
        (to[0] - from[0]) / 10.0 * off,
    ];
    let [start, end] = [from, to].map(|p| [p[0] + beside[0], p[1] + beside[1]]);
    match sense {
        Sense::Forward => add_pcurve(ir, at, start, end),
        Sense::Reversed => add_pcurve(ir, at, end, start),
    }
}

/// Give the front use of `EDGE` its own 3D curve, `off` mm above the edge.
fn add_use_curve(ir: &mut CadIr, off: f64) {
    let curve = new_curve(
        "synthetic:cube:curve#use",
        line(Point3::new(0.0, 0.0, off), Vector3::new(1.0, 0.0, 0.0)),
    );
    coedge(ir, FRONT).use_curve = Some(CoedgeUseCurve {
        curve: curve.id.clone(),
        parameter_range: ParameterInterval::new([0.0, 10.0]).unwrap(),
    });
    ir.geometry.curves.push(curve);
    ir.finalize();
}

/// Move the 3D curve of `EDGE` up by `off` mm.
fn move_curve(ir: &mut CadIr, off: f64) {
    let curves = &mut ir.geometry.curves;
    let curve = curves
        .iter_mut()
        .find(|row| row.id.as_str() == "synthetic:cube:curve#0")
        .unwrap();
    curve.geometry = line(Point3::new(0.0, 0.0, off), Vector3::new(1.0, 0.0, 0.0));
}

/// State `EDGE` against its bounded curve, with no range of its own.
fn turn_edge(ir: &mut CadIr) {
    let curve = {
        let curves = &mut ir.geometry.curves;
        let curve = curves
            .iter_mut()
            .find(|row| row.id.as_str() == "synthetic:cube:curve#0")
            .unwrap();
        curve.parameter_range = IncreasingParameterInterval::new([0.0, 10.0]);
        curve.id.clone()
    };
    let row = edge(ir, EDGE);
    row.carrier = EdgeCarrier::Curve(curve);
    flip(ir);
}

fn flip(ir: &mut CadIr) {
    let row = edge(ir, EDGE);
    let ends = row.ends.take().unwrap();
    row.ends = Some(EdgeEnds::new(ends.end, ends.start));
    for name in [FRONT, BOTTOM] {
        let row = coedge(ir, name);
        row.sense = match row.sense {
            Sense::Forward => Sense::Reversed,
            Sense::Reversed => Sense::Forward,
        };
    }
}

fn findings(ir: &CadIr) -> Vec<Finding> {
    let policy = policy();
    let arena = DecodeArena::new();
    let ctx = DecodeContext::for_loaded_input(&arena, &policy, 0).unwrap();
    validate_neutral_for_decode(&ctx, ir).unwrap().findings
}

fn errors(ir: &CadIr) -> Vec<Finding> {
    findings(ir)
        .into_iter()
        .filter(|finding| finding.severity >= CadmpegSeverity::Error)
        .collect()
}

fn rules(ir: &CadIr) -> Vec<String> {
    errors(ir)
        .iter()
        .map(|finding| finding.rule.as_str().to_owned())
        .collect()
}

fn bytes(ir: &CadIr) -> Vec<u8> {
    serde_json::to_vec(&ir.geometry).unwrap()
}

fn repair_with(ir: &CadIr, findings: &[Finding]) -> Option<Repaired> {
    repair(ir, findings, &ir.model.declared_measures, &policy(), 0)
}

fn repair_all(ir: &CadIr) -> Option<Repaired> {
    repair_with(ir, &findings(ir))
}

fn check(ir: &mut CadIr) -> (Result<(), Error>, Report) {
    let mut report = Report::default();
    let result = validate_decoded(ir, DecodeDepth::Geometry, &policy(), 0, &mut report);
    (result, report)
}

fn lines<'a>(report: &'a Report, code: &str) -> Vec<&'a crate::Loss> {
    report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(code))
        .collect()
}

/// The model is refused, and nothing about it changes.
#[track_caller]
fn assert_refused(mut ir: CadIr) {
    assert!(!errors(&ir).is_empty());
    assert!(repair_all(&ir).is_none());
    let before = bytes(&ir);
    let (result, report) = check(&mut ir);
    assert!(matches!(result, Err(Error::Checks { .. })), "{result:?}");
    assert_eq!(bytes(&ir), before);
    assert!(lines(&report, EDGE_CHECK_FAILED).is_empty());
}

/// The model is repaired to `expected`, with one line for `EDGE` that says `detail`.
#[track_caller]
fn assert_repaired(mut ir: CadIr, expected: &CadIr, detail: &str) {
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert!(errors(&ir).is_empty());
    assert_eq!(
        serde_json::to_value(&ir.geometry).unwrap(),
        serde_json::to_value(&expected.geometry).unwrap()
    );
    let lines = lines(&report, EDGE_CHECK_FAILED);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].subject, "edge 0");
    assert_eq!(lines[0].detail, detail);
    assert_eq!(lines[0].severity, Severity::Degraded);
    assert_eq!(lines[0].stage, Stage::Project);
}

#[test]
fn a_wrong_face_curve_is_dropped() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, BOTTOM, 0.0);
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    let expected = ir.clone();
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_repaired(
        ir,
        &expected,
        "its curve on face front missed the edge's ends by 0.8 mm and was dropped; the edge's 3D curve is used (check geometry_consistency.pcurve-mapped-through-face-surface-misses)",
    );
}

#[test]
fn a_wrong_use_curve_is_dropped() {
    let expected = unit_cube().unwrap();
    let mut ir = expected.clone();
    add_use_curve(&mut ir, 0.0);
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    let mut ir = expected.clone();
    add_use_curve(&mut ir, 0.8);
    assert_eq!(rules(&ir), [USE_CURVE_MISSES]);
    // The distance is the one the check measured.
    assert!(errors(&ir)[0].message.contains("0.800000"));
    assert_repaired(
        ir,
        &expected,
        "its use curve on face front missed the edge's ends by 0.8 mm and was dropped; the edge's 3D curve is used (check geometry_consistency.coedge-use-curve-endpoints-miss-traversal)",
    );
}

#[test]
fn a_wrong_3d_curve_is_dropped_when_both_faces_agree() {
    let mut expected = unit_cube().unwrap();
    add_face_curve(&mut expected, FRONT, 0.0);
    add_face_curve(&mut expected, BOTTOM, 0.0);
    let mut ir = expected.clone();
    move_curve(&mut ir, 0.8);
    assert_eq!(rules(&ir), [CURVE_MISSES]);
    assert!(errors(&ir)[0].message.contains("0.800000"));
    edge(&mut expected, EDGE).carrier = EdgeCarrier::Free;
    expected
        .geometry
        .curves
        .retain(|curve| curve.id.as_str() != "synthetic:cube:curve#0");
    assert_repaired(
        ir,
        &expected,
        "its 3D curve missed the edge's ends by 0.8 mm and was dropped; its curves on face bottom and face front are used (check geometry_consistency.edge-curve-endpoints-miss-edge-vertex)",
    );
    // The writers get a curve for the edge again, so the solid stays closed when it is written.
    let policy = policy();
    let arena = DecodeArena::new();
    let ctx = DecodeContext::for_loaded_input(&arena, &policy, 0).unwrap();
    let recovery = recover_edge_curves(&expected, &ctx).unwrap();
    assert!(recovery.recovered_edges.contains(&id(EDGE)));
}

#[test]
fn a_wrong_direction_is_reversed() {
    let mut expected = unit_cube().unwrap();
    turn_edge(&mut expected);
    let ir = expected.clone();
    flip(&mut expected);
    assert!(errors(&expected).is_empty(), "{:?}", errors(&expected));
    assert_eq!(rules(&ir), [RUNS_AGAINST]);
    assert_repaired(
        ir,
        &expected,
        "its direction ran against its 3D curve and missed the edge's ends by 10 mm; the direction was reversed and no curve was dropped (check geometry_consistency.edge-runs-against-curve-start-vertex)",
    );
}

#[test]
fn two_wrong_copies_beside_a_good_3d_curve_are_both_dropped() {
    let expected = unit_cube().unwrap();
    let mut ir = expected.clone();
    add_face_curve(&mut ir, FRONT, 0.8);
    add_face_curve(&mut ir, BOTTOM, 0.5);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES, FACE_CURVE_MISSES]);
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert_eq!(bytes(&ir), bytes(&expected));
    let lines = lines(&report, EDGE_CHECK_FAILED);
    assert_eq!(lines.len(), 1);
    assert!(lines[0]
        .detail
        .contains("face front missed the edge's ends by 0.8 mm"));
    assert!(lines[0]
        .detail
        .contains("face bottom missed the edge's ends by 0.5 mm"));
}

#[test]
fn any_number_of_edges_is_repaired_with_a_line_each() {
    let expected = unit_cube().unwrap();
    let mut ir = expected.clone();
    for face in ["bottom", "top"] {
        for side in 0..4 {
            add_face_curve(
                &mut ir,
                &format!("synthetic:cube:coedge#{face}:{side}"),
                0.8,
            );
        }
    }
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert_eq!(bytes(&ir), bytes(&expected));
    assert_eq!(lines(&report, EDGE_CHECK_FAILED).len(), 8);
}

#[test]
fn a_wrong_3d_curve_is_refused_without_two_agreeing_face_curves() {
    // No curve on either face.
    let mut ir = unit_cube().unwrap();
    move_curve(&mut ir, 0.8);
    assert_refused(ir);

    // A curve on one face only.
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.0);
    move_curve(&mut ir, 0.8);
    assert_refused(ir);

    // One of the two face curves is wrong as well.
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.0);
    add_face_curve(&mut ir, BOTTOM, 0.5);
    move_curve(&mut ir, 0.8);
    assert_refused(ir);
}

#[test]
fn an_edge_whose_copies_all_disagree_is_refused() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.3);
    add_face_curve(&mut ir, BOTTOM, 0.5);
    add_use_curve(&mut ir, 0.4);
    move_curve(&mut ir, 0.8);
    assert_refused(ir);
}

/// A closed cylinder of radius 3 and height 10, whose side face uses its seam edge twice, with a
/// curve on the side face for each of those uses.
fn cylinder(seam_off: f64) -> CadIr {
    let turn = std::f64::consts::TAU;
    let (up, x) = (Vector3::new(0.0, 0.0, 1.0), Vector3::new(1.0, 0.0, 0.0));
    let name = |kind: &str, key: &str| format!("synthetic:cube:{kind}#{key}");
    let mut ir = unit_cube().unwrap();
    let faces = ["bottom", "top"];
    ir.geometry.faces.retain(|face| {
        faces
            .iter()
            .any(|key| face.id.as_str() == name("face", key))
    });
    let mut surfaces = std::mem::take(&mut ir.geometry.surfaces);
    surfaces.retain(|row| {
        faces
            .iter()
            .any(|key| row.id.as_str() == name("surface", key))
    });
    surfaces.push(Surface {
        id: id(name("surface", "side")),
        geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Cylinder(
            CylinderSurface::try_new(Point3::new(0.0, 0.0, 0.0), up, x, 3.0).unwrap(),
        )),
        source_object: None,
    });
    ir.geometry.surfaces = surfaces;
    ir.geometry.faces.push(Face {
        id: id(name("face", "side")),
        shell: id(name("shell", "0")),
        surface: id(name("surface", "side")),
        sense: Sense::Forward,
        loops: FaceLoops::unspecified(vec![id(name("loop", "side"))]),
        name: None,
        color: None,
        tolerance: None,
    });
    ir.geometry.vertices.truncate(2);
    ir.geometry.points.truncate(2);
    for (point, z) in ir.geometry.points.iter_mut().zip([0.0, 10.0]) {
        let mut wire = serde_json::to_value(&*point).unwrap();
        wire["position"] = serde_json::to_value(Point3::new(3.0, 0.0, z)).unwrap();
        *point = serde_json::from_value(wire).unwrap();
    }
    let circle = |z| {
        CurveGeometry::Solved(SolvedCurveGeometry::Circle(
            CircleCurve::try_new(Point3::new(0.0, 0.0, z), up, x, 3.0).unwrap(),
        ))
    };
    ir.geometry.curves.clear();
    ir.geometry.edges.clear();
    // Edge 0 is the bottom circle, edge 1 the top circle, and edge 2 the seam.
    for (key, geometry, end, from, to) in [
        ("0", circle(0.0), turn, "0", "0"),
        ("1", circle(10.0), turn, "1", "1"),
        ("2", line(Point3::new(3.0, 0.0, 0.0), up), 10.0, "0", "1"),
    ] {
        ir.geometry
            .curves
            .push(new_curve(&name("curve", key), geometry));
        ir.geometry.edges.push(Edge {
            id: id(name("edge", key)),
            carrier: EdgeCarrier::new(Some(id(name("curve", key))), Some([0.0, end])).unwrap(),
            ends: Some(EdgeEnds::new(
                id(name("vertex", from)),
                id(name("vertex", to)),
            )),
            tolerance: None,
        });
    }
    ir.geometry.coedges.clear();
    ir.geometry.loops.clear();
    // Each use: its place in its loop, its edge, its direction, and the edge's other use.
    type Uses = &'static [(&'static str, Sense, &'static str)];
    let rings: [(&str, Uses); 3] = [
        ("bottom", &[("0", Sense::Reversed, "side:0")]),
        ("top", &[("1", Sense::Forward, "side:2")]),
        (
            "side",
            &[
                ("0", Sense::Forward, "bottom:0"),
                ("2", Sense::Forward, "side:3"),
                ("1", Sense::Reversed, "top:0"),
                ("2", Sense::Reversed, "side:1"),
            ],
        ),
    ];
    for (face, uses) in rings {
        let mut ring = Vec::new();
        for (at, (edge, sense, partner)) in uses.iter().enumerate() {
            let own: CoedgeId = id(name("coedge", &format!("{face}:{at}")));
            ring.push(own.clone());
            ir.geometry.coedges.push(Coedge {
                id: own,
                owner_loop: id(name("loop", face)),
                edge: id(name("edge", edge)),
                radial_next: id(name("coedge", partner)),
                sense: *sense,
                pcurves: Vec::new(),
                use_curve: None,
            });
        }
        ir.geometry.loops.push(Loop {
            id: id(name("loop", face)),
            face: id(name("face", face)),
            boundary: LoopBoundary::Ring(LoopRing::new(ring, Vec::new()).unwrap()),
        });
    }
    ir.finalize();
    add_pcurve(
        &mut ir,
        "synthetic:cube:coedge#side:1",
        // Beside the seam: a curve moved along it still reaches the vertices.
        [turn + seam_off / 3.0, 0.0],
        [turn + seam_off / 3.0, 10.0],
    );
    add_pcurve(
        &mut ir,
        "synthetic:cube:coedge#side:3",
        // This use runs down the seam.
        [0.0, 10.0],
        [0.0, 0.0],
    );
    ir
}

#[test]
fn a_seam_edge_is_refused() {
    let good = cylinder(0.0);
    assert!(errors(&good).is_empty(), "{:?}", errors(&good));
    let ir = cylinder(0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

#[test]
fn another_kind_of_error_beside_a_wrong_copy_is_refused() {
    // A reference to a surface that is not there.
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    ir.geometry.faces[0].surface = id("synthetic:cube:surface#missing");
    assert_refused(ir);

    // Two records with one identity.
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    let point = ir.geometry.points[0].clone();
    ir.geometry.points.insert(0, point);
    assert_refused(ir);

    // A loop that does not connect: cadmpeg only warns, and the solid does not close.
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    coedge(&mut ir, "synthetic:cube:coedge#front:1").sense = Sense::Reversed;
    assert_refused(ir);
}

#[test]
fn an_edge_without_vertices_on_an_open_curve_is_refused() {
    let mut ir = unit_cube().unwrap();
    // cadmpeg asks this only of an edge that states no range.
    let row = edge(&mut ir, EDGE);
    row.carrier = EdgeCarrier::Curve(row.curve().unwrap().clone());
    row.ends = None;
    assert!(rules(&ir)
        .iter()
        .any(|rule| rule == "geometry_consistency.edge-no-vertex-lies-open-carrier"));
    assert_refused(ir);
}

#[test]
fn an_error_that_names_no_edge_of_the_final_model_is_refused() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    let named = errors(&ir);
    assert!(repair_with(&ir, &named).is_some());

    let mut unnamed = named.clone();
    unnamed[0].entity = None;
    assert!(repair_with(&ir, &unnamed).is_none());

    // The same rule about a stored history state names that state too.
    let mut state = named.clone();
    state[0].related = vec!["synthetic:cube:state#1".to_owned()];
    assert!(repair_with(&ir, &state).is_none());

    // The message text decides nothing.
    let mut worded = named;
    worded[0].message = "other words".to_owned();
    assert!(repair_with(&ir, &worded).is_some());
}

#[test]
fn a_repaired_model_that_still_fails_the_check_is_refused() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    let first = errors(&ir);
    // A second fault that the findings in hand do not name: only the full check sees it.
    add_face_curve(&mut ir, "synthetic:cube:coedge#top:0", 0.8);
    let before = bytes(&ir);
    assert!(repair_with(&ir, &first).is_none());
    assert_eq!(bytes(&ir), before);
}

#[test]
fn a_solid_that_does_not_close_is_refused_though_the_check_passes() {
    let mut ir = unit_cube().unwrap();
    let on_top = |id: &str| id.contains("#top");
    ir.geometry.faces.retain(|row| !on_top(row.id.as_str()));
    ir.geometry.loops.retain(|row| !on_top(row.id.as_str()));
    ir.geometry.surfaces.retain(|row| !on_top(row.id.as_str()));
    ir.geometry.coedges.retain(|row| !on_top(row.id.as_str()));
    for row in &mut ir.geometry.coedges {
        if on_top(row.radial_next.as_str()) {
            row.radial_next = row.id.clone();
        }
    }
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

fn state_volume(ir: &mut CadIr, target: DeclaredTarget, value: f64) {
    ir.model.declared_measures.push(DeclaredMeasure::new(
        id::<DeclaredMeasureId>("synthetic:cube:declared-measure#volume"),
        target,
        DeclaredQuantity::Volume {
            value: serde_json::from_value(serde_json::json!(value)).unwrap(),
        },
    ));
}

#[test]
fn a_stated_volume_must_match_the_repaired_solid() {
    let mut face_curve = unit_cube().unwrap();
    add_face_curve(&mut face_curve, FRONT, 0.8);
    let mut curve = unit_cube().unwrap();
    add_face_curve(&mut curve, FRONT, 0.0);
    add_face_curve(&mut curve, BOTTOM, 0.0);
    move_curve(&mut curve, 0.8);
    for ir in [face_curve, curve] {
        let bodies = DeclaredTarget::Bodies {
            bodies: vec![ir.geometry.bodies[0].id.clone()],
        };
        let mut same = ir.clone();
        state_volume(&mut same, bodies.clone(), 1000.0);
        assert!(repair_all(&same).is_some());
        // A geometry-only read drops the measures, and the volume still counts.
        let (result, report) = check(&mut same);
        result.unwrap();
        assert_eq!(lines(&report, EDGE_CHECK_FAILED).len(), 1);

        let mut other = ir.clone();
        state_volume(&mut other, bodies, 900.0);
        assert_refused(other);

        // A volume that cannot be compared proves nothing.
        let mut unknown = ir;
        state_volume(&mut unknown, DeclaredTarget::Unresolved, 1000.0);
        assert_refused(unknown);
    }
}

/// The circle arc from the start of `EDGE` to its end, bulging out in the bottom face's plane.
fn arc() -> (CurveGeometry, [f64; 2]) {
    let turn = std::f64::consts::TAU;
    let circle = CircleCurve::try_new(
        Point3::new(5.0, -5.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
        Vector3::new(1.0, 0.0, 0.0),
        50.0_f64.sqrt(),
    )
    .unwrap();
    (
        CurveGeometry::Solved(SolvedCurveGeometry::Circle(circle)),
        [turn * 0.625, turn * 0.875],
    )
}

#[test]
fn a_face_surface_that_leaves_the_3d_curves_is_refused() {
    let mut ir = unit_cube().unwrap();
    for side in 0..4 {
        add_face_curve(&mut ir, &format!("synthetic:cube:coedge#front:{side}"), 0.0);
    }
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    let surface = ir
        .geometry
        .surfaces
        .iter_mut()
        .find(|row| row.id.as_str() == "synthetic:cube:surface#front")
        .unwrap();
    let frame = match surface.geometry.solved() {
        Some(SolvedSurfaceGeometry::Plane(plane)) => Some((
            plane.origin().get(),
            *plane.frame().axis().as_raw(),
            *plane.frame().reference().as_raw(),
        )),
        _ => None,
    };
    let (origin, normal, reference) = frame.unwrap();
    let moved = Point3::new(
        origin.x + 0.8 * normal.x,
        origin.y + 0.8 * normal.y,
        origin.z + 0.8 * normal.z,
    );
    surface.geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(
        PlaneSurface::try_new(moved, normal, reference).unwrap(),
    ));
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES; 4]);
    assert_refused(ir);
}

#[test]
fn a_3d_curve_that_is_right_only_at_the_vertices_is_refused() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, BOTTOM, 0.0);
    let (geometry, range) = arc();
    let curve = ir
        .geometry
        .curves
        .iter_mut()
        .find(|row| row.id.as_str() == "synthetic:cube:curve#0")
        .unwrap();
    curve.geometry = geometry;
    let id = curve.id.clone();
    edge(&mut ir, EDGE).carrier = EdgeCarrier::new(Some(id), Some(range)).unwrap();
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

#[test]
fn a_kept_copy_that_leaves_the_3d_curve_refuses_the_repair() {
    let mut ir = unit_cube().unwrap();
    // The same arc, running as the bottom face does: from the edge's end to its start.
    let turn = std::f64::consts::TAU;
    let circle = CircleCurve::try_new(
        Point3::new(5.0, -5.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        50.0_f64.sqrt(),
    )
    .unwrap();
    let curve = new_curve(
        "synthetic:cube:curve#use",
        CurveGeometry::Solved(SolvedCurveGeometry::Circle(circle)),
    );
    coedge(&mut ir, BOTTOM).use_curve = Some(CoedgeUseCurve {
        curve: curve.id.clone(),
        parameter_range: ParameterInterval::new([turn * 0.125, turn * 0.375]).unwrap(),
    });
    ir.geometry.curves.push(curve);
    ir.finalize();
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

/// Give the bottom use of `EDGE` its own B-spline along the edge, through `x` from the edge's end
/// to its start, as the bottom face runs.
fn add_bottom_spline(ir: &mut CadIr, degree: u32, knots: &[f64], x: &[f64]) {
    let spline = NurbsCurve::new(
        degree,
        knots.to_vec(),
        NurbsPoles3::Polynomial {
            points: x.iter().map(|x| Point3::new(*x, 0.0, 0.0)).collect(),
        },
        false,
    )
    .unwrap();
    let curve = new_curve(
        "synthetic:cube:curve#use",
        CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(spline)),
    );
    coedge(ir, BOTTOM).use_curve = Some(CoedgeUseCurve {
        curve: curve.id.clone(),
        parameter_range: ParameterInterval::new([0.0, knots[knots.len() - 1]]).unwrap(),
    });
    ir.geometry.curves.push(curve);
    ir.finalize();
}

#[test]
fn a_kept_copy_at_another_pace_does_not_stop_the_repair() {
    let mut ir = unit_cube().unwrap();
    add_bottom_spline(
        &mut ir,
        2,
        &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        &[10.0, 9.0, 0.0],
    );
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    let expected = ir.clone();
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_repaired(
        ir,
        &expected,
        "its curve on face front missed the edge's ends by 0.8 mm and was dropped; the edge's 3D curve is used (check geometry_consistency.pcurve-mapped-through-face-surface-misses)",
    );
}

#[test]
fn a_kept_copy_that_goes_back_and_forth_refuses_the_repair() {
    let mut ir = unit_cube().unwrap();
    // On the edge all the way, but from the end it goes to 3, back to 7, then to the start.
    add_bottom_spline(
        &mut ir,
        1,
        &[0.0, 0.0, 1.0, 2.0, 3.0, 3.0],
        &[10.0, 3.0, 7.0, 0.0],
    );
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

#[test]
fn a_3d_curve_that_stops_short_of_the_vertices_is_refused() {
    let mut ir = unit_cube().unwrap();
    // On both faces of the edge, but only from 2 to 8, and the edge states no range.
    let short = NurbsCurve::new(
        1,
        vec![0.0, 0.0, 1.0, 1.0],
        NurbsPoles3::Polynomial {
            points: vec![Point3::new(2.0, 0.0, 0.0), Point3::new(8.0, 0.0, 0.0)],
        },
        false,
    )
    .unwrap();
    let curve = ir
        .geometry
        .curves
        .iter_mut()
        .find(|row| row.id.as_str() == "synthetic:cube:curve#0")
        .unwrap();
    curve.geometry = CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(short));
    let id = curve.id.clone();
    edge(&mut ir, EDGE).carrier = EdgeCarrier::Curve(id);
    add_face_curve(&mut ir, FRONT, 0.8);
    assert_eq!(rules(&ir), [FACE_CURVE_MISSES]);
    assert_refused(ir);
}

#[test]
fn a_repair_the_stated_volume_refuses_leaves_out_only_its_body() {
    let mut ir = with_second_cube(unit_cube().unwrap());
    add_face_curve(&mut ir, FRONT, 0.8);
    add_face_curve(&mut ir, "synthetic:second:coedge#front:0", 0.8);
    let second = DeclaredTarget::Bodies {
        bodies: vec![id("synthetic:second:body#0")],
    };
    state_volume(&mut ir, second, 900.0);
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert_eq!(ir.geometry.bodies.len(), 1);
    assert_eq!(ir.geometry.bodies[0].id.as_str(), "synthetic:cube:body#0");
    assert_eq!(lines(&report, EDGE_CHECK_FAILED).len(), 1);
    assert_eq!(lines(&report, "body.check-failed").len(), 1);
}

#[test]
fn a_clean_model_is_not_touched() {
    let mut ir = unit_cube().unwrap();
    add_face_curve(&mut ir, FRONT, 0.0);
    add_face_curve(&mut ir, BOTTOM, 0.0);
    add_use_curve(&mut ir, 0.0);
    assert!(repair_all(&ir).is_none());
    let before = bytes(&ir);
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert_eq!(bytes(&ir), before);
    assert!(lines(&report, EDGE_CHECK_FAILED).is_empty());
}

/// Add a second cube with identities of its own.
fn with_second_cube(mut ir: CadIr) -> CadIr {
    let text = serde_json::to_string(&unit_cube().unwrap().geometry)
        .unwrap()
        .replace("synthetic:cube:", "synthetic:second:");
    let second: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut wire = serde_json::to_value(&ir.geometry).unwrap();
    for (arena, rows) in second.as_object().unwrap() {
        let arena = wire.as_object_mut().unwrap().entry(arena.clone());
        arena
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .unwrap()
            .extend(rows.as_array().unwrap().clone());
    }
    ir.geometry = serde_json::from_value(wire).unwrap();
    ir.model.product_definitions[0]
        .bodies
        .push(id("synthetic:second:body#0"));
    ir.finalize();
    ir
}

#[test]
fn a_body_is_left_out_only_when_its_edges_cannot_be_repaired() {
    let mut ir = with_second_cube(unit_cube().unwrap());
    assert!(errors(&ir).is_empty(), "{:?}", errors(&ir));
    add_face_curve(&mut ir, FRONT, 0.8);
    let mut both = ir.clone();
    let (result, report) = check(&mut both);
    result.unwrap();
    assert_eq!(both.geometry.bodies.len(), 2);
    assert!(lines(&report, "body.check-failed").is_empty());
    // Both bodies have an edge 0, so the line gives the whole identity.
    assert_eq!(
        lines(&report, EDGE_CHECK_FAILED)[0].subject,
        format!("edge {EDGE}")
    );

    // The second body's 3D curve is wrong, and it has no face curves to use instead.
    let curves = &mut ir.geometry.curves;
    curves
        .iter_mut()
        .find(|row| row.id.as_str() == "synthetic:second:curve#0")
        .unwrap()
        .geometry = line(Point3::new(0.0, 0.0, 0.8), Vector3::new(1.0, 0.0, 0.0));
    let (result, report) = check(&mut ir);
    result.unwrap();
    assert_eq!(ir.geometry.bodies.len(), 1);
    assert_eq!(ir.geometry.bodies[0].id.as_str(), "synthetic:cube:body#0");
    assert_eq!(lines(&report, EDGE_CHECK_FAILED).len(), 1);
    let left_out = lines(&report, "body.check-failed");
    assert_eq!(left_out.len(), 1);
    assert_eq!(
        left_out[0].detail,
        "left out: geometric_consistency failed; not supported yet"
    );
}

#[test]
fn distances_are_short_and_never_zero() {
    assert_eq!(distance_text(Some(0.8)), "by 0.8 mm");
    assert_eq!(distance_text(Some(12.0)), "by 12 mm");
    assert_eq!(distance_text(Some(0.000_2)), "by less than 0.001 mm");
    assert_eq!(
        distance_text(None),
        "by a distance that could not be measured"
    );
}
