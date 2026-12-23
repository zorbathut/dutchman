#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cadmpeg_ir::math::Point3;
use cadmpeg_ir::tessellation::{Meshed, Tessellation, TessellationMesh};
use dutchman_core::Writer;
use serde_json::{json, Value};

use super::*;
use crate::{SolidCraftEvaluator, SolidCraftVersion, SolidCraftWriter, Verification};

/// A SolidCraft that opens every design as one closed solid of this volume and size.
#[derive(Debug)]
struct Host {
    volume: f64,
    size: f64,
    area: f64,
    calls: Mutex<usize>,
}

impl SolidCraftEvaluator for Host {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        *self.calls.lock().unwrap() += 1;
        let max = [self.size; 3];
        Ok(json!({"bodies": [{
            "name": "Body", "volume_mm3": self.volume, "area_mm2": self.area, "closed": true,
            "faces": 6, "bbox": {"min": [0.0, 0.0, 0.0], "max": max},
        }], "timeline": []}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("No commands expected".to_owned())
    }
}

fn cube() -> Model {
    Model {
        ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
        fidelity: None,
        name: "Synthetic cube".to_owned(),
        source_file: None,
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        merge_bodies: false,
        openscad: None,
        preview: None,
        linked_copies: Default::default(),
    }
}

/// The cube with a closed display mesh of its six faces.
fn meshed() -> Model {
    let mut model = cube();
    let body = model.ir.geometry.bodies[0].id.clone();
    for index in 0..6 {
        let (axis, end) = (index / 2, [0.0, 10.0][index % 2]);
        let vertices = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
            .into_iter()
            .map(|(u, v)| {
                let mut at = [0.0; 3];
                at[axis] = end;
                at[(axis + 1) % 3] = u;
                at[(axis + 2) % 3] = v;
                Point3::new(at[0], at[1], at[2])
            })
            .collect();
        let mesh = TessellationMesh::List {
            vertices,
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        let id = format!("synthetic:display:tessellation#{index}");
        let face = model.ir.geometry.faces[index].id.clone();
        model.ir.model.tessellations.push(
            Tessellation::new(id.try_into().unwrap(), mesh, Vec::new())
                .unwrap()
                .with_of(Meshed::Body {
                    body: body.clone(),
                    faces: vec![face],
                }),
        );
    }
    model
}

/// Writes `model` for a SolidCraft that opens it so, and counts its evaluations.
fn write(model: &Model, volume: f64, size: f64, verify: bool) -> (Report, usize) {
    write_with_area(model, volume, size, 600.0, verify)
}

fn write_with_area(
    model: &Model,
    volume: f64,
    size: f64,
    area: f64,
    verify: bool,
) -> (Report, usize) {
    let host = Arc::new(Host {
        volume,
        size,
        area,
        calls: Mutex::new(0),
    });
    let mut writer = SolidCraftWriter::new()
        .import_only(true)
        .target_version(Some(SolidCraftVersion::default()))
        .evaluator(host.clone());
    if !verify {
        writer = writer.verification(Verification::Off);
    }
    let mut report = Report::default();
    let mut bytes = Vec::new();
    writer.write(model, &mut bytes, &mut report).unwrap();
    assert!(!bytes.is_empty());
    let calls = *host.calls.lock().unwrap();
    (report, calls)
}

fn codes(report: &Report) -> Vec<&str> {
    report
        .losses()
        .iter()
        .filter_map(|loss| loss.code.as_deref())
        .filter(|code| [DIFFERS, NOT_COMPARED, OTHER_SIZE].contains(code))
        .collect()
}

#[test]
fn a_wrongly_trimmed_solid_is_reported_with_both_volumes() {
    let (report, _) = write(&meshed(), 895.0, 10.0, true);
    assert_eq!(codes(&report), [DIFFERS]);
    let message = report.incomplete_message().unwrap();
    for part in ["\"Synthetic cube\"", "895.000 mm³", "1000.000 mm³"] {
        assert!(message.contains(part), "{message}");
    }
}

#[test]
fn a_right_solid_is_silent() {
    let (report, _) = write(&meshed(), 1000.0, 10.0, true);
    assert!(codes(&report).is_empty());
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn a_file_without_a_reference_says_that_nothing_was_compared() {
    let (report, _) = write(&cube(), 895.0, 10.0, true);
    assert_eq!(codes(&report), [NOT_COMPARED]);
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn a_mesh_of_another_size_raises_no_alarm() {
    let (report, _) = write(&meshed(), 895.0, 10.5, true);
    assert_eq!(codes(&report), [OTHER_SIZE]);
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn the_comparison_measures_nothing_again_and_respects_no_verify() {
    let (_, with) = write(&meshed(), 895.0, 10.0, true);
    let (_, without) = write(&cube(), 895.0, 10.0, true);
    assert!(with > 0);
    assert_eq!(with, without);
    let (report, calls) = write(&meshed(), 895.0, 10.0, false);
    assert_eq!(calls, 0);
    assert!(codes(&report).is_empty());
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn a_part_smaller_than_its_display_mesh_is_said_once() {
    let mut model = meshed();
    model.preview = Some(dutchman_core::Preview {
        size: [10.0; 3],
        area: 600.0,
        corners: [10.0; 3],
        apart: 0.0,
    });
    let (report, _) = write_with_area(&model, 895.0, 10.0, 500.0, true);
    assert!(codes(&report).is_empty());
    let message = report.incomplete_message().unwrap();
    assert!(message.contains("preview in the file"), "{message}");
    assert!(!message.contains("mm³"), "{message}");
}

/// A SolidCraft that opens nothing.
#[derive(Debug)]
struct Closed;

impl SolidCraftEvaluator for Closed {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        Err("synthetic failure".to_owned())
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("No commands expected".to_owned())
    }
}

#[test]
fn a_result_that_is_not_opened_says_that_nothing_was_compared() {
    let writer = SolidCraftWriter::new()
        .import_only(true)
        .target_version(Some(SolidCraftVersion::default()))
        .evaluator(Arc::new(Closed));
    for (model, expected) in [(meshed(), vec![NOT_COMPARED]), (cube(), Vec::new())] {
        let mut report = Report::default();
        writer.write(&model, &mut Vec::new(), &mut report).unwrap();
        assert_eq!(codes(&report), expected);
    }
}

fn solid(volume: f64, sides: [f64; 3]) -> Solid {
    Solid {
        volume,
        slack: 0.0,
        sides: Some(sides),
    }
}

fn wanted(name: &str, volume: f64, error: f64, sides: [f64; 3]) -> SourceSolid {
    SourceSolid {
        name: Some(name.to_owned()),
        volume,
        error,
        sides: Some((sides, 0.0)),
    }
}

#[test]
fn several_solids_are_paired_by_size_and_the_wrong_one_is_named() {
    let source = SourceShape {
        source: ShapeSource::DisplayMesh,
        solids: vec![
            wanted("Base", 1000.0, 0.0, [10.0; 3]),
            wanted("Lid", 200.0, 0.0, [2.0, 10.0, 10.0]),
        ],
    };
    let base = solid(1000.0, [10.0; 3]);
    assert_eq!(
        judge(&source, &[solid(200.0, [2.0, 10.0, 10.0]), base]),
        Found::Same
    );
    let Found::Differs(volumes) = judge(&source, &[solid(150.0, [2.0, 10.0, 10.0]), base]) else {
        panic!("the lid's volume differs");
    };
    assert_eq!(volumes.len(), 1);
    assert_eq!(volumes[0].body.as_deref(), Some("Lid"));
    assert_eq!((volumes[0].written, volumes[0].source), (150.0, 200.0));
    assert!(matches!(judge(&source, &[base]), Found::NotCompared(_)));
}

#[test]
fn a_difference_within_the_error_of_a_coarse_mesh_is_silent() {
    let source = |error| SourceShape {
        source: ShapeSource::DisplayMesh,
        solids: vec![wanted("Pin", 950.0, error, [10.0; 3])],
    };
    let written = [solid(1000.0, [10.0; 3])];
    assert_eq!(judge(&source(60.0), &written), Found::Same);
    assert!(matches!(judge(&source(10.0), &written), Found::Differs(_)));
}

#[test]
fn a_stated_volume_covers_all_solids_together() {
    let source = SourceShape {
        source: ShapeSource::StatedVolume,
        solids: vec![SourceSolid {
            name: None,
            volume: 1200.0,
            error: 0.0,
            sides: None,
        }],
    };
    let base = solid(1000.0, [10.0; 3]);
    let lid = |volume| solid(volume, [2.0, 10.0, 10.0]);
    assert_eq!(judge(&source, &[base, lid(200.0)]), Found::Same);
    assert!(matches!(
        judge(&source, &[base, lid(150.0)]),
        Found::Differs(_)
    ));
}

/// A SolidCraft that opens the first design it sees, the assembly, as solids of `whole`
/// volumes, and each design after it, one part by itself, as one solid of the next of `alone`.
#[derive(Debug)]
struct Assembled {
    whole: Vec<f64>,
    alone: Vec<f64>,
    /// The sides of the box of each solid of the assembly; 10 mm where not given.
    boxes: Vec<f64>,
    designs: Mutex<Vec<Vec<u8>>>,
}

impl SolidCraftEvaluator for Assembled {
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        let mut designs = self.designs.lock().unwrap();
        // The last check opens the assembly as saved. Where a SolidCraft can draw its picture,
        // that is the first design with the picture added, and no part opened by itself.
        let index = if label == "saved design opening" {
            0
        } else {
            designs
                .iter()
                .position(|known| known == design)
                .unwrap_or_else(|| {
                    designs.push(design.to_vec());
                    designs.len() - 1
                })
        };
        let volumes = match index {
            0 => self.whole.clone(),
            _ => vec![self.alone.get(index - 1).copied().unwrap_or(1000.0)],
        };
        let bodies: Vec<Value> = volumes
            .iter()
            .enumerate()
            .map(|(slot, volume)| {
                let side = self.boxes.get(slot).filter(|_| index == 0);
                let side = side.copied().unwrap_or(10.0);
                json!({"name": "Body", "volume_mm3": volume, "area_mm2": 600.0, "closed": true,
                    "faces": 6, "bbox": {"min": [0.0, 0.0, 0.0], "max": [side, side, 10.0]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": []}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("No commands expected".to_owned())
    }
}

fn named(mut model: Model, name: &str) -> Model {
    model.name = name.to_owned();
    model
}

/// An assembly of `parts`, with one placement for each of `placed`, which says the part and
/// whether it is reflected.
fn assembly(parts: Vec<Model>, placed: &[(usize, bool)]) -> Model {
    let placements = placed
        .iter()
        .enumerate()
        .map(|(index, &(part, mirrored))| {
            let x = if mirrored { -1.0 } else { 1.0 };
            dutchman_core::Placement {
                unproven: false,
                hidden: false,
                name: None,
                part,
                transform: [
                    [x, 0.0, 0.0, 20.0 * index as f64],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
            }
        })
        .collect();
    let mut model = named(cube(), "Synthetic assembly");
    model.assembly = Some(dutchman_core::Assembly {
        own_part: None,
        parts: parts.into(),
        definitions: Vec::new(),
        identities: Vec::new(),
        placements,
        joints: Vec::new(),
        left_out: Vec::new(),
        held: Vec::new(),
        joint_notes: Vec::new(),
        stored_placements: Vec::new(),
    });
    model
}

/// Writes the assembly and returns its report and how many parts were opened by themselves.
fn write_assembly(
    model: &Model,
    whole: &[f64],
    alone: &[f64],
    budget: Duration,
) -> (Report, usize) {
    write_boxed(model, whole, &[], alone, budget)
}

/// [`write_assembly`] for solids of the assembly with these box sides.
fn write_boxed(
    model: &Model,
    whole: &[f64],
    boxes: &[f64],
    alone: &[f64],
    budget: Duration,
) -> (Report, usize) {
    let host = Arc::new(Assembled {
        boxes: boxes.to_vec(),
        whole: whole.to_vec(),
        alone: alone.to_vec(),
        designs: Mutex::new(Vec::new()),
    });
    let writer = SolidCraftWriter::new()
        .import_only(true)
        .target_version(Some(SolidCraftVersion::default()))
        .opening_timeout(budget)
        .evaluator(host.clone());
    let mut report = Report::default();
    writer.write(model, &mut Vec::new(), &mut report).unwrap();
    let opened = host.designs.lock().unwrap().len().saturating_sub(1);
    (report, opened)
}

const MINUTE: Duration = Duration::from_secs(60);

fn note(report: &Report) -> &str {
    report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(NOT_COMPARED))
        .map(|loss| loss.detail.as_str())
        .unwrap()
}

#[test]
fn right_parts_of_an_assembly_are_not_opened_by_themselves() {
    let parts = vec![named(meshed(), "Base"), named(meshed(), "Lid")];
    let model = assembly(parts, &[(0, false), (1, false)]);
    let (report, opened) = write_assembly(&model, &[1000.0; 2], &[], MINUTE);
    assert_eq!(opened, 0);
    assert!(codes(&report).is_empty());
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn a_wrong_part_among_right_ones_is_reported_by_its_name() {
    let parts = vec![
        named(meshed(), "Base"),
        named(meshed(), "Lid"),
        named(meshed(), "Pin"),
    ];
    let model = assembly(parts, &[(0, false), (1, false), (2, false)]);
    // The three want the same solids, so which one lacks its own is found by opening each.
    let whole = [1000.0, 1000.0, 895.0];
    let (report, opened) = write_assembly(&model, &whole, &[1000.0, 895.0, 1000.0], MINUTE);
    assert_eq!(opened, 3);
    assert_eq!(codes(&report), [DIFFERS]);
    let message = report.incomplete_message().unwrap();
    for part in ["\"Lid\"", "895.000 mm³", "1000.000 mm³"] {
        assert!(message.contains(part), "{message}");
    }
    assert!(!message.contains("\"Pin\""), "{message}");
}

#[test]
fn a_part_placed_three_times_is_settled_by_three_solids() {
    let model = assembly(
        vec![named(meshed(), "Pin")],
        &[(0, false), (0, false), (0, false)],
    );
    let (report, opened) = write_assembly(&model, &[1000.0; 3], &[], MINUTE);
    assert_eq!(opened, 0);
    assert!(codes(&report).is_empty());
    let (report, opened) = write_assembly(&model, &[1000.0, 1000.0, 895.0], &[895.0], MINUTE);
    assert_eq!(opened, 1);
    assert_eq!(codes(&report), [DIFFERS]);
}

#[test]
fn a_mirrored_placement_counts_as_the_part() {
    let model = assembly(vec![named(meshed(), "Arm")], &[(0, false), (0, true)]);
    let (report, opened) = write_assembly(&model, &[1000.0; 2], &[], MINUTE);
    assert_eq!(opened, 0);
    assert!(codes(&report).is_empty());
    // The part is right by itself, which says nothing of its mirrored copy.
    let (report, opened) = write_assembly(&model, &[1000.0, 895.0], &[1000.0], MINUTE);
    assert_eq!(opened, 1);
    assert_eq!(codes(&report), [NOT_COMPARED]);
    assert!(note(&report).contains("mirrored"));
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn parts_left_when_the_time_is_used_up_are_named_as_not_compared() {
    let parts = vec![named(meshed(), "Base"), named(meshed(), "Lid")];
    let model = assembly(parts, &[(0, false), (1, false)]);
    let (report, opened) = write_assembly(&model, &[1000.0, 895.0], &[], Duration::ZERO);
    assert_eq!(opened, 0);
    assert_eq!(codes(&report), [NOT_COMPARED]);
    let said = note(&report);
    assert!(
        said.contains("2 parts") && said.contains("\"Base\", \"Lid\""),
        "{said}"
    );
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn parts_without_a_reference_share_one_note() {
    let parts = vec![named(cube(), "Base"), named(cube(), "Lid")];
    let model = assembly(parts, &[(0, false), (1, false)]);
    let (report, opened) = write_assembly(&model, &[1000.0, 895.0], &[], MINUTE);
    assert_eq!(opened, 0);
    assert_eq!(codes(&report), [NOT_COMPARED]);
    assert!(note(&report).contains("\"Base\", \"Lid\": "));
}

/// Turns the placement `index` of `model` by 30 degrees about Z.
fn turned(mut model: Model, index: usize) -> Model {
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let placement = &mut model.assembly.as_mut().unwrap().placements[index];
    let x = placement.transform[0][3];
    placement.transform = [
        [cos, -sin, 0.0, x],
        [sin, cos, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    model
}

/// The side of the box around a 10 mm cube turned by 30 degrees.
const TURNED_SIDE: f64 = 13.660_254_037_844_386;

#[test]
fn a_right_part_that_is_turned_is_not_opened_by_itself() {
    let model = turned(assembly(vec![named(meshed(), "Arm")], &[(0, false)]), 0);
    let (report, opened) = write_boxed(&model, &[1000.0], &[TURNED_SIDE], &[], MINUTE);
    assert_eq!(opened, 0);
    assert!(codes(&report).is_empty());
    assert_eq!(report.incomplete_message(), None);
}

#[test]
fn a_wrong_part_that_is_turned_is_opened_and_reported() {
    let model = turned(assembly(vec![named(meshed(), "Arm")], &[(0, false)]), 0);
    let (report, opened) = write_boxed(&model, &[895.0], &[TURNED_SIDE], &[895.0], MINUTE);
    assert_eq!(opened, 1);
    assert_eq!(codes(&report), [DIFFERS]);
    assert!(report.incomplete_message().unwrap().contains("\"Arm\""));
}

#[test]
fn a_turned_part_leaves_the_boxed_solid_to_the_part_that_needs_it() {
    let parts = vec![named(meshed(), "Base"), named(meshed(), "Lid")];
    let model = turned(assembly(parts, &[(0, false), (1, false)]), 0);
    // The turned part's solid comes second, so the first free one is not its own.
    let boxes = [10.0, TURNED_SIDE];
    let (report, opened) = write_boxed(&model, &[1000.0; 2], &boxes, &[], MINUTE);
    assert_eq!(opened, 0);
    assert!(codes(&report).is_empty());
}

#[test]
fn a_stated_volume_settles_a_single_body_by_its_volume() {
    let source = SourceShape {
        source: ShapeSource::StatedVolume,
        solids: vec![SourceSolid {
            name: None,
            volume: 100.0,
            error: 0.0,
            sides: None,
        }],
    };
    let sought = |bodies| Sought {
        bodies,
        ..boxed(&source, 1)
    };
    let solids = [written_plate(1.0, 100.0)];
    assert_eq!(settle(&[sought(1)], &solids), [true]);
    assert_eq!(settle(&[sought(2)], &solids), [false]);
}

/// A part of one body, placed `placed` times without a turn.
fn boxed(source: &SourceShape, placed: usize) -> Sought<'_> {
    Sought {
        source: Some(source),
        placed,
        turned: 0,
        bodies: 1,
    }
}

/// A source of one solid, a 10 mm square plate this thick.
fn plate(thick: f64) -> SourceShape {
    SourceShape {
        source: ShapeSource::DisplayMesh,
        solids: vec![wanted("Plate", thick * 100.0, 0.0, [thick, 10.0, 10.0])],
    }
}

fn written_plate(thick: f64, volume: f64) -> Solid {
    solid(volume, [thick, 10.0, 10.0])
}

#[test]
fn only_the_part_without_a_solid_of_its_own_is_left_open() {
    let (one, two, three) = (plate(1.0), plate(2.0), plate(3.0));
    let parts = [boxed(&one, 1), boxed(&two, 1), boxed(&three, 3)];
    let mut solids = vec![written_plate(1.0, 100.0), written_plate(2.0, 150.0)];
    solids.extend([written_plate(3.0, 300.0); 3]);
    assert_eq!(settle(&parts, &solids), [true, false, true]);
    solids.pop();
    assert_eq!(settle(&parts, &solids), [true, false, false]);
}

#[test]
fn parts_with_swapped_volumes_are_both_left_open() {
    let (one, two) = (plate(1.0), plate(2.0));
    let parts = [boxed(&one, 1), boxed(&two, 1)];
    let solids = [written_plate(1.0, 200.0), written_plate(2.0, 100.0)];
    assert_eq!(settle(&parts, &solids), [false, false]);
}

#[test]
fn two_parts_that_could_claim_one_solid_are_both_left_open() {
    let (one, two) = (plate(1.0), plate(1.0));
    let without = Sought {
        source: None,
        ..boxed(&one, 1)
    };
    let parts = [boxed(&one, 1), boxed(&two, 1), without];
    let solids = [written_plate(1.0, 100.0), written_plate(1.0, 90.0)];
    assert_eq!(settle(&parts, &solids), [false, false, false]);
}
