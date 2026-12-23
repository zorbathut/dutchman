//! Bodies that open empty, or that only can't be measured.

use super::*;
use crate::SolidCraftWriter;
use dutchman_core::{Model, Writer};

/// How the stand-in shows a body.
#[derive(Clone, Copy, Debug, Default)]
enum Shape {
    /// With all its faces and a box.
    #[default]
    Shows,
    /// Stated to have no faces.
    Empty,
    /// Not measured; its face list holds every face.
    Unmeasured,
    /// With all its faces and a box that is a line.
    Line,
}

/// Stands in for SolidCraft: how it shows the bodies of solids and of surface models.
#[derive(Debug, Default)]
struct Stub {
    solids: Shape,
    surfaces: Shape,
    /// When set, only items with this many faces are shown as above; the others show.
    only_faces: Option<usize>,
}

fn design_of(bytes: &[u8]) -> (Value, Vec<step::Item>) {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let doc: Value = serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    let mut items = Vec::new();
    for feature in rows(&doc, "features") {
        let Some(path) = feature["step_blob"].as_str() else {
            continue;
        };
        let mut text = String::new();
        archive
            .by_name(path)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        items.extend(step::items(&text).unwrap());
    }
    (doc, items)
}

impl SolidCraftEvaluator for Stub {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let bodies: Vec<Value> = design_of(design)
            .1
            .iter()
            .map(|item| {
                let shape = if self.only_faces.is_some_and(|faces| faces != item.faces) {
                    Shape::Shows
                } else if item.solid {
                    self.solids
                } else {
                    self.surfaces
                };
                match shape {
                    Shape::Shows => json!({"name": item.name, "faces": item.faces,
                        "closed": false, "volume_mm3": null,
                        "bbox": {"min": [0, 0, 0], "max": [1, 1, 1]}}),
                    Shape::Empty => json!({"name": item.name, "faces": 0,
                        "error": "nonpositive mass or volume"}),
                    Shape::Line => json!({"name": item.name, "faces": item.faces,
                        "bbox": {"min": [0, 0, 0], "max": [1, 0, 0]}}),
                    Shape::Unmeasured => {
                        json!({"name": item.name, "error": "nonpositive mass or volume"})
                    }
                }
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": []}))
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        _: Duration,
        _: &str,
    ) -> Result<Vec<Value>, String> {
        if commands.first().map(|command| &command["command"]) != Some(&json!("model.faces")) {
            return Err("No commands expected".to_owned());
        }
        let name = &commands[0]["params"]["body"];
        let item = design_of(design)
            .1
            .into_iter()
            .find(|item| *name == json!(item.name))
            .ok_or("no such body")?;
        Ok(vec![
            json!({"body": name, "faces": vec![Value::Null; item.faces]}),
        ])
    }
}

/// A design importing the faces of a cube as a solid, or as a surface model.
fn imported_cube(solid: bool) -> Vec<u8> {
    let mut text = step::restate(&crate::testing::cube(), &mut Report::default()).unwrap();
    if !solid {
        let ids = step::items(&text)
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        text = step::restate_items(&text, &ids, &BTreeSet::new(), false).unwrap();
    }
    let container = Container::new(text.as_bytes()).unwrap();
    let blob = container.step_blob().to_owned();
    container
        .finish(
            &json!({"format": crate::FORMAT, "name": "Cube", "units": "mm", "next_id": 2,
            "params": [], "features": [{"id": 1, "type": "import", "name": "Cube",
            "file": "cube.step", "step": "", "step_blob": blob, "suppressed": false}]}),
        )
        .unwrap()
}

fn unmeasured_design_is_kept_and_named(solid: bool) {
    let design = imported_cube(solid);
    let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(Stub {
        solids: Shape::Unmeasured,
        surfaces: Shape::Unmeasured,
        only_faces: None,
    }));
    let mut report = Report::default();
    let written = writer
        .check_opening(design.clone(), &mut report, None)
        .unwrap();
    assert_eq!(written, design);
    assert_eq!(coded(&report, "geometry/body-not-measured").len(), 1);
    assert!(coded(&report, "geometry/empty-body-surfaces").is_empty());
    assert!(coded(&report, "geometry/empty-body-left-out").is_empty());
}

