//! Hollow solids whose shells are stored in any order. Everything here is synthetic.

use super::*;
use cadmpeg_ir::geometry::analytic::{SphereSurface, TorusSurface};
use cadmpeg_ir::geometry::SurfaceGeometry;
use cadmpeg_ir::topology::FaceLoops;
use dutchman_core::{Model, Report};
use serde_json::{json, Value};

/// The rows of a cube from `low` to `low + size` on each axis, with ids of their own. The faces
/// of a `cavity` look into it, away from the material.
fn cube(name: &str, low: f64, size: f64, cavity: bool) -> Value {
    fn place(value: &mut Value, low: f64, scale: f64) {
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    if key == "origin" || key == "position" {
                        for axis in ["x", "y", "z"] {
                            child[axis] = json!(child[axis].as_f64().unwrap() * scale + low);
                        }
                    } else if key == "param_range" {
                        for end in child.as_array_mut().unwrap() {
                            *end = json!(end.as_f64().unwrap() * scale);
                        }
                    } else {
                        place(child, low, scale);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| place(row, low, scale)),
            _ => {}
        }
    }
    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let text = serde_json::to_string(&ir.geometry).unwrap();
    let text = text.replace("synthetic:cube:", &format!("synthetic:{name}:"));
    let mut rows: Value = serde_json::from_str(&text).unwrap();
    place(&mut rows, low, size / 10.0);
    if cavity {
        let turn = |sense: &mut Value| {
            *sense = json!(if *sense == "forward" {
                "reversed"
            } else {
                "forward"
            });
        };
        for arena in ["faces", "coedges"] {
            for row in rows[arena].as_array_mut().unwrap() {
                turn(&mut row["sense"]);
            }
        }
        for row in rows["loops"].as_array_mut().unwrap() {
            row["boundary"]["coedges"].as_array_mut().unwrap().reverse();
        }
    }
    rows
}

/// One solid whose region holds the shells of `cubes` (name, low corner, size, cavity) in this
/// order.
fn solid(cubes: &[(&str, f64, f64, bool)]) -> CadIr {
    let mut all: Option<Value> = None;
    let mut shells = Vec::new();
    for (name, low, size, cavity) in cubes {
        let mut rows = cube(name, *low, *size, *cavity);
        shells.push(rows["shells"][0]["id"].clone());
        let Some(all) = &mut all else {
            all = Some(rows);
            continue;
        };
        rows["shells"][0]["region"] = all["regions"][0]["id"].clone();
        for (arena, rows) in rows.as_object().unwrap() {
            if arena != "bodies" && arena != "regions" {
                let rows = rows.as_array().unwrap().iter().cloned();
                all[arena].as_array_mut().unwrap().extend(rows);
            }
        }
    }
    let mut all = all.unwrap();
    all["regions"][0]["shells"] = json!(shells);
    // Each arena is held in id order.
    for rows in all.as_object_mut().unwrap().values_mut() {
        if let Some(rows) = rows.as_array_mut() {
            rows.sort_by_key(|row| row["id"].as_str().unwrap_or_default().to_owned());
        }
    }
    let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
    // The product still names the body of the example.
    let body = all["bodies"][0]["id"].as_str().unwrap().to_owned();
    let text = all.to_string().replace(&body, "synthetic:cube:body#0");
    ir.geometry = serde_json::from_str(&text).unwrap();
    ir
}

const OUTER: (&str, f64, f64, bool) = ("outer", 0.0, 20.0, false);
const SMALL: (&str, f64, f64, bool) = ("small", 2.0, 1.0, true);
const LARGE: (&str, f64, f64, bool) = ("large", 5.0, 10.0, true);

fn order(ir: &CadIr) -> Vec<String> {
    ir.geometry.regions[0]
        .stated_shells()
        .map(|shell| shell.as_str().split(':').nth(1).unwrap().to_owned())
        .collect()
}

fn step(ir: CadIr) -> String {
    let model = Model {
        ir: ir.into(),
        fidelity: None,
        ..crate::testing::cube()
    };
    super::super::restate(&model, &mut Report::default()).unwrap()
}