#[test]
fn a_solid_that_cannot_be_measured_stays_as_written_and_is_named() {
    unmeasured_design_is_kept_and_named(true);
}

#[test]
fn a_surface_model_that_gains_nothing_stays_as_written_and_is_named() {
    unmeasured_design_is_kept_and_named(false);
}

fn cube_model() -> Model {
    Model {
        preview: None,
        ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
        fidelity: None,
        name: "Synthetic cube".to_owned(),
        source_file: None,
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
    }
}

fn convert(model: &Model, stub: Stub) -> (Result<(), dutchman_core::Error>, Vec<u8>, Report) {
    let writer = SolidCraftWriter::new()
        .import_only(true)
        .evaluator(std::sync::Arc::new(stub));
    let mut bytes = Vec::new();
    let mut report = Report::default();
    let written = writer.write(model, &mut bytes, &mut report);
    (written, bytes, report)
}

/// Solids show nothing, and surfaces show as given.
fn empty_solids(surfaces: Shape) -> Stub {
    Stub {
        solids: Shape::Empty,
        surfaces,
        only_faces: None,
    }
}

/// The cube with a second solid of one face, or of none, in the same STEP.
fn two_solids(face: bool) -> String {
    let text = step::restate(&crate::testing::cube(), &mut Report::default()).unwrap();
    let shell = if face {
        let first = text
            .lines()
            .find(|line| line.contains("ADVANCED_FACE("))
            .unwrap();
        let (_, definition) = first.split_once('=').unwrap();
        format!("#900000 ={definition}\n#900001 = CLOSED_SHELL('',(#900000));")
    } else {
        "#900001 = CLOSED_SHELL('',());".to_owned()
    };
    let data = text.rfind("ENDSEC;").unwrap();
    format!(
        "{}{shell}\n#900002 = MANIFOLD_SOLID_BREP('Shim',#900001);\n{}",
        &text[..data],
        &text[data..]
    )
}

fn design_importing(text: &str) -> Vec<u8> {
    let container = Container::new(text.as_bytes()).unwrap();
    let blob = container.step_blob().to_owned();
    container
        .finish(
            &json!({"format": crate::FORMAT, "name": "Parts", "units": "mm", "next_id": 2,
            "params": [], "features": [{"id": 1, "type": "import", "name": "Parts",
            "file": "parts.step", "step": "", "step_blob": blob, "suppressed": false}]}),
        )
        .unwrap()
}

/// The check of a written design, with no SolidCraft.
fn without_solidcraft(design: &[u8]) -> (Result<Vec<u8>, dutchman_core::Error>, Report) {
    let writer = SolidCraftWriter::new().verification(crate::Verification::Off);
    let mut report = Report::default();
    let written = writer.check_opening(design.to_vec(), &mut report, None);
    (written, report)
}

fn coded<'a>(report: &'a Report, code: &str) -> Vec<&'a str> {
    report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(code))
        .map(|loss| loss.detail.as_str())
        .collect()
}

#[test]
fn a_solid_that_opens_empty_is_written_as_surfaces_and_stays_partial() {
    let (written, bytes, report) = convert(&cube_model(), empty_solids(Shape::Shows));
    written.unwrap();
    let (_, items) = design_of(&bytes);
    assert_eq!(items.len(), 1);
    assert!(!items[0].solid, "the empty solid is still written");
    assert_eq!(items[0].faces, 6);
    let said = coded(&report, "geometry/empty-body-surfaces");
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("6 of its 6 faces") && said[0].contains("not a solid"));
    assert!(said[0].contains("export STEP from the source program and convert that"));
    assert!(report
        .incomplete_message()
        .unwrap()
        .contains("open surface"));
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("empty shells")));
}

#[test]
fn a_design_whose_only_body_is_empty_is_refused() {
    let (written, bytes, report) = convert(&cube_model(), empty_solids(Shape::Empty));
    let why = written.unwrap_err();
    assert!(
        matches!(why, dutchman_core::Error::NoGeometry(_)),
        "{why:?}"
    );
    assert!(why
        .to_string()
        .contains("export STEP from the source program and convert that"));
    assert!(bytes.is_empty());
    assert_eq!(coded(&report, "geometry/empty-body-left-out").len(), 1);
}