#[test]
fn a_cavity_stored_first_is_written_as_the_cavity() {
    let right = solid(&[OUTER, SMALL]);
    let turned = solid(&[SMALL, OUTER]);
    assert!(first(&right).is_none());
    assert_eq!(order(&first(&turned).unwrap()), ["outer", "small"]);
    let text = step(turned);
    assert_eq!(text.matches("BREP_WITH_VOIDS(").count(), 1, "{text}");
    assert_eq!(text, step(right));
}

#[test]
fn the_cavities_keep_their_order_behind_the_exterior() {
    for (stored, wanted) in [
        ([SMALL, LARGE, OUTER], ["outer", "small", "large"]),
        ([LARGE, OUTER, SMALL], ["outer", "large", "small"]),
    ] {
        assert_eq!(order(&first(&solid(&stored)).unwrap()), wanted);
    }
}

#[test]
fn shells_that_do_not_enclose_each_other_keep_their_order() {
    // Beside each other, and one exactly on the other.
    let beside = ("beside", 40.0, 20.0, false);
    let same = ("same", 0.0, 20.0, true);
    for stored in [[OUTER, beside], [beside, OUTER], [same, OUTER]] {
        assert!(first(&solid(&stored)).is_none(), "{stored:?}");
    }
}

#[test]
fn a_shell_whose_size_is_not_known_keeps_the_order() {
    let mut ir = solid(&[SMALL, OUTER]);
    ir.geometry.surfaces[0].geometry = SurfaceGeometry::Solved(Surface::Unknown { record: None });
    assert!(first(&ir).is_none());

    let mut ir = solid(&[SMALL, OUTER]);
    ir.geometry.faces[0].loops = FaceLoops::PartialUnspecified { loops: Vec::new() };
    assert!(first(&ir).is_none());
}

#[test]
fn only_solids_have_an_exterior() {
    let mut ir = solid(&[SMALL, OUTER]);
    ir.geometry.bodies[0].kind = BodyKind::Sheet;
    assert!(first(&ir).is_none());
}

/// `ir` with one face without edges in each shell, on the surface `surface` gives its name.
fn without_edges(mut ir: CadIr, surface: impl Fn(&str) -> Surface) -> CadIr {
    let geometry = &mut ir.geometry;
    let mut seen = HashSet::new();
    geometry
        .faces
        .retain(|face| seen.insert(face.shell.clone()));
    for face in &mut geometry.faces {
        face.loops = FaceLoops::unspecified(Vec::new());
        let name = face.shell.as_str().split(':').nth(1).unwrap();
        for row in &mut geometry.surfaces {
            if row.id == face.surface {
                row.geometry = SurfaceGeometry::Solved(surface(name));
            }
        }
    }
    geometry.loops.clear();
    geometry.coedges.clear();
    ir
}

#[test]
fn whole_spheres_and_rings_are_measured_without_edges() {
    let (center, axis, across) = (
        Point3::new(1.0, 2.0, 3.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let ball = |name: &str| {
        let radius = if name == "outer" { 9.0 } else { 4.0 };
        Surface::Sphere(SphereSurface::try_new(center, axis, across, radius).unwrap())
    };
    let ring = |name: &str| {
        let tube = if name == "outer" { 3.0 } else { 1.0 };
        Surface::Torus(TorusSurface::try_new(center, axis, across, 9.0, tube).unwrap())
    };
    let ring_in_ball = |name: &str| {
        if name == "outer" {
            ball(name)
        } else {
            Surface::Torus(TorusSurface::try_new(center, axis, across, 4.0, 1.0).unwrap())
        }
    };
    let surfaces: [&dyn Fn(&str) -> Surface; 3] = [&ball, &ring, &ring_in_ball];
    for surface in surfaces {
        let turned = without_edges(solid(&[SMALL, OUTER]), surface);
        assert_eq!(order(&first(&turned).unwrap()), ["outer", "small"]);
        assert!(first(&without_edges(solid(&[OUTER, SMALL]), surface)).is_none());
    }
}