#[test]
fn one_empty_body_among_good_ones_is_left_out_and_named() {
    let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(Stub {
        only_faces: Some(1),
        ..empty_solids(Shape::Empty)
    }));
    let mut report = Report::default();
    let written = writer
        .check_opening(design_importing(&two_solids(true)), &mut report, None)
        .unwrap();
    let (_, items) = design_of(&written);
    assert_eq!(items.len(), 1);
    assert!(items[0].solid);
    assert_eq!(items[0].faces, 6);
    let said = coded(&report, "geometry/empty-body-left-out");
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("\"Shim\"") && said[0].contains("export STEP"));
    assert!(report.incomplete_message().is_some());
}

#[test]
fn a_good_design_stays_exactly_the_same() {
    let design = imported_cube(true);
    let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(Stub::default()));
    let mut report = Report::default();
    let written = writer
        .check_opening(design.clone(), &mut report, None)
        .unwrap();
    assert_eq!(written, design);
    assert!(report.losses().is_empty(), "{:?}", report.losses());
    let (written, report) = without_solidcraft(&design);
    assert_eq!(written.unwrap(), design);
    assert!(report.losses().is_empty(), "{:?}", report.losses());
}

#[test]
fn a_body_without_faces_is_left_out_without_solidcraft() {
    let (written, report) = without_solidcraft(&design_importing(&two_solids(false)));
    let (_, items) = design_of(&written.unwrap());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].faces, 6);
    let said = coded(&report, "geometry/empty-body-left-out");
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("it has no faces"));
    assert!(report.incomplete_message().is_some());
}

#[test]
fn a_design_of_one_body_without_faces_is_refused_without_solidcraft() {
    let text = "ISO-10303-21;\nDATA;\n#1 = CLOSED_SHELL('',());\n\
#2 = MANIFOLD_SOLID_BREP('Shim',#1);\nENDSEC;\nEND-ISO-10303-21;\n";
    let (written, _) = without_solidcraft(&design_importing(text));
    let why = written.unwrap_err().to_string();
    assert!(
        why.contains("\"Shim\"") && why.contains("export STEP"),
        "{why}"
    );
}

#[test]
fn a_box_that_is_a_point_or_a_line_is_empty_and_a_flat_one_is_not() {
    let listed =
        |max: [u8; 3]| json!({"bodies": [{"faces": 1, "bbox": {"min": [0, 0, 0], "max": max}}]});
    assert!(any_suspect(&listed([0, 0, 0])));
    assert!(any_suspect(&listed([5, 0, 0])));
    assert!(!any_suspect(&listed([5, 5, 0])));
}

#[test]
fn a_solid_whose_box_is_a_line_is_written_as_surfaces() {
    let (written, bytes, report) = convert(
        &cube_model(),
        Stub {
            solids: Shape::Line,
            surfaces: Shape::Shows,
            only_faces: None,
        },
    );
    written.unwrap();
    assert!(!design_of(&bytes).1[0].solid);
    assert_eq!(coded(&report, "geometry/empty-body-surfaces").len(), 1);
}

/// A cylinder's faces as one surface model with one cap's closed edge reversed: SolidCraft
/// can't measure the body, and lists it with no face count and no bounding box.
const REVERSED_CAP: &str = r"ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('cylinder.step','',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=DIRECTION('',(0.,0.,1.));
#2=DIRECTION('',(1.,0.,0.));
#3=DIRECTION('',(0.,0.,-1.));
#4=CARTESIAN_POINT('',(0.,0.,0.));
#5=CARTESIAN_POINT('',(0.,0.,10.));
#6=CARTESIAN_POINT('',(5.,0.,0.));
#7=CARTESIAN_POINT('',(5.,0.,10.));
#8=VERTEX_POINT('',#6);
#9=VERTEX_POINT('',#7);
#10=AXIS2_PLACEMENT_3D('',#4,#1,#2);
#11=AXIS2_PLACEMENT_3D('',#5,#1,#2);
#12=CIRCLE('',#10,5.);
#13=CIRCLE('',#11,5.);
#14=EDGE_CURVE('',#8,#8,#12,.T.);
#15=EDGE_CURVE('',#9,#9,#13,.T.);
#16=VECTOR('',#1,1.);
#17=LINE('',#6,#16);
#18=EDGE_CURVE('',#8,#9,#17,.T.);
#19=CYLINDRICAL_SURFACE('',#10,5.);
#20=AXIS2_PLACEMENT_3D('',#4,#3,#2);
#21=PLANE('',#20);
#22=PLANE('',#11);
#23=ORIENTED_EDGE('',*,*,#14,.T.);
#24=ORIENTED_EDGE('',*,*,#18,.T.);
#25=ORIENTED_EDGE('',*,*,#15,.F.);
#26=ORIENTED_EDGE('',*,*,#18,.F.);
#27=EDGE_LOOP('',(#23,#24,#25,#26));
#28=FACE_OUTER_BOUND('',#27,.T.);
#29=ADVANCED_FACE('',(#28),#19,.T.);
#30=ORIENTED_EDGE('',*,*,#14,.T.);
#31=EDGE_LOOP('',(#30));
#32=FACE_OUTER_BOUND('',#31,.T.);
#33=ADVANCED_FACE('',(#32),#21,.T.);
#34=ORIENTED_EDGE('',*,*,#15,.T.);
#35=EDGE_LOOP('',(#34));
#36=FACE_OUTER_BOUND('',#35,.T.);
#37=ADVANCED_FACE('',(#36),#22,.T.);
#38=OPEN_SHELL('',(#29,#33,#37));
#39=SHELL_BASED_SURFACE_MODEL('Body',(#38));
#40=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#41=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#42=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());
#43=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#40,#41,#42))REPRESENTATION_CONTEXT('',''));
#44=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#39),#43);
#45=APPLICATION_CONTEXT('automotive_design');
#46=PRODUCT_CONTEXT('',#45,'mechanical');
#47=PRODUCT('Body','Body','',(#46));
#48=PRODUCT_DEFINITION_FORMATION('','',#47);
#49=PRODUCT_DEFINITION_CONTEXT('part definition',#45,'design');
#50=PRODUCT_DEFINITION('design','',#48,#49);
#51=PRODUCT_DEFINITION_SHAPE('','',#50);
#52=SHAPE_DEFINITION_REPRESENTATION(#51,#44);
ENDSEC;
END-ISO-10303-21;
";

/// The same against SolidCraft itself.
#[test]
fn solidcraft_shows_every_face_of_the_rewritten_body() {
    let Some(cli) = std::env::var_os(crate::CLI_ENV) else {
        return;
    };
    let cli = std::path::PathBuf::from(cli);
    let limit = Duration::from_secs(120);
    let container = Container::new(REVERSED_CAP.as_bytes()).unwrap();
    let blob = container.step_blob().to_owned();
    let design = container
        .finish(
            &json!({"format": crate::FORMAT, "name": "Cylinder", "units": "mm",
            "next_id": 2, "params": [], "features": [{"id": 1, "type": "import",
            "name": "Cylinder", "file": "cylinder.step", "step": "", "step_blob": blob,
            "suppressed": false}]}),
        )
        .unwrap();
    let before = measure(&cli, limit, &design, "before").unwrap();
    // A release that opens it has nothing to rewrite.
    if !any_suspect(&before) {
        return;
    }
    let filled = fill(&cli, limit, &design).unwrap();
    let after = measure(&cli, limit, &filled.bytes.unwrap(), "after").unwrap();
    assert!(!any_suspect(&after), "{after}");
    assert_eq!(after["bodies"][0]["faces"], 3, "{after}");
}

/// A cube, a one-face solid and a faceless one in one import, and a part that is only faceless.
fn assembly_with_empty_bodies() -> Vec<u8> {
    let text = two_solids(true);
    let data = text.rfind("ENDSEC;").unwrap();
    let three = format!(
        "{}#900003 = CLOSED_SHELL('',());\n#900004 = MANIFOLD_SOLID_BREP('Gap',#900003);\n{}",
        &text[..data],
        &text[data..]
    );
    let empty = "ISO-10303-21;\nDATA;\n#1 = CLOSED_SHELL('',());\n\
#2 = MANIFOLD_SOLID_BREP('Lid',#1);\nENDSEC;\nEND-ISO-10303-21;\n";
    let mut container = Container::empty();
    let first = container.add_step(three.as_bytes()).unwrap();
    let second = container.add_step(empty.as_bytes()).unwrap();
    let import = |id: u64, component: u64, blob: &str, names: Value| {
        json!({"id": id, "type": "import", "name": "Part", "component": component,
            "file": "part.step", "step": "", "step_blob": blob, "body_names": names,
            "suppressed": false})
    };
    container
        .finish(
            &json!({"format": crate::FORMAT, "name": "Box", "units": "mm", "next_id": 20,
            "params": [],
            "components": [{"id": 1, "name": "Base", "parent": 0},
                {"id": 2, "name": "Cover", "parent": 0}],
            "features": [
                import(3, 1, &first, json!(["Cube", "Shim", "Gap"])),
                {"id": 4, "type": "combine", "name": "One", "component": 1, "target": "Gap",
                    "tools": ["Cube", "Shim"]},
                {"id": 5, "type": "combine", "name": "Two", "component": 1, "target": "Cube",
                    "tools": ["Gap"]},
                {"id": 8, "type": "combine", "name": "Three", "component": 1,
                    "operation": "cut", "target": "Gap", "tools": ["Cube"]},
                import(6, 2, &second, json!(["Lid"]))],
            "timeline_groups": [{"id": 7, "name": "Cover", "features": [6], "parent": null}],
            "appearances": {"bodies": {"Gap": "red", "Lid": "blue"},
                "faces": [{"body": "Lid"}, {"body": "Cube"}]},
            "visibility": {"hidden_bodies": ["Lid", "Lid (Cover:2)", "Cube"]}}),
        )
        .unwrap()
}

#[test]
fn a_left_out_body_is_taken_out_of_everything_that_names_it() {
    let (written, report) = without_solidcraft(&assembly_with_empty_bodies());
    let (doc, items) = design_of(&written.unwrap());
    assert_eq!(items.len(), 2);
    let ids: Vec<u64> = rows(&doc, "features")
        .filter_map(|feature| feature["id"].as_u64())
        .collect();
    assert_eq!(ids, [3, 4, 8]);
    // Only a join goes on without one of its bodies.
    assert_eq!(doc["features"][2]["target"], "Gap");
    assert_eq!(doc["features"][0]["body_names"], json!(["Cube", "Shim"]));
    assert_eq!(doc["features"][1]["target"], "Cube");
    assert_eq!(doc["features"][1]["tools"], json!(["Shim"]));
    assert_eq!(doc["timeline_groups"], json!([]));
    assert_eq!(doc["appearances"]["bodies"], json!({"Cube": "red"}));
    assert_eq!(doc["appearances"]["faces"], json!([{"body": "Cube"}]));
    // Another placement's entry names nothing now, and does no harm.
    assert_eq!(
        doc["visibility"]["hidden_bodies"],
        json!(["Lid (Cover:2)", "Cube"])
    );
    assert_eq!(coded(&report, "geometry/empty-body-left-out").len(), 2);
}

#[test]
fn an_import_with_other_geometry_is_kept_and_its_empty_solid_named() {
    for other in [
        "#3 = TESSELLATED_SOLID('',(#9),$);",
        "#3 = FACE_BASED_SURFACE_MODEL('',(#9));",
        "#3 = GEOMETRIC_CURVE_SET('',(#9));",
    ] {
        let text = format!(
            "ISO-10303-21;\nDATA;\n#1 = CLOSED_SHELL('',());\n\
#2 = MANIFOLD_SOLID_BREP('Shim',#1);\n{other}\nENDSEC;\nEND-ISO-10303-21;\n"
        );
        let (written, report) = without_solidcraft(&design_importing(&text));
        let (doc, items) = design_of(&written.unwrap());
        assert!(items.is_empty());
        assert_eq!(rows(&doc, "features").count(), 1, "{other}");
        assert_eq!(coded(&report, "geometry/empty-body-left-out").len(), 1);
    }
}

#[test]
fn sketches_alone_do_not_make_up_for_an_empty_solid() {
    let text = "ISO-10303-21;\nDATA;\n#1 = CLOSED_SHELL('',());\n\
#2 = MANIFOLD_SOLID_BREP('Shim',#1);\nENDSEC;\nEND-ISO-10303-21;\n";
    let container = Container::new(text.as_bytes()).unwrap();
    let blob = container.step_blob().to_owned();
    let design = container
        .finish(
            &json!({"format": crate::FORMAT, "name": "Parts", "units": "mm", "next_id": 3,
            "params": [], "features": [{"id": 1, "type": "import", "name": "Parts",
            "file": "parts.step", "step": "", "step_blob": blob, "suppressed": false},
            {"id": 2, "type": "sketch", "name": "Profile"}]}),
        )
        .unwrap();
    assert!(without_solidcraft(&design).0.is_err());
}

#[test]
fn only_the_imports_that_may_hold_a_suspect_are_searched() {
    let imports = [
        (BTreeSet::from(["Good".to_owned()]), false),
        (BTreeSet::from(["Odd".to_owned()]), false),
        (BTreeSet::new(), true),
    ];
    let unmeasured = [("Odd (2)".to_owned(), false)];
    assert_eq!(candidates(&imports, &unmeasured), [1, 2]);
    // A proven empty body that no import names may be in any of them.
    let lost = [("Elsewhere".to_owned(), true)];
    assert_eq!(candidates(&imports, &lost), [2, 0, 1]);
}

#[test]
fn a_search_that_stops_early_is_said() {
    let stub = empty_solids(Shape::Shows);
    let filled = fill(&stub, Duration::ZERO, &imported_cube(true)).unwrap();
    let mut report = Report::default();
    filled.report(&mut report);
    assert_eq!(
        coded(&report, "geometry/empty-body-search-stopped").len(),
        1
    );
}

#[test]
fn a_body_is_recorded_though_another_part_already_is() {
    let filled = drop_bare(&design_importing(&two_solids(false))).unwrap();
    let mut report = Report::default();
    report.record_missing_geometry(MissingGeometry {
        name: "Another part".to_owned(),
        faces: 4,
        faces_missing: 1,
        ..MissingGeometry::default()
    });
    filled.record_missing(&mut report);
    filled.record_missing(&mut report);
    assert_eq!(report.missing_geometry().count(), 2);
}

#[test]
fn a_good_body_keeps_its_look_when_an_unnamed_one_is_left_out() {
    // Neither solid is named, so both go by the import's name.
    let text = "ISO-10303-21;\nDATA;\n#1 = CLOSED_SHELL('',());\n\
#2 = MANIFOLD_SOLID_BREP('',#1);\n#3 = ADVANCED_FACE('',(),#9,.T.);\n\
#4 = CLOSED_SHELL('',(#3));\n#5 = MANIFOLD_SOLID_BREP('',#4);\n\
ENDSEC;\nEND-ISO-10303-21;\n";
    let container = Container::new(text.as_bytes()).unwrap();
    let blob = container.step_blob().to_owned();
    let design = container
        .finish(
            &json!({"format": crate::FORMAT, "name": "box", "units": "mm", "next_id": 2,
            "params": [], "features": [{"id": 1, "type": "import", "name": "box",
            "file": "box.step", "step": "", "step_blob": blob, "suppressed": false}],
            "appearances": {"bodies": {"box": "red"}, "faces": [{"body": "box"}]},
            "visibility": {"hidden_bodies": ["box"]}}),
        )
        .unwrap();
    let (written, report) = without_solidcraft(&design);
    let (doc, items) = design_of(&written.unwrap());
    assert_eq!(items.len(), 1);
    assert_eq!(doc["appearances"]["bodies"], json!({"box": "red"}));
    assert_eq!(doc["appearances"]["faces"], json!([{"body": "box"}]));
    assert_eq!(doc["visibility"]["hidden_bodies"], json!(["box"]));
    assert_eq!(coded(&report, "geometry/empty-body-left-out").len(), 1);
}

/// SolidCraft, but opening an import alone takes too long.
#[derive(Debug)]
struct SlowProbes(Stub);

impl SolidCraftEvaluator for SlowProbes {
    fn evaluate(&self, design: &[u8], limit: Duration, label: &str) -> Result<Value, String> {
        if label == "empty-body" {
            return Err("SolidCraft timed out".to_owned());
        }
        self.0.evaluate(design, limit, label)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        limit: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.0.run(design, commands, limit, label)
    }
}

#[test]
fn a_probe_that_times_out_counts_as_a_search_stopped_early() {
    let slow = SlowProbes(empty_solids(Shape::Shows));
    let filled = fill(&slow, Duration::from_secs(60), &imported_cube(true)).unwrap();
    let mut report = Report::default();
    filled.report(&mut report);
    assert_eq!(
        coded(&report, "geometry/empty-body-search-stopped").len(),
        1
    );
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("SolidCraft ran out of time after ")));
}
