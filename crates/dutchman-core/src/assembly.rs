//! Assemblies: the parts and sub-assemblies an assembly places, read from their own files, and
//! their placements.
//!
//! cadmpeg reads an assembly's occurrences and leaves each external part unresolved, with the
//! path the assembly stored for it. That path is usually absolute on the machine that saved
//! it, so a part is looked for at that path, then by its file name next to the assembly. Each
//! part file is read once, however often it is placed.

pub(crate) mod consumed;
mod export;
mod foreign;
mod foreign_face;
mod freecad;
mod history_slice;
mod linked_copy;
pub(crate) mod own_patterns;
mod part_list;
mod pastes;
pub(crate) mod picked_place;
mod poses;
mod position_bounds;
mod position_skeleton;
mod position_smart;
mod primitive_frame;
pub(crate) mod products;
pub(crate) mod profile_frame;
pub(crate) mod section_place;
mod sketch_instance;
mod slicing;
mod solidworks;
mod solved_plane;
pub(crate) mod standing_pick;
mod stored_states;
mod visiting;

pub use part_list::Parts;

pub(crate) use export::placed_files;
pub(crate) use export::resolve as resolve_inserted;
pub(crate) use history_slice::is_slice;
pub(crate) use poses::flattened_completeness;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

pub use linked_copy::{LinkedBody, LinkedCopy, MirrorPlane};

use crate::locate::Finder;
#[cfg(test)]
use crate::locate::PartSearch;
use crate::placement::{compose, inverse, Placement3x4, IDENTITY};
use crate::{Completeness, Error, Format, LeftOutGroup, Model, Report, Severity, Stage};

/// The most part files one assembly may bring in.
pub const MAX_PARTS: usize = 1_000;

/// The most placements one assembly may hold.
pub const MAX_PLACEMENTS: usize = 100_000;

/// How deep sub-assemblies may nest.
pub const MAX_DEPTH: usize = 32;

/// How far from 1 an occurrence's scale may be and still be rigid.
const RIGID: f64 = 1e-9;

/// An assembly's parts and where they are placed.
#[derive(Clone, Debug)]
pub struct Assembly {
    /// The part holding the design's own loose bodies, when it has any, by index in `parts`.
    pub own_part: Option<usize>,
    /// Each part, read from its own file, in the order first placed. A sub-assembly is a part
    /// whose model has an assembly of its own.
    pub parts: Parts,
    /// The component definition (CADIR product definition id) each part was built from, by
    /// index in `parts`, when it names one; may be shorter than `parts`.
    pub definitions: Vec<Option<String>>,
    /// What each part is, by index in `parts`, when that can be told; may be shorter than
    /// `parts`. Two parts with the same identity, at any level of the assembly, come from one
    /// source with the same layout below it, so a writer may write them as one definition.
    pub identities: Vec<Option<String>>,
    /// Each placed part, in the assembly's order.
    pub placements: Vec<Placement>,
    /// Joints between its placements.
    pub joints: Vec<Joint>,
    /// The placements its file records that are not placed, and why.
    pub left_out: Vec<LeftOut>,
    /// The placements (paths, as [`Joint::a`]) held where they are in what holds them: a
    /// design's own root component, which Fusion holds to its document, or to the occurrence
    /// that inserts the design, and a component Fusion grounds to the one it is in.
    pub held: Vec<Vec<usize>>,
    /// Why each joint the file records was left out or changed, for the writer to report: a
    /// writer that builds that joint some other way leaves its note out.
    pub joint_notes: Vec<JointNote>,
    /// Selected source placements before joint solving; empty when not captured.
    pub stored_placements: Vec<Placement3x4>,
}

/// Why a joint was left out or changed in [`Assembly::joints`].
#[derive(Clone, Debug, PartialEq)]
pub struct JointNote {
    /// What the report says (`joint 3: cylindrical joints are not converted yet`).
    pub text: String,
    /// The joint's kind in the file (`fixed`, `revolute`, `cylindrical`, `grounded`…), when
    /// the note is about one joint's kind.
    pub family: Option<String>,
}

/// A placement an assembly's file records that is not placed.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftOut {
    /// The occurrence's name, when it has one.
    pub name: Option<String>,
    /// The file it places, by name, when it names one.
    pub file: Option<String>,
    /// Why it is left out.
    pub reason: String,
    /// The stage it was lost at.
    pub stage: Stage,
}

impl Assembly {
    fn remember_placements(&mut self) {
        if self.stored_placements.is_empty() {
            self.stored_placements = self.placements.iter().map(|p| p.transform).collect();
        }
        for part in &mut self.parts {
            if let Some(assembly) = &mut part.assembly {
                assembly.remember_placements();
            }
        }
    }

    /// Restore the source placements when a writer leaves joints out by choice.
    pub fn restore_stored_placements(&mut self) {
        for (placement, stored) in self.placements.iter_mut().zip(&self.stored_placements) {
            placement.transform = *stored;
        }
        for part in &mut self.parts {
            if let Some(assembly) = &mut part.assembly {
                assembly.restore_stored_placements();
            }
        }
    }

    /// How much of the assembly is placed: its own placements and, for each placed
    /// sub-assembly, the sub-assembly's, as often as it is placed.
    pub fn completeness(&self) -> Completeness {
        let mut groups: BTreeMap<(Option<String>, String, Stage), u64> = BTreeMap::new();
        let mut placed_empty = 0;
        let mut unplaced = BTreeMap::new();
        let placed = self.count(1, &mut groups, &mut placed_empty, &mut unplaced, false, 0);
        let mut left_out: Vec<LeftOutGroup> = groups
            .into_iter()
            .map(|((file, reason, stage), count)| LeftOutGroup {
                file,
                reason,
                stage,
                count,
            })
            .collect();
        left_out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.file.cmp(&b.file)));
        Completeness {
            placed,
            placed_empty,
            unplaced,
            left_out,
        }
    }

    /// The placements placed in this assembly placed `times` times, adding those left out to
    /// `groups`.
    fn count(
        &self,
        times: u64,
        groups: &mut BTreeMap<(Option<String>, String, Stage), u64>,
        placed_empty: &mut u64,
        unplaced: &mut BTreeMap<String, u64>,
        parent_unproven: bool,
        depth: usize,
    ) -> u64 {
        for left in &self.left_out {
            let count = groups
                .entry((left.file.clone(), left.reason.clone(), left.stage))
                .or_default();
            *count = count.saturating_add(times);
        }
        let mut placed = 0u64;
        let mut uses: BTreeMap<(usize, bool), u64> = BTreeMap::new();
        for (index, placement) in self.placements.iter().enumerate() {
            if let Err(kind) = crate::placement::rigid(&placement.transform) {
                let file = self
                    .parts
                    .get(placement.part)
                    .and_then(|p| p.source_file.clone());
                let reason = format!("Occurrence index {index} is left out: {kind}");
                let count = groups.entry((file, reason, Stage::Write)).or_default();
                *count = count.saturating_add(times);
                continue;
            }
            let unproven = parent_unproven || placement.unproven;
            if unproven {
                let name = placement
                    .name
                    .clone()
                    .or_else(|| self.parts.get(placement.part).map(|p| p.name.clone()))
                    .unwrap_or_else(|| "unnamed part".to_owned());
                let count = unplaced.entry(name).or_default();
                *count = count.saturating_add(times);
            } else if self
                .parts
                .get(placement.part)
                .is_some_and(|part| part.assembly.is_none() && part.ir.geometry.bodies.is_empty())
            {
                *placed_empty = placed_empty.saturating_add(times);
            } else {
                placed = placed.saturating_add(times);
            }
            *uses.entry((placement.part, unproven)).or_default() += 1;
        }
        if depth >= MAX_DEPTH {
            return placed;
        }
        for ((part, unproven), used) in uses {
            if let Some(sub) = self.parts.get(part).and_then(|part| part.assembly.as_ref()) {
                placed = placed.saturating_add(sub.count(
                    times.saturating_mul(used),
                    groups,
                    placed_empty,
                    unplaced,
                    unproven,
                    depth + 1,
                ));
            }
        }
        placed
    }
}

/// A joint between two placed parts. Its frames meet face to face, as two mated faces do:
/// their origins coincide and their z axes oppose, the second frame half a turn about the
/// first's x axis. Its parts are placed where the joint puts them,
/// `A · frame_a · motion · half turn about x = B · frame_b`, with A and B the sides'
/// placements in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// Assigns an as-built group frame without moving descendants.
    pub as_built_group: bool,
    /// The first side: the indices of the placements leading to it, from the top assembly's
    /// [`Assembly::placements`] down through each sub-assembly's; empty for the top assembly
    /// itself, which stays fixed.
    pub a: Vec<usize>,
    /// The second side, the same way.
    pub b: Vec<usize>,
    /// The joint's frame on the first side, in that side's own part.
    pub frame_a: crate::placement::Placement3x4,
    /// The joint's frame on the second side, in that side's own part.
    pub frame_b: crate::placement::Placement3x4,
    /// Whether it is suppressed: by the source, or here, when `conflicting`.
    pub suppressed: bool,
    /// Whether it is suppressed only because it cannot hold its parts where other joints
    /// place them. The source has it active.
    pub conflicting: bool,
    /// How the second side moves against the first, and where it is now.
    pub motion: Motion,
    /// Whether the two frames meet with their z axes the same way (the source's frame sense
    /// `aligned`), rather than face to face as two snapped faces do.
    pub flip: bool,
}

/// How a joint lets its second side move, and where it is now.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// Not at all: the frames meet.
    Rigid,
    /// Turning about the first frame's z axis, now `angle` radians from where the frames meet,
    /// within `limits` (radians), when it has them. The source's angular offset is in the
    /// second frame; the angle is where the placements put the joint.
    Revolute {
        angle: f64,
        limits: Option<(f64, f64)>,
    },
    /// Sliding along the first frame's z axis, now `distance` mm from where the frames meet,
    /// within `limits` (mm), when it has them.
    Slider {
        distance: f64,
        limits: Option<(f64, f64)>,
    },
}

impl Motion {
    /// The placement of the second frame in the first, where the joint is now.
    pub fn transform(&self) -> crate::placement::Placement3x4 {
        match *self {
            Motion::Rigid => IDENTITY,
            Motion::Revolute { angle, .. } => turn(angle),
            Motion::Slider { distance, .. } => {
                let mut out = IDENTITY;
                out[2][3] = distance;
                out
            }
        }
    }
}

/// Whether a CADIR joint row's connector frames point the same way (its operands'
/// `frame_sense: "aligned"`); absent or `opposed`, they meet face to face.
pub fn frame_aligned(row: &Value) -> bool {
    row.pointer("/operands/value/frame_sense")
        .and_then(Value::as_str)
        == Some("aligned")
}

/// Half a turn about x: how the second frame of a joint meets the first.
pub(crate) const FACING: Placement3x4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, -1.0, 0.0],
];

/// How the second frame of a joint meets the first: face to face, or, flipped, with their z
/// axes the same way.
fn facing(flip: bool) -> Placement3x4 {
    if flip {
        IDENTITY
    } else {
        FACING
    }
}

impl Joint {
    /// The placement of the second frame in the first, where the joint is now.
    pub fn meeting(&self) -> Placement3x4 {
        compose(&self.motion.transform(), &facing(self.flip))
    }
}

/// A turn of `angle` radians about z.
fn turn(angle: f64) -> Placement3x4 {
    let (s, c) = angle.sin_cos();
    [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

/// One part placed in an assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The archive did not provide a readable position for this occurrence.
    pub unproven: bool,
    /// The occurrence's name in the source, when it has one.
    pub name: Option<String>,
    /// Which of [`Assembly::parts`] it places.
    pub part: usize,
    /// Its placement in the assembly: a rigid transform, row-major 3 × 4, in millimeters.
    pub transform: [[f64; 4]; 3],
    /// Whether the source hides it: the occurrence is hidden or suppressed, or every body of
    /// the part it places is hidden. It is placed all the same, and the writer keeps it hidden.
    pub hidden: bool,
}

/// Whether every body of a part is one its source hides: a part of hidden bodies alone is
/// placed hidden. A part with any body shown is shown whole.
fn all_hidden(part: &Model) -> bool {
    let bodies = &part.ir.geometry.bodies;
    part.assembly.is_none()
        && !bodies.is_empty()
        && bodies.iter().all(|body| body.visible == Some(false))
}

/// SolidWorks does not load a suppressed component: it has no geometry and is neither shown nor
/// counted in the assembly, so it is left out with everything it holds. cadmpeg states the
/// suppressed instance with its placement; placing it hidden would put its part's volume and
/// faces in the written design (SolidCraft counts hidden bodies), which the file does not have.
/// Inventor and Solid Edge hold a suppressed component in the product, so those are placed hidden.
fn leave_out_solidworks_suppressed(occurrences: &mut Vec<&Value>, report: &mut Report) {
    let solidworks = |row: &Value| {
        row.pointer("/prototype/document/path")
            .and_then(Value::as_str)
            .and_then(|path| Format::from_path(Path::new(path)))
            .is_some_and(|format| {
                matches!(format, Format::SolidWorksPart | Format::SolidWorksAssembly)
            })
    };
    let mut dropped: BTreeSet<String> = occurrences
        .iter()
        .filter(|row| suppresses(row) && solidworks(row))
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    if dropped.is_empty() {
        return;
    }
    let top: Vec<String> = occurrences
        .iter()
        .filter(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| dropped.contains(id))
        })
        .map(|row| {
            row.get("name")
                .and_then(Value::as_str)
                .or_else(|| row.get("id").and_then(Value::as_str))
                .unwrap_or("unnamed")
                .to_owned()
        })
        .collect();
    // What a suppressed component holds goes with it.
    loop {
        let before = dropped.len();
        for row in occurrences.iter() {
            if let (Some(id), Some(parent)) = (
                row.get("id").and_then(Value::as_str),
                row.pointer("/parent/occurrence").and_then(Value::as_str),
            ) {
                if dropped.contains(parent) {
                    dropped.insert(id.to_owned());
                }
            }
        }
        if dropped.len() == before {
            break;
        }
    }
    occurrences.retain(|row| {
        !row.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| dropped.contains(id))
    });
    for name in top {
        report.push_at(
            Stage::Map,
            Severity::Dropped,
            format!("occurrence \"{name}\""),
            "suppressed in the SolidWorks file, which does not load a suppressed component; left out"
                .to_owned(),
        );
    }
}

/// Whether the source suppresses an occurrence. cadmpeg states `suppressed` on the occurrence
/// itself where the source holds the instance out of the product: Inventor's and Solid Edge's
/// suppressed components. There the component is neither shown nor counted, so it is placed
/// hidden. Suppression an override states (Fusion's selection of a stored layout) never
/// reaches here: the placed tree leaves that occurrence out. (SolidWorks' suppressed components are
/// left out before this, see `leave_out_solidworks_suppressed`; STEP, FreeCAD and Onshape state
/// none.)
fn suppresses(occurrence: &Value) -> bool {
    occurrence.get("suppressed").and_then(Value::as_bool) == Some(true)
}

/// Whether an occurrence is placed hidden: the source suppresses it or hides it, or every
/// body of the part it places (`part_hidden`) is hidden. Suppression wins over `visible`.
fn occurrence_hidden(occurrence: &Value, part_hidden: bool) -> bool {
    suppresses(occurrence)
        || occurrence.get("visible").and_then(Value::as_bool) == Some(false)
        || part_hidden
}

/// Reports the occurrences placed hidden because the source suppresses them.
fn note_suppressed(suppressed: &[String], report: &mut Report) {
    if suppressed.is_empty() {
        return;
    }
    let shown: Vec<&str> = suppressed.iter().take(5).map(String::as_str).collect();
    report.push(
        Severity::Info,
        "suppressed components",
        format!(
            "{} {word_component} the source suppresses {verb_component} placed hidden, at their position ({}{}); \
             show them in SolidCraft to use them",
            suppressed.len(),
            shown.join(", "),
            if suppressed.len() > shown.len() {
                ", ..."
            } else {
                ""
            },
                word_component = if suppressed.len() == 1 { "component" } else { "components" },
                verb_component = if suppressed.len() == 1 { "is" } else { "are" }),
    );
}

/// Decodes one file, without reading the parts an assembly places.
pub(crate) type Decode<'a> = dyn Fn(Format, &Path, &mut Report) -> Result<Model, Error> + 'a;

/// Reads `input` with `decode` and, for an assembly, the parts and sub-assemblies it places,
/// found by `finder`, inside the assemblies whose files are in `open` (outermost first), so
/// an assembly that places itself, directly or not, is refused instead of read forever.
pub(crate) fn read(
    format: Format,
    input: &Path,
    report: &mut Report,
    decode: &Decode,
    finder: &Finder,
    open: &mut Vec<PathBuf>,
) -> Result<Model, Error> {
    read_cached(
        format,
        input,
        report,
        decode,
        finder,
        open,
        &mut SolidWorksReads::new(),
        None,
    )
    .map(Rc::unwrap_or_clone)
}

/// Release saved display meshes after decode validation, before any conversion-side
/// serialization. SolidWorks conversion uses exact bodies and history instead.
pub(crate) fn release_solidworks_display(model: &mut Model, report: &mut Report) {
    model.keep_preview(report);
    crate::source_shape::keep_released(model, report);
    // Preserve the names used to redact anonymous loss reports, without expanding
    // vertex/triangle arrays into a JSON value just to visit their metadata.
    for mesh in &model.ir.model.tessellations {
        if let Some(source) = &mesh.source_object {
            for path in &source.instance_path {
                crate::names::saw_stored(path, report);
            }
        }
        for coordinates in mesh.texture_coordinates() {
            crate::names::saw_stored(coordinates.name.as_str(), report);
        }
    }
    model.ir.release_meshes();
    for binding in &model.ir.model.appearance_bindings {
        if (binding.target.path.is_some() || binding.target.state.is_some())
            && matches!(
                binding.target.entity,
                cadmpeg_ir::appearance::AppearanceTarget::Tessellation(_)
                    | cadmpeg_ir::appearance::AppearanceTarget::TriangleGroup { .. }
            )
        {
            report.push_appearance(
                model.unplaced_appearance_cause(binding),
                model.unplaced_appearance_binding(binding),
            );
        }
    }
    model.ir.retain_appearance_bindings(|binding| {
        !matches!(
            binding.target.entity,
            cadmpeg_ir::appearance::AppearanceTarget::Tessellation(_)
                | cadmpeg_ir::appearance::AppearanceTarget::TriangleGroup { .. }
        )
    });
}

// Configuration selections have separate decoded model cache entries.
// Cache decoded models, not resolved trees: cycle and depth checks depend on ancestors.
type SolidWorksReads =
    BTreeMap<(PathBuf, Option<String>), Result<std::rc::Rc<Model>, (Stage, String)>>;

#[allow(clippy::too_many_arguments)] // Decode context plus the occurrence configuration.
fn read_cached(
    format: Format,
    input: &Path,
    report: &mut Report,
    decode: &Decode,
    finder: &Finder,
    open: &mut Vec<PathBuf>,
    reads: &mut SolidWorksReads,
    configuration: Option<&str>,
) -> Result<Rc<Model>, Error> {
    let key = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
    let cache_key = (key.clone(), configuration.map(str::to_owned));
    let cacheable = matches!(format, Format::SolidWorksPart | Format::SolidWorksAssembly);
    let mut model = match reads.get(&cache_key) {
        Some(Ok(source)) => Rc::clone(source),
        _ => {
            let base_key = (key.clone(), None);
            let source = match reads.get(&base_key) {
                Some(Ok(source)) => Rc::clone(source),
                _ => {
                    let mut source = decode(format, input, report)?;
                    // A part waits while the assembly's others are read: their history rows
                    // are not all held at once.
                    if !open.is_empty() {
                        source.ir.release_history();
                    }
                    if cacheable {
                        release_solidworks_display(&mut source, report);
                    }
                    let source = Rc::new(source);
                    if cacheable {
                        reads.insert(base_key, Ok(Rc::clone(&source)));
                    }
                    source
                }
            };
            let selected = configuration
                .and_then(|requested| solidworks::select_configuration(&source, requested, report));
            let model = selected
                .map(|mut selected| {
                    if cacheable {
                        release_solidworks_display(&mut selected, report);
                    }
                    if !open.is_empty() {
                        selected.ir.release_history();
                    }
                    Rc::new(selected)
                })
                .unwrap_or(source);
            if cacheable {
                reads.insert(cache_key, Ok(Rc::clone(&model)));
            }
            model
        }
    };
    if matches!(format, Format::SolidEdgePart | Format::SolidEdgeSheetMetal) {
        linked_copy::attach(Rc::make_mut(&mut model), input, report, decode, finder);
    }
    if format.is_assembly() || format == Format::FreeCadDocument {
        if open.contains(&key) {
            return Err(Error::Assembly(
                "the assembly places itself through its sub-assemblies".to_owned(),
            ));
        }
        if open.len() >= MAX_DEPTH {
            return Err(Error::Assembly(format!(
                "sub-assemblies nest deeper than Dutchman's limit of {MAX_DEPTH}"
            )));
        }
        if format == Format::FreeCadDocument {
            freecad::keep_loose_bodies_as_a_part(Rc::make_mut(&mut model))?;
        }
        open.push(key);
        let resolved = if format == Format::FreeCadDocument {
            freecad::resolve(&model, input, report, decode, finder, open)
        } else if format == Format::SolidWorksAssembly {
            solidworks::resolve(&model, input, report, decode, finder, open, reads)
        } else {
            resolve(&model, input, report, decode, finder, open).map(Some)
        };
        open.pop();
        Rc::make_mut(&mut model).assembly = resolved?;
    }
    Ok(model)
}

/// Preserve a Solid Edge link whose file is unavailable, including its source pose.
#[allow(clippy::too_many_arguments)]
fn keep_solid_edge_empty(
    model: &Model,
    occurrence: &Value,
    name: &Option<String>,
    file: &str,
    folder: &Path,
    reason: &str,
    report: &mut Report,
    parts: &mut Vec<Model>,
    identities: &mut Vec<Option<String>>,
    placements: &mut Vec<Placement>,
) -> Result<(), Error> {
    if parts.len() >= MAX_PARTS {
        return Err(Error::Assembly(format!(
            "over Dutchman's limit of {MAX_PARTS} part files"
        )));
    }
    let mut empty = model.clone();
    *empty.ir = cadmpeg_ir::CadIr::empty();
    empty.assembly = None;
    empty.name = file.to_owned();
    empty.source_file = None;
    let part = parts.len();
    parts.push(empty);
    identities.push(None);
    placements.push(Placement {
        name: name.clone(),
        part,
        transform: transform(occurrence).map_err(Error::Assembly)?,
        hidden: occurrence_hidden(occurrence, false),
        unproven: false,
    });
    report.push_at(Stage::Input, Severity::Dropped, name.as_deref().unwrap_or(file),
        format!("Solid Edge reference {file} could not be found beside {} or in the search folders: {reason}; its empty occurrence is kept", folder.display()));
    Ok(())
}

/// Reads the parts the assembly `model`, read from `input`, places, found by `finder`. A
/// placement whose part cannot be found or read is left out and reported; an assembly with
/// none left is an error.
pub(crate) fn resolve(
    model: &Model,
    input: &Path,
    report: &mut Report,
    decode: &Decode,
    finder: &Finder,
    open: &mut Vec<PathBuf>,
) -> Result<Assembly, Error> {
    let wire = products::occurrences(&model.ir.model).map_err(Error::Assembly)?;
    // The unproven-position check reads the placed rows and the native xref records.
    let native = serde_json::to_value(&model.ir.native)
        .map_err(|err| Error::Decode(format!("cannot read the assembly positions: {err}")))?;
    let unproven = poses::unproven(
        &serde_json::json!({"model": {"occurrences": wire.clone()}, "native": native}),
        report,
    );
    let mut occurrences: Vec<&Value> = wire
        .as_array()
        .map(|rows| rows.iter().collect())
        .unwrap_or_default();
    if occurrences.len() > MAX_PLACEMENTS {
        return Err(Error::Decode(format!(
            "the assembly places {} parts, over Dutchman's limit of {MAX_PLACEMENTS}",
            occurrences.len()
        )));
    }
    occurrences.sort_by_key(|row| row.get("ordinal").and_then(Value::as_u64));

    let solid_edge = Format::from_path(input) == Some(Format::SolidEdgeAssembly);
    let folder = input_folder(input);
    let mut parts: Vec<Model> = Vec::new();
    let mut identities = Vec::new();
    // Each file read, once: its part, or the stage and reason it could not be read.
    let mut by_file: BTreeMap<PathBuf, Result<usize, (Stage, String)>> = BTreeMap::new();
    let mut placements = Vec::new();
    let mut left_out: Vec<LeftOut> = Vec::new();
    let mut nested = 0usize;
    let mut suppressed_names: Vec<String> = Vec::new();
    for occurrence in &occurrences {
        let name = occurrence
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let subject = format!("occurrence \"{}\"", name.as_deref().unwrap_or("unnamed"));
        if occurrence.pointer("/parent/kind").and_then(Value::as_str) != Some("root") {
            nested += 1;
            continue;
        }
        let Some(stored) = occurrence
            .pointer("/prototype/document/path")
            .and_then(Value::as_str)
        else {
            if solid_edge {
                keep_solid_edge_empty(
                    model,
                    occurrence,
                    &name,
                    "unread reference",
                    folder,
                    "the referenced file name is not supported yet",
                    report,
                    &mut parts,
                    &mut identities,
                    &mut placements,
                )?;
                continue;
            }
            leave_out(
                report,
                &mut left_out,
                (&subject, &name, None),
                Stage::Input,
                "its part is not in a separate file Dutchman can find".to_owned(),
            );
            continue;
        };
        let file = file_name(stored);
        let format = match Format::from_path(Path::new(file)) {
            Some(format @ (Format::InventorPart | Format::InventorAssembly)) if !solid_edge => {
                format
            }
            Some(
                format @ (Format::SolidEdgePart
                | Format::SolidEdgeSheetMetal
                | Format::SolidEdgeAssembly),
            ) if solid_edge => format,
            _ => {
                leave_out(
                    report,
                    &mut left_out,
                    (&subject, &name, Some(file)),
                    Stage::Input,
                    format!("{file}: not an Inventor part or assembly"),
                );
                continue;
            }
        };
        let path =
            match if solid_edge {
                finder.sibling_first(file, folder)
            } else {
                finder.inventor(stored, folder)
            } {
                Ok(found) => {
                    crate::names::saw_path(&found.path, report);
                    if crate::locate::inventor_backup(&found.path) {
                        report.push_at(Stage::Input, Severity::Info, file,
                        "used an OldVersions copy because no current file of this name was found");
                    }
                    if let Some((count, used)) = found.ambiguous {
                        crate::names::saw_stored(&used, report);
                        report.push_at(
                            Stage::Input,
                            Severity::Info,
                            file,
                            format!("{count} files in the project have this name; used \"{used}\""),
                        );
                    }
                    found.path
                }
                Err(missing) => {
                    if solid_edge {
                        keep_solid_edge_empty(
                            model,
                            occurrence,
                            &name,
                            file,
                            folder,
                            &missing.to_string(),
                            report,
                            &mut parts,
                            &mut identities,
                            &mut placements,
                        )?;
                        continue;
                    }
                    leave_out(
                        report,
                        &mut left_out,
                        (&subject, &name, Some(file)),
                        Stage::Input,
                        format!("{file}: {missing}"),
                    );
                    continue;
                }
            };
        let part = match by_file.get(&path) {
            Some(known) => known.clone(),
            None => {
                let read = if parts.len() >= MAX_PARTS {
                    Err((
                        Stage::Input,
                        format!("over Dutchman's limit of {MAX_PARTS} part files"),
                    ))
                } else {
                    let mut part_report = Report::default();
                    let result = read(format, &path, &mut part_report, decode, finder, open)
                        .map_err(|err| (err.stage(), err.to_string()));
                    report.append_prefixed(part_report, file);
                    result.map(|part| {
                        parts.push(part);
                        identities.push(Some(format!("file {}", path.display())));
                        parts.len() - 1
                    })
                };
                if let Err((stage, why)) = &read {
                    report.push_at(*stage, Severity::Dropped, file, why.clone());
                }
                by_file.insert(path, read.clone());
                read
            }
        };
        let part = match part {
            Ok(part) => part,
            Err((stage, why)) => {
                // The file's own loss says why; this one which placement it costs.
                report.push_at(
                    stage,
                    Severity::Dropped,
                    subject.clone(),
                    format!("{file} could not be read"),
                );
                left_out.push(LeftOut {
                    name: name.clone(),
                    file: Some(file.to_owned()),
                    reason: format!("{file} could not be read: {why}"),
                    stage,
                });
                continue;
            }
        };
        match transform(occurrence) {
            Ok(transform) => {
                if suppresses(occurrence) {
                    suppressed_names.push(name.clone().unwrap_or_else(|| file.to_owned()));
                }
                let hidden = occurrence_hidden(occurrence, parts.get(part).is_some_and(all_hidden));
                placements.push(Placement {
                    unproven: occurrence
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| unproven.contains(id)),
                    hidden,
                    name,
                    part,
                    transform,
                });
            }
            Err(why) => leave_out(
                report,
                &mut left_out,
                (&subject, &name, Some(file)),
                Stage::Map,
                why,
            ),
        }
    }
    note_suppressed(&suppressed_names, report);
    if nested > 0 {
        report.push(
            Severity::Info,
            "assembly",
            format!(
                "{nested} occurrences inside sub-assemblies are read from the sub-assembly files"
            ),
        );
    }
    // An assembly that places nothing, as Inventor's own templates do, is empty: there is
    // nothing to search for, so it converts as an empty design.
    if occurrences.is_empty() {
        report.push(
            Severity::Info,
            "assembly",
            "the assembly places no parts: it is empty, as Inventor's assembly templates are",
        );
    } else if placements.is_empty() {
        return Err(nothing_placed(&left_out));
    }
    Ok(Assembly {
        own_part: None,
        parts: parts.into(),
        placements,
        joints: Vec::new(),
        left_out,
        held: Vec::new(),
        joint_notes: Vec::new(),
        stored_placements: Vec::new(),
        identities,
        definitions: Vec::new(),
    })
}

/// The refusal of an assembly that places nothing because every part is in `left_out`: a file
/// without any part would pass for a finished conversion.
pub fn nothing_placed(left_out: &[LeftOut]) -> Error {
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for left in left_out {
        // Remove the per-file prefix so repeated failures count together.
        let reason = left
            .file
            .as_ref()
            .and_then(|file| left.reason.strip_prefix(file))
            .unwrap_or(&left.reason)
            .trim_start_matches(": ")
            .to_owned();
        *reasons.entry(reason).or_default() += 1;
    }
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let summary = reasons
        .iter()
        .take(5)
        .map(|(reason, count)| format!("{count}: {reason}"))
        .collect::<Vec<_>>()
        .join("; ");
    // Only parts in files of their own can lie in another folder.
    let elsewhere = if left_out.iter().any(|left| left.file.is_some()) {
        "; if they are elsewhere, give the project folder that holds them"
    } else {
        ""
    };
    Error::Assembly(format!(
        "none of the assembly's parts could be found or read ({summary}){elsewhere}"
    ))
}

/// Reports the placement `who` (its loss subject, its name and the file it places) left out
/// at `stage` for `reason`, and keeps it for the completeness count.
fn leave_out(
    report: &mut Report,
    left_out: &mut Vec<LeftOut>,
    (subject, name, file): (&str, &Option<String>, Option<&str>),
    stage: Stage,
    reason: String,
) {
    report.push_at(stage, Severity::Dropped, subject, reason.clone());
    left_out.push(LeftOut {
        name: name.clone(),
        file: file.map(str::to_owned),
        reason,
        stage,
    });
}

/// Arenas a component's own geometry never reaches into: other components' bodies are kept
/// out by not following `bodies`, and these hold structure and history, not geometry.
pub(crate) const NOT_GEOMETRY: [&str; 6] = [
    "bodies",
    "product_definitions",
    "occurrences",
    "assembly_joints",
    "features",
    "configurations",
];

/// What became of a design's own components.
pub(crate) enum Components {
    /// The design places no components of its own.
    None,
    /// They can be written as an assembly, which carries why each joint was left out.
    Assembly(Box<Assembly>),
    /// They cannot, for this reason; the design converts as stored.
    Unplaceable(String),
}

/// The components a design defines and places itself (as Fusion designs do), as an assembly
/// of part models each holding only its component's bodies, plus the design's loose bodies.
pub(crate) fn local(
    model: &Model,
    external: &ExternalParts,
    threads: usize,
    positions: crate::PartPositions,
    report: &mut Report,
) -> Components {
    match local_components_with_threads(model, external, threads, positions, report) {
        Ok(Some((assembly, _))) => Components::Assembly(Box::new(assembly)),
        Ok(None) => Components::None,
        Err(reason) => Components::Unplaceable(reason),
    }
}

/// An Onshape assembly as cadmpeg nests it, with `parts` filling each occurrence of a part
/// (see [`crate::onshape::assembly::placed_parts`]) and its mates as joints.
#[cfg(feature = "onshape")]
pub(crate) fn onshape(
    model: &Model,
    parts: &ExternalParts,
    report: &mut Report,
) -> Result<Assembly, Error> {
    let smart = crate::PartPositions::Smart;
    match local_components_with_threads(model, parts, 1, smart, report) {
        Ok(Some((assembly, _))) => Ok(assembly),
        Ok(None) => Err(Error::Decode(
            "The Onshape assembly places no parts; fetch a new assembly bundle".into(),
        )),
        Err(reason) => Err(Error::Decode(format!(
            "The Onshape assembly cannot be placed: {reason}"
        ))),
    }
}

/// The components a design defines and places itself, as an assembly of part models each
/// holding only its component's bodies, plus the design's loose bodies; `None` when it places
/// no components of its own, `Err` with the reason when they cannot be placed.
pub fn local_assembly(model: &Model) -> Result<Option<Assembly>, String> {
    local_assembly_with_positions(model, crate::PartPositions::Smart)
}

/// Build a decoded model at a selected position policy, reusing its source CADIR.
pub fn local_assembly_with_positions(
    model: &Model,
    positions: crate::PartPositions,
) -> Result<Option<Assembly>, String> {
    Ok(local_components_with_threads(
        model,
        &BTreeMap::new(),
        1,
        positions,
        &mut Report::default(),
    )?
    .map(|(assembly, _)| assembly))
}

/// [`local_assembly`], with why each joint left out was.
#[cfg(test)]
fn local_components(model: &Model) -> Result<Option<(Assembly, Vec<String>)>, String> {
    local_components_with(model, &BTreeMap::new())
}

/// The folder an assembly's part files are looked for in first: the input's own folder, or the
/// current folder for a bare file name (whose `parent()` is an empty path, not `None`).
pub(crate) fn input_folder(input: &Path) -> &Path {
    input
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Designs read from other files that fill an occurrence, by the occurrence's id: each with
/// its number among the designs read, or the placement left out and why.
pub(crate) type ExternalParts = BTreeMap<String, Result<(usize, std::rc::Rc<Model>), LeftOut>>;

#[cfg(test)]
fn local_components_with(
    model: &Model,
    external: &ExternalParts,
) -> Result<Option<(Assembly, Vec<String>)>, String> {
    local_components_with_threads(
        model,
        external,
        1,
        crate::PartPositions::LastShown,
        &mut Report::default(),
    )
}

fn local_components_with_threads(
    model: &Model,
    external: &ExternalParts,
    threads: usize,
    positions: crate::PartPositions,
    report: &mut Report,
) -> Result<Option<(Assembly, Vec<String>)>, String> {
    let (source, mut document) = slicing::Source::of(&model.ir)?;
    if studio_of_loose_parts(&document) {
        return Ok(None);
    }
    restore_sketch_profiles(&mut document, &source.sketch_profile_counts()?);
    // An Onshape instance of one part of a studio names it as a representation. Its part is
    // built already (in `external`), so the placed tree needs only its place.
    for row in document
        .pointer_mut("/model/occurrences")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let built = row
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with("onshape:") && external.contains_key(id));
        if let Some(fields) = row.as_object_mut().filter(|_| built) {
            fields.remove("representation");
        }
    }
    if let Some(model) = document.get_mut("model") {
        products::project(model)?;
    }
    let components = local_components_in_document(
        model, external, threads, positions, report, &source, document,
    );
    drop(source);
    if matches!(components, Ok(Some(_))) {
        // Each component has its own history now; the design's own sketches are still written.
        model.ir.keep_sketch_rows();
    }
    components
}

/// Whether this is an Onshape Part Studio whose STEP export lists several parts as products
/// that nothing places. Its parts share one history: a split, shell, cut or pattern belongs to
/// no single part's product, so a history cut up by product would lose it.
fn studio_of_loose_parts(document: &Value) -> bool {
    let arena = |name: &str| {
        document
            .get("model")
            .and_then(|model| model.get(name))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    arena("occurrences").is_empty()
        && arena("features").iter().any(|feature| {
            feature
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with("onshape:"))
        })
        && arena("product_definitions")
            .iter()
            .filter(|definition| {
                definition
                    .get("bodies")
                    .and_then(Value::as_array)
                    .is_some_and(|bodies| !bodies.is_empty())
            })
            .nth(1)
            .is_some()
}

/// Takes out each Fusion occurrence that states no placement: no transform of its own and no
/// displayed pose that moved it off the stand-in identity. What it holds goes with it. A linked
/// design that isn't in the file is left out for that reason instead, whatever its placement.
fn refuse_unstated_placements(
    document: &mut Value,
    displayed: &BTreeSet<String>,
    external: &ExternalParts,
    keep_empty_links: bool,
    report: &mut Report,
) -> Vec<LeftOut> {
    let mut left_out = Vec::new();
    let Some(rows) = document
        .pointer_mut("/model/occurrences")
        .and_then(Value::as_array_mut)
    else {
        return left_out;
    };
    let mut refused = BTreeSet::<String>::new();
    let holders: BTreeSet<String> = rows
        .iter()
        .filter_map(|row| row.pointer("/parent/occurrence").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    for row in rows.iter() {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let fusion = ["native_ref", "id"].iter().any(|key| {
            row.get(key)
                .and_then(Value::as_str)
                .is_some_and(|value| value.starts_with("f3d:"))
        });
        if fusion
            && row.get(products::UNSTATED).and_then(Value::as_bool) == Some(true)
            && !displayed.contains(id)
            && transform(row).is_ok_and(|placed| placed == IDENTITY)
        {
            if matches!(scope(row), Some("external" | "unresolved"))
                && !external.contains_key(id)
                && !holders.contains(id)
            {
                // The missing-link record counts it. It is left in place to be reported
                // with the other linked designs, unless empty links are kept: it must
                // not be kept at the origin.
                if keep_empty_links {
                    refused.insert(id.to_owned());
                }
                continue;
            }
            refused.insert(id.to_owned());
            let name = row.get("name").and_then(Value::as_str).map(str::to_owned);
            leave_out(
                report,
                &mut left_out,
                (name.as_deref().unwrap_or("component"), &name, None),
                Stage::Map,
                "the design states no placement for this component, so it and what it holds \
                 are left out"
                    .to_owned(),
            );
        }
    }
    // Rows are in tree order, but a second pass keeps this independent of it.
    let mut gone = refused.clone();
    loop {
        let before = gone.len();
        for row in rows.iter() {
            if row
                .pointer("/parent/occurrence")
                .and_then(Value::as_str)
                .is_some_and(|parent| gone.contains(parent))
            {
                if let Some(id) = row.get("id").and_then(Value::as_str) {
                    gone.insert(id.to_owned());
                }
            }
        }
        if gone.len() == before {
            break;
        }
    }
    rows.retain(|row| {
        row.get("id")
            .and_then(Value::as_str)
            .is_none_or(|id| !gone.contains(id))
    });
    left_out
}

/// Takes out each occurrence whose component the decoder could not resolve (an Onshape part
/// studio or document the bundle does not hold), and records it as left out. The decoder's own
/// loss for the reference is already in the report; the occurrence is not kept as an empty
/// placement, so the others are placed as stated.
fn leave_out_unresolved_references(
    document: &mut Value,
    external: &ExternalParts,
    report: &mut Report,
) -> Vec<LeftOut> {
    let mut left_out = Vec::new();
    let Some(rows) = document
        .pointer_mut("/model/occurrences")
        .and_then(Value::as_array_mut)
    else {
        return left_out;
    };
    rows.retain(|row| {
        let flagged = row
            .get(products::UNRESOLVED_REFERENCE)
            .and_then(Value::as_bool)
            == Some(true);
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        if !flagged || external.contains_key(id) {
            return true;
        }
        let name = row.get("name").and_then(Value::as_str).map(str::to_owned);
        leave_out(
            report,
            &mut left_out,
            (name.as_deref().unwrap_or("component"), &name, None),
            Stage::Map,
            "the file does not hold the part this component places (its part studio or \
             document is missing), so it is left out"
                .to_owned(),
        );
        false
    });
    left_out
}

/// A decoder may retain a sketch selection beside a fallback historical face.
/// Restore that resolved selection before slicing so its sketch comes along too.
fn restore_sketch_profiles(document: &mut Value, sketches: &BTreeMap<String, usize>) {
    let Some(features) = document
        .pointer_mut("/model/features")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for feature in features {
        let replacement = (|| {
            let profile = feature.pointer("/definition/value/value/profile/value")?;
            if profile.get("kind")?.as_str()? != "historical_faces" {
                return None;
            }
            let properties = feature.get("source_properties")?;
            let sketch = properties.get("historical_face_sketch")?.as_str()?;
            let namespace = feature
                .get("id")?
                .as_str()?
                .split_once('@')
                .map(|(prefix, _)| prefix);
            let qualified = namespace.and_then(|prefix| {
                sketch
                    .strip_prefix("f3d:")
                    .map(|suffix| format!("{prefix}@{suffix}"))
            });
            let sketch = if sketches.contains_key(sketch) {
                sketch.to_owned()
            } else {
                qualified?
            };
            let count = *sketches.get(&sketch)?;
            let indices = properties.get("historical_face_profiles")?.as_str()?;
            if indices.len() > 100_000 {
                return None;
            }
            let profiles = indices
                .split(',')
                .map(|n| n.parse::<usize>().ok().filter(|i| *i < count))
                .collect::<Option<Vec<_>>>()?;
            if profiles.is_empty() {
                return None;
            }
            Some(
                serde_json::json!({"kind": "sketch_profiles", "value": {"sketch": sketch, "profiles": profiles}}),
            )
        })();
        if let (Some(replacement), Some(profile)) = (
            replacement,
            feature.pointer_mut("/definition/value/value/profile/value"),
        ) {
            *profile = replacement;
        }
    }
}

fn local_components_in_document(
    model: &Model,
    external: &ExternalParts,
    threads: usize,
    positions: crate::PartPositions,
    report: &mut Report,
    source: &slicing::Source,
    mut document: Value,
) -> Result<Option<(Assembly, Vec<String>)>, String> {
    source_occurrence_order(&mut document);
    resolve_keyed_joints(&mut document);
    let displayed = poses::select(model, &mut document, positions, report)?;
    // Keep the identities of bodies covered by explicit placement refusals.
    // The final body audit must not report those same omissions a second time.
    let before_refusal: Vec<(String, String)> = document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row.get("id")?.as_str()?.to_owned(),
                row.pointer("/prototype/definition")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    let keep_empty_links = model.ir.geometry.bodies.is_empty();
    let mut unstated = refuse_unstated_placements(
        &mut document,
        &displayed,
        external,
        keep_empty_links,
        report,
    );
    unstated.extend(leave_out_unresolved_references(
        &mut document,
        external,
        report,
    ));
    let remaining: BTreeSet<&str> = document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    let refused_definitions: BTreeSet<&str> = before_refusal
        .iter()
        .filter(|(id, _)| !remaining.contains(id.as_str()))
        .map(|(_, definition)| definition.as_str())
        .collect();
    let refused_bodies: BTreeSet<&str> = document
        .pointer("/model/product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| refused_definitions.contains(id))
        })
        .filter_map(|row| row.get("bodies").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let unproven = poses::unproven(&document, report);
    let wire = document.get("model").unwrap_or(&Value::Null);
    let arena = |name: &str| {
        wire.get(name)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    // A design inserted into this one whose contents the file carries (as an .f3z carries
    // its other designs) is an external occurrence holding local ones: it is placed as a
    // sub-assembly of them.
    let all = arena("occurrences");
    if all.len() > MAX_PLACEMENTS {
        return Err(format!("it places over {MAX_PLACEMENTS} components"));
    }
    for row in all.iter().filter(|row| {
        matches!(scope(row), Some("external" | "unresolved"))
            && row.get("id").and_then(Value::as_str).is_some_and(|id| {
                !external.contains_key(id)
                    && !all.iter().any(|child| {
                        child.pointer("/parent/occurrence").and_then(Value::as_str) == Some(id)
                    })
            })
    }) {
        report.push(
            Severity::Dropped,
            row.get("name").and_then(Value::as_str).unwrap_or("linked component"),
            if keep_empty_links {
                "the referenced design is not in this file; its empty occurrence is kept. Export a Fusion .f3z containing the linked design to include its geometry"
            } else {
                "the referenced design is not in this file; its occurrence is left out. Export a Fusion .f3z containing the linked design to include its geometry"
            },
        );
    }
    let mut occurrences: Vec<&Value> = all
        .iter()
        .filter(|row| {
            let filled = row
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| external.contains_key(id));
            match scope(row) {
                Some("local") => true,
                Some("external") => {
                    keep_empty_links
                        || filled
                        || row.get("id").and_then(Value::as_str).is_some_and(|id| {
                            all.iter().any(|child| {
                                scope(child) == Some("local")
                                    && child.pointer("/parent/occurrence").and_then(Value::as_str)
                                        == Some(id)
                            })
                        })
                }
                Some("unresolved") => keep_empty_links || filled,
                _ => filled,
            }
        })
        .collect();
    leave_out_solidworks_suppressed(&mut occurrences, report);
    // An Onshape assembly's parts each come from their own Part Studio (see [`onshape`]): its
    // bodies and appearances here aren't what is written, and its mates are read from the
    // design. A studio read by itself is no assembly, also when it holds only sketches.
    let onshape = model.ir.model.product_definitions.iter().any(|definition| {
        definition.id.as_str().starts_with("onshape:")
            && definition.kind == Some(cadmpeg_ir::products::ProductDefinitionKind::Assembly)
    });
    if occurrences.is_empty() && !onshape {
        if let Some(first) = unstated.first() {
            return Err(first.reason.clone());
        }
        return Ok(None);
    }
    if occurrences.len() > MAX_PLACEMENTS {
        return Err(format!("it places over {MAX_PLACEMENTS} components"));
    }
    occurrences.sort_by_key(|row| row.get("ordinal").and_then(Value::as_u64));

    let mut slices = slicing::Index::new(source, &document);
    slices.doubts = model.ir.doubts().clone();

    let definitions: BTreeMap<&str, &Value> = arena("product_definitions")
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let owned: Vec<&str> = definitions
        .values()
        // The root definition owns the document's loose bodies, rather than a
        // separately placed child. Keep those on the root as before.
        .filter(|row| {
            row.pointer("/storage/kind").and_then(Value::as_str) != Some("file")
                || row.pointer("/storage/source").is_some()
        })
        .filter_map(|row| row.get("bodies").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    // Each occurrence's children, by the id of the occurrence they are placed in.
    let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    let mut roots = Vec::new();
    for occurrence in &occurrences {
        match occurrence.pointer("/parent/kind").and_then(Value::as_str) {
            Some("root") => roots.push(*occurrence),
            _ => {
                let parent = occurrence
                    .pointer("/parent/occurrence")
                    .and_then(Value::as_str)
                    .ok_or("a component placement names no parent")?;
                children.entry(parent).or_default().push(*occurrence);
            }
        }
    }

    // Bodies no component owns are the design's own, placed where they are.
    let mut loose: Vec<&str> = document
        .pointer("/geometry/bodies")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|row| row.get("id")?.as_str())
        .filter(|id| !owned.contains(id))
        .collect();
    if onshape {
        loose.clear();
    }
    let prepared = prepare_slices(
        model,
        &slices,
        &definitions,
        &occurrences,
        &loose,
        threads,
        report,
    );
    let mut layouts = Layouts::default();
    for occurrence in &occurrences {
        layouts.classify(occurrence, &children, external, 0);
    }
    let mut tree = Tree {
        studio_steps: std::cell::OnceCell::new(),
        unproven,
        prepared,
        external,
        external_built: BTreeMap::new(),
        left_out: unstated,
        all_owned: loose.is_empty(),
        some_owned: !owned.is_empty(),
        unattributed: Vec::new(),
        suppressed: Vec::new(),
        component_names: BTreeMap::new(),
        model,
        slices: &slices,
        definitions,
        children,
        layouts,
        variants: BTreeMap::new(),
        own_bodies: BTreeMap::new(),
        built: BTreeMap::new(),
        parts: Vec::new(),
        part_definitions: Vec::new(),
        part_identities: Vec::new(),
        placed: 0,
        open: Vec::new(),
        path: Vec::new(),
        paths: BTreeMap::new(),
    };
    let mut placements = tree.placements(&roots, None)?;
    let split: Vec<usize> = tree
        .variants
        .values()
        .map(Vec::len)
        .filter(|layouts| *layouts > 1)
        .collect();
    if !split.is_empty() {
        report.push(
            Severity::Info,
            "assembly",
            format!(
                "{} components written as {} definitions because their instances hold different layouts",
                split.len(),
                split.iter().sum::<usize>()
            ),
        );
    }
    note_suppressed(&tree.suppressed, report);
    if tree.placed != occurrences.len() {
        return Err(
            "some components are placed inside components the design does not place".to_owned(),
        );
    }
    if !tree.unattributed.is_empty() {
        let mut names = tree.unattributed.clone();
        names.sort();
        names.dedup();
        let shown: Vec<&str> = names.iter().take(5).map(String::as_str).collect();
        report.push(
            Severity::Degraded,
            "components",
            format!(
                "cadmpeg does not say which bodies belong to {} {word_component} ({}{}); they stay \
                 as named empty components and any bodies of theirs are placed with the \
                 design's own, at their stored position",
                names.len(),
                shown.join(", "),
                if names.len() > shown.len() {
                    ", ..."
                } else {
                    ""
                },
                word_component = if names.len() == 1 { "component" } else { "components" }),
        );
    }
    let mut parts = std::mem::take(&mut tree.parts);
    let mut definitions = std::mem::take(&mut tree.part_definitions);
    let mut identities = std::mem::take(&mut tree.part_identities);
    let worlds = world_placements(&occurrences)?;
    let inserted = inserted_designs(&occurrences);
    let aliases = native_joint_aliases(&document);
    let (frame_paths, frame_worlds) = with_joint_aliases(&aliases, &tree.paths, &worlds);
    let mut source_joints = arena("assembly_joints").to_vec();
    freecad_ground_rows(model, &mut source_joints);
    if onshape {
        source_joints.clear();
    }
    let mut member_joints = per_instance_member_joints(&source_joints, &occurrences);
    require_placed_key_paths(&mut member_joints, &frame_paths);
    let all: Vec<&Value> = all.iter().collect();
    // A placement that doesn't read was refused with its part.
    let stated = Stated::read(&all, world_placements(&all).unwrap_or_default());
    let normalized = joint_container_frames(
        &member_joints,
        &aliases,
        &frame_paths,
        &frame_worlds,
        &inserted,
        &stated,
    );
    // The design reader already traverses the scoped timeline. Sorting its rows by
    // identity here would undo that order (joint features have no model-view row).
    let has_design_joints = model.ir.design.features.iter().any(|feature| {
        serde_json::to_value(feature).ok().is_some_and(|row| {
            row.pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("joint")
        })
    });
    let mut ordered: Vec<&Value> = if has_design_joints {
        normalized.iter().collect()
    } else {
        joints_in_timeline_order(&normalized, arena("features"))
    };
    // Solve grounding first while preserving the reader's timeline and exported row order.
    ordered.sort_by_key(|row| {
        row.pointer("/operands/kind").and_then(Value::as_str) != Some("grounded")
    });
    let (joints, mut left_out) = joints(&ordered, &frame_paths, &frame_worlds, &inserted);

    let own_part = if !loose.is_empty() {
        parts.push(tree.sliced(Slice::Loose, &loose, model.name.clone())?);
        definitions.push(None);
        identities.push(None);
        placements.push(Placement {
            unproven: false,
            hidden: parts.last().is_some_and(all_hidden),
            name: None,
            part: parts.len() - 1,
            transform: IDENTITY,
        });
        Some(parts.len() - 1)
    } else {
        None
    };
    // After the last slice: the design's own bodies are sliced just above.
    if let Some(states) = slices.read_states() {
        model.ir.keep_step_bodies(states.step_bodies());
    }
    note_refused_histories(
        slices.refused.lock().map(|r| r.clone()).unwrap_or_default(),
        &tree.component_names,
        report,
    );
    note_declined_steps(
        model,
        &slices
            .declined
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default(),
        report,
    );
    note_fixed_sketches(
        &slices
            .fixed_sketches
            .lock()
            .map(|sketches| sketches.clone())
            .unwrap_or_default(),
        &tree.component_names,
        report,
    );
    for note in slices.unsure.lock().map(|n| n.clone()).unwrap_or_default() {
        report.push_coded(
            Severity::Degraded,
            "components",
            "history/foreign-plane-unsure",
            note,
        );
    }
    let unproven = slices
        .unproven_picks
        .lock()
        .map(|steps| steps.clone())
        .unwrap_or_default();
    if let Some(note) = picked_place::note(&model.ir, &unproven) {
        report.push_coded(
            Severity::Degraded,
            "components",
            "history/profile-position-unusable",
            note,
        );
    }
    // A design's root component is held by what holds the design: the document, or the
    // occurrence that inserts it. cadmpeg names its occurrence `root-…`. A Fusion component
    // grounded to the one it is in is held there too.
    let mut held: Vec<Vec<usize>> = occurrences
        .iter()
        .filter(|row| is_root_component(row))
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .filter_map(|id| tree.paths.get(id))
        .map(|located| located.path.clone())
        .collect();
    held.extend(
        model
            .ir
            .design
            .scopes
            .iter()
            .flat_map(|scope| scope.occurrences.iter())
            .filter(|(id, state)| {
                state.grounded == Some(true) && crate::joints::grounded_to_parent(id.as_str())
            })
            .filter_map(|(id, _)| tree.paths.get(id.as_str()))
            .map(|located| located.path.clone()),
    );
    held.sort();
    held.dedup();
    // Occurrences the file places at the pose it shows them in: their joints are checked
    // where they are, not solved again.
    let mut posed_ids = source_posed(&document);
    posed_ids.extend(displayed);
    let posed: BTreeSet<Vec<usize>> = tree
        .paths
        .iter()
        .filter(|(id, _)| posed_ids.contains(**id))
        .map(|(_, located)| located.path.clone())
        .collect();
    let world_ids = world_posed(&document);
    let world_posed: BTreeSet<Vec<usize>> = tree
        .paths
        .iter()
        .filter(|(id, _)| world_ids.contains(**id))
        .map(|(_, located)| located.path.clone())
        .collect();
    let unstored_ids = unstored_poses(&document);
    let unstored: BTreeSet<Vec<usize>> = tree
        .paths
        .iter()
        .filter(|(id, _)| unstored_ids.contains(**id))
        .map(|(_, located)| located.path.clone())
        .collect();
    let mut assembly = Assembly {
        own_part,
        parts: parts.into(),
        placements,
        joints,
        left_out: tree.left_out,
        held,
        joint_notes: Vec::new(),
        stored_placements: Vec::new(),
        identities,
        definitions,
    };
    // Owned bodies are excluded from the loose-body part. If their definition has
    // no occurrence, no slice writes them; account for that gap explicitly.
    fn written_bodies(assembly: &Assembly, kept: &mut BTreeSet<String>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for part in &assembly.parts {
            if let Some(sub) = &part.assembly {
                written_bodies(sub, kept, depth + 1);
            } else {
                kept.extend(
                    part.ir
                        .geometry
                        .bodies
                        .iter()
                        .map(|body| body.id.to_string()),
                );
            }
        }
    }
    let mut kept_bodies = BTreeSet::new();
    written_bodies(&assembly, &mut kept_bodies, 0);
    let missing = model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| {
            !kept_bodies.contains(body.id.as_str()) && !refused_bodies.contains(body.id.as_str())
        })
        .count();
    // A studio part the assembly doesn't instance is no part of it.
    if missing != 0 && !onshape {
        let reason = "A decoded body belongs to a component with no written occurrence";
        assembly.left_out.extend((0..missing).map(|_| LeftOut {
            name: None,
            file: None,
            reason: reason.to_owned(),
            stage: Stage::Map,
        }));
        report.push_coded(
            Severity::Dropped,
            "component bodies",
            "dutchman/assembly.bodies-without-occurrences",
            format!(
                "{missing} decoded bodies have no written component occurrence and are left out"
            ),
        );
    }
    fn bindings(assembly: &Assembly, kept: &mut BTreeSet<String>) {
        for part in &assembly.parts {
            kept.extend(
                part.ir
                    .model
                    .appearance_bindings
                    .iter()
                    .map(|b| b.id.to_string()),
            );
            if let Some(sub) = &part.assembly {
                bindings(sub, kept);
            }
        }
    }
    let mut kept = BTreeSet::new();
    bindings(&assembly, &mut kept);
    for binding in &model.ir.model.appearance_bindings {
        if !onshape && !kept.contains(binding.id.as_str()) {
            report.push_appearance(
                model.unplaced_appearance_cause(binding),
                model.unplaced_appearance_binding(binding),
            );
        }
    }
    #[cfg(feature = "onshape")]
    if onshape {
        let sites: crate::onshape::assembly::mates::Sites = tree
            .paths
            .iter()
            .map(|(id, located)| {
                let site = world_at(&assembly, &located.path).map(|world| {
                    crate::onshape::assembly::mates::Site {
                        path: located.path.clone(),
                        world,
                    }
                });
                ((*id).to_owned(), site)
            })
            .collect();
        let roots: Vec<&str> = model
            .ir
            .model
            .product_definitions
            .iter()
            .filter(|definition| definition.is_root())
            .filter(|definition| {
                definition.kind == Some(cadmpeg_ir::products::ProductDefinitionKind::Assembly)
            })
            .map(|definition| definition.id.as_str())
            .collect();
        let mates = crate::onshape::assembly::mates::read(&model.ir, &roots, &sites);
        mates.report_left_out(report);
        assembly.joints = mates.joints;
        left_out = mates.notes;
    }
    assembly.remember_placements();
    left_out.extend(
        place_by_joints_with(&mut assembly, &posed, &world_posed, &unstored)
            .into_iter()
            .map(|text| JointNote { text, family: None }),
    );
    let texts = left_out.iter().map(|note| note.text.clone()).collect();
    assembly.joint_notes = left_out;
    Ok(Some((assembly, texts)))
}

/// Joint path UUIDs come from decoded placement records, rather than neutral xref ids.
fn native_joint_aliases(document: &Value) -> Vec<(String, String)> {
    let mut keys = BTreeMap::new();
    for arena in ["design_component_occurrences", "xref_references"] {
        for row in document
            .pointer(&format!("/native/f3d/{arena}"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            let key = row
                .get("occurrence_guid")
                .and_then(Value::as_str)
                .or_else(|| {
                    row.pointer("/placement_source/occurrence_guid")
                        .and_then(Value::as_str)
                });
            if let Some(key) = key {
                keys.insert(id, key);
            }
        }
    }
    document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let actual = row.get("id")?.as_str()?;
            let key = keys.get(row.get("native_ref")?.as_str()?)?;
            Some((format!("{actual}#{key}"), actual.to_owned()))
        })
        .collect()
}

/// Why a joint is left out when the keys that name its component match no placement.
const NOT_HELD: &str = "it joins a component that the file doesn't hold";
/// Why a joint is left out when the keys that name its component match several placements.
const NOT_SAID: &str =
    "it joins a component placed more than once, and the file doesn't say which placement";

/// The key an occurrence id ends in.
fn own_key(id: &str) -> &str {
    id.rsplit(['#', ':']).next().unwrap_or(id)
}

/// A joint path can end in the source's own keys for occurrences (`native_keys`). Complete
/// each such path where the keys, taken together and in order, name exactly one chain of
/// placements below the last occurrence the path holds; else leave the joint out with why.
fn resolve_keyed_joints(document: &mut Value) {
    let keyed = |row: &Value| {
        (0..2).any(|index| {
            row.pointer(&format!(
                "/operands/value/connectors/{index}/operand/native_keys"
            ))
            .is_some()
        })
    };
    let joints = document
        .pointer("/model/assembly_joints")
        .and_then(Value::as_array);
    if !joints.is_some_and(|rows| rows.iter().any(keyed)) {
        return;
    }
    let aliases: BTreeSet<(String, String)> = native_joint_aliases(document)
        .into_iter()
        .filter_map(|(alias, actual)| Some((actual, alias.rsplit_once('#')?.1.to_lowercase())))
        .collect();
    let mut placed = BTreeSet::new();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in listed(document.pointer("/model/occurrences")) {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        placed.insert(id.to_owned());
        if let Some(parent) = row.pointer("/parent/occurrence").and_then(Value::as_str) {
            children
                .entry(parent.to_owned())
                .or_default()
                .push(id.to_owned());
        }
    }
    let Some(rows) = document
        .pointer_mut("/model/assembly_joints")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for row in rows {
        if !keyed(row) {
            continue;
        }
        match complete_keyed_paths(row, &placed, &children, &aliases) {
            Ok(()) => {
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("named_by_key".to_owned(), Value::Bool(true));
                }
            }
            Err(reason) => *row = keyed_left_out(row, reason),
        }
    }
}

/// The row that leaves a joint out for `reason`.
fn keyed_left_out(row: &Value, reason: &str) -> Value {
    serde_json::json!({"id": row.get("id"), "name": row.get("name"),
        "suppressed": row.get("suppressed"), "frame_projection_error": reason})
}

fn complete_keyed_paths(
    row: &mut Value,
    placed: &BTreeSet<String>,
    children: &BTreeMap<String, Vec<String>>,
    aliases: &BTreeSet<(String, String)>,
) -> Result<(), &'static str> {
    for index in 0..2 {
        let Some(operand) = row
            .pointer_mut(&format!("/operands/value/connectors/{index}/operand"))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let Some(keys) = operand.remove("native_keys") else {
            continue;
        };
        let keys: Vec<&str> = listed(Some(&keys))
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let container = operand
            .get_mut("container")
            .and_then(Value::as_object_mut)
            .ok_or(NOT_HELD)?;
        let mut below = listed(container.get("occurrence_path")).to_vec();
        let start = below
            .last()
            .or_else(|| container.get("occurrence"))
            .and_then(Value::as_str)
            .ok_or(NOT_HELD)?;
        if !placed.contains(start) {
            return Err("it joins a component the design does not place");
        }
        let found = keyed_path(start, &keys, children, aliases)?;
        below.extend(found.into_iter().map(Value::String));
        container.insert("occurrence_path".to_owned(), Value::Array(below));
    }
    Ok(())
}

/// The one chain of placements below `start` that `keys` name, outermost first. A placement
/// answers to the key its id ends in, or to the key the file's records give it.
fn keyed_path(
    start: &str,
    keys: &[&str],
    children: &BTreeMap<String, Vec<String>>,
    aliases: &BTreeSet<(String, String)>,
) -> Result<Vec<String>, &'static str> {
    let mut chains: Vec<Vec<&str>> = vec![Vec::new()];
    for key in keys {
        let mut next = Vec::new();
        for chain in &chains {
            let at = chain.last().copied().unwrap_or(start);
            for child in children.get(at).into_iter().flatten() {
                if own_key(child).eq_ignore_ascii_case(key)
                    || aliases.contains(&(child.clone(), key.to_lowercase()))
                {
                    if next.len() >= MAX_PLACEMENTS {
                        return Err(NOT_SAID);
                    }
                    let mut longer = chain.clone();
                    longer.push(child.as_str());
                    next.push(longer);
                }
            }
        }
        chains = next;
    }
    match chains.as_slice() {
        [one] => Ok(one.iter().map(|id| (*id).to_owned()).collect()),
        [] => Err(NOT_HELD),
        _ => Err(NOT_SAID),
    }
}

/// A path completed from keys is used only when every occurrence on it is placed, each inside
/// the one before: otherwise the joint's frame would be read in the wrong component.
fn require_placed_key_paths(rows: &mut [Value], paths: &BTreeMap<&str, Located>) {
    for row in rows
        .iter_mut()
        .filter(|row| row.get("named_by_key").is_some())
    {
        let placed = (0..2).all(|index| {
            let Some(container) = row.pointer(&format!(
                "/operands/value/connectors/{index}/operand/container"
            )) else {
                return true;
            };
            if container.get("kind").and_then(Value::as_str) != Some("occurrence") {
                return true;
            }
            let mut above: Option<&[usize]> = None;
            container
                .get("occurrence")
                .into_iter()
                .chain(listed(container.get("occurrence_path")))
                .all(|id| {
                    let Some(located) = id.as_str().and_then(|id| paths.get(id)) else {
                        return false;
                    };
                    let inside = above.is_none_or(|above| {
                        located.own.len() > above.len() && located.own.starts_with(above)
                    });
                    above = Some(located.own.as_slice());
                    inside
                })
        });
        if !placed {
            *row = keyed_left_out(row, NOT_PLACED);
        }
    }
}

/// `paths` and `worlds` with the native names in `aliases` beside the occurrences' own ids.
fn with_joint_aliases<'a>(
    aliases: &'a [(String, String)],
    paths: &BTreeMap<&'a str, Located>,
    worlds: &BTreeMap<&'a str, Placement3x4>,
) -> (BTreeMap<&'a str, Located>, BTreeMap<&'a str, Placement3x4>) {
    let (mut frame_paths, mut frame_worlds) = (paths.clone(), worlds.clone());
    for (alias, actual) in aliases {
        if alias.rsplit('#').next() == actual.rsplit(['#', ':']).next() {
            continue;
        }
        if let Some(located) = paths.get(actual.as_str()) {
            frame_paths.insert(alias.as_str(), located.clone());
            if let Some(world) = worlds.get(actual.as_str()).copied() {
                frame_worlds.insert(alias.as_str(), world);
            }
        }
    }
    (frame_paths, frame_worlds)
}

/// Why a joint that names a component the design does not place is left out.
const NOT_PLACED: &str = "it joins a component the design does not place";

/// What a joint holds when its part isn't written but the design says where the part is.
const HOLDS_AROUND: &str = "it is written, but it holds the whole component around its part, \
     because the part isn't written";

/// Where the design has its occurrences, with those that aren't written, such as a linked
/// design whose file is missing.
#[derive(Default)]
struct Stated<'a> {
    worlds: BTreeMap<&'a str, Placement3x4>,
    parents: BTreeMap<&'a str, &'a str>,
}

/// What [`Stated::inside`] finds.
enum Inside {
    At(Placement3x4),
    /// The design has no such occurrence there.
    Nowhere,
    /// It has several, and nothing says which is meant.
    Several,
}

impl<'a> Stated<'a> {
    /// The occurrences `rows`, placed in the world at `worlds`.
    fn read(rows: &[&'a Value], worlds: BTreeMap<&'a str, Placement3x4>) -> Self {
        Self {
            worlds,
            parents: rows
                .iter()
                .filter_map(|row| {
                    Some((
                        row.get("id")?.as_str()?,
                        row.pointer("/parent/occurrence")?.as_str()?,
                    ))
                })
                .collect(),
        }
    }

    /// The world placement of the occurrence that `keys` lead to from `holder`, outermost first.
    fn inside(&self, holder: &str, keys: &[&str]) -> Inside {
        let within = |id: &str, holder: &str| {
            let mut at = self.parents.get(id);
            for _ in 0..=MAX_DEPTH {
                match at {
                    Some(parent) if *parent == holder => return true,
                    Some(parent) => at = self.parents.get(parent),
                    None => return false,
                }
            }
            false
        };
        let mut reached = (holder, None);
        for key in keys {
            let uses = products::Uses::of(key);
            let mut found = self
                .worlds
                .iter()
                .filter(|(id, _)| uses.include(id) && within(id, reached.0));
            match (found.next(), found.next()) {
                (Some((id, world)), None) => reached = (id, Some(*world)),
                (None, _) => return Inside::Nowhere,
                _ => return Inside::Several,
            }
        }
        reached.1.map_or(Inside::Nowhere, Inside::At)
    }
}

/// The v11 Fusion legacy projection states nested connector frames in the referenced
/// occurrence, while the assembly builder consumes them in the explicitly named container.
/// Rebase only when decoded UUID bindings identify that occurrence in this insertion.
fn joint_container_frames(
    joints: &[Value],
    aliases: &[(String, String)],
    paths: &BTreeMap<&str, Located>,
    worlds: &BTreeMap<&str, Placement3x4>,
    inserted: &BTreeMap<&str, &str>,
    stated: &Stated<'_>,
) -> Vec<Value> {
    let mut normalized = joints.to_vec();
    for joint in &mut normalized {
        let mut unresolved = false;
        let mut unplaced = false;
        let mut around = false;
        if let Some(connectors) = joint
            .pointer_mut("/operands/value/connectors")
            .and_then(Value::as_array_mut)
        {
            for connector in connectors {
                let operand = connector.get("operand").unwrap_or(&Value::Null);
                let keys: Vec<&str> = listed(operand.pointer("/container/occurrence_path"))
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                let Some(key) = keys.last().copied() else {
                    continue;
                };
                let aliased = aliases
                    .iter()
                    .any(|(alias, _)| alias.rsplit('#').next() == Some(key));
                // A native key alone can name an occurrence the file says no more about.
                if !paths.contains_key(key) && !aliased && !key.contains('#') {
                    continue;
                }
                let frame = connector.get("frame").and_then(matrix);
                let side = side_path(operand, paths, worlds, inserted);
                unplaced |= side.as_ref().is_err_and(|reason| reason == NOT_PLACED);
                let Some((frame, (located, container, leaf))) = frame.zip(side.ok()) else {
                    unresolved = true;
                    continue;
                };
                let uses = products::Uses::of(key);
                let bound = paths.get(key).is_some_and(|path| path.own == located.own)
                    || paths
                        .iter()
                        .any(|(id, path)| path.own == located.own && uses.include(id))
                    || aliases.iter().any(|(alias, actual)| {
                        alias.rsplit('#').next() == Some(key)
                            && paths
                                .get(actual.as_str())
                                .is_some_and(|path| path.own == located.own)
                    });
                let leaf = if bound {
                    leaf
                } else {
                    // The occurrence isn't written, but its holder is, and the design says where
                    // in the holder it is: the joint then holds the holder there.
                    let holder = operand
                        .pointer("/container/occurrence")
                        .and_then(Value::as_str);
                    match holder.map_or(Inside::Nowhere, |holder| stated.inside(holder, &keys)) {
                        Inside::At(leaf) => {
                            around = true;
                            leaf
                        }
                        Inside::Nowhere if !aliased => {
                            unplaced = true;
                            continue;
                        }
                        Inside::Nowhere | Inside::Several => {
                            unresolved = true;
                            continue;
                        }
                    }
                };
                let frame = compose(&compose(&inverse(&container), &leaf), &frame);
                if !frame.iter().flatten().all(|value| value.is_finite()) {
                    unresolved = true;
                    continue;
                }
                if let Some(fields) = connector.as_object_mut() {
                    fields.insert("frame".to_owned(), serde_json::json!(frame));
                }
            }
        }
        let reason = if unplaced {
            NOT_PLACED
        } else if unresolved {
            "a nested joint frame is not supported yet: its source occurrence is not projected; kept the source placements"
        } else {
            if let Some(fields) = joint.as_object_mut().filter(|_| around) {
                let notes = fields
                    .entry("written_notes")
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(notes) = notes.as_array_mut() {
                    notes.push(Value::from(HOLDS_AROUND));
                }
            }
            continue;
        };
        if let Some(fields) = joint.as_object_mut() {
            fields.insert("frame_projection_error".to_owned(), Value::from(reason));
        }
    }
    normalized
}

/// Preserve source traversal order within each holder: CADIR arenas use UUID order,
/// while unnamed occurrences and component variants are numbered by traversal order.
fn source_occurrence_order(document: &mut Value) {
    let mut ranks = BTreeMap::new();
    for arena in ["design_component_occurrences", "xref_references"] {
        for record in document
            .pointer(&format!("/native/f3d/{arena}"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(rank)) = (
                record.get("id").and_then(Value::as_str),
                record
                    .get("record_index")
                    .or_else(|| record.pointer("/placement_source/carrier_record_index"))
                    .and_then(Value::as_u64),
            ) {
                if products::is_member_identity(id) {
                    ranks.insert(id.to_owned(), rank);
                }
            }
        }
    }
    let leaves: BTreeSet<String> = document
        .pointer("/model/product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("occurrences")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        })
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let Some(rows) = document
        .pointer_mut("/model/occurrences")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let mut holders = BTreeMap::<(String, String), Vec<(usize, u64)>>::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(rank) = row
            .get("native_ref")
            .and_then(Value::as_str)
            .and_then(|id| ranks.get(id))
        {
            let Some(definition) = definition_key(row).filter(|id| leaves.contains(*id)) else {
                continue;
            };
            let parent = row
                .pointer("/parent/occurrence")
                .and_then(Value::as_str)
                .unwrap_or_default();
            holders
                .entry((parent.to_owned(), definition.to_owned()))
                .or_default()
                .push((index, *rank));
        }
    }
    for slots in holders.values() {
        let mut ordered: Vec<(u64, Value)> = slots
            .iter()
            .filter_map(|(slot, rank)| Some((*rank, rows.get(*slot)?.clone())))
            .collect();
        ordered.sort_by_key(|(rank, _)| *rank);
        for ((slot, _), (_, row)) in slots.iter().zip(ordered) {
            if let Some(target) = rows.get_mut(*slot) {
                *target = row;
            }
        }
    }
    for (index, row) in rows.iter_mut().enumerate() {
        if let Some(fields) = row.as_object_mut() {
            fields.insert("ordinal".to_owned(), serde_json::json!(index));
        }
    }
}

fn is_root_component(row: &Value) -> bool {
    row.get("file_root_component").and_then(Value::as_bool) == Some(true)
        || row
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.contains("occurrence#root-"))
}

/// The occurrences whose source pose is a world pose of their own: an xref occurrence with a
/// current pose. cadmpeg writes that pose in the occurrence's `transform` slot (and keeps it in
/// the xref record) as a position in the document frame, whatever holds the occurrence, so
/// it does not follow a holder that moves. A joint on it never moves the holders above it.
fn world_posed(document: &Value) -> BTreeSet<String> {
    let posed_refs: BTreeSet<&str> = document
        .pointer("/native/f3d/xref_references")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("current_pose").is_some_and(|pose| !pose.is_null()))
        .filter_map(|row| row.get("id")?.as_str())
        .collect();
    document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|native| posed_refs.contains(native))
        })
        .filter_map(|row| Some(row.get("id")?.as_str()?.to_owned()))
        .collect()
}

/// The occurrences the file stores no pose for: an identity placement whose Fusion record has
/// neither a placement matrix nor a current pose. An occurrence with no record to read is
/// not one: its placement is the pose the file stores.
fn unstored_poses(document: &Value) -> BTreeSet<String> {
    let records = |name: &str| {
        document
            .pointer(&format!("/native/f3d/{name}"))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let unstored_refs: BTreeSet<&str> = records("xref_references")
        .iter()
        .chain(records("design_component_occurrences"))
        .filter(|row| {
            ["transform", "current_pose"]
                .iter()
                .all(|key| row.get(key).is_none_or(Value::is_null))
        })
        .filter_map(|row| row.get("id")?.as_str())
        .collect();
    document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|native| unstored_refs.contains(native))
                && transform(row).is_ok_and(|placed| same(&placed, &IDENTITY))
        })
        .filter_map(|row| Some(row.get("id")?.as_str()?.to_owned()))
        .collect()
}

/// The occurrences placed at a source pose, which a Fusion design
/// stores for some occurrences beside their placements: an external occurrence with a
/// current pose or with poses of the occurrences inside it, and a local occurrence with a
/// current pose. When an inserted design has no current pose of its own, contained poses
/// also protect the child occurrence they name. Read from cadmpeg's Fusion records by the
/// occurrences' native references.
fn source_posed(document: &Value) -> BTreeSet<String> {
    let records = |name: &str| {
        document
            .pointer(&format!("/native/f3d/{name}"))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let posed_refs: BTreeSet<&str> = records("xref_references")
        .iter()
        .chain(records("design_component_occurrences"))
        .filter(|row| {
            row.get("current_pose").is_some_and(|pose| !pose.is_null())
                || row
                    .get("contained_poses")
                    .and_then(Value::as_array)
                    .is_some_and(|poses| !poses.is_empty())
        })
        .filter_map(|row| row.get("id")?.as_str())
        .collect();
    let occurrences = document
        .pointer("/model/occurrences")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut posed: BTreeSet<String> = occurrences
        .iter()
        .filter(|row| {
            row.get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|native| posed_refs.contains(native))
        })
        .filter_map(|row| Some(row.get("id")?.as_str()?.to_owned()))
        .collect();
    // A contained pose names a child record in the referenced design, not just the
    // external occurrence that holds it. Preserve that child's decoded placement too.
    let carriers: BTreeMap<&str, u64> = records("design_component_occurrences")
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row.get("record_index")?.as_u64()?)))
        .collect();
    let references: BTreeMap<&str, &Value> = records("xref_references")
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let by_id: BTreeMap<&str, &Value> = occurrences
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let parent = |row: &Value| {
        row.pointer("/parent/occurrence")
            .and_then(Value::as_str)
            .and_then(|id| by_id.get(id).copied())
    };
    // Record numbers are local to a member. Resolve them only below the nearest
    // inserted occurrence, and refuse ambiguous targets rather than protecting a sibling.
    let mut targets: BTreeMap<(&str, u64), Vec<&Value>> = BTreeMap::new();
    for row in occurrences {
        let Some(record) = row
            .get("native_ref")
            .and_then(Value::as_str)
            .and_then(|id| carriers.get(id))
        else {
            continue;
        };
        let mut up = parent(row);
        for _ in 0..MAX_DEPTH {
            let Some(outer) = up else { break };
            if outer
                .get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|id| references.contains_key(id))
            {
                if let Some(id) = outer.get("id").and_then(Value::as_str) {
                    targets.entry((id, *record)).or_default().push(row);
                }
                break;
            }
            up = parent(outer);
        }
    }
    for ((instance, record), targets) in targets {
        let [target] = targets.as_slice() else {
            continue;
        };
        let Some(outer) = by_id.get(instance) else {
            continue;
        };
        let Some(reference) = outer
            .get("native_ref")
            .and_then(Value::as_str)
            .and_then(|id| references.get(id))
        else {
            continue;
        };
        // The reference's own current pose does not stop its contained poses from naming
        // children: cadmpeg places each of them from its contained pose, so a joint must not
        // solve it again.
        // A component-path pose applies only in the owner chain it names, from
        // the innermost owner outwards. Missing owner indices mean every instance.
        let mut owners = Vec::new();
        let mut up = parent(outer);
        for _ in 0..MAX_DEPTH {
            let Some(owner) = up else { break };
            let Some(index) = owner
                .get("native_ref")
                .and_then(Value::as_str)
                .filter(|id| !products::is_member_identity(id))
                .and_then(|id| carriers.get(id))
            else {
                break;
            };
            owners.push(*index);
            up = parent(owner);
        }
        let matches = reference
            .get("contained_poses")
            .and_then(Value::as_array)
            .is_some_and(|poses| {
                poses.iter().any(|pose| {
                    pose.get("contained_record_index").and_then(Value::as_u64) == Some(record)
                        && pose
                            .get("owner_record_indices")
                            .and_then(Value::as_array)
                            .is_none_or(|path| {
                                path.len() <= owners.len()
                                    && path
                                        .iter()
                                        .zip(&owners)
                                        .all(|(a, b)| a.as_u64() == Some(*b))
                            })
                })
            });
        if matches {
            if let Some(id) = target.get("id").and_then(Value::as_str) {
                posed.insert(id.to_owned());
            }
        }
    }
    posed
}

#[cfg(test)]
/// [`place_by_joints_with`] with no world poses.
fn place_by_joints(assembly: &mut Assembly, posed: &BTreeSet<Vec<usize>>) -> Vec<String> {
    place_by_joints_with(assembly, posed, &BTreeSet::new(), &BTreeSet::new())
}

/// Rebase the connector along with its endpoint when an identity organizer is the
/// movable island. Otherwise a leaf-local frame would be applied to the organizer.
fn lift_identity_joint_side(
    assembly: &Assembly,
    path: &mut Vec<usize>,
    frame: &mut Placement3x4,
    common: usize,
) {
    let original = path.clone();
    let Some(original_world) = world_at(assembly, &original) else {
        return;
    };
    for depth in common.saturating_add(1)..original.len() {
        let Some(candidate) = original.get(..depth) else {
            continue;
        };
        let Some((_, parent)) = candidate.split_last() else {
            continue;
        };
        let (Some(at), Some(above)) = (world_at(assembly, candidate), world_at(assembly, parent))
        else {
            continue;
        };
        if same(&compose(&inverse(&above), &at), &IDENTITY) {
            *frame = compose(&compose(&inverse(&at), &original_world), frame);
            *path = candidate.to_vec();
            break;
        }
    }
}

/// Place joined parts from stored poses and constraints. Closing joints anchor
/// their parts in their common component before open joints solve. When a joint
/// group reaches no anchor, prefer a non-identity stored world pose over an
/// identity partner, then the outermost occurrence, with B first on a tie.
///
/// Identity organizers carry only connected children. A rejected organizer can
/// contain a smaller holder that should travel as a whole; an origin body can
/// also identify a holder when no outside joint independently places its children.
/// Internal joints solve before outer joints, and hold their parts relative to
/// their component so it can still travel. Explicit holder poses stay fixed;
/// isolated leaf pose markers within a posed component yield to closing groups.
/// Conflicting joints remain suppressed so the target solver preserves the result.
///
/// `world_posed` are the posed occurrences whose pose is a world
/// pose (see [`world_posed`]). Such a pose does not follow its holder, so an occurrence a joint
/// names that holds one is held at the pose the file stores for it, rather than solved. When
/// the file stores none (`unstored`, see [`unstored_poses`]), the joint places it, and the
/// world-posed occurrences inside it stay where they are.
fn place_by_joints_with(
    assembly: &mut Assembly,
    posed: &BTreeSet<Vec<usize>>,
    world_posed: &BTreeSet<Vec<usize>>,
    unstored: &BTreeSet<Vec<usize>>,
) -> Vec<String> {
    let mut with_world_pose = posed.clone();
    // The holders of a world pose the file stores no pose for: they pose the parts inside them,
    // but nothing fixes them, so a joint places them.
    let mut released = BTreeSet::new();
    for joint in assembly.joints.iter().filter(|joint| !joint.suppressed) {
        for path in [&joint.a, &joint.b] {
            if !path.is_empty()
                && world_posed
                    .iter()
                    .any(|inner| inner.len() > path.len() && inner.starts_with(path))
            {
                if unstored.contains(path) && !posed.contains(path) {
                    released.insert(path.clone());
                }
                with_world_pose.insert(path.clone());
            }
        }
    }
    let posed = &with_world_pose;
    let mut joints = assembly.joints.clone();
    // An identity holder may need its placement from joints. A joint crossing its boundary
    // places the holder, not only the exact child named by the connector. Joint islands
    // must distinguish that holder from parts placed relative to it by internal joints.
    for joint in &mut joints {
        let common = joint
            .a
            .iter()
            .zip(&joint.b)
            .take_while(|(a, b)| a == b)
            .count();
        lift_identity_joint_side(assembly, &mut joint.a, &mut joint.frame_a, common);
        lift_identity_joint_side(assembly, &mut joint.b, &mut joint.frame_b, common);
    }
    keep_holders_the_joints_agree_on(assembly, posed, &mut joints);
    // A joint the source suppresses neither places a part nor holds one. The solve below
    // suppresses some itself, so this is read before it.
    let active: Vec<usize> = assembly
        .joints
        .iter()
        .enumerate()
        .filter(|(_, joint)| !joint.suppressed)
        .map(|(index, _)| index)
        .collect();
    let mut notes = Vec::new();
    // A placement is held relative to the common ancestor of the joint that placed
    // it. Internal joints therefore do not anchor their holder in the outer design.
    let mut fixed: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
    fixed.insert(Vec::new(), Vec::new());
    fixed.extend(
        posed
            .iter()
            .filter(|path| !released.contains(*path))
            .cloned()
            .map(|path| (path, Vec::new())),
    );
    // A joint between two components holding parts the file poses, which already holds as the
    // file places them, shows both placed in the design: no other joint moves them.
    for (index, row) in assembly.joints.iter().enumerate() {
        let poses_inside = |path: &[usize]| posed.iter().any(|pose| pose.starts_with(path));
        if row.suppressed
            || row.a.starts_with(&row.b)
            || row.b.starts_with(&row.a)
            || !poses_inside(&row.a)
            || !poses_inside(&row.b)
        {
            continue;
        }
        let (Some(a), Some(b)) = (world_at(assembly, &row.a), world_at(assembly, &row.b)) else {
            continue;
        };
        if as_built(&a, &b, row).is_some() {
            let holders = joints.get(index).map(|joint| [&joint.a, &joint.b]);
            for path in [&row.a, &row.b]
                .into_iter()
                .chain(holders.into_iter().flatten())
            {
                hold_in(&mut fixed, path.clone(), &[]);
            }
        }
    }
    let scopes: Vec<Vec<usize>> = joints
        .iter()
        .map(|joint| {
            joint
                .a
                .iter()
                .zip(&joint.b)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| *a)
                .collect()
        })
        .collect();
    let mut closing = BTreeMap::new();
    let mut pose_only = posed.clone();
    // A closing joint is placement evidence before any open joint can disturb it.
    // Keep that evidence in its local scope so an outer joint can still carry it.
    for ((exact, joint), scope) in assembly.joints.iter().zip(&joints).zip(&scopes) {
        if exact.suppressed {
            continue;
        }
        if let (Some(a), Some(b)) = (world_at(assembly, &exact.a), world_at(assembly, &exact.b)) {
            if as_built(&a, &b, exact).is_some() {
                for path in [&exact.a, &exact.b, &joint.a, &joint.b] {
                    hold_in(&mut fixed, path.clone(), scope);
                    hold_in(&mut closing, path.clone(), scope);
                    pose_only.remove(path);
                }
            }
        }
    }
    let prefer_stored: BTreeSet<Vec<usize>> = active
        .iter()
        .filter_map(|&index| joints.get(index))
        .flat_map(|joint| [(&joint.a, &joint.b), (&joint.b, &joint.a)])
        .filter_map(|(side, other)| {
            if side.is_empty() || other.is_empty() {
                return None;
            }
            let (at, partner) = (world_at(assembly, side)?, world_at(assembly, other)?);
            (!same(&at, &IDENTITY) && same(&partner, &IDENTITY)).then(|| side.clone())
        })
        .collect();
    let mut pending = active;
    while !pending.is_empty() {
        // Solve the component's joints before using an inner connector to place its
        // holder. Its connector must be measured after those internal joints solve.
        let deepest = pending
            .iter()
            .filter_map(|&i| scopes.get(i))
            .map(Vec::len)
            .max()
            .unwrap_or(0);
        let scope = pending
            .iter()
            .filter_map(|&i| scopes.get(i))
            .find(|scope| scope.len() == deepest)
            .cloned()
            .unwrap_or_default();
        let reaching = |fixed: &BTreeMap<Vec<usize>, Vec<usize>>| {
            pending.iter().position(|&i| {
                scopes.get(i) == Some(&scope)
                    && joints.get(i).is_some_and(|j| {
                        placed_in(fixed, &j.a, &scope) || placed_in(fixed, &j.b, &scope)
                    })
            })
        };
        if reaching(&fixed).is_none() {
            let outermost = pending
                .iter()
                .filter(|&&i| scopes.get(i) == Some(&scope))
                .filter_map(|&i| joints.get(i))
                .flat_map(|j| [&j.b, &j.a])
                .min_by_key(|path| (!prefer_stored.contains(path.as_slice()), path.len()));
            if let Some(outermost) = outermost {
                hold_in(&mut fixed, outermost.clone(), &scope);
            }
        }
        let next = reaching(&fixed).unwrap_or(0);
        let index = pending.remove(next);
        let Some(mut joint) = joints.get(index).cloned() else {
            continue;
        };
        // Internal joints may have refined the part's pose since island selection.
        // Resolve its connector in the holder's current coordinates before placing it.
        if let Some(exact) = assembly.joints.get(index) {
            for (path, frame, original, original_frame) in [
                (&joint.a, &mut joint.frame_a, &exact.a, &exact.frame_a),
                (&joint.b, &mut joint.frame_b, &exact.b, &exact.frame_b),
            ] {
                if let (Some(holder), Some(part)) =
                    (world_at(assembly, path), world_at(assembly, original))
                {
                    *frame = compose(&compose(&inverse(&holder), &part), original_frame);
                }
            }
        }
        let (Some(a), Some(b)) = (world_at(assembly, &joint.a), world_at(assembly, &joint.b))
        else {
            continue;
        };
        if let Some((motion, frame_b, note)) = as_built(&a, &b, &joint) {
            // The solver may use a holder; the exported joint still names the exact
            // part, so return the adjusted frame to that part's coordinates.
            let frame_b = assembly
                .joints
                .get(index)
                .and_then(|row| world_at(assembly, &row.b))
                .map_or(frame_b, |exact| {
                    compose(&compose(&inverse(&exact), &b), &frame_b)
                });
            if let Some(row) = assembly.joints.get_mut(index) {
                row.motion = motion;
                row.frame_b = frame_b;
            }
            if let Some(note) = note {
                notes.push(format!("joint {}: {note}", index + 1));
            }
            hold_in(&mut fixed, joint.a.clone(), &scope);
            hold_in(&mut fixed, joint.b.clone(), &scope);
            pose_only.remove(&joint.a);
            pose_only.remove(&joint.b);
            if let Some(exact) = assembly.joints.get(index) {
                hold_in(&mut fixed, exact.a.clone(), &scope);
                hold_in(&mut fixed, exact.b.clone(), &scope);
                pose_only.remove(&exact.a);
                pose_only.remove(&exact.b);
            }
            continue;
        }
        // A lone child pose marker is weaker evidence than a group whose joints
        // already close. Keep explicit holder poses, and poses confirmed by another
        // solved joint; only the isolated leaf may move to the closing group.
        for (side, partner) in [(&joint.a, &joint.b), (&joint.b, &joint.a)] {
            if partner != &scope
                && pose_only.contains(side)
                && posed
                    .iter()
                    .any(|outer| outer.len() < side.len() && side.starts_with(outer))
                && assembly_at(assembly, side).is_none()
                && closing
                    .get(partner)
                    .is_some_and(|anchor| scope.starts_with(anchor))
                && !placed_in(&closing, side, &scope)
            {
                fixed.remove(side);
                pose_only.remove(side);
            }
        }
        let reach = compose(&compose(&a, &joint.frame_a), &joint.meeting());
        // An occurrence holds the ones inside it, so moving it to meet one of them moves that
        // one too: of a joint between an occurrence and one inside it, the inner one moves.
        let inside = |outer: &[usize], inner: &[usize]| {
            outer.len() < inner.len() && inner.starts_with(outer)
        };
        let (a_holds_b, b_holds_a) = (inside(&joint.a, &joint.b), inside(&joint.b, &joint.a));
        if a_holds_b && !placed_in(&fixed, &joint.b, &scope) {
            hold_in(&mut fixed, joint.a.clone(), &scope);
        }
        let (a_fixed, b_fixed) = (
            placed_in(&fixed, &joint.a, &scope),
            placed_in(&fixed, &joint.b, &scope),
        );
        // Never move an occurrence that holds a placed one: check the joint instead.
        // A stand-in identity is not an anchor. A placed descendant can supply
        // its missing holder pose, provided that descendant stays in world space.
        let recover_a = a_holds_b && unstored.contains(&joint.a) && b_fixed;
        let recover_b = b_holds_a && unstored.contains(&joint.b) && a_fixed;
        let (a_fixed, b_fixed) = if recover_a {
            (false, true)
        } else if recover_b {
            (true, false)
        } else if (a_fixed && !b_fixed && b_holds_a) || (b_fixed && !a_fixed && a_holds_b) {
            (true, true)
        } else {
            (a_fixed, b_fixed)
        };
        // A pending outer joint may place, from something placed already (a part joined to
        // the origin, say), the part this joint would move or a part inside it. That joint
        // places the part where it goes: this joint then only checks a part it would move, and
        // moves what holds the others without them.
        let moving = match (a_fixed, b_fixed) {
            (true, false) => Some(&joint.b),
            (false, _) => Some(&joint.a),
            (true, true) => None,
        };
        let placed_by_outer: Vec<Vec<usize>> = moving.map_or_else(Vec::new, |moving| {
            pending
                .iter()
                .filter_map(|&k| Some((joints.get(k)?, scopes.get(k)?)))
                .filter(|(_, outer)| outer.len() < scope.len())
                .flat_map(|(other, outer)| {
                    [(&other.a, &other.b), (&other.b, &other.a)]
                        .into_iter()
                        .filter(|(from, to)| {
                            placed_in(&fixed, from, outer)
                                && to.starts_with(moving)
                                && (posed.contains(to.as_slice()) || !placed_in(&fixed, to, outer))
                        })
                        .map(|(_, to)| to.clone())
                        .collect::<Vec<_>>()
                })
                .collect()
        });
        let (a_fixed, b_fixed) = if moving.is_some_and(|moving| placed_by_outer.contains(moving)) {
            (true, true)
        } else {
            (a_fixed, b_fixed)
        };
        let mut stay: Vec<Vec<usize>> =
            placed_by_outer.iter().chain(world_posed).cloned().collect();
        if joint.as_built_group {
            // Only immediate children need compensation: their subtrees follow them.
            for path in [&joint.a, &joint.b] {
                if let Some(inner) = assembly_at(assembly, path) {
                    stay.extend((0..inner.placements.len()).map(|index| {
                        let mut child = path.clone();
                        child.push(index);
                        child
                    }));
                }
            }
        }
        if recover_a {
            stay.push(joint.b.clone());
        }
        if recover_b {
            stay.push(joint.a.clone());
        }
        match (a_fixed, b_fixed) {
            (true, true) => {
                let b_frame = compose(&b, &joint.frame_b);
                // SolidCraft solves the joints when it opens a design, so an active joint that
                // cannot hold its parts would move them away from where the file places them.
                // It is kept, suppressed, for the user to fix or turn back on.
                if !same(&b_frame, &reach) && !joint.suppressed {
                    if let Some(row) = assembly.joints.get_mut(index) {
                        row.suppressed = true;
                        row.conflicting = true;
                    }
                    notes.push(format!(
                        "joint {}: its parts are placed by other joints where it cannot hold them; \
                         it is kept suppressed, so they stay where the file places them",
                        index + 1
                    ));
                }
            }
            (true, false) => {
                move_keeping_placed(
                    assembly,
                    &fixed,
                    posed,
                    &stay,
                    &joint.b,
                    &compose(&reach, &inverse(&joint.frame_b)),
                );
                hold_in(&mut fixed, joint.b.clone(), &scope);
            }
            (false, _) => {
                // A goes where B's frame, taken back through the joint, meets A's frame.
                let at = compose(
                    &compose(&compose(&b, &joint.frame_b), &inverse(&joint.meeting())),
                    &inverse(&joint.frame_a),
                );
                move_keeping_placed(assembly, &fixed, posed, &stay, &joint.a, &at);
                hold_in(&mut fixed, joint.a.clone(), &scope);
                hold_in(&mut fixed, joint.b.clone(), &scope);
            }
        }
        // An outer joint also holds its exact connector part. Later internal joints
        // must solve from that part rather than move it away from the outer connector.
        if let Some(exact) = assembly.joints.get(index).filter(|row| !row.suppressed) {
            hold_in(&mut fixed, exact.a.clone(), &scope);
            hold_in(&mut fixed, exact.b.clone(), &scope);
            pose_only.remove(&exact.a);
            pose_only.remove(&exact.b);
        }
    }
    // A later outer joint can move a holder while preserving one of its children.
    // Recheck earlier internal joints at the final poses too: an active conflict would
    // otherwise move those parts again when the target solver opens the design.
    let conflicts: Vec<usize> = assembly
        .joints
        .iter()
        .enumerate()
        .filter_map(|(index, joint)| {
            if joint.suppressed {
                return None;
            }
            let (a, b) = (world_at(assembly, &joint.a)?, world_at(assembly, &joint.b)?);
            let reach = compose(&compose(&a, &joint.frame_a), &joint.meeting());
            (!same(&reach, &compose(&b, &joint.frame_b))).then_some(index)
        })
        .collect();
    for index in conflicts {
        if let Some(joint) = assembly.joints.get_mut(index) {
            joint.suppressed = true;
            joint.conflicting = true;
        }
        notes.push(format!(
            "joint {}: its parts are placed by other joints where it cannot hold them; \
             it is kept suppressed, so they stay where the file places them",
            index + 1
        ));
    }
    // A joint the source suppresses only records where its parts ended up, when it can hold
    // them there, so that turning it back on moves nothing.
    for (index, row) in assembly.joints.clone().iter().enumerate() {
        if !row.suppressed || row.conflicting {
            continue;
        }
        let (Some(a), Some(b)) = (world_at(assembly, &row.a), world_at(assembly, &row.b)) else {
            continue;
        };
        if let Some((motion, frame_b, note)) = as_built(&a, &b, row) {
            if let Some(row) = assembly.joints.get_mut(index) {
                row.motion = motion;
                row.frame_b = frame_b;
            }
            if let Some(note) = note {
                notes.push(format!("joint {}: {note}", index + 1));
            }
        }
    }

    notes
}

/// Puts back the exact part a joint names where moving its identity holder would not be right.
/// A holder is placed as one piece, which carries the rest of what it holds with the part the
/// joint names, so it is moved only when internal joints or file poses bind that rest to the part, and when
/// the joints that reach into it agree on where it goes. Parts nothing binds stay where the
/// file puts them; and when each of many joints (a part to the origin, say) asks for a place
/// of its own, the holder is only an organizer of parts that each joint places, and moving it
/// for the first would carry the rest away from their joints.
fn keep_holders_the_joints_agree_on(
    assembly: &Assembly,
    posed: &BTreeSet<Vec<usize>>,
    joints: &mut [Joint],
) {
    // Root joints check source-posed parts where they are. Keep every holder
    // containing one of those parts out of promotion, including when another
    // joint picks a different child of the same holder.
    let root_poses: BTreeSet<Vec<usize>> = assembly
        .joints
        .iter()
        .filter(|joint| !joint.suppressed)
        .filter_map(|joint| {
            if joint.a.is_empty() && posed.contains(&joint.b) {
                Some(joint.b.clone())
            } else if joint.b.is_empty() && posed.contains(&joint.a) {
                Some(joint.a.clone())
            } else {
                None
            }
        })
        .collect();
    let contains_root_pose = |holder: &[usize]| {
        root_poses
            .range(holder.to_vec()..)
            .next()
            .is_some_and(|path| path.starts_with(holder))
    };
    let proposed = joints.to_vec();
    // For each holder, the places the joints that reach into it ask for it, per joint side.
    let mut asked: BTreeMap<Vec<usize>, Vec<(usize, bool, Placement3x4)>> = BTreeMap::new();
    let mut reverted: Vec<(usize, bool)> = Vec::new();
    for (index, joint) in joints.iter().enumerate() {
        // A joint the source suppresses asks a holder for nothing.
        let Some(exact) = assembly.joints.get(index).filter(|row| !row.suppressed) else {
            continue;
        };
        let (Some(wa), Some(wb)) = (world_at(assembly, &exact.a), world_at(assembly, &exact.b))
        else {
            continue;
        };
        for is_a in [true, false] {
            let (holder, part, frame) = if is_a {
                (&joint.a, &exact.a, &exact.frame_a)
            } else {
                (&joint.b, &exact.b, &exact.frame_b)
            };
            if holder == part {
                continue;
            }
            // Nothing binds the rest of a holder to the part the joint names, so the rest has
            // no reason to follow it: the joint places that part alone.
            // The file places both parts a joint names: it checks them and moves neither.
            if (posed.contains(&exact.a) && posed.contains(&exact.b)) || contains_root_pose(holder)
            {
                reverted.push((index, is_a));
                continue;
            }
            let bound = posed.iter().any(|path| path.starts_with(holder))
                || holder_is_bound(assembly, posed, holder, part);
            if !bound {
                reverted.push((index, is_a));
                continue;
            }
            let (Some(at), Some(held)) = (world_at(assembly, holder), world_at(assembly, part))
            else {
                continue;
            };
            let meet = if is_a {
                compose(
                    &compose(&compose(&wb, &exact.frame_b), &inverse(&exact.meeting())),
                    &inverse(frame),
                )
            } else {
                compose(
                    &compose(&compose(&wa, &exact.frame_a), &exact.meeting()),
                    &inverse(frame),
                )
            };
            let place = compose(&meet, &inverse(&compose(&inverse(&at), &held)));
            asked
                .entry(holder.clone())
                .or_default()
                .push((index, is_a, place));
        }
    }
    for requests in asked.values() {
        let Some((_, _, first)) = requests.first() else {
            continue;
        };
        if !requests.iter().all(|(_, _, place)| same(place, first)) {
            reverted.extend(requests.iter().map(|(index, is_a, _)| (*index, *is_a)));
        }
    }
    for (index, is_a) in reverted {
        let (Some(exact), Some(joint)) = (assembly.joints.get(index), joints.get_mut(index)) else {
            continue;
        };
        if is_a {
            joint.a.clone_from(&exact.a);
        } else {
            joint.b.clone_from(&exact.b);
        }
    }
    // A rejected outer organizer may still contain a smaller connected assembly.
    // Also admit a non-identity holder when its origin body is the only connector
    // through which outside joints reach it.
    for (index, joint) in joints.iter_mut().enumerate() {
        let (Some(exact), Some(proposed)) = (assembly.joints.get(index), proposed.get(index))
        else {
            continue;
        };
        if posed.contains(&exact.a) && posed.contains(&exact.b) {
            continue;
        }
        let common = exact
            .a
            .iter()
            .zip(&exact.b)
            .take_while(|(a, b)| a == b)
            .count();
        for (path, part, rejected) in [
            (&mut joint.a, &exact.a, &proposed.a),
            (&mut joint.b, &exact.b, &proposed.b),
        ] {
            if path != part {
                continue;
            }
            for depth in (common + 1..part.len()).rev() {
                let Some(holder) = part.get(..depth) else {
                    continue;
                };
                if holder == rejected
                    || contains_root_pose(holder)
                    || assembly.joints.iter().any(|other| {
                        !other.suppressed
                            && ((other.a == holder && !other.b.starts_with(holder))
                                || (other.b == holder && !other.a.starts_with(holder)))
                    })
                {
                    continue;
                }
                if (holder_is_bound(assembly, posed, holder, part)
                    && holder_requests_agree(assembly, holder))
                    || holder_has_only_its_origin_connector(assembly, holder, part)
                {
                    *path = holder.to_vec();
                    break;
                }
            }
        }
    }
}

/// Rejected outer holders do not make a smaller holder safe automatically:
/// independently placed children must also ask for one common holder pose.
fn holder_requests_agree(assembly: &Assembly, holder: &[usize]) -> bool {
    let Some(at) = world_at(assembly, holder) else {
        return false;
    };
    let mut first = None;
    for joint in assembly.joints.iter().filter(|joint| !joint.suppressed) {
        let is_a = match (joint.a.starts_with(holder), joint.b.starts_with(holder)) {
            (true, false) => true,
            (false, true) => false,
            _ => continue,
        };
        let (Some(a), Some(b)) = (world_at(assembly, &joint.a), world_at(assembly, &joint.b))
        else {
            return false;
        };
        let (held, meet) = if is_a {
            (
                a,
                compose(
                    &compose(&compose(&b, &joint.frame_b), &inverse(&joint.meeting())),
                    &inverse(&joint.frame_a),
                ),
            )
        } else {
            (
                b,
                compose(
                    &compose(&compose(&a, &joint.frame_a), &joint.meeting()),
                    &inverse(&joint.frame_b),
                ),
            )
        };
        let place = compose(&meet, &inverse(&compose(&inverse(&at), &held)));
        let reference = first.get_or_insert(place);
        if !same(reference, &place) {
            return false;
        }
    }
    true
}

/// A holder's children must all belong to the joined group. An unrelated internal
/// joint does not bind the rest of an organizer to the connector part.
fn holder_is_bound(
    assembly: &Assembly,
    posed: &BTreeSet<Vec<usize>>,
    holder: &[usize],
    part: &[usize],
) -> bool {
    let Some(inner) = assembly_at(assembly, holder) else {
        return false;
    };
    let Some(&start) = part.get(holder.len()) else {
        return false;
    };
    let mut links: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for joint in assembly.joints.iter().filter(|joint| !joint.suppressed) {
        if !joint.a.starts_with(holder) || !joint.b.starts_with(holder) {
            continue;
        }
        let a = joint.a.get(holder.len()).copied().unwrap_or(usize::MAX);
        let b = joint.b.get(holder.len()).copied().unwrap_or(usize::MAX);
        links.entry(a).or_default().insert(b);
        links.entry(b).or_default().insert(a);
    }
    // Explicit child poses describe a layout relative to this holder.
    let posed_children: BTreeSet<usize> = posed
        .iter()
        .filter(|path| path.starts_with(holder))
        .filter_map(|path| path.get(holder.len()).copied())
        .collect();
    for child in posed_children {
        links.entry(child).or_default().insert(usize::MAX);
        links.entry(usize::MAX).or_default().insert(child);
    }
    if links.is_empty() {
        return false;
    }
    let mut reached = BTreeSet::from([start]);
    let mut pending = vec![start];
    while let Some(child) = pending.pop() {
        for &next in links.get(&child).into_iter().flatten() {
            if reached.insert(next) {
                pending.push(next);
            }
        }
    }
    (0..inner.placements.len()).all(|child| reached.contains(&child))
}

/// Bodies at the holder's origin represent its physical reference part. Carry
/// their holder only when other joints do not independently place its children.
fn holder_has_only_its_origin_connector(
    assembly: &Assembly,
    holder: &[usize],
    part: &[usize],
) -> bool {
    let Some((&child, parent)) = part.split_last() else {
        return false;
    };
    if parent != holder {
        return false;
    }
    let Some(inner) = assembly_at(assembly, holder) else {
        return false;
    };
    let Some(placement) = inner.placements.get(child) else {
        return false;
    };
    if !same(&placement.transform, &IDENTITY)
        || !inner
            .parts
            .get(placement.part)
            .is_some_and(|part| !part.ir.geometry.bodies.is_empty())
    {
        return false;
    }
    assembly
        .joints
        .iter()
        .filter(|joint| !joint.suppressed)
        .all(
            |joint| match (joint.a.starts_with(holder), joint.b.starts_with(holder)) {
                (true, false) => joint.a == part,
                (false, true) => joint.b == part,
                _ => true,
            },
        )
}

fn assembly_at<'a>(assembly: &'a Assembly, path: &[usize]) -> Option<&'a Assembly> {
    let mut level = assembly;
    for &index in path {
        level = level
            .parts
            .get(level.placements.get(index)?.part)?
            .assembly
            .as_ref()?;
    }
    Some(level)
}

/// Whether a part is held in this joint's common ancestor, rather than only
/// inside a component that the outer joint can still move.
fn placed_in(fixed: &BTreeMap<Vec<usize>, Vec<usize>>, path: &[usize], scope: &[usize]) -> bool {
    path == scope
        || fixed
            .get(path)
            .is_some_and(|anchor| scope.starts_with(anchor))
}

/// Keep the outermost frame in which a part has already been placed.
fn hold_in(fixed: &mut BTreeMap<Vec<usize>, Vec<usize>>, path: Vec<usize>, scope: &[usize]) {
    fixed
        .entry(path)
        .and_modify(|anchor| {
            if scope.len() < anchor.len() {
                *anchor = scope.to_vec();
            }
        })
        .or_insert_with(|| scope.to_vec());
}

/// A joint as it holds its parts where they are placed (`a` and `b`, in the world), when they
/// already turn or slide on its axis there: its frames' z axes parallel or opposed, and their
/// origins apart only along them (to a micrometre); for a fixed joint, its frames' origins
/// and x axes together. Fusion mates a joint's frames opposed or, flipped, aligned, and its
/// files do not say which, so placements that hold a joint either way keep it. Its value is measured
/// from the placements (a revolute's within a half turn either way), and B's frame
/// is taken from where A's meets it, so what else lies between the frames (a revolute's shift
/// along its axis, a slider's turn about it) is kept as built. A revolute's limits are left
/// out, with the reason, when the measured angle lies outside them.
pub(crate) fn as_built(
    a: &Placement3x4,
    b: &Placement3x4,
    joint: &Joint,
) -> Option<(Motion, Placement3x4, Option<String>)> {
    let wa = compose(a, &joint.frame_a);
    // B's frame in A's, taken back through the half turn: on the axis, a turn about z and a
    // shift along it, with z itself kept or reversed.
    let between = compose(
        &compose(&inverse(&wa), &compose(b, &joint.frame_b)),
        &inverse(&facing(joint.flip)),
    );
    let [[r00, _, _, x], [r10, _, _, y], [_, _, r22, z]] = between;
    if (r22.abs() - 1.0).abs() > 1e-9 || x.hypot(y) > 1e-3 {
        return None;
    }
    let mut note = None;
    let motion = match joint.motion {
        Motion::Rigid => {
            if (r00 - 1.0).abs() > 1e-9 || z.abs() > 1e-3 {
                return None;
            }
            Motion::Rigid
        }
        Motion::Revolute { limits, .. } => {
            let angle = r10.atan2(r00);
            let limits = match limits {
                Some((min, max)) if angle < min - 1e-9 || angle > max + 1e-9 => {
                    note = Some("its limits are left out: its angle lies outside them".to_owned());
                    None
                }
                limits => limits,
            };
            Motion::Revolute { angle, limits }
        }
        Motion::Slider { limits, .. } => {
            let limits = match limits {
                Some((min, max)) if z < min - 1e-3 || z > max + 1e-3 => {
                    note =
                        Some("its limits are left out: its position lies outside them".to_owned());
                    None
                }
                limits => limits,
            };
            Motion::Slider {
                distance: z,
                limits,
            }
        }
    };
    let meeting = compose(&motion.transform(), &facing(joint.flip));
    let frame_b = compose(&inverse(b), &compose(&wa, &meeting));
    Some((motion, frame_b, note))
}

/// Whether two placements agree, to a micrometre and a nanoradian.
fn same(a: &Placement3x4, b: &Placement3x4) -> bool {
    a.iter().zip(b).all(|(ra, rb)| {
        ra.iter()
            .zip(rb)
            .enumerate()
            .all(|(c, (x, y))| (x - y).abs() <= if c == 3 { 1e-3 } else { 1e-9 })
    })
}

/// The placement in the world of the occurrence a placement path leads to.
fn world_at(assembly: &Assembly, path: &[usize]) -> Option<Placement3x4> {
    let mut world = IDENTITY;
    let mut level = assembly;
    for (depth, index) in path.iter().enumerate() {
        let placement = level.placements.get(*index)?;
        world = compose(&world, &placement.transform);
        if depth + 1 < path.len() {
            level = level.parts.get(placement.part)?.assembly.as_ref()?;
        }
    }
    Some(world)
}

/// Moves the occurrence `path` leads to so that it is at `world`, keeping each occurrence
/// inside it that an outside joint placed already where that joint put it. Parts held by
/// internal joints travel with the component, and so do the ones inside it that the file
/// poses (`posed`): their stored pose is relative to the component that holds them, so it
/// moves them with it rather than leaving them where the component was.
fn move_keeping_placed(
    assembly: &mut Assembly,
    fixed: &BTreeMap<Vec<usize>, Vec<usize>>,
    posed: &BTreeSet<Vec<usize>>,
    stay: &[Vec<usize>],
    path: &[usize],
    world: &Placement3x4,
) {
    // Outer before inner, as the set orders a path before those that extend it.
    let inside: Vec<(&Vec<usize>, Placement3x4)> = fixed
        .iter()
        .filter(|(placed, scope)| {
            placed.len() > path.len()
                && placed.starts_with(path)
                && scope.len() < path.len()
                && !posed.contains(*placed)
        })
        .filter_map(|(placed, _)| Some((placed, world_at(assembly, placed)?)))
        .collect();
    let mut staying: Vec<(&Vec<usize>, Placement3x4)> = stay
        .iter()
        .filter(|held| held.len() > path.len() && held.starts_with(path))
        .filter_map(|held| Some((held, world_at(assembly, held)?)))
        .collect();
    // Outer before inner, so an inner part is put back relative to its outer part's new place.
    staying.extend(inside);
    staying.sort_by_key(|(held, _)| held.len());
    set_world_at(assembly, path, world);
    for (held, at) in staying {
        set_world_at(assembly, held, &at);
    }
}

/// Moves the occurrence a placement path leads to so that it is at `world`.
fn set_world_at(assembly: &mut Assembly, path: &[usize], world: &Placement3x4) {
    let Some((last, outer)) = path.split_last() else {
        return;
    };
    let Some(parent) = world_at(assembly, outer) else {
        return;
    };
    let mut level = assembly;
    for index in outer {
        let Some(part) = level.placements.get(*index).map(|p| p.part) else {
            return;
        };
        let Some(next) = level
            .parts
            .get_mut(part)
            .and_then(|part| part.assembly.as_mut())
        else {
            return;
        };
        level = next;
    }
    if let Some(placement) = level.placements.get_mut(*last) {
        placement.transform = compose(&inverse(&parent), world);
    }
}

/// Each occurrence's placement in the world: its own, after those of the occurrences it is
/// placed in.
fn world_placements<'a>(
    occurrences: &[&'a Value],
) -> Result<BTreeMap<&'a str, Placement3x4>, String> {
    let by_id: BTreeMap<&str, &Value> = occurrences
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, *row)))
        .collect();
    let mut out = BTreeMap::new();
    for (id, row) in &by_id {
        let mut world = transform(row)?;
        let mut parent = row.pointer("/parent/occurrence").and_then(Value::as_str);
        let mut depth = 0;
        while let Some(up) = parent {
            depth += 1;
            let row = by_id.get(up).filter(|_| depth <= MAX_DEPTH);
            let Some(row) = row else {
                break;
            };
            world = compose(&transform(row)?, &world);
            parent = row.pointer("/parent/occurrence").and_then(Value::as_str);
        }
        out.insert(*id, world);
    }
    Ok(out)
}

/// The joint rows in the order Fusion solved them. cadmpeg writes the joint arena in id
/// order, and a joint id is its stream and record index, not its place in the timeline. Each
/// joint is bound to a feature whose operation is `assembly_joint` naming it; that feature's
/// `ordinal` is the joint's place. A rigid group binds only its first joint, and its other
/// joints (ids ending in `m<N>`) follow it, by N. Joints no feature names come after those,
/// by id.
pub(crate) fn joints_in_timeline_order<'a>(
    joints: &'a [Value],
    features: &[Value],
) -> Vec<&'a Value> {
    let mut ordinals: BTreeMap<&str, u64> = BTreeMap::new();
    for feature in features {
        if feature
            .pointer("/definition/value/kind")
            .and_then(Value::as_str)
            != Some("assembly_joint")
        {
            continue;
        }
        let (Some(joint), Some(ordinal)) = (
            feature
                .pointer("/definition/value/value/joint")
                .and_then(Value::as_str),
            feature.get("ordinal").and_then(Value::as_u64),
        ) else {
            continue;
        };
        let entry = ordinals.entry(joint).or_insert(ordinal);
        *entry = (*entry).min(ordinal);
    }
    let key = |row: &Value| {
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        let (place, member) = match ordinals.get(id) {
            Some(&ordinal) => (ordinal, 0),
            None => match group_member(id) {
                Some((first, member)) => match ordinals.get(first) {
                    Some(&ordinal) => (ordinal, member),
                    None => (u64::MAX, 0),
                },
                None => (u64::MAX, 0),
            },
        };
        (place, member, id.to_owned())
    };
    let mut ordered: Vec<&Value> = joints.iter().collect();
    ordered.sort_by_cached_key(|row| key(row));
    ordered
}

/// A rigid-group member joint's id as its group's first joint's id and its member number.
/// Both end `#<length>:<stream><record index>`, the member's with `m<N>` after; the length
/// is the stream's, so a stream that ends in `m` is not mistaken for the marker.
fn group_member(id: &str) -> Option<(&str, u64)> {
    let (_, tail) = id.rsplit_once('#')?;
    let (length, rest) = tail.split_once(':')?;
    let after_stream = rest.get(length.parse::<usize>().ok()?..)?;
    let (index, member) = after_stream.split_once('m')?;
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = member.parse::<u64>().ok()?;
    Some((&id[..id.len() - member.len() - 1], number))
}

/// The joints that can be written between placed parts, and a note for each that cannot.
/// `paths` gives where each occurrence is placed; `worlds`, its placement in the world as
/// cadmpeg stores it.
fn joints(
    rows: &[&Value],
    paths: &BTreeMap<&str, Located>,
    worlds: &BTreeMap<&str, Placement3x4>,
    inserted: &BTreeMap<&str, &str>,
) -> (Vec<Joint>, Vec<JointNote>) {
    let mut joints: Vec<Joint> = Vec::new();
    // Whether each joint is in a copy of a component placed more than once, other than the
    // first.
    let mut copied: Vec<bool> = Vec::new();
    let mut notes = Vec::new();
    let resolved: Vec<_> = rows
        .iter()
        .map(|row| joint(row, paths, worlds, inserted))
        .collect();
    let lifted = |changed: &Option<String>| {
        changed
            .as_deref()
            .is_some_and(|text| text.starts_with(WHOLE_COPY))
    };
    // The joints that join two occurrences as they are, not through a whole copy.
    let direct: Vec<(usize, &Joint)> = resolved
        .iter()
        .enumerate()
        .filter_map(|(index, result)| match result {
            Ok((joint, changed, _)) if !lifted(changed) => Some((index, joint)),
            _ => None,
        })
        .collect();
    // A suppressed joint holds nothing, so it stands in for no active one.
    let stands_in = |other: &Joint, joint: &Joint| !other.suppressed || joint.suppressed;
    let joined_directly = |joint: &Joint| {
        direct
            .iter()
            .find(|(_, other)| {
                stands_in(other, joint)
                    && ((other.a == joint.a && other.b == joint.b)
                        || (other.a == joint.b && other.b == joint.a))
            })
            .map(|(index, _)| *index)
    };
    for (index, (row, result)) in rows.iter().zip(&resolved).enumerate() {
        let family = family(row);
        // A step that could not be read is noted by the history too: name it here, so that
        // it does not read as one more lost joint. Anonymous reports take quoted names out,
        // and a quote inside the name would end that early.
        let step = row
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| id.contains(":unread:"))
            .and_then(|_| row.get("name").and_then(Value::as_str))
            .filter(|name| !name.is_empty())
            .map(|name| format!(" (\"{}\")", name.replace('"', "'")))
            .unwrap_or_default();
        let mut note = |text: String| {
            notes.push(JointNote {
                text: format!("joint {}{step}: {text}", index + 1),
                family: family.clone(),
            });
        };
        // Report motion independently of connector resolution: a missing part must not
        // hide a second loss of the source drive. Keep the static joint when it resolves.
        for reason in unsupported_drives(row) {
            note(reason);
        }
        match result {
            // A joint from a part inside a copy would hold the whole copy; when another joint
            // already joins that copy itself to the same occurrence, it holds the copy, and
            // the part is where the copy puts it.
            Ok((joint, changed, _)) if lifted(changed) && joined_directly(joint).is_some() => {
                let holder = joined_directly(joint).map_or(0, |other| other + 1);
                note(format!(
                    "it is left out: the copy of the component placed more than once that its \
                     part is in is held by joint {holder} itself"
                ));
            }
            Ok((joint, changed, copy)) => {
                // A component's own joint is stored again in each copy of the component; the
                // copies hold one component, so they are one joint of it.
                let again = joints.iter().zip(&copied).any(|(other, other_copy)| {
                    (*copy || *other_copy)
                        && other.a == joint.a
                        && other.b == joint.b
                        && stands_in(other, joint)
                });
                if again {
                    continue;
                }
                if let Some(changed) = changed {
                    note(changed.clone());
                }
                let kept = row.get("written_notes").and_then(Value::as_array);
                for kept in kept.into_iter().flatten().filter_map(Value::as_str) {
                    note(kept.to_owned());
                }
                joints.push(joint.clone());
                copied.push(*copy);
            }
            // A joint made from several mates names them: each was a row of its own in the file.
            Err(reason) => match mate_names(row) {
                Some(names) => note(format!("made from {names}: {reason}")),
                None => note(reason.clone()),
            },
        }
    }
    (joints, notes)
}

/// cadmpeg states the joints of a member document once, naming the occurrence that inserts the
/// document first. A document inserted more than once has no joints for its other insertions,
/// so each of those gets its own copy of the joint, rebased onto its insertion: the same joint
/// ids, in the same place in the order, and the original first.
fn per_instance_member_joints(joints: &[Value], occurrences: &[&Value]) -> Vec<Value> {
    let mut prototype_of: BTreeMap<&str, &str> = BTreeMap::new();
    let mut inserts: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for row in occurrences {
        if let (Some(id), Some(definition)) = (
            row.get("id").and_then(Value::as_str),
            row.pointer("/prototype/definition").and_then(Value::as_str),
        ) {
            prototype_of.insert(id, definition);
            inserts.entry(definition).or_default().push(id);
        }
    }
    let mut out = joints.to_vec();
    for joint in joints {
        // A member document's own joints carry its scope in the id (`f3d:<key>@model:joint#`).
        if !joint
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.contains("@model:joint#"))
        {
            continue;
        }
        let pointers = [
            "/operands/value/connector/operand/container",
            "/operands/value/connectors/0/operand/container",
            "/operands/value/connectors/1/operand/container",
        ];
        let mut named: BTreeSet<&str> = BTreeSet::new();
        for pointer in pointers {
            if let Some(container) = joint.pointer(pointer) {
                if container.get("kind").and_then(Value::as_str) == Some("occurrence") {
                    named.extend(container.get("occurrence").and_then(Value::as_str));
                }
            }
        }
        let instanced: Vec<&str> = named
            .into_iter()
            .filter(|id| {
                prototype_of
                    .get(id)
                    .and_then(|definition| inserts.get(definition))
                    .is_some_and(|all| all.len() > 1)
            })
            .collect();
        // Two different inserted documents in one joint cannot be paired up by position.
        let [base] = instanced.as_slice() else {
            continue;
        };
        let Some(all) = prototype_of.get(base).and_then(|d| inserts.get(d)) else {
            continue;
        };
        for sibling in all.iter().filter(|id| *id != base) {
            let mut copy = joint.clone();
            for pointer in pointers {
                if let Some(container) = copy.pointer_mut(pointer) {
                    if container.get("occurrence").and_then(Value::as_str) == Some(*base) {
                        container["occurrence"] = Value::String((*sibling).to_owned());
                    }
                }
            }
            out.push(copy);
        }
    }
    out
}

/// CADIR v11's FreeCAD reader states grounding on an occurrence's base design state,
/// rather than in the model joint arena. Feed it through the existing rigid-ground mapper.
fn freecad_ground_rows(model: &Model, rows: &mut Vec<Value>) {
    let grounded: BTreeSet<&str> = model
        .ir
        .design
        .scopes
        .iter()
        .flat_map(|scope| scope.occurrences.iter())
        .filter(|(id, state)| id.as_str().starts_with("fcstd:") && state.grounded == Some(true))
        .map(|(id, _)| id.as_str())
        .collect();
    for id in grounded {
        if rows.iter().any(|row| {
            row.pointer("/operands/kind").and_then(Value::as_str) == Some("grounded")
                && row
                    .pointer("/operands/value/connector/operand/container/occurrence")
                    .and_then(Value::as_str)
                    == Some(id)
        }) {
            continue;
        }
        rows.push(serde_json::json!({
            "id": format!("{id}:ground"), "suppressed": false,
            "operands": {"kind":"grounded", "value": {
                "connector": {"frame": IDENTITY, "operand": {
                    "container": {"kind":"occurrence", "occurrence":id},
                    "subelements": []
                }}, "offset_frame": IDENTITY
            }}
        }));
    }
}

/// Motion laws are not static joint values. Never silently treat a drive as its
/// current pose, or claim that writing a movable joint preserves its animation.
fn unsupported_drives(row: &Value) -> Vec<String> {
    row.get("drives")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, drive)| {
            let name = drive
                .get("name")
                .or_else(|| drive.get("id"))
                .and_then(Value::as_str);
            let label = name.map_or_else(String::new, |name| format!(" {name:?}"));
            format!(
                "drive {}{label} is left out: joint motion laws are not supported yet; \
                 set positions manually in SolidCraft",
                index + 1
            )
        })
        .collect()
}

/// A joint row's kind: `grounded` for a joint to the ground, else its pair kind.
fn family(row: &Value) -> Option<String> {
    let operands = row.get("operands")?;
    match operands.get("kind").and_then(Value::as_str) {
        Some("grounded") => Some("grounded".to_owned()),
        _ => operands
            .pointer("/value/kind/kind")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// The mates a joint row was made from, as the report names them.
fn mate_names(row: &Value) -> Option<String> {
    let names: Vec<String> = listed(row.get("mates"))
        .iter()
        .filter_map(Value::as_str)
        .map(|name| format!("\"{name}\""))
        .collect();
    let word = if names.len() == 1 { "mate" } else { "mates" };
    (!names.is_empty()).then(|| format!("{word} {}", names.join(", ")))
}

/// What a joint holds when it joins a part inside one copy of a component placed more than
/// once to something outside that copy.
const WHOLE_COPY: &str =
    "it holds the whole copy of the component placed more than once that its part is in";

/// One joint row as a joint, with a note when it is changed, and whether it is in a copy of a
/// component placed more than once other than the first.
fn joint(
    row: &Value,
    paths: &BTreeMap<&str, Located>,
    worlds: &BTreeMap<&str, Placement3x4>,
    inserted: &BTreeMap<&str, &str>,
) -> Result<(Joint, Option<String>, bool), String> {
    if let Some(reason) = row.get("frame_projection_error").and_then(Value::as_str) {
        return Err(reason.to_owned());
    }
    let operands = row.get("operands").unwrap_or(&Value::Null);
    if operands.get("kind").and_then(Value::as_str) == Some("grounded") {
        let operand = operands
            .pointer("/value/connector/operand")
            .ok_or("it is malformed")?;
        let (located, _, world) = side_path(operand, paths, worlds, inserted)?;
        if located.path.is_empty() {
            return Err("it joins a component to itself".to_owned());
        }
        // Grounding one copy would ground every copy of the component that holds it.
        if located.shared.is_some() {
            return Err("it grounds a component inside one placed more than once".to_owned());
        }
        // Grounding fixes the occurrence where it is stored. Use the same rigid joint to
        // the design as a paired joint to the root, with frames that preserve its placement.
        return Ok((
            Joint {
                conflicting: false,
                as_built_group: false,
                a: Vec::new(),
                b: located.path,
                frame_a: world,
                frame_b: FACING,
                flip: false,
                suppressed: row
                    .get("suppressed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                motion: Motion::Rigid,
            },
            None,
            false,
        ));
    }
    if operands.get("kind").and_then(Value::as_str) != Some("pair") {
        return Err("its operands are not supported yet".to_owned());
    }
    let operands = operands.get("value").unwrap_or(&Value::Null);
    let kind = operands.get("kind").unwrap_or(&Value::Null);
    let side = |index: usize| -> Result<(Located, Placement3x4, Placement3x4), String> {
        let connector = operands
            .pointer(&format!("/connectors/{index}"))
            .ok_or("it is malformed")?;
        let frame = connector
            .get("frame")
            .and_then(matrix)
            .ok_or("its connector frames are malformed")?;
        let (located, container, side) = side_path(
            connector.get("operand").unwrap_or(&Value::Null),
            paths,
            worlds,
            inserted,
        )?;
        // The frame is in its operand's own container; the side is the deepest occurrence
        // the operand names, inside that container. Both are kept in the world.
        Ok((located, compose(&container, &frame), side))
    };
    let ((mut a, a_frame, mut a_at), (mut b, b_frame, mut b_at)) = (side(0)?, side(1)?);
    // A joint inside one copy of a component placed more than once is that component's own,
    // written through its first copy. A joint from inside a copy to something outside it
    // cannot hold that part alone, as every copy holds it: it holds the whole copy, which
    // its part is fixed in, where the part is.
    let mut lifted = false;
    let whole_copy = |side: &Located, other: &Located| {
        let depth = side.shared?;
        if side.own.get(..depth) == other.own.get(..depth) {
            return None;
        }
        let own = side.own.get(..depth)?;
        paths
            .iter()
            .find(|(_, holder)| holder.own == own)
            .map(|(id, holder)| (holder.clone(), worlds.get(id).copied().unwrap_or(IDENTITY)))
    };
    if let Some((holder, at)) = whole_copy(&a, &b) {
        (a, a_at, lifted) = (holder, at, true);
    }
    if let Some((holder, at)) = whole_copy(&b, &a) {
        (b, b_at, lifted) = (holder, at, true);
    }
    // A joint between a copy and a part inside it is the component's own, as its part is:
    // the copy is written through the first copy too.
    let holder = |copy: &Located, part: &Located| {
        let depth = part.shared?;
        (copy.own.len() == depth && part.own.starts_with(&copy.own))
            .then(|| part.path.get(..depth).map(<[usize]>::to_vec))
            .flatten()
    };
    if let Some(path) = holder(&a, &b) {
        a.path = path;
    } else if let Some(path) = holder(&b, &a) {
        b.path = path;
    }
    for depth in [a.shared, b.shared].into_iter().flatten() {
        if a.own.get(..depth) != b.own.get(..depth) {
            return Err(
                "it joins a component inside one placed more than once to one outside that copy"
                    .to_owned(),
            );
        }
    }
    let (frame_a, frame_b) = (
        compose(&inverse(&a_at), &a_frame),
        compose(&inverse(&b_at), &b_frame),
    );
    let copy = a.own != a.path || b.own != b.path;
    let (a, b) = (a.path, b.path);
    if a == b {
        return Err("it joins a component to itself".to_owned());
    }
    let number = |key: &str| kind.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let mut note = None;
    let flip = frame_aligned(row);
    let translation = kind
        .get("translation_offset")
        .and_then(Value::as_array)
        .map(|t| [0, 1, 2].map(|i| t.get(i).and_then(Value::as_f64).unwrap_or(0.0)))
        .unwrap_or([0.0; 3]);
    let offset = |angle| {
        let mut offset = turn(angle);
        for (row, value) in offset.iter_mut().zip(translation) {
            row[3] = value;
        }
        compose(&frame_b, &offset)
    };
    // CADIR closes C0 = C1 * T(offset) * Rz(angle) * facing. SolidCraft
    // closes A * motion * facing = B, so keep A and fold the source offset into B.
    // Placement and export consume these same frames.
    let (motion, frame_b) = match kind
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
    {
        "fixed" => (Motion::Rigid, offset(number("angle"))),
        "revolute" => {
            let limits = match kind.get("angular_limits") {
                None | Some(Value::Null) => None,
                Some(limits) => match limits.get("kind").and_then(Value::as_str).or_else(|| {
                    // Design exports retain independent bounds without a legacy kind tag.
                    match (limits.get("minimum"), limits.get("maximum")) {
                        (Some(_), Some(_)) => Some("range"),
                        (Some(_), None) => Some("minimum"),
                        (None, Some(_)) => Some("maximum"),
                        (None, None) => None,
                    }
                }) {
                    Some("range") => {
                        let bound = |key: &str| limits.get(key).and_then(Value::as_f64);
                        match (bound("minimum"), bound("maximum")) {
                            (Some(min), Some(max)) => Some((min, max)),
                            _ => return Err("its limits are malformed".to_owned()),
                        }
                    }
                    _ => {
                        note = Some("its limit on one side only is left out".to_owned());
                        None
                    }
                },
            };
            // The source's angle aligns the frames by turning B's frame about z.
            // Further motion is measured from the placements once the parts are placed.
            (
                Motion::Revolute { angle: 0.0, limits },
                compose(&frame_b, &turn(number("angle"))),
            )
        }
        "slider" => (
            Motion::Slider {
                // C0 = C1 * Tz(d) * facing. Express B's motion along A's z:
                // the half turn reverses z for opposed frames, but aligned frames do not.
                distance: if flip {
                    -number("distance")
                } else {
                    number("distance")
                },
                limits: None,
            },
            offset(0.0),
        ),
        other => return Err(format!("{other} joints are not converted yet")),
    };
    Ok((
        Joint {
            conflicting: false,
            as_built_group: row
                .get("as_built_group")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            a,
            b,
            frame_a,
            frame_b,
            suppressed: row
                .get("suppressed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            motion,
            flip,
        },
        match (lifted, note) {
            (true, Some(note)) => Some(format!("{WHOLE_COPY}; {note}")),
            (true, None) => Some(WHOLE_COPY.to_owned()),
            (false, note) => note,
        },
        copy,
    ))
}

/// A placement stored as rows, `[[r00, r01, r02, tx], …]`.
fn matrix(rows: &Value) -> Option<Placement3x4> {
    let rows = rows.as_array().filter(|rows| rows.len() == 3)?;
    let mut out = [[0.0; 4]; 3];
    for (row, values) in out.iter_mut().zip(rows) {
        let values = values.as_array().filter(|values| values.len() == 4)?;
        for (cell, value) in row.iter_mut().zip(values) {
            *cell = value.as_f64().filter(|v| v.is_finite())?;
        }
    }
    Some(out)
}

/// The values of a list, or none.
fn listed(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

/// The placement path of one side of a joint (the design itself for its root, else the
/// deepest occurrence the operand names), with the world placements, as stored, of the
/// operand's container and of that occurrence.
fn side_path(
    operand: &Value,
    paths: &BTreeMap<&str, Located>,
    worlds: &BTreeMap<&str, Placement3x4>,
    inserted: &BTreeMap<&str, &str>,
) -> Result<(Located, Placement3x4, Placement3x4), String> {
    // Keys nothing has looked up yet must not place the joint on the component above them.
    if operand.get("native_keys").is_some() {
        return Err(NOT_HELD.to_owned());
    }
    let container = operand.get("container").unwrap_or(&Value::Null);
    match container.get("kind").and_then(Value::as_str) {
        Some("root") => Ok((Located::default(), IDENTITY, IDENTITY)),
        Some("occurrence") => {
            let id = container
                .get("occurrence")
                .and_then(Value::as_str)
                .ok_or("it is malformed")?;
            // Occurrences nested inside the named one are listed by their keys, outermost
            // first (as `occurrence_path`, or as the object's subelements): the deepest one
            // placed wins. Their ids are built the same way as its, or, inside a design
            // inserted into it, end in their key.
            let object = operand.get("object").and_then(Value::as_str).unwrap_or("");
            let prefix = id.strip_suffix(object).filter(|_| !object.is_empty());
            let mut named = id;
            for key in listed(container.get("occurrence_path"))
                .iter()
                .chain(listed(operand.get("subelements")))
                .filter_map(Value::as_str)
            {
                let below = paths.get(named).map(|located| located.own.as_slice());
                let within = |located: &Located| {
                    below.is_some_and(|below| {
                        located.own.len() > below.len() && located.own.starts_with(below)
                    })
                };
                let prefixed = prefix.and_then(|prefix| {
                    let nested = format!("{prefix}{key}");
                    paths
                        .get_key_value(nested.as_str())
                        .filter(|(_, located)| within(located))
                        .map(|(id, _)| *id)
                });
                let mut found = paths.iter().filter(|(nested, located)| {
                    nested.rsplit(['#', ':']).next() == Some(key) && within(located)
                });
                let exact = paths
                    .get_key_value(key)
                    .filter(|(_, located)| within(located))
                    .map(|(id, _)| *id);
                // A component placed again holds its parts under ids made up from their own.
                let used = || {
                    let uses = products::Uses::of(key);
                    let mut found = paths
                        .iter()
                        .filter(|(id, located)| within(located) && uses.include(id));
                    match (found.next(), found.next()) {
                        (Some((id, _)), None) => Some(*id),
                        _ => None,
                    }
                };
                let nested = exact
                    .or_else(used)
                    .or_else(|| match (found.next(), found.next()) {
                        (Some((nested, _)), None) => Some(*nested),
                        (None, None) => prefixed,
                        _ => None,
                    });
                if let Some(nested) = nested {
                    named = nested;
                }
            }
            let located = paths.get(named).ok_or(NOT_PLACED)?;
            let world = |id: &str| worlds.get(id).copied().unwrap_or(IDENTITY);
            Ok((located.clone(), world(id), world(named)))
        }
        Some("external") => {
            // A component inside a design inserted into this one, whose contents the file
            // carries: the operand names the occurrences inside it by their keys, outermost
            // first. Its frame is in the deepest of them, and the joint holds the occurrence
            // that inserts the design: the inserted design's own joints are not carried, so
            // its parts move as one.
            let keys: Vec<&str> = listed(operand.get("subelements"))
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let named = inserted_placement(&keys, paths, inserted)?;
            let holder = inserted.get(named).copied().unwrap_or(named);
            let located = paths.get(holder).ok_or(NOT_PLACED)?;
            let world = |id: &str| worlds.get(id).copied().unwrap_or(IDENTITY);
            Ok((located.clone(), world(named), world(holder)))
        }
        _ => Err("it is malformed".to_owned()),
    }
}

/// The one occurrence inside an inserted design that `keys`, outermost first, name: the
/// last key is its own, and where several occurrences end in it, the keys before it must
/// name occurrences above it, in that order.
fn inserted_placement<'a>(
    keys: &[&str],
    paths: &BTreeMap<&str, Located>,
    inserted: &BTreeMap<&'a str, &str>,
) -> Result<&'a str, String> {
    let (last, above) = keys
        .split_last()
        .ok_or("it joins a component of another design")?;
    let found: Vec<&'a str> = inserted
        .keys()
        .copied()
        .filter(|id| id.rsplit_once('#').map(|(_, own)| own) == Some(*last))
        .collect();
    match found.as_slice() {
        [] => return Err(NOT_HELD.to_owned()),
        [one] => return Ok(*one),
        _ => {}
    }
    let fits = |id: &str| {
        let Some(at) = paths.get(id) else {
            return false;
        };
        let mut holders: Vec<(&str, usize)> = paths
            .iter()
            .filter(|(_, holder)| {
                holder.own.len() < at.own.len() && at.own.starts_with(&holder.own)
            })
            .map(|(id, holder)| (*id, holder.own.len()))
            .collect();
        holders.sort_by_key(|(_, depth)| *depth);
        let mut holders = holders.into_iter();
        above
            .iter()
            .all(|key| holders.any(|(holder, _)| own_key(holder) == *key))
    };
    let mut fitting = found.into_iter().filter(|id| fits(id));
    match (fitting.next(), fitting.next()) {
        (Some(one), None) => Ok(one),
        _ => Err(NOT_SAID.to_owned()),
    }
}

/// A definition's layout built into a part: the part, and the placement path of the first
/// occurrence it was built for. Every other occurrence at that level with the same layout
/// (see [`Layouts`]) is a copy of it.
type Built = (usize, Vec<usize>);

/// Two local transforms closer than this in every cell are the same placement: it absorbs the
/// noise of composing nested poses without merging placements anyone could tell apart.
const LAYOUT_TOLERANCE: f64 = 1e-7;

/// What a layout holds: the layout and local placement of each child.
type Held = Vec<(usize, [[f64; 4]; 3], bool)>;

/// The layouts occurrences of one component hold. Two occurrences of a component share a layout
/// when they hold the same components (compared deepest first, so a difference anywhere below
/// separates them) at the same local placements, within [`LAYOUT_TOLERANCE`].
#[derive(Default)]
struct Layouts<'a> {
    /// Each layout: its component and what it holds, as the layout and placement of each child.
    table: Vec<(String, Held)>,
    /// The layouts of each component, by component.
    of_component: BTreeMap<String, Vec<usize>>,
    /// The layout of each occurrence, by its id.
    of: BTreeMap<&'a str, usize>,
}

impl<'a> Layouts<'a> {
    fn same(a: &Held, b: &Held) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|((layout, t, hidden), (other, u, other_hidden))| {
                    hidden == other_hidden
                        && layout == other
                        && t.iter()
                            .flatten()
                            .zip(u.iter().flatten())
                            .all(|(x, y)| (x - y).abs() <= LAYOUT_TOLERANCE)
                })
    }

    /// The layout of `occurrence`, and of everything below it.
    fn classify(
        &mut self,
        occurrence: &'a Value,
        children: &BTreeMap<&'a str, Vec<&'a Value>>,
        external: &ExternalParts,
        depth: usize,
    ) -> usize {
        let id = occurrence.get("id").and_then(Value::as_str);
        if let Some(layout) = id.and_then(|id| self.of.get(id)) {
            return *layout;
        }
        let component = match id.and_then(|id| external.get(id)) {
            Some(Ok((key, _))) => format!("external:{key}"),
            Some(Err(_)) => definition_key(occurrence).unwrap_or("").to_owned(),
            None => occurrence
                .pointer("/prototype/definition")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        };
        let held: Held = if depth > MAX_DEPTH {
            // Too deep to compare: a layout of its own, which the build refuses.
            vec![(usize::MAX, [[f64::NAN; 4]; 3], false)]
        } else {
            id.and_then(|id| children.get(id))
                .into_iter()
                .flatten()
                .map(|child| {
                    (
                        self.classify(child, children, external, depth + 1),
                        // A malformed placement never matches; the build reports it.
                        transform(child).unwrap_or([[f64::NAN; 4]; 3]),
                        occurrence_hidden(child, false),
                    )
                })
                .collect()
        };
        let known = self.of_component.get(&component).and_then(|layouts| {
            layouts.iter().copied().find(|layout| {
                self.table
                    .get(*layout)
                    .is_some_and(|(_, other)| Self::same(other, &held))
            })
        });
        let layout = known.unwrap_or_else(|| {
            self.table.push((component.clone(), held));
            let layout = self.table.len() - 1;
            self.of_component.entry(component).or_default().push(layout);
            layout
        });
        if let Some(id) = id {
            self.of.insert(id, layout);
        }
        layout
    }
}

/// Where an occurrence is placed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Located {
    /// Its placement path, through the first copy of each component placed more than once that
    /// holds it: the copy a joint inside such a component is written through.
    path: Vec<usize>,
    /// Its own placement path.
    own: Vec<usize>,
    /// The length of the path to the outermost component placed more than once that holds it,
    /// when one does.
    shared: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Slice<'a> {
    Empty,
    Definition(&'a str),
    Loose,
}

impl<'a> Slice<'a> {
    fn owner(self) -> HistoryOwner<'a> {
        match self {
            Self::Definition(id) => HistoryOwner::Definition(id),
            Self::Loose => HistoryOwner::Root,
            Self::Empty => HistoryOwner::Unknown,
        }
    }
}

/// The history scope of a component slice; an unknown scope uses body and sketch links only.
#[derive(Clone, Copy)]
pub(crate) enum HistoryOwner<'a> {
    Definition(&'a str),
    Root,
    Unknown,
}

fn prepare_slices<'a>(
    model: &Model,
    slices: &slicing::Index<'_>,
    definitions: &BTreeMap<&'a str, &'a Value>,
    occurrences: &[&'a Value],
    loose: &[&'a str],
    threads: usize,
    report: &mut Report,
) -> BTreeMap<Slice<'a>, Model> {
    if threads == 1 {
        report.set_threads(threads, 1);
        return BTreeMap::new();
    }
    // Empty holders share one empty IR. Only Model.name differs, assigned by the tree.
    let mut jobs = vec![(Slice::Empty, Vec::new())];
    let mut seen = BTreeSet::new();
    for &occurrence in occurrences {
        if scope(occurrence) != Some("local") {
            continue;
        }
        let Some(key) = definition_key(occurrence) else {
            continue;
        };
        if !seen.insert(key) {
            continue;
        }
        let Some(&row) = definitions.get(key) else {
            continue;
        };
        let bodies: Vec<&str> = row
            .get("bodies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !bodies.is_empty() {
            jobs.push((Slice::Definition(key), bodies));
        }
    }
    if !loose.is_empty() {
        jobs.push((Slice::Loose, loose.to_vec()));
    }
    let largest = jobs
        .iter()
        .map(|(_, bodies)| bodies.len())
        .max()
        .unwrap_or(0);
    // Slicing clones geometry and history arenas; a single dense body can dominate.
    let entities = crate::parts::entity_count(model);
    let entities_per_body = entities.div_ceil(model.ir.geometry.bodies.len().max(1) as u64);
    // The row index and the source rows are shared; workers allocate only their slice.
    let estimate =
        crate::parallel::part_peak_bytes(entities_per_body.saturating_mul(largest as u64), largest);
    // The shared empty template is a helper, not another part worker slot.
    let workers = crate::parallel::workers(threads, jobs.len().saturating_sub(1), estimate);
    report.set_threads(threads, workers);
    if workers == 1 {
        return BTreeMap::new();
    }
    let prepared = crate::parallel::prepare_ordered(&jobs, workers, |(key, bodies)| {
        only_indexed(model, slices, bodies, key.owner(), String::new())
    });
    jobs.into_iter()
        .zip(prepared)
        .filter_map(|((key, _), part)| part.map(|part| (key, part)))
        .collect()
}

/// A design's occurrence tree, turned into parts and sub-assemblies one definition at a time.
struct Tree<'a> {
    /// The Part Studio exports of an Onshape design, read the first time a part needs one.
    studio_steps: std::cell::OnceCell<crate::decode::StudioSteps>,
    unproven: BTreeSet<String>,
    prepared: BTreeMap<Slice<'a>, Model>,
    external: &'a ExternalParts,
    external_built: BTreeMap<usize, usize>,
    left_out: Vec<LeftOut>,
    model: &'a Model,
    slices: &'a slicing::Index<'a>,
    definitions: BTreeMap<&'a str, &'a Value>,
    /// Occurrences placed inside each occurrence, by its id.
    children: BTreeMap<&'a str, Vec<&'a Value>>,
    /// The layouts of the occurrences, to build one definition per layout of a component.
    layouts: Layouts<'a>,
    /// The layouts of each component built so far, in the order first built: a layout's place
    /// in it numbers its definition.
    variants: BTreeMap<&'a str, Vec<usize>>,
    /// The bodies of components with several layouts, sliced once for every definition of them.
    own_bodies: BTreeMap<&'a str, Model>,
    /// The definitions built so far at the level being built, by component and layout.
    built: BTreeMap<(&'a str, usize), Built>,
    /// The parts of the level being built.
    parts: Vec<Model>,
    /// The definition of each of `parts`.
    part_definitions: Vec<Option<String>>,
    /// The identity of each of `parts`, for [`Assembly::identities`].
    part_identities: Vec<Option<String>>,
    /// How many occurrences have been placed, to find those placed in nothing the design places.
    placed: usize,
    /// The occurrences being built, outermost first, to refuse a placement inside itself.
    open: Vec<&'a str>,
    /// The placement indices leading to the occurrence being built.
    path: Vec<usize>,
    /// Where each occurrence is placed.
    paths: BTreeMap<&'a str, Located>,
    /// Whether every body of the design belongs to a component, so that a component naming
    /// no bodies and holding none is empty rather than one cadmpeg could not attribute.
    all_owned: bool,
    /// Whether cadmpeg attributes bodies to at least one component. When it does, a component
    /// it names no bodies for stays a named, empty component (its bodies, if any, are among
    /// the design's loose ones) instead of the whole design converting as stored.
    some_owned: bool,
    /// The components kept empty because cadmpeg does not say which bodies they own.
    unattributed: Vec<String>,
    /// The occurrences placed hidden because the source suppresses them, by name or id.
    suppressed: Vec<String>,
    /// What each component is called, by definition id: the name it was first built under.
    component_names: BTreeMap<&'a str, String>,
}

impl<'a> Tree<'a> {
    fn sliced(&mut self, key: Slice<'a>, bodies: &[&str], name: String) -> Result<Model, String> {
        let prepared = if bodies.is_empty() {
            self.prepared.get(&Slice::Empty).cloned()
        } else {
            self.prepared.remove(&key)
        };
        match prepared {
            Some(mut part) => {
                part.name = name;
                Ok(part)
            }
            None => only_indexed(self.model, self.slices, bodies, key.owner(), name),
        }
    }

    /// The placements of `occurrences` among `self.parts`; `shared`, the length of the path to
    /// the outermost component placed more than once that holds them, when one does.
    fn placements(
        &mut self,
        occurrences: &[&'a Value],
        shared: Option<usize>,
    ) -> Result<Vec<Placement>, String> {
        let definition = |row: &Value| definition_key(row).map(str::to_owned);
        let mut placements = Vec::with_capacity(occurrences.len());
        for occurrence in occurrences {
            let id = occurrence.get("id").and_then(Value::as_str).unwrap_or("");
            if let Some(Err(left)) = self.external.get(id) {
                self.left_out.push(left.clone());
                self.placed += 1;
                continue;
            }
            let index = placements.len();
            let layout = |row: &Value| {
                row.get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| self.layouts.of.get(id))
                    .copied()
            };
            let copies = occurrences
                .iter()
                .filter(|other| {
                    definition(other) == definition(occurrence)
                        && layout(other) == layout(occurrence)
                })
                .count();
            self.path.push(index);
            if let Some(id) = occurrence.get("id").and_then(Value::as_str) {
                let located = Located {
                    path: self.path.clone(),
                    own: self.path.clone(),
                    shared,
                };
                self.paths.insert(id, located);
            }
            // A placement is its own occurrence however many copies sit beside it; what it
            // holds is shared between those copies.
            let inner = if copies > 1 {
                shared.or(Some(self.path.len()))
            } else {
                shared
            };
            let part = self.part(occurrence, inner);
            self.path.pop();
            self.placed += 1;
            let suppressed = suppresses(occurrence);
            if suppressed {
                let name = occurrence
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(id);
                self.suppressed.push(name.to_owned());
            }
            let part_hidden = part
                .as_ref()
                .is_ok_and(|part| self.parts.get(*part).is_some_and(all_hidden));
            let hidden = occurrence_hidden(occurrence, part_hidden);
            placements.push(Placement {
                unproven: self.unproven.contains(id),
                hidden,
                name: occurrence
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                part: part?,
                transform: transform(occurrence)?,
            });
        }
        Ok(placements)
    }

    /// The identity of what occurrence `id` places: its layout, the same for every occurrence
    /// of one component that holds the same below it, at any level.
    fn layout_identity(&self, id: &str) -> Option<String> {
        self.layouts
            .of
            .get(id)
            .map(|layout| format!("layout {layout}"))
    }

    /// Counts and records the occurrences inside `id`, an occurrence of a definition already
    /// built at this level, whose own placements are that definition's: `first` is the path of
    /// the copy it matches, and `shared` as for [`Tree::placements`].
    fn reuse_inside(&mut self, id: &str, first: &[usize], shared: Option<usize>) {
        let inner: Vec<&'a Value> = self.children.get(id).cloned().unwrap_or_default();
        for (index, occurrence) in inner.iter().enumerate() {
            self.placed += 1;
            self.path.push(index);
            let mut path = first.to_vec();
            path.push(index);
            if let Some(id) = occurrence.get("id").and_then(Value::as_str) {
                let located = Located {
                    path: path.clone(),
                    own: self.path.clone(),
                    shared,
                };
                self.paths.insert(id, located);
                if self.path.len() <= MAX_DEPTH {
                    self.reuse_inside(id, &path, shared);
                }
            }
            self.path.pop();
        }
    }

    /// Gives `part` the STEP export of the Part Studio its bodies come from, when it has none.
    fn keep_studio_step(&self, part: &mut Model) {
        if part.source_step.is_some() || part.ir.geometry.bodies.is_empty() {
            return;
        }
        let steps = self
            .studio_steps
            .get_or_init(|| crate::decode::StudioSteps::of(&self.model.ir));
        part.source_step = steps.for_bodies(part.ir.geometry.bodies.iter().map(|b| b.id.as_str()));
    }

    /// The part an occurrence places: its definition's bodies, and, when components are
    /// placed inside it, those as a sub-assembly beside them. `shared` is for the components
    /// inside it, as for [`Tree::placements`].
    fn part(&mut self, occurrence: &'a Value, shared: Option<usize>) -> Result<usize, String> {
        let id = occurrence.get("id").and_then(Value::as_str).unwrap_or("");
        if let Some(Ok((key, model))) = self.external.get(id) {
            if let Some(part) = self.external_built.get(key) {
                return Ok(*part);
            }
            let mut copy = model.as_ref().clone();
            // An Onshape part built from its Part Studio keeps what that studio states.
            if !id.starts_with("onshape:") {
                self.keep_studio_step(&mut copy);
            }
            self.parts.push(copy);
            self.part_definitions.push(None);
            self.part_identities.push(self.layout_identity(id));
            let part = self.parts.len() - 1;
            self.external_built.insert(*key, part);
            return Ok(part);
        }
        let definition =
            definition_key(occurrence).ok_or("a component placement names no component")?;
        let id = occurrence.get("id").and_then(Value::as_str).unwrap_or("");
        let external = matches!(scope(occurrence), Some("external" | "unresolved"));
        let inner: Vec<&'a Value> = self.children.get(id).cloned().unwrap_or_default();
        for child in &inner {
            transform(child)?;
        }
        let layout = self.layouts.of.get(id).copied().unwrap_or(usize::MAX);
        if let Some((part, first)) = self.built.get(&(definition, layout)) {
            let (part, first) = (*part, first.clone());
            self.reuse_inside(id, &first, shared);
            return Ok(part);
        }
        if self.open.contains(&id) || self.open.len() >= MAX_DEPTH {
            return Err("its components nest too deep or inside themselves".to_owned());
        }
        let empty = Value::Null;
        let row = if external {
            &empty
        } else {
            self.definitions
                .get(definition)
                .ok_or("a component placement names a component the design lacks")?
        };
        let bodies: Vec<&str> = row
            .get("bodies")
            .and_then(Value::as_array)
            .map(|bodies| bodies.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let inserted_name = if external {
            inserted_design_name(self.slices.document, occurrence)
        } else {
            None
        };
        let name = inserted_name
            .or_else(|| name_of(row))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} component {}", self.model.name, self.parts.len() + 1));
        self.component_names
            .entry(definition)
            .or_insert_with(|| name.clone());
        // A component whose occurrences hold different layouts is one definition per layout,
        // the first as the component is named and the others numbered.
        let seen = self.variants.entry(definition).or_default();
        let number = match seen.iter().position(|seen| *seen == layout) {
            Some(at) => at + 1,
            None => {
                seen.push(layout);
                seen.len()
            }
        };
        let name = if number > 1 {
            format!("{name} ({number})")
        } else {
            name
        };
        let model = if inner.is_empty() {
            if bodies.is_empty() {
                if let Some(part) = historical_component(self.model, definition, name.clone())? {
                    part
                } else if self.all_owned || external {
                    self.sliced(Slice::Empty, &[], name)?
                } else if self.some_owned {
                    self.unattributed.push(name.clone());
                    self.sliced(Slice::Empty, &[], name)?
                } else {
                    return Err(format!(
                        "cadmpeg does not say which bodies belong to component {}",
                        name_of(row).unwrap_or(definition)
                    ));
                }
            } else {
                self.sliced(Slice::Definition(definition), &bodies, name)?
            }
        } else {
            // A sub-assembly: the components inside it, and its own bodies at its origin.
            let outer_left_out = std::mem::take(&mut self.left_out);
            let outer = std::mem::take(&mut self.parts);
            let outer_definitions = std::mem::take(&mut self.part_definitions);
            let outer_identities = std::mem::take(&mut self.part_identities);
            let outer_built = std::mem::take(&mut self.built);
            let outer_external = std::mem::take(&mut self.external_built);
            self.open.push(id);
            let placed = self.placements(&inner, shared);
            self.open.pop();
            let mut placements = placed?;
            let historical = if bodies.is_empty() {
                historical_component(self.model, definition, format!("{name} bodies"))?
            } else {
                None
            };
            let own_part = if !bodies.is_empty() || historical.is_some() {
                // The component's own bodies are the same in every layout: sliced once.
                let shared_bodies = self
                    .layouts
                    .of_component
                    .get(definition)
                    .is_some_and(|layouts| layouts.len() > 1);
                let own = if let Some(own) = historical {
                    own
                } else {
                    match self.own_bodies.get(definition) {
                        Some(cached) => {
                            let mut own = cached.clone();
                            own.name = format!("{name} bodies");
                            own
                        }
                        None => {
                            let own = self.sliced(
                                Slice::Definition(definition),
                                &bodies,
                                format!("{name} bodies"),
                            )?;
                            if shared_bodies {
                                self.own_bodies.insert(definition, own.clone());
                            }
                            own
                        }
                    }
                };
                let hidden = all_hidden(&own);
                self.parts.push(own);
                self.part_definitions.push(Some(definition.to_owned()));
                self.part_identities
                    .push(Some(format!("bodies of {definition}")));
                placements.push(Placement {
                    unproven: false,
                    hidden,
                    name: None,
                    part: self.parts.len() - 1,
                    transform: IDENTITY,
                });
                Some(self.parts.len() - 1)
            } else {
                None
            };
            let parts = std::mem::replace(&mut self.parts, outer);
            let inner_definitions =
                std::mem::replace(&mut self.part_definitions, outer_definitions);
            let inner_identities = std::mem::replace(&mut self.part_identities, outer_identities);
            self.built = outer_built;
            self.external_built = outer_external;
            let mut holder = self.sliced(Slice::Empty, &[], name)?;
            holder.assembly = Some(Assembly {
                own_part,
                parts: parts.into(),
                placements,
                joints: Vec::new(),
                left_out: std::mem::replace(&mut self.left_out, outer_left_out),
                held: Vec::new(),
                joint_notes: Vec::new(),
                stored_placements: Vec::new(),
                identities: inner_identities,
                definitions: inner_definitions,
            });
            holder
        };
        let mut model = model;
        if model.assembly.is_none() {
            self.keep_studio_step(&mut model);
        }
        self.parts.push(model);
        self.part_definitions.push(Some(definition.to_owned()));
        self.part_identities.push(self.layout_identity(id));
        let index = self.parts.len() - 1;
        self.built
            .insert((definition, layout), (index, self.path.clone()));
        Ok(index)
    }
}

/// Whether an occurrence places a component of this design (`local`) or another design
/// (`external`).
fn scope(occurrence: &Value) -> Option<&str> {
    occurrence
        .pointer("/prototype/kind")
        .and_then(Value::as_str)
}

/// What makes two placements copies of each other: the component they place, or for a
/// design inserted into this one, the occurrence itself.
fn definition_key(occurrence: &Value) -> Option<&str> {
    match scope(occurrence) {
        Some("external" | "unresolved") => occurrence.get("id").and_then(Value::as_str),
        _ => occurrence
            .pointer("/prototype/definition")
            .and_then(Value::as_str),
    }
}

/// Each occurrence inside a design inserted into this one, with the occurrence that inserts
/// that design (the nearest external occurrence above it).
fn inserted_designs<'a>(occurrences: &[&'a Value]) -> BTreeMap<&'a str, &'a str> {
    let by_id: BTreeMap<&str, &Value> = occurrences
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, *row)))
        .collect();
    let mut out = BTreeMap::new();
    for (id, row) in &by_id {
        let mut parent = row.pointer("/parent/occurrence").and_then(Value::as_str);
        let mut depth = 0;
        while let Some(up) = parent {
            depth += 1;
            let Some(row) = by_id.get(up).filter(|_| depth <= MAX_DEPTH) else {
                break;
            };
            if scope(row) == Some("external") {
                out.insert(*id, up);
                break;
            }
            parent = row.pointer("/parent/occurrence").and_then(Value::as_str);
        }
    }
    out
}

/// Says which components of a design's own file came across as geometry alone because their
/// history could not be sliced out of the design, and why. Components are named from `names`,
/// by definition id, so the note does not depend on which thread sliced them first; a slice
/// the design does not use has no name and is not counted. Parts selected through [`only`]
/// (Onshape and FreeCAD links) are not covered.
fn note_refused_histories(
    mut refused: Vec<slicing::Refused>,
    names: &BTreeMap<&str, String>,
    report: &mut Report,
) {
    refused.retain_mut(|r| {
        if r.id.is_empty() {
            return true;
        }
        match names.get(r.id.as_str()) {
            Some(name) => {
                r.name.clone_from(name);
                true
            }
            None => false,
        }
    });
    if refused.is_empty() {
        return;
    }
    refused.sort();
    refused.dedup_by(|a, b| a.id == b.id);
    let shown: Vec<&str> = refused.iter().take(3).map(|r| r.name.as_str()).collect();
    let first = refused.first().map_or("", |r| r.why.as_str());
    report.push_coded(
        Severity::Degraded,
        "components",
        "history/component-slice-refused",
        format!(
            "the history of {} component(s) is left out and their geometry is written alone ({}{}): {first}",
            refused.len(),
            shown.join(", "),
            if refused.len() > shown.len() { ", ..." } else { "" }
        ),
    );
}

/// Names the sketches of other components that came without their dimensions, by the definition
/// that takes them.
fn note_fixed_sketches(
    sketches: &BTreeSet<(String, String)>,
    names: &BTreeMap<&str, String>,
    report: &mut Report,
) {
    for (definition, shown) in sketches {
        let part = match names.get(definition.as_str()) {
            Some(name) => name.as_str(),
            None if definition.is_empty() => "the design's own bodies",
            None => continue,
        };
        report.push_coded(
            Severity::Info,
            "components",
            "history/foreign-sketch-fixed",
            format!("{part}: {shown} of another component comes with fixed curves, without its dimensions, because they depend on other geometry of that component"),
        );
    }
}

/// Says which steps of other components change a part's bodies but stay out of it, and why.
fn note_declined_steps(
    model: &Model,
    declined: &BTreeSet<(String, String, &'static str)>,
    report: &mut Report,
) {
    for (definition, step, why) in declined.iter().take(20) {
        let part = model
            .ir
            .model
            .product_definitions
            .iter()
            .find(|part| part.id.as_str() == definition)
            .and_then(|part| part.label.as_deref())
            .unwrap_or("a component");
        let step = model
            .ir
            .design
            .features
            .iter()
            .find(|feature| feature.id.as_str() == step)
            .and_then(|feature| serde_json::to_value(feature).ok())
            .and_then(|feature| feature.get("name")?.as_str().map(str::to_owned))
            .map_or_else(
                || "steps of other components".to_owned(),
                |name| format!("the step {name:?} of another component"),
            );
        report.push_coded(
            Severity::Degraded,
            "components",
            "history/visiting-step-left-out",
            format!("{part}: {step} changes it but is left out: {why}"),
        );
    }
}

/// The name of the design an external occurrence inserts, as the file stores it with the
/// inserted design's file name.
fn inserted_design_name<'v>(document: &'v Value, occurrence: &Value) -> Option<&'v str> {
    let path = occurrence
        .pointer("/prototype/document/path")
        .and_then(Value::as_str)?;
    let file = file_name(path);
    document
        .pointer("/native/f3d/xref_designs")
        .and_then(Value::as_array)?
        .iter()
        .find(|design| design.get("target_file_name").and_then(Value::as_str) == Some(file))
        .and_then(|design| design.get("display_name").and_then(Value::as_str))
        .filter(|name| !name.trim().is_empty())
}

fn name_of(definition: &Value) -> Option<&str> {
    ["label", "source_name"]
        .into_iter()
        .find_map(|key| definition.get(key).and_then(Value::as_str))
        .filter(|name| !name.trim().is_empty())
}

/// A component whose final output was consumed still has its last own result. The stored
/// states of a consumed body are not read through the design layer yet, so there is none to use.
fn historical_component(
    _model: &Model,
    _definition: &str,
    _name: String,
) -> Result<Option<Model>, String> {
    Ok(None)
}

/// One part of `document`. A history that cannot be sliced out leaves the part its geometry
/// alone, and no note says so.
pub(crate) fn only(
    model: &Model,
    document: &Value,
    bodies: &[&str],
    owner: HistoryOwner<'_>,
    name: String,
) -> Result<Model, String> {
    let slices = slicing::Index::value(document)?;
    only_indexed(model, &slices, bodies, owner, name)
}

fn only_indexed(
    model: &Model,
    slices: &slicing::Index<'_>,
    bodies: &[&str],
    owner: HistoryOwner<'_>,
    name: String,
) -> Result<Model, String> {
    match slice(model, slices, bodies, owner, name.clone(), true) {
        Ok(part) => Ok(part),
        Err(why) => {
            // A definition is named by `note_refused_histories`: a job on another thread does
            // not have the name yet. An unknown owner is the empty slice, or `only`.
            let refusal = match owner {
                HistoryOwner::Definition(id) => Some((id.to_owned(), String::new())),
                HistoryOwner::Root => Some((String::new(), "the design's own bodies".to_owned())),
                HistoryOwner::Unknown => None,
            };
            if let (Some((id, name)), Ok(mut refused)) = (refusal, slices.refused.lock()) {
                refused.push(slicing::Refused { name, id, why });
            }
            slice(model, slices, bodies, owner, name, false)
        }
    }
}

/// `model` reduced to `bodies` and the geometry they reach, named `name`.
pub(crate) fn geometry_only(
    model: &Model,
    document: &Value,
    bodies: &[&str],
    name: String,
) -> Result<Model, String> {
    let slices = slicing::Index::value(document)?;
    slice(model, &slices, bodies, HistoryOwner::Unknown, name, false)
}

/// Whether any of `bodies` has a face.
fn has_faces(model: &Model, bodies: &[&str]) -> bool {
    let geometry = &model.ir.geometry;
    let regions: BTreeSet<&str> = geometry
        .regions
        .iter()
        .filter(|region| bodies.contains(&region.body.as_str()))
        .map(|region| region.id.as_str())
        .collect();
    let shells: BTreeSet<&str> = geometry
        .shells
        .iter()
        .filter(|shell| regions.contains(shell.region.as_str()))
        .map(|shell| shell.id.as_str())
        .collect();
    geometry
        .faces
        .iter()
        .any(|face| shells.contains(face.shell.as_str()))
}

/// [`only`] with its `history` or [`geometry_only`] without. A feature is the part's when
/// its definition owns it, it makes one of `bodies`, or it builds a sketch the component
/// owns. A bodyless component's steps can instead follow their stored-state bodies to a
/// colocated part, or, for a primitive, to the part whose body its frame fits. A step of the
/// same timeline that changes the part's body but can't be given to it stays as a refused step,
/// so that the part's history stops there. Referenced features come along, except those owned
/// by another definition or making only other bodies. Timeline dependencies do not establish
/// membership.
fn slice(
    model: &Model,
    slices: &slicing::Index<'_>,
    bodies: &[&str],
    owner: HistoryOwner<'_>,
    name: String,
    history: bool,
) -> Result<Model, String> {
    let document = slices.document;
    let wire = document
        .get("model")
        .and_then(Value::as_object)
        .ok_or("the model is malformed")?;
    let rows = &slices.rows;
    let mut keep: BTreeMap<&str, ()> = BTreeMap::new();
    let mut queue: Vec<&str> = Vec::new();
    for body in bodies {
        if rows.contains_key(*body) && keep.insert(body, ()).is_none() {
            queue.push(body);
        }
    }
    let ours = |ids: Option<&Value>| {
        ids.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|id| bodies.contains(&id))
    };
    let root_definitions: BTreeSet<&str> = wire
        .get("product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.pointer("/storage/kind").and_then(Value::as_str) == Some("file")
                && row.pointer("/storage/source").is_none()
        })
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    fn product_definition<'a>(
        row: &'a Value,
        roots: &BTreeSet<&str>,
        followers: &BTreeMap<&'a str, &'a str>,
    ) -> Option<&'a str> {
        let follows = row
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| followers.get(id).copied());
        if follows.is_some() {
            return follows;
        }
        row.get("product_definition")
            .and_then(Value::as_str)
            .filter(|id| !roots.contains(id))
    }
    let definition = match owner {
        HistoryOwner::Definition(id) => Some(id).filter(|id| !root_definitions.contains(id)),
        HistoryOwner::Root | HistoryOwner::Unknown => None,
    };
    // The component whose coordinates this part's bodies and features are in.
    let frame_of = match owner {
        HistoryOwner::Definition(id) => HistoryOwner::Definition(stored_frame_component(wire, id)),
        owner => owner,
    };
    // A Fusion root component folded into an embedded part has a file container beside it
    // (see `products::file_containers`). cadmpeg leaves the history of the document root
    // unowned. That history has exactly one owner: the folded root's slice when that slice
    // exists (the root holds bodies), else the loose slice, as before.
    let folds_root = |id: &str| {
        id.starts_with("f3d:model:component#")
            && root_definitions.contains(serde_json::json!([id, "file"]).to_string().as_str())
    };
    let folded_root = matches!(owner, HistoryOwner::Definition(id) if folds_root(id));
    let root_slice_exists = wire
        .get("product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .is_some_and(folds_root)
                && row
                    .get("bodies")
                    .and_then(Value::as_array)
                    .is_some_and(|bodies| !bodies.is_empty())
        });
    // A component without bodies of its own becomes no part, so no slice would hold the steps it
    // owns. Such a step belongs to the one part holding every body it built, when both
    // components have the same place: its sketches and planes are then in that part's coordinates.
    let bodiless: BTreeSet<&str> = wire
        .get("product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("bodies")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        })
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    let occurrences = wire
        .get("occurrences")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let state_index = history.then(|| slices.states(&model.ir)).transpose()?;
    let histories = if history {
        crate::design_history::histories(&model.ir.design).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut scopes: BTreeMap<String, &str> = histories
        .iter()
        .flat_map(|history| {
            history
                .members
                .iter()
                .map(|id| (id.clone(), history.definition.as_str()))
        })
        .collect();
    if history {
        for sketch in &model.ir.design.sketches {
            if let Some(scope) = scopes.get(sketch.owner.as_str()).copied() {
                scopes
                    .entry(crate::design_history::synthetic(
                        sketch.owner.as_str(),
                        sketch.id.as_str(),
                    ))
                    .or_insert(scope);
            }
        }
    }
    let mut body_owners: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for part in wire
        .get("product_definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = part.get("id").and_then(Value::as_str) else {
            continue;
        };
        for body in part
            .get("bodies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            body_owners.entry(body).or_default().insert(id);
        }
    }
    let followers = match state_index {
        Some(states) => base_followers(
            &model.ir,
            slices,
            &histories,
            &states.feature_bodies,
            &body_owners,
            &root_definitions,
        )?,
        None => BTreeMap::new(),
    };
    let owned = |row: &Value| match owner {
        HistoryOwner::Definition(_) => {
            let owner = product_definition(row, &root_definitions, &followers);
            owner == definition || (folded_root && owner.is_none())
        }
        HistoryOwner::Root => {
            let owner = product_definition(row, &root_definitions, &followers);
            owner == definition && !(owner.is_none() && root_slice_exists)
        }
        HistoryOwner::Unknown => false,
    };
    // Missing component ownership means the timeline's scope, not an unrelated root
    // document. Archive document containers and the root component have distinct ids.
    let feature_owner = |row: &Value| {
        row.get("id")
            .and_then(Value::as_str)
            .and_then(|id| followers.get(id).copied())
            .or_else(|| row.get("product_definition").and_then(Value::as_str))
            .or_else(|| {
                row.get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| scopes.get(id).copied())
            })
            .map(str::to_owned)
    };
    // A document, or the definition a timeline builds, that nothing places is the world itself.
    let documents: BTreeSet<&str> = histories
        .iter()
        .map(|history| history.definition.as_str())
        .chain(root_definitions.iter().copied())
        .collect();
    let world = |id: &str| {
        let placed = occurrences
            .iter()
            .any(|row| definition_key(row) == Some(id));
        if !placed && documents.contains(id) {
            return Some(IDENTITY);
        }
        single_world(occurrences, Some(id))
    };
    let here_world = match frame_of {
        HistoryOwner::Definition(id) => world(id),
        HistoryOwner::Root => Some(IDENTITY),
        HistoryOwner::Unknown => None,
    };
    // Where this part's component sits in the component `owner` that holds it, for a part with
    // more than one place in the world: a design inserted twice holds its components the same way
    // each time.
    let inside = |owner: &str| match frame_of {
        HistoryOwner::Definition(id) if here_world.is_none() => pose_inside(occurrences, id, owner),
        _ => None,
    };
    let mut pastes = match state_index.filter(|_| !bodies.is_empty()) {
        Some(index) => pastes::Pastes::read(&model.ir.design, rows, index, bodies, &body_owners)?,
        None => pastes::Pastes::default(),
    };
    // Whether a component without bodies, at the same place as this part, owns the row.
    let beside = |row: &Value| {
        definition.is_some()
            && feature_owner(row).is_some_and(|owner| {
                Some(owner.as_str()) != definition
                    && bodiless.contains(owner.as_str())
                    && here_world
                        .zip(world(&owner))
                        .or_else(|| Some((inside(&owner)?, IDENTITY)))
                        .is_some_and(|(here, there)| poses::close(&here, &there))
            })
    };
    // Whether the row is in the coordinates of this part, and whether a sketch is.
    let in_part = |row: &Value| {
        owned(row)
            || matches!(frame_of, HistoryOwner::Definition(id)
                if feature_owner(row).as_deref() == Some(id))
    };
    let builder = |sketch: &str| {
        let sketches = &model.ir.design.sketches;
        let owner = sketches
            .iter()
            .find(|row| row.id.as_str() == sketch)
            .map(|row| row.owner.as_str())?;
        rows.get(owner).map(|entry| entry.row)
    };
    let drawn_here = |sketch: &str| builder(sketch).is_some_and(in_part);
    // How the current positions put what `owner` states into the part.
    let across = |owner: &str| match inside(owner) {
        Some(within) => Some(inverse(&within)),
        None => here_world
            .zip(world(owner))
            .map(|(here, there)| compose(&inverse(&here), &there)),
    };
    // Whether the finished design does without the step.
    let idle = |row: &Value| {
        row.get("suppressed").and_then(Value::as_bool) == Some(true)
            || row.pointer("/source_properties/rolled_back").is_some()
    };
    // The steps of a component without bodies that changed this part's bodies, with the movement
    // that takes what they draw into the part's coordinates: where that component is placed, and
    // how often, says nothing more.
    let mut placed: BTreeMap<&str, Placement3x4> = BTreeMap::new();
    // Where the sketch of such a step's profile lay in the part at the pick, where the step states
    // its place in its own component and its faces show where that one was.
    let mut proven_picks: BTreeMap<&str, Placement3x4> = BTreeMap::new();
    if let (Some(definition), Some(index)) = (definition, state_index) {
        let lookup = slices.lookup(&model.ir)?;
        for feature in &model.ir.design.features {
            let id = feature.id.as_str();
            if !index.feature_bodies.get(id).is_some_and(|changed| {
                !changed.is_empty() && changed.iter().all(|body| bodies.contains(&body.as_str()))
            }) {
                continue;
            }
            let Some(owner) = rows
                .get(id)
                .and_then(|entry| feature_owner(entry.row))
                .filter(|owner| owner != definition && bodiless.contains(owner.as_str()))
            else {
                continue;
            };
            if index.framed.contains(id) || draws_nothing(&model.ir, lookup, feature)? {
                placed.insert(id, IDENTITY);
                continue;
            }
            let Some(evidence) = index.evidence.get(id) else {
                continue;
            };
            let between = across(&owner);
            let at_pick = picked_place::stated(feature)
                .and_then(Result::ok)
                .filter(|_| !drawn_here(&evidence.sketch));
            let proven = at_pick.and_then(|at| {
                // A step of a component at this part's place gets its sketch by the current
                // positions, any other one by the places tried below.
                let usual: Vec<Placement3x4> = std::iter::once(IDENTITY)
                    .chain(between)
                    .chain(
                        rows.get(id)
                            .filter(|entry| beside(entry.row))
                            .and_then(|_| across(&feature_owner(builder(&evidence.sketch)?)?)),
                    )
                    .collect();
                picked_place::proven(evidence, &at, between, &usual)
            });
            if let Some((by, drawn)) = proven {
                placed.insert(id, by);
                proven_picks.insert(id, drawn);
                continue;
            }
            // Drawn where the body still is, or before its component moved to its place.
            let fits: Vec<Placement3x4> = std::iter::once(IDENTITY)
                .chain(between.filter(|by| !poses::close(by, &IDENTITY)))
                .filter(|by| evidence.fits(by))
                .collect();
            if let [by] = fits.as_slice() {
                placed.insert(id, *by);
            }
        }
    }
    // The steps that made a tool one of this part's steps used up, and that step.
    let tools: BTreeSet<String> = match state_index.filter(|_| definition.is_some()) {
        Some(index) => {
            let sole: BTreeSet<&str> = bodies
                .iter()
                .copied()
                .filter(|body| {
                    body_owners
                        .get(body)
                        .is_some_and(|owners| owners.len() == 1)
                })
                .collect();
            index
                .consumed
                .tool_steps(&sole, &index.feature_bodies, &index.settled, &|id| {
                    rows.get(id)
                        .is_some_and(|entry| owned(entry.row) || beside(entry.row))
                })
        }
        None => BTreeSet::new(),
    };
    let adopted = |row: &Value| {
        if row
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| tools.contains(id))
            && beside(row)
        {
            return true;
        }
        (beside(row)
            || row
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| placed.contains_key(id)))
            && row
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| state_index?.feature_bodies.get(id))
                .is_some_and(|changed| {
                    !changed.is_empty()
                        && changed.iter().all(|id| {
                            bodies.contains(&id.as_str())
                                && body_owners.get(id.as_str()).is_some_and(|owners| {
                                    owners.len() == 1
                                        && definition.is_some_and(|id| owners.contains(id))
                                })
                        })
                })
    };
    // A step of a component without bodies, elsewhere than this part, that the stored states show
    // to change a body: they alone say where it was made, not the outputs it records.
    let unproven = |row: &Value| {
        definition.is_some()
            && !beside(row)
            && product_definition(row, &root_definitions, &followers).is_none()
            && feature_owner(row).is_some_and(|owner| {
                Some(owner.as_str()) != definition && bodiless.contains(owner.as_str())
            })
            && row
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| state_index?.feature_bodies.get(id))
                .is_some_and(|changed| !changed.is_empty())
    };
    // Explicit ownership takes precedence over output links from older files.
    let foreign = |row: &Value| {
        if adopted(row) {
            return false;
        }
        if unproven(row) {
            return true;
        }
        if let Some(owner) = product_definition(row, &root_definitions, &followers) {
            return Some(owner) != definition;
        }
        // A root sketch has no ownership field: repeated parts must resolve its instance
        // before following its binder, just as for a sketch with an explicit foreign owner.
        if definition.is_some() && here_world.is_none() && sketched(row).is_some() {
            return true;
        }
        row.get("outputs")
            .and_then(Value::as_array)
            .is_some_and(|ids| !ids.is_empty())
            && !ours(row.get("outputs"))
    };
    // A component holding others, whose own bodies are saved edges only, has no solid for a
    // feature to build: keeping one would add bodies the components inside it already hold.
    let saved_edges_only = !bodies.is_empty()
        && definition.is_some_and(|id| {
            wire.get("product_definitions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|row| row.get("id").and_then(Value::as_str) == Some(id))
                .any(|row| {
                    row.get("occurrences")
                        .and_then(Value::as_array)
                        .is_some_and(|children| !children.is_empty())
                })
        })
        && !has_faces(model, bodies);
    let builds_solid = |row: &Value| {
        saved_edges_only
            && !matches!(
                row.pointer("/definition/value/kind")
                    .and_then(Value::as_str),
                Some("sketch" | "spatial_sketch" | "datum")
            )
    };
    // Each sketch's features: a profile reaches its sketch, not the feature that builds it.
    let mut binders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    if history && !bodies.is_empty() {
        let features = wire.get("features").and_then(Value::as_array);
        for row in features.map_or(&[][..], Vec::as_slice) {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            if let Some(sketch) = sketched(row) {
                binders.entry(sketch).or_default().push(id);
            }
            if (owned(row) || adopted(row) || (ours(row.get("outputs")) && !foreign(row)))
                && !builds_solid(row)
                && !pastes.leaves_out(id)
                && keep.insert(id, ()).is_none()
            {
                queue.push(id);
            }
        }
        let parameters = wire.get("parameters").and_then(Value::as_array);
        for row in parameters.map_or(&[][..], Vec::as_slice) {
            if owned(row) {
                if let Some(id) = row.get("id").and_then(Value::as_str) {
                    if keep.insert(id, ()).is_none() {
                        queue.push(id);
                    }
                }
            }
        }
        let definitions = wire.get("product_definitions").and_then(Value::as_array);
        for component in definitions.map_or(&[][..], Vec::as_slice) {
            let selected = match definition {
                Some(id) => component.get("id").and_then(Value::as_str) == Some(id),
                None => ours(component.get("bodies")),
            };
            if !selected {
                continue;
            }
            let sketches = component.get("sketches").and_then(Value::as_array);
            for sketch in sketches.map_or(&[][..], Vec::as_slice) {
                if let Some(id) = sketch.as_str() {
                    if rows.contains_key(id) && keep.insert(id, ()).is_none() {
                        queue.push(id);
                    }
                }
            }
        }
    }
    while let Some(id) = queue.pop() {
        let Some(entry) = rows.get(id) else {
            continue;
        };
        let arena = entry.arena;
        let row = slices.whole(entry.row);
        let row = row.as_ref();
        let mut refs: Vec<&str> = slices
            .children
            .get(id)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        if arena == "features" {
            for (key, value) in row.as_object().into_iter().flatten() {
                if key != "dependencies" && key != "regeneration_parent" {
                    strings(value, &mut refs);
                }
            }
        } else {
            strings(row, &mut refs);
        }
        if history && arena == "sketches" {
            refs.extend(binders.get(id).into_iter().flatten().copied());
        }
        for reference in refs {
            if let Some((id, entry)) = rows.get_key_value(reference) {
                let follow = !NOT_GEOMETRY.contains(&entry.arena)
                    || (history
                        && !bodies.is_empty()
                        && entry.arena == "features"
                        && !foreign(entry.row)
                        && !builds_solid(entry.row)
                        && !pastes.leaves_out(id));
                if follow && keep.insert(id.as_str(), ()).is_none() {
                    queue.push(id.as_str());
                }
            }
        }
    }
    // A history body comes along with its producing or consuming feature. Its topology
    // stays nested, separate from the component's final geometry.
    if history {
        let nests: Vec<&str> = slices
            .nests
            .iter()
            .filter(|(feature, _)| keep.contains_key(feature.as_str()))
            .flat_map(|(_, ids)| ids.iter().map(String::as_str))
            .collect();
        for id in nests {
            keep.insert(id, ());
        }
    }
    // A sketch another component builds that a feature of this one uses (designing in the
    // context of an assembly): carry its sketch feature in, with the sketch's plane moved from
    // that component's coordinates into this one's. Repeated using components need a unique
    // instance whose selected profile fits the stored part.
    let mut carried: BTreeMap<String, Placement3x4> = BTreeMap::new();
    let mut carried_features: BTreeSet<String> = BTreeSet::new();
    // The datums taken over, as this part states them, the sketches taken over with their
    // dimensions, and why a datum or sketch a step needs is not in the part.
    let mut taken = Taken::default();
    // The steps that need a sketch at another place than the one this part holds it at.
    let mut apart: BTreeMap<String, &'static str> = BTreeMap::new();
    if history && !bodies.is_empty() {
        let occurrences = wire
            .get("occurrences")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let here = here_world;
        // Sketches this component's own features use (a profile, a path), not every sketch
        // its rows happen to reach, each with the steps that do.
        let mut used: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        // The datums they use, each with the first step that does.
        let mut datums: BTreeMap<String, String> = BTreeMap::new();
        let mut unprojected: Vec<&str> = Vec::new();
        // The sketches whose place in the part their step's result shows. `None` when two steps
        // show different ones.
        let mut shown: BTreeMap<&str, Option<Placement3x4>> = BTreeMap::new();
        // The place in the part that a step states for the sketch of its profile, by sketch and
        // step. It counts before every other sign of where the sketch lay.
        let mut picked: BTreeMap<String, BTreeMap<String, Placement3x4>> = BTreeMap::new();
        let lookup = slices.lookup(&model.ir)?;
        // A step that isn't projected names its sketches only in the design.
        let stated: BTreeMap<&str, &cadmpeg_ir::design::feature::Feature> = model
            .ir
            .design
            .features
            .iter()
            .map(|feature| (feature.id.as_str(), feature))
            .collect();
        for id in keep.keys() {
            let Some(entry) = rows.get(*id).filter(|entry| entry.arena == "features") else {
                continue;
            };
            let row = entry.row;
            if !(owned(row) || adopted(row)) {
                continue;
            }
            // The stated frame ends in the step's component, which is the part's or was proven.
            let at_pick = if idle(row) {
                None
            } else if in_part(row) {
                stated
                    .get(id)
                    .and_then(|feature| picked_place::stated(feature)?.ok())
            } else {
                proven_picks.get(id).copied()
            };
            // Each sketch of a loft or a sweep has a place of its own, in the step's component.
            let sections = stated.get(id).filter(|_| !idle(row) && in_part(row));
            for (sketch, at) in sections
                .into_iter()
                .flat_map(|step| section_place::stated(step))
            {
                picked
                    .entry(sketch.to_owned())
                    .or_default()
                    .insert((*id).to_owned(), at);
            }
            if let Some((feature, at)) = stated.get(id).zip(at_pick) {
                for sketch in lookup.profile_sketches(feature)? {
                    picked
                        .entry(sketch)
                        .or_default()
                        .insert((*id).to_owned(), at);
                }
            }
            if let Some((by, evidence)) = placed
                .get(id)
                .filter(|_| !beside(row))
                .filter(|_| at_pick.is_none() && !proven_picks.contains_key(id))
                .zip(state_index.and_then(|index| index.evidence.get(*id)))
            {
                shown
                    .entry(evidence.sketch.as_str())
                    .and_modify(|held| {
                        *held = held.filter(|held| poses::close(held, by));
                    })
                    .or_insert(Some(*by));
            }
            if let Some(feature) = stated.get(id) {
                let needs = lookup.needs(&model.ir, feature)?;
                for datum in needs.datums {
                    // The earliest step decides: components can have moved after any of them.
                    let rank = |step: &str| {
                        histories
                            .iter()
                            .find_map(|history| history.members.iter().position(|m| m == step))
                    };
                    let first = datums.entry(datum).or_insert_with(|| (*id).to_owned());
                    if rank(id) < rank(first) {
                        *first = (*id).to_owned();
                    }
                }
                if sketched(row).is_none() {
                    for sketch in needs.sketches {
                        if rows.get(&sketch).is_some_and(|e| e.arena == "sketches") {
                            used.entry(sketch).or_default().insert((*id).to_owned());
                        }
                    }
                }
                // The part's own sketch that can't be projected has no row, so the walk has not
                // reached it: without it the part would lose why its step stops.
                unprojected.extend(
                    lookup
                        .sketch_of_step(id)
                        .filter(|sketch| !rows.contains_key(*sketch)),
                );
            }
            if sketched(row).is_some() {
                continue;
            }
            let native = row
                .pointer("/definition/value/kind")
                .and_then(Value::as_str)
                == Some("native");
            let design = stated
                .get(id)
                .filter(|_| native)
                .and_then(|feature| serde_json::to_value(&feature.definition).ok())
                .unwrap_or(Value::Null);
            let mut refs = Vec::new();
            strings(row.get("definition").unwrap_or(&Value::Null), &mut refs);
            strings(&design, &mut refs);
            for sketch in refs {
                if rows
                    .get(sketch)
                    .is_some_and(|entry| entry.arena == "sketches")
                {
                    used.entry(sketch.to_owned())
                        .or_default()
                        .insert((*id).to_owned());
                }
            }
        }
        for id in unprojected {
            keep.insert(id, ());
        }
        // The place of each step in the timelines, for the parts whose steps state places.
        let mut ranks: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        if !picked.is_empty() {
            for (n, history) in histories.iter().enumerate() {
                for (at, step) in history.members.iter().enumerate() {
                    ranks.entry(step.as_str()).or_insert((n, at));
                }
            }
        }
        for (sketch, steps) in &used {
            let sketch = sketch.as_str();
            let why = |reason: &str| {
                format!(
                    "a sketch it uses belongs to another component and isn't taken over: {reason}"
                )
            };
            let Some(builders) = binders.get(sketch) else {
                continue;
            };
            // A sketch whose steps were made where the part's body is not drawn now has to move,
            // even when the walk above has already reached the step that builds it.
            let elsewhere = shown
                .get(sketch)
                .is_some_and(|by| by.is_none_or(|by| !poses::close(&by, &IDENTITY)));
            let own = |id: &str| rows.get(id).is_some_and(|entry| owned(entry.row));
            let in_place = builders
                .iter()
                .any(|id| keep.contains_key(id) && (!elsewhere || own(id)));
            let at_pick = picked.get(sketch);
            if in_place && at_pick.is_none() {
                continue;
            }
            let picked_at = |step: &str| at_pick.and_then(|at| at.get(step)).copied();
            let runs = |step: &str| rows.get(step).is_some_and(|entry| !idle(entry.row));
            // Where each step that runs needs the sketch, in order. A step that states no place
            // needs it at `other`.
            let wanted = |other: Option<Placement3x4>| {
                let mut wanted: Vec<(&str, Option<Placement3x4>)> = steps
                    .iter()
                    .filter(|step| runs(step))
                    .map(|step| (step.as_str(), picked_at(step).or(other)))
                    .collect();
                wanted.sort_by_key(|(step, _)| {
                    ranks.get(step).copied().unwrap_or((usize::MAX, usize::MAX))
                });
                wanted
            };
            // The part's own sketch stays where the part draws it.
            if in_place && builders.iter().any(|id| keep.contains_key(id) && own(id)) {
                if let Some((_, stopped)) =
                    picked_place::choose(&wanted(Some(IDENTITY)), Some(IDENTITY))
                {
                    apart.extend(stopped.into_iter().map(|(id, why)| (id.to_owned(), why)));
                }
                continue;
            }
            let mut owners = BTreeSet::new();
            for id in builders {
                if let Some(entry) = rows.get(*id) {
                    owners.insert(feature_owner(entry.row));
                }
            }
            let owners: Vec<Option<String>> = owners.into_iter().collect();
            let [there] = owners.as_slice() else {
                continue;
            };
            let there = there.as_deref();
            // The part's own component: one frame, wherever and however often it is placed.
            let same = matches!((frame_of, there), (HistoryOwner::Definition(here), Some(there)) if here == there);
            let resolved = rows.get(sketch).map(|entry| entry.row);
            let movable = resolved.is_some_and(|row| {
                row.pointer("/placement/kind").and_then(Value::as_str) == Some("resolved")
                    && row.pointer("/placement/frame").is_some()
            });
            const UNRESOLVED: &str = "the plane it lies on is not resolved";
            // Where the sketch goes for the steps that state no place for it.
            let other: Result<Placement3x4, &'static str> = 'other: {
                if in_place {
                    break 'other Ok(IDENTITY);
                }
                // Not asked for when every step that runs states a place.
                if at_pick.is_some()
                    && !steps
                        .iter()
                        .any(|step| runs(step) && picked_at(step).is_none())
                {
                    break 'other Err(picked_place::UNPLACED);
                }
                let proven = match shown.get(sketch) {
                    Some(None) => {
                        break 'other Err("the steps that use it were made with this part's component at different places");
                    }
                    Some(Some(by)) => Some(*by),
                    None => None,
                };
                let within = there.filter(|_| !same).and_then(inside);
                let there = if same || within.is_some() || proven.is_some() {
                    None
                } else {
                    match there.map_or(Some(IDENTITY), world) {
                        Some(there) => Some(there),
                        None => {
                            break 'other Err(
                                "the component it belongs to doesn't have one place in the design",
                            );
                        }
                    }
                };
                if !movable {
                    break 'other Err(UNRESOLVED);
                }
                let movement = match (here, there) {
                    _ if proven.is_some() => proven,
                    (_, None) => Some(within.map_or(IDENTITY, |within| inverse(&within))),
                    (Some(here), Some(there)) => Some(compose(&inverse(&here), &there)),
                    (None, Some(there)) => sketch_instance::choose(
                        slices,
                        bodies,
                        frame_of,
                        occurrences,
                        &there,
                        resolved,
                        keep.keys()
                            .filter_map(|id| rows.get(*id))
                            .filter(|entry| entry.arena == "features")
                            .map(|entry| entry.row)
                            .filter(|row| owned(row) || adopted(row)),
                    )?,
                };
                movement.ok_or("this part's component is placed more than once, and not exactly one of its places fits the sketch")
            };
            let movement = if at_pick.is_none() {
                other
            } else if !movable {
                Err(UNRESOLVED)
            } else {
                match picked_place::choose(&wanted(other.ok()), None) {
                    Some((at, stopped)) => {
                        apart.extend(stopped.into_iter().map(|(id, why)| (id.to_owned(), why)));
                        Ok(at)
                    }
                    None => other,
                }
            };
            let movement = match movement {
                Ok(movement) => movement,
                Err(reason) => {
                    taken.left_out.insert(sketch.to_owned(), why(reason));
                    continue;
                }
            };
            carried.insert(sketch.to_owned(), movement);
            for step in at_pick.into_iter().flat_map(BTreeMap::keys) {
                if !apart.contains_key(step) {
                    taken.drawn.insert(step.clone(), movement);
                }
            }
            // Dimensions that need nothing else of the sketch's component come along.
            if !same
                && model
                    .ir
                    .design
                    .sketch_constraints
                    .iter()
                    .any(|constraint| constraint.sketch.as_str() == sketch)
            {
                if foreign::dimensions_stand_alone(&model.ir, sketch)? {
                    taken.dimensioned.insert(sketch.to_owned());
                } else if let Ok(mut fixed) = slices.fixed_sketches.lock() {
                    let shown = model
                        .ir
                        .design
                        .features
                        .iter()
                        .find(|feature| lookup.sketch_of_step(feature.id.as_str()) == Some(sketch))
                        .and_then(|feature| feature.name.as_deref())
                        .unwrap_or("a sketch");
                    fixed.insert((definition.unwrap_or_default().to_owned(), shown.to_owned()));
                }
            }
            for id in builders {
                keep.insert(id, ());
                carried_features.insert((*id).to_owned());
            }
            // Only the design of a step that isn't projected names the sketch, so the walk
            // above has not reached it or what it holds.
            let mut reached: Vec<&str> = Vec::new();
            if let Some((id, _)) = rows.get_key_value(sketch) {
                if keep.insert(id.as_str(), ()).is_none() {
                    reached.push(id.as_str());
                }
            }
            while let Some(id) = reached.pop() {
                let Some(entry) = rows.get(id) else {
                    continue;
                };
                let value = slices.whole(entry.row);
                let mut refs: Vec<&str> = slices
                    .children
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect();
                strings(value.as_ref(), &mut refs);
                for reference in refs {
                    if let Some((id, entry)) = rows.get_key_value(reference) {
                        if !NOT_GEOMETRY.contains(&entry.arena)
                            && keep.insert(id.as_str(), ()).is_none()
                        {
                            reached.push(id.as_str());
                        }
                    }
                }
            }
        }
        // Where the datum of another component is for `step`: how it is known to move into the
        // part, or the two components to compare, each with its place. `None` for one of the part's
        // own, and for one without a stated owner: there is nothing to move it from.
        type Side = (Option<String>, Option<Placement3x4>);
        let sides = |datum: &str, step: &str| -> Option<Result<Placement3x4, [Side; 2]>> {
            let value = rows.get(datum)?.row;
            if owned(value) {
                return None;
            }
            let owner = feature_owner(value)?;
            let there = Some(owner.as_str());
            let here_id = match frame_of {
                HistoryOwner::Definition(id) => Some(id),
                HistoryOwner::Root => None,
                HistoryOwner::Unknown => return None,
            };
            let drawn = placed.get(step).filter(|_| {
                rows.get(step).is_some_and(|entry| {
                    !beside(entry.row) && feature_owner(entry.row).as_deref() == there
                })
            });
            Some(if here_id == there {
                Ok(IDENTITY)
            } else if let Some(by) = drawn {
                Ok(*by)
            } else {
                let (to, from) = match there.and_then(inside) {
                    Some(within) => (Some(within), Some(IDENTITY)),
                    None => (here, there.and_then(world)),
                };
                Err([(here_id.map(str::to_owned), to), (Some(owner), from)])
            })
        };
        let tree = std::cell::OnceCell::new();
        let tree = || tree.get_or_init(|| foreign::Tree::new(occurrences));
        let shown_name = |step: &str| {
            stated
                .get(step)
                .and_then(|feature| feature.name.as_deref())
                .unwrap_or("a step")
                .to_owned()
        };
        // The planes, axes and points of other components, moved the same way. Nothing of how
        // they were made comes along.
        for (datum, step) in &datums {
            let Some((id, _)) = rows.get_key_value(datum.as_str()) else {
                continue;
            };
            let by = match sides(datum, step) {
                None => continue,
                Some(Ok(by)) => Ok(by),
                Some(Err([to, from])) => {
                    let by = lookup.movement(
                        &histories,
                        tree(),
                        (step, datum),
                        (to.0.as_deref(), to.1),
                        (from.0.as_deref(), from.1),
                    );
                    // Nothing states that they were then where they are now.
                    if by.is_ok()
                        && lookup.met_since(
                            &histories,
                            tree(),
                            (step, datum),
                            [to.0.as_deref(), from.0.as_deref()],
                        )
                    {
                        if let Ok(mut unsure) = slices.unsure.lock() {
                            unsure.insert(format!(
                                "{name}: {} uses a plane, axis, or point of another component at the place it has now; the components can have moved since, so check where the step is",
                                shown_name(step)
                            ));
                        }
                    }
                    by
                }
            };
            // One already here, at the same place, is right as it is.
            if keep.contains_key(id.as_str()) && by == Ok(IDENTITY) {
                continue;
            }
            let moved = by.and_then(|by| {
                let feature = stated
                    .get(datum.as_str())
                    .ok_or("the design doesn't state it")?;
                let row = serde_json::to_value(feature).map_err(|err| err.to_string())?;
                crate::design_history::datum::moved(&row, &by)
            });
            match moved {
                Ok(row) => {
                    keep.insert(id.as_str(), ());
                    carried_features.insert(datum.clone());
                    taken.datums.insert(datum.clone(), row);
                }
                Err(why) => {
                    keep.remove(id.as_str());
                    taken.left_out.insert(
                        datum.clone(),
                        format!("a plane, axis, or point it uses belongs to another component and isn't taken over: {why}"),
                    );
                }
            }
        }
        // The planes of other components that a step states solved, so that it doesn't need the
        // plane itself.
        // Steps of other components that change only this part are looked at too: they can join it
        // later.
        let steps: BTreeSet<&str> = keep
            .keys()
            .copied()
            .filter(|id| {
                rows.get(*id).is_some_and(|entry| {
                    entry.arena == "features" && (owned(entry.row) || adopted(entry.row))
                })
            })
            .chain(
                state_index
                    .into_iter()
                    .flat_map(|index| &index.feature_bodies)
                    .filter(|(_, changed)| {
                        !changed.is_empty()
                            && changed.iter().all(|body| bodies.contains(&body.as_str()))
                    })
                    .map(|(id, _)| id.as_str()),
            )
            .collect();
        for id in steps {
            let Some(feature) = stated.get(id) else {
                continue;
            };
            let definition =
                serde_json::to_value(&feature.definition).map_err(|err| err.to_string())?;
            let uses = solved_plane::uses(&definition, &model.ir.design);
            // Faces of other components are placed only for a step in the part's own coordinates.
            // A step of another component is drawn there too when its faces show that its sketch
            // is, and its component made that sketch. Then only a place that the file states for
            // the face counts, because the rest is stated from the step's own component.
            let unmoved = || {
                let sketch = &state_index?.evidence.get(id)?.sketch;
                let step = feature_owner(rows.get(id)?.row)?;
                let mut sketches = model.ir.design.sketches.iter();
                let drawing = sketches.find(|row| row.id.as_str() == sketch)?;
                let drawer = feature_owner(rows.get(drawing.owner.as_str())?.row)?;
                (drawer == step && placed.get(id) == Some(&IDENTITY)).then_some(())
            };
            let limits = if rows.get(id).is_some_and(|entry| in_part(entry.row)) {
                foreign_face::limits(&definition)
            } else if unmoved().is_some() {
                foreign_face::stated_end(&definition)
            } else {
                Vec::new()
            };
            if uses.is_empty() && limits.is_empty() {
                continue;
            }
            let needs = lookup.needs(&model.ir, feature)?;
            // Where the faces of the step's own result show its sketch.
            let evident = proven_picks
                .get(id)
                .or_else(|| placed.get(id))
                .filter(|_| rows.get(id).is_some_and(|entry| !beside(entry.row)))
                .zip(state_index.and_then(|index| index.evidence.get(id)));
            // Where the part holds a sketch the step uses, by the component that builds it.
            let held = |sketch: &str| -> Option<(BTreeSet<Option<String>>, Placement3x4)> {
                if taken.left_out.contains_key(sketch) {
                    return None;
                }
                let builders = binders.get(sketch)?;
                let owners = builders
                    .iter()
                    .filter_map(|id| rows.get(*id))
                    .map(|entry| feature_owner(entry.row))
                    .collect();
                let by = carried.get(sketch).copied().or_else(|| {
                    builders
                        .iter()
                        .any(|id| keep.contains_key(id))
                        .then_some(IDENTITY)
                })?;
                Some((owners, by))
            };
            // The plane its profile is drawn on, in the part, when it is one sketch.
            let drawn = definition
                .pointer("/operation/value/profile/picks/value")
                .and_then(Value::as_array)
                .and_then(|picks| {
                    let mut named = BTreeSet::new();
                    for pick in picks {
                        let value = pick.pointer("/target/value")?;
                        named.insert(value.get("sketch").unwrap_or(value).as_str()?);
                    }
                    let sketch = named.pop_first().filter(|_| named.is_empty())?;
                    let (_, by) = held(sketch)?;
                    let row = model
                        .ir
                        .design
                        .sketches
                        .iter()
                        .find(|row| row.id.as_str() == sketch)?;
                    solved_plane::Plane::of_sketch(&serde_json::to_value(row).ok()?, &by)
                });
            let faces = state_index.and_then(|index| index.faces.get(id));
            let found = solved_plane::place_all(uses, |used| {
                let places = match sides(&used.datum, id)? {
                    Ok(by) => foreign::Places::sure(by),
                    Err([to, from]) => {
                        // A sketch of the same component that the step uses says where the part
                        // takes that component to be. Only faces show that it was there then.
                        let beside: Vec<(bool, bool, Placement3x4)> = needs
                            .sketches
                            .iter()
                            .filter_map(|sketch| {
                                let (owners, by) = held(sketch)?;
                                let proven = evident.is_some_and(|(at, evidence)| {
                                    evidence.sketch == *sketch && poses::close(at, &by)
                                });
                                (owners.len() == 1 && owners.contains(&from.0)).then_some((
                                    proven,
                                    carried.contains_key(sketch),
                                    by,
                                ))
                            })
                            .collect();
                        let step = (id, used.datum.as_str());
                        match beside
                            .iter()
                            .max_by_key(|(proven, carried, _)| (*proven, *carried))
                        {
                            Some((proven, carried, by)) => {
                                // A sketch the part holds without moving it is right only while the
                                // components have the same place.
                                let apart = !carried
                                    && !to
                                        .1
                                        .zip(from.1)
                                        .is_some_and(|(to, from)| poses::close(&to, &from));
                                let why = if *proven {
                                    None
                                } else if apart {
                                    Some(foreign::UNMOVED)
                                } else {
                                    lookup
                                        .met_since(
                                            &histories,
                                            tree(),
                                            step,
                                            [to.0.as_deref(), from.0.as_deref()],
                                        )
                                        .then_some(foreign::MOVED)
                                };
                                foreign::Places::with_sketch(*by, why)
                            }
                            None => lookup.places(
                                &histories,
                                tree(),
                                step,
                                (to.0.as_deref(), to.1),
                                (from.0.as_deref(), from.1),
                            ),
                        }
                    }
                };
                let plane = stated
                    .get(used.datum.as_str())
                    .and_then(|datum| serde_json::to_value(datum).ok())
                    .and_then(|datum| crate::design_history::datum::plane_of(&datum))
                    .and_then(|(origin, normal)| solved_plane::Plane::new(origin, normal));
                Some(solved_plane::place(used, plane, &places, drawn, faces))
            });
            for (used, verdict) in found {
                let unsure = match verdict {
                    solved_plane::Verdict::Stays => None,
                    solved_plane::Verdict::Moves(by) => {
                        let moves = taken.planes.entry(id.to_owned()).or_default();
                        moves.push((used, by));
                        None
                    }
                    solved_plane::Verdict::Follows(by, why) => {
                        let moves = taken.planes.entry(id.to_owned()).or_default();
                        moves.push((used, by));
                        Some(("at the place it has now", why))
                    }
                    solved_plane::Verdict::Unsure(why) => Some(("where the step states it", why)),
                    solved_plane::Verdict::Stops(why) => {
                        taken.unplaced.insert(
                            id.to_owned(),
                            format!("it uses a plane of another component, whose place in this part isn't known: {why}"),
                        );
                        None
                    }
                };
                if let Some((at, why)) = unsure {
                    taken.unsure.insert(
                        id.to_owned(),
                        format!(
                            "{name}: {} uses a plane of another component {at}, which isn't certain to be its place in this part: {why}; check where the step is",
                            shown_name(id)
                        ),
                    );
                }
            }
            let occurrence = |id: &str| {
                let at = *lookup.occurrences.get(id)?;
                serde_json::to_value(model.ir.model.occurrences.get(at)?).ok()
            };
            let verdicts =
                foreign_face::place(feature, &definition, &limits, &occurrence, drawn, faces);
            for (limit, verdict) in limits.into_iter().zip(verdicts) {
                match verdict {
                    foreign_face::Verdict::Stops(why) => {
                        taken.unplaced.insert(
                            id.to_owned(),
                            format!(
                                "it {}, which has no place in this part: {why}",
                                limit.name()
                            ),
                        );
                    }
                    foreign_face::Verdict::Moves(by, why) => {
                        if let Some(why) = why {
                            let note = format!(
                                "{name}: {} {}, and that isn't certain to be right: {why}; check where the step is",
                                shown_name(id),
                                limit.name()
                            );
                            taken
                                .unsure
                                .entry(id.to_owned())
                                .and_modify(|held| {
                                    held.push_str("; ");
                                    held.push_str(&note);
                                })
                                .or_insert(note);
                        }
                        let limits = taken.limits.entry(id.to_owned()).or_default();
                        limits.push((limit, by));
                    }
                }
            }
        }
        // The steps whose sketch isn't certain to be where it was when they took it. One that
        // stops says why itself.
        for id in keep.keys().filter(|id| !apart.contains_key(**id)) {
            let (Some(entry), Some(feature)) = (rows.get(*id), stated.get(id)) else {
                continue;
            };
            let row = entry.row;
            if !(owned(row) || adopted(row)) {
                continue;
            }
            let at = match picked_place::stated(feature) {
                Some(Ok(at)) => Some(at),
                None if picked_place::says_nothing(feature) => None,
                _ => continue,
            };
            let step_in = feature_owner(row);
            // Where the step's component is in the part: where it is now, or was by its faces.
            let by: Vec<Placement3x4> = if in_part(row) {
                vec![IDENTITY]
            } else {
                let now = step_in.as_deref().and_then(across);
                now.into_iter().chain(placed.get(id).copied()).collect()
            };
            let doubted = picked_place::doubted(feature) && !proven_picks.contains_key(id);
            for sketch in lookup.profile_sketches(feature)? {
                let builders = binders.get(sketch.as_str());
                let kept = builders.is_some_and(|ids| ids.iter().any(|id| keep.contains_key(id)));
                if !kept || taken.left_out.contains_key(&sketch) {
                    continue;
                }
                // It never moved in the part. But one placed more than once shows it at other places
                // too, and the step can have seen it there.
                if drawn_here(&sketch) && !in_part(row) && here_world.is_some() {
                    continue;
                }
                let held = carried.get(&sketch).copied().unwrap_or(IDENTITY);
                let unsure = match at {
                    Some(at) => {
                        doubted && !drawn_here(&sketch)
                            || !by.iter().any(|by| poses::close(&compose(by, &at), &held))
                    }
                    None => {
                        let drawn_in = builder(&sketch).and_then(feature_owner);
                        !drawn_here(&sketch)
                            && lookup.displaced(tree(), [step_in.as_deref(), drawn_in.as_deref()])
                    }
                };
                if unsure {
                    slices.leave_pick(id);
                }
            }
        }
        // A step that joins the part later is named when it does.
        if let Ok(mut unsure) = slices.unsure.lock() {
            let named = taken.unsure.iter();
            unsure.extend(
                named
                    .filter(|(id, _)| keep.contains_key(id.as_str()))
                    .map(|(_, note)| note.clone()),
            );
        }
    }
    // A step of the timeline this part's steps come from that changes its body but isn't among
    // them: without it, every later step would work on another shape. It stays as a refused
    // step, so that the history stops there and the report names it. So does a step whose sketch
    // the part holds at another place.
    let mut refused = apart.clone();
    if let Some(index) = state_index.filter(|_| definition.is_some() && !saved_edges_only) {
        let ours: BTreeSet<&str> = bodies.iter().copied().collect();
        let mut held: BTreeSet<(&str, &str)> = BTreeSet::new();
        for id in keep.keys() {
            let (Some(scope), Some(changed)) = (scopes.get(*id), index.feature_bodies.get(*id))
            else {
                continue;
            };
            for body in changed.iter().filter(|body| ours.contains(body.as_str())) {
                held.insert((*scope, body.as_str()));
            }
        }
        let features = wire.get("features").and_then(Value::as_array);
        for row in features.map_or(&[][..], Vec::as_slice) {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            let (Some(scope), Some(changed)) = (scopes.get(id), index.feature_bodies.get(id))
            else {
                continue;
            };
            let kind = row
                .pointer("/definition/value/kind")
                .and_then(Value::as_str);
            let owned_elsewhere = product_definition(row, &root_definitions, &followers)
                .is_some_and(|owner| owner != *scope && !bodiless.contains(owner));
            if keep.contains_key(id)
                || owned_elsewhere
                || matches!(
                    kind,
                    Some("insert_component" | "component_transfer" | "assembly_joint")
                )
                || idle(row)
                || !changed
                    .iter()
                    .any(|body| held.contains(&(*scope, body.as_str())))
            {
                continue;
            }
            let reason = if changed.iter().all(|body| ours.contains(body.as_str())) {
                "it changes this part's body, but its place in the part is not proven"
            } else {
                "it changes this part's body and a body outside the part; a step shared by several parts is not supported yet"
            };
            refused.insert(id.to_owned(), reason);
            carried_features.insert(id.to_owned());
        }
        for row in features.map_or(&[][..], Vec::as_slice) {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                if refused.contains_key(id) {
                    keep.insert(id, ());
                }
            }
        }
    }
    for id in &pastes.shared {
        let id = *id;
        refused.insert(id.to_owned(), pastes::SHARED);
        keep.insert(id, ());
    }
    if let Some(index) = state_index {
        let same_place = |body: &str| {
            body_owners.get(body).is_some_and(|owners| {
                let mut owners = owners.iter();
                matches!((owners.next(), owners.next()), (Some(owner), None)
                    if here_world
                        .zip(world(owner))
                        .is_some_and(|(here, there)| poses::close(&here, &there)))
            })
        };
        pastes.refuse_components(
            &model.ir.design,
            index,
            bodies,
            &keep,
            &body_owners,
            &same_place,
        )?;
        if !saved_edges_only && !bodies.is_empty() {
            pastes.follow_cuts(&model.ir.design, rows, index, bodies, &keep, &scopes)?;
        }
        for id in &pastes.leaving {
            let id = *id;
            refused.insert(id.to_owned(), pastes::LEAVES);
            carried_features.insert(id.to_owned());
            keep.insert(id, ());
        }
    }
    taken.pasted = pastes.stored;
    taken.paste_notes = pastes.notes;
    taken.refused = pastes.refused;
    // The steps this part takes over, and the sketches they use, become its own.
    for id in keep.keys() {
        let Some(entry) = rows.get(*id).filter(|entry| entry.arena == "features") else {
            continue;
        };
        let row = entry.row;
        if adopted(row) || followers.contains_key(*id) || (sketched(row).is_some() && beside(row)) {
            carried_features.insert((*id).to_owned());
        }
    }
    // Bindings point to topology, rather than topology pointing to its bindings.
    // Keep that reverse edge and the appearance asset in each definition's slice.
    let bindings: Vec<_> = keep
        .keys()
        .filter_map(|id| slices.bindings.get(id))
        .flatten()
        .copied()
        .collect();
    for binding in bindings {
        for id in [binding.get("id"), binding.get("appearance")]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            keep.insert(id, ());
        }
    }
    // A sketch the whole design's projection refuses has no model row, so nothing above reaches
    // it. Its record still goes with the feature that builds it: the part then stops at the
    // sketch for the sketch's own reason, not as if the design never stated it.
    if history {
        for id in unprojected_sketches(&model.ir.design, rows, &keep)? {
            keep.insert(id, ());
        }
    }
    let ir = typed_part(
        model,
        slices,
        &keep,
        &carried,
        &carried_features,
        &refused,
        &taken,
        definition,
    )?;
    // Beside the part's slice, the same one with the steps other components hold that change
    // only its bodies. The slice itself stays as it is.
    let mut configuration_geometry = BTreeMap::new();
    if let (Some(definition), HistoryOwner::Definition(frame), Some(states)) =
        (definition, frame_of, state_index)
    {
        if !saved_edges_only && !bodies.is_empty() {
            let stated: BTreeMap<&str, &cadmpeg_ir::design::feature::Feature> = model
                .ir
                .design
                .features
                .iter()
                .map(|feature| (feature.id.as_str(), feature))
                .collect();
            let lookup = slices.lookup(&model.ir)?;
            let tree = std::cell::OnceCell::new();
            let displaced = |components: [Option<&str>; 2]| {
                let tree = tree.get_or_init(|| foreign::Tree::new(occurrences));
                lookup.displaced(tree, components)
            };
            let part = visiting::Part {
                bodies,
                definition,
                frame,
                here: here_world,
                occurrences,
                body_owners: &body_owners,
                binders: &binders,
                histories: &histories,
                states,
                feature_owner: &feature_owner,
                world: &world,
                stated: &stated,
                lookup,
                displaced: &displaced,
                drawn: &taken.drawn,
            };
            // A step refused in the part's own history may be one of these: it is looked at
            // again, and stays refused when it cannot be proven. One that needs its sketch at
            // another place is known already: looked at again, it would only end the search.
            let mut own_keep = keep.clone();
            let mut own_features = carried_features.clone();
            for id in refused.keys().filter(|id| !apart.contains_key(*id)) {
                own_keep.remove(id.as_str());
                own_features.remove(id);
            }
            // Nothing here may cost the part the history it has without these steps.
            if let Ok(Some(mut more)) =
                visiting::extend(slices, &part, &own_keep, &carried, &own_features)
            {
                let mut still_refused = BTreeMap::new();
                for (id, why) in &refused {
                    if apart.contains_key(id) {
                        still_refused.insert(id.clone(), *why);
                    } else if !more.keep.contains_key(id.as_str()) {
                        if let Some((&held, ())) = keep.get_key_value(id.as_str()) {
                            more.keep.insert(held, ());
                        }
                        more.carried_features.insert(id.clone());
                        still_refused.insert(id.clone(), *why);
                    }
                }
                let bindings: Vec<_> = more
                    .keep
                    .keys()
                    .filter_map(|id| slices.bindings.get(id))
                    .flatten()
                    .copied()
                    .collect();
                for binding in bindings {
                    for id in [binding.get("id"), binding.get("appearance")]
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        more.keep.insert(id, ());
                    }
                }
                let taken = Taken {
                    drawn: more.drawn,
                    ..taken.clone()
                };
                match typed_part(
                    model,
                    slices,
                    &more.keep,
                    &more.carried,
                    &more.carried_features,
                    &still_refused,
                    &taken,
                    Some(definition),
                ) {
                    Ok(with) => {
                        if let Ok(mut unsure) = slices.unsure.lock() {
                            let joined = taken.unsure.iter().filter(|(id, _)| {
                                more.keep.contains_key(id.as_str())
                                    && !still_refused.contains_key(*id)
                            });
                            unsure.extend(joined.map(|(_, note)| note.clone()));
                        }
                        configuration_geometry.insert(
                            crate::WITH_VISITING_STEPS.to_owned(),
                            std::sync::Arc::new(with),
                        );
                    }
                    Err(_) => slices.decline(
                        definition,
                        "",
                        "the part's history with them could not be written",
                    ),
                }
            }
        }
    }
    let mut ir = crate::ModelIr::from(ir);
    ir.doubt(model.ir.doubts().clone());
    Ok(Model {
        ir,
        fidelity: None,
        name,
        source_file: model.source_file.clone(),
        assembly: None,
        source_step: None,
        configuration_geometry,
        preview: None,
        linked_copies: if history {
            model.linked_copies.clone()
        } else {
            Default::default()
        },
        merge_bodies: false,
        openscad: None,
    })
}

/// The design's sketches without a model row in `rows` that a feature in `keep` builds: one it
/// owns, or the one its operation names.
fn unprojected_sketches<'a>(
    design: &'a cadmpeg_ir::document::Design,
    rows: &BTreeMap<String, slicing::Entry<'_>>,
    keep: &BTreeMap<&str, ()>,
) -> Result<Vec<&'a str>, String> {
    let missing: Vec<_> = design
        .sketches
        .iter()
        .filter(|sketch| !rows.contains_key(sketch.id.as_str()))
        .collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let mut built = BTreeSet::new();
    for feature in &design.features {
        if !keep.contains_key(feature.id.as_str()) {
            continue;
        }
        let row = serde_json::to_value(feature).map_err(|err| err.to_string())?;
        if let Some(sketch) = crate::design_history::sketch_of(&row) {
            built.insert(sketch.to_owned());
        }
    }
    Ok(missing
        .into_iter()
        .filter(|sketch| {
            keep.contains_key(sketch.owner.as_str()) || built.contains(sketch.id.as_str())
        })
        .map(|sketch| sketch.id.as_str())
        .collect())
}

/// What a part takes over from other components beside the planes of their sketches.
#[derive(Clone, Default)]
struct Taken {
    /// The datum features, by id, as the part states them.
    datums: BTreeMap<String, Value>,
    /// The sketches that keep their constraints and dimensions.
    dimensioned: BTreeSet<String>,
    /// Why a datum or sketch a step needs is not in the part, by id.
    left_out: BTreeMap<String, String>,
    /// How the sketches of each step that a stated frame places moved into the part. The axis of
    /// a revolve moves with them.
    drawn: BTreeMap<String, Placement3x4>,
    /// The solved planes of other components that move into the part, by the step that uses them.
    planes: BTreeMap<String, Vec<(solved_plane::Use, Placement3x4)>>,
    /// The faces of other components that a step starts or ends at, moved into the part.
    limits: BTreeMap<String, Vec<(foreign_face::Limit, Placement3x4)>>,
    /// Why a step stops that uses a solved plane of another component, by id.
    unplaced: BTreeMap<String, String>,
    /// What the report says of a step whose solved plane has no certain place, by id.
    unsure: BTreeMap<String, String>,
    /// The bodies of each paste from another component, which the part keeps as stored bodies.
    pasted: BTreeMap<String, Vec<String>>,
    /// What the whole design knows of the part's pastes and its own states can't show.
    paste_notes: BTreeMap<String, String>,
    /// The pastes the part refuses for what the states of the whole design show of them.
    refused: BTreeMap<String, &'static str>,
}

/// The component's document: `keep`'s rows of `model`, in their order, with the history edits a
/// slice makes, and the document's other fields whole. Native records are left out.
#[allow(clippy::too_many_arguments)]
fn typed_part(
    model: &Model,
    slices: &slicing::Index<'_>,
    keep: &BTreeMap<&str, ()>,
    carried: &BTreeMap<String, Placement3x4>,
    carried_features: &BTreeSet<String>,
    refused: &BTreeMap<String, &'static str>,
    taken: &Taken,
    definition: Option<&str>,
) -> Result<cadmpeg_ir::CadIr, String> {
    let kept = |id: &str| keep.contains_key(id);
    let source = &model.ir;
    let mut ir = cadmpeg_ir::CadIr::empty();
    // A component slice is a fragment: its document root can lie outside it.
    ir.fragment = true;
    ir.source.clone_from(&source.source);
    ir.tolerances = source.tolerances;
    // The design records of the rows kept: every other record of the design stays with the
    // design it came from, rather than being copied into each of its components.
    ir.design = crate::ir_retain::design(&source.design, &kept);
    solved_plane::settle(&mut ir.design, &taken.planes)?;
    if let Some(own) = definition {
        foreign_face::settle(&mut ir.design, &taken.limits, own)?;
    }
    history_slice::refuse(&mut ir.design, refused)?;
    history_slice::refuse(&mut ir.design, &taken.unplaced)?;
    history_slice::refuse(&mut ir.design, &taken.refused)?;
    history_slice::keep_as_stored(&mut ir.design, &taken.pasted, refused)?;
    history_slice::note_pastes(&mut ir.design, &taken.paste_notes)?;
    for feature in &mut ir.design.features {
        let drawn = taken.drawn.get(feature.id.as_str());
        picked_place::settle(feature, drawn)?;
        picked_place::settle_planes(feature, &kept)?;
        section_place::settle(feature, &|sketch| {
            let there = kept(sketch) && !taken.left_out.contains_key(sketch);
            there.then(|| carried.get(sketch).copied().unwrap_or(IDENTITY))
        })?;
        if let Some(row) = taken.datums.get(feature.id.as_str()) {
            *feature = serde_json::from_value(row.clone()).map_err(|err| err.to_string())?;
        }
    }
    for constraint in &source.design.sketch_constraints {
        if taken.dimensioned.contains(constraint.sketch.as_str()) && !kept(constraint.id.as_str()) {
            ir.design.sketch_constraints.push(constraint.clone());
        }
    }
    crate::design_history::left_out::record(&mut ir, &taken.left_out);
    let sketch_ids: BTreeSet<&str> = ir
        .design
        .sketches
        .iter()
        .map(|sketch| sketch.id.as_str())
        .collect();
    ir.design.sketch_entities = source
        .design
        .sketch_entities
        .iter()
        .filter(|entity| sketch_ids.contains(entity.sketch.as_str()))
        .cloned()
        .collect();
    // After the sketch entities: a sketch text can take its height from a parameter.
    history_slice::parameters(&mut ir.design, &source.design)?;
    ir.geometry = crate::ir_retain::geometry(&source.geometry, &kept);
    crate::ir_retain::drop_unowned_shells(&mut ir.geometry);
    ir.model = crate::ir_retain::model(&source.model, &kept)?;
    history_slice::retain(
        &mut ir,
        source,
        slices,
        carried,
        carried_features,
        definition,
    )?;
    if let Some(own) = definition {
        let adjusts = |feature: &cadmpeg_ir::design::feature::Feature| {
            own_patterns::adjusts(&feature.definition.operation)
        };
        if ir.design.features.iter().any(adjusts) {
            own_patterns::record(&mut ir, source, slices.states(source)?, own);
        }
    }
    ir.set_scope(source.scope());
    Ok(ir)
}

/// Whether `feature` works only on faces, edges or bodies the model holds already, and so states
/// nothing in the coordinates of its component.
fn draws_nothing(
    ir: &cadmpeg_ir::CadIr,
    lookup: &foreign::Lookup,
    feature: &cadmpeg_ir::design::feature::Feature,
) -> Result<bool, String> {
    use cadmpeg_ir::design::feature::FeatureOperation as Operation;
    if !matches!(
        feature.definition.operation,
        Operation::Stored { .. }
            | Operation::Fillet(_)
            | Operation::Chamfer(_)
            | Operation::Shell(_)
            | Operation::Offset(_)
            | Operation::DeleteFaces(_)
    ) {
        return Ok(false);
    }
    let needs = lookup.needs(ir, feature)?;
    Ok(needs.sketches.is_empty() && needs.datums.is_empty())
}

/// The steps that follow a base feature into the component that holds its body, with that
/// component. A base feature listed by another component's timeline goes with its body, so a
/// step of that timeline that states no component and works only on this body goes there too.
/// A step in between that draws something, or that changes another body as well, ends this: the
/// body was then no longer worked on by such steps alone.
fn base_followers<'a>(
    ir: &'a cadmpeg_ir::CadIr,
    slices: &'a slicing::Index<'_>,
    histories: &[crate::design_history::ScopeHistory],
    changed: &BTreeMap<String, BTreeSet<String>>,
    owners: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    roots: &BTreeSet<&str>,
) -> Result<BTreeMap<&'a str, &'a str>, String> {
    use cadmpeg_ir::design::feature::FeatureOperation;
    let stated: BTreeMap<&str, &cadmpeg_ir::design::feature::Feature> = ir
        .design
        .features
        .iter()
        .map(|feature| (feature.id.as_str(), feature))
        .collect();
    let mut found = BTreeMap::new();
    for history in histories {
        // Each body with the component its base feature took it to, or none once ended.
        let mut taken: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for id in &history.members {
            let Some(feature) = stated.get(id.as_str()).copied() else {
                continue;
            };
            let base: Vec<&str> = match &feature.definition.operation {
                FeatureOperation::Stored { bodies, .. } => {
                    bodies.iter().flatten().map(|body| body.as_str()).collect()
                }
                _ => Vec::new(),
            };
            let is_base = !base.is_empty();
            let bodies: Vec<&str> = if is_base {
                base
            } else {
                changed
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect()
            };
            let mut holders = bodies.iter().map(|body| {
                let held = owners.get::<str>(body)?;
                held.first().copied().filter(|_| held.len() == 1)
            });
            let holder = holders
                .next()
                .flatten()
                .filter(|first| holders.all(|other| other == Some(*first)))
                .filter(|holder| *holder != history.definition && !roots.contains(holder))
                .filter(|_| feature.component.is_none());
            let to = match holder {
                Some(holder) if is_base => slices
                    .rows
                    .get(id)
                    .and_then(|entry| entry.row.get("product_definition")?.as_str())
                    .filter(|owner| *owner == holder)
                    .filter(|_| bodies.iter().all(|body| !taken.contains_key(body)))
                    .map(|_| holder),
                Some(holder)
                    if bodies
                        .iter()
                        .all(|body| taken.get(body) == Some(&Some(holder)))
                        && draws_nothing(ir, slices.lookup(ir)?, feature)? =>
                {
                    found.insert(feature.id.as_str(), holder);
                    Some(holder)
                }
                _ => None,
            };
            for body in bodies {
                taken.insert(body, to);
            }
        }
    }
    Ok(found)
}

/// The sketch a feature builds, when it builds one.
fn sketched(row: &Value) -> Option<&str> {
    row.pointer("/definition/value/value/sketch/sketch")
        .and_then(Value::as_str)
}

/// Every string inside `value`.
pub(crate) fn strings<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::String(s) => out.push(s),
        Value::Array(values) => values.iter().for_each(|v| strings(v, out)),
        Value::Object(fields) => fields.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// What the stored states say of a step that no part holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnclaimedStep {
    /// Whether the finished design can lack something without the step. `false` only when every
    /// body it changed is proven to be gone and no other step uses one.
    pub needed: bool,
    /// Why no part holds it, for a person.
    pub reason: String,
}

/// Why no part holds each of `steps`: what their stored states show of the bodies they change.
pub fn unclaimed_steps(ir: &crate::ModelIr, steps: &[String]) -> BTreeMap<String, UnclaimedStep> {
    let index = ir.step_bodies().or_else(|| {
        let index = stored_states::Index::doubting(ir, ir.doubts()).ok()?;
        Some(std::sync::Arc::new(index.step_bodies()))
    });
    let mut owners: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for part in &ir.model.product_definitions {
        for body in &part.bodies {
            owners
                .entry(body.as_str())
                .or_default()
                .insert(part.id.as_str());
        }
    }
    // The components that hold no body, neither themselves nor in the coordinates they are
    // stored in, and the steps the source gives to one of them.
    let definitions: BTreeMap<&str, bool> = ir
        .model
        .product_definitions
        .iter()
        .map(|part| (part.id.as_str(), part.bodies.is_empty()))
        .collect();
    let empty = |component: &str| {
        definitions.get(component) == Some(&true)
            && definitions.get(format!("{component}/stored-frame").as_str()) != Some(&false)
    };
    let of_empty: BTreeSet<&str> = ir
        .design
        .features
        .iter()
        .filter(|feature| {
            feature
                .component
                .as_ref()
                .is_some_and(|component| empty(component.as_str()))
        })
        .map(|feature| feature.id.as_str())
        .collect();
    let finals: BTreeSet<&str> = ir.geometry.bodies.iter().map(|b| b.id.as_str()).collect();
    let meshes = consumed::idle_meshes(ir);
    let names: BTreeMap<&str, &str> = ir
        .design
        .features
        .iter()
        .filter_map(|feature| Some((feature.id.as_str(), feature.name.as_deref()?)))
        .collect();
    let (spare, needed) = index.as_ref().map_or_else(Default::default, |index| {
        let gone = |step: &&String| {
            index.settled.contains(*step)
                && index.feature_bodies.get(*step).is_some_and(|bodies| {
                    !bodies.is_empty()
                        && bodies
                            .iter()
                            .all(|body| index.consumed.users.contains_key(body))
                })
        };
        index.consumed.spare(
            steps.iter().filter(gone).cloned().collect(),
            &index.feature_bodies,
        )
    });
    steps
        .iter()
        .map(|step| {
            if spare.contains(step) {
                let reason = "its body was removed later, and no other step needs it".to_owned();
                return (
                    step.clone(),
                    UnclaimedStep {
                        needed: false,
                        reason,
                    },
                );
            }
            let changed = index
                .as_ref()
                .and_then(|index| index.feature_bodies.get(step))
                .filter(|bodies| !bodies.is_empty());
            if changed.is_none() && meshes.contains(step) {
                let reason = "it makes a mesh and changes no solid".to_owned();
                return (
                    step.clone(),
                    UnclaimedStep {
                        needed: false,
                        reason,
                    },
                );
            }
            let reason = match (needed.get(step), changed) {
                (Some((user, stated)), _) => {
                    let user = names
                        .get(user.as_str())
                        .map_or_else(|| "another step".to_owned(), |name| format!("\"{name}\""));
                    if *stated {
                        format!("its body was removed later, but {user} uses it, and the two steps can't go into one part")
                    } else {
                        format!("its body was removed later, but {user} may use it: the file doesn't show which bodies that step uses")
                    }
                }
                (None, None) if of_empty.contains(step.as_str()) => {
                    "its component holds no body in the finished design and no stored state shows which body it changes, so it is in no part".to_owned()
                }
                (None, None) => {
                    "no stored state shows which body it changes, so it is in no part".to_owned()
                }
                (None, Some(bodies)) => {
                    let parts: BTreeSet<&str> = bodies
                        .iter()
                        .filter_map(|body| owners.get(body.as_str()))
                        .flatten()
                        .copied()
                        .collect();
                    let unknown = bodies.iter().any(|body| !owners.contains_key(body.as_str()));
                    let kept = bodies.iter().any(|body| finals.contains(body.as_str()));
                    match (parts.len(), unknown) {
                        (0, _) if kept => {
                            "the body it changes is in the finished design, but no part owns it"
                        }
                        (0, _) => {
                            "the body it changes is in no part of the finished design, and the stored states don't show what became of it"
                        }
                        (1, false) => {
                            "the part whose body it changes does not hold this step: they belong to different components or places"
                        }
                        (1, true) => {
                            "it changes a body of one part and a body that is in no part of the finished design"
                        }
                        _ => "it changes bodies of several parts",
                    }
                    .to_owned()
                }
            };
            (
                step.clone(),
                UnclaimedStep {
                    needed: true,
                    reason,
                },
            )
        })
        .collect()
}

/// The component whose coordinates `definition`'s bodies are in: itself, but for the part cadmpeg
/// makes of a Fusion component's bodies whose owner it could not settle. Those bodies, and the
/// features that build them, stay in that component's coordinates; the part's own placement, at
/// the origin, is an assumption.
fn stored_frame_component<'a>(
    wire: &serde_json::Map<String, Value>,
    definition: &'a str,
) -> &'a str {
    definition
        .strip_suffix("/stored-frame")
        .filter(|component| component.starts_with("f3d:"))
        .filter(|component| {
            wire.get("product_definitions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|row| row.get("id").and_then(Value::as_str) == Some(component))
        })
        .unwrap_or(definition)
}

/// Where the one instance of component `definition` sits in the world, when the design has
/// exactly one: one local occurrence places it, and one places each component around it.
/// `None` for a component placed more than once (or not at all), whose instances differ, or
/// for a placement that is not rigid. The design's root (`None`) is the world itself.
fn single_world(occurrences: &[Value], definition: Option<&str>) -> Option<Placement3x4> {
    let Some(definition) = definition else {
        return Some(IDENTITY);
    };
    let local = || occurrences.iter().filter(|row| scope(row) == Some("local"));
    let placed = |definition: &str| {
        local()
            .filter(|row| definition_key(row) == Some(definition))
            .count()
    };
    let mut row = {
        let mut rows = local().filter(|row| definition_key(row) == Some(definition));
        let row = rows.next()?;
        rows.next().is_none().then_some(row)?
    };
    let mut world = transform(row).ok()?;
    for _ in 0..MAX_DEPTH {
        let Some(parent) = row.pointer("/parent/occurrence").and_then(Value::as_str) else {
            return Some(world);
        };
        // The design's own root occurrence, when the file stores one, places nothing else.
        let Some(above) = occurrences
            .iter()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(parent))
        else {
            return Some(world);
        };
        if let Some(key) = definition_key(above) {
            if placed(key) != 1 {
                return None;
            }
        }
        world = compose(&transform(above).ok()?, &world);
        row = above;
    }
    None
}

/// Where component `definition` sits in the component `holder` around it, when every place of
/// `definition` is inside a `holder` and all of them agree. `None` otherwise, and for a placement
/// that is not rigid.
fn pose_inside(occurrences: &[Value], definition: &str, holder: &str) -> Option<Placement3x4> {
    let mut found: Option<Placement3x4> = None;
    for placed in occurrences
        .iter()
        .filter(|row| scope(row) == Some("local") && definition_key(row) == Some(definition))
    {
        let mut row = placed;
        let mut pose = transform(row).ok()?;
        let mut depth = 0;
        loop {
            let parent = row.pointer("/parent/occurrence").and_then(Value::as_str)?;
            row = occurrences
                .iter()
                .find(|row| row.get("id").and_then(Value::as_str) == Some(parent))?;
            if definition_key(row) == Some(holder) {
                break;
            }
            pose = compose(&transform(row).ok()?, &pose);
            depth += 1;
            if depth > MAX_DEPTH {
                return None;
            }
        }
        match &found {
            Some(known) if !poses::close(known, &pose) => return None,
            Some(_) => {}
            None => found = Some(pose),
        }
    }
    found
}

/// The file name in a stored path, whichever separators the saving machine used.
fn file_name(stored: &str) -> &str {
    stored.rsplit(['/', '\\']).next().unwrap_or(stored)
}

/// An occurrence's rigid placement, or why it is not one.
fn transform(occurrence: &Value) -> Result<[[f64; 4]; 3], String> {
    let malformed = || "its placement is malformed".to_owned();
    let rows = occurrence
        .get("transform")
        .and_then(Value::as_array)
        .ok_or_else(malformed)?;
    let mut out = [[0.0; 4]; 3];
    for (row, values) in out.iter_mut().zip(rows) {
        let values = values.as_array().ok_or_else(malformed)?;
        for (cell, value) in row.iter_mut().zip(values) {
            *cell = value
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(malformed)?;
        }
    }
    if rows.len() != 3
        || rows
            .iter()
            .any(|row| row.as_array().map(Vec::len) != Some(4))
    {
        return Err(malformed());
    }
    let scaled = occurrence
        .get("scale")
        .and_then(Value::as_array)
        .is_some_and(|scale| {
            scale
                .iter()
                .any(|s| s.as_f64().is_none_or(|s| (s - 1.0).abs() > RIGID))
        });
    if scaled {
        return Err("scaled placements are not carried".to_owned());
    }
    Ok(out)
}

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cached_part(reads: &mut SolidWorksReads, decodes: &std::cell::Cell<usize>) -> Rc<Model> {
        read_cached(
            Format::SolidWorksPart,
            Path::new("synthetic-cache-part.sldprt"),
            &mut Report::default(),
            &|_, _, _| {
                decodes.set(decodes.get() + 1);
                Ok(Model {
                    ir: cadmpeg_ir::CadIr::empty().into(),
                    fidelity: None,
                    name: "Synthetic part".to_owned(),
                    source_file: None,
                    assembly: None,
                    source_step: None,
                    merge_bodies: false,
                    openscad: None,
                    configuration_geometry: BTreeMap::new(),
                    preview: None,
                    linked_copies: Default::default(),
                })
            },
            &Finder::new(&PartSearch::default()),
            &mut Vec::new(),
            reads,
            None,
        )
        .unwrap()
    }

    #[test]
    fn cached_reads_share_the_decoded_model() {
        let mut reads = SolidWorksReads::new();
        let decodes = std::cell::Cell::new(0);
        let first = cached_part(&mut reads, &decodes);
        let second = cached_part(&mut reads, &decodes);
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(decodes.get(), 1);
    }

    #[test]
    fn mutating_a_shared_read_leaves_the_cached_model_unchanged() {
        let mut reads = SolidWorksReads::new();
        let decodes = std::cell::Cell::new(0);
        let original = cached_part(&mut reads, &decodes);
        let mut changed = cached_part(&mut reads, &decodes);
        Rc::make_mut(&mut changed).name = "Selected configuration".to_owned();
        let next = cached_part(&mut reads, &decodes);
        assert!(Rc::ptr_eq(&original, &next));
        assert!(!Rc::ptr_eq(&changed, &next));
        assert_eq!(next.name, "Synthetic part");
        assert_eq!(decodes.get(), 1);
    }

    #[test]
    fn a_part_studio_with_unplaced_parts_keeps_one_history() {
        let studio = |feature: &str, occurrences: Value| {
            json!({"model": {
                "features": [{"id": feature}],
                "occurrences": occurrences,
                "product_definitions": [
                    {"id": "first", "bodies": ["a"]},
                    {"id": "second", "bodies": ["b"]}
                ]
            }})
        };
        assert!(studio_of_loose_parts(&studio(
            "onshape:model:feature#split",
            json!([])
        )));
        // Placed parts are an assembly, and other sources keep their parts' own histories.
        assert!(!studio_of_loose_parts(&studio(
            "onshape:model:feature#split",
            json!([{"id": "placed"}])
        )));
        assert!(!studio_of_loose_parts(&studio(
            "f3d:public@model:feature#split",
            json!([])
        )));
    }

    #[test]
    fn native_occurrence_order_survives_uuid_order_and_preserves_names() {
        let mut document = json!({"model":{"product_definitions":[{"id":"part","occurrences":[]}],"occurrences":[
            {"id":"uuid-a","native_ref":"f3d:member@native#two","parent":{"kind":"root"},"prototype":{"kind":"local","definition":"part"}},
            {"id":"uuid-z","native_ref":"f3d:member@native#one","parent":{"kind":"root"},"prototype":{"kind":"local","definition":"part"}},
            {"id":"named","name":"Stored label","parent":{"kind":"root"}}
        ]},"native":{"f3d":{"design_component_occurrences":[
            {"id":"f3d:member@native#one","record_index":100},
            {"id":"f3d:member@native#two","record_index":200}
        ]}}});
        source_occurrence_order(&mut document);
        assert_eq!(document["model"]["occurrences"][0]["id"], "uuid-z");
        assert_eq!(document["model"]["occurrences"][1]["id"], "uuid-a");
        assert_eq!(document["model"]["occurrences"][2]["name"], "Stored label");
        assert_eq!(document["model"]["occurrences"][1]["ordinal"], 1);
    }

    #[test]
    fn a_native_nested_key_retains_its_known_insertion_frame() {
        let paths = BTreeMap::from([(
            "insert",
            Located {
                path: vec![0],
                own: vec![0],
                shared: None,
            },
        )]);
        let pose = at([10.0, 0.0, 0.0], 0.0);
        let worlds = BTreeMap::from([("insert", pose)]);
        let operand = json!({"container":{"kind":"occurrence","occurrence":"insert","occurrence_path":["native-only-key"]}});
        let result = side_path(&operand, &paths, &worlds, &BTreeMap::new()).unwrap();
        assert_eq!(result.0.own, vec![0]);
        assert!(same(&result.1, &pose));
        assert!(same(&result.2, &pose));
    }

    #[test]
    fn nested_native_frames_are_rebased_without_rewriting_operands() {
        let paths = BTreeMap::from([
            (
                "insert",
                Located {
                    path: vec![0],
                    own: vec![0],
                    shared: None,
                },
            ),
            (
                "leaf",
                Located {
                    path: vec![0, 0],
                    own: vec![0, 0],
                    shared: None,
                },
            ),
            (
                "leaf#native-key",
                Located {
                    path: vec![0, 0],
                    own: vec![0, 0],
                    shared: None,
                },
            ),
        ]);
        let worlds = BTreeMap::from([
            ("insert", at([100.0, 0.0, 0.0], 0.0)),
            ("leaf", at([110.0, 0.0, 0.0], 0.0)),
            ("leaf#native-key", at([110.0, 0.0, 0.0], 0.0)),
        ]);
        let rows = vec![json!({"operands":{"kind":"pair","value":{"connectors":[{
            "operand":{"container":{"kind":"occurrence","occurrence":"insert","occurrence_path":["native-key"]}},
            "frame":at([3.0,0.0,0.0],0.0)
        }]}}})];
        let aliases = vec![("leaf#native-key".to_owned(), "leaf".to_owned())];
        let converted = joint_container_frames(
            &rows,
            &aliases,
            &paths,
            &worlds,
            &BTreeMap::new(),
            &Stated::default(),
        );
        assert_eq!(
            converted[0]["operands"]["value"]["connectors"][0]["frame"],
            json!(at([13.0, 0.0, 0.0], 0.0))
        );
        assert_eq!(
            converted[0]["operands"]["value"]["connectors"][0]["operand"],
            rows[0]["operands"]["value"]["connectors"][0]["operand"]
        );
        let legacy = joint_container_frames(
            &rows,
            &[],
            &paths,
            &worlds,
            &BTreeMap::new(),
            &Stated::default(),
        );
        assert_eq!(legacy, rows);
    }

    #[test]
    fn nested_design_frames_use_full_occurrence_ids_and_compose_rotation_first() {
        let paths = BTreeMap::from([
            (
                "assembly#parent",
                Located {
                    path: vec![0],
                    own: vec![0],
                    shared: None,
                },
            ),
            (
                "assembly#child",
                Located {
                    path: vec![0, 0],
                    own: vec![0, 0],
                    shared: None,
                },
            ),
        ]);
        let parent = at([100.0, 20.0, 0.0], std::f64::consts::FRAC_PI_2);
        let local = at([10.0, 0.0, 0.0], 0.0);
        let child = compose(&parent, &local);
        let worlds = BTreeMap::from([("assembly#parent", parent), ("assembly#child", child)]);
        let rows = vec![json!({"operands":{"kind":"pair","value":{"connectors":[{
            "operand":{"container":{"kind":"occurrence","occurrence":"assembly#parent","occurrence_path":["assembly#child"]}},
            "frame":at([3.0,0.0,0.0],0.0)
        }]}}})];
        let converted = joint_container_frames(
            &rows,
            &[],
            &paths,
            &worlds,
            &BTreeMap::new(),
            &Stated::default(),
        );
        let connector = &converted[0]["operands"]["value"]["connectors"][0];
        let (located, container, leaf) =
            side_path(&connector["operand"], &paths, &worlds, &BTreeMap::new()).unwrap();
        assert_eq!(located.own, vec![0, 0]);
        assert!(same(&leaf, &child));
        assert!(same(
            &compose(&container, &matrix(&connector["frame"]).unwrap()),
            &compose(&child, &at([3.0, 0.0, 0.0], 0.0))
        ));
    }

    #[test]
    fn a_nested_joint_to_a_part_that_is_not_placed_is_not_put_on_its_holder() {
        let paths = BTreeMap::from([(
            "assembly#parent",
            Located {
                path: vec![0],
                own: vec![0],
                shared: None,
            },
        )]);
        let worlds = BTreeMap::from([("assembly#parent", IDENTITY)]);
        let rows = vec![json!({"operands":{"kind":"pair","value":{"connectors":[{
            "operand":{"container":{"kind":"occurrence","occurrence":"assembly#parent","occurrence_path":["assembly#child"]}},
            "frame":IDENTITY
        }]}}})];
        let framed = joint_container_frames(
            &rows,
            &[],
            &paths,
            &worlds,
            &BTreeMap::new(),
            &Stated::default(),
        );
        assert_eq!(
            super::joint(&framed[0], &paths, &worlds, &BTreeMap::new()).unwrap_err(),
            "it joins a component the design does not place"
        );
    }

    #[test]
    fn a_nested_joint_names_the_part_of_its_own_copy_even_when_that_is_not_written() {
        // The holder is placed twice and holds a part at x = 10, which carries a made-up id in
        // the second copy. Written, the joint is on that part; if not (its file is missing), on
        // the second holder, where the part is.
        // A linked part goes by its native key as well.
        let again = "[\"assembly#child\",3]:child";
        let alias = format!("{again}#GUID");
        let row = |id: &str, parent: Option<&str>, x: f64| {
            json!({"id": id, "transform": at([x, 0.0, 0.0], 0.0),
                "parent": parent.map_or(json!({"kind": "root"}),
                    |id| json!({"kind": "occurrence", "occurrence": id}))})
        };
        let occurrences = [
            row("assembly#one", None, 100.0),
            row("assembly#child", Some("assembly#one"), 10.0),
            row("assembly#two", None, 200.0),
            row(again, Some("assembly#two"), 10.0),
        ];
        let occurrences: Vec<&Value> = occurrences.iter().collect();
        let stated = Stated::read(&occurrences, world_placements(&occurrences).unwrap());
        let located = |own: &[usize]| Located {
            path: own.to_vec(),
            own: own.to_vec(),
            shared: None,
        };
        let connector = |holder: &str, path: Value| {
            json!({"operand": {"container": {"kind": "occurrence", "occurrence": holder,
                "occurrence_path": path}}, "frame": at([3.0, 0.0, 0.0], 0.0)})
        };
        let rows = vec![json!({"operands": {"kind": "pair", "value": {
            "kind": {"kind": "revolute"}, "connectors": [
                connector("assembly#two", json!(["assembly#child"])),
                connector("assembly#one", json!([]))]}}})];
        for written in [true, false] {
            let mut paths = BTreeMap::from([
                ("assembly#one", located(&[0])),
                ("assembly#two", located(&[1])),
            ]);
            if written {
                paths.insert("assembly#child", located(&[0, 0]));
                paths.insert(again, located(&[1, 0]));
                paths.insert(alias.as_str(), located(&[1, 0]));
            }
            let worlds = world_placements(&occurrences).unwrap();
            let none = BTreeMap::new();
            let framed = joint_container_frames(&rows, &[], &paths, &worlds, &none, &stated);
            assert!(framed[0].get("frame_projection_error").is_none());
            let connector = &framed[0]["operands"]["value"]["connectors"][0];
            assert_eq!(connector["frame"], json!(at([13.0, 0.0, 0.0], 0.0)));
            let (side, ..) = side_path(&connector["operand"], &paths, &worlds, &none).unwrap();
            assert_eq!(side.own, if written { vec![1, 0] } else { vec![1] });
            // The joint then moves the whole holder, so the report names it.
            let (kept, notes) = super::joints(&[&framed[0]], &paths, &worlds, &none);
            assert_eq!(kept.len(), 1, "{notes:?}");
            assert_eq!(kept[0].a, if written { vec![1, 0] } else { vec![1] });
            let notes: Vec<_> = notes.iter().map(|note| note.text.as_str()).collect();
            let expected = format!("joint 1: {HOLDS_AROUND}");
            assert_eq!(
                notes,
                if written {
                    vec![]
                } else {
                    vec![expected.as_str()]
                }
            );
        }
    }

    #[test]
    fn an_unwritten_part_is_found_through_every_step_of_its_path() {
        // The holder has a component twice, each with the same unwritten part in it.
        let again = "[\"a#leaf\",4]:leaf";
        let row = |id: &str, parent: &str, x: f64| {
            json!({"id": id, "transform": at([x, 0.0, 0.0], 0.0),
                "parent": {"kind": "occurrence", "occurrence": parent}})
        };
        let rows = [
            json!({"id": "a#top", "transform": IDENTITY, "parent": {"kind": "root"}}),
            row("a#one", "a#top", 10.0),
            row("a#leaf", "a#one", 1.0),
            row("a#two", "a#top", 20.0),
            row(again, "a#two", 1.0),
        ];
        let rows: Vec<&Value> = rows.iter().collect();
        let stated = Stated::read(&rows, world_placements(&rows).unwrap());
        for (step, x) in [("a#one", 11.0), ("a#two", 21.0)] {
            let Inside::At(world) = stated.inside("a#top", &[step, "a#leaf"]) else {
                panic!("{step}");
            };
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)));
        }
        assert!(matches!(
            stated.inside("a#top", &["a#leaf"]),
            Inside::Several
        ));
        assert!(matches!(
            stated.inside("a#top", &["a#gone"]),
            Inside::Nowhere
        ));
    }

    #[test]
    fn a_joint_between_nested_parts_that_closes_moves_nothing_in_the_trial() {
        // The inner part sits at x = 110 in a holder at x = 100, and its connector 3 mm further:
        // where the other part's connector is. The connector is stated in the inner part's space,
        // not in the holder's.
        let row = |id: &str, ordinal: u32, parent: Value| {
            json!({"id": id, "ordinal": ordinal, "parent": parent,
                "prototype": {"kind": "local", "definition": "part"}})
        };
        let connector = |container: Value, frame: Placement3x4| json!({"operand": {"container": container, "subelements": []}, "frame": frame});
        let document = json!({"model": {
            "occurrences": [
                row("a#holder", 0, json!({"kind": "root"})),
                row("a#inner", 1, json!({"kind": "occurrence", "occurrence": "a#holder"})),
                row("a#other", 2, json!({"kind": "root"}))
            ],
            "assembly_joints": [{"id": "j", "operands": {"kind": "pair", "value": {
                "kind": {"kind": "fixed", "angle": 0.0, "translation_offset": [0.0, 0.0, 0.0]},
                "frame_sense": "aligned",
                "connectors": [
                    connector(json!({"kind": "occurrence", "occurrence": "a#holder",
                        "occurrence_path": ["a#inner"]}), at([3.0, 0.0, 0.0], 0.0)),
                    connector(json!({"kind": "occurrence", "occurrence": "a#other",
                        "occurrence_path": []}), IDENTITY)
                ]}}}]
        }});
        let worlds = BTreeMap::from([
            ("a#holder".to_owned(), at([100.0, 0.0, 0.0], 0.0)),
            ("a#inner".to_owned(), at([110.0, 0.0, 0.0], 0.0)),
            ("a#other".to_owned(), at([113.0, 0.0, 0.0], 0.0)),
        ]);
        let mut trial = position_skeleton::Skeleton::build(&document, &worlds).unwrap();
        assert_eq!(trial.assembly.joints.len(), 1);
        trial.solve(&BTreeSet::new());
        let after = trial.worlds();
        for (id, world) in &worlds {
            assert!(near(&after[id], world), "{id}: {:?}", after[id]);
        }
        assert!(!trial.assembly.joints[0].suppressed);
    }

    #[test]
    fn lifting_an_identity_holder_keeps_the_connectors_world_frame() {
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 10.0)
            ])),
        );
        let assembly = local_assembly_with_positions(&model, crate::PartPositions::FirstPlaced)
            .unwrap()
            .unwrap();
        let mut path = vec![0, 0];
        let mut frame = at([3.0, 0.0, 0.0], 0.0);
        let before = compose(&world_at(&assembly, &path).unwrap(), &frame);
        lift_identity_joint_side(&assembly, &mut path, &mut frame, 0);
        assert_eq!(path, vec![0]);
        assert!(same(
            &before,
            &compose(&world_at(&assembly, &path).unwrap(), &frame)
        ));
        assert!(same(&frame, &at([13.0, 0.0, 0.0], 0.0)));
    }

    #[test]
    fn solid_edge_reads_siblings_nested_parts_and_keeps_missing_links() {
        let project = Project::new(&[
            (
                "top.asm",
                vec![
                    occurrence(1, r"C:\author\child.asm", root(), 2.0),
                    occurrence(2, "missing.psm", root(), 5.0),
                ],
            ),
            ("child.asm", vec![occurrence(3, "part.par", root(), 3.0)]),
        ]);
        std::fs::write(project.dir.path().join("PART.PAR"), b"").unwrap();
        let decode = |format: Format, path: &Path, report: &mut Report| {
            if format == Format::SolidEdgePart {
                Ok(project.cube.clone())
            } else {
                project.decode(format, path, report)
            }
        };
        let mut report = Report::default();
        let model = read(
            Format::SolidEdgeAssembly,
            &project.dir.path().join("top.asm"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::project(project.dir.path())),
            &mut Vec::new(),
        )
        .unwrap();
        let counts = model.assembly.unwrap().completeness();
        assert_eq!((counts.placed, counts.placed_empty), (2, 1));
        let messages: Vec<&str> = report
            .losses()
            .iter()
            .map(|loss| loss.detail.as_str())
            .collect();
        assert!(messages.iter().any(|detail| detail.contains("missing.psm")));
        assert!(messages.iter().all(|detail| !detail.contains("Fusion")));
    }

    fn placed_document(model: &Model) -> Value {
        let mut document = crate::ir_wire::to_value(&model.ir).unwrap();
        products::project(&mut document["model"]).unwrap();
        document
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn occurrence(key: usize, path: &str, parent: Value, x: f64) -> Value {
        json!({
            "id": format!("inventor:assembly:occurrence#{key}"),
            "prototype": {"kind": "external", "document": {"kind": "path", "path": path}},
            "parent": parent,
            "ordinal": key,
            "transform": [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
            "scale": [1.0, 1.0, 1.0],
            "name": format!("Occurrence:{key}"),
        })
    }

    fn root() -> Value {
        json!({"kind": "root"})
    }

    /// A folder of placeholder files and a decoder that gives each its model: the synthetic
    /// Inventor cube for `cube.ipt`, and for an assembly the occurrences `assemblies` lists
    /// for its file name (as `(stored path, x)`).
    struct Project {
        dir: tempfile::TempDir,
        cube: Model,
        assemblies: BTreeMap<String, Vec<Value>>,
    }

    impl Project {
        fn new(assemblies: &[(&str, Vec<Value>)]) -> Project {
            let dir = tempfile::tempdir().unwrap();
            let cube = crate::read(
                Format::InventorPart,
                &fixture("synthetic_cube.ipt"),
                &mut Report::default(),
            )
            .unwrap();
            std::fs::write(dir.path().join("Cube.IPT"), b"").unwrap();
            for (name, _) in assemblies {
                std::fs::write(dir.path().join(name), b"").unwrap();
            }
            let assemblies = assemblies
                .iter()
                .map(|(name, rows)| ((*name).to_owned(), rows.clone()))
                .collect();
            Project {
                dir,
                cube,
                assemblies,
            }
        }

        fn decode(&self, _format: Format, path: &Path, _: &mut Report) -> Result<Model, Error> {
            let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
            if name == "cube.ipt" {
                return Ok(self.cube.clone());
            }
            let rows = self.assemblies.get(&name).cloned().unwrap_or_default();
            let mut wire = crate::ir_wire::to_value(&self.cube.ir).unwrap();
            wire["model"]["occurrences"] = Value::Array(rows);
            Ok(Model {
                ir: crate::test_products::read(&wire).into(),
                fidelity: None,
                name: name.trim_end_matches(".iam").to_owned(),
                source_file: Some(name),
                source_step: None,
                configuration_geometry: Default::default(),
                preview: None,
                linked_copies: Default::default(),
                merge_bodies: false,
                openscad: None,
                assembly: None,
            })
        }

        fn read(&self, name: &str, report: &mut Report) -> Result<Model, Error> {
            let decode = |format: Format, path: &Path, report: &mut Report| {
                self.decode(format, path, report)
            };
            read(
                Format::InventorAssembly,
                &self.dir.path().join(name),
                report,
                &decode,
                &Finder::new(&PartSearch::project(self.dir.path())),
                &mut Vec::new(),
            )
        }
    }

    fn dropped(report: &Report) -> Vec<String> {
        report
            .losses()
            .iter()
            .filter(|loss| loss.severity == Severity::Dropped)
            .map(|loss| format!("{}: {}", loss.subject, loss.detail))
            .collect()
    }

    #[test]
    fn parts_and_sub_assemblies_are_read_from_their_files() {
        let nested = json!({"kind": "occurrence", "occurrence": "inventor:assembly:occurrence#2"});
        let project = Project::new(&[
            (
                "top.iam",
                vec![
                    occurrence(0, r"C:\Work\Parts\cube.ipt", root(), 0.0),
                    occurrence(1, r"C:\Work\Parts\cube.ipt", root(), 30.0),
                    occurrence(2, r"C:\Work\sub.iam", root(), 100.0),
                    occurrence(3, r"C:\Work\Parts\gone.ipt", root(), 0.0),
                    occurrence(4, r"C:\Work\Parts\cube.ipt", nested, 0.0),
                ],
            ),
            (
                "sub.iam",
                vec![
                    occurrence(0, "cube.ipt", root(), 0.0),
                    occurrence(1, "cube.ipt", root(), 15.0),
                ],
            ),
        ]);
        let mut report = Report::default();
        let top = project.read("top.iam", &mut report).unwrap();
        let assembly = top.assembly.unwrap();
        assert_eq!(
            assembly.parts.len(),
            2,
            "the cube once, and the sub-assembly"
        );
        assert_eq!(assembly.placements.len(), 3);
        assert_eq!(assembly.placements[2].transform[0][3], 100.0);
        let sub = assembly.parts[1].assembly.as_ref().unwrap();
        assert_eq!(sub.parts.len(), 1);
        assert_eq!(sub.placements.len(), 2);
        let completeness = Assembly::completeness(&Assembly {
            own_part: None,
            parts: assembly.parts.clone(),
            placements: assembly.placements.clone(),
            joints: Vec::new(),
            left_out: assembly.left_out.clone(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
            identities: Vec::new(),
            definitions: Vec::new(),
        });
        assert_eq!((completeness.placed, completeness.placements()), (5, 6));
        assert_eq!(
            dropped(&report),
            [format!(
                "occurrence \"Occurrence:3\": gone.ipt: not found at its stored path or in the \
                 project folder {}",
                crate::locate::tests::absolute_for_tests(project.dir.path()).display()
            )]
        );
    }

    #[test]
    fn inventor_assembly_places_a_hidden_occurrence_hidden_without_a_suppression_note() {
        let mut hidden = occurrence(1, "cube.ipt", root(), 30.0);
        hidden["visible"] = json!(false);
        let project = Project::new(&[(
            "top.iam",
            vec![occurrence(0, "cube.ipt", root(), 0.0), hidden],
        )]);
        let mut report = Report::default();
        let top = project.read("top.iam", &mut report).unwrap();
        let assembly = top.assembly.unwrap();
        let flags: Vec<bool> = assembly.placements.iter().map(|p| p.hidden).collect();
        assert_eq!(flags, [false, true]);
        assert_eq!(assembly.placements[1].transform[0][3], 30.0);
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.subject == "suppressed components"));
    }

    #[test]
    fn inventor_assembly_places_a_suppressed_occurrence_hidden_and_reports_it() {
        let mut suppressed = occurrence(1, "cube.ipt", root(), 30.0);
        suppressed["suppressed"] = json!(true);
        suppressed["name"] = json!("Gone");
        let mut shown = occurrence(2, "cube.ipt", root(), 60.0);
        shown["suppressed"] = json!(false);
        let project = Project::new(&[(
            "top.iam",
            vec![occurrence(0, "cube.ipt", root(), 0.0), suppressed, shown],
        )]);
        let mut report = Report::default();
        let top = project.read("top.iam", &mut report).unwrap();
        let assembly = top.assembly.unwrap();
        let hidden: Vec<bool> = assembly.placements.iter().map(|p| p.hidden).collect();
        assert_eq!(hidden, [false, true, false]);
        assert_eq!(assembly.placements[1].transform[0][3], 30.0);
        let notes: Vec<&crate::Loss> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "suppressed components")
            .collect();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, Severity::Info);
        assert!(notes[0].detail.contains("Gone"));
    }

    #[test]
    fn a_bare_file_name_looks_for_its_parts_in_the_current_folder() {
        assert_eq!(input_folder(Path::new("A01a.SLDASM")), Path::new("."));
        assert_eq!(input_folder(Path::new("./A01a.SLDASM")), Path::new("."));
        assert_eq!(input_folder(Path::new("sub/A01a.SLDASM")), Path::new("sub"));
        assert_eq!(
            input_folder(Path::new("/abs/A01a.SLDASM")),
            Path::new("/abs")
        );
    }

    #[test]
    fn completeness_counts_through_each_placed_sub_assembly() {
        let project = Project::new(&[
            (
                "top.iam",
                vec![
                    occurrence(0, "cube.ipt", root(), 0.0),
                    occurrence(1, "sub.iam", root(), 30.0),
                    occurrence(2, "sub.iam", root(), 60.0),
                    occurrence(3, "gone.ipt", root(), 0.0),
                    occurrence(4, "notes.txt", root(), 0.0),
                ],
            ),
            (
                "sub.iam",
                vec![
                    occurrence(0, "cube.ipt", root(), 0.0),
                    occurrence(1, "cube.ipt", root(), 15.0),
                    occurrence(2, "lost.ipt", root(), 0.0),
                ],
            ),
        ]);
        let top = project.read("top.iam", &mut Report::default()).unwrap();
        let completeness = top.assembly.unwrap().completeness();
        // The cube and the sub-assembly twice at the top; two cubes in each sub-assembly.
        assert_eq!(completeness.placed, 7);
        assert_eq!(completeness.placements(), 11);
        assert_eq!(completeness.left_out_count(), 4);
        let groups: Vec<(Option<&str>, u64, Stage)> = completeness
            .left_out
            .iter()
            .map(|g| (g.file.as_deref(), g.count, g.stage))
            .collect();
        assert_eq!(
            groups,
            [
                (Some("lost.ipt"), 2, Stage::Input),
                (Some("gone.ipt"), 1, Stage::Input),
                (Some("notes.txt"), 1, Stage::Input),
            ]
        );
        assert!(completeness.left_out[0]
            .reason
            .starts_with("lost.ipt: not found"));
    }

    #[test]
    fn empty_leaves_count_for_each_use_but_child_holders_are_placed() {
        let project = Project::new(&[
            (
                "top.iam",
                vec![
                    occurrence(0, "sub.iam", root(), 0.0),
                    occurrence(1, "sub.iam", root(), 30.0),
                ],
            ),
            (
                "sub.iam",
                vec![
                    occurrence(0, "cube.ipt", root(), 0.0),
                    occurrence(1, "cube.ipt", root(), 15.0),
                    occurrence(2, "gone.ipt", root(), 0.0),
                ],
            ),
        ]);
        let mut top = project.read("top.iam", &mut Report::default()).unwrap();
        let assembly = top.assembly.as_mut().unwrap();
        let holder = &mut assembly.parts[0];
        holder.ir.geometry.bodies.clear();
        let leaf = &mut holder.assembly.as_mut().unwrap().parts[0];
        leaf.ir.geometry.bodies.clear();
        let counts = assembly.completeness();
        assert_eq!((counts.placed, counts.placed_empty), (2, 4));
        assert_eq!(counts.left_out_count(), 2);
        assert_eq!(counts.placements(), 8);
        assert!(!counts.is_complete());
    }

    #[test]
    fn an_assembly_that_places_itself_is_refused() {
        let project = Project::new(&[
            (
                "a.iam",
                vec![
                    occurrence(0, "b.iam", root(), 0.0),
                    occurrence(1, "cube.ipt", root(), 0.0),
                ],
            ),
            ("b.iam", vec![occurrence(0, "a.iam", root(), 0.0)]),
        ]);
        let mut report = Report::default();
        let a = project.read("a.iam", &mut report).unwrap();
        assert_eq!(
            a.assembly.unwrap().placements.len(),
            1,
            "the cube is still placed"
        );
        assert!(
            dropped(&report)
                .iter()
                .any(|loss| loss.contains("places itself through its sub-assemblies")),
            "{:?}",
            dropped(&report)
        );
    }

    #[test]
    fn sub_assemblies_nest_only_so_deep() {
        let chain: Vec<(String, Vec<Value>)> = (0..=MAX_DEPTH + 2)
            .map(|n| {
                (
                    format!("d{n}.iam"),
                    vec![
                        occurrence(0, &format!("d{}.iam", n + 1), root(), 0.0),
                        occurrence(1, "cube.ipt", root(), 0.0),
                    ],
                )
            })
            .collect();
        let named: Vec<(&str, Vec<Value>)> = chain
            .iter()
            .map(|(name, rows)| (name.as_str(), rows.clone()))
            .collect();
        let project = Project::new(&named);
        let mut report = Report::default();
        project.read("d0.iam", &mut report).unwrap();
        assert!(
            dropped(&report)
                .iter()
                .any(|loss| loss.contains("nest deeper")),
            "{:?}",
            dropped(&report)
        );
    }

    #[test]
    fn an_assembly_with_no_readable_part_is_an_error() {
        let project = Project::new(&[("lonely.iam", vec![occurrence(0, "gone.ipt", root(), 0.0)])]);
        let err = project
            .read("lonely.iam", &mut Report::default())
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("give the project folder that holds them"),
            "{err}"
        );
    }

    #[test]
    fn an_assembly_that_places_nothing_is_empty_rather_than_missing_its_parts() {
        let project = Project::new(&[("empty.iam", vec![])]);
        let mut report = Report::default();
        let model = project.read("empty.iam", &mut report).unwrap();
        let assembly = model.assembly.unwrap();
        assert!(assembly.parts.is_empty() && assembly.placements.is_empty());
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.severity == Severity::Info
                    && loss.detail.contains("the assembly places no parts")),
            "{report:?}"
        );
    }

    #[test]
    fn parts_in_the_folders_of_an_inventor_project_are_found() {
        // Robot/Robot.ipj, Robot/Assemblies/top.iam, Robot/Parts/cube.ipt and
        // Robot/SubAssembly/sub.iam, stored with the paths of the machine that saved them.
        let project = Project::new(&[
            (
                "top.iam",
                vec![
                    occurrence(0, r"C:\Users\someone\Robot\Parts\cube.ipt", root(), 0.0),
                    occurrence(
                        1,
                        r"C:\Users\someone\Robot\SubAssembly\sub.iam",
                        root(),
                        50.0,
                    ),
                ],
            ),
            (
                "sub.iam",
                vec![occurrence(0, r"\\server\old\cube.ipt", root(), 0.0)],
            ),
        ]);
        let top = project.dir.path().join("Robot");
        for folder in ["Assemblies", "Parts", "SubAssembly"] {
            std::fs::create_dir_all(top.join(folder)).unwrap();
        }
        std::fs::write(top.join("Robot.ipj"), b"").unwrap();
        for (from, to) in [
            ("top.iam", "Assemblies/top.iam"),
            ("Cube.IPT", "Parts/cube.ipt"),
            ("sub.iam", "SubAssembly/sub.iam"),
        ] {
            std::fs::rename(project.dir.path().join(from), top.join(to)).unwrap();
        }
        let decode =
            |format: Format, path: &Path, report: &mut Report| project.decode(format, path, report);
        let mut report = Report::default();
        let model = read(
            Format::InventorAssembly,
            &top.join("Assemblies/top.iam"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::default()),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(dropped(&report), Vec::<String>::new());
        let assembly = model.assembly.unwrap();
        assert_eq!(assembly.placements.len(), 2);
        let sub = assembly.parts[1].assembly.as_ref().unwrap();
        assert_eq!(
            sub.placements.len(),
            1,
            "the sub-assembly's cube, found by searching"
        );
        // Each part found, and the folders it was found in, are names the report met: by
        // name, as every system spells the path to them its own way (`\\`, `/private/var`).
        for name in ["Robot", "Parts", "SubAssembly", "cube.ipt", "cube"] {
            assert!(
                report.names().contains(name),
                "{name}: {:?}",
                report.names()
            );
        }
        assert!(
            report
                .names()
                .iter()
                .any(|name| name.ends_with("cube.ipt") && name.contains("Parts")),
            "the whole path found: {:?}",
            report.names()
        );
    }

    /// cadmpeg's example 10 mm cube in a design whose component `Block` owns it, placed at
    /// the origin and 30 mm along X; with `owned` false the component does not say what it owns.
    fn with_components(owned: bool) -> Model {
        let part = crate::read(
            Format::InventorPart,
            &fixture("synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let mut wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let body = wire["geometry"]["bodies"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let bodies = if owned { json!([body]) } else { json!([]) };
        wire["model"]["product_definitions"] = json!([{"id": "f3d:model:component#block", "kind": "part", "label": "Block", "bodies": bodies, "bom_properties": {}}]);
        let placed = |key: u32, x: f64, parent: Value| {
            json!({
                "id": format!("f3d:model:occurrence#{key}"),
                "prototype": {"kind": "local", "definition": "f3d:model:component#block"},
                "parent": parent,
                "ordinal": key,
                "transform": [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
                "scale": [1.0, 1.0, 1.0],
            })
        };
        wire["model"]["occurrences"] = json!([placed(0, 0.0, root()), placed(1, 30.0, root())]);
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..part
        }
    }

    #[test]
    fn unproven_positions_account_for_bodies_without_occurrences() {
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut orphan = wire["geometry"]["bodies"][0].clone();
        orphan["id"] = json!("synthetic:test:body#unplaced");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(orphan);
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "synthetic:test:component#unplaced", "kind": "part",
                "bodies": ["synthetic:test:body#unplaced"], "bom_properties": {},
                "storage": {"kind": "embedded"}, "occurrences": [],
                "instance_bodies": []
            }));
        let model = Model {
            ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
            ..model
        };
        let mut report = Report::default();
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::FirstPlaced,
            &mut report,
        )
        .unwrap()
        .unwrap();
        let counts = assembly.completeness();
        assert_eq!(counts.placed, 2);
        assert_eq!(counts.left_out_count(), 1);
        assert_eq!(counts.left_out[0].stage, Stage::Map);
        assert!(report.losses().iter().any(
            |loss| loss.code.as_deref() == Some("dutchman/assembly.bodies-without-occurrences")
        ));
    }

    #[test]
    fn unproven_positions_include_dependent_children_and_preserve_proven_copies() {
        let project = Project::new(&[
            (
                "top.iam",
                vec![
                    occurrence(0, "sub.iam", root(), 0.0),
                    occurrence(1, "sub.iam", root(), 30.0),
                ],
            ),
            (
                "sub.iam",
                vec![
                    occurrence(0, "cube.ipt", root(), 0.0),
                    occurrence(1, "cube.ipt", root(), 15.0),
                ],
            ),
        ]);
        let mut top = project.read("top.iam", &mut Report::default()).unwrap();
        let assembly = top.assembly.as_mut().unwrap();
        assembly.placements[0].unproven = true;
        let counts = assembly.completeness();
        assert_eq!(counts.placed, 3);
        assert_eq!(counts.unplaced_count(), 3);
        assert_eq!(counts.placements(), 6);
        assert!(counts
            .unplaced_message()
            .unwrap()
            .starts_with("3 parts couldn't be placed"));
    }

    #[test]
    fn unproven_positions_include_local_stored_frame_fallbacks_but_not_decoded_identity() {
        for mode in [
            crate::PartPositions::Smart,
            crate::PartPositions::FirstPlaced,
        ] {
            let model = with_components(true);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let fallback = "f3d:model:component#fallback/stored-frame-occurrence";
            let renamed = wire["model"]["occurrences"][0]["id"].clone();
            wire["model"]["occurrences"][0]["id"] = json!(fallback);
            // The owning definition lists its children by id, so it follows the rename.
            for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
                for child in definition["occurrences"].as_array_mut().unwrap() {
                    if *child == renamed {
                        *child = json!(fallback);
                    }
                }
            }
            wire["model"]["occurrences"][0]["name"] = json!("Unplaced block");
            wire["model"]["occurrences"][1]["native_ref"] =
                json!("f3d:Design/BulkStream.dat:design-component-occurrence#11");
            wire["model"]["occurrences"][1]["transform"] = json!(IDENTITY);
            wire["native"]["f3d"]["design_component_occurrences"] = json!([
                {"id":"f3d:Design/BulkStream.dat:design-component-occurrence#11", "transform": IDENTITY}
            ]);
            let model = Model {
                ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
                ..model
            };
            let mut report = Report::default();
            let (assembly, _) =
                local_components_with_threads(&model, &BTreeMap::new(), 1, mode, &mut report)
                    .unwrap()
                    .unwrap();
            // First-placed is a selection rule, not evidence that the archive pose decoded.
            assert_eq!(report.part_positions().unwrap().1.first_placed, 2);
            assert!(report
                .placement_assumptions()
                .iter()
                .any(|(part, reason)| part == "Unplaced block"
                    && *reason == crate::PlacementAssumption::Identity));
            assert!(assembly.placements.iter().all(|p| p.transform == IDENTITY));
            // A fallback inside an inserted document inherits its holder's frame.
            // Check a noncommuting rotation/translation explicitly: identity at the
            // document root must not become identity in the outer assembly's world.
            let project =
                Project::new(&[("top.iam", vec![occurrence(0, "cube.ipt", root(), 0.0)])]);
            let mut top = project.read("top.iam", &mut Report::default()).unwrap();
            let outer = top.assembly.as_mut().unwrap();
            let holder = [
                [0.0, -1.0, 0.0, 40.0],
                [1.0, 0.0, 0.0, 50.0],
                [0.0, 0.0, 1.0, 60.0],
            ];
            outer.placements[0].transform = holder;
            let part = outer.placements[0].part;
            let fallback_index = assembly.placements.iter().position(|p| p.unproven).unwrap();
            let decoded_index = assembly
                .placements
                .iter()
                .position(|p| !p.unproven)
                .unwrap();
            let mut inserted = assembly.clone();
            inserted.placements[decoded_index].transform[0][3] = 7.0;
            outer.parts[part].assembly = Some(inserted);
            assert_eq!(world_at(outer, &[0, fallback_index]), Some(holder));
            let expected_child = [
                [0.0, -1.0, 0.0, 40.0],
                [1.0, 0.0, 0.0, 57.0],
                [0.0, 0.0, 1.0, 60.0],
            ];
            assert_eq!(world_at(outer, &[0, decoded_index]), Some(expected_child));
            // Matching frames alone are not independent evidence. The decoded
            // identity stays proven; the fallback remains unplaced after nesting.
            let nested = outer.completeness();
            assert_eq!(nested.placed, 2);
            assert_eq!(nested.unplaced_count(), 1);
            assert_eq!(nested.placements(), 3);

            let counts = assembly.completeness();
            assert_eq!(counts.placed, 1);
            assert_eq!(counts.unplaced.get("Unplaced block"), Some(&1));
            assert_eq!(counts.placements(), 2);
            assert_eq!(
                counts.unplaced_message().unwrap(),
                "1 part couldn't be placed (its position in the archive couldn't be read)."
            );
        }
    }

    #[test]
    fn unproven_positions_are_not_counted_as_placed() {
        for undecoded in [false, true] {
            let model = with_components(true);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            wire["model"]["occurrences"][0]["native_ref"] = json!("f3d:xref:reference#1");
            wire["model"]["occurrences"][0]["name"] = json!("Panel");
            wire["native"]["f3d"]["xref_references"] = json!([
                {"id":"f3d:xref:reference#1", "ordinal":0, "from":"assembly.f3d", "relative_path":"panel.f3d", "neutron_role":"panel-role", "neutron_data":"", "transform":null}
            ]);
            // Even a fallback matrix must not conceal a decoder refusal.
            if undecoded {
                wire["native"]["f3d"]["xref_references"][0]["transform"] = json!([
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0]
                ]);
            }
            let model = Model {
                ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
                ..model
            };
            let mut report = Report::default();
            if undecoded {
                report.push_coded(
                    Severity::Degraded,
                    "xref",
                    "f3d/xref.placement-undecoded",
                    "external occurrence panel.f3d has typed placement carrier 7 for roles []",
                );
            }
            let (mut assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::Smart,
                &mut report,
            )
            .unwrap()
            .unwrap();
            let counts = assembly.completeness();
            assert_eq!(counts.placed, 1);
            assert_eq!(counts.unplaced.get("Panel"), Some(&1));
            assert_eq!(counts.placements(), 2);
            assert!(!counts.is_complete());
            assert_eq!(
                counts.unplaced_message().unwrap(),
                "1 part couldn't be placed (its position in the archive couldn't be read)."
            );
            // A proven identity remains placed, including when it shares the same definition.
            assembly.placements[0].unproven = false;
            assert_eq!(assembly.completeness().placed, 2);
        }
    }

    #[test]
    fn definition_appearance_bindings_still_reach_shared_parts() {
        let model = component_appearance(None, None);
        let mut report = Report::default();
        let assembly = match local(
            &model,
            &ExternalParts::new(),
            1,
            crate::PartPositions::LastShown,
            &mut report,
        ) {
            Components::Assembly(assembly) => Some(assembly),
            _ => None,
        }
        .unwrap();
        assert_eq!(assembly.placements.len(), 2);
        assert_eq!(assembly.parts[0].ir.model.appearance_bindings.len(), 1);
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.subject == "appearance"));
    }

    fn component_appearance(path: Option<Value>, state: Option<Value>) -> Model {
        let mut model = with_components(true);
        let mut target =
            json!({"entity": {"kind": "body", "value": model.ir.geometry.bodies[0].id}});
        if let Some(path) = path {
            target["path"] = path;
        }
        if let Some(state) = state {
            target["state"] = state;
        }
        model.ir.model.appearances = serde_json::from_value(json!([{
            "id": "synthetic:test:appearance#red",
            "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0},
            "properties": {}, "textures": []
        }]))
        .unwrap();
        model.ir.model.appearance_bindings = serde_json::from_value(json!([{
            "id": "synthetic:test:appearance-binding#scoped", "target": target,
            "appearance": "synthetic:test:appearance#red", "channels": {}
        }]))
        .unwrap();
        model
    }

    fn scoped_component_appearance_is_left_out(model: Model, reason: &str) {
        let mut report = Report::default();
        let assembly = match local(
            &model,
            &ExternalParts::new(),
            1,
            crate::PartPositions::LastShown,
            &mut report,
        ) {
            Components::Assembly(assembly) => Some(assembly),
            _ => None,
        }
        .unwrap();
        assert_eq!(assembly.placements.len(), 2);
        assert!(assembly
            .parts
            .iter()
            .all(|part| part.ir.model.appearance_bindings.is_empty()));
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "appearance")
            .collect();
        assert_eq!(losses.len(), 1);
        assert_eq!(losses[0].code.as_deref(), Some("dutchman/appearance.other"));
        assert!(losses[0].detail.ends_with(reason), "{}", losses[0].detail);
    }

    #[test]
    fn occurrence_appearance_is_not_copied_to_both_placements() {
        let path =
            json!([{"occurrence": {"kind": "occurrence", "value": "f3d:model:occurrence#0"}}]);
        scoped_component_appearance_is_left_out(
            component_appearance(Some(path), None),
            "appearance bindings for one placed instance are not supported yet",
        );
    }

    #[test]
    fn state_appearance_is_not_applied_to_current_component_geometry() {
        let state = json!({"of": {"kind": "tool", "value": "synthetic:test:feature#earlier"}});
        scoped_component_appearance_is_left_out(
            component_appearance(None, Some(state)),
            "appearance bindings for an evaluation state are not supported yet",
        );
    }

    #[test]
    fn component_slicing_reports_an_appearance_binding_without_a_target() {
        let mut model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["model"]["appearances"] = json!([{"id": "synthetic:test:appearance#red", "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}, "properties": {}, "textures": []}]);
        wire["model"]["appearance_bindings"] = json!([{"id": "synthetic:test:appearance-binding#missing", "target": {"entity": {"kind": "face", "value": "synthetic:test:face#missing"}}, "appearance": "synthetic:test:appearance#red", "channels": {}}]);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        assert!(matches!(
            local(
                &model,
                &ExternalParts::new(),
                1,
                crate::PartPositions::LastShown,
                &mut report
            ),
            Components::Assembly(_)
        ));
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "appearance")
            .collect();
        assert_eq!(losses.len(), 1);
        assert_eq!(losses[0].severity, Severity::Dropped);
        assert_eq!(
            losses[0].code.as_deref(),
            Some("dutchman/appearance.target-absent")
        );
        assert!(losses[0]
            .detail
            .contains("synthetic:test:appearance-binding#missing"));
        assert!(losses[0]
            .detail
            .contains("to face synthetic:test:face#missing"));
        assert!(losses[0]
            .detail
            .ends_with("its target is absent from the decoded model"));
    }

    #[test]
    fn an_unplaced_appearance_target_is_distinguished_from_a_missing_target() {
        let mut model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let body = wire["geometry"]["bodies"][0]["id"].clone();
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "synthetic:test:component#empty", "kind": "part", "bodies": [], "bom_properties": {}}));
        for occurrence in wire["model"]["occurrences"].as_array_mut().unwrap() {
            occurrence["prototype"] = json!("synthetic:test:component#empty");
        }
        wire["model"]["appearances"] = json!([{"id": "synthetic:test:appearance#red", "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}, "properties": {}, "textures": []}]);
        wire["model"]["appearance_bindings"] = json!([{"id": "synthetic:test:appearance-binding#unplaced", "target": {"entity": {"kind": "body", "value": body}}, "appearance": "synthetic:test:appearance#red", "channels": {}}]);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        assert!(matches!(
            local(
                &model,
                &ExternalParts::new(),
                1,
                crate::PartPositions::LastShown,
                &mut report
            ),
            Components::Assembly(_)
        ));
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "appearance")
            .collect();
        assert_eq!(losses.len(), 1);
        assert_eq!(losses[0].code.as_deref(), Some("dutchman/appearance.other"));
        assert!(losses[0].detail.ends_with(
            "its target exists in the decoded model but has no placed component geometry"
        ));
    }

    #[test]
    fn shared_slices_keep_complete_instance_scopes_and_only_their_appearances() {
        let model = with_components(true);
        let original = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut wire = original.clone();
        let geometry = wire["geometry"].as_object_mut().unwrap();
        geometry.remove("product_definitions");
        geometry.remove("occurrences");
        let ids: BTreeSet<String> = geometry
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect();
        fn scoped(value: &Value, ids: &BTreeSet<String>, scope: usize) -> Value {
            match value {
                Value::String(id) if ids.contains(id) => json!(format!(
                    "f3d:xref/role-test/reference-0/occurrence-{scope}/{}",
                    id.split_once(':').map_or(id.as_str(), |(_, tail)| tail)
                )),
                Value::Array(rows) => rows.iter().map(|row| scoped(row, ids, scope)).collect(),
                Value::Object(fields) => fields
                    .iter()
                    .map(|(key, value)| (key.clone(), scoped(value, ids, scope)))
                    .collect(),
                _ => value.clone(),
            }
        }
        let a = scoped(&Value::Object(geometry.clone()), &ids, 0);
        let b = scoped(&Value::Object(geometry.clone()), &ids, 1);
        for (arena, rows) in geometry.iter_mut() {
            *rows = json!(a[arena]
                .as_array()
                .unwrap()
                .iter()
                .chain(b[arena].as_array().unwrap())
                .cloned()
                .collect::<Vec<_>>());
        }
        let body_a = a["bodies"][0]["id"].clone();
        let body_b = b["bodies"][0]["id"].clone();
        let geometry = wire["model"].as_object_mut().unwrap();
        geometry.insert("appearances".into(), json!([
            {"id": "synthetic:test:appearance#red", "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}, "properties": {}, "textures": []},
            {"id": "synthetic:test:appearance#blue", "base_color": {"r": 0.0, "g": 0.0, "b": 1.0, "a": 1.0}, "properties": {}, "textures": []}
        ]));
        geometry.insert("appearance_bindings".into(), json!([
            {"id": "synthetic:test:binding#red", "target": {"entity": {"kind": "body", "value": body_a}}, "appearance": "synthetic:test:appearance#red", "channels": {}},
            {"id": "synthetic:test:binding#blue", "target": {"entity": {"kind": "body", "value": body_b}}, "appearance": "synthetic:test:appearance#blue", "channels": {}}
        ]));
        geometry.insert(
            "product_definitions".into(),
            json!([
                {"id": "synthetic:test:component#a", "kind": "part", "bodies": [body_a], "bom_properties": {}},
                {"id": "synthetic:test:component#b", "kind": "part", "bodies": [body_b], "bom_properties": {}}
            ]),
        );
        let rows: Vec<Value> = (0..4).map(|key| json!({
            "id": format!("synthetic:test:occurrence#{key}"), "ordinal": key, "parent": {"kind": "root"},
            "prototype": {"kind": "local", "definition": if key < 2 {"synthetic:test:component#a"} else {"synthetic:test:component#b"}},
            "transform": [[1,0,0,key * 30],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]
        })).collect();
        geometry.insert("occurrences".into(), json!(rows));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        for threads in [1, 4] {
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                threads,
                crate::PartPositions::LastShown,
                &mut Report::default(),
            )
            .unwrap()
            .unwrap();
            assert_eq!(assembly.parts.len(), 2);
            assert_eq!(
                assembly
                    .placements
                    .iter()
                    .map(|p| p.part)
                    .collect::<Vec<_>>(),
                [0, 0, 1, 1]
            );
            for (part, color) in assembly.parts.iter().zip(["red", "blue"]) {
                assert_eq!(part.ir.model.appearance_bindings.len(), 1);
                assert_eq!(part.ir.model.appearances.len(), 1);
                assert_eq!(
                    part.ir.model.appearance_bindings[0].appearance.as_str(),
                    format!("synthetic:test:appearance#{color}")
                );
            }
        }
    }

    #[test]
    fn cadir_has_no_component_appearance_target_and_an_occurrence_one_is_left_out() {
        let mut wire = crate::ir_wire::to_value(&with_components(true).ir).unwrap();
        wire["model"]["appearances"] = json!([{"id": "synthetic:test:appearance#red", "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0}, "properties": {}, "textures": []}]);
        let binding = |kind: &str| json!([{"id": "synthetic:test:appearance-binding#unsupported", "target": {"entity": {"kind": kind, "value": "f3d:model:component#block"}}, "appearance": "synthetic:test:appearance#red", "channels": {}}]);
        wire["model"]["appearance_bindings"] = binding("component");
        let error = crate::ir_wire::from_str(&wire.to_string())
            .unwrap_err()
            .to_string();
        assert!(error.contains("component"), "{error}");
        // cadmpeg now reads an occurrence target; the components have no geometry
        // to carry it, so it is reported as left out.
        wire["model"]["appearance_bindings"] = binding("occurrence");
        let mut model = with_components(true);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        assert!(matches!(
            local(
                &model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::LastShown,
                &mut report
            ),
            Components::Assembly(_)
        ));
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "appearance")
            .collect();
        assert_eq!(losses.len(), 1);
        assert!(losses[0]
            .detail
            .ends_with("its target has no placed component geometry"));
    }

    #[test]
    fn components_that_own_their_bodies_become_an_assembly() {
        let assembly = local_assembly(&with_components(true)).unwrap().unwrap();
        assert_eq!(assembly.own_part, None);
        assert_eq!(assembly.parts.len(), 1);
        let part = &assembly.parts[0];
        assert_eq!(part.name, "Block");
        assert_eq!(part.ir.geometry.bodies.len(), 1);
        assert_eq!(part.ir.geometry.faces.len(), 6);
        assert!(part.ir.model.occurrences.is_empty());
        assert_eq!(assembly.placements.len(), 2);
        assert_eq!(assembly.placements[1].transform[0][3], 30.0);
    }

    #[test]
    fn the_designs_own_loose_bodies_keep_their_part_identity() {
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut loose = wire["geometry"]["bodies"][0].clone();
        loose["id"] = json!("synthetic:cube:body#loose");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(loose);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        assert_eq!(assembly.own_part, Some(1));
        assert_eq!(assembly.parts[1].name, model.name);
        assert_eq!(assembly.parts[1].ir.geometry.bodies.len(), 1);
        assert_eq!(assembly.placements[2].part, 1);
        assert_eq!(assembly.placements[2].transform, IDENTITY);
    }

    #[test]
    fn a_component_cadmpeg_cannot_attribute_bodies_to_stays_beside_those_that_have_them() {
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut loose = wire["geometry"]["bodies"][0].clone();
        loose["id"] = json!("synthetic:cube:body#loose");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(loose);
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "f3d:model:component#bare", "kind": "part", "label": "Bare", "bodies": [], "bom_properties": {}}));
        wire["model"]["occurrences"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "f3d:model:occurrence#2",
                "prototype": {"kind": "local", "definition": "f3d:model:component#bare"},
                "parent": root(),
                "ordinal": 2,
                "transform": [[1.0, 0.0, 0.0, 60.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
                "scale": [1.0, 1.0, 1.0],
            }));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let mut report = Report::default();
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut report,
        )
        .unwrap()
        .unwrap();
        let bare = assembly
            .placements
            .iter()
            .find(|placement| assembly.parts[placement.part].name == "Bare")
            .unwrap();
        assert_eq!(bare.transform[0][3], 60.0);
        assert!(assembly.parts[bare.part].ir.geometry.bodies.is_empty());
        assert_eq!(
            assembly
                .own_part
                .map(|at| assembly.parts[at].ir.geometry.bodies.len()),
            Some(1)
        );
        let loss = report
            .losses()
            .iter()
            .find(|loss| loss.subject == "components")
            .unwrap();
        assert_eq!(loss.severity, Severity::Degraded);
        assert!(loss.detail.contains("Bare"), "{}", loss.detail);
    }

    #[test]
    fn components_that_do_not_say_what_they_own_convert_as_stored() {
        let err = local_assembly(&with_components(false)).unwrap_err();
        assert_eq!(
            err,
            "cadmpeg does not say which bodies belong to component Block"
        );
    }

    /// Drops the joint rows the JSON view adds. The fixture reader takes them for joints to
    /// write, and would put its own in place of the ones `wire` states in its design.
    fn keep_design_joints(wire: &mut Value) {
        wire["model"]
            .as_object_mut()
            .unwrap()
            .remove("assembly_joints");
    }

    /// A cube whose history is two components' own: component `Block` owns the body and the
    /// history of feature 1, and `Other` a copy of the body and the history of the features
    /// numbered in `second`, as the design layer states it, one scope for each. `second_body`
    /// says whether `Other` holds its copy, and `extra` how many more instances of it stand at
    /// x = 60.
    fn component_histories(
        ir: cadmpeg_ir::CadIr,
        second_name: &str,
        second_body: bool,
        extra: usize,
    ) -> Model {
        use crate::design_history::tests as design;
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        keep_design_joints(&mut wire);
        let first = "f3d:model:component#block";
        let other = format!("f3d:model:component#{second_name}");
        // The third scope, when there is one, is the document root's.
        for scope in wire["design"]["scopes"].as_array_mut().unwrap() {
            let definition = match scope["roots"][0].as_str() {
                Some(design::FIRST_TIMELINE) => first,
                Some("test:design:container#2") => other.as_str(),
                _ => "synthetic:fixture:definition#file",
            };
            scope["definition"] = json!(definition);
        }
        let body = wire["geometry"]["bodies"][0]["id"].clone();
        let mut copy = wire["geometry"]["bodies"][0].clone();
        copy["id"] = json!("synthetic:copy:body#copy");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(copy);
        let copies = if second_body {
            json!(["synthetic:copy:body#copy"])
        } else {
            json!([])
        };
        wire["model"]["product_definitions"] = json!([
            {"id": first, "kind": "part", "label": "Block", "bodies": [body], "bom_properties": {}},
            {"id": other, "kind": "part", "label": "Other", "bodies": copies, "bom_properties": {}},
        ]);
        let mut occurrences = vec![
            placed(0, "block", root(), 0.0),
            placed(1, second_name, root(), 30.0),
        ];
        for key in 0..extra {
            occurrences.push(placed(2 + key as u32, second_name, root(), 60.0));
        }
        wire["model"]["occurrences"] = json!(occurrences);
        Model {
            ir: crate::test_products::read(&wire).into(),
            fidelity: None,
            name: "Components".to_owned(),
            source_file: None,
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        }
    }

    /// Two components that each build and extrude a sketch of their own.
    fn with_history() -> Model {
        use crate::design_history::tests as design;
        component_histories(
            design::two_scopes(
                vec![
                    design::feature(
                        1,
                        "Block",
                        design::extrude(1, Some(design::blind(5.0)), design::new_body()),
                    ),
                    design::feature(
                        2,
                        "Other",
                        design::extrude(2, Some(design::blind(6.0)), design::new_body()),
                    ),
                ],
                vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
                &[2],
            ),
            "other",
            true,
            0,
        )
    }

    fn feature_ids(part: &Model) -> Vec<String> {
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        wire["model"]["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect()
    }

    /// Component `Layout` builds a sketch and extrudes it; component `Block`, which owns the
    /// body, extrudes the same sketch (designing in the context of an assembly). Block is at
    /// the origin; Layout is placed at x = 30, then at x = 60 for each of its `extra` further
    /// instances. Returns the model and the id of the feature that carries Layout's sketch.
    fn with_layout_sketch(extra: usize) -> (Model, String) {
        use crate::design_history::tests as design;
        let model = component_histories(
            design::two_scopes(
                vec![
                    design::feature(
                        1,
                        "Block",
                        design::extrude(2, Some(design::blind(5.0)), design::new_body()),
                    ),
                    design::feature(
                        2,
                        "Layout",
                        design::extrude(2, Some(design::blind(1.0)), design::new_body()),
                    ),
                ],
                vec![design::square_sketch(2, 2)],
                &[2],
            ),
            "layout",
            false,
            extra,
        );
        let builder =
            crate::design_history::synthetic(&design::feature_id(2), &design::sketch_id(2));
        (model, builder)
    }

    #[test]
    fn a_sketch_without_a_model_row_goes_with_the_feature_that_builds_it() {
        use crate::design_history::tests as design;
        let ir = design::design_only(
            vec![design::feature(
                3,
                "Label",
                json!({"kind": "sketch", "value": design::sketch_id(3)}),
            )],
            vec![design::square_sketch(3, 3)],
            None,
        );
        let rows = BTreeMap::new();
        let label = design::feature_id(3);
        let keep = BTreeMap::from([(label.as_str(), ())]);
        assert_eq!(
            unprojected_sketches(&ir.design, &rows, &keep).unwrap(),
            [design::sketch_id(3).as_str()]
        );
        assert!(unprojected_sketches(&ir.design, &rows, &BTreeMap::new())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_sketch_another_component_builds_is_carried_in_at_its_place() {
        let source = |model: &Model| {
            crate::ir_wire::to_value(&model.ir).unwrap()["model"]["sketches"][0]["placement"]
                ["frame"]
                .clone()
        };
        let (model, builder) = with_layout_sketch(0);
        let before = source(&model);
        let assembly = local_assembly(&model).unwrap().unwrap();
        let block = assembly
            .parts
            .iter()
            .find(|part| part.name == "Block")
            .unwrap();
        // The sketch feature comes along as Block's own, so Block's history has its sketch.
        let wire = crate::ir_wire::to_value(&block.ir).unwrap();
        let carried = wire["model"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == builder.as_str())
            .expect("the sketch feature is carried in");
        assert_eq!(carried["product_definition"], "f3d:model:component#block");
        // Its plane is where Layout puts it, in Block's coordinates: 30 along x.
        let after = &wire["model"]["sketches"][0]["placement"]["frame"];
        let x = |frame: &Value| frame["origin"]["x"].as_f64().unwrap();
        assert!(
            (x(after) - x(&before) - 30.0).abs() < 1e-9,
            "{before} {after}"
        );
        assert_eq!(after["normal"], before["normal"]);
        assert_eq!(after["u_axis"], before["u_axis"]);

        // Placed twice, Layout has no one place relative to Block: the sketch feature stays
        // out, and the history stops at the feature that uses it, as before.
        let (model, builder) = with_layout_sketch(1);
        let assembly = local_assembly(&model).unwrap().unwrap();
        let block = assembly
            .parts
            .iter()
            .find(|part| part.name == "Block")
            .unwrap();
        assert!(!feature_ids(block).contains(&builder));
    }

    const BLOCK: &str = "f3d:model:component#block";
    const TOP: &str = "synthetic:fixture:definition#top";
    /// Moved 8 mm along x and turned a quarter turn about z.
    const TURNED: Placement3x4 = [
        [0.0, -1.0, 0.0, 8.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    /// Block's slice in a design whose timeline holds Block's extrude and then `theirs`, steps
    /// of `owner` of which step 2 changes only Block's body. `owner` is [`TOP`], the design's
    /// own top component, or `other`, a component without bodies placed `others` times. Block
    /// is placed at each of `places`. With `on_part`, the second sketch is drawn over the part.
    /// Returns the slice and why steps were declined.
    fn with_a_visiting_step(
        theirs: Vec<(u32, Value)>,
        owner: &str,
        places: &[Placement3x4],
        others: usize,
        on_part: bool,
    ) -> (Model, Vec<&'static str>) {
        use crate::design_history::tests as design;
        let plate = design::extrude(1, Some(design::blind(3.0)), design::new_body());
        let (part, declined, _) =
            with_a_step_visiting(plate, theirs, owner, places, (others, false), on_part);
        (part, declined)
    }

    /// [`with_a_visiting_step`] after the step `plate` of Block's own, with what the report says
    /// of planes without a certain place. `others` is how often `other` is placed, and whether it
    /// holds a body.
    fn with_a_step_visiting(
        plate: Value,
        theirs: Vec<(u32, Value)>,
        owner: &str,
        places: &[Placement3x4],
        (others, with_body): (usize, bool),
        on_part: bool,
    ) -> (Model, Vec<&'static str>, Vec<String>) {
        use crate::design_history::tests as design;
        let numbers: Vec<u32> = theirs.iter().map(|(n, _)| *n).collect();
        let mut features = vec![design::feature(1, "Plate", plate)];
        features.extend(
            theirs
                .into_iter()
                .map(|(n, operation)| design::feature(n, "From above", operation)),
        );
        let mut model = component_histories(
            design::scopes(
                features,
                vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
                &[],
            ),
            "other",
            with_body,
            others.saturating_sub(1),
        );
        let mut typed = crate::ir_wire::to_value(&model.ir).unwrap();
        let body = typed["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == BLOCK)
            .unwrap()["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        // A square half as wide as the part, a quarter of it in from the part's low corner.
        if on_part {
            let range = |axis: &str| {
                typed["geometry"]["points"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|point| point["position"][axis].as_f64())
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                        (low.min(at), high.max(at))
                    })
            };
            let ((x, right), (y, back), (z, _)) = (range("x"), range("y"), range("z"));
            let width = (right - x).min(back - y);
            let sketch = typed["design"]["sketches"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|sketch| sketch["id"] == design::sketch_id(2))
                .unwrap();
            sketch["plane"]["resolved"]["origin"] =
                json!({"x": x + width / 4.0, "y": y + width / 4.0, "z": z});
            for entity in typed["design"]["sketch_entities"].as_array_mut().unwrap() {
                if entity["sketch"] != design::sketch_id(2) {
                    continue;
                }
                for end in ["start", "end"] {
                    for axis in ["u", "v"] {
                        let at = &mut entity["definition"]["value"]["value"][end][axis];
                        *at = json!(at.as_f64().unwrap() / 10.0 * width / 2.0);
                    }
                }
            }
            *model.ir = crate::test_products::read(&typed);
        }
        let mut document = placed_document(&model);
        let top = json!({"id": TOP, "bodies": [], "storage": {"kind": "file"}});
        document["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(top);
        for row in document["model"]["features"].as_array_mut().unwrap() {
            let id = row["id"].as_str().unwrap().to_owned();
            let theirs = numbers.iter().any(|n| {
                id == design::feature_id(*n)
                    || id
                        == crate::design_history::synthetic(
                            &design::feature_id(*n),
                            &design::sketch_id(2),
                        )
            });
            row["product_definition"] = json!(if theirs { owner } else { BLOCK });
        }
        let rows = document["model"]["occurrences"].as_array_mut().unwrap();
        let at = rows
            .iter()
            .position(|row| definition_key(row) == Some(BLOCK))
            .unwrap();
        let first = rows[at].clone();
        for (n, place) in places.iter().enumerate() {
            let mut row = first.clone();
            row["transform"] = json!(place);
            if n == 0 {
                rows[at] = row;
            } else {
                row["id"] = json!(format!("f3d:model:occurrence#{}", 100 + n));
                rows.push(row);
            }
        }
        // The stored states: the part after its own step, and after the one from above.
        let mut records = typed["geometry"].clone();
        records["bodies"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["id"] == body.as_str());
        let scope = typed["design"]["scopes"][0]["definition"].clone();
        let state = |name: &str, after: u32, base: Value| {
            json!({"id": name, "scope": scope, "status": "current",
                "of": {"kind": "state", "value": {"kind": "after",
                    "value": {"kind": "feature", "value": design::feature_id(after)}}},
                "content": {"base": base, "delta": {"records": records, "removed": [],
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [],
                    "poses": []}}})
        };
        let first_state = "test:design:evaluation#first";
        typed["design"]["evaluations"] = json!([
            state(first_state, 1, json!({"kind": "empty"})),
            state(
                "test:design:evaluation#second",
                2,
                json!({"kind": "evaluation", "value": first_state})
            ),
        ]);
        *model.ir = crate::test_products::read(&typed);
        let slices = slicing::Index::value(&document).unwrap();
        let part = slice(
            &model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition(BLOCK),
            "Block".to_owned(),
            true,
        )
        .unwrap();
        let declined = slices
            .declined
            .lock()
            .unwrap()
            .iter()
            .map(|(_, _, why)| *why)
            .collect();
        let unsure = slices.unsure.lock().unwrap().iter().cloned().collect();
        (part, declined, unsure)
    }

    fn design_feature_ids(ir: &cadmpeg_ir::CadIr) -> Vec<String> {
        ir.design
            .features
            .iter()
            .map(|feature| feature.id.as_str().to_owned())
            .collect()
    }

    /// The history with the visiting steps, after checking the part's own stays without them.
    fn visited(part: &Model) -> &cadmpeg_ir::CadIr {
        use crate::design_history::tests as design;
        let with = part
            .configuration_geometry
            .get(crate::WITH_VISITING_STEPS)
            .unwrap();
        // The part's own history holds the step, if at all, only as a refused one.
        let id = design::feature_id(2);
        let stated = |ir: &cadmpeg_ir::CadIr| {
            ir.design
                .features
                .iter()
                .find(|feature| feature.id.as_str() == id)
                .and_then(|feature| serde_json::to_value(&feature.definition).ok())
        };
        assert_ne!(stated(&part.ir), stated(with));
        with
    }

    fn sketch_plane(ir: &cadmpeg_ir::CadIr, n: u32) -> Value {
        use crate::design_history::tests as design;
        crate::ir_wire::to_value(ir).unwrap()["design"]["sketches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sketch| sketch["id"] == design::sketch_id(n))
            .unwrap()["plane"]["resolved"]
            .clone()
    }

    fn near_mm(value: &Value, expected: f64) -> bool {
        (value.as_f64().unwrap() - expected).abs() < 1e-9
    }

    /// The part [`Pasting`] steps are followed in beside Block.
    const PASTED_INTO: &str = "f3d:model:component#other";
    const CUBE: &str = "synthetic:cube:body#0";
    const PASTED: &str = "synthetic:pasted:body#0";

    /// The bodies a state holds, each a copy of the cube under a name, and the component each is
    /// in.
    type Owned<'a> = &'a [(&'a str, &'a str)];

    /// The steps of Block's timeline with the states after them. The last state is the design as
    /// it ends.
    struct Pasting<'a> {
        steps: Vec<Value>,
        states: &'a [(u32, Owned<'a>)],
    }

    impl Pasting<'_> {
        /// The slices of Block and of the other component, where they hold a body.
        fn slices(self) -> [Option<Model>; 2] {
            self.slices_at(30.0)
        }

        /// [`Self::slices`], with the other component `x` along X from Block.
        fn slices_at(self, x: f64) -> [Option<Model>; 2] {
            use crate::design_history::tests as design;
            let mut sketches = vec![design::square_sketch(1, 1)];
            let extrudes = |step: &Value| step["definition"]["operation"]["kind"] == "extrude";
            if let Some(at) = self.steps.iter().skip(1).position(extrudes) {
                let owner = u32::try_from(at).unwrap() + 2;
                sketches.push(design::square_sketch(3, owner));
            }
            let ir = design::scopes(self.steps, sketches, &[]);
            let mut model = component_histories(ir, "other", false, 0);
            let mut typed = crate::ir_wire::to_value(&model.ir).unwrap();
            typed["geometry"]["bodies"]
                .as_array_mut()
                .unwrap()
                .retain(|row| row["id"] == CUBE);
            let cube = typed["geometry"].to_string();
            let records = |held: Owned| {
                held.iter()
                    .map(|(name, _)| -> Value {
                        let own = format!("synthetic:{name}:");
                        serde_json::from_str(&cube.replace("synthetic:cube:", &own)).unwrap()
                    })
                    .reduce(|mut all, more| {
                        for (arena, rows) in more.as_object().unwrap() {
                            if let (Some(all), Some(rows)) =
                                (all[arena].as_array_mut(), rows.as_array())
                            {
                                all.extend(rows.iter().cloned());
                            }
                        }
                        all
                    })
                    .unwrap()
            };
            let scope = typed["design"]["scopes"][0]["definition"].clone();
            let states: Vec<Value> = self
                .states
                .iter()
                .map(|(after, held)| {
                    let owners: serde_json::Map<String, Value> = held
                        .iter()
                        .map(|(name, owner)| (format!("synthetic:{name}:body#0"), json!(owner)))
                        .collect();
                    json!({"id": format!("test:design:evaluation#{after}"), "scope": scope,
                        "status": "current", "of": {"kind": "state", "value": {"kind": "after",
                            "value": {"kind": "feature", "value": design::feature_id(*after)}}},
                        "content": {"base": {"kind": "empty"}, "delta": {
                            "records": records(held), "removed": [], "names": [],
                            "owners": owners, "members": {}, "instance_bodies": [],
                            "poses": []}}})
                })
                .collect();
            typed["design"]["evaluations"] = Value::Array(states);
            let (_, ends) = self.states.last().unwrap();
            typed["geometry"] = records(ends);
            let held_by = |part: &str| -> Vec<String> {
                ends.iter()
                    .filter(|(_, owner)| *owner == part)
                    .map(|(name, _)| format!("synthetic:{name}:body#0"))
                    .collect()
            };
            for row in typed["model"]["product_definitions"]
                .as_array_mut()
                .unwrap()
            {
                let part = row["id"].as_str().unwrap().to_owned();
                row["bodies"] = json!(held_by(&part));
            }
            let other = typed["model"]["occurrences"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["prototype"] == PASTED_INTO)
                .unwrap();
            assert_eq!(other["transform"][0][3], 30.0);
            other["transform"][0][3] = json!(x);
            // Only cadmpeg's Fusion steps are read as pastes.
            let text = typed
                .to_string()
                .replace("test:design:feature#", "f3d:design:feature#");
            *model.ir = crate::test_products::read(&serde_json::from_str(&text).unwrap());
            let document = placed_document(&model);
            let slices = slicing::Index::value(&document).unwrap();
            [BLOCK, PASTED_INTO].map(|part| {
                let bodies = held_by(part);
                let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
                let owner = HistoryOwner::Definition(part);
                (!bodies.is_empty()).then(|| {
                    slice(&model, &slices, &bodies, owner, "Part".to_owned(), true).unwrap()
                })
            })
        }
    }

    /// Block's first step, which makes its cube.
    fn block_step() -> Value {
        use crate::design_history::tests as design;
        let block = design::extrude(1, Some(design::blind(5.0)), design::new_body());
        design::feature(1, "Block", block)
    }

    /// The operation of step `n` in the design of `part`, and its projected row.
    fn step_in(part: &Model, n: u32) -> Option<(Value, Value)> {
        let id = format!("f3d:design:feature#{n}");
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let find = |rows: &Value| {
            rows.as_array()
                .into_iter()
                .flatten()
                .find(|row| row["id"] == id.as_str())
                .cloned()
        };
        let stated = find(&wire["design"]["features"])?;
        let row = find(&wire["model"]["features"]).unwrap_or_default();
        Some((stated["definition"]["operation"].clone(), row))
    }

    #[test]
    fn a_body_copied_into_another_component_goes_into_that_part_alone() {
        use crate::design_history::tests as design;
        // The step states no component, and Block's timeline lists it.
        let copy = json!({"kind": "extract", "value": {"source": body_pick(CUBE),
            "native_options": {}, "source_settings": {}}});
        let [from, to] = Pasting {
            steps: vec![block_step(), design::feature(2, "Paste", copy)],
            states: &[
                (1, &[("cube", BLOCK)][..]),
                (2, &[("cube", BLOCK), ("pasted", PASTED_INTO)][..]),
            ],
        }
        .slices()
        .map(Option::unwrap);
        assert!(step_in(&from, 1).is_some());
        assert_eq!(step_in(&from, 2), None);
        let (landed, _) = step_in(&to, 2).unwrap();
        assert_eq!(landed["kind"], "stored");
        assert_eq!(landed["value"]["bodies"], json!([PASTED]));
        for (part, body) in [(&from, CUBE), (&to, PASTED)] {
            let bodies: Vec<&str> = part
                .ir
                .geometry
                .bodies
                .iter()
                .map(|body| body.id.as_str())
                .collect();
            assert_eq!(bodies, [body]);
        }
    }

    #[test]
    fn a_paste_without_a_proven_source_is_a_stored_body_in_its_part() {
        use crate::design_history::tests as design;
        let paste = |resolved: bool| {
            let mut source = body_pick(CUBE);
            if !resolved {
                let pick = source["picks"]["value"][0].as_object_mut().unwrap();
                pick.remove("resolved");
            }
            let copy = json!({"kind": "extract", "value": {"source": source,
                "native_options": {}, "source_settings": {}}});
            design::feature(2, "Paste", copy)
        };
        let given = || design::feature(3, "Given", design::native("f3d:BodyToComponent"));
        let (cube, pasted) = (("cube", BLOCK), ("pasted", BLOCK));
        let before: Owned = &[cube];
        let after: Owned = &[cube, pasted];
        let states: &[(u32, Owned)] = &[(1, before), (2, after)];
        let operation = |steps: Vec<Value>| {
            let [part, _] = Pasting { steps, states }.slices();
            let (_, row) = step_in(&part.unwrap(), 2).unwrap();
            row["definition"]["value"].clone()
        };
        // Also where a later step can move a body: this one ends where the paste put it.
        for (steps, stored) in [
            (vec![block_step(), paste(false)], true),
            (vec![block_step(), paste(false), given()], true),
            (vec![block_step(), paste(true)], false),
        ] {
            let found = operation(steps);
            let value = &found["value"];
            if stored {
                assert_eq!(found["kind"], "base_feature", "{found}");
                assert_eq!(value["bodies"]["value"]["bodies"], json!([PASTED]));
                let why = value["unsourced"].as_str().unwrap();
                assert!(why.contains("source body is not resolved"), "{why}");
            } else {
                assert_eq!(found["kind"], "move_body", "{found}");
                assert_eq!(value["stored"], json!([PASTED]));
            }
        }
    }

    #[test]
    fn a_paste_whose_bodies_may_have_changed_component_is_not_a_stored_body() {
        use crate::design_history::tests as design;
        for (resolved, kind) in [(false, "native"), (true, "move_body")] {
            let mut source = body_pick(CUBE);
            if !resolved {
                let pick = source["picks"]["value"][0].as_object_mut().unwrap();
                pick.remove("resolved");
            }
            let copy = json!({"kind": "extract", "value": {"source": source,
                "native_options": {}, "source_settings": {}}});
            let remove = json!({"kind": "delete_bodies", "value": {"bodies": body_pick(PASTED),
                "retain": "delete_selected", "native_options": {}, "source_settings": {}}});
            let mut steps = vec![
                block_step(),
                design::feature(2, "Paste", copy),
                design::feature(3, "Remove", remove),
                design::feature(4, "Given", design::native("f3d:BodyToComponent")),
            ];
            for step in &mut steps {
                step["component"] = json!(BLOCK);
            }
            let cube = ("cube", BLOCK);
            // The design ends without the pasted body, so nothing shows whether it was moved.
            let [part, _] = Pasting {
                steps,
                states: &[
                    (1, &[cube][..]),
                    (2, &[cube, ("pasted", BLOCK)][..]),
                    (3, &[cube][..]),
                ],
            }
            .slices();
            let (_, row) = step_in(&part.unwrap(), 2).unwrap();
            let found = &row["definition"]["value"];
            assert_eq!(found["kind"], kind, "{row}");
            assert!(found["value"]["stored"].is_null(), "{row}");
        }
    }

    /// A step that pastes a body into the other component as stored geometry. With `source`,
    /// what it states of a source that goes.
    fn cut_step(source: Option<Value>) -> Value {
        use crate::design_history::tests as design;
        let mut paste = json!({"kind": "stored", "value": {"bodies": [PASTED],
            "tessellations": [], "origin": {"kind": "base"}, "native_options": {},
            "source_settings": {}}});
        if let Some(source) = source {
            paste["value"]["origin"] = json!({"kind": "linked", "source": source});
            paste["value"]["native_options"]["f3d:source_removed"] =
                json!({"kind": "bool", "value": {"kind": "literal", "value": true}});
        }
        let mut paste = design::feature(2, "Paste", paste);
        paste["component"] = json!(PASTED_INTO);
        paste
    }

    #[test]
    fn a_cut_body_leaves_its_part_and_is_a_stored_body_where_it_lands() {
        let gone = "synthetic:gone:body#0";
        let unread = json!({"at": {"kind": "input"}, "picks": {"kind": "unread"}});
        let before: Owned = &[("cube", BLOCK), ("gone", BLOCK)];
        let moved: Owned = &[("cube", BLOCK), ("pasted", PASTED_INTO)];
        let copied: Owned = &[("cube", BLOCK), ("gone", BLOCK), ("pasted", PASTED_INTO)];
        for (source, after, leaves, lands) in [
            (Some(body_pick(gone)), moved, true, true),
            // The states alone show that the body goes, and that none does.
            (None, moved, true, true),
            (None, copied, false, true),
            // Neither the step nor the states say which body goes: Block is not stopped for it.
            (Some(unread), copied, false, false),
        ] {
            let steps = vec![block_step(), cut_step(source)];
            let states = &[(1, before), (2, after)];
            let [from, to] = Pasting { steps, states }.slices().map(Option::unwrap);
            // The history of the part it leaves stops there, so its final shape stands.
            let left = step_in(&from, 2).map(|(operation, _)| operation.to_string());
            let named = left.as_ref().is_some_and(|left| {
                left.contains("dutchman:validation-refused") && left.contains("of this part into")
            });
            assert_eq!((left.is_some(), named), (leaves, leaves), "{left:?}");
            let (landed, _) = step_in(&to, 2).unwrap();
            let stored = landed["kind"] == "stored" && landed["value"]["origin"]["kind"] == "base";
            assert_eq!(stored, lands, "{landed}");
            assert!(!landed.to_string().contains(gone), "{landed}");
        }
    }

    #[test]
    fn a_copy_stays_a_copy_in_a_part_whose_source_goes_later() {
        use crate::design_history::tests as design;
        let theirs = |n: u32, name: &str, operation: Value| {
            let mut step = design::feature(n, name, operation);
            step["component"] = json!(PASTED_INTO);
            step
        };
        let source = "synthetic:source:body#0";
        let made = design::extrude(3, Some(design::blind(5.0)), design::new_body());
        let copy = json!({"kind": "extract", "value": {"source": body_pick(source),
            "native_options": {}, "source_settings": {}}});
        let remove = json!({"kind": "delete_bodies", "value": {"bodies": body_pick(source),
            "retain": "delete_selected", "native_options": {}, "source_settings": {}}});
        // The part ends with the copy alone, so nothing in its slice says whose the source was.
        // Block's cube has the same coordinates in its own component.
        let [cube, first] = [("cube", BLOCK), ("source", PASTED_INTO)];
        let second = ("pasted", PASTED_INTO);
        let [_, part] = Pasting {
            steps: vec![
                block_step(),
                theirs(2, "Source", made),
                theirs(3, "Copy", copy),
                theirs(4, "Remove", remove),
            ],
            states: &[
                (1, &[cube][..]),
                (2, &[cube, first][..]),
                (3, &[cube, first, second][..]),
                (4, &[cube, second][..]),
            ],
        }
        .slices();
        let (_, row) = step_in(&part.unwrap(), 3).unwrap();
        let operation = &row["definition"]["value"];
        assert_eq!(operation["kind"], "move_body", "{row}");
        let copied = &operation["value"]["bodies"]["value"]["bodies"];
        assert_eq!(copied, &json!([source]));
    }

    /// Steps of Block: the cube, a pasted component, and `later`.
    fn with_a_pasted_component(later: Vec<Value>) -> Vec<Value> {
        use crate::design_history::tests as design;
        let mut steps = vec![
            block_step(),
            design::feature(2, "Paste", design::native("f3d:CopyPaste")),
        ];
        for step in &mut steps {
            step["component"] = json!(BLOCK);
        }
        steps.extend(later);
        steps
    }

    /// Whether the pasted component stops the history of `part`.
    fn paste_stops(part: &Model) -> bool {
        let (operation, row) = step_in(part, 2).unwrap();
        let kind = &operation["value"]["kind"];
        let refused = kind == "dutchman:validation-refused";
        assert!(refused || kind == "f3d:CopyPaste", "{operation}");
        let reason = &row["definition"]["value"]["value"]["projection_reason"];
        assert_eq!(refused, reason.is_string(), "{row}");
        refused
    }

    #[test]
    fn a_pasted_component_stops_only_the_part_whose_bodies_it_changes() {
        for (owner, stops) in [(BLOCK, true), (PASTED_INTO, false)] {
            let [block, _] = Pasting {
                steps: with_a_pasted_component(Vec::new()),
                states: &[
                    (1, &[("cube", BLOCK)][..]),
                    (2, &[("cube", BLOCK), ("pasted", owner)][..]),
                ],
            }
            .slices();
            assert_eq!(paste_stops(&block.unwrap()), stops, "{owner}");
        }
    }

    #[test]
    fn an_extrude_to_a_pasted_component_stops_at_itself_and_not_at_the_paste() {
        use crate::design_history::tests as design;
        for (x, refused) in [(30.0, true), (0.0, false)] {
            let cube = cadmpeg_ir::examples::unit_cube().unwrap();
            let face = cube.geometry.faces[0].id.as_str();
            let face = face.replace("synthetic:cube:", "synthetic:pasted:");
            let target = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
                "target": {"kind": "native", "value": {}},
                "native": {"codec": "f3d", "value": {"kind": "integers", "value": [9]}},
                "resolved": [{"kind": "face", "value": face}]}]}});
            let span = json!({"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "to_geometry", "value": {"target": target}}});
            let up_to = design::extrude(3, Some(span), design::new_body());
            let mut up_to = design::feature(3, "Up to", up_to);
            up_to["component"] = json!(BLOCK);
            let held: Owned = &[("cube", BLOCK), ("pasted", PASTED_INTO)];
            let [block, _] = Pasting {
                steps: with_a_pasted_component(vec![up_to]),
                states: &[(1, &[("cube", BLOCK)][..]), (2, held), (3, held)],
            }
            .slices_at(x);
            let block = block.unwrap();
            assert!(!paste_stops(&block), "{x}");
            let (operation, _) = step_in(&block, 3).unwrap();
            let text = operation.to_string();
            assert_eq!(text.contains("of a pasted component"), refused, "{text}");
            // In the same place the step is read as it was, against the face it names.
            assert_eq!(operation["kind"] == "extrude", !refused, "{text}");
        }
    }

    #[test]
    fn a_pasted_component_does_not_seem_to_make_a_body_that_a_later_step_picks() {
        use crate::design_history::tests as design;
        // The other component makes a body after the paste, and Block picks it. No state is
        // stored after the paste, so in Block's slice the next one stands there.
        let made = design::extrude(3, Some(design::blind(5.0)), design::new_body());
        let mut made = design::feature(3, "Other", made);
        made["component"] = json!(PASTED_INTO);
        let picks = json!({"kind": "delete_bodies", "value": {"bodies": body_pick(PASTED),
            "retain": "delete_selected", "native_options": {}, "source_settings": {}}});
        let mut picks = design::feature(4, "Pick", picks);
        picks["component"] = json!(BLOCK);
        let held: Owned = &[("cube", BLOCK), ("pasted", PASTED_INTO)];
        let [block, _] = Pasting {
            steps: with_a_pasted_component(vec![made, picks]),
            states: &[(1, &[("cube", BLOCK)][..]), (3, held), (4, held)],
        }
        .slices();
        let block = block.unwrap();
        assert!(step_in(&block, 4).is_some());
        assert_eq!(step_in(&block, 3), None);
        assert!(!paste_stops(&block));
    }

    #[test]
    fn a_cut_from_the_top_component_goes_into_a_moved_and_turned_part() {
        use crate::design_history::tests as design;
        let cut = design::extrude(2, Some(design::blind(1.0)), design::cut());
        let (part, declined) = with_a_visiting_step(vec![(2, cut)], TOP, &[TURNED], 1, false);
        assert!(declined.is_empty(), "{declined:?}");
        let with = visited(&part);
        let ids = design_feature_ids(with);
        let at = |id: &str| ids.iter().position(|row| row == id);
        assert!(
            at(&design::feature_id(1)) < at(&design::feature_id(2)),
            "{ids:?}"
        );
        // The sketch stood at the top's origin along x: the part sees it turned back.
        let plane = sketch_plane(with, 2);
        assert!(near_mm(&plane["origin"]["x"], 0.0), "{plane}");
        assert!(near_mm(&plane["origin"]["y"], 8.0), "{plane}");
        assert!(near_mm(&plane["x_axis"]["y"], -1.0), "{plane}");
    }

    #[test]
    fn a_visiting_step_with_an_uncertain_plane_is_named_when_it_joins_the_part() {
        use crate::design_history::tests as design;
        let pick = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
            {"target": {"kind": "datum", "value": {"feature": design::feature_id(5)}}}]}});
        let plane = design::construction(json!({"origin": design::xyz([0.0, 0.0, 5.0]),
            "normal": design::xyz([0.0, 0.0, 1.0]), "x_axis": design::xyz([1.0, 0.0, 0.0])}));
        let mut limit = plane.clone();
        limit["inputs"] = json!([{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": pick}}]);
        let to =
            |end: Value| json!({"kind": "between", "start": {"kind": "at_origin"}, "end": end});
        // Block's own step needs the plane of the other component, so the part has it. The two
        // stand at one place, and the other has a body, so its step isn't simply Block's.
        let plate = design::extrude(
            1,
            Some(to(
                json!({"kind": "to_geometry", "value": {"target": pick}}),
            )),
            design::new_body(),
        );
        let cut = design::extrude(
            2,
            Some(to(json!({"kind": "to_plane", "value": limit}))),
            design::cut(),
        );
        let datum = design::datum(5, "Plane", "plane", plane)["definition"]["operation"].clone();
        let mut there = IDENTITY;
        there[0][3] = 30.0;
        for captured in [false, true] {
            let mut theirs = vec![(5, datum.clone()), (2, cut.clone())];
            if captured {
                theirs.push((3, design::native("f3d:Position")));
            }
            let (part, declined, unsure) = with_a_step_visiting(
                plate.clone(),
                theirs,
                "f3d:model:component#other",
                &[there],
                (1, true),
                false,
            );
            assert!(declined.is_empty(), "{declined:?}");
            visited(&part);
            let named = unsure.iter().any(|note| note.contains("From above"));
            assert_eq!(named, captured, "{unsure:?}");
        }
    }

    #[test]
    fn a_cut_from_the_top_component_leaves_the_parts_own_sketch_where_it_is() {
        use crate::design_history::tests as design;
        // The part stood at (5, 0) when the top component's cut took its sketch.
        let mut wire = json!({"design": {"features": [design::feature(
            2,
            "Cut",
            design::extrude(1, Some(design::blind(1.0)), design::cut()),
        )]}});
        pick_from_root(&mut wire, 2, [5.0, 0.0, 0.0], 0);
        let cut = operation(&mut wire, 2).clone();
        let (part, declined) = with_a_visiting_step(vec![(2, cut)], TOP, &[TURNED], 1, false);
        assert!(declined.is_empty(), "{declined:?}");
        let with = visited(&part);
        assert_eq!(sketch_plane(with, 1), sketch_plane(&part.ir, 1));
        let steps = serde_json::to_string(&with.design.features).unwrap();
        assert!(!steps.contains("ProfilePlacement"), "{steps}");
    }

    #[test]
    fn a_fillet_from_the_top_component_goes_into_a_moved_and_turned_part() {
        use crate::design_history::tests as design;
        let fillet = json!({"kind":"fillet","value":{
            "sets": [{
                "kind": "edges",
                "edges": {"at":{"kind":"input"},"picks":{"kind":"named","value":[
                    {"target":{"kind":"entity","value":{"kind":"generated","value":{
                        "kind":"edge","feature":design::feature_id(1)}}}}
                ]}},
                "section": {"size":{"kind":"radius","value":{"kind":"literal","value":0.5}}},
                "hold": [null, null]
            }],
            "controls": {"corners":[],"limits":[],"transitions":[]},
            "native_options":{}, "source_settings":{}
        }});
        let (part, declined) = with_a_visiting_step(vec![(2, fillet)], TOP, &[TURNED], 1, false);
        assert!(declined.is_empty(), "{declined:?}");
        // A fillet states nothing in its component's coordinates, so the turned part takes it
        // into its own history, with no second history of visiting steps beside it.
        let ids = design_feature_ids(&part.ir);
        let at = |n: u32| ids.iter().position(|id| *id == design::feature_id(n));
        assert!(at(1) < at(2), "{ids:?}");
        let step = part
            .ir
            .design
            .features
            .iter()
            .find(|feature| feature.id.as_str() == design::feature_id(2))
            .unwrap();
        let step = serde_json::to_value(&step.definition).unwrap();
        assert_eq!(step["operation"]["kind"], "fillet", "{step}");
        assert!(!part
            .configuration_geometry
            .contains_key(crate::WITH_VISITING_STEPS));
    }

    #[test]
    fn steps_on_the_body_of_a_base_feature_follow_it_into_its_part() {
        use crate::design_history::tests as design;
        const OTHER: &str = "f3d:model:component#other";
        let fillet = || {
            json!({"kind":"fillet","value":{
                "sets": [{
                    "kind": "edges",
                    "edges": {"at":{"kind":"input"},"picks":{"kind":"named","value":[
                        {"target":{"kind":"native","value":{}},
                         "native":{"codec":"f3d","value":{"kind":"integers","value":[7]}}}
                    ]}},
                    "section": {"size":{"kind":"radius","value":{"kind":"literal","value":0.5}}},
                    "hold": [null, null]
                }],
                "controls": {"corners":[],"limits":[],"transitions":[]},
                "native_options":{}, "source_settings":{}
            }})
        };
        // Other's timeline lists a base feature, whose body Block holds, and then `theirs`, all
        // of them without a component. The steps `on_block` change Block's body, the others the
        // body of Other. Returns both parts.
        let parts = |theirs: Vec<(u32, Value)>, on_block: &[u32]| {
            let body = "synthetic:cube:body#0";
            let base = json!({"kind":"stored","value":{
                "bodies":[body],"tessellations":[],"origin":{"kind":"base"},
                "native_options":{},"source_settings":{}}});
            let last = theirs.iter().map(|(n, _)| *n).max().unwrap();
            let drawn = theirs
                .iter()
                .find(|(_, operation)| operation["kind"] == "extrude")
                .map(|(n, _)| *n)
                .unwrap();
            let mut features = vec![design::feature(1, "Carried in", base)];
            features.extend(
                theirs
                    .into_iter()
                    .map(|(n, operation)| design::feature(n, "Listed", operation)),
            );
            let mut model = component_histories(
                design::scopes(features, vec![design::square_sketch(1, drawn)], &[]),
                "other",
                true,
                0,
            );
            let mut typed = crate::ir_wire::to_value(&model.ir).unwrap();
            typed["design"]["scopes"][0]["definition"] = json!(OTHER);
            for feature in typed["design"]["features"].as_array_mut().unwrap() {
                feature.as_object_mut().unwrap().remove("component");
            }
            *model.ir = crate::test_products::read(&typed);
            let mut document = placed_document(&model);
            for row in document["model"]["features"].as_array_mut().unwrap() {
                let base = row["id"] == design::feature_id(1);
                row["product_definition"] = json!(if base { BLOCK } else { OTHER });
            }
            let copy = "synthetic:copy:body#copy";
            let evaluation = |n: u32| format!("test:design:evaluation#after-{n}");
            let states: Vec<Value> = (1..=last)
                .map(|n| {
                    let changed = if n == 1 || on_block.contains(&n) {
                        body
                    } else {
                        copy
                    };
                    let mut records = typed["geometry"].clone();
                    records["bodies"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|row| row["id"] == changed);
                    if changed == copy {
                        for (arena, rows) in records.as_object_mut().unwrap() {
                            if arena != "bodies" && rows.is_array() {
                                *rows = json!([]);
                            }
                        }
                    }
                    let base = if n == 1 {
                        json!({"kind": "empty"})
                    } else {
                        json!({"kind": "evaluation", "value": evaluation(n - 1)})
                    };
                    json!({"id": evaluation(n), "scope": OTHER, "status": "current",
                        "of": {"kind": "state", "value": {"kind": "after",
                            "value": {"kind": "feature", "value": design::feature_id(n)}}},
                        "content": {"base": base, "delta": {"records": records, "removed": [],
                            "names": [], "owners": {}, "members": {}, "instance_bodies": [],
                            "poses": []}}})
                })
                .collect();
            typed["design"]["evaluations"] = json!(states);
            *model.ir = crate::test_products::read(&typed);
            let slices = slicing::Index::value(&document).unwrap();
            [(BLOCK, body), (OTHER, copy)].map(|(definition, body)| {
                slice(
                    &model,
                    &slices,
                    &[body],
                    HistoryOwner::Definition(definition),
                    "Part".to_owned(),
                    true,
                )
                .unwrap()
            })
        };
        let extrude = || design::extrude(1, Some(design::blind(2.0)), design::new_body());
        let has =
            |part: &Model, n: u32| design_feature_ids(&part.ir).contains(&design::feature_id(n));

        let [block, other] = parts(vec![(2, fillet()), (3, extrude())], &[2]);
        assert!(has(&block, 2));
        assert_eq!(refusal(&block, &design::feature_id(2)), None);
        assert!(!has(&other, 2), "Other has no such body");
        assert!(has(&other, 3) && !has(&block, 3));
        let owner = block
            .ir
            .design
            .features
            .iter()
            .find(|feature| feature.id.as_str() == design::feature_id(2))
            .and_then(|feature| feature.component.as_ref());
        assert_eq!(owner.map(|id| id.as_str()), Some(BLOCK));

        // A step in between that draws in Other's coordinates isn't Block's to repeat, so the
        // fillet after it doesn't work on the body Block has.
        let [block, _] = parts(vec![(2, extrude()), (3, fillet())], &[2, 3]);
        assert!(refusal(&block, &design::feature_id(2)).is_some());
        assert!(refusal(&block, &design::feature_id(3)).is_some());
    }

    #[test]
    fn a_part_placed_twice_takes_a_cut_only_when_one_placement_fits_its_sketch() {
        use crate::design_history::tests as design;
        let step = || design::extrude(2, Some(design::blind(1.0)), design::new_body());
        let far = |x: f64| {
            let mut place = IDENTITY;
            place[0][3] = x;
            place
        };
        let (part, declined) =
            with_a_visiting_step(vec![(2, step())], TOP, &[IDENTITY, far(4000.0)], 1, true);
        // The square lies on the part where the first placement stands, and nowhere near it
        // from the other.
        assert!(declined.is_empty(), "{declined:?}");
        visited(&part);
        let (part, declined) =
            with_a_visiting_step(vec![(2, step())], TOP, &[far(2000.0), far(4000.0)], 1, true);
        assert!(!part
            .configuration_geometry
            .contains_key(crate::WITH_VISITING_STEPS));
        assert!(
            declined.iter().any(|why| why.contains("more than once")),
            "{declined:?}"
        );
    }

    #[test]
    fn a_sketch_a_step_of_the_top_component_shares_is_copied_into_the_part() {
        use crate::design_history::tests as design;
        let cut = design::extrude(2, Some(design::blind(1.0)), design::cut());
        let boss = design::extrude(2, Some(design::blind(2.0)), design::new_body());
        let (part, declined) =
            with_a_visiting_step(vec![(2, cut), (3, boss)], TOP, &[TURNED], 1, false);
        assert!(declined.is_empty(), "{declined:?}");
        let ids = design_feature_ids(visited(&part));
        assert!(ids.contains(&design::feature_id(2)), "{ids:?}");
        assert!(!ids.contains(&design::feature_id(3)), "{ids:?}");
    }

    #[test]
    fn a_step_of_a_component_without_one_place_stays_out() {
        use crate::design_history::tests as design;
        let cut = design::extrude(2, Some(design::blind(1.0)), design::cut());
        let (part, declined) = with_a_visiting_step(
            vec![(2, cut)],
            "f3d:model:component#other",
            &[IDENTITY],
            2,
            false,
        );
        assert!(!part
            .configuration_geometry
            .contains_key(crate::WITH_VISITING_STEPS));
        assert!(
            declined.iter().any(|why| why.contains("no one place")),
            "{declined:?}"
        );
    }

    /// `model` with its first placements turned and moved, as a Fusion design, so that what a
    /// part leaves out can be named.
    fn placed_at(model: Model, placements: &[Value]) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["source"] = json!({"identity":{"kind":"unclassified","format":"f3d"},"attributes":{}});
        for (key, placement) in placements.iter().enumerate() {
            let id = format!("f3d:model:occurrence#{key}");
            wire["model"]["occurrences"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == id.as_str())
                .unwrap()["transform"] = placement.clone();
        }
        Model {
            ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
            ..model
        }
    }

    /// Component `Block` splits its body by a plane it does not own: one of component `Layout`,
    /// or of the design's root. Block is turned a quarter around x and stands at x = 25, Layout
    /// is turned a quarter around z and stands at x = 30. The plane is x = 5 in the coordinates
    /// of its owner. `position` is where Block's history captures a position, if it does.
    fn split_by_another_plane(of_root: bool, extra: usize, position: Option<&str>) -> Model {
        use crate::design_history::tests as design;
        let pick = |target: Value| {
            json!({"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [{"target": target}]}})
        };
        let split = json!({"kind": "split", "value": {
            "mode": {"kind": "by_tools",
                "targets": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
                    {"target": {"kind": "native", "value": {}}}]}},
                "tools": {"kind": "plane", "inputs": [{
                    "role": {"subject": "whole", "relation": {"kind": "coincident"}},
                    "reference": {"kind": "picks", "value": pick(
                        json!({"kind": "datum", "value": {"feature": design::feature_id(2)}}))}}],
                    "after": [], "resolved_in": {}},
                "kept": {"kind": "all", "value": {"form": "bodies"}}},
            "native_options": {}, "source_settings": {}}});
        let plane = |n: u32| {
            design::datum(
                n,
                "Plane",
                "plane",
                design::construction(json!({"origin": design::xyz([5.0, 0.0, 0.0]),
                    "normal": design::xyz([1.0, 0.0, 0.0]),
                    "x_axis": design::xyz([0.0, 1.0, 0.0])})),
            )
        };
        let captured = || design::feature(3, "Position", design::native("f3d:Position"));
        let mut features = vec![design::feature(1, "Split", split), plane(2)];
        match position {
            Some("before") => features.insert(0, captured()),
            Some(_) => features.push(captured()),
            None => {}
        }
        // The third scope is the root's, so the root's plane needs a step in the second.
        let others: &[&[u32]] = if of_root {
            features.push(plane(4));
            &[&[4], &[2]]
        } else {
            &[&[2]]
        };
        let model = component_histories(
            design::scopes(features, vec![], others),
            "layout",
            false,
            extra,
        );
        placed_at(
            model,
            &[
                json!([
                    [1.0, 0.0, 0.0, 25.0],
                    [0.0, 0.0, -1.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0]
                ]),
                json!([
                    [0.0, -1.0, 0.0, 30.0],
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0]
                ]),
            ],
        )
    }

    /// The document of the part `Block`, and what the conversion reports.
    fn block_of(model: &Model) -> (Value, Report) {
        block_of_with_threads(model, 1)
    }

    fn block_of_with_threads(model: &Model, threads: usize) -> (Value, Report) {
        let mut report = Report::default();
        let (assembly, _) = local_components_with_threads(
            model,
            &BTreeMap::new(),
            threads,
            crate::PartPositions::Smart,
            &mut report,
        )
        .unwrap()
        .unwrap();
        let block = assembly
            .parts
            .iter()
            .find(|part| part.name == "Block")
            .unwrap();
        (crate::ir_wire::to_value(&block.ir).unwrap(), report)
    }

    /// The row with `id` in one of the document's lists.
    fn row_of<'a>(rows: &'a Value, id: &str) -> Option<&'a Value> {
        rows.as_array()
            .into_iter()
            .flatten()
            .find(|row| row["id"] == id)
    }

    #[test]
    fn a_split_takes_over_the_plane_of_another_component_at_its_place() {
        use crate::design_history::tests as design;
        for (of_root, origin, normal, x_axis) in [
            (false, [5.0, 0.0, -5.0], [0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]),
            (true, [-20.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ] {
            // A position captured before the split has no effect on it.
            for position in [None, Some("before")] {
                let (wire, _) = block_of(&split_by_another_plane(of_root, 0, position));
                let plane = row_of(&wire["design"]["features"], &design::feature_id(2))
                    .expect("the plane is taken over");
                assert_eq!(plane["component"], "f3d:model:component#block");
                let construction = &plane["definition"]["operation"]["value"]["element"]["value"];
                for (key, expected) in [("origin", origin), ("normal", normal), ("x_axis", x_axis)]
                {
                    for (axis, expected) in ["x", "y", "z"].into_iter().zip(expected) {
                        let found = construction["resolved"][key][axis].as_f64().unwrap();
                        assert!(
                            (found - expected).abs() < 1e-9,
                            "root {of_root}: {key} {construction}"
                        );
                    }
                }
                let split = &row_of(&wire["model"]["features"], &design::feature_id(1)).unwrap()
                    ["definition"]["value"];
                assert_eq!(split["kind"], "split_body", "{split}");
                assert_eq!(
                    split["value"]["tool"]["value"]["plane"],
                    design::feature_id(2)
                );
            }
        }
    }

    #[test]
    fn a_split_takes_over_a_plane_whose_pick_names_the_component() {
        use crate::design_history::tests as design;
        // Block is occurrence 0 and Layout 1. The pick names both, or Layout's alone.
        let named = [
            json!({"kind": "in_context", "value": {
                "assembly": {"definition": "synthetic:fixture:definition#file"},
                "own": path_to(0), "target": path_to(1)}}),
            json!({"kind": "occurrence", "value": path_to(1)}),
        ];
        let split = |extra: usize, context: Option<&Value>| {
            let mut model = split_by_another_plane(false, extra, None);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let rows = wire["design"]["features"].as_array_mut().unwrap();
            let id = design::feature_id(1);
            let step = rows.iter_mut().find(|row| row["id"] == id).unwrap();
            let tools = &mut step["definition"]["operation"]["value"]["mode"]["tools"];
            let pick = &mut tools["inputs"][0]["reference"]["value"]["picks"]["value"][0];
            if let Some(context) = context {
                pick["context"] = context.clone();
            }
            model.ir = crate::ir_wire::from_value(wire).unwrap().into();
            let (wire, _) = block_of(&model);
            let plane = row_of(&wire["design"]["features"], &design::feature_id(2)).cloned();
            let step = row_of(&wire["model"]["features"], &id).unwrap();
            (plane, step["definition"]["value"].clone())
        };
        let (plane, step) = split(0, None);
        assert_eq!(step["kind"], "split_body", "{step}");
        for context in &named {
            assert_eq!(split(0, Some(context)), (plane.clone(), step.clone()));
            // Nothing says which copy of Layout the part should take the plane from.
            let (plane, step) = split(1, Some(context));
            assert!(plane.is_none());
            assert_eq!(step["kind"], "native", "{step}");
        }
    }

    #[test]
    fn a_plane_without_one_proven_place_is_not_taken_over() {
        use crate::design_history::tests as design;
        for (extra, position, why) in [
            (1, None, "placed more than once"),
            (0, Some("after"), "can have moved after this step"),
        ] {
            let (wire, _) = block_of(&split_by_another_plane(false, extra, position));
            assert!(row_of(&wire["design"]["features"], &design::feature_id(2)).is_none());
            let split = &row_of(&wire["model"]["features"], &design::feature_id(1)).unwrap()
                ["definition"]["value"];
            assert_eq!(split["kind"], "native", "{split}");
            let reason = split["value"]["projection_reason"].as_str().unwrap();
            assert!(reason.contains(why), "{reason}");
        }
    }

    #[test]
    fn a_plane_of_a_component_shown_elsewhere_than_stored_goes_there_and_is_named() {
        use crate::design_history::tests as design;
        // The plane x = 5 of Layout, which the source stores at x = 30.
        for (shown, unsure) in [(30.0, false), (50.0, true)] {
            let mut there = IDENTITY;
            there[0][3] = 30.0;
            let (model, _) = up_to_a_plane(false, &json!(there), false, false);
            let model = with_displayed(&model, &[(1, shown)]);
            let plane = limit_of(&model).unwrap();
            assert!(near_mm(&plane["origin"]["x"], shown + 5.0), "{plane}");
            assert_eq!(unsure_of_a_plane(&model), unsure, "{shown}");
        }
        // A plane the part takes over, whose component is shown turned back. Block is at x = 25.
        let split = split_by_another_plane(false, 0, None);
        assert!(!unsure_of_a_plane(&split));
        let split = with_displayed(&split, &[(1, 50.0)]);
        let (wire, _) = block_of(&split);
        let plane = row_of(&wire["design"]["features"], &design::feature_id(2)).unwrap();
        let construction = &plane["definition"]["operation"]["value"]["element"]["value"];
        let x = &construction["resolved"]["origin"]["x"];
        assert!(near_mm(x, 30.0), "{construction}");
        assert!(unsure_of_a_plane(&split));
    }

    /// Component `Block` extrudes a square of its own up to a plane it states solved: one of
    /// component `Layout`, or its own. The plane is x = 5 in the coordinates of its owner, or a
    /// flat face of the part's body with `on_face`, and then the state after the step is stored.
    /// Block stands at the origin, Layout at `there`. With `later`, Block's history captures a
    /// position after the step.
    fn up_to_a_plane(own: bool, there: &Value, later: bool, on_face: bool) -> (Model, Value) {
        let later = later.then(|| crate::design_history::tests::native("f3d:Position"));
        at_a_plane(own, there, later, on_face, up_to)
    }

    fn up_to(limit: Value) -> Value {
        crate::design_history::tests::extrude(
            1,
            Some(json!({"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "to_plane", "value": limit}})),
            crate::design_history::tests::new_body(),
        )
    }

    /// A joint between two occurrences.
    fn joining(first: &str, second: &str) -> Value {
        let side = |id: &str| {
            json!({"kind": "frame", "after": [], "resolved_in": {}, "inputs": [{"reference":
                {"kind": "picks", "value": {"at": {"kind": "current"}, "picks": {"kind": "named",
                    "value": [{"target": {"kind": "component"}, "context": {"kind": "occurrence",
                        "value": [{"occurrence": {"kind": "occurrence", "value": id}}]}}]}}}}]})
        };
        json!({"kind": "joint", "value": {"connectors": [side(first), side(second)],
            "kind": {"kind": "parallel"}, "native_options": {}, "source_settings": {}}})
    }

    /// [`up_to_a_plane`] with the step `operation` makes of the solved plane, and with `later` as
    /// the step after it.
    fn at_a_plane(
        own: bool,
        there: &Value,
        later: Option<Value>,
        on_face: bool,
        operation: impl FnOnce(Value) -> Value,
    ) -> (Model, Value) {
        use crate::design_history::tests as design;
        let plane = |origin: Value, normal: Value, x_axis: Value| json!({"origin": origin, "normal": normal, "x_axis": x_axis});
        let axis = design::xyz;
        let resolved = plane(
            axis([5.0, 0.0, 0.0]),
            axis([1.0, 0.0, 0.0]),
            axis([0.0, 1.0, 0.0]),
        );
        let resolved = if on_face {
            let cube = cadmpeg_ir::examples::unit_cube().unwrap();
            let surface = cube
                .geometry
                .surfaces
                .iter()
                .map(|surface| serde_json::to_value(&surface.geometry).unwrap()["value"].clone())
                .find(|surface| {
                    surface["kind"] == "plane"
                        && surface["normal"]["x"].as_f64().unwrap().abs() > 0.5
                })
                .unwrap();
            plane(
                surface["origin"].clone(),
                surface["normal"].clone(),
                axis([0.0, 1.0, 0.0]),
            )
        } else {
            resolved
        };
        let mut limit = design::construction(resolved.clone());
        limit["inputs"] = json!([{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [{"target":
                    {"kind": "datum", "value": {"feature": design::feature_id(2)}}}]}}}}]);
        // The sketch is square to x, 3 mm before the cube.
        let mut sketch = design::square_sketch(1, 1);
        for (key, value) in [
            ("origin", [-3.0, 0.0, 0.0]),
            ("x_axis", [0.0, 1.0, 0.0]),
            ("y_axis", [0.0, 0.0, 1.0]),
            ("z_axis", [1.0, 0.0, 0.0]),
        ] {
            sketch.0["plane"]["resolved"][key] = axis(value);
        }
        let mut features = vec![
            design::datum(2, "Plane", "plane", design::construction(resolved.clone())),
            design::feature(1, "Block", operation(limit)),
        ];
        if let Some(later) = later {
            features.push(design::feature(3, "Later", later));
        }
        features.push(design::datum(
            4,
            "Other plane",
            "plane",
            design::construction(resolved.clone()),
        ));
        let others: &[u32] = if own { &[4] } else { &[2, 4] };
        let model = component_histories(
            design::two_scopes(features, vec![sketch], others),
            "layout",
            false,
            0,
        );
        let mut model = placed_at(model, &[json!(IDENTITY), there.clone()]);
        if on_face {
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let mut records = wire["geometry"].clone();
            records["bodies"]
                .as_array_mut()
                .unwrap()
                .retain(|row| row["id"] == "synthetic:cube:body#0");
            wire["design"]["evaluations"] = json!([{"id": "test:design:evaluation#after-1",
                "scope": wire["design"]["scopes"][0]["definition"], "status": "current",
                "of": {"kind": "state", "value": {"kind": "after",
                    "value": {"kind": "feature", "value": design::feature_id(1)}}},
                "content": {"base": {"kind": "empty"}, "delta": {"records": records,
                    "removed": [], "names": [], "owners": {}, "members": {},
                    "instance_bodies": [], "poses": []}}}]);
            model.ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
        }
        (model, resolved)
    }

    /// The solved plane the extrude of [`up_to_a_plane`] ends at in the part, or why it stops.
    fn limit_of(model: &Model) -> Result<Value, String> {
        use crate::design_history::tests as design;
        let (wire, _) = block_of(model);
        let step = row_of(&wire["design"]["features"], &design::feature_id(1)).unwrap();
        let operation = &step["definition"]["operation"];
        for at in [
            "/value/span/end/value",
            "/value/origin/value",
            "/value/layout/value/plane",
        ] {
            if let Some(plane) = operation
                .pointer(at)
                .and_then(|limit| limit.get("resolved"))
            {
                return Ok(plane.clone());
            }
        }
        Err(
            operation["value"]["source_settings"]["dutchman:validation_reason"]["value"]["value"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    #[test]
    fn a_solved_plane_of_another_component_moves_into_the_part() {
        let shifted = json!([
            [1.0, 0.0, 0.0, 30.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ]);
        for (there, origin, normal, x_axis) in [
            (&shifted, [35.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            (
                &json!(TURNED),
                [8.0, 5.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.0],
            ),
        ] {
            let (model, _) = up_to_a_plane(false, there, false, false);
            let plane = limit_of(&model).unwrap();
            for (key, expected) in [("origin", origin), ("normal", normal), ("x_axis", x_axis)] {
                for (axis, expected) in ["x", "y", "z"].into_iter().zip(expected) {
                    assert!(near_mm(&plane[key][axis], expected), "{there} {plane}");
                }
            }
            // The part's own plane stays, wherever the other component stands.
            let (model, resolved) = up_to_a_plane(true, there, false, false);
            assert_eq!(limit_of(&model), Ok(resolved));
        }
        // At one place, both components have the same coordinates.
        let (model, resolved) = up_to_a_plane(false, &json!(IDENTITY), false, false);
        assert_eq!(limit_of(&model), Ok(resolved));
    }

    /// Whether the conversion of `model` says that the place of a plane isn't certain.
    fn unsure_of_a_plane(model: &Model) -> bool {
        let (_, report) = block_of(model);
        let mut losses = report.losses().iter();
        losses.any(|loss| loss.code.as_deref() == Some("history/foreign-plane-unsure"))
    }

    /// The occurrence `key` of the design's root, as a path.
    fn path_to(key: u32) -> Value {
        json!([{"occurrence": {"kind": "occurrence",
            "value": format!("f3d:model:occurrence#{key}")}}])
    }

    /// A pick of a face of occurrence `key`, a step of occurrence 0 taking it, on `surface`.
    fn face_in(key: u32, surface: &Value) -> Value {
        json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
            "target": {"kind": "native", "value": {}},
            "native": {"codec": "f3d", "value": {"kind": "integers", "value": [7]}},
            "context": {"kind": "in_context", "value": {
                "assembly": {"definition": "synthetic:fixture:definition#file"},
                "own": path_to(0), "target": path_to(key)}},
            "witness": {"curves": [], "surface": surface}}]}})
    }

    /// The plane x = 5.
    fn flat() -> Value {
        use crate::design_history::tests::xyz;
        json!({"kind": "plane", "origin": xyz([5.0, 0.0, 0.0]), "normal": xyz([1.0, 0.0, 0.0]),
            "u_axis": xyz([0.0, 1.0, 0.0])})
    }

    fn up_to_a_face(face: Value) -> Value {
        crate::design_history::tests::extrude(
            1,
            Some(json!({"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "to_geometry", "value": {"target": face}}})),
            crate::design_history::tests::new_body(),
        )
    }

    fn from_a_face(face: Value) -> Value {
        let mut extrude = crate::design_history::tests::extrude(
            1,
            Some(crate::design_history::tests::blind(2.0)),
            crate::design_history::tests::new_body(),
        );
        extrude["value"]["origin"] = json!({"kind": "faces", "value": {"faces": face}});
        extrude
    }

    /// A design whose component `Block` makes the step `operation`. Block stands at the origin,
    /// and the component Layout at each of `places`, as the occurrences from 1 on. `losses` are
    /// what the reader says of the step: a code and how its text goes on after the step.
    fn at_a_face(operation: Value, places: &[Value], losses: &[(&str, &str)]) -> Model {
        use crate::design_history::tests as design;
        use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};
        let mut sketch = design::square_sketch(1, 1);
        for (key, value) in [
            ("origin", [-3.0, 0.0, 0.0]),
            ("x_axis", [0.0, 1.0, 0.0]),
            ("y_axis", [0.0, 0.0, 1.0]),
            ("z_axis", [1.0, 0.0, 0.0]),
        ] {
            sketch.0["plane"]["resolved"][key] = design::xyz(value);
        }
        let model = component_histories(
            design::two_scopes(
                vec![
                    design::feature(1, "Block", operation),
                    design::datum(
                        4,
                        "Other plane",
                        "plane",
                        design::construction(json!({"origin": design::xyz([5.0, 0.0, 0.0]),
                            "normal": design::xyz([1.0, 0.0, 0.0]),
                            "x_axis": design::xyz([0.0, 1.0, 0.0])})),
                    ),
                ],
                vec![sketch],
                &[4],
            ),
            "layout",
            false,
            places.len() - 1,
        );
        let mut placements = vec![json!(IDENTITY)];
        placements.extend(places.iter().cloned());
        let mut model = placed_at(model, &placements);
        let losses: Vec<LossNote> = losses
            .iter()
            .map(|(code, text)| {
                let code = NamespacedLossKind::new_owned(
                    "f3d".to_owned(),
                    (*code).to_owned(),
                    LossTaxonomy::GeometryNotTransferred,
                );
                let message = format!("feature {}: {text}", design::feature_id(1));
                LossNote::new(code.unwrap(), message)
            })
            .collect();
        crate::design_history::foreign_limits::record(&mut model.ir, &losses);
        model
    }

    /// The plane Block's step starts or ends at in the part, as its history projects it, or why
    /// the step stops.
    fn face_of(model: &Model) -> Result<Value, String> {
        use crate::design_history::tests as design;
        let (wire, report) = block_of(model);
        let id = design::feature_id(1);
        let stated = row_of(&wire["design"]["features"], &id).unwrap();
        let reason = "/definition/operation/value/source_settings/dutchman:validation_reason";
        if let Some(why) = stated.pointer(&format!("{reason}/value/value")) {
            return Err(why.as_str().unwrap().to_owned());
        }
        let row = row_of(&wire["model"]["features"], &id).unwrap();
        for at in [
            "/definition/value/value/extent/side/termination/plane",
            "/definition/value/value/start/plane",
        ] {
            if let Some(plane) = row.pointer(at) {
                return Ok(plane.clone());
            }
        }
        panic!("{row} {:?}", report.losses())
    }

    fn assert_plane(plane: &Value, origin: [f64; 3], normal: [f64; 3]) {
        for (key, expected) in [("origin", origin), ("normal", normal)] {
            for (axis, expected) in ["x", "y", "z"].into_iter().zip(expected) {
                assert!(near_mm(&plane[key][axis], expected), "{plane}");
            }
        }
    }

    #[test]
    fn a_face_of_another_component_moves_into_the_part_as_a_start_and_as_an_end() {
        for step in [up_to_a_face, from_a_face] {
            let model = at_a_face(step(face_in(1, &flat())), &[json!(TURNED)], &[]);
            assert_plane(&face_of(&model).unwrap(), [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
            assert!(!unsure_of_a_plane(&model));
        }
    }

    #[test]
    fn a_face_resolved_in_the_other_component_is_read_by_its_plane() {
        // The identity is of one of the part's own faces, so a lookup there would find it.
        let cube = cadmpeg_ir::examples::unit_cube().unwrap();
        let resolved = json!([{"kind": "face", "value": cube.geometry.faces[0].id.as_str()}]);
        for step in [up_to_a_face, from_a_face] {
            let mut face = face_in(1, &flat());
            face["picks"]["value"][0]["resolved"] = resolved.clone();
            let model = at_a_face(step(face), &[json!(TURNED)], &[]);
            assert_plane(&face_of(&model).unwrap(), [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
            assert!(!unsure_of_a_plane(&model));
            // The part doesn't keep the identity, which belongs to the other component.
            let (part, _) = block_of(&model);
            let id = crate::design_history::tests::feature_id(1);
            let row = row_of(&part["design"]["features"], &id).unwrap();
            let operation = &row["definition"]["operation"]["value"];
            for at in ["/span/end/value/target", "/origin/value/faces"] {
                let pick = operation.pointer(&format!("{at}/picks/value/0"));
                assert!(
                    pick.is_none_or(|pick| pick.get("resolved").is_none()),
                    "{pick:?}"
                );
            }
        }
    }

    #[test]
    fn a_face_of_a_repeated_component_is_in_the_occurrence_the_pick_names() {
        let at = |x: f64| {
            json!([
                [1.0, 0.0, 0.0, x],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0]
            ])
        };
        for (key, x) in [(1, 35.0), (2, 65.0)] {
            let step = up_to_a_face(face_in(key, &flat()));
            let model = at_a_face(step, &[at(30.0), at(60.0)], &[]);
            assert_plane(&face_of(&model).unwrap(), [x, 0.0, 0.0], [1.0, 0.0, 0.0]);
            assert!(!unsure_of_a_plane(&model));
        }
        // An occurrence the design doesn't hold gives no place.
        let model = at_a_face(up_to_a_face(face_in(9, &flat())), &[at(30.0)], &[]);
        assert!(face_of(&model).unwrap_err().contains("doesn't state where"));
    }

    #[test]
    fn the_place_at_the_pick_counts_before_the_one_the_component_has_now() {
        use crate::design_history::tests::xyz;
        let frame = json!({"kind": "frame", "value": {"origin": xyz([20.0, 0.0, 0.0]),
            "x_axis": xyz([1.0, 0.0, 0.0]), "y_axis": xyz([0.0, 1.0, 0.0]),
            "z_axis": xyz([0.0, 0.0, 1.0])}});
        let moved = [(
            "feature.design-operand-omitted",
            "the design operation does not state the stored placement of the component of a target of the extent.",
        )];
        let mut step = up_to_a_face(face_in(1, &flat()));
        step["value"]["native_options"]["f3d:Side1TargetPlacement"] = frame.clone();
        let model = at_a_face(step.clone(), &[json!(TURNED)], &moved);
        assert_plane(&face_of(&model).unwrap(), [25.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(!unsure_of_a_plane(&model));
        let mut start = from_a_face(face_in(1, &flat()));
        start["value"]["native_options"]["f3d:StartFacePlacement"] = frame.clone();
        let model = at_a_face(start, &[json!(TURNED)], &[]);
        assert_plane(&face_of(&model).unwrap(), [25.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(!unsure_of_a_plane(&model));
        // The reader couldn't show that this place is one in Block.
        let unowned = [(
            "feature.design-operand-omitted",
            "the design operation does not state the stored placement of the component of a target of the extent, the component that holds a target of the extent.",
        )];
        let model = at_a_face(step.clone(), &[json!(TURNED)], &unowned);
        assert_plane(&face_of(&model).unwrap(), [25.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(unsure_of_a_plane(&model));
        // Two sides with places of their own don't say which end is which.
        step["value"]["native_options"]["f3d:Side2TargetPlacement"] = frame;
        let model = at_a_face(step, &[json!(TURNED)], &moved);
        assert!(face_of(&model).unwrap_err().contains("not for which end"));
        // Where the file states no such place, the one it has now is kept and named.
        let model = at_a_face(up_to_a_face(face_in(1, &flat())), &[json!(TURNED)], &moved);
        assert_plane(&face_of(&model).unwrap(), [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(unsure_of_a_plane(&model));
    }

    #[test]
    fn a_step_from_above_ends_at_a_face_only_where_the_file_states_its_place() {
        use crate::design_history::tests::{self as design, xyz};
        let surface = json!({"kind": "plane", "origin": xyz([0.0, 0.0, 1.0]),
            "normal": xyz([0.0, 0.0, 1.0]), "u_axis": xyz([1.0, 0.0, 0.0])});
        // The step is of the root timeline, and the body it makes shows where its sketch lies.
        // With `borrowed`, the sketch is the part's own, so nothing shows where the step lies.
        let ends = |options: Value, borrowed: bool| {
            let part = root_timeline_part_stating(false, false, true, false, None, |wire| {
                let steps = wire["design"]["features"].as_array_mut().unwrap();
                let step = steps
                    .iter_mut()
                    .find(|row| row["id"] == design::feature_id(1))
                    .unwrap();
                let value = &mut step["definition"]["operation"]["value"];
                value["span"] = json!({"kind": "between", "start": {"kind": "at_origin"},
                    "end": {"kind": "to_geometry",
                        "value": {"target": face_in(1, &surface)}}});
                value["native_options"] = options;
                if borrowed {
                    let drawing = steps
                        .iter_mut()
                        .find(|row| row["id"] == design::feature_id(4))
                        .unwrap();
                    drawing["component"] = json!(BLOCK);
                }
            });
            let wire = crate::ir_wire::to_value(&part.ir).unwrap();
            let row = row_of(&wire["model"]["features"], &design::feature_id(1)).cloned();
            let plane = row.as_ref().and_then(|row| {
                row.pointer("/definition/value/value/extent/side/termination/plane")
            });
            plane.cloned().ok_or_else(|| format!("{row:?}"))
        };
        let frame = json!({"kind": "frame", "value": {"origin": xyz([0.0, 0.0, 2.0]),
            "x_axis": xyz([1.0, 0.0, 0.0]), "y_axis": xyz([0.0, 1.0, 0.0]),
            "z_axis": xyz([0.0, 0.0, 1.0])}});
        let stated = json!({"f3d:Side1TargetPlacement": frame});
        let plane = ends(stated.clone(), false).unwrap();
        assert_plane(&plane, [0.0, 0.0, 3.0], [0.0, 0.0, 1.0]);
        assert!(ends(stated, true).is_err());
        // Without a stated place, nothing says where the face is for a step of another component.
        assert!(ends(json!({}), false).is_err());
        let both = json!({"f3d:Side1TargetPlacement": frame, "f3d:Side2TargetPlacement": frame});
        assert!(ends(both, false).is_err());
        // One that states where its sketch was too took it from elsewhere.
        let from_elsewhere =
            json!({"f3d:Side1TargetPlacement": frame, "f3d:ProfilePlacement": frame});
        assert!(ends(from_elsewhere, false).is_err());
    }

    #[test]
    fn a_step_stops_when_the_place_stated_for_its_end_belongs_to_a_face_that_names_none() {
        use crate::design_history::tests::xyz;
        // It starts at a face of Layout. Its end lies in another copy of Block, for which cadmpeg
        // states where that copy was and no occurrence.
        let mut end = face_in(1, &flat());
        end["picks"]["value"][0]
            .as_object_mut()
            .unwrap()
            .remove("context");
        let mut step = up_to_a_face(end);
        step["value"]["origin"] = json!({"kind": "faces", "value": {"faces": face_in(1, &flat())}});
        step["value"]["native_options"]["f3d:Side1TargetPlacement"] = json!({"kind": "frame", "value": {"origin": xyz([20.0, 0.0, 0.0]),
                "x_axis": xyz([1.0, 0.0, 0.0]), "y_axis": xyz([0.0, 1.0, 0.0]),
                "z_axis": xyz([0.0, 0.0, 1.0])}});
        let model = at_a_face(step, &[json!(TURNED)], &[]);
        assert!(face_of(&model)
            .unwrap_err()
            .contains("another copy of its own"));
    }

    #[test]
    fn a_face_known_by_its_name_alone_is_named_in_the_report() {
        for (step, text) in [
            (
                up_to_a_face as fn(Value) -> Value,
                "a side of the extent ends at face 4 of state 3 of BREP stream a.smbh by the names of its recipe.",
            ),
            (
                from_a_face,
                "the extent starts at face 4 of state 3 of BREP stream a.smbh by the names of its recipe.",
            ),
        ] {
            let losses = [("feature.face-recipe-own-name-assumed", text)];
            let model = at_a_face(step(face_in(1, &flat())), &[json!(TURNED)], &losses);
            assert_plane(&face_of(&model).unwrap(), [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
            assert!(unsure_of_a_plane(&model));
        }
    }

    #[test]
    fn a_face_of_another_component_that_is_not_flat_stops_the_step() {
        use crate::design_history::tests::xyz;
        let round = json!({"kind": "cylinder", "origin": xyz([0.0, 0.0, 0.0]),
            "axis": xyz([0.0, 0.0, 1.0]), "ref_direction": xyz([1.0, 0.0, 0.0]), "radius": 4.0});
        for step in [up_to_a_face, from_a_face] {
            let model = at_a_face(step(face_in(1, &round)), &[json!(TURNED)], &[]);
            assert!(face_of(&model).unwrap_err().contains("isn't flat"));
        }
    }

    #[test]
    fn a_start_plane_and_a_mirror_plane_of_another_component_move_into_the_part() {
        use crate::design_history::tests as design;
        let start = |plane: Value| {
            let mut extrude = design::extrude(1, Some(design::blind(2.0)), design::new_body());
            extrude["value"]["origin"] = json!({"kind": "plane", "value": plane});
            extrude
        };
        let mirror = |plane: Value| {
            json!({"kind": "pattern", "value": {
                "seeds": {"kind": "features", "features": {"at": {"kind": "input"},
                    "picks": {"kind": "named", "value": [
                        {"target": {"kind": "feature", "value": design::feature_id(4)}}]}}},
                "layout": {"kind": "mirror", "value": {"plane": plane}},
                "instances": {"kind": "implicit", "value": []},
                "native_options": {}, "source_settings": {}}})
        };
        let there = json!(TURNED);
        for (model, resolved) in [
            at_a_plane(false, &there, None, false, start),
            at_a_plane(false, &there, None, false, mirror),
        ] {
            let plane = limit_of(&model).unwrap();
            assert_ne!(plane, resolved);
            assert!(near_mm(&plane["origin"]["x"], 8.0), "{plane}");
            assert!(near_mm(&plane["origin"]["y"], 5.0), "{plane}");
            assert!(near_mm(&plane["normal"]["y"], 1.0), "{plane}");
        }
    }

    #[test]
    fn a_solved_plane_whose_place_is_not_certain_stays_and_is_named() {
        // A position captured after the step can have moved the components, wherever they are now.
        for (there, later, unsure) in [
            (json!(TURNED), true, true),
            (json!(IDENTITY), true, true),
            (json!(IDENTITY), false, false),
        ] {
            let (model, resolved) = up_to_a_plane(false, &there, later, false);
            assert_eq!(limit_of(&model), Ok(resolved), "{there} {later}");
            assert_eq!(unsure_of_a_plane(&model), unsure, "{there} {later}");
        }
        // The step left a cap on the plane and none on the moved one, so the plane was there when
        // the step was made.
        let mut there = IDENTITY;
        there[0][3] = 30.0;
        for later in [false, true] {
            let (model, resolved) = up_to_a_plane(false, &json!(there), later, true);
            assert_eq!(limit_of(&model), Ok(resolved), "{later}");
            assert!(!unsure_of_a_plane(&model), "{later}");
        }
    }

    #[test]
    fn a_cap_at_neither_place_of_a_plane_leaves_it_as_stated_and_named() {
        // Moves every stated plane along x.
        fn shift(value: &mut Value, by: f64) {
            match value {
                Value::Object(fields) => {
                    if let Some(x) = fields
                        .get_mut("resolved")
                        .filter(|plane| plane.get("normal").is_some())
                        .and_then(|plane| plane.pointer_mut("/origin/x"))
                    {
                        *x = json!(x.as_f64().unwrap() + by);
                    }
                    fields.values_mut().for_each(|value| shift(value, by));
                }
                Value::Array(values) => values.iter_mut().for_each(|value| shift(value, by)),
                _ => {}
            }
        }
        let mut there = IDENTITY;
        there[0][3] = 30.0;
        let (model, resolved) = up_to_a_plane(false, &json!(there), false, true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        shift(&mut wire["design"]["features"], 500.0);
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
        let model = Model { ir, ..model };
        let plane = limit_of(&model).unwrap();
        let x = resolved["origin"]["x"].as_f64().unwrap() + 500.0;
        assert!(near_mm(&plane["origin"]["x"], x), "{plane}");
        assert!(unsure_of_a_plane(&model));
    }

    #[test]
    fn a_later_joint_counts_only_when_it_connects_to_one_of_the_components() {
        let there = json!(TURNED);
        for (first, linked, unsure) in [
            ("f3d:model:occurrence#20", false, false),
            ("f3d:model:occurrence#0", false, true),
            // A motion link can tie that joint to one of Block's.
            ("f3d:model:occurrence#20", true, true),
        ] {
            // The joint takes the place of a step the fixtures build: they rebuild joints as
            // steps of another timeline.
            let (model, resolved) = up_to_a_plane(false, &there, true, false);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let step = crate::design_history::tests::feature_id(3);
            wire["design"]["features"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == step.as_str())
                .unwrap()["definition"]["operation"] = joining(first, "f3d:model:occurrence#21");
            if linked {
                let other = crate::design_history::tests::feature_id(4);
                wire["design"]["features"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["id"] == other.as_str())
                    .unwrap()["definition"]["operation"] =
                    crate::design_history::tests::native("f3d:MotionLink");
            }
            let bare = "f3d:model:component#bare";
            let ids = ["f3d:model:occurrence#20", "f3d:model:occurrence#21"];
            let rows = wire["model"]["occurrences"].as_array_mut().unwrap();
            for id in ids {
                let mut row = rows[0].clone();
                row["id"] = json!(id);
                row["prototype"] = json!(bare);
                rows.push(row);
            }
            let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
            for definition in definitions.iter_mut() {
                if let Some(children) = definition["occurrences"].as_array_mut() {
                    if children.contains(&json!("f3d:model:occurrence#0")) {
                        children.extend(ids.map(|id| json!(id)));
                    }
                }
            }
            definitions.push(
                json!({"id": bare, "storage": {"kind": "embedded"}, "bodies": [],
                "occurrences": [], "instance_bodies": [], "bom_properties": {}}),
            );
            let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
            let model = Model { ir, ..model };
            assert_eq!(unsure_of_a_plane(&model), unsure, "{first} {linked}");
            let stays = limit_of(&model).unwrap() == resolved;
            assert_eq!(stays, unsure, "{first} {linked}");
        }
    }

    #[test]
    fn a_plane_beside_a_sketch_of_its_component_goes_with_it_and_is_named_when_unsure() {
        use crate::design_history::tests as design;
        let mut there = IDENTITY;
        there[0][3] = 30.0;
        for later in [false, true] {
            // Layout draws the square that Block extrudes up to Layout's plane.
            let (model, _) = up_to_a_plane(false, &json!(there), later, false);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            wire["design"]["sketches"][0]["owner"] = json!(design::feature_id(6));
            let square = design::feature(
                6,
                "Square",
                json!({"kind": "sketch", "value": design::sketch_id(1)}),
            );
            wire["design"]["features"]
                .as_array_mut()
                .unwrap()
                .push(square);
            wire["design"]["containers"][1]["value"]["members"]
                .as_array_mut()
                .unwrap()
                .insert(
                    0,
                    json!({"kind": "feature", "value": design::feature_id(6)}),
                );
            let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
            let model = Model { ir, ..model };
            let plane = limit_of(&model).unwrap();
            assert!(near_mm(&plane["origin"]["x"], 35.0), "{later} {plane}");
            let (block, _) = block_of(&model);
            let sketch = &block["design"]["sketches"][0]["plane"]["resolved"];
            assert!(near_mm(&sketch["origin"]["x"], 27.0), "{later} {sketch}");
            assert_eq!(unsure_of_a_plane(&model), later);
        }
    }

    #[test]
    fn a_root_plane_stays_with_a_root_sketch_the_part_holds_unmoved() {
        use crate::design_history::tests as design;
        for away in [0.0, 30.0] {
            // Block, `away` from the origin, extrudes a sketch of the root up to a plane of the
            // root. Neither states a component.
            let (model, resolved) = up_to_a_plane(false, &json!(IDENTITY), false, false);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let block = wire["model"]["occurrences"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == "f3d:model:occurrence#0")
                .unwrap();
            block["transform"][0][3] = json!(away);
            let history = &mut wire["design"];
            history["sketches"][0]["owner"] = json!(design::feature_id(6));
            history["features"]
                .as_array_mut()
                .unwrap()
                .push(design::feature(
                    6,
                    "Square",
                    json!({"kind": "sketch", "value": design::sketch_id(1)}),
                ));
            let member = |n: u32| json!({"kind": "feature", "value": design::feature_id(n)});
            history["containers"][1]["value"]["members"] = json!([member(4)]);
            let mut timeline = history["containers"][1].clone();
            timeline["value"]["id"] = json!("test:design:container#3");
            timeline["value"]["members"] = json!([member(6), member(2)]);
            history["containers"].as_array_mut().unwrap().push(timeline);
            let mut scope = history["scopes"][1].clone();
            scope["definition"] = json!("synthetic:fixture:definition#file");
            scope["roots"] = json!(["test:design:container#3"]);
            history["scopes"].as_array_mut().unwrap().push(scope);
            let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
            let model = Model { ir, ..model };
            // Both keep their own coordinates, so they stay 8 mm apart.
            assert_eq!(limit_of(&model), Ok(resolved), "{away}");
            let (block, _) = block_of(&model);
            let sketch = &block["design"]["sketches"][0]["plane"]["resolved"];
            assert!(near_mm(&sketch["origin"]["x"], -3.0), "{away} {sketch}");
            assert_eq!(unsure_of_a_plane(&model), away != 0.0, "{away}");
        }
    }

    #[test]
    fn a_repeated_part_keeps_a_plane_that_one_of_its_places_has_as_stated() {
        // Block stands at the origin and at `[x, y]`.
        let repeated = |there: &Value, [x, y]: [f64; 2]| {
            let (model, resolved) = up_to_a_plane(false, there, false, false);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let rows = wire["model"]["occurrences"].as_array_mut().unwrap();
            let mut second = rows
                .iter()
                .find(|row| row["id"] == "f3d:model:occurrence#0")
                .unwrap()
                .clone();
            second["id"] = json!("f3d:model:occurrence#8");
            second["transform"][0][3] = json!(x);
            second["transform"][1][3] = json!(y);
            rows.push(second);
            for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
                if let Some(children) = definition["occurrences"].as_array_mut() {
                    if children.contains(&json!("f3d:model:occurrence#0")) {
                        children.push(json!("f3d:model:occurrence#8"));
                    }
                }
            }
            let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap().into();
            (Model { ir, ..model }, resolved)
        };
        let (model, resolved) = repeated(&json!(IDENTITY), [70.0, 0.0]);
        assert_eq!(limit_of(&model), Ok(resolved));
        assert!(unsure_of_a_plane(&model));
        // Neither place of the part puts the plane where the step states it.
        let (model, _) = repeated(&json!(TURNED), [70.0, 70.0]);
        let why = limit_of(&model).unwrap_err();
        assert!(why.contains(solved_plane::REPEATED), "{why}");
        // Moved along the turned plane, the second place has it where the first does.
        let (model, _) = repeated(&json!(TURNED), [70.0, 0.0]);
        let plane = limit_of(&model).unwrap();
        assert!(near_mm(&plane["origin"]["y"], 5.0), "{plane}");
        assert!(near_mm(&plane["normal"]["y"], 1.0), "{plane}");
        assert!(!unsure_of_a_plane(&model));
    }

    #[test]
    fn a_carried_sketch_keeps_dimensions_only_when_they_need_nothing_else() {
        use crate::design_history::tests as design;
        let (model, _) = with_layout_sketch(0);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let side = "test:design:sketch-entity#20";
        wire["design"]["sketch_constraints"] = json!([{
            "id": "test:design:sketch-constraint#length", "sketch": design::sketch_id(2),
            "relation": {"kind": "length", "value": {"of": [side],
                "value": {"kind": "literal", "value": 10.0}}},
            "native_options": {}, "source_settings": {}}]);
        for projected in [false, true] {
            if projected {
                let line = wire["design"]["sketch_entities"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["id"] == side)
                    .unwrap();
                let solved = line["definition"]["value"].clone();
                line["definition"] = json!({"kind": "defined", "value": {
                    "form": {"kind": "derived", "value": {"mode": {"kind": "project"},
                        "source": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
                            {"target": {"kind": "native", "value": {}}, "resolved": [
                                {"kind": "body", "value": "synthetic:copy:body#copy"}]}]}}}},
                    "solved": solved}});
            }
            let (model, _) = with_layout_sketch(0);
            let model = Model {
                ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
                ..model
            };
            for threads in [1, 4] {
                let (part, report) = block_of_with_threads(&model, threads);
                let sketches = part["design"]["sketches"].as_array().unwrap();
                assert_eq!(sketches.len(), 1);
                let kept = part["design"]["sketch_constraints"]
                    .as_array()
                    .map_or(0, Vec::len);
                assert_eq!(kept, usize::from(!projected));
                let notes: Vec<&str> = report
                    .losses()
                    .iter()
                    .filter(|loss| loss.code.as_deref() == Some("history/foreign-sketch-fixed"))
                    .map(|loss| loss.detail.as_str())
                    .collect();
                assert_eq!(notes.len(), usize::from(projected), "{notes:?}");
                assert!(
                    notes
                        .iter()
                        .all(|note| note.starts_with("Block: a sketch of another component")),
                    "{notes:?}"
                );
            }
        }
    }

    #[test]
    fn a_parts_step_that_takes_unwritten_letters_names_why() {
        use crate::design_history::tests as design;
        let (sketch, mut entities) = design::square_sketch(1, 3);
        entities.push(design::sketch_text(9, 1));
        let model = component_histories(
            design::two_scopes(
                vec![
                    design::feature(
                        3,
                        "Label",
                        json!({"kind": "sketch", "value": design::sketch_id(1)}),
                    ),
                    design::feature(
                        1,
                        "Block",
                        design::extrude(1, Some(design::blind(5.0)), design::new_body()),
                    ),
                    design::feature(
                        2,
                        "Layout",
                        design::extrude(2, Some(design::blind(1.0)), design::new_body()),
                    ),
                ],
                vec![(sketch, entities), design::square_sketch(2, 2)],
                &[2],
            ),
            "layout",
            false,
            0,
        );
        let (wire, _) = block_of(&model);
        assert!(row_of(&wire["design"]["sketches"], &design::sketch_id(1)).is_some());
        let block = &row_of(&wire["model"]["features"], &design::feature_id(1)).unwrap()
            ["definition"]["value"];
        let reason = block["value"]["projection_reason"].as_str().unwrap();
        assert!(
            reason.contains("the letters of the sketch text"),
            "{reason}"
        );
    }

    #[test]
    fn the_bodies_each_step_changes_are_kept_until_the_document_changes() {
        let mut model = with_components(true);
        local_assembly(&model).unwrap().unwrap();
        assert!(model.ir.step_bodies().is_some());
        model.ir.model.appearances.clear();
        assert!(model.ir.step_bodies().is_none());
    }

    #[test]
    fn unclaimed_steps_say_what_their_stored_states_show() {
        use crate::design_history::tests as design;
        let step = design::feature_id(2);
        let reason_after = |outputs: &[&str], owned: &[&str], before: Option<&str>, empty: bool| {
            let model = with_components(true);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let mut steps: Vec<_> = before
                .map(|kind| design::feature(1, "Before", design::native(kind)))
                .into_iter()
                .collect();
            let mut shape = design::feature(
                2,
                "Shape",
                design::extrude(2, Some(design::blind(6.0)), design::new_body()),
            );
            if empty {
                shape["component"] = json!("f3d:model:component#empty");
            }
            steps.push(shape);
            let design = crate::ir_wire::to_value(&design::scopes(
                steps,
                vec![design::square_sketch(2, 2)],
                &[],
            ))
            .unwrap();
            wire["design"] = design["design"].clone();
            let template = wire["geometry"]["bodies"][0].clone();
            let bodies: Vec<_> = outputs
                .iter()
                .map(|id| {
                    let mut body = template.clone();
                    body["id"] = json!(id);
                    body
                })
                .collect();
            let mut records =
                serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
            records["bodies"] = json!(bodies);
            wire["geometry"]["bodies"]
                .as_array_mut()
                .unwrap()
                .extend(bodies);
            wire["model"]["occurrences"] = json!([]);
            let mut parts: Vec<_> = owned
                .iter()
                .enumerate()
                .map(|(n, body)| {
                    json!({"id":format!("f3d:model:component#{n}"),"kind":"part","bodies":[body],"bom_properties":{}})
                })
                .collect();
            if empty {
                parts.push(json!({"id":"f3d:model:component#empty","kind":"part","bodies":[],"bom_properties":{}}));
            }
            wire["model"]["product_definitions"] = json!(parts);
            if !outputs.is_empty() {
                wire["design"]["evaluations"] = json!([{
                    "id":"test:design:evaluation#only","scope":wire["design"]["scopes"][0]["definition"],
                    "status":"current","of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":step}}},
                    "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
                }]);
            }
            let ir = crate::test_products::read(&wire);
            let found = unclaimed_steps(&ir.into(), std::slice::from_ref(&step));
            assert!(found[&step].needed);
            found[&step].reason.clone()
        };
        let reason = |outputs: &[&str], owned: &[&str]| reason_after(outputs, owned, None, false);
        let (one, two) = ("synthetic:step:body#1", "synthetic:step:body#2");
        assert!(reason(&[], &[one]).contains("no stored state"));
        assert!(!reason(&[], &[one]).contains("holds no body"));
        assert!(reason_after(&[], &[one], None, true).contains("holds no body"));
        // A grounding before the step changes no shape, so the one stored difference is the
        // step's alone. Another step there leaves it open which of the two changed the body.
        assert!(reason_after(&[one], &[one], Some("f3d:Ground"), false)
            .contains("different components or places"));
        assert!(reason_after(&[one], &[one], Some("test:Shape"), false).contains("no stored state"));
        // So does the Remove of a component, which can have a state of its own.
        let remove = "f3d:D3DC9613-9714-4DBE-99C4-0A76DB3327F1";
        assert!(reason_after(&[one], &[one], Some(remove), false).contains("no stored state"));
        assert!(reason(&[one, two], &[one, two]).contains("several parts"));
        assert!(reason(&[one], &[two]).contains("no part owns it"));
        assert!(reason(&[one], &[one]).contains("different components or places"));
    }

    /// The body every history of [`consumed_history`] makes and doesn't end with.
    const GONE: &str = "synthetic:step:body#gone";

    fn body_pick(body: &str) -> Value {
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[7]}},
            "resolved":[{"kind":"body","value":body}]}]}})
    }

    /// A cut of `target` with the body `tool`, which it uses up.
    fn cut_with(target: &str, tool: Value) -> Value {
        json!({"kind":"combine","value":{"target":body_pick(target),"tools":tool,
            "op":{"kind":"cut"},"tools_after":"consumed","native_options":{},"source_settings":{}}})
    }

    /// `Block` beside a component `Other` without bodies, placed at `x`, whose timeline makes a
    /// body with `Tool` and then runs `last`. The states hold that body after `Tool` and not
    /// after `last`, where Block's body has changed when `changes` says so.
    fn consumed_history(last: impl FnOnce(&str) -> Value, changes: bool, x: f64) -> Model {
        use crate::design_history::tests as design;
        // The body of the cube the design is built on, which component_histories gives to Block.
        let block = cadmpeg_ir::examples::unit_cube().unwrap().geometry.bodies[0]
            .id
            .as_str()
            .to_owned();
        let mut model = component_histories(
            design::two_scopes(
                vec![
                    design::feature(
                        1,
                        "Block",
                        design::extrude(1, Some(design::blind(5.0)), design::new_body()),
                    ),
                    design::feature(
                        2,
                        "Tool",
                        design::extrude(2, Some(design::blind(6.0)), design::new_body()),
                    ),
                    design::feature(3, "Last", last(&block)),
                ],
                vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
                &[2, 3],
            ),
            "other",
            false,
            0,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["model"]["occurrences"][1]["transform"][0][3] = json!(x);
        let mut gone = wire["geometry"]["bodies"][0].clone();
        gone["id"] = json!(GONE);
        // Found by its id: the bodies are written in id order, so Block's need not be first.
        let mut own = wire["geometry"]["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|body| body["id"] == block.as_str())
            .unwrap()
            .clone();
        own["name"] = json!("Before the cut");
        let state = |n: u32, base: Value, bodies: Value, removed: Value| {
            let mut records =
                serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
            records["bodies"] = bodies;
            json!({"id":format!("test:design:evaluation#{n}"),
                "scope":wire["design"]["scopes"][1]["definition"],"status":"current",
                "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":design::feature_id(n)}}},
                "content":{"base":base,"delta":{"records":records,"removed":removed,"names":[],
                    "owners":{},"members":{},"instance_bodies":[],"poses":[]}}})
        };
        let after = if changes { json!([own]) } else { json!([]) };
        let evaluations = json!([
            state(2, json!({"kind":"empty"}), json!([gone]), json!([])),
            state(
                3,
                json!({"kind":"evaluation","value":"test:design:evaluation#2"}),
                after,
                json!([{"kind":"body","value":GONE}])
            ),
        ]);
        wire["design"]["evaluations"] = evaluations;
        *model.ir = crate::test_products::read(&wire);
        model
    }

    fn unclaimed(model: &Model, steps: &[u32]) -> Vec<UnclaimedStep> {
        let ids: Vec<String> = steps
            .iter()
            .map(|n| crate::design_history::tests::feature_id(*n))
            .collect();
        let found = unclaimed_steps(&model.ir, &ids);
        ids.iter().map(|id| found[id].clone()).collect()
    }

    fn block_of_consumed(model: &Model) -> Vec<String> {
        let document = placed_document(model);
        let body = document["model"]["product_definitions"][0]["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let slices = slicing::Index::value(&document).unwrap();
        slice(
            model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition("f3d:model:component#block"),
            "Block".to_owned(),
            true,
        )
        .unwrap()
        .ir
        .design
        .features
        .iter()
        .map(|feature| feature.id.as_str().to_owned())
        .collect()
    }

    fn removal(_: &str) -> Value {
        json!({"kind":"delete_bodies","value":{"bodies":body_pick(GONE),
            "retain":"delete_selected","native_options":{},"source_settings":{}}})
    }

    #[test]
    fn a_step_whose_body_was_removed_later_is_not_needed() {
        let model = consumed_history(removal, false, 0.0);
        for step in unclaimed(&model, &[2, 3]) {
            assert!(!step.needed, "{step:?}");
            assert!(step.reason.contains("removed later"), "{step:?}");
        }
        // It is in no part either.
        let kept = block_of_consumed(&model);
        assert_eq!(kept, [crate::design_history::tests::feature_id(1)]);
    }

    #[test]
    fn a_body_the_design_still_has_at_its_end_was_not_removed() {
        let model = consumed_history(removal, false, 0.0);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // The history is rolled back to where the body is still there.
        wire["design"]["scopes"][1]["current"] = json!([{
            "at":{"kind":"after","value":{"kind":"feature","value":crate::design_history::tests::feature_id(2)}},
            "status":"current","bodies":[],"poses":[]}]);
        wire["design"]["features"][2]["definition"]["operation"]["value"]["retain"] =
            json!("keep_selected");
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let [step] = unclaimed(&model, &[2]).try_into().unwrap();
        assert!(step.needed);
        assert!(
            step.reason.contains("don't show what became of it"),
            "{step:?}"
        );
    }

    #[test]
    fn a_tool_a_cut_used_up_goes_into_the_part_of_the_cut() {
        use crate::design_history::tests as design;
        let cut = |block: &str| cut_with(block, body_pick(GONE));
        let kept = block_of_consumed(&consumed_history(cut, true, 0.0));
        for step in [1, 2, 3] {
            assert!(kept.contains(&design::feature_id(step)), "{kept:?}");
        }
        // Another place: the tool can't go into the part, and its step stays refused.
        let apart = consumed_history(cut, true, 25.0);
        assert!(!block_of_consumed(&apart).contains(&design::feature_id(2)));
        let [step] = unclaimed(&apart, &[2]).try_into().unwrap();
        assert!(step.needed);
        assert!(step.reason.contains("\"Last\" uses it"), "{step:?}");
    }

    #[test]
    fn a_mesh_step_is_not_needed_unless_a_later_step_can_take_the_mesh() {
        use crate::design_history::tests as design;
        for (later, needed) in [(None, false), (Some("f3d:Convert Mesh"), true)] {
            let block = design::feature(
                1,
                "Block",
                design::extrude(1, Some(design::blind(5.0)), design::new_body()),
            );
            let mut steps = vec![
                block,
                design::feature(2, "Mesh", design::native("f3d:Mesh")),
            ];
            steps.extend(later.map(|kind| design::feature(3, "Later", design::native(kind))));
            let ir: crate::ModelIr =
                design::design_only(steps, vec![design::square_sketch(1, 1)], None).into();
            let id = design::feature_id(2);
            let found = unclaimed_steps(&ir, std::slice::from_ref(&id));
            assert_eq!(found[&id].needed, needed, "{:?}", found[&id]);
        }
    }

    #[test]
    fn an_unread_step_of_another_timeline_may_use_a_removed_body() {
        let model = consumed_history(removal, false, 0.0);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // `Block` is the step of the other timeline.
        wire["design"]["features"][0]["definition"]["operation"] =
            crate::design_history::tests::native("f3d:Unread");
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        for step in unclaimed(&model, &[2, 3]) {
            assert!(step.needed, "{step:?}");
            assert!(step.reason.contains("may use it"), "{step:?}");
        }
    }

    #[test]
    fn a_step_that_does_not_show_what_it_uses_keeps_the_refusal() {
        let unread = |_: &str| crate::design_history::tests::native("f3d:Unread");
        let [step] = unclaimed(&consumed_history(unread, false, 0.0), &[2])
            .try_into()
            .unwrap();
        assert!(step.needed);
        assert!(step.reason.contains("\"Last\""), "{step:?}");
    }

    /// The slice of `Block`, beside a component `Other` whose step 2 built `outputs`. `Other`
    /// is placed at `x` along Block's x axis and holds a body of its own when `with_body`.
    fn block_beside_other(outputs: &[&str], x: f64, with_body: bool) -> Model {
        use crate::design_history::tests as design;
        let mut model = component_histories(
            design::two_scopes(
                vec![
                    design::feature(
                        1,
                        "Block",
                        design::extrude(1, Some(design::blind(5.0)), design::new_body()),
                    ),
                    design::feature(
                        2,
                        "Other",
                        design::extrude(2, Some(design::blind(6.0)), design::new_body()),
                    ),
                ],
                vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
                &[2],
            ),
            "other",
            with_body,
            0,
        );
        let mut document = placed_document(&model);
        document["model"]["occurrences"][1]["transform"][0][3] = json!(x);
        let body = document["model"]["product_definitions"][0]["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let outputs: Vec<&str> = outputs
            .iter()
            .map(|id| if *id == "own" { body.as_str() } else { *id })
            .collect();
        document["model"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == design::feature_id(2))
            .unwrap()["outputs"] = json!(outputs);
        // Ownership is proved by typed states, rather than the model-view output links.
        let mut typed = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut records = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        let stored_bodies: Vec<_> = outputs
            .iter()
            .map(|id| {
                let mut body = typed["geometry"]["bodies"][0].clone();
                body["id"] = json!(id);
                body
            })
            .collect();
        records["bodies"] = json!(stored_bodies);
        typed["design"]["evaluations"] = json!([{
            "id":"test:design:evaluation#adoption", "scope":typed["design"]["scopes"][1]["definition"],
            "status":"current", "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":design::feature_id(2)}}},
            "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
        }]);
        *model.ir = crate::test_products::read(&typed);
        let slices = slicing::Index::value(&document).unwrap();
        slice(
            &model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition("f3d:model:component#block"),
            "Block".to_owned(),
            true,
        )
        .unwrap()
    }

    #[test]
    fn a_part_takes_over_the_steps_of_a_component_without_bodies() {
        use crate::design_history::tests as design;
        let part = block_beside_other(&["own"], 0.0, false);
        let step = part
            .ir
            .design
            .features
            .iter()
            .find(|row| row.id.as_str() == design::feature_id(2))
            .expect("the step that built the part's body is kept");
        assert_eq!(
            step.component.as_ref().map(|id| id.as_str()),
            Some("f3d:model:component#block")
        );
        assert!(part
            .ir
            .design
            .sketches
            .iter()
            .any(|sketch| sketch.id.as_str() == design::sketch_id(2)));
    }

    #[test]
    fn a_part_leaves_steps_it_cannot_prove_its_own() {
        use crate::design_history::tests as design;
        for (part, why) in [
            (
                block_beside_other(&["own"], 30.0, false),
                "the components have different places",
            ),
            (
                block_beside_other(&["own", "synthetic:copy:body#copy"], 0.0, false),
                "the step also built a body outside the part",
            ),
            (
                block_beside_other(&["own"], 0.0, true),
                "the step's component is a part itself",
            ),
            (
                block_beside_other(&[], 0.0, false),
                "the step built no body",
            ),
        ] {
            assert!(
                !part
                    .ir
                    .design
                    .features
                    .iter()
                    .any(|row| row.id.as_str() == design::feature_id(2)),
                "{why}"
            );
        }
    }

    /// One root timeline, a bodyless owner, colocated children and a turned outer
    /// placement. Historical body ids differ from the final body's id.
    fn root_timeline_part(moved: bool, mixed: bool, stored: bool, scope_owner: bool) -> Model {
        root_timeline_part_placed(moved, mixed, stored, scope_owner, None)
    }

    /// [`root_timeline_part`], with the whole design placed a second time when `second` is given:
    /// that many millimeters apart is the part's component inside the second one.
    fn root_timeline_part_placed(
        moved: bool,
        mixed: bool,
        stored: bool,
        scope_owner: bool,
        second: Option<f64>,
    ) -> Model {
        root_timeline_part_stating(moved, mixed, stored, scope_owner, second, |_| {})
    }

    /// [`root_timeline_part_placed`], with `restate` applied to the design before it is read.
    fn root_timeline_part_stating(
        moved: bool,
        mixed: bool,
        stored: bool,
        scope_owner: bool,
        second: Option<f64>,
        restate: impl FnOnce(&mut Value),
    ) -> Model {
        use crate::design_history::tests as design;
        let mut model = component_histories(
            design::scopes(
                vec![
                    design::feature(
                        4,
                        "Profile",
                        json!({"kind":"sketch","value":design::sketch_id(1)}),
                    ),
                    design::feature(
                        1,
                        "Shape",
                        design::extrude(1, Some(design::blind(2.0)), design::new_body()),
                    ),
                    design::feature(
                        5,
                        "Profile",
                        json!({"kind":"sketch","value":design::sketch_id(2)}),
                    ),
                    design::feature(
                        2,
                        "Shape",
                        design::extrude(2, Some(design::blind(2.0)), design::new_body()),
                    ),
                ],
                vec![design::square_sketch(1, 4), design::square_sketch(2, 5)],
                &[],
            ),
            "other",
            true,
            0,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let root = "synthetic:fixture:definition#file";
        let outer = "synthetic:fixture:definition#outer";
        let body = wire["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "f3d:model:component#block")
            .unwrap()["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let mut final_records = wire["geometry"].clone();
        final_records["bodies"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["id"] == body);
        let mut records = final_records.clone();
        let historical = "synthetic:fixture:body#earlier";
        records["bodies"][0]["id"] = json!(historical);
        for region in records["regions"].as_array_mut().unwrap() {
            region["body"] = json!(historical);
        }
        if mixed {
            records["bodies"].as_array_mut().unwrap().push(
                wire["geometry"]["bodies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["id"] == "synthetic:copy:body#copy")
                    .unwrap()
                    .clone(),
            );
        }
        wire["design"]["scopes"][0]["definition"] = json!(root);
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(design::feature(
                3,
                "Placement",
                design::native("f3d:Position"),
            ));
        wire["design"]["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .insert(2, json!({"kind":"feature","value":design::feature_id(3)}));
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            feature.as_object_mut().unwrap().remove("component");
        }
        if stored {
            wire["design"]["evaluations"] = json!([
                {"id":"test:design:evaluation#root-first","scope":root,"status":"current",
                 "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":design::feature_id(1)}}},
                 "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}},
                {"id":"test:design:evaluation#root-second","scope":root,"status":"current",
                 "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":design::feature_id(2)}}},
                 "content":{"base":{"kind":"evaluation","value":"test:design:evaluation#root-first"},"delta":{"records":final_records,"removed":[{"kind":"body","value":historical}],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}}
            ]);
        }
        let offset_body = "synthetic:fixture:body#offset";
        let mut offset = final_records["bodies"][0].clone();
        offset["id"] = json!(offset_body);
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(offset);
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"synthetic:fixture:definition#offset","kind":"part","bodies":[offset_body],"bom_properties":{}}));
        let root_definition = wire["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == root)
            .unwrap();
        assert!(root_definition
            .get("bodies")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty));
        restate(&mut wire);
        *model.ir = crate::test_products::read(&wire);
        if stored {
            let mut resolver = model.ir.evaluation_resolver();
            let limits = cadmpeg_core::decode::ResourceLimits::default();
            for evaluation in &model.ir.design.evaluations {
                resolver.resolve(&evaluation.id, &limits).unwrap();
            }
        }
        let mut document = placed_document(&model);
        document["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":outer,"bodies":[],"storage":{"kind":"file"}}));
        if scope_owner {
            document["model"]["product_definitions"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == root)
                .unwrap()["storage"]["kind"] = json!("embedded");
        }
        let occurrences = document["model"]["occurrences"].as_array_mut().unwrap();
        for row in occurrences.iter_mut() {
            row["parent"] =
                json!({"kind":"occurrence","occurrence":"synthetic:fixture:occurrence#root"});
            row["transform"] = json!([
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0]
            ]);
        }
        if moved {
            occurrences
                .iter_mut()
                .find(|row| definition_key(row) == Some("f3d:model:component#block"))
                .unwrap()["transform"][0][3] = json!(8.0);
        }
        occurrences.push(json!({"id":"synthetic:fixture:occurrence#root","prototype":{"kind":"local","definition":root},"parent":{"kind":"root"},"transform":[[0.0,-1.0,0.0,12.0],[1.0,0.0,0.0,6.0],[0.0,0.0,1.0,0.0]]}));
        occurrences.push(json!({"id":"synthetic:fixture:occurrence#offset","prototype":{"kind":"local","definition":"synthetic:fixture:definition#offset"},"parent":{"kind":"occurrence","occurrence":"synthetic:fixture:occurrence#root"},"transform":[[0.0,-1.0,0.0,4.0],[1.0,0.0,0.0,2.0],[0.0,0.0,1.0,0.0]]}));
        occurrences.push(json!({"id":"synthetic:fixture:occurrence#link","prototype":{"kind":"external","document":{"kind":"path","path":"synthetic-linked.f3d"}},"parent":{"kind":"occurrence","occurrence":"synthetic:fixture:occurrence#root"},"transform":[[1.0,0.0,0.0,0.0],[0.0,1.0,0.0,0.0],[0.0,0.0,1.0,0.0]]}));
        let root_world = single_world(occurrences, Some(root)).unwrap();
        assert!(!poses::close(&root_world, &IDENTITY));
        if !moved {
            let child_world = single_world(occurrences, Some("f3d:model:component#block")).unwrap();
            assert!(poses::close(&root_world, &child_world));
        }
        if let Some(apart) = second {
            let mut copies = occurrences.clone();
            for row in &mut copies {
                row["id"] = json!(format!("{}-again", row["id"].as_str().unwrap()));
                if row["parent"]["occurrence"].is_string() {
                    row["parent"]["occurrence"] = json!("synthetic:fixture:occurrence#root-again");
                } else {
                    row["transform"][0][3] = json!(90.0);
                }
                if definition_key(row) == Some("f3d:model:component#block") {
                    row["transform"][0][3] = json!(apart);
                }
            }
            occurrences.extend(copies);
            assert_eq!(
                single_world(occurrences, Some("f3d:model:component#block")),
                None
            );
        }
        if stored {
            let step = document["model"]["features"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == design::feature_id(1))
                .unwrap();
            assert!(step
                .get("product_definition")
                .and_then(Value::as_str)
                .is_none());
            if scope_owner {
                step["product_definition"] = json!(root);
            }
            step["outputs"] = json!([historical]);
            assert!(step["outputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == historical));
            assert_ne!(historical, body);
        }
        let slices = slicing::Index::value(&document).unwrap();
        if stored && !moved && !mixed {
            let proof = slices.states(&model.ir).unwrap();
            assert!(
                proof
                    .feature_bodies
                    .get(&design::feature_id(1))
                    .is_some_and(|ids| ids.contains(&body)),
                "stored-state body proof: {:?}",
                proof.feature_bodies
            );
        }
        slice(
            &model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition("f3d:model:component#block"),
            "Block".to_owned(),
            true,
        )
        .unwrap()
    }

    #[test]
    fn the_last_root_timeline_step_is_placed_by_the_current_geometry() {
        use crate::design_history::tests as design;
        // The source stores the state before the last step only, as a difference from the
        // current geometry, which holds the body after it.
        let last = json!({"kind":"after","value":{"kind":"feature","value":design::feature_id(2)}});
        let mut whole = Value::Null;
        root_timeline_part_stating(false, false, true, false, None, |wire| {
            let body = wire["design"]["evaluations"][1]["content"]["delta"]["records"]["bodies"][0]
                ["id"]
                .clone();
            let evaluations = wire["design"]["evaluations"].as_array_mut().unwrap();
            evaluations.truncate(1);
            evaluations[0]["content"]["base"] = json!({"kind":"current","value":last});
            evaluations[0]["content"]["delta"]["removed"] = json!([{"kind":"body","value":body}]);
            wire["design"]["scopes"][0]["current"] =
                json!([{"at":last,"bodies":[body],"poses":[],"status":"current"}]);
            whole = wire.clone();
        });
        let index =
            |wire: &Value| stored_states::Index::new(&crate::test_products::read(wire)).unwrap();
        let stated = index(&whole);
        let evidence = stated.evidence.get(&design::feature_id(2)).unwrap();
        assert!(evidence.fits(&IDENTITY));
        // A current state the source marks as out of date shows nothing about the step.
        whole["design"]["scopes"][0]["current"][0]["status"] = json!("stale");
        assert!(!index(&whole).evidence.contains_key(&design::feature_id(2)));
    }

    #[test]
    fn a_cut_that_names_its_bodies_is_not_shared_with_a_body_between_two_steps() {
        use crate::design_history::tests as design;
        let passing = "synthetic:fixture:body#passing";
        let copy = "synthetic:copy:body#copy";
        let last = json!({"kind":"after","value":{"kind":"feature","value":design::feature_id(2)}});
        // The last step works on Block's body with `op`. The one stored state, before it, also
        // holds the body `beside`. Returns the part and the other bodies the step changes.
        let changed = |op: &str, named: bool, beside: &str| {
            let mut whole = Value::Null;
            let part = root_timeline_part_stating(false, false, true, false, None, |wire| {
                let mut records =
                    wire["design"]["evaluations"][1]["content"]["delta"]["records"].take();
                let mut row = records["bodies"][0].take();
                let body = row["id"].clone();
                row["id"] = json!(beside);
                let evaluations = wire["design"]["evaluations"].as_array_mut().unwrap();
                evaluations.truncate(1);
                let content = &mut evaluations[0]["content"];
                content["base"] = json!({"kind":"current","value":last});
                content["delta"]["removed"] = json!([{"kind":"body","value":body}]);
                content["delta"]["records"]["bodies"]
                    .as_array_mut()
                    .unwrap()
                    .push(row);
                wire["design"]["scopes"][0]["current"] =
                    json!([{"at":last,"bodies":[body],"poses":[],"status":"current"}]);
                let mut pick = json!({"target":{"kind":"native","value":{}},
                    "native":{"codec":"f3d","value":{"kind":"integers","value":[7]}}});
                if named {
                    pick["resolved"] = json!([{"kind":"body","value":body}]);
                }
                let step = wire["design"]["features"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["id"] == design::feature_id(2))
                    .unwrap();
                step["definition"]["operation"]["value"]["output"]["boolean"] = json!({
                    "kind":"apply","op":{"kind":op},
                    "targets":{"kind":"selected","at":{"kind":"input"},
                        "picks":{"kind":"named","value":[pick]}}});
                whole = wire.clone();
            });
            let index = stored_states::Index::new(&crate::test_products::read(&whole)).unwrap();
            let mut bodies = index.feature_bodies[&design::feature_id(2)].clone();
            let body = whole["design"]["scopes"][0]["current"][0]["bodies"][0]
                .as_str()
                .unwrap();
            assert!(bodies.remove(body), "{bodies:?}");
            (part, bodies.into_iter().collect::<Vec<_>>())
        };
        for op in ["cut", "intersect"] {
            let (part, others) = changed(op, true, passing);
            assert!(others.is_empty(), "{op}: {others:?}");
            let id = design::feature_id(2);
            assert!(feature_ids(&part).contains(&id), "{op}");
            assert_eq!(refusal(&part, &id), None, "{op}");
        }
        // A body the finished design holds in another part was changed with it. A join can use
        // the other body up, and an unread pick can name it.
        for (op, named, beside) in [
            ("cut", true, copy),
            ("join", true, passing),
            ("cut", false, passing),
        ] {
            assert_eq!(changed(op, named, beside).1, [beside], "{op} {named}");
        }
    }

    #[test]
    fn root_timeline_steps_follow_stored_body_identity_at_the_same_place() {
        use crate::design_history::tests as design;
        let part = root_timeline_part(false, false, true, false);
        let expected = vec![
            design::feature_id(4),
            design::feature_id(1),
            design::feature_id(5),
            design::feature_id(2),
        ];
        assert_eq!(
            feature_ids(&part),
            expected,
            "typed feature ids: {:?}; scope count: {}",
            part.ir
                .design
                .features
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            part.ir.design.scopes.len()
        );
        assert!(part.ir.design.features.iter().all(|feature| {
            feature.component.as_ref().map(|id| id.as_str()) == Some("f3d:model:component#block")
        }));
        for (number, builder) in [(1, 4), (2, 5)] {
            let sketch = part
                .ir
                .design
                .sketches
                .iter()
                .find(|sketch| sketch.id.as_str() == design::sketch_id(number))
                .unwrap();
            let actual = serde_json::to_value(&sketch.plane).unwrap();
            let expected = design::square_sketch(number, builder).0;
            assert_eq!(actual.get("resolved"), expected["plane"].get("resolved"));
        }
        let explicit = root_timeline_part(false, false, true, true);
        assert_eq!(feature_ids(&explicit), feature_ids(&part));
        assert!(part
            .ir
            .design
            .sketches
            .iter()
            .any(|s| s.id.as_str() == design::sketch_id(2)));
        assert!(part
            .ir
            .design
            .sketches
            .iter()
            .any(|s| s.id.as_str() == design::sketch_id(1)));
        // A component moved since: the stored faces show the sketch where the body still is.
        let part = root_timeline_part(true, false, true, false);
        assert_eq!(refusal(&part, &design::feature_id(1)), None);
        assert_eq!(feature_ids(&part), feature_ids(&explicit));
        // Without stored states nothing shows where the step was made.
        let part = root_timeline_part(false, false, false, false);
        assert!(!feature_ids(&part).contains(&design::feature_id(1)));
        // The first step also built a body outside the part, whose second step needs the body
        // it left: the part names it and stops there, rather than building on another shape.
        let part = root_timeline_part(false, true, true, false);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some("it changes this part's body and a body outside the part; a step shared by several parts is not supported yet")
        );
        assert_eq!(refusal(&part, &design::feature_id(2)), None);
        assert!(feature_ids(&part).contains(&design::feature_id(2)));
    }

    #[test]
    fn a_design_inserted_twice_keeps_the_steps_of_its_parts() {
        use crate::design_history::tests as design;
        let once = root_timeline_part(false, false, true, false);
        let twice = root_timeline_part_placed(false, false, true, false, Some(0.0));
        assert_eq!(feature_ids(&twice), feature_ids(&once));
        for number in [1, 2] {
            let plane = |part: &Model| {
                part.ir
                    .design
                    .sketches
                    .iter()
                    .find(|sketch| sketch.id.as_str() == design::sketch_id(number))
                    .map(|sketch| serde_json::to_value(&sketch.plane).unwrap())
            };
            assert!(plane(&twice).is_some());
            assert_eq!(plane(&twice), plane(&once));
        }
        // The two insertions hold the component in different places. The stored faces still show
        // where each sketch is in the component's own coordinates.
        let apart = root_timeline_part_placed(false, false, true, false, Some(8.0));
        assert_eq!(feature_ids(&apart), feature_ids(&once));
        for number in [1, 2] {
            let plane = |part: &Model| {
                part.ir
                    .design
                    .sketches
                    .iter()
                    .find(|sketch| sketch.id.as_str() == design::sketch_id(number))
                    .map(|sketch| serde_json::to_value(&sketch.plane).unwrap())
            };
            assert_eq!(plane(&apart), plane(&once));
        }
    }

    /// Why the slice `part` holds `step` as a refused step, when it does.
    fn refusal(part: &Model, step: &str) -> Option<String> {
        let feature = part
            .ir
            .design
            .features
            .iter()
            .find(|feature| feature.id.as_str() == step)?;
        serde_json::to_value(&feature.definition)
            .unwrap()
            .pointer("/operation/value/source_settings/dutchman:validation_reason/value/value")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    /// The step that builds Block's 10 mm cube: a box whose corner is at this x, or an extrude of
    /// a square whose corner is there.
    #[derive(Clone, Copy)]
    enum First {
        Box(f64),
        Extrude(f64),
    }

    /// The slice of `Block`, whose body `first` built, a step of the document's own timeline
    /// without a stated owner. Block is placed once for each of `places`, along x. With `cut`, a
    /// step Block owns changes the body afterwards.
    fn block_from(first: First, places: &[f64], cut: bool) -> Model {
        block_recording(first, places, cut, false)
    }

    /// [`block_from`]; with `records_body`, the step also records Block's body as its output.
    fn block_recording(first: First, places: &[f64], cut: bool, records_body: bool) -> Model {
        block_stating(first, places, cut, records_body, |_| {})
    }

    /// [`block_recording`] after `edit` has changed the design.
    fn block_stating(
        first: First,
        places: &[f64],
        cut: bool,
        records_body: bool,
        edit: impl FnOnce(&mut Value),
    ) -> Model {
        block_noting(first, places, cut, records_body, None, edit).0
    }

    /// [`block_stating`], and the steps whose sketch isn't certain to be where it was. `stored` is
    /// where the source places the component `other` along x, when the design shows it elsewhere.
    fn block_noting(
        first: First,
        places: &[f64],
        cut: bool,
        records_body: bool,
        stored: Option<f64>,
        edit: impl FnOnce(&mut Value),
    ) -> (Model, BTreeSet<String>) {
        use crate::design_history::tests as design;
        let size = json!({"kind": "literal", "value": 10.0});
        let axis = design::xyz;
        let mut sketches = Vec::new();
        let mut features = match first {
            First::Box(x) => vec![design::feature(
                1,
                "Box",
                json!({"kind": "primitive", "value": {
                    "shape": {"kind": "box", "value": {"size": [size, size, size]}},
                    "placement": design::construction(json!({
                        "origin": axis([x, 0.0, 0.0]), "x_axis": axis([1.0, 0.0, 0.0]),
                        "y_axis": axis([0.0, 1.0, 0.0]), "z_axis": axis([0.0, 0.0, 1.0])})),
                    "output": design::output(design::new_body()),
                    "native_options": {}, "source_settings": {}}}),
            )],
            First::Extrude(x) => {
                let mut square = design::square_sketch(3, 4);
                square.0["plane"]["resolved"]["origin"] = axis([x, 0.0, 0.0]);
                sketches.push(square);
                vec![
                    design::feature(
                        4,
                        "Square",
                        json!({"kind": "sketch", "value": design::sketch_id(3)}),
                    ),
                    design::feature(
                        1,
                        "Extrude",
                        design::extrude(3, Some(design::blind(10.0)), design::new_body()),
                    ),
                ]
            }
        };
        if cut {
            features.push(design::feature(
                2,
                "Cut",
                design::extrude(1, Some(design::blind(2.0)), design::cut()),
            ));
            sketches.push(design::square_sketch(1, 2));
        }
        let mut model =
            component_histories(design::scopes(features, sketches, &[]), "other", false, 0);
        let block = "f3d:model:component#block";
        let root = "synthetic:fixture:definition#file";
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let body = wire["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == block)
            .unwrap()["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        wire["design"]["scopes"][0]["definition"] = json!(root);
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            let feature = feature.as_object_mut().unwrap();
            feature.remove("component");
            if feature["id"] == design::feature_id(2) {
                feature.insert("component".to_owned(), json!(block));
            }
        }
        let mut records = wire["geometry"].clone();
        records["bodies"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["id"] == body);
        let state = |n: u32, base: Value, records: Value| {
            json!({"id": format!("test:design:evaluation#after-{n}"), "scope": root,
                "status": "current",
                "of": {"kind": "state", "value": {"kind": "after",
                    "value": {"kind": "feature", "value": design::feature_id(n)}}},
                "content": {"base": base, "delta": {"records": records, "removed": [],
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
        };
        let mut states = Vec::new();
        if cut {
            // The body before the cut has one face of another name.
            let face = records["faces"][0]["id"].as_str().unwrap().to_owned();
            let earlier: Value = serde_json::from_str(
                &records
                    .to_string()
                    .replace(&format!("\"{face}\""), &format!("\"{face}-earlier\"")),
            )
            .unwrap();
            let mut after = state(
                2,
                json!({"kind": "evaluation", "value": "test:design:evaluation#after-1"}),
                records,
            );
            after["content"]["delta"]["removed"] =
                json!([{"kind": "face", "value": format!("{face}-earlier")}]);
            states.push(state(1, json!({"kind": "empty"}), earlier));
            states.push(after);
        } else {
            states.push(state(1, json!({"kind": "empty"}), records));
        }
        wire["design"]["evaluations"] = json!(states);
        edit(&mut wire);
        *model.ir = crate::test_products::read(&wire);
        let mut document = placed_document(&model);
        let occurrences = document["model"]["occurrences"].as_array_mut().unwrap();
        let template = occurrences
            .iter()
            .find(|row| definition_key(row) == Some(block))
            .unwrap()
            .clone();
        occurrences.retain(|row| definition_key(row) != Some(block));
        for (n, x) in places.iter().enumerate() {
            let mut placed = template.clone();
            placed["id"] = json!(format!("synthetic:fixture:occurrence#block-{n}"));
            placed["transform"][0][3] = json!(x);
            occurrences.push(placed);
        }
        if records_body {
            let step = document["model"]["features"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == design::feature_id(1))
                .unwrap();
            step["outputs"] = json!([body]);
        }
        let occurrences = document["model"]["occurrences"].as_array().unwrap();
        let mut elsewhere = occurrences
            .iter()
            .find(|row| definition_key(row) == Some(OTHER))
            .unwrap()
            .clone();
        if let Some(x) = stored {
            elsewhere["transform"][0][3] = json!(x);
        }
        let mut slices = slicing::Index::value(&document).unwrap();
        if stored.is_some() {
            let id = elsewhere["id"].as_str().unwrap();
            slices.rows.get_mut(id).unwrap().row = &elsewhere;
        }
        let part = slice(
            &model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition(block),
            "Block".to_owned(),
            true,
        )
        .unwrap();
        let noted = slices.unproven_picks.lock().unwrap().clone();
        (part, noted)
    }

    /// The slice of Block, whose steps take a square from the component `other`, placed at x = 30.
    /// The square's corner is at `corner` along x in the coordinates of `other`. Block is at each of
    /// `places` along x, and its body, a cube, at the origin of its coordinates. `cut` adds a second
    /// step, and `edit` changes the design last.
    fn shared_square_part(
        corner: f64,
        places: &[f64],
        cut: bool,
        edit: impl FnOnce(&mut Value),
    ) -> Model {
        shared_square_noting(corner, places, cut, None, edit).0
    }

    /// [`shared_square_part`], with what [`block_noting`] gives.
    fn shared_square_noting(
        corner: f64,
        places: &[f64],
        cut: bool,
        stored: Option<f64>,
        edit: impl FnOnce(&mut Value),
    ) -> (Model, BTreeSet<String>) {
        use crate::design_history::tests as design;
        block_noting(First::Extrude(corner), places, cut, false, stored, |wire| {
            for feature in wire["design"]["features"].as_array_mut().unwrap() {
                let owner = if feature["id"] == design::feature_id(4) {
                    OTHER
                } else {
                    BLOCK
                };
                feature["component"] = json!(owner);
            }
            edit(wire);
        })
    }

    /// Where `part` holds the corner of the shared square.
    fn square_corner(part: &Model) -> [f64; 3] {
        use crate::design_history::tests as design;
        assert!(feature_ids(part).contains(&design::feature_id(4)));
        let sketch = part
            .ir
            .design
            .sketches
            .iter()
            .find(|sketch| sketch.id.as_str() == design::sketch_id(3))
            .expect("the sketch of the other component is taken over");
        let plane = serde_json::to_value(&sketch.plane).unwrap();
        ["x", "y", "z"].map(|axis| plane["resolved"]["origin"][axis].as_f64().unwrap())
    }

    /// The operation of feature `n`.
    fn operation(wire: &mut Value, n: u32) -> &mut Value {
        let id = crate::design_history::tests::feature_id(n);
        let features = wire["design"]["features"].as_array_mut().unwrap();
        &mut features.iter_mut().find(|row| row["id"] == id).unwrap()["definition"]["operation"]
    }

    /// States for extrude `n` that the component of its sketch stood at `at` in the step's
    /// component when the profile was picked, `mirrored` or not, as cadmpeg does.
    fn pick_at(wire: &mut Value, n: u32, at: [f64; 3], mirrored: bool) {
        use crate::design_history::tests::xyz;
        let up = if mirrored { -1.0 } else { 1.0 };
        let extrude = &mut operation(wire, n)["value"];
        extrude["native_options"]["f3d:ProfilePlacement"] = json!({"kind": "frame", "value": {
            "origin": xyz(at), "x_axis": xyz([1.0, 0.0, 0.0]), "y_axis": xyz([0.0, 1.0, 0.0]),
            "z_axis": xyz([0.0, 0.0, up])}});
        extrude["profile"]["picks"]["value"][0]["context"] = json!({"kind": "in_context",
            "value": {"assembly": {"definition": "synthetic:fixture:definition#file"},
                "own": [{"occurrence":
                    {"kind": "occurrence", "value": "f3d:model:occurrence#0"}}],
                "target": [{"occurrence":
                    {"kind": "occurrence", "value": "f3d:model:occurrence#1"}}]}});
    }

    /// [`pick_at`] for a step of the root, which names the occurrence of `component` below it.
    fn pick_from_root(wire: &mut Value, n: u32, at: [f64; 3], component: u32) {
        pick_at(wire, n, at, false);
        operation(wire, n)["value"]["profile"]["picks"]["value"][0]["context"] = json!({
            "kind": "occurrence", "value": [{"occurrence": {"kind": "occurrence",
                "value": format!("f3d:model:occurrence#{component}")}}]});
    }

    /// Puts feature `n` into `component`, or into the root.
    fn owner(wire: &mut Value, n: u32, component: Option<&str>) {
        let id = crate::design_history::tests::feature_id(n);
        let features = wire["design"]["features"].as_array_mut().unwrap();
        let feature = features.iter_mut().find(|row| row["id"] == id).unwrap();
        let fields = feature.as_object_mut().unwrap();
        fields.remove("component");
        if let Some(component) = component {
            fields.insert("component".to_owned(), json!(component));
        }
    }

    const OTHER: &str = "f3d:model:component#other";

    /// Whether `part` converts step `n`, with nothing left in it of where its profile was picked.
    fn takes(part: &Model, n: u32) -> bool {
        use crate::design_history::tests as design;
        let id = design::feature_id(n);
        let step = part
            .ir
            .design
            .features
            .iter()
            .find(|row| row.id.as_str() == id);
        let step = serde_json::to_string(&step.expect("the part holds the step").definition);
        let step = step.unwrap();
        assert!(
            !step.contains("ProfilePlacement") && !step.contains("context"),
            "{step}"
        );
        refusal(part, &id).is_none()
    }

    fn assert_corner(part: &Model, expected: [f64; 3]) {
        let found = square_corner(part);
        for (at, expected) in found.into_iter().zip(expected) {
            assert!((at - expected).abs() < 1e-9, "{found:?}");
        }
    }

    /// Why the history of `part` doesn't convert step `n`, when it doesn't.
    fn stop(part: &Model, n: u32) -> Option<String> {
        let id = crate::design_history::tests::feature_id(n);
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let rows = wire["model"]["features"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == id).unwrap();
        let value = &row["definition"]["value"];
        let why = value["value"]["projection_reason"].as_str();
        assert!(why.is_some() || value["kind"] == "extrude", "{row}");
        why.map(str::to_owned)
    }

    /// Makes extrude `n` take the shared square by its boundary, as one region.
    fn pick_region(wire: &mut Value, n: u32) {
        use crate::design_history::tests as design;
        let sides: Vec<Value> = (0..4)
            .map(|side| json!({"entity": format!("test:design:sketch-entity#3{side}")}))
            .collect();
        operation(wire, n)["value"]["profile"] = json!({"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [{"target": {"kind": "sketch_region",
                "value": {"sketch": design::sketch_id(3),
                    "region": {"outer": sides, "holes": []}}}}]}});
    }

    /// Takes the target out of the component that the profile of step `n` names: the sketch then
    /// lies in the assembly itself.
    fn pick_in_the_assembly(wire: &mut Value, n: u32) {
        let pick = &mut operation(wire, n)["value"]["profile"]["picks"]["value"][0];
        let context = pick["context"]["value"].as_object_mut().unwrap();
        assert!(context.remove("target").is_some());
    }

    #[test]
    fn a_region_of_another_components_sketch_converts_at_the_stated_pick_position() {
        let at = [3.0, 4.0, 5.0];
        let part = shared_square_part(0.0, &[38.0], false, |wire| {
            pick_region(wire, 1);
            pick_at(wire, 1, at, false);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, at);
        assert_eq!(stop(&part, 1), None);
    }

    #[test]
    fn a_region_of_a_sketch_in_the_root_converts_at_the_stated_pick_position() {
        // The current positions would put the square at -38, or at two places.
        for places in [&[38.0][..], &[38.0, 58.0]] {
            let at = [3.0, 4.0, 5.0];
            let part = shared_square_part(0.0, places, false, |wire| {
                owner(wire, 4, None);
                pick_region(wire, 1);
                pick_at(wire, 1, at, false);
                pick_in_the_assembly(wire, 1);
            });
            assert!(takes(&part, 1));
            assert_corner(&part, at);
            assert_eq!(stop(&part, 1), None);
        }
    }

    #[test]
    fn a_step_takes_its_profile_and_its_end_from_another_component_at_the_stated_places() {
        use crate::design_history::tests::{self as design, xyz};
        let surface = json!({"kind": "plane", "origin": xyz([0.0, 0.0, 7.0]),
            "normal": xyz([0.0, 0.0, 1.0]), "u_axis": xyz([1.0, 0.0, 0.0])});
        let at = [3.0, 4.0, 0.0];
        let part = shared_square_part(0.0, &[38.0], false, |wire| {
            pick_region(wire, 1);
            pick_at(wire, 1, at, false);
            let value = &mut operation(wire, 1)["value"];
            value["span"] = json!({"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "to_geometry", "value": {"target": face_in(1, &surface)}}});
            value["native_options"]["f3d:Side1TargetPlacement"] = json!({"kind": "frame",
                "value": {"origin": xyz([0.0, 0.0, 2.0]), "x_axis": xyz([1.0, 0.0, 0.0]),
                    "y_axis": xyz([0.0, 1.0, 0.0]), "z_axis": xyz([0.0, 0.0, 1.0])}});
            wire["design"]["evaluations"] = json!([]);
        });
        assert_corner(&part, at);
        assert_eq!(stop(&part, 1), None);
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let row = row_of(&wire["model"]["features"], &design::feature_id(1)).unwrap();
        let plane = row.pointer("/definition/value/value/extent/side/termination/plane");
        assert_plane(plane.unwrap(), [0.0, 0.0, 9.0], [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_profile_that_names_a_component_without_a_pick_position_stops() {
        for in_root in [false, true] {
            let part = shared_square_part(0.0, &[38.0], false, |wire| {
                pick_region(wire, 1);
                pick_at(wire, 1, [3.0, 4.0, 5.0], false);
                if in_root {
                    owner(wire, 4, None);
                    pick_in_the_assembly(wire, 1);
                }
                let options = &mut operation(wire, 1)["value"]["native_options"];
                *options = json!({});
            });
            let why = stop(&part, 1).unwrap();
            assert!(
                why.contains("the source doesn't state where that component was"),
                "{why}"
            );
        }
    }

    #[test]
    fn a_stated_pick_position_places_a_shared_sketch() {
        // The current positions put the square at -8, whether the design stores the result or not.
        for stored in [false, true] {
            for at in [[3.0, 4.0, 5.0], [0.0; 3]] {
                let part = shared_square_part(0.0, &[38.0], false, |wire| {
                    pick_at(wire, 1, at, false);
                    if !stored {
                        wire["design"]["evaluations"] = json!([]);
                    }
                });
                assert!(takes(&part, 1));
                assert_corner(&part, at);
            }
        }
    }

    /// Names for extrude `n` the step's own occurrence and that of its sketch, which the file stores
    /// at `own` and `target` along x, and states what they give, as a decode does.
    fn pick_standing(wire: &mut Value, n: u32, own: f64, target: f64) {
        pick_at(wire, n, [0.0; 3], false);
        let options = &mut operation(wire, n)["value"]["native_options"];
        options
            .as_object_mut()
            .unwrap()
            .remove("f3d:ProfilePlacement");
        stand(wire, n, own, target, &[]);
        assert!(operation(wire, n).to_string().contains("ProfilePlacement"));
    }

    /// States what the occurrences that the picks of step `n` name give, as [`pick_standing`] does,
    /// after the reader reported `losses`.
    fn stand(
        wire: &mut Value,
        n: u32,
        own: f64,
        target: f64,
        losses: &[cadmpeg_ir::report::loss::LossNote],
    ) {
        // `pick_at` names these two.
        let mut file = wire.clone();
        let rows = file["model"]["occurrences"].as_array_mut().unwrap();
        for (id, x) in [(0, own), (1, target)] {
            let id = format!("f3d:model:occurrence#{id}");
            let row = rows.iter_mut().find(|row| row["id"] == id).unwrap();
            row["transform"] = json!([
                [1.0, 0.0, 0.0, x],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0]
            ]);
        }
        let mut ir = crate::ir_wire::from_value(file).unwrap();
        standing_pick::record(&mut ir, losses);
        let mut file = crate::ir_wire::to_value(&ir).unwrap();
        *operation(wire, n) = operation(&mut file, n).take();
    }

    /// Makes step 1 a loft from the shared square to a sketch of Block. The pick of the square names
    /// the step's occurrence and that of the square, as in [`pick_at`].
    fn loft_from_the_square(wire: &mut Value) {
        use crate::design_history::tests as design;
        pick_at(wire, 1, [0.0; 3], false);
        let named = operation(wire, 1)["value"]["profile"].take();
        let form = |mut profile: Value| {
            profile["kind"] = json!("profile");
            json!({"form": profile})
        };
        *operation(wire, 1) = json!({"kind": "loft", "value": {
            "sections": [form(named), form(design::whole_sketch(1))], "cross": [], "guides": [],
            "shape": {}, "output": design::output(design::new_body()),
            "native_options": {}, "source_settings": {}}});
        wire["design"]["evaluations"] = json!([]);
    }

    #[test]
    fn the_occurrence_a_loft_section_names_places_its_sketch() {
        // Of several copies, the one the pick was made in counts.
        for (shown, own, corner) in [
            (&[38.0][..], 38.0, -8.0),
            (&[538.0, 938.0], 538.0, -508.0),
            (&[538.0, 938.0], 938.0, -908.0),
        ] {
            let part = shared_square_part(0.0, shown, true, |wire| {
                loft_from_the_square(wire);
                stand(wire, 1, own, 30.0, &[]);
                assert!(operation(wire, 1).to_string().contains("section_place"));
            });
            assert!(takes(&part, 1), "{shown:?}");
            let step = serde_json::to_string(&part.ir.design.features).unwrap();
            assert!(!step.contains("section_place"), "{step}");
            assert_corner(&part, [corner, 0.0, 0.0]);
        }
    }

    #[test]
    fn a_loft_section_that_the_part_holds_elsewhere_keeps_its_component() {
        use crate::design_history::tests as design;
        // The square is Block's own, and the loft took it as another copy of Block shows it.
        let part = shared_square_part(0.0, &[38.0, 58.0], true, |wire| {
            owner(wire, 4, Some(BLOCK));
            loft_from_the_square(wire);
            stand(wire, 1, 38.0, 58.0, &[]);
        });
        assert_corner(&part, [0.0; 3]);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some(picked_place::ELSEWHERE)
        );
    }

    #[test]
    fn a_loft_section_in_a_component_the_reader_doubts_states_no_place() {
        use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};
        let id = crate::design_history::tests::feature_id(1);
        shared_square_part(0.0, &[38.0], true, |wire| {
            loft_from_the_square(wire);
            let before = operation(wire, 1).clone();
            let loss = LossNote::new(
                NamespacedLossKind::new_owned(
                    "f3d".to_owned(),
                    "feature.design-operand-omitted".to_owned(),
                    LossTaxonomy::GeometryNotTransferred,
                )
                .unwrap(),
                format!(
                    "feature {id}: the design operation does not state the component that holds \
                     a selection of the feature."
                ),
            );
            stand(wire, 1, 38.0, 30.0, &[loss]);
            assert_eq!(*operation(wire, 1), before);
        });
    }

    #[test]
    fn the_occurrences_a_pick_names_place_its_sketch() {
        // Of several copies, the one the pick was made in counts. Where the design shows the
        // components now says nothing about the pick.
        for (shown, own, corner) in [
            (&[38.0][..], 38.0, -8.0),
            (&[538.0, 938.0], 538.0, -508.0),
            (&[538.0, 938.0], 938.0, -908.0),
            (&[58.0], 38.0, -8.0),
        ] {
            let part = shared_square_part(0.0, shown, false, |wire| {
                pick_standing(wire, 1, own, 30.0);
                wire["design"]["evaluations"] = json!([]);
            });
            assert!(takes(&part, 1));
            assert_corner(&part, [corner, 0.0, 0.0]);
        }
    }

    #[test]
    fn a_sketch_of_the_parts_component_named_in_another_copy_stops_the_step() {
        use crate::design_history::tests as design;
        let part = shared_square_part(0.0, &[38.0, 58.0], false, |wire| {
            owner(wire, 4, Some(BLOCK));
            pick_standing(wire, 1, 38.0, 58.0);
        });
        assert_corner(&part, [0.0; 3]);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some(picked_place::ELSEWHERE)
        );
    }

    #[test]
    fn a_stated_pick_position_places_a_sketch_that_nothing_else_places() {
        use crate::design_history::tests as design;
        // Block is placed twice, and the square fits its body from neither place.
        let part = |stated: bool| {
            shared_square_part(0.0, &[538.0, 938.0], false, |wire| {
                wire["design"]["evaluations"] = json!([]);
                if stated {
                    pick_at(wire, 1, [3.0, 4.0, 5.0], false);
                }
            })
        };
        assert!(!feature_ids(&part(false)).contains(&design::feature_id(4)));
        let part = part(true);
        assert!(takes(&part, 1));
        assert_corner(&part, [3.0, 4.0, 5.0]);
    }

    #[test]
    fn a_stated_pick_position_that_is_no_placement_counts_as_not_stated() {
        for stored in [false, true] {
            let part = shared_square_part(0.0, &[38.0], false, |wire| {
                pick_at(wire, 1, [3.0, 4.0, 5.0], true);
                if !stored {
                    wire["design"]["evaluations"] = json!([]);
                }
            });
            assert!(takes(&part, 1));
            assert_corner(&part, [-8.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn a_step_that_needs_a_shared_sketch_at_another_place_stops() {
        use crate::design_history::tests as design;
        let (near, far) = ([3.0, 0.0, 0.0], [20.0, 0.0, 0.0]);
        let current = [-8.0, 0.0, 0.0];
        for (first, second, corner, stops) in [
            (Some(near), Some(near), near, false),
            (Some(near), Some(far), near, true),
            (Some(near), None, near, true),
            (None, Some(far), current, true),
            (None, None, current, false),
        ] {
            let part = shared_square_part(0.0, &[38.0], true, |wire| {
                operation(wire, 2)["value"]["profile"] = design::whole_sketch(3);
                for (n, at) in [(1, first), (2, second)] {
                    if let Some(at) = at {
                        pick_at(wire, n, at, false);
                    }
                }
                wire["design"]["evaluations"] = json!([]);
            });
            assert_corner(&part, corner);
            assert!(takes(&part, 1), "{first:?} {second:?}");
            assert_eq!(takes(&part, 2), !stops, "{first:?} {second:?}");
            if stops {
                assert_eq!(
                    refusal(&part, &design::feature_id(2)).as_deref(),
                    Some(picked_place::ELSEWHERE)
                );
            }
        }
    }

    #[test]
    fn a_step_that_picked_the_parts_sketch_through_another_copy_stops() {
        use crate::design_history::tests as design;
        // Block is placed twice, and its step took the sketch that it sees in the other copy.
        let part = shared_square_part(0.0, &[38.0, 58.0], false, |wire| {
            owner(wire, 4, Some(BLOCK));
            pick_at(wire, 1, [3.0, 0.0, 0.0], false);
        });
        assert_corner(&part, [0.0; 3]);
        assert!(!takes(&part, 1));
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some(picked_place::ELSEWHERE)
        );
    }

    #[test]
    fn a_root_step_leaves_the_sketch_of_a_part_that_moved_since_in_the_part() {
        // Block stood 5 along the root's x axis when the root's step took its sketch. It stands
        // at 8 now, or where the root is.
        for place in [8.0, 0.0] {
            for stated in [false, true] {
                let part = block_stating(First::Extrude(0.0), &[place], false, false, |wire| {
                    owner(wire, 4, Some(BLOCK));
                    if stated {
                        pick_from_root(wire, 1, [5.0, 0.0, 0.0], 0);
                    }
                });
                assert!(takes(&part, 1), "{place} {stated}");
                assert_corner(&part, [0.0; 3]);
            }
        }
    }

    #[test]
    fn a_root_step_places_the_sketch_of_a_third_component_where_its_faces_prove_it() {
        use crate::design_history::tests as design;
        // Block stands at 8, and the square is drawn at -3 in its component, which stood at 11
        // at the pick. Without that, no place puts the square under Block's body.
        for stated in [None, Some(11.0), Some(12.0)] {
            let part = block_stating(First::Extrude(-3.0), &[8.0], false, false, |wire| {
                owner(wire, 4, Some(OTHER));
                if let Some(x) = stated {
                    pick_from_root(wire, 1, [x, 0.0, 0.0], 1);
                }
            });
            let proven = stated == Some(11.0);
            assert_eq!(feature_ids(&part).contains(&design::feature_id(1)), proven);
            if proven {
                assert!(takes(&part, 1));
                assert_corner(&part, [0.0; 3]);
            }
        }
    }

    #[test]
    fn a_place_beside_the_new_faces_does_not_beat_the_one_that_fits() {
        // Block and the component of the square both stood at 10 at the pick, and Block stands
        // at 33 now. At 10 in Block the square has a side on the body and two along its planes,
        // but it is the body's bottom.
        let part = block_stating(First::Extrude(0.0), &[33.0], false, false, |wire| {
            owner(wire, 4, Some(OTHER));
            pick_from_root(wire, 1, [10.0, 0.0, 0.0], 1);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0; 3]);
    }

    /// The identities of features `steps`.
    fn steps(steps: &[u32]) -> BTreeSet<String> {
        let id = |n: &u32| crate::design_history::tests::feature_id(*n);
        steps.iter().map(id).collect()
    }

    #[test]
    fn a_sketch_that_goes_elsewhere_than_the_stated_place_is_noted() {
        // The stated place is the one the components have now, -3 in Block. The faces don't show
        // the square there, but where its own coordinates put it, and there it goes.
        let root_step = |x: f64, corner: f64| {
            let place = First::Extrude(corner);
            block_noting(place, &[33.0], false, false, None, |wire| {
                owner(wire, 4, Some(OTHER));
                pick_from_root(wire, 1, [x, 0.0, 0.0], 1);
            })
        };
        let (part, noted) = root_step(30.0, 0.0);
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0; 3]);
        assert_eq!(noted, steps(&[1]));
        // Proven by its faces: drawn at -3 in a component that stood at 36.
        let (part, noted) = root_step(36.0, -3.0);
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0; 3]);
        assert_eq!(noted, steps(&[]));
    }

    #[test]
    fn a_sketch_without_a_stated_place_is_noted_when_its_component_is_shown_elsewhere() {
        // Both components are stored at 38, and the design shows the one of the square at 30.
        for (stored, noted) in [(Some(38.0), steps(&[1])), (None, steps(&[]))] {
            let (part, found) = shared_square_noting(0.0, &[38.0], false, stored, |_| {});
            assert!(takes(&part, 1));
            assert_corner(&part, [-8.0, 0.0, 0.0]);
            assert_eq!(found, noted);
            // A stated place doesn't depend on where the component is shown.
            let (part, found) = shared_square_noting(0.0, &[38.0], false, stored, |wire| {
                pick_at(wire, 1, [3.0, 4.0, 5.0], false);
            });
            assert_corner(&part, [3.0, 4.0, 5.0]);
            assert_eq!(found, steps(&[]));
        }
    }

    #[test]
    fn a_stated_place_in_a_component_the_reader_doubts_is_used_and_noted() {
        use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};
        let at = [3.0, 4.0, 5.0];
        for (operand, noted) in [
            (
                "the component that holds the profile selection",
                steps(&[1]),
            ),
            ("the component that holds the start face", steps(&[])),
        ] {
            let (part, found) = shared_square_noting(0.0, &[38.0], false, None, |wire| {
                pick_at(wire, 1, at, false);
                // A design from an archive names no component.
                let pick = &mut operation(wire, 1)["value"]["profile"]["picks"]["value"][0];
                pick.as_object_mut().unwrap().remove("context");
                let loss = LossNote::new(
                    NamespacedLossKind::new_owned(
                        "f3d".to_owned(),
                        "feature.design-operand-omitted".to_owned(),
                        LossTaxonomy::GeometryNotTransferred,
                    )
                    .unwrap(),
                    format!(
                        "feature {}: the design operation does not state {operand}.",
                        crate::design_history::tests::feature_id(1)
                    ),
                );
                let mut ir = crate::ir_wire::from_value(wire.clone()).unwrap();
                standing_pick::record(&mut ir, &[loss]);
                *wire = crate::ir_wire::to_value(&ir).unwrap();
            });
            assert!(takes(&part, 1));
            assert_corner(&part, at);
            assert_eq!(found, noted);
            let kept = serde_json::to_string(&part.ir.design.features).unwrap();
            assert!(!kept.contains("profile_place_doubt"));
        }
    }

    #[test]
    fn a_suppressed_step_that_took_the_sketch_elsewhere_is_noted() {
        use crate::design_history::tests as design;
        let near = [3.0, 0.0, 0.0];
        for (at, noted) in [([20.0, 0.0, 0.0], steps(&[2])), (near, steps(&[]))] {
            let (part, found) = shared_square_noting(0.0, &[38.0], true, None, |wire| {
                operation(wire, 2)["value"]["profile"] = design::whole_sketch(3);
                pick_at(wire, 1, near, false);
                pick_at(wire, 2, at, false);
                let id = design::feature_id(2);
                let features = wire["design"]["features"].as_array_mut().unwrap();
                let step = features.iter_mut().find(|row| row["id"] == id).unwrap();
                step["suppressed"] = json!({"kind": "literal", "value": true});
                wire["design"]["evaluations"] = json!([]);
            });
            assert!(takes(&part, 1) && takes(&part, 2));
            assert_corner(&part, near);
            assert_eq!(found, noted);
        }
    }

    #[test]
    fn a_root_step_that_can_have_seen_the_parts_sketch_in_another_copy_is_noted() {
        // The root's step saw Block's sketch at 5. Block stands at 8: it moved since, and its
        // sketch with it. With two copies, neither of them is where the step saw it.
        for (places, noted) in [(&[8.0][..], steps(&[])), (&[8.0, 58.0], steps(&[1]))] {
            let (at, place) = (5.0, First::Extrude(0.0));
            let (part, found) = block_noting(place, places, false, false, None, |wire| {
                owner(wire, 4, Some(BLOCK));
                pick_from_root(wire, 1, [at, 0.0, 0.0], 0);
            });
            assert!(takes(&part, 1));
            assert_corner(&part, [0.0; 3]);
            assert_eq!(found, noted);
        }
    }

    /// Places Block as [`TURNED`] does.
    fn turn_block(wire: &mut Value) {
        for row in wire["model"]["occurrences"].as_array_mut().unwrap() {
            if row["prototype"] == BLOCK {
                for (r, line) in TURNED.iter().enumerate() {
                    for (c, value) in line.iter().enumerate() {
                        row["transform"][r][c] = json!(value);
                    }
                }
            }
        }
    }

    /// Gives the frame that step `n` states these axes.
    fn turn_frame(wire: &mut Value, n: u32, axes: [[f64; 3]; 3]) {
        let options = &mut operation(wire, n)["value"]["native_options"];
        let frame = &mut options["f3d:ProfilePlacement"]["value"];
        for (key, axis) in ["x_axis", "y_axis", "z_axis"].into_iter().zip(axes) {
            frame[key] = crate::design_history::tests::xyz(axis);
        }
    }

    /// Makes the far side of Block's cube the round side of a part turn about its y axis, in the
    /// state after step `n`.
    fn round_far_side(wire: &mut Value, n: u32) {
        use crate::design_history::tests as design;
        let states = &mut wire["design"]["evaluations"];
        let records = &mut states[n as usize - 1]["content"]["delta"]["records"];
        let far = records["surfaces"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| {
                let plane = &row["geometry"]["value"];
                plane["normal"]["x"].as_f64().is_some_and(|x| x.abs() > 0.5)
                    && plane["origin"]["x"].as_f64().is_some_and(|x| x > 5.0)
            })
            .unwrap();
        far["geometry"] = json!({"kind": "solved", "value": {"kind": "cylinder",
            "origin": design::xyz([0.0; 3]), "axis": design::xyz([0.0, 1.0, 0.0]),
            "ref_direction": design::xyz([1.0, 0.0, 0.0]), "radius": 10.0}});
    }

    /// Makes step `n` a quarter turn of the square, whose corner is at `corner` along x, about its
    /// side there. The pick of the side and the solved axis are in the coordinates of the sketch.
    fn turn_about_side(wire: &mut Value, n: u32, corner: f64) {
        use crate::design_history::tests as design;
        round_far_side(wire, n);
        let mut revolve = design::revolve(3, design::blind(std::f64::consts::FRAC_PI_2));
        let axis = &mut revolve["value"]["axis"];
        axis["resolved"]["origin"] = design::xyz([corner, 0.0, 0.0]);
        axis["inputs"] = json!([{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [{"target": {"kind": "sketch_entity",
                    "value": "test:design:sketch-entity#33"}}]}}}}]);
        *operation(wire, n) = revolve;
    }

    /// Names the component of the profile's pick for the pick of the axis too.
    fn pick_axis_there(wire: &mut Value, n: u32) {
        let revolve = &mut operation(wire, n)["value"];
        let context = revolve["profile"]["picks"]["value"][0]["context"].clone();
        let line = &mut revolve["axis"]["inputs"][0]["reference"]["value"];
        line["picks"]["value"][0]["context"] = context;
    }

    /// Checks the axis that step `n` of `part` turns about, as the history reads it: the reader
    /// refuses an axis that doesn't lie on the line picked for it.
    fn assert_axis(part: &cadmpeg_ir::CadIr, n: u32, origin: [f64; 3], direction: [f64; 3]) {
        let id = crate::design_history::tests::feature_id(n);
        let wire = crate::ir_wire::to_value(part).unwrap();
        let rows = wire["model"]["features"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == id).unwrap();
        let axis = &row["definition"]["value"]["value"]["construction"]["value"]["axis"];
        assert_eq!(axis["reference"]["kind"], "sketch_curves", "{row}");
        for (key, expected) in [("origin", origin), ("direction", direction)] {
            for (at, expected) in ["x", "y", "z"].into_iter().zip(expected) {
                assert!(near_mm(&axis[key][at], expected), "{key}: {axis}");
            }
        }
    }

    #[test]
    fn a_stated_pick_position_turns_the_axis_of_a_revolve_with_its_sketch() {
        let part = shared_square_part(0.0, &[38.0], false, |wire| {
            turn_about_side(wire, 1, 0.0);
            pick_at(wire, 1, [3.0, 4.0, 5.0], false);
            pick_axis_there(wire, 1);
            turn_frame(
                wire,
                1,
                [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            );
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [3.0, 4.0, 5.0]);
        assert_axis(&part.ir, 1, [3.0, 4.0, 5.0], [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn an_axis_stays_where_the_stated_pick_position_does_not_count() {
        // Not a placement, and both components stand at one place now.
        let part = shared_square_part(0.0, &[30.0], false, |wire| {
            turn_about_side(wire, 1, 0.0);
            pick_at(wire, 1, [3.0, 4.0, 5.0], true);
            pick_axis_there(wire, 1);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0; 3]);
        assert_axis(&part.ir, 1, [0.0; 3], [0.0, 1.0, 0.0]);
        // A step of the root took the part's own sketch, and the part moved since.
        let part = block_stating(First::Extrude(0.0), &[8.0], false, false, |wire| {
            owner(wire, 4, Some(BLOCK));
            turn_about_side(wire, 1, 0.0);
            pick_from_root(wire, 1, [5.0, 0.0, 0.0], 0);
            pick_axis_there(wire, 1);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0; 3]);
        assert_axis(&part.ir, 1, [0.0; 3], [0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_root_revolve_turns_a_third_components_axis_into_a_turned_part() {
        use crate::design_history::tests as design;
        // In Block the square lies turned over about its x direction, with its side on Block's
        // y axis: (x, y, z) goes to (x + 3, 10 - y, -z), and from there by TURNED to the root.
        // Not turned over, the square covers the same face of Block, but turns away from it.
        let over = [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
        let away = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        for (at, axes, proven) in [(-2.0, over, true), (-1.0, over, false), (8.0, away, false)] {
            let part = block_stating(First::Extrude(-3.0), &[8.0], false, false, |wire| {
                owner(wire, 4, Some(OTHER));
                turn_block(wire);
                turn_about_side(wire, 1, -3.0);
                pick_from_root(wire, 1, [at, 3.0, 0.0], 1);
                pick_axis_there(wire, 1);
                turn_frame(wire, 1, axes);
            });
            assert_eq!(feature_ids(&part).contains(&design::feature_id(1)), proven);
            if proven {
                assert!(takes(&part, 1));
                assert_corner(&part, [0.0, 10.0, 0.0]);
                assert_axis(&part.ir, 1, [0.0, 10.0, 0.0], [0.0, -1.0, 0.0]);
            }
        }
    }

    #[test]
    fn an_axis_in_a_second_sketch_moves_with_both() {
        use crate::design_history::tests as design;
        // The axis is the left side of another square of the same component, 20 below the first.
        let part = shared_square_part(0.0, &[38.0], false, |wire| {
            let (mut sketch, entities) = design::square_sketch(5, 6);
            sketch["plane"]["resolved"]["origin"] = design::xyz([0.0, -20.0, 0.0]);
            let layer = &mut wire["design"];
            layer["sketches"].as_array_mut().unwrap().push(sketch);
            let curves = layer["sketch_entities"].as_array_mut().unwrap();
            curves.extend(entities);
            let operation = json!({"kind": "sketch", "value": design::sketch_id(5)});
            let mut step = design::feature(6, "Axis", operation);
            step["component"] = json!(OTHER);
            layer["features"].as_array_mut().unwrap().push(step);
            let members = layer["containers"][0]["value"]["members"]
                .as_array_mut()
                .unwrap();
            members.insert(
                0,
                json!({"kind": "feature", "value": design::feature_id(6)}),
            );
            turn_about_side(wire, 1, 0.0);
            let line = &mut operation_of_axis(wire)["target"]["value"];
            *line = json!("test:design:sketch-entity#53");
            pick_at(wire, 1, [3.0, 4.0, 5.0], false);
            pick_axis_there(wire, 1);
            turn_frame(
                wire,
                1,
                [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            );
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [3.0, 4.0, 5.0]);
        let plane = sketch_plane(&part.ir, 5);
        for (axis, expected) in [("x", 23.0), ("y", 4.0), ("z", 5.0)] {
            assert!(near_mm(&plane["origin"][axis], expected), "{plane}");
        }
        assert_axis(&part.ir, 1, [3.0, 4.0, 5.0], [-1.0, 0.0, 0.0]);
    }

    /// The pick of the axis of step 1.
    fn operation_of_axis(wire: &mut Value) -> &mut Value {
        let line = &mut operation(wire, 1)["value"]["axis"]["inputs"][0]["reference"]["value"];
        &mut line["picks"]["value"][0]
    }

    #[test]
    fn a_visiting_revolve_brings_its_axis_with_its_sketch() {
        // The root holds the square. The other component, which has a body, stands where Block
        // does and makes the revolve. Both saw the square turned over at their picks.
        let part = shared_square_part(-3.0, &[38.0], true, |wire| {
            owner(wire, 4, None);
            owner(wire, 2, Some(OTHER));
            let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
            let other = definitions.iter_mut().find(|row| row["id"] == OTHER);
            other.unwrap()["bodies"] = json!(["synthetic:copy:body#copy"]);
            for row in wire["model"]["occurrences"].as_array_mut().unwrap() {
                if row["prototype"] == OTHER {
                    row["transform"][0][3] = json!(38.0);
                }
            }
            turn_about_side(wire, 2, -3.0);
            for n in [1, 2] {
                pick_at(wire, n, [3.0, 10.0, 0.0], false);
                let over = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];
                turn_frame(wire, n, over);
            }
            pick_axis_there(wire, 2);
            make_every_face_anew(wire);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [0.0, 10.0, 0.0]);
        let with = part
            .configuration_geometry
            .get(crate::WITH_VISITING_STEPS)
            .expect("the revolve visits the part");
        let plane = sketch_plane(with, 3);
        assert!(near_mm(&plane["origin"]["y"], 10.0), "{plane}");
        assert_axis(with, 2, [0.0, 10.0, 0.0], [0.0, -1.0, 0.0]);
    }

    /// Makes step 2 make every face of the body it changes anew.
    fn make_every_face_anew(wire: &mut Value) {
        let states = &mut wire["design"]["evaluations"];
        let records = states[1]["content"]["delta"]["records"].clone();
        let mut earlier = records.to_string();
        let mut removed = Vec::new();
        for face in face_planes(&records).into_keys() {
            let old = format!("{face}-earlier");
            earlier = earlier.replace(&format!("\"{face}\""), &format!("\"{old}\""));
            removed.push(json!({"kind": "face", "value": old}));
        }
        states[0]["content"]["delta"]["records"] = serde_json::from_str(&earlier).unwrap();
        states[1]["content"]["delta"]["removed"] = json!(removed);
    }

    #[test]
    fn a_turned_sketch_goes_through_the_step_into_a_turned_part() {
        // Block is moved by 8 and turned a quarter turn, and the component of the square was
        // turned a half turn: in Block the square, drawn at -3, lies a quarter turn from there.
        let part = block_stating(First::Extrude(-3.0), &[8.0], false, false, |wire| {
            owner(wire, 4, Some(OTHER));
            turn_block(wire);
            pick_from_root(wire, 1, [5.0, 10.0, 0.0], 1);
            let z = [0.0, 0.0, 1.0];
            turn_frame(wire, 1, [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], z]);
        });
        assert!(takes(&part, 1));
        assert_corner(&part, [10.0, 0.0, 0.0]);
        let plane = sketch_plane(&part.ir, 3);
        assert!(near_mm(&plane["x_axis"]["y"], 1.0), "{plane}");
        assert!(near_mm(&plane["y_axis"]["x"], -1.0), "{plane}");
    }

    #[test]
    fn a_suppressed_step_does_not_say_where_a_shared_sketch_goes() {
        use crate::design_history::tests as design;
        let (near, far) = ([3.0, 0.0, 0.0], [20.0, 0.0, 0.0]);
        for (suppressed, corner) in [(1, far), (2, near)] {
            let part = shared_square_part(0.0, &[38.0], true, |wire| {
                operation(wire, 2)["value"]["profile"] = design::whole_sketch(3);
                pick_at(wire, 1, near, false);
                pick_at(wire, 2, far, false);
                let features = wire["design"]["features"].as_array_mut().unwrap();
                let id = design::feature_id(suppressed);
                let step = features.iter_mut().find(|row| row["id"] == id).unwrap();
                step["suppressed"] = json!({"kind": "literal", "value": true});
                wire["design"]["evaluations"] = json!([]);
            });
            assert_corner(&part, corner);
            assert!(takes(&part, 1) && takes(&part, 2), "{suppressed}");
        }
    }

    #[test]
    fn a_step_of_a_component_with_bodies_visits_only_where_the_part_holds_its_sketch() {
        // The root holds the square. At the picks Block stood where the root is and the other
        // component at -8; both were moved by 38 since. Block's step carries the square in. The
        // cut of the other component needs it there too, or at a place no face shows.
        for (at, visits) in [(8.0, true), (3.0, false)] {
            let part = shared_square_part(0.0, &[38.0], true, |wire| {
                operation(wire, 2)["value"]["profile"] =
                    crate::design_history::tests::whole_sketch(3);
                owner(wire, 4, None);
                owner(wire, 2, Some(OTHER));
                let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
                let other = definitions.iter_mut().find(|row| row["id"] == OTHER);
                other.unwrap()["bodies"] = json!(["synthetic:copy:body#copy"]);
                pick_at(wire, 1, [0.0; 3], false);
                pick_at(wire, 2, [at, 0.0, 0.0], false);
                make_every_face_anew(wire);
            });
            assert!(takes(&part, 1));
            assert_corner(&part, [0.0; 3]);
            let with = part.configuration_geometry.get(crate::WITH_VISITING_STEPS);
            assert_eq!(with.is_some(), visits, "{at}");
            if let Some(with) = with {
                let plane = sketch_plane(with, 3);
                assert!(near_mm(&plane["origin"]["x"], 0.0), "{plane}");
            }
        }
    }

    /// The solved surface of each face `records` hold, by face id.
    fn face_planes(records: &Value) -> BTreeMap<String, Value> {
        let surfaces = records["surfaces"].as_array().unwrap();
        let faces = records["faces"].as_array().unwrap();
        faces
            .iter()
            .map(|face| {
                let surface = surfaces
                    .iter()
                    .find(|row| row["id"] == face["surface"])
                    .unwrap();
                let id = face["id"].as_str().unwrap().to_owned();
                (id, surface["geometry"]["value"].clone())
            })
            .collect()
    }

    #[test]
    fn a_part_takes_the_primitive_whose_frame_fits_its_body() {
        use crate::design_history::tests as design;
        // Placed elsewhere, and placed twice: the frame is the body's own either way.
        for places in [&[8.0][..], &[8.0, 30.0][..]] {
            for cut in [false, true] {
                let part = block_from(First::Box(0.0), places, cut);
                let step = part
                    .ir
                    .design
                    .features
                    .iter()
                    .find(|row| row.id.as_str() == design::feature_id(1))
                    .expect("the primitive that built the part's body is kept");
                assert_eq!(
                    step.component.as_ref().map(|id| id.as_str()),
                    Some("f3d:model:component#block")
                );
                assert_eq!(refusal(&part, &design::feature_id(1)), None);
                let ids = feature_ids(&part);
                assert_eq!(ids.first(), Some(&design::feature_id(1)), "{ids:?}");
                assert_eq!(ids.contains(&design::feature_id(2)), cut, "{ids:?}");
            }
        }
    }

    #[test]
    fn a_part_stops_at_a_primitive_it_cannot_prove_its_own() {
        use crate::design_history::tests as design;
        // The frame doesn't fit the body, and Block sits elsewhere.
        let part = block_from(First::Box(3.0), &[8.0], true);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some("it changes this part's body, but its place in the part is not proven")
        );
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let rows = wire["model"]["features"].as_array().unwrap();
        assert_eq!(rows[0]["id"], design::feature_id(1));
        assert_eq!(rows[0]["name"], "Box");
        assert_eq!(
            rows[0]["definition"]["value"]["value"]["projection_reason"],
            "it changes this part's body, but its place in the part is not proven"
        );
        assert!(feature_ids(&part).contains(&design::feature_id(2)));
    }

    #[test]
    fn a_part_stops_at_an_unplaced_primitive_that_records_its_body() {
        use crate::design_history::tests as design;
        // The stored states show the step built Block's body, but its frame doesn't fit that
        // body and Block sits elsewhere. The output the step records proves no place for it.
        let part = block_recording(First::Box(3.0), &[8.0], true, true);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some("it changes this part's body, but its place in the part is not proven")
        );
    }

    #[test]
    fn a_part_takes_the_extrude_its_body_places() {
        use crate::design_history::tests as design;
        // Drawn where the body still is, wherever and however often Block is placed, and drawn
        // at Block's place in the design.
        for (x, places) in [
            (0.0, &[8.0][..]),
            (0.0, &[8.0, 30.0][..]),
            (8.0, &[8.0][..]),
        ] {
            let part = block_from(First::Extrude(x), places, false);
            assert_eq!(refusal(&part, &design::feature_id(1)), None);
            assert_eq!(
                feature_ids(&part),
                [design::feature_id(4), design::feature_id(1)]
            );
            let sketch = part
                .ir
                .design
                .sketches
                .iter()
                .find(|sketch| sketch.id.as_str() == design::sketch_id(3))
                .expect("the sketch of the extrude is taken over");
            let plane = serde_json::to_value(&sketch.plane).unwrap();
            let at = plane["resolved"]["origin"]["x"].as_f64().unwrap();
            assert!(at.abs() < 1e-9, "drawn at {x}, taken over at {at}");
        }
    }

    #[test]
    fn a_part_stops_at_an_extrude_its_body_does_not_place() {
        use crate::design_history::tests as design;
        let part = block_from(First::Extrude(3.0), &[8.0], true);
        assert_eq!(
            refusal(&part, &design::feature_id(1)).as_deref(),
            Some("it changes this part's body, but its place in the part is not proven")
        );
    }

    #[test]
    fn a_step_after_a_sketch_changes_only_the_bodies_its_states_show() {
        use crate::design_history::tests as design;
        let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let connector = json!({"kind": "frame", "inputs": [], "after": [], "resolved_in": {},
            "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}});
        let joint = json!({"kind": "joint", "value": {"connectors": [connector, connector],
            "kind": {"kind": "motion", "value": {"motion": {"kind": "rigid"}, "offset": {},
                "limits": [], "drives": []}},
            "alignment": {"kind": "aligned"}, "native_options": {}, "source_settings": {}}});
        let unread_joint = json!({"kind": "unresolved",
            "value": {"family": "joint", "native_options": {}, "source_settings": {}}});
        let shape = design::native("test:Shape");
        check_changed_bodies(&[(4, &shape)], &[], Some(4));
        // Only the last state is stored, so the last difference spans every step since: it is
        // the third one's only when the other builds nothing.
        check_changed_bodies(&[(5, &joint), (4, &shape)], &[], Some(4));
        check_changed_bodies(&[(5, &unread_joint), (4, &shape)], &[], Some(4));
        check_changed_bodies(&[(5, &shape), (4, &shape)], &[], None);
        // The source says that it can't tell what the state after the joint is.
        check_changed_bodies(&[(5, &joint), (4, &shape)], &[5], None);
        check_changed_bodies(&[(5, &joint), (4, &shape)], &[2], Some(4));
        // A change that no shape step accounts for stays with the step the source gives it to.
        check_changed_bodies(&[(5, &joint)], &[], Some(5));
        check_changed_bodies(&[(5, &joint), (6, &unread_joint)], &[], None);
    }

    /// Checks which of the steps `rest`, at the end of one timeline, changes the first body: the
    /// step `owner`, or none known. A state is stored after the last of them only, and the source
    /// says that the states after the steps `unread` are not stated.
    fn check_changed_bodies(rest: &[(u32, &Value)], unread: &[u32], owner: Option<u32>) {
        use crate::design_history::tests as design;
        let case = format!("{rest:?}, unread {unread:?}");
        let losses: Vec<(&str, String)> = unread
            .iter()
            .map(|n| {
                let step = design::feature_id(*n);
                ("f3d/history.state-unread", format!("the states after features {step} are not stated: they store no history state, and the members and poses after them are not read."))
            })
            .collect();
        let (index, body) = states_around(rest, false, &losses);
        let changed = |n: u32| index.feature_bodies.get(&design::feature_id(n)).cloned();
        assert_eq!(changed(1), Some(BTreeSet::from([body.clone()])));
        assert_eq!(
            changed(2),
            Some(BTreeSet::from(["synthetic:copy:body#copy".to_owned()]))
        );
        for (n, _) in rest {
            let expected = (owner == Some(*n)).then(|| BTreeSet::from([body.clone()]));
            assert_eq!(changed(*n), expected, "{case}: step {n}");
        }
    }

    /// The states of a timeline that ends with the steps `rest`, and the first body: one state
    /// before those steps and one after the last of them, which hold that body with different
    /// faces. The one before holds it as the design ends when `ends_before`, the one after
    /// otherwise. The reader states `losses`, each a code and its text after the scope.
    fn states_around(
        rest: &[(u32, &Value)],
        ends_before: bool,
        losses: &[(&str, String)],
    ) -> (stored_states::Index, String) {
        use crate::design_history::tests as design;
        let mut steps = vec![
            design::feature(1, "First", design::native("test:Shape")),
            design::feature(
                3,
                "Profile",
                json!({"kind": "sketch", "value": design::sketch_id(1)}),
            ),
            design::feature(2, "Second", design::native("test:Shape")),
        ];
        steps.extend(
            rest.iter()
                .map(|(n, step)| design::feature(*n, "Later", (*step).clone())),
        );
        let mut model = component_histories(
            design::scopes(steps, vec![design::square_sketch(1, 3)], &[]),
            "other",
            true,
            0,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        keep_design_joints(&mut wire);
        let scope = wire["design"]["scopes"][0]["definition"].clone();
        let copy = "synthetic:copy:body#copy";
        let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        let mut last = wire["geometry"].clone();
        let bodies = last["bodies"].as_array_mut().unwrap();
        bodies.retain(|row| row["id"] != copy);
        let body = bodies[0]["id"].as_str().unwrap().to_owned();
        let mut added = nothing;
        added["bodies"] = json!([wire["geometry"]["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == copy)
            .unwrap()]);
        // The first body has another face until the last step.
        let face = last["faces"][0]["id"].as_str().unwrap().to_owned();
        let mut first: Value = serde_json::from_str(
            &last
                .to_string()
                .replace(&format!("\"{face}\""), &format!("\"{face}-earlier\"")),
        )
        .unwrap();
        let mut removed = format!("{face}-earlier");
        if ends_before {
            std::mem::swap(&mut first, &mut last);
            removed = face;
        }
        let state = |n: u32, base: Option<u32>, records: Value, removed: Value| {
            let base = base.map_or_else(
                || json!({"kind": "empty"}),
                |n| json!({"kind": "evaluation", "value": format!("test:design:evaluation#after-{n}")}),
            );
            json!({"id": format!("test:design:evaluation#after-{n}"), "scope": scope,
                "status": "current",
                "of": {"kind": "state", "value": {"kind": "after",
                    "value": {"kind": "feature", "value": design::feature_id(n)}}},
                "content": {"base": base, "delta": {"records": records, "removed": removed,
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
        };
        wire["design"]["evaluations"] = json!([
            state(1, None, first, json!([])),
            state(2, Some(1), added, json!([])),
            state(
                rest.last().unwrap().0,
                Some(2),
                last,
                json!([{"kind": "face", "value": removed}])
            ),
        ]);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        for (code, text) in losses {
            report.push_coded(
                Severity::Degraded,
                "history",
                code,
                format!("scope {}: {text}", scope.as_str().unwrap()),
            );
        }
        model.ir.read_doubts(report.losses());
        // The state before step 2 follows a sketch, which stores none of its own.
        let index = stored_states::Index::doubting(&model.ir, model.ir.doubts()).unwrap();
        (index, body)
    }

    /// The states that show a step's change can stand beyond a joint or a grounding. A body the
    /// reader only assumed in the one there shows nothing of the step, though the step's own side
    /// is sound.
    #[test]
    fn a_body_assumed_beyond_a_step_that_builds_nothing_isolates_no_step() {
        use crate::design_history::tests as design;
        let joint = json!({"kind": "unresolved",
            "value": {"family": "joint", "native_options": {}, "source_settings": {}}});
        let shape = design::native("test:Shape");
        let step = design::feature_id(4);
        let ground = design::native("f3d:Ground");
        // The assumed body is the one held as the design ends, always on the far side.
        for (rest, ends_before) in [
            ([(5, &joint), (4, &shape)], true),
            ([(4, &shape), (5, &joint)], false),
            ([(5, &ground), (4, &shape)], true),
            ([(4, &shape), (5, &ground)], false),
        ] {
            let read = |given: &str| {
                let text = format!("the states after its timeline items hold the current bodies {given} as the current geometry does, also before the item that makes them.");
                let losses = [("f3d/history.state-body-inherited", text)];
                states_around(&rest, ends_before, &losses)
            };
            let (index, body) = read("synthetic:other:body#0");
            assert!(index.isolated.contains(&step), "{rest:?}");
            assert!(index.settled.contains(&step), "{rest:?}");
            let (index, _) = read(&body);
            assert!(!index.isolated.contains(&step), "{rest:?}");
            assert!(!index.settled.contains(&step), "{rest:?}");
        }
    }

    #[test]
    fn native_extrude_keeps_its_foreign_profile_sketch() {
        use crate::design_history::tests as design;
        let (model, builder) = with_layout_sketch(0);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let feature = wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|f| f["id"] == design::feature_id(1))
            .unwrap();
        // A missing extent leaves the projected operation native, without its
        // profile reference. The original design still names the layout sketch.
        feature["definition"]["operation"]["value"]
            .as_object_mut()
            .unwrap()
            .remove("span");
        let model = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        let block = assembly
            .parts
            .iter()
            .find(|part| part.name == "Block")
            .unwrap();
        let document = placed_document(&model);
        let slices = slicing::Index::value(&document).unwrap();
        let body_ids: Vec<_> = block
            .ir
            .geometry
            .bodies
            .iter()
            .map(|b| b.id.as_str())
            .collect();
        slice(
            &model,
            &slices,
            &body_ids,
            HistoryOwner::Definition("f3d:model:component#block"),
            "Block".to_owned(),
            true,
        )
        .expect("the foreign-profile history slice must be readable");
        assert!(feature_ids(block).contains(&builder));
        let entities = |ir: &cadmpeg_ir::CadIr| {
            let sketch = design::sketch_id(2);
            ir.design
                .sketch_entities
                .iter()
                .filter(|entity| entity.sketch.as_str() == sketch)
                .count()
        };
        assert!(entities(&block.ir) > 0);
        assert_eq!(entities(&block.ir), entities(&model.ir));
        // Once the extent is supplied, projection must reach the extrude with
        // the foreign sketch already present in the sliced history.
        let mut wire = crate::ir_wire::to_value(&block.ir).unwrap();
        let feature = wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|f| f["id"] == design::feature_id(1))
            .unwrap();
        feature["definition"]["operation"]["value"]["span"] = design::blind(4.0);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let (rows, _) = crate::design_history::project(&ir, &mut Report::default()).unwrap();
        let extrude = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == design::feature_id(1))
            .unwrap();
        assert_eq!(
            extrude["definition"]["value"]["kind"], "extrude",
            "{extrude}"
        );
    }

    #[test]
    fn an_ownerless_row_without_outputs_does_not_carry_a_foreign_profile() {
        use crate::design_history::tests as design;
        let (model, builder) = with_layout_sketch(0);
        let mut document = placed_document(&model);
        let body = document["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "f3d:model:component#block")
            .unwrap()["bodies"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let features = document["model"]["features"].as_array_mut().unwrap();
        let row = features
            .iter_mut()
            .find(|row| row["id"] == design::feature_id(1))
            .unwrap();
        row.as_object_mut().unwrap().remove("product_definition");
        row["outputs"] = json!([]);
        // An owned consumer reaches the ownerless row, so it is retained in
        // the slice, but this does not establish ownership of its profile.
        features.push(json!({
            "id":"test:model:feature#consumer", "name":"Consumer",
            "product_definition":"f3d:model:component#block", "outputs":[body],
            "definition":{"kind":"operation","value":{"kind":"native","value":{
                "kind":"synthetic:consumer","parameters":{"source":design::feature_id(1)}
            }}}
        }));
        let slices = slicing::Index::value(&document).unwrap();
        let part = slice(
            &model,
            &slices,
            &[body.as_str()],
            HistoryOwner::Definition("f3d:model:component#block"),
            "Block".to_owned(),
            true,
        )
        .unwrap();
        assert!(part
            .ir
            .design
            .features
            .iter()
            .any(|row| row.id.as_str() == design::feature_id(1)));
        assert!(!feature_ids(&part).contains(&builder));
        // The row still names the sketch, so the sketch stays, where its own component puts it.
        let frame = |wire: &Value| wire["model"]["sketches"][0]["placement"]["frame"].clone();
        let kept = crate::ir_wire::to_value(&part.ir).unwrap();
        assert!(frame(&kept).is_object());
        assert_eq!(frame(&kept), frame(&document));
    }

    #[test]
    fn a_part_of_unsettled_bodies_keeps_its_own_components_sketch_in_place() {
        // cadmpeg places such a part at the origin, wherever and however often its component is.
        for extra in [0, 1] {
            let (model, builder) = with_layout_sketch(extra);
            let before = crate::ir_wire::to_value(&model.ir).unwrap()["model"]["sketches"][0]
                ["placement"]["frame"]
                .clone();
            let wire = serde_json::to_string(&model.ir)
                .unwrap()
                .replace("component#block", "component#layout/stored-frame");
            let model = Model {
                ir: crate::ir_wire::from_str(&wire).unwrap().into(),
                ..model
            };
            let assembly = local_assembly(&model).unwrap().unwrap();
            let part = assembly
                .parts
                .iter()
                .find(|part| part.name == "Block")
                .unwrap();
            assert!(feature_ids(part).contains(&builder), "{extra}");
            let wire = crate::ir_wire::to_value(&part.ir).unwrap();
            let after = &wire["model"]["sketches"][0]["placement"]["frame"];
            assert_eq!(*after, before, "{extra}");
        }
    }

    #[test]
    fn a_part_of_unsettled_bodies_takes_another_components_sketch_at_its_place() {
        // Block's component stands at x = 10, Layout's at x = 30. The part of Block's unsettled
        // bodies stands at the origin, but its bodies are in the coordinates of its component.
        let (model, builder) = with_layout_sketch(0);
        let frame = |ir: &cadmpeg_ir::CadIr| {
            crate::ir_wire::to_value(ir).unwrap()["model"]["sketches"][0]["placement"]["frame"]
                .clone()
        };
        let before = frame(&model.ir);
        let block = "f3d:model:component#block";
        let wire = serde_json::to_string(&model.ir)
            .unwrap()
            .replace(block, &format!("{block}/stored-frame"));
        let mut wire: Value = serde_json::from_str(&wire).unwrap();
        // The component itself, without bodies, placed beside the part.
        let part = format!("{block}/stored-frame");
        let rows = wire["model"]["occurrences"].as_array_mut().unwrap();
        let mut placed = rows
            .iter()
            .find(|row| row["prototype"] == part.as_str())
            .unwrap()
            .clone();
        let there = std::mem::replace(&mut placed["id"], json!("f3d:model:occurrence#9"));
        placed["prototype"] = json!(block);
        placed["transform"][0][3] = json!(10.0);
        rows.push(placed);
        let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
        for definition in definitions.iter_mut() {
            if let Some(children) = definition["occurrences"].as_array_mut() {
                if children.contains(&there) {
                    children.push(json!("f3d:model:occurrence#9"));
                }
            }
        }
        let mut own = definitions
            .iter()
            .find(|row| row["id"] == part.as_str())
            .unwrap()
            .clone();
        own["id"] = json!(block);
        own["bodies"] = json!([]);
        definitions.push(own);
        let model = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        let part = assembly
            .parts
            .iter()
            .find(|part| {
                feature_ids(part).contains(&builder) && !part.ir.geometry.bodies.is_empty()
            })
            .expect("the sketch feature is carried in");
        let after = frame(&part.ir);
        let x = |frame: &Value| frame["origin"]["x"].as_f64().unwrap();
        assert!(
            (x(&after) - x(&before) - 20.0).abs() < 1e-9,
            "{before} {after}"
        );
    }

    /// [`with_layout_sketch`], with `Layout`'s sketch attached to a datum plane of `Layout`'s
    /// and no frame of its own stored. It reads as placed, but has no frame to move into
    /// another component's coordinates, so a slice that carries it is refused.
    fn with_attached_layout_sketch() -> Model {
        use crate::design_history::tests as design;
        let plane = design::datum(
            3,
            "Plane",
            "plane",
            json!({"inputs": [{
                "role": {"subject": "whole", "relation": {"kind": "coincident"}},
                "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                    "picks": {"kind": "named", "value": [{"target": {"kind": "principal",
                        "value": {"entity": "xy_plane"}}}]}}}
            }], "after": [], "resolved_in": {}}),
        );
        let (mut sketch, entities) = design::square_sketch(2, 2);
        sketch["plane"].as_object_mut().unwrap().remove("resolved");
        sketch["plane"]["inputs"] = json!([{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [{"target": {"kind": "datum",
                    "value": {"feature": design::feature_id(3)}}}]}}}
        }]);
        let extrude = |n, name, depth| {
            design::feature(
                n,
                name,
                design::extrude(2, Some(design::blind(depth)), design::new_body()),
            )
        };
        component_histories(
            design::two_scopes(
                vec![extrude(1, "Block", 5.0), plane, extrude(2, "Layout", 1.0)],
                vec![(sketch, entities)],
                &[3, 2],
            ),
            "layout",
            false,
            0,
        )
    }

    #[test]
    fn a_refused_component_history_is_named_the_same_on_any_number_of_threads() {
        // `Block` carries `Layout`'s sketch.
        let block = with_attached_layout_sketch();

        // The same sketch carried by the design's own bodies: feature 1 belongs to the
        // document's root, `Block` owns no body, and so the first body is loose.
        let model = with_attached_layout_sketch();
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["design"]["scopes"][0]["definition"] = json!("synthetic:fixture:definition#file");
        let definitions = &mut wire["model"]["product_definitions"];
        definitions[0]["bodies"] = json!([]);
        definitions[1]["bodies"] = json!(["synthetic:copy:body#copy"]);
        let own = Model {
            ir: crate::ir_wire::from_str(&wire.to_string()).unwrap().into(),
            ..model
        };

        for (model, name) in [(block, "Block"), (own, "the design's own bodies")] {
            let expected = format!(
                "the history of 1 component is left out and their geometry is written alone \
                 ({name}): a carried sketch's plane is malformed"
            );
            for threads in [1, 4] {
                let mut report = Report::default();
                local_components_with_threads(
                    &model,
                    &BTreeMap::new(),
                    threads,
                    crate::PartPositions::LastShown,
                    &mut report,
                )
                .unwrap()
                .unwrap();
                let notes: Vec<&str> = report
                    .losses()
                    .iter()
                    .filter(|loss| loss.code.as_deref() == Some("history/component-slice-refused"))
                    .map(|loss| loss.detail.as_str())
                    .collect();
                assert_eq!(notes, [expected.as_str()], "{threads} threads");
            }
        }
    }

    /// Hand-written CADIR: a root rectangle at x = 10 and a vertex-bounded part.
    /// A second, unused profile lies far away, so checking the whole sketch would fail.
    fn repeated_sketch_part(instances: [f64; 2], selection: Value) -> Model {
        let mut wire = serde_json::to_value(cadmpeg_ir::CadIr::empty()).unwrap();
        let id = |kind: &str, key: &str| format!("synthetic:model:{kind}#{key}");
        let body = id("body", "part");
        let region = id("region", "part");
        let shell = id("shell", "part");
        let sketch = id("sketch", "layout");
        let builder = id("feature", "sketch");
        let mut points = Vec::new();
        let mut vertices = Vec::new();
        let mut members = Vec::new();
        for (i, [x, y, z]) in [[-3.0, -2.0, -8.0], [13.0, 2.0, 8.0]]
            .into_iter()
            .enumerate()
        {
            let point = id("point", &i.to_string());
            let vertex = id("vertex", &i.to_string());
            points.push(json!({"id": point, "position": {"x": x, "y": y, "z": z}}));
            vertices.push(json!({"id": vertex, "point": point}));
            members.push(json!({"kind": "free_vertex", "id": vertex}));
        }
        let mut entities = Vec::new();
        let corners = [[-1.5, -7.1], [1.5, -7.1], [1.5, 7.1], [-1.5, 7.1]];
        let mut profile = Vec::new();
        for (i, [u, v]) in corners.into_iter().enumerate() {
            let [a, b] = corners[(i + 1) % 4];
            let entity = id("sketch-entity", &i.to_string());
            profile.push(json!({"entity": entity, "reversed": false}));
            entities.push(
                json!({"id": entity, "sketch": sketch, "construction": false, "geometry": {"kind": "line", "start": {"u": u, "v": v}, "end": {"u": a, "v": b}}, "endpoint_refs": []}),
            );
        }
        let far = id("sketch-entity", "unused");
        entities.push(json!({"id": far, "sketch": sketch, "construction": false, "geometry": {"kind": "circle", "center": {"u": 100.0, "v": 100.0}, "radius": 1.0}, "endpoint_refs": []}));
        wire["geometry"]["bodies"] = json!([{"id": body, "kind": "general"}]);
        wire["geometry"]["regions"] = json!([{"id": region, "body": body, "shells": [shell]}]);
        wire["geometry"]["shells"] = json!([{"id": shell, "region": region, "members": members}]);
        wire["geometry"]["vertices"] = json!(vertices);
        wire["geometry"]["points"] = json!(points);
        wire["model"]["sketches"] = json!([{"id": sketch, "placement": {"kind": "resolved", "frame": {
                "origin": {"x": 10.0, "y": 0.0, "z": 0.0},
                "normal": {"x": 1.0, "y": 0.0, "z": 0.0},
                "u_axis": {"x": 0.0, "y": 1.0, "z": 0.0}}},
                "profiles": [profile, [{"entity": far, "reversed": false}]]}]);
        wire["model"]["sketch_entities"] = json!(entities);
        // Build the sketch and extrusion in the design arena; model history is a view.
        let picks = match selection["kind"].as_str().unwrap() {
            "sketch_profiles" => vec![json!({"target":{"kind":"sketch_region", "value":{
                "sketch":sketch, "region":{"outer":profile.iter().map(|edge| json!({"entity":edge["entity"]})).collect::<Vec<_>>(), "holes":[]}}}})],
            "sketch_regions" => selection["value"]["regions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|region| {
                    let outer: Vec<Value> = if region["kind"] == "loops" {
                        profile
                            .iter()
                            .map(|edge| json!({"entity":edge["entity"]}))
                            .collect()
                    } else {
                        region["outer_boundary"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|edge| json!({"entity":edge["entity"]}))
                            .collect()
                    };
                    json!({"target":{"kind":"sketch_region", "value":{"sketch":sketch,
                    "region":{"outer":outer,"holes":[]}}}})
                })
                .collect(),
            "sketch" => vec![json!({"target":{"kind":"sketch", "value":sketch}})],
            // Preserve the complete saved operand, including its historical
            // state and fallback names, as the typed projection expects it.
            // The design wire states the source's name beside the native target.
            "historical_faces" => vec![json!({"target":{"kind":"native","value":{}},
                "native":{"codec":"synthetic","value":{"kind":"text","value":selection.to_string()}}})],
            _ => vec![json!({"target":{"kind":"native", "value":{}}})],
        };
        let mut operation = crate::design_history::tests::extrude(
            1,
            Some(crate::design_history::tests::blind(3.0)),
            crate::design_history::tests::new_body(),
        );
        operation["value"]["profile"] =
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
        wire["design"]["features"] = json!([
            {"id":builder,"definition":{"operation":{"kind":"sketch","value":sketch}}},
            {"id":id("feature","extrude"),"component":"f3d:model:component#block", "definition":{"operation":operation}}
        ]);
        wire["design"]["sketches"] = json!([{"id":sketch,"owner":builder,"solve":{"status":"current"},"loops":[],"native_options":{},"source_settings":{},
            "plane":{"kind":"placed","inputs":[],"after":[],"resolved_in":{},"resolved":{"origin":{"x":10.0,"y":0.0,"z":0.0},
                "x_axis":{"x":0.0,"y":1.0,"z":0.0},"y_axis":{"x":0.0,"y":0.0,"z":1.0},
                "z_axis":{"x":1.0,"y":0.0,"z":0.0}}}}]);
        wire["design"]["sketch_entities"] = json!(entities
            .iter()
            .map(|entity| {
                let mut geometry = entity["geometry"].clone();
                let kind = geometry.as_object_mut().unwrap().remove("kind").unwrap();
                json!({"id":entity["id"],"sketch":sketch,"roles":[],"native_options":{},"source_settings":{},
                "definition":{"kind":"free","value":{"kind":kind,"value":geometry}}})
            })
            .collect::<Vec<_>>());
        wire["design"]["scopes"] = json!([{"definition":"synthetic:fixture:definition#file",
            "roots":["synthetic:fixture:container#history"],"active_arrangements":[],"occurrences":{},"current":[],"unproduced":[]}]);
        wire["design"]["containers"] = json!([{"kind":"ordered","value":{
            "id":"synthetic:fixture:container#history","kind":"timeline",
            "members":[{"kind":"feature","value":builder},{"kind":"feature","value":id("feature","extrude")}],
            "rollback":{"kind":"end"}}}]);
        wire["model"]["product_definitions"] = json!([{"id": "f3d:model:component#block", "kind": "part", "bodies": [body], "bom_properties": {}}]);
        wire["model"]["occurrences"] = json!([
            placed(0, "block", root(), instances[0]),
            placed(1, "block", root(), instances[1])
        ]);
        Model {
            ir: crate::test_products::read(&wire).into(),
            fidelity: None,
            name: "Repeated part".to_owned(),
            source_file: None,
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        }
    }

    fn selected_layout_profile() -> Value {
        json!({"kind": "sketch_profiles", "value": {"sketch": "synthetic:model:sketch#layout", "profiles": [0]}})
    }

    /// A second component's sketch drawn on a face of the first component's body reaches that
    /// face, its shell and its region, but not the body. The slice must not carry that shell
    /// along: a STEP restatement of the part counts a shell with no body as one more body.
    #[test]
    fn a_slice_drops_the_shell_of_a_body_another_component_owns() {
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let block_body = wire["geometry"]["bodies"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let face = wire["geometry"]["faces"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut ring = wire["geometry"]["bodies"][0].clone();
        ring["id"] = json!("synthetic:test:body#ring");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(ring);
        wire["model"]["product_definitions"] = json!([
            {"id": "f3d:model:component#block", "kind": "part", "label": "Block", "bodies": [block_body], "bom_properties": {}},
            {"id": "f3d:model:component#ring", "kind": "part", "label": "Ring", "bodies": ["synthetic:test:body#ring"], "bom_properties": {}},
        ]);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let mut document = crate::ir_wire::to_value(&model.ir).unwrap();
        // The sketch is only a row of the slicing document: the typed model has no such field.
        document["model"]["product_definitions"][1]["sketches"] =
            json!(["synthetic:test:sketch#on-block"]);
        document["model"]["sketches"] =
            json!([{"id": "synthetic:test:sketch#on-block", "face": face}]);
        let ring = only(
            &model,
            &document,
            &["synthetic:test:body#ring"],
            HistoryOwner::Unknown,
            "Ring".to_owned(),
        )
        .unwrap();
        let geometry = &ring.ir.geometry;
        assert_eq!(geometry.bodies.len(), 1);
        assert!(geometry.regions.is_empty(), "{:?}", geometry.regions);
        assert!(geometry.shells.is_empty());
        assert!(geometry.faces.is_empty());
        assert!(geometry.loops.is_empty());
        assert!(geometry.coedges.is_empty());
        let block = only(
            &model,
            &document,
            &[block_body.as_str()],
            HistoryOwner::Unknown,
            "Block".to_owned(),
        )
        .unwrap();
        assert_eq!(block.ir.geometry.faces.len(), 6);
    }

    fn slice_repeated_sketch(model: &Model) -> Model {
        let wire = placed_document(model);
        only(
            model,
            &wire,
            &["synthetic:model:body#part"],
            HistoryOwner::Definition("f3d:model:component#block"),
            "Part".to_owned(),
        )
        .unwrap()
    }

    fn slice_design_parameter_binding(id: &str) {
        let model = repeated_sketch_part([0.0, 0.0], selected_layout_profile());
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|feature| feature["id"] == "synthetic:model:feature#extrude")
            .unwrap()["definition"]["operation"]["value"]["span"]["end"]["value"] =
            json!({"kind":"parameter","value":id});
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            feature["component"] = json!("f3d:model:component#block");
        }
        // No source position: the complete parameter-table reader declines this scope.
        // History still has the resolved dimension and must retain its design binding.
        let parameter = |id: &str| {
            json!({"id":id,"name":"Depth",
            "scope":"synthetic:fixture:definition#file",
            "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
            "unit":[{"symbol":"mm","power":1}],"definition":{"kind":"driven"},
            "value":{"kind":"number","value":3.0},"native_options":{},"source_settings":{}})
        };
        wire["design"]["parameters"] = json!([
            parameter(id),
            parameter("synthetic:model:parameter#unrelated")
        ]);
        let model = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let part = slice_repeated_sketch(&model);
        assert_eq!(part.ir.design.parameters.len(), 1);
        assert_eq!(part.ir.design.parameters[0].id.as_str(), id);
        let (rows, _) = crate::design_history::project(&part.ir, &mut Report::default()).unwrap();
        let extrude = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|feature| feature["id"] == "synthetic:model:feature#extrude")
            .unwrap();
        assert_eq!(
            extrude["definition"]["value"]["kind"], "extrude",
            "{extrude}"
        );
    }

    #[test]
    fn a_slice_keeps_a_bulkstream_dimension_parameter() {
        slice_design_parameter_binding(
            "f3d:member.f3d@model:parameter#52:f3d%3ASynthetic/Design1/BulkStream.dat123",
        );
    }

    #[test]
    fn a_slice_keeps_a_path_dimension_parameter() {
        slice_design_parameter_binding("f3d:model:parameter#52:f3d%3ASynthetic[path]");
    }

    #[test]
    fn a_folded_fusion_root_keeps_the_history_no_component_owns() {
        // cadmpeg leaves root-level features unowned. When the root component is folded into
        // an embedded part, its slice must still take them.
        let model = repeated_sketch_part([0.0, 0.0], selected_layout_profile());
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let root = "f3d:model:component#root";
        let body = wire["model"]["product_definitions"][0]["bodies"].clone();
        wire["model"]["product_definitions"] = json!([{
            "id": root, "kind": "part", "bodies": body, "bom_properties": {},
            "storage": {"kind": "file", "document": {}}, "occurrences": [],
            "instance_bodies": []
        }]);
        wire["model"]["occurrences"] = json!([]);
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            feature.as_object_mut().unwrap().remove("component");
        }
        let model = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let document = placed_document(&model);
        let part = only(
            &model,
            &document,
            &["synthetic:model:body#part"],
            HistoryOwner::Definition(root),
            "Root".to_owned(),
        )
        .unwrap();
        let kept = feature_ids(&part);
        assert!(
            kept.contains(&"synthetic:model:feature#sketch".to_owned()),
            "{kept:?}"
        );
        assert_eq!(kept.len(), 2, "{kept:?}");
        // With loose bodies as well, each unowned feature and parameter lives in one slice.
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "synthetic:model:body#loose", "kind": "general"}));
        wire["design"]["parameters"] = json!([{
            "id": "synthetic:model:parameter#length", "name": "length",
            "native_options":{}, "source_settings":{},
            "scope":"synthetic:fixture:definition#file", "position":0,
            "unit":[{"symbol":"mm","power":1}],
            "value":{"kind":"number","value":1.0},
            "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
            "definition":{"kind":"expression","value":{"kind":"neutral","value":{"text":"1[mm]","refs":[],"measures":[]}}}
        }]);
        let with_loose = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let document = placed_document(&with_loose);
        let slice_of = |bodies: &[&str], owner| {
            only(&with_loose, &document, bodies, owner, "Slice".to_owned()).unwrap()
        };
        let folded = slice_of(
            &["synthetic:model:body#part"],
            HistoryOwner::Definition(root),
        );
        let loose = slice_of(&["synthetic:model:body#loose"], HistoryOwner::Root);
        let parameters = |part: &Model| {
            crate::ir_wire::to_value(&part.ir).unwrap()["model"]["parameters"]
                .as_array()
                .map_or(0, Vec::len)
        };
        for feature in feature_ids(&folded) {
            assert!(!feature_ids(&loose).contains(&feature), "{feature} twice");
        }
        assert_eq!(feature_ids(&folded).len(), 2);
        assert_eq!(parameters(&folded) + parameters(&loose), 1);
        assert_eq!(parameters(&folded), 1);
    }

    #[test]
    fn historical_face_metadata_carries_the_sketch_and_preserves_the_face_fallback() {
        let selection = json!({"kind": "historical_faces", "value": {"state": "synthetic:model:state#input", "faces": ["synthetic:model:face#top"], "native": ["synthetic cap"]}});
        let mut model = repeated_sketch_part([100.0, 10.0], selection.clone());
        let projected = crate::ir_wire::to_value(&model.ir).unwrap();
        let extrude = projected
            .pointer("/model/features")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .find(|row| row.get("id") == Some(&json!("synthetic:model:feature#extrude")))
            .unwrap();
        assert_eq!(
            extrude.pointer("/definition/value/value/profile/value"),
            Some(&selection)
        );
        let baseline = local_assembly(&model).unwrap().unwrap();
        let baseline_part = baseline
            .parts
            .iter()
            .find(|p| feature_ids(p).contains(&"synthetic:model:feature#extrude".to_owned()))
            .unwrap();
        assert!(!feature_ids(baseline_part).contains(&"synthetic:model:feature#sketch".to_owned()));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // Design sketches do not own legacy profile tables. State the rectangle
        // through an independent typed consumer so metadata index 0 has real
        // region evidence, rather than relying on the discarded model table.
        let mut witness = crate::design_history::tests::extrude(
            1,
            Some(crate::design_history::tests::blind(1.0)),
            crate::design_history::tests::new_body(),
        );
        witness["value"]["profile"] = json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region","value":{
            "sketch":"synthetic:model:sketch#layout",
            "region":{"outer":(0..4).map(|i| json!({"entity":format!("synthetic:model:sketch-entity#{i}")})).collect::<Vec<_>>(),"holes":[]}
        }}}]}});
        let witness_id = "synthetic:model:feature#region-witness";
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":witness_id,"definition":{"operation":witness}
            }));
        wire["design"]["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"feature","value":witness_id}));
        let witnessed = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model.clone()
        };
        let without_metadata = local_assembly(&witnessed).unwrap().unwrap();
        let without_metadata_part = without_metadata
            .parts
            .iter()
            .find(|part| feature_ids(part).contains(&"synthetic:model:feature#extrude".to_owned()))
            .unwrap();
        assert!(!feature_ids(without_metadata_part)
            .contains(&"synthetic:model:feature#sketch".to_owned()));
        let extrude = wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|feature| feature["id"] == "synthetic:model:feature#extrude")
            .unwrap();
        // Model history is a projection, so author provenance in the design operation.
        extrude["definition"]["operation"]["value"]["source_settings"] = json!({
            "dutchman:historical_face_sketch": {"kind":"text", "value":{
                "kind":"literal", "value":"synthetic:model:sketch#layout"}},
            "dutchman:historical_face_profiles": {"kind":"text", "value":{
                "kind":"literal", "value":"0"}}
        });
        *model.ir = crate::test_products::read(&wire);
        let projected = crate::ir_wire::to_value(&model.ir).unwrap();
        assert_eq!(
            projected["model"]["sketches"][0]["profiles"][0]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        let assembly = local_assembly(&model).unwrap().unwrap();
        let part = assembly
            .parts
            .iter()
            .find(|p| feature_ids(p).contains(&"synthetic:model:feature#extrude".to_owned()))
            .unwrap();
        assert!(!feature_ids(part).contains(&witness_id.to_owned()));
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let features = wire["model"]["features"].as_array().unwrap();
        assert!(feature_ids(part).contains(&"synthetic:model:feature#sketch".to_owned()));
        let extrude = features
            .iter()
            .find(|f| f["id"] == "synthetic:model:feature#extrude")
            .unwrap();
        assert_eq!(
            extrude["definition"]["value"]["value"]["profile"]["value"],
            selection
        );
    }

    #[test]
    fn historical_face_metadata_requires_a_resolved_sketch_and_profile_indices() {
        for (reference, indices, restored) in [
            ("f3d:model:sketch#ring", "0,1", true),
            ("f3d:model:sketch#missing", "0,1", false),
            ("f3d:model:sketch#ring", "0,2", false),
            ("f3d:model:sketch#ring", "0,no", false),
            ("f3d:model:sketch#ring", "", false),
        ] {
            let original = json!({"kind": "historical_faces", "value": {"faces": ["top"]}});
            let mut document = json!({"model": {"features": [{"id": "f3d:public@model:feature#cut", "source_properties": {
                "historical_face_sketch": reference, "historical_face_profiles": indices
            }, "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind": "planar", "value": original}}}}}]}});
            restore_sketch_profiles(
                &mut document,
                &BTreeMap::from([("f3d:public@model:sketch#ring".to_owned(), 2)]),
            );
            let result = &document["model"]["features"][0]["definition"]["value"]["value"]
                ["profile"]["value"];
            if restored {
                assert_eq!(
                    result,
                    &json!({"kind": "sketch_profiles", "value": {"sketch": "f3d:public@model:sketch#ring", "profiles": [0,1]}})
                );
            } else {
                assert_eq!(result, &original);
            }
        }
    }

    #[test]
    fn a_repeated_component_carries_a_sketch_at_the_only_fitting_instance() {
        let model = repeated_sketch_part([100.0, 10.0], selected_layout_profile());
        let part = slice_repeated_sketch(&model);
        assert!(feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
        let wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let frame = &wire["model"]["sketches"][0]["placement"]["frame"];
        assert_eq!(frame["origin"], json!({"x": 0.0, "y": 0.0, "z": 0.0}));
        assert_eq!(frame["u_axis"], json!({"x": 0.0, "y": 1.0, "z": 0.0}));
        assert_eq!(
            wire["model"]["features"][0]["product_definition"],
            "f3d:model:component#block"
        );
    }

    #[test]
    fn a_repeated_component_leaves_out_a_sketch_when_both_instances_fit() {
        let part = slice_repeated_sketch(&repeated_sketch_part(
            [0.0, 10.0],
            selected_layout_profile(),
        ));
        assert!(!feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
    }

    #[test]
    fn a_repeated_component_leaves_out_a_sketch_when_neither_instance_fits() {
        let part = slice_repeated_sketch(&repeated_sketch_part(
            [100.0, 200.0],
            selected_layout_profile(),
        ));
        assert!(!feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
    }

    #[test]
    fn a_repeated_component_uses_region_boundaries_to_place_a_sketch() {
        for regions in [
            json!([{"kind": "loops", "outer": 0, "holes": []}]),
            json!([{"kind": "trimmed", "outer_boundary": [
                {"entity": "synthetic:model:sketch-entity#0", "parameter_range": [0.0, 1.0], "reversed": false},
                {"entity": "synthetic:model:sketch-entity#1", "parameter_range": [0.0, 1.0], "reversed": false},
                {"entity": "synthetic:model:sketch-entity#2", "parameter_range": [0.0, 1.0], "reversed": false},
                {"entity": "synthetic:model:sketch-entity#3", "parameter_range": [0.0, 1.0], "reversed": false}], "hole_boundaries": []}]),
        ] {
            let selection = json!({"kind": "sketch_regions", "value": {
                "sketch": "synthetic:model:sketch#layout", "regions": regions}});
            let part = slice_repeated_sketch(&repeated_sketch_part([100.0, 10.0], selection));
            assert!(feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
        }
    }

    #[test]
    fn a_repeated_component_checks_every_curve_for_a_whole_sketch_selection() {
        let selection = json!({"kind": "sketch", "value": "synthetic:model:sketch#layout"});
        let model = repeated_sketch_part([100.0, 10.0], selection.clone());
        let part = slice_repeated_sketch(&model);
        assert!(!feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["design"]["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .pop();
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let part = slice_repeated_sketch(&model);
        assert!(feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
    }

    #[test]
    fn a_native_selection_of_the_same_sketch_does_not_stop_the_instance_check() {
        let model = repeated_sketch_part([100.0, 10.0], selected_layout_profile());
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut native = wire["design"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|feature| feature["id"] == "synthetic:model:feature#extrude")
            .unwrap()
            .clone();
        native["id"] = json!("synthetic:model:feature#native");
        native["definition"]["operation"]["value"]["output"]["boolean"] =
            json!({"kind":"apply","op":{"kind":"join"}});
        native["definition"]["operation"]["value"]["profile"]["picks"]["value"] = json!([
            {"target":{"kind":"sketch","value":"synthetic:model:sketch#layout"}},
            {"target":{"kind":"native","value":{}}}
        ]);
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(native);
        wire["design"]["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"feature","value":"synthetic:model:feature#native"}));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let part = slice_repeated_sketch(&model);
        assert!(feature_ids(&part).contains(&"synthetic:model:feature#sketch".to_owned()));
    }

    /// The ids of the rows a feature numbered `n` of the design fixtures writes: the sketch row
    /// it owns, then its own.
    fn rows_of(n: u32, sketch: u32) -> Vec<String> {
        use crate::design_history::tests as design;
        vec![
            crate::design_history::synthetic(&design::feature_id(n), &design::sketch_id(sketch)),
            design::feature_id(n),
        ]
    }

    #[test]
    fn component_slices_keep_stored_input_evaluations() {
        use crate::design_history::tests as design;
        let features = (1..=4)
            .map(|n| {
                design::feature(
                    n,
                    "Step",
                    design::extrude(
                        if n % 2 == 1 { 1 } else { 2 },
                        Some(design::blind(2.0)),
                        design::new_body(),
                    ),
                )
            })
            .collect();
        let mut model = component_histories(
            design::two_scopes(
                features,
                vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
                &[2, 4],
            ),
            "other",
            true,
            0,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let records =
            serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
        let mut evaluations = Vec::new();
        for (scope_index, first, second) in [(0, 1, 3), (1, 2, 4)] {
            let scope = wire["design"]["scopes"][scope_index]["definition"].clone();
            let at = json!({"kind":"after","value":{"kind":"feature","value":design::feature_id(second)}});
            wire["design"]["scopes"][scope_index]["current"] = json!([
                {"at":at,"bodies":[],"poses":[],"status":"current"}]);
            let later = format!("test:design:evaluation#later-{first}");
            for (id, feature, base, records) in [
                (
                    format!("test:design:evaluation#input-{first}"),
                    first,
                    json!({"kind":"evaluation","value":later}),
                    records.clone(),
                ),
                (
                    later,
                    second,
                    json!({"kind":"current","value":at}),
                    serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap(),
                ),
            ] {
                evaluations.push(json!({"id":id,"scope":scope,"status":"current",
                    "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":design::feature_id(feature)}}},
                    "content":{"base":base,"delta":{"records":records,"removed":[],"names":[],
                        "owners":{},"members":{},"instance_bodies":[],"poses":[]}}}));
            }
        }
        wire["design"]["evaluations"] = json!(evaluations);
        *model.ir = crate::test_products::read(&wire);
        assert_eq!(model.ir.design.evaluations.len(), 4);
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut Report::default(),
        )
        .unwrap()
        .unwrap();
        for (name, second) in [("Block", 3), ("Other", 4)] {
            let part = assembly
                .parts
                .iter()
                .find(|part| part.name == name)
                .unwrap();
            assert_eq!(part.ir.design.evaluations.len(), 2);
            assert_eq!(part.ir.design.scopes.len(), 1);
            assert!(part
                .ir
                .design
                .evaluations
                .iter()
                .all(|evaluation| evaluation.scope == part.ir.design.scopes[0].definition));
            let index = crate::design_history::states::StateIndex::new(&part.ir);
            assert!(index.input_topology(&design::feature_id(second)).is_some());
        }
    }

    /// One timeline of two components: Block's step, Other's step, then a second step of Block.
    /// The states run back from the current bodies of both, as a Fusion design stores them.
    #[test]
    fn a_component_slice_restates_a_shared_timeline_over_its_own_bodies() {
        use crate::design_history::tests as design;
        let step = |n| {
            design::feature(
                n,
                "Step",
                design::extrude(1, Some(design::blind(2.0)), design::new_body()),
            )
        };
        let mut model = component_histories(
            design::scopes(
                vec![step(1), step(2), step(3)],
                vec![design::square_sketch(1, 1)],
                &[],
            ),
            "other",
            true,
            0,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let ours =
            serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
        let ids: Vec<String> = ours
            .as_object()
            .unwrap()
            .values()
            .flat_map(|rows| rows.as_array().unwrap())
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect();
        let mut text = ours.to_string();
        for id in &ids {
            text = text.replace(&format!("\"{id}\""), &format!("\"{id}-other\""));
        }
        let theirs: Value = serde_json::from_str(&text).unwrap();
        let mut both = ours.clone();
        for (arena, rows) in both.as_object_mut().unwrap() {
            rows.as_array_mut()
                .unwrap()
                .extend(theirs[arena].as_array().unwrap().iter().cloned());
        }
        wire["geometry"] = both;
        let (block, other) = (
            ours["bodies"][0]["id"].clone(),
            theirs["bodies"][0]["id"].clone(),
        );
        let definitions = wire["model"]["product_definitions"].clone();
        for (at, body) in [(0, &block), (1, &other)] {
            wire["model"]["product_definitions"][at]["bodies"] = json!([body]);
        }
        for (at, owner) in [(0, 0), (1, 1), (2, 0)] {
            wire["design"]["features"][at]["component"] = definitions[owner]["id"].clone();
        }
        let root = json!("synthetic:fixture:definition#file");
        wire["design"]["scopes"][0]["definition"] = root.clone();
        let after =
            |n| json!({"kind":"after","value":{"kind":"feature","value":design::feature_id(n)}});
        wire["design"]["scopes"][0]["current"] = json!([
            {"at": after(3), "bodies": [block, other], "poses": [], "status": "current"}]);
        // Block's second step moved a point; Other's step made its whole body.
        let mut moved = ours["points"][0].clone();
        moved["position"]["x"] = json!(-4.0);
        let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        let mut earlier = nothing.clone();
        earlier["points"] = json!([moved]);
        let removed: Vec<Value> = theirs
            .as_object()
            .unwrap()
            .iter()
            .flat_map(|(arena, rows)| {
                let kind = match arena.as_str() {
                    "bodies" => "body",
                    "vertices" => "vertex",
                    name => name.strip_suffix('s').unwrap(),
                };
                rows.as_array()
                    .unwrap()
                    .iter()
                    .map(move |row| json!({"kind": kind, "value": row["id"]}))
            })
            .collect();
        let state = |n: u32, base: Value, records: &Value, removed: &[Value]| {
            json!({"id": format!("test:design:evaluation#after-{n}"), "scope": root,
                "status": "current", "of": {"kind": "state", "value": after(n)},
                "content": {"base": base, "delta": {"records": records, "removed": removed,
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
        };
        wire["design"]["evaluations"] = json!([
            state(
                2,
                json!({"kind": "current", "value": after(3)}),
                &earlier,
                &[]
            ),
            state(
                1,
                json!({"kind": "evaluation", "value": "test:design:evaluation#after-2"}),
                &nothing,
                &removed
            ),
        ]);
        *model.ir = crate::test_products::read(&wire);
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut Report::default(),
        )
        .unwrap()
        .unwrap();
        let held = |name: &str, n: u32| {
            let part = &assembly
                .parts
                .iter()
                .find(|part| part.name == name)
                .unwrap()
                .ir;
            let state = cadmpeg_ir::design::refs::Evaluated::State(
                serde_json::from_value(after(n)).unwrap(),
            );
            let row = part
                .design
                .evaluations
                .iter()
                .find(|row| row.of == state)
                .unwrap_or_else(|| panic!("{name} holds no state after step {n}"));
            let records = part
                .resolved_evaluation_state(
                    &row.id,
                    &cadmpeg_core::decode::ResourceLimits::default(),
                )
                .unwrap()
                .records()
                .clone();
            serde_json::to_value(records).unwrap()
        };
        let input = held("Block", 1);
        assert_eq!(input["bodies"].as_array().unwrap().len(), 1);
        assert_eq!(input["bodies"][0]["id"], block);
        assert_eq!(
            input["faces"].as_array().unwrap().len(),
            ours["faces"].as_array().unwrap().len()
        );
        let point = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == moved["id"])
            .unwrap();
        assert_eq!(point["position"]["x"], json!(-4.0));
        let theirs_after = held("Other", 2);
        assert_eq!(theirs_after["bodies"].as_array().unwrap().len(), 1);
        assert_eq!(theirs_after["bodies"][0]["id"], other);
        let part = assembly
            .parts
            .iter()
            .find(|part| part.name == "Block")
            .unwrap();
        let index = crate::design_history::states::StateIndex::new(&part.ir);
        let topology = index.input_topology(&design::feature_id(3)).unwrap();
        assert_eq!(topology["bodies"], json!([block]));
    }

    /// A slice of steps 1 and 4 keeps the sketch of step 2, which another component's step 3
    /// uses too. No state is stored between the sketch and step 3.
    #[test]
    fn a_kept_sketch_brings_no_body_of_the_step_beside_it() {
        use crate::design_history::tests as design;
        let extrude =
            |sketch| design::extrude(sketch, Some(design::blind(2.0)), design::new_body());
        let ir = design::design_only(
            vec![
                design::feature(1, "Ours", extrude(1)),
                design::feature(
                    2,
                    "Profile",
                    json!({"kind": "sketch", "value": design::sketch_id(2)}),
                ),
                design::feature(3, "Theirs", extrude(2)),
                design::feature(4, "Ours again", extrude(2)),
            ],
            vec![design::square_sketch(1, 1), design::square_sketch(2, 2)],
            None,
        );
        let ours = serde_json::to_value(&ir.geometry).unwrap();
        let mut text = ours.to_string();
        for rows in ours.as_object().unwrap().values() {
            for row in rows.as_array().unwrap() {
                let id = row["id"].as_str().unwrap();
                text = text.replace(&format!("\"{id}\""), &format!("\"{id}-other\""));
            }
        }
        let theirs: Value = serde_json::from_str(&text).unwrap();
        let mut both = ours.clone();
        for (arena, rows) in both.as_object_mut().unwrap() {
            rows.as_array_mut()
                .unwrap()
                .extend(theirs[arena].as_array().unwrap().iter().cloned());
        }
        let removed: Vec<Value> = theirs
            .as_object()
            .unwrap()
            .iter()
            .flat_map(|(arena, rows)| {
                let kind = match arena.as_str() {
                    "bodies" => "body",
                    "vertices" => "vertex",
                    name => name.strip_suffix('s').unwrap(),
                };
                rows.as_array()
                    .unwrap()
                    .iter()
                    .map(move |row| json!({"kind": kind, "value": row["id"]}))
            })
            .collect();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["geometry"] = both;
        let scope = wire["design"]["scopes"][0]["definition"].clone();
        let bodies = json!([ours["bodies"][0]["id"], theirs["bodies"][0]["id"]]);
        for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
            let own = definition["id"] == scope;
            definition["bodies"] = if own { bodies.clone() } else { json!([]) };
        }
        let after =
            |n| json!({"kind":"after","value":{"kind":"feature","value":design::feature_id(n)}});
        wire["design"]["scopes"][0]["current"] =
            json!([{"at": after(4), "bodies": bodies, "poses": [], "status": "current"}]);
        // Step 4 moved a point of our body, and step 3 made the whole of theirs.
        let mut moved = ours["points"][0].clone();
        moved["position"]["x"] = json!(-4.0);
        let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        let mut earlier = nothing.clone();
        earlier["points"] = json!([moved]);
        let state = |n: u32, base: Value, records: &Value, removed: &[Value]| {
            json!({"id": format!("test:design:evaluation#after-{n}"), "scope": scope,
                "status": "current", "of": {"kind": "state", "value": after(n)},
                "content": {"base": base, "delta": {"records": records, "removed": removed,
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
        };
        wire["design"]["evaluations"] = json!([
            state(
                3,
                json!({"kind": "current", "value": after(4)}),
                &earlier,
                &[]
            ),
            state(
                1,
                json!({"kind": "evaluation", "value": "test:design:evaluation#after-3"}),
                &nothing,
                &removed
            ),
        ]);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let index = stored_states::Index::new(&ir).unwrap();
        let members: Vec<String> = (1..5).map(design::feature_id).collect();
        // The bodies of the states of a slice that keeps the steps `kept`.
        let held = |kept: &[u32]| {
            let kept: Vec<String> = kept.iter().map(|n| design::feature_id(*n)).collect();
            let mut slice = ir.design.clone();
            slice
                .features
                .retain(|feature| kept.iter().any(|id| id == feature.id.as_str()));
            let scope = &ir.design.scopes[0];
            let states = stored_states::retain(
                &slice,
                &serde_json::from_value(ours.clone()).unwrap(),
                &ir,
                &index,
                &stored_states::Timeline {
                    scope,
                    configuration: None,
                    members: &members,
                    container: &scope.roots[0],
                },
            )
            .unwrap();
            assert!(!states.is_empty());
            let text = serde_json::to_string(&states).unwrap();
            (
                text.contains(ours["bodies"][0]["id"].as_str().unwrap()),
                text.contains("-other\""),
            )
        };
        assert_eq!(held(&[1, 2, 4]), (true, false));
        // The step that made the other body brings it.
        assert_eq!(held(&[1, 2, 3, 4]), (true, true));
    }

    #[test]
    fn each_components_own_history_comes_with_the_component() {
        use crate::design_history::tests as design;
        let model = with_history();
        for threads in [1, 4] {
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                threads,
                crate::PartPositions::LastShown,
                &mut Report::default(),
            )
            .unwrap()
            .unwrap();
            let named = |name: &str| {
                assembly
                    .parts
                    .iter()
                    .find(|part| part.name == name)
                    .unwrap_or_else(|| panic!("no part {name}"))
            };
            assert_eq!(feature_ids(named("Block")), rows_of(1, 1));
            // Other consumes its own sketch, and cannot pull in Block's history.
            assert_eq!(feature_ids(named("Other")), rows_of(2, 2));
            // Each part's own sketch keeps its own plane and entities.
            for (name, sketch) in [("Block", 1), ("Other", 2)] {
                let wire = crate::ir_wire::to_value(&named(name).ir).unwrap();
                assert_eq!(wire["model"]["sketches"].as_array().unwrap().len(), 1);
                assert_eq!(
                    wire["model"]["sketches"][0]["id"],
                    design::sketch_id(sketch)
                );
                assert_eq!(
                    wire["model"]["sketch_entities"].as_array().unwrap().len(),
                    4
                );
            }
        }
    }

    #[test]
    fn root_owned_history_goes_only_to_the_loose_body_part_when_it_exists() {
        use crate::design_history::tests as design;
        for loose in [false, true] {
            let model = component_histories(
                design::scopes(
                    vec![
                        design::feature(
                            1,
                            "Block",
                            design::extrude(1, Some(design::blind(5.0)), design::new_body()),
                        ),
                        design::feature(
                            2,
                            "Other",
                            design::extrude(2, Some(design::blind(6.0)), design::new_body()),
                        ),
                        design::feature(
                            3,
                            "Root",
                            design::extrude(3, Some(design::blind(7.0)), design::new_body()),
                        ),
                    ],
                    vec![
                        design::square_sketch(1, 1),
                        design::square_sketch(2, 2),
                        design::square_sketch(3, 3),
                    ],
                    &[&[2], &[3]],
                ),
                "other",
                true,
                0,
            );
            let model = if loose {
                let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
                let mut body = wire["geometry"]["bodies"][0].clone();
                body["id"] = json!("synthetic:model:body#loose");
                wire["geometry"]["bodies"]
                    .as_array_mut()
                    .unwrap()
                    .push(body);
                Model {
                    ir: crate::test_products::read(&wire).into(),
                    ..model
                }
            } else {
                model
            };
            for threads in [1, 4] {
                let (assembly, _) = local_components_with_threads(
                    &model,
                    &BTreeMap::new(),
                    threads,
                    crate::PartPositions::LastShown,
                    &mut Report::default(),
                )
                .unwrap()
                .unwrap();
                let root = rows_of(3, 3);
                assert!(assembly
                    .parts
                    .iter()
                    .take(2)
                    .all(|part| root.iter().all(|id| !feature_ids(part).contains(id))));
                assert_eq!(assembly.own_part.is_some(), loose);
                if let Some(own) = assembly.own_part {
                    assert_eq!(feature_ids(&assembly.parts[own]), root);
                }
            }
        }
    }

    #[test]
    fn a_sub_assemblys_own_bodies_keep_its_owned_history() {
        use crate::design_history::tests as design;
        let model = nested(true, None);
        // One scope that spans components: the feature states the one that owns it.
        let source = design::design_only(
            vec![design::feature(
                1,
                "Frame block",
                design::extrude(1, Some(design::blind(5.0)), design::new_body()),
            )],
            vec![design::square_sketch(1, 1)],
            None,
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["design"] = crate::ir_wire::to_value(&source).unwrap()["design"].clone();
        wire["design"]["features"][0]["component"] = json!("f3d:model:component#frame");
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        for threads in [1, 4] {
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                threads,
                crate::PartPositions::LastShown,
                &mut Report::default(),
            )
            .unwrap()
            .unwrap();
            let inner = assembly.parts[0].assembly.as_ref().unwrap();
            assert!(feature_ids(&inner.parts[0]).is_empty());
            assert_eq!(
                feature_ids(&inner.parts[inner.own_part.unwrap()]),
                rows_of(1, 1)
            );
        }
    }

    #[test]
    fn a_sub_assembly_with_only_saved_edges_builds_no_solid_of_its_own() {
        use crate::design_history::tests as design;
        let (part, mut wire) = nested_wire(true, None);
        let source = design::design_only(
            vec![design::feature(
                1,
                "Frame block",
                design::extrude(1, Some(design::blind(5.0)), design::new_body()),
            )],
            vec![design::square_sketch(1, 1)],
            None,
        );
        wire["design"] = crate::ir_wire::to_value(&source).unwrap()["design"].clone();
        wire["design"]["features"][0]["component"] = json!("f3d:model:component#frame");
        // The frame's own body is a body without faces, beside the block it holds.
        let mut edges = wire["geometry"]["bodies"][0].clone();
        edges["id"] = json!("synthetic:test:body#edges");
        edges["kind"] = json!("wire");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(edges);
        wire["model"]["product_definitions"][0]["bodies"] = json!(["synthetic:test:body#edges"]);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..part
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        let inner = assembly.parts[0].assembly.as_ref().unwrap();
        let own = feature_ids(&inner.parts[inner.own_part.unwrap()]);
        assert!(!own.contains(&rows_of(1, 1)[1]), "{own:?}");
    }

    #[test]
    fn an_unknown_scope_does_not_seed_root_owned_history() {
        let model = with_history();
        let document = crate::ir_wire::to_value(&model.ir).unwrap();
        let body = model.ir.geometry.bodies[0].id.to_string();
        let part = only(
            &model,
            &document,
            &[&body],
            HistoryOwner::Unknown,
            "Block".to_owned(),
        )
        .unwrap();
        assert!(feature_ids(&part).is_empty());
    }

    #[test]
    fn a_component_that_is_empty_in_the_source_is_placed_empty() {
        // Every body belongs to `Block`, so `Carriage`, naming none and holding none, is
        // empty rather than unattributed.
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(
                json!({"id": "f3d:model:component#carriage", "kind": "part", "label": "Carriage", "bom_properties": {}, "bodies": []}),
            );
        wire["model"]["occurrences"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "f3d:model:occurrence#2",
                "prototype": {"kind": "local", "definition": "f3d:model:component#carriage"},
                "parent": root(), "ordinal": 2,
                "transform": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
                "scale": [1.0, 1.0, 1.0],
            }));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        assert_eq!(assembly.parts.len(), 2);
        assert_eq!(assembly.parts[1].name, "Carriage");
        assert!(assembly.parts[1].ir.geometry.bodies.is_empty());
        assert_eq!(assembly.placements.len(), 3);
        let counts = assembly.completeness();
        assert_eq!(
            (counts.placed, counts.placed_empty, counts.placements()),
            (2, 1, 3)
        );
        assert!(!counts.is_complete());
    }

    #[test]
    fn external_occurrences_without_brep_stay_placed() {
        for kind in ["external", "unresolved"] {
            let mut occurrence = placed(0, "frame", root(), 25.0);
            occurrence["prototype"] = json!({"kind": kind});
            let (part, mut wire) = nested_wire(false, Some(json!([occurrence])));
            for rows in wire["geometry"].as_object_mut().unwrap().values_mut() {
                if rows.is_array() {
                    *rows = json!([]);
                }
            }
            wire["model"]["product_definitions"] = json!([]);
            let mut model = Model {
                ir: crate::test_products::read(&wire).into(),
                ..part
            };
            let mut report = Report::default();
            crate::local_components(&mut model, 1, crate::PartPositions::Smart, &mut report);
            let assembly = model
                .assembly
                .as_ref()
                .expect("external occurrence becomes an assembly");
            assert_eq!(assembly.placements.len(), 1);
            assert_eq!(assembly.placements[0].transform[0][3], 25.0);
            assert!(assembly.parts[0].ir.geometry.bodies.is_empty());
            let empty = crate::parts::empty_parts(&model);
            assert_eq!(empty.len(), 1);
            assert_eq!(empty[0].cause, crate::parts::EmptyCause::UnresolvedLink);
            assert!(!assembly.completeness().is_complete());
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("linked") || loss.detail.contains("referenced")));
        }
    }

    /// A part with no solid says why: its shape is a mesh, it is a link to a design the file
    /// does not hold, or the file names nothing for it.
    #[test]
    fn an_empty_part_is_named_with_the_reason_it_has_no_bodies() {
        use crate::parts::{empty_parts, EmptyCause};
        use cadmpeg_ir::math::Point3;
        use cadmpeg_ir::tessellation::{Meshed, Tessellation, TessellationId, TessellationMesh};

        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        for (key, name) in [(2, "Scan"), (3, "Bare")] {
            wire["model"]["product_definitions"]
                .as_array_mut()
                .unwrap()
                .push(
                    json!({"id": format!("f3d:model:component#{name}"), "kind": "part",
                    "label": name, "bom_properties": {}, "bodies": []}),
                );
            wire["model"]["occurrences"].as_array_mut().unwrap().push(json!({
                "id": format!("f3d:model:occurrence#{key}"),
                "prototype": {"kind": "local", "definition": format!("f3d:model:component#{name}")},
                "parent": root(), "ordinal": key,
                "transform": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
                "scale": [1.0, 1.0, 1.0],
            }));
        }
        let mut ir = crate::test_products::read(&wire);
        let scan = ir
            .model
            .product_definitions
            .iter()
            .find(|definition| definition.id.as_str().ends_with("#Scan"))
            .unwrap()
            .id
            .clone();
        let point = |x: f64, y: f64| Point3 { x, y, z: 0.0 };
        let mesh = TessellationMesh::List {
            vertices: vec![point(0.0, 0.0), point(4.0, 0.0), point(0.0, 4.0)],
            triangles: vec![[0, 1, 2]],
        };
        ir.model.tessellations.push(
            Tessellation::new(
                TessellationId::mint("f3d:model:tessellation#1").unwrap(),
                mesh,
                Vec::new(),
            )
            .unwrap()
            .with_of(Meshed::definition(scan)),
        );
        let mut model = Model {
            ir: ir.into(),
            ..model
        };
        model.assembly = local_assembly(&model).unwrap();
        let found: Vec<_> = empty_parts(&model)
            .into_iter()
            .map(|part| (part.number, part.name, part.cause))
            .collect();
        assert_eq!(
            found,
            [
                (2, "Scan".to_owned(), EmptyCause::MeshOnly),
                (3, "Bare".to_owned(), EmptyCause::Unstated),
            ]
        );
    }

    #[test]
    fn unavailable_links_do_not_change_an_assembly_with_geometry() {
        let original = local_components(&nested(false, None)).unwrap().unwrap().0;
        for kind in ["external", "unresolved"] {
            let mut missing = placed(3, "missing", root(), 25.0);
            missing["prototype"] = json!({"kind": kind});
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 100.0),
                    placed(1, "block", inside(0), 0.0),
                    placed(2, "block", inside(0), 30.0),
                    missing,
                ])),
            );
            let mut report = Report::default();
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::Smart,
                &mut report,
            )
            .unwrap()
            .unwrap();
            assert_eq!(assembly.placements.len(), original.placements.len());
            assert_eq!(assembly.parts.len(), original.parts.len());
            assert_eq!(
                assembly.placements[0].transform,
                original.placements[0].transform
            );
            assert_eq!(
                assembly.completeness().placed_empty,
                original.completeness().placed_empty
            );
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("occurrence is left out")));
        }
    }

    /// cadmpeg's example cube, owned by component `Block`, placed twice inside a `Frame`
    /// placed 100 mm along X. `frame_owns` gives the frame the cube too; `rows` replaces the
    /// occurrences.
    fn nested(frame_owns: bool, rows: Option<Value>) -> Model {
        let (part, wire) = nested_wire(frame_owns, rows);
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..part
        }
    }

    fn nested_wire(frame_owns: bool, rows: Option<Value>) -> (Model, Value) {
        let part = crate::read(
            Format::InventorPart,
            &fixture("synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let mut wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let body = wire["geometry"]["bodies"][0]["id"].clone();
        let frame_bodies = if frame_owns { json!([body]) } else { json!([]) };
        wire["model"]["product_definitions"] = json!([
            {"id": "f3d:model:component#frame", "kind": "part", "label": "Frame", "bodies": frame_bodies, "bom_properties": {}},
            {"id": "f3d:model:component#block", "kind": "part", "label": "Block", "bodies": [body], "bom_properties": {}},
        ]);
        wire["model"]["occurrences"] = rows.unwrap_or_else(|| {
            json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "block", inside(0), 0.0),
                placed(2, "block", inside(0), 30.0),
            ])
        });
        if wire["model"]["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| {
                row.pointer("/prototype/definition").and_then(Value::as_str)
                    == Some("f3d:model:component#mid")
            })
        {
            wire["model"]["product_definitions"].as_array_mut().unwrap().push(
                json!({"id": "f3d:model:component#mid", "kind": "part", "label": "Mid", "bodies": [], "bom_properties": {}}));
        }
        (part, wire)
    }

    // State fixture picks on their leaf occurrence before the shared recipe writer drops
    // legacy object/subelement fields. Resolved design connector frames are leaf-local.
    fn leaf_joint_picks(wire: &mut Value) {
        let occurrences = wire["model"]["occurrences"].as_array().cloned().unwrap();
        fn visit(value: &mut Value, occurrences: &[Value]) {
            if value.get("operand").is_some() && value.get("frame").is_some() {
                let keys = value["operand"]["subelements"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let mut movement = IDENTITY;
                let mut target = None;
                for key in keys {
                    let Some(row) = occurrences.iter().find(|row| {
                        row["id"].as_str().and_then(|id| id.rsplit('#').next()) == key.as_str()
                    }) else {
                        return;
                    };
                    let transform: Placement3x4 =
                        serde_json::from_value(row["transform"].clone()).unwrap();
                    movement = compose(&movement, &transform);
                    target = Some(row["id"].clone());
                }
                if let Some(mut target) = target {
                    // A joint to an inserted design moves the design as a whole. Its
                    // connector is expressed in that insertion's frame.
                    if value["operand"]["container"]["kind"] == "external" {
                        let leaf = occurrences.iter().find(|row| row["id"] == target).unwrap();
                        target = leaf["parent"]["occurrence"].clone();
                        let frame: Placement3x4 =
                            serde_json::from_value(value["frame"].clone()).unwrap();
                        value["frame"] = json!(compose(&movement, &frame));
                    } else {
                        let frame: Placement3x4 =
                            serde_json::from_value(value["frame"].clone()).unwrap();
                        value["frame"] =
                            json!(compose(&crate::placement::inverse(&movement), &frame));
                    }
                    value["operand"]["container"] =
                        json!({"kind":"occurrence", "occurrence":target});
                    value["operand"]["subelements"] = json!([]);
                }
                return;
            }
            match value {
                Value::Array(rows) => rows.iter_mut().for_each(|row| visit(row, occurrences)),
                Value::Object(fields) => {
                    fields.values_mut().for_each(|row| visit(row, occurrences))
                }
                _ => (),
            }
        }
        visit(&mut wire["model"]["assembly_joints"], &occurrences);
    }

    /// `model` with these assembly joints.
    fn with_joints(model: Model, joints: Value) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["model"]["assembly_joints"] = joints;
        leaf_joint_picks(&mut wire);
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        }
    }

    /// The model with a feature at each ordinal naming the joint with that key, as cadmpeg
    /// binds a joint to the timeline step that made it.
    fn with_joint_features(mut model: Model, bound: &[(u64, &str)]) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // Joint features already live in the design timeline. Reorder those members
        // directly rather than appending model-view rows that the document drops.
        let order: BTreeMap<_, _> = bound.iter().map(|(at, id)| (*id, *at)).collect();
        let positions: BTreeMap<_, _> = wire["design"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|feature| {
                let at = order.get(feature["name"].as_str()?)?;
                Some((feature["id"].as_str()?.to_owned(), *at))
            })
            .collect();
        for container in wire["design"]["containers"].as_array_mut().unwrap() {
            let Some(members) = container["value"]["members"].as_array_mut() else {
                continue;
            };
            let mut joints: Vec<_> = members
                .iter()
                .filter(|member| positions.contains_key(member["value"].as_str().unwrap()))
                .cloned()
                .collect();
            joints.sort_by_key(|member| positions[member["value"].as_str().unwrap()]);
            let mut joints = joints.into_iter();
            for member in members {
                if positions.contains_key(member["value"].as_str().unwrap()) {
                    *member = joints.next().unwrap();
                }
            }
        }
        model.ir.design = serde_json::from_value(wire["design"].take()).unwrap();
        model
    }

    fn ids(rows: &[&Value]) -> Vec<String> {
        rows.iter()
            .map(|row| {
                row["id"]
                    .as_str()
                    .unwrap()
                    .rsplit_once('#')
                    .unwrap()
                    .1
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn joints_solve_in_timeline_order_not_id_order() {
        let rows = |model: Model| {
            with_joints(
                model,
                json!([
                    joint(
                        1,
                        json!({"kind": "fixed"}),
                        connector(None),
                        connector_at(1, &[], facing(IDENTITY))
                    ),
                    joint(
                        2,
                        json!({"kind": "fixed"}),
                        connector(None),
                        connector_at(2, &[], facing(IDENTITY))
                    ),
                    joint(
                        3,
                        json!({"kind": "fixed"}),
                        connector(None),
                        connector_at(3, &[], facing(IDENTITY))
                    ),
                ]),
            )
        };
        let base = || {
            nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 0.0),
                    placed(1, "block", inside(0), 5.0),
                    placed(2, "block", inside(0), 9.0),
                    placed(3, "block", root(), 0.0),
                ])),
            )
        };
        let by_id = local_components(&rows(base())).unwrap().unwrap().0;
        let timeline = with_joint_features(
            rows(base()),
            &[
                (1, "f3d:model:joint#3"),
                (2, "f3d:model:joint#2"),
                (3, "f3d:model:joint#1"),
            ],
        );
        let by_time = local_components(&timeline).unwrap().unwrap().0;
        let held: Vec<_> = by_id.joints.iter().map(|j| j.b.clone()).collect();
        let mut expected = held.clone();
        expected.reverse();
        assert_eq!(held.len(), 3);
        assert_eq!(
            by_time
                .joints
                .iter()
                .map(|j| j.b.clone())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn rigid_group_members_follow_the_first_joint_by_member_number() {
        let rows: Vec<Value> = [
            "f3d:model:joint#3:abc1",
            "f3d:model:joint#3:abc3",
            "f3d:model:joint#3:abc7",
            "f3d:model:joint#3:abc7m10",
            "f3d:model:joint#3:abc7m2",
            "f3d:model:joint#3:abc9",
            "f3d:model:joint#4:foom5",
        ]
        .iter()
        .map(|id| json!({ "id": id }))
        .collect();
        let feature = |ordinal: u64, joint: &str| {
            json!({"id": format!("f#{ordinal}"), "ordinal": ordinal,
                "definition": {"kind": "operation", "value": {"kind": "assembly_joint", "value": {"joint": joint}}}})
        };
        let features = [
            feature(5, "f3d:model:joint#3:abc7"),
            feature(3, "f3d:model:joint#3:abc3"),
            feature(1, "f3d:model:joint#4:foom5"),
            json!({"id": "f#9", "ordinal": 0,
                "definition": {"kind": "operation", "value": {"kind": "native", "value": {}}}}),
        ];
        let ordered = joints_in_timeline_order(&rows, &features);
        assert_eq!(
            ids(&ordered),
            [
                "4:foom5",
                "3:abc3",
                "3:abc7",
                "3:abc7m2",
                "3:abc7m10",
                "3:abc1",
                "3:abc9"
            ]
        );
        // With no features at all, the joints keep their id order.
        let plain = joints_in_timeline_order(&rows, &[]);
        let mut sorted = ids(&plain);
        sorted.sort();
        assert_eq!(ids(&plain), sorted);
    }

    /// One side of a joint: the design's root, or an occurrence (with nested occurrence keys).
    fn connector(occurrence: Option<(u32, &[&str])>) -> Value {
        let operand = match occurrence {
            None => {
                json!({"container": {"kind": "root"}, "object": "root:origin", "subelements": []})
            }
            Some((key, nested)) => json!({
                "container": {"kind": "occurrence", "occurrence": format!("f3d:model:occurrence#{key}"), "occurrence_path": []},
                "object": key.to_string(),
                "subelements": nested,
            }),
        };
        json!({"operand": operand, "frame": IDENTITY, "detached": false})
    }

    /// A connector on occurrence `key` (with nested occurrence keys) with its frame `frame`.
    fn connector_at(key: u32, nested: &[&str], frame: Placement3x4) -> Value {
        let mut out = connector(Some((key, nested)));
        out["frame"] = json!(frame);
        out
    }

    /// A placement at `origin`, turned by `turn` radians about z.
    fn at(origin: [f64; 3], turn: f64) -> Placement3x4 {
        let (s, c) = turn.sin_cos();
        [
            [c, -s, 0.0, origin[0]],
            [s, c, 0.0, origin[1]],
            [0.0, 0.0, 1.0, origin[2]],
        ]
    }

    /// `frame` turned half a turn about its x axis, as a joint's frame faces the other.
    fn facing(frame: Placement3x4) -> Placement3x4 {
        compose(&frame, &FACING)
    }

    /// Block 2's placement in the world (and the joint, and the notes) once one joint `kind`
    /// joins block 2 (stored at x = 130) to block 1 (placed at x = 100 in the world) with
    /// these connectors, block 2's first.
    fn joined(kind: Value, a: Value, b: Value) -> (Placement3x4, Joint, Vec<String>) {
        let model = with_joints(nested(false, None), json!([joint(1, kind, a, b)]));
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        let world = world_at(&assembly, &[0, 1]).unwrap();
        (world, assembly.joints[0].clone(), notes)
    }

    fn near(a: &Placement3x4, b: &Placement3x4) -> bool {
        same(a, b)
    }

    #[test]
    fn a_joint_from_an_occurrence_to_one_inside_it_moves_the_inner_one() {
        // The frame (stored at x = 100) joined rigidly to block 2 inside it, the frame's side
        // first, as a rigid group holds its members to its first: the frame keeps its stored
        // placement and block 2 moves to meet it. Moving the frame would move block 2 with it.
        let row = joint(
            1,
            json!({"kind": "fixed"}),
            connector_at(0, &[], at([5.0, 0.0, 0.0], 0.0)),
            connector_at(2, &[], at([0.0, 0.0, 0.0], 0.0)),
        );
        let model = with_joints(nested(false, None), json!([row]));
        let (assembly, _) = local_components(&model).unwrap().unwrap();
        let joint = &assembly.joints[0];
        assert_eq!((joint.a.clone(), joint.b.clone()), (vec![0], vec![0, 1]));
        let frame = world_at(&assembly, &[0]).unwrap();
        assert!(near(&frame, &at([100.0, 0.0, 0.0], 0.0)), "{frame:?}");
        let block = world_at(&assembly, &[0, 1]).unwrap();
        assert!(near(
            &compose(&block, &joint.frame_b),
            &compose(&compose(&frame, &joint.frame_a), &joint.meeting())
        ));
    }

    #[test]
    fn joints_recover_an_unstored_holder_from_a_placed_descendant() {
        for reverse in [false, true] {
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 0.0),
                    placed(1, "block", inside(0), 24.0),
                ])),
            );
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            let (a, b) = if reverse {
                (vec![0, 0], vec![0])
            } else {
                (vec![0], vec![0, 0])
            };
            assembly.joints = vec![Joint {
                conflicting: false,
                as_built_group: false,
                a,
                b,
                frame_a: IDENTITY,
                frame_b: IDENTITY,
                motion: Motion::Rigid,
                flip: true,
                suppressed: false,
            }];
            assembly.remember_placements();
            let notes = place_by_joints_with(
                &mut assembly,
                &BTreeSet::from([vec![0, 0]]),
                &BTreeSet::from([vec![0, 0]]),
                &BTreeSet::from([vec![0]]),
            );
            assert!(notes.is_empty(), "{notes:?}");
            for path in [vec![0], vec![0, 0]] {
                assert!(near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([24.0, 0.0, 0.0], 0.0)
                ));
            }
            assert!(!assembly.joints[0].suppressed);
        }
    }

    #[test]
    fn a_copy_held_by_its_own_joint_is_not_held_again_through_a_part_inside_it() {
        // A rigid group holding a frame placed twice, and a block inside that frame, to the
        // design: the frame's own joint holds it, and the block's joint, which could only hold
        // the whole frame, is left out instead of holding it a second time.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "block", inside(1), 30.0),
            ])),
        );
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            model,
            json!([
                joint(1, fixed.clone(), connector(None), connector(Some((3, &[])))),
                joint(2, fixed, connector(None), connector(Some((1, &[])))),
            ]),
        );
        let (assembly, left_out) = local_components(&model).unwrap().unwrap();
        let sides: Vec<_> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        assert_eq!(sides, [(vec![], vec![1])]);
        assert_eq!(
            left_out,
            [
                "joint 1: it is left out: the copy of the component placed more than once that \
              its part is in is held by joint 2 itself"
            ]
        );
    }

    #[test]
    fn a_suppressed_joint_does_not_stand_in_for_an_active_one() {
        // As above, but the frame's own joint is suppressed: only the block's joint holds the
        // frame, so it is kept. With both suppressed, one is enough again.
        for (block_off, kept) in [(false, vec![false, true]), (true, vec![true])] {
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 0.0),
                    placed(1, "frame", root(), 100.0),
                    placed(2, "block", inside(0), 30.0),
                    placed(3, "block", inside(1), 30.0),
                ])),
            );
            let fixed = json!({"kind": "fixed"});
            let mut block = joint(1, fixed.clone(), connector(None), connector(Some((3, &[]))));
            block["suppressed"] = json!(block_off);
            let mut frame = joint(2, fixed, connector(None), connector(Some((1, &[]))));
            frame["suppressed"] = json!(true);
            let model = with_joints(model, json!([block, frame]));
            let (assembly, _) = local_components(&model).unwrap().unwrap();
            let suppressed: Vec<bool> = assembly.joints.iter().map(|j| j.suppressed).collect();
            assert_eq!(suppressed, kept);
            assert!(assembly
                .joints
                .iter()
                .all(|j| j.a.is_empty() && j.b == vec![1]));
        }
    }

    #[test]
    fn an_aligned_joint_meets_its_frames_z_to_z() {
        // The same rigid joint with both frames pointing up: face to face, block 2 is turned
        // over to meet block 1; aligned, it is not turned.
        let placed_with = |flip: bool| {
            let row = joint(
                1,
                json!({"kind": "fixed"}),
                connector_at(2, &[], at([0.0, 0.0, 0.0], 0.0)),
                connector_at(1, &[], at([10.0, 0.0, 0.0], 0.0)),
            );
            // The joint as the file gives it, then the parts placed by it with each sense.
            let model = with_joints(nested(false, None), json!([row]));
            let mut joint = local_components(&model).unwrap().unwrap().0.joints[0].clone();
            joint.flip = flip;
            let mut fresh = local_components(&nested(false, None)).unwrap().unwrap().0;
            fresh.joints = vec![joint];
            let notes = place_by_joints(&mut fresh, &BTreeSet::new());
            assert!(notes.is_empty(), "{notes:?}");
            world_at(&fresh, &[0, 1]).unwrap()
        };
        assert!(near(&placed_with(true), &at([110.0, 0.0, 0.0], 0.0)));
        assert!(near(
            &placed_with(false),
            &compose(&at([110.0, 0.0, 0.0], 0.0), &FACING)
        ));
    }

    #[test]
    fn a_joint_takes_its_flip_from_its_operands_frame_sense() {
        let flip = |sense: Option<&str>| {
            let mut row = joint(
                1,
                json!({"kind": "fixed"}),
                connector_at(2, &[], at([0.0, 0.0, 0.0], 0.0)),
                connector_at(1, &[], at([10.0, 0.0, 0.0], 0.0)),
            );
            if let Some(sense) = sense {
                row["operands"]["value"]["frame_sense"] = json!(sense);
            }
            let model = with_joints(nested(false, None), json!([row]));
            local_components(&model).unwrap().unwrap().0.joints[0].flip
        };
        assert!(flip(Some("aligned")));
        assert!(!flip(Some("opposed")));
        assert!(!flip(None));
    }

    #[test]
    fn a_joint_left_out_is_noted_with_its_kind_for_the_writer() {
        let row = joint(
            1,
            json!({"kind": "cylindrical"}),
            connector_at(2, &[], IDENTITY),
            connector_at(1, &[], IDENTITY),
        );
        let model = with_joints(nested(false, None), json!([row]));
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(assembly.joints.is_empty());
        assert_eq!(
            assembly.joint_notes,
            [JointNote {
                text: "joint 1: cylindrical joints are not converted yet".to_owned(),
                family: Some("cylindrical".to_owned()),
            }]
        );
        assert_eq!(notes, ["joint 1: cylindrical joints are not converted yet"]);
    }

    #[test]
    fn a_step_that_could_not_be_read_is_noted_by_its_quoted_name() {
        let row = joint(
            1,
            json!({"kind": "fixed"}),
            connector_at(2, &[], IDENTITY),
            connector_at(1, &[], IDENTITY),
        );
        let mut model = with_joints(nested(false, None), json!([row]));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // The design states the joint; drop the rows read from it, so that they are read
        // again from the changed step.
        wire["model"]
            .as_object_mut()
            .unwrap()
            .remove("assembly_joints");
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            if feature["definition"]["operation"]["kind"] == "joint" {
                feature["name"] = json!("Rigid \"1\"");
                feature["definition"]["operation"] = json!({"kind":"unresolved",
                    "value":{"family":"joint","native_options":{},"source_settings":{}}});
            }
        }
        *model.ir = crate::test_products::read(&wire);
        let (_, notes) = local_components(&model).unwrap().unwrap();
        let expected = "joint 1 (\"Rigid '1'\"): what it holds together can't be read yet";
        assert!(notes.iter().any(|note| note == expected), "{notes:?}");
    }

    #[test]
    fn a_joint_is_aligned_only_when_its_source_says_so() {
        let sensed =
            |sense: &str| json!({"operands": {"kind": "pair", "value": {"frame_sense": sense}}});
        assert!(frame_aligned(&sensed("aligned")));
        assert!(!frame_aligned(&sensed("opposed")));
        assert!(!frame_aligned(
            &json!({"operands": {"kind": "pair", "value": {}}})
        ));
        // Only the operands carry the sense: a stray top-level field is not read.
        assert!(!frame_aligned(&json!({"frame_sense": "aligned"})));
    }

    #[test]
    fn a_copys_joint_to_a_part_inside_it_is_the_components_own() {
        // A frame placed twice (x = 0 and x = 100), each copy's rigid group holding its
        // block: the second copy's joint is the component's own, written through the first
        // copy, so it is one joint with the first's and the second copy stays at x = 100.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "block", inside(1), 30.0),
            ])),
        );
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    fixed.clone(),
                    connector(Some((0, &[]))),
                    connector(Some((2, &[])))
                ),
                joint(
                    2,
                    fixed,
                    connector(Some((1, &[]))),
                    connector(Some((3, &[])))
                ),
            ]),
        );
        let (assembly, _) = local_components(&model).unwrap().unwrap();
        let sides: Vec<_> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        assert_eq!(sides, [(vec![0], vec![0, 0])]);
        let second = world_at(&assembly, &[1]).unwrap();
        assert!(near(&second, &at([100.0, 0.0, 0.0], 0.0)), "{second:?}");
    }

    #[test]
    fn an_open_joint_keeps_the_partner_with_a_non_identity_stored_world_pose() {
        // The second holder position reverses which local pose is identity;
        // the same partner must stay fixed in world coordinates in both cases.
        for holder_x in [0.0, 20.0] {
            for reverse in [false, true] {
                let model = nested(
                    false,
                    Some(json!([
                        placed(0, "frame", root(), holder_x),
                        placed(1, "block", inside(0), 20.0 - holder_x),
                        placed(2, "block", inside(0), -holder_x),
                    ])),
                );
                let mut assembly = local_components(&model).unwrap().unwrap().0;
                let mut joint = Joint {
                    conflicting: false,
                    as_built_group: false,
                    a: vec![0, 0],
                    b: vec![0, 1],
                    frame_a: at([7.0, 0.0, 0.0], 0.0),
                    frame_b: IDENTITY,
                    motion: Motion::Rigid,
                    flip: true,
                    suppressed: false,
                };
                if reverse {
                    std::mem::swap(&mut joint.a, &mut joint.b);
                    std::mem::swap(&mut joint.frame_a, &mut joint.frame_b);
                }
                assembly.joints = vec![joint];
                assembly.remember_placements();
                let notes = place_by_joints(&mut assembly, &BTreeSet::new());
                assert!(notes.is_empty(), "{notes:?}");
                for (path, x) in [(vec![0], holder_x), (vec![0, 0], 20.0), (vec![0, 1], 27.0)] {
                    assert!(
                        near(
                            &world_at(&assembly, &path).unwrap(),
                            &at([x, 0.0, 0.0], 0.0)
                        ),
                        "{path:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_joint_picking_an_inserted_containers_child_keeps_its_source_world_pose() {
        // Synthetic definition-owned placements: an insertion at x = 100 holds
        // an identity container with children at x = 5 and 30. Their internal
        // joint binds the container, so an outside pick can promote to it.
        // A source pose holds the picked child in the design. A root joint
        // that asks for a second insertion must be checked, not move its holder.
        for (nested_pick, root_x) in [(false, 105.0), (true, 105.0), (false, 205.0), (true, 205.0)]
        {
            let model = with_mid(nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 100.0),
                    placed(1, "mid", inside(0), 0.0),
                    posed_child(
                        placed(2, "block", inside(1), 5.0),
                        "f3d:Design/BulkStream.dat:design-component-occurrence#11"
                    ),
                    placed(3, "block", inside(1), 30.0),
                ])),
            ));
            let model = with_current_poses(
                model,
                &["f3d:Design/BulkStream.dat:design-component-occurrence#11"],
            );
            let picked = if nested_pick {
                connector_at(0, &["1", "2"], facing(at([5.0, 0.0, 0.0], 0.0)))
            } else {
                connector_at(2, &[], facing(IDENTITY))
            };
            let mut root_frame = connector(None);
            root_frame["frame"] = json!(at([root_x, 0.0, 0.0], 0.0));
            let model = with_joints(
                model,
                json!([
                    joint(
                        1,
                        json!({"kind": "fixed"}),
                        connector_at(2, &[], at([25.0, 0.0, 0.0], 0.0)),
                        connector_at(3, &[], facing(IDENTITY))
                    ),
                    joint(2, json!({"kind": "fixed"}), root_frame, picked),
                ]),
            );
            let (assembly, notes) = local_components(&model).unwrap().unwrap();
            for (path, source) in [
                (vec![0], vec![0]),
                (vec![0, 0], vec![0, 1]),
                (vec![0, 0, 0], vec![0, 1, 2]),
                (vec![0, 0, 1], vec![0, 1, 3]),
            ] {
                let steps = source
                    .iter()
                    .map(|key| {
                        json!({"occurrence": {
                            "kind": "occurrence", "value": format!("f3d:model:occurrence#{key}")
                        }})
                    })
                    .collect::<Vec<_>>();
                let source = model
                    .ir
                    .effective_transform(&serde_json::from_value(json!(steps)).unwrap())
                    .unwrap()
                    .unwrap()
                    .affine_rows();
                let written = world_at(&assembly, &path).unwrap();
                assert!(
                    near(&written, &source),
                    "{path:?}: {written:?} != {source:?}"
                );
            }
            assert_eq!(notes.len(), usize::from(root_x != 105.0), "{notes:?}");
            assert!(!assembly.joints[0].suppressed);
            assert_eq!(assembly.joints[1].suppressed, root_x != 105.0);
        }
    }

    #[test]
    fn root_pose_evidence_survives_another_joint_picking_its_sibling() {
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "mid", inside(0), 0.0),
                posed_child(
                    placed(2, "block", inside(1), 5.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#11"
                ),
                placed(3, "block", inside(1), 30.0),
            ])),
        ));
        let model = with_current_poses(
            model,
            &["f3d:Design/BulkStream.dat:design-component-occurrence#11"],
        );
        let rooted = |number, key, x| {
            let mut frame = connector(None);
            frame["frame"] = json!(at([x, 0.0, 0.0], 0.0));
            joint(
                number,
                json!({"kind": "fixed"}),
                frame,
                connector_at(key, &[], facing(IDENTITY)),
            )
        };
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector_at(2, &[], at([25.0, 0.0, 0.0], 0.0)),
                    connector_at(3, &[], facing(IDENTITY))
                ),
                rooted(2, 2, 105.0),
                rooted(3, 3, 230.0),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        for (path, x) in [
            (vec![0, 0], 100.0),
            (vec![0, 0, 0], 105.0),
            (vec![0, 0, 1], 230.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
        assert_eq!(
            assembly
                .joints
                .iter()
                .map(|joint| joint.suppressed)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn a_joint_carries_a_connected_holder_below_an_identity_organizer() {
        // The inner holder has a stored local pose. Its two blocks are connected;
        // the other block under the organizer has no connection to that holder.
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "mid", inside(0), 10.0),
                placed(2, "block", inside(1), 2.0),
                placed(3, "block", inside(1), 7.0),
                placed(4, "block", inside(0), 40.0),
                placed(5, "block", root(), 20.0),
            ])),
        ));
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        let rigid = |a, b, frame_a| Joint {
            conflicting: false,
            as_built_group: false,
            a,
            b,
            frame_a,
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed: false,
        };
        assembly.joints = vec![
            rigid(vec![0, 0, 0], vec![0, 0, 1], at([5.0, 0.0, 0.0], 0.0)),
            rigid(vec![0, 0, 0], vec![1], at([-50.0, 0.0, 0.0], 0.0)),
        ];
        assembly.remember_placements();
        let notes = place_by_joints(&mut assembly, &BTreeSet::new());
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [
            (vec![0], 0.0),
            (vec![0, 0], 68.0),
            (vec![0, 0, 0], 70.0),
            (vec![0, 0, 1], 75.0),
            (vec![0, 1], 40.0),
            (vec![1], 20.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
        assert!(assembly.joints.iter().all(|j| !j.suppressed));
    }

    #[test]
    fn a_joint_the_source_suppresses_moves_and_holds_nothing() {
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 10.0),
                placed(2, "block", root(), 20.0),
                placed(3, "block", root(), 50.0),
            ])),
        ));
        let rigid = |a, b, x: f64, suppressed| Joint {
            conflicting: false,
            as_built_group: false,
            a,
            b,
            frame_a: at([x, 0.0, 0.0], 0.0),
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed,
        };
        let solve = |joints| {
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            assembly.joints = joints;
            assembly.remember_placements();
            let notes = place_by_joints(&mut assembly, &BTreeSet::new());
            assert!(notes.is_empty(), "{notes:?}");
            let x = [1, 2].map(|part| world_at(&assembly, &[part]).unwrap()[0][3]);
            let suppressed: Vec<bool> = assembly.joints.iter().map(|j| j.suppressed).collect();
            (x, suppressed)
        };
        // The active joint moves its part, so the same joint shows what suppressing it changes.
        let (moved, _) = solve(vec![rigid(vec![1], vec![2], 5.0, false)]);
        assert!((moved[1] - moved[0] - 5.0).abs() < 1e-9, "{moved:?}");
        let (stored, kept) = solve(vec![rigid(vec![1], vec![2], 5.0, true)]);
        assert_eq!((stored, kept), ([20.0, 50.0], vec![true]));
        // Beside an active joint it takes no part either, and stays suppressed.
        let both = solve(vec![
            rigid(vec![1], vec![2], 9.0, true),
            rigid(vec![1], vec![2], 5.0, false),
        ]);
        assert_eq!(both, (moved, vec![true, false]));
    }

    #[test]
    fn a_suppressed_joint_records_where_its_parts_are() {
        // Block 2 is on the hinge's axis, not at the angle the joint starts from.
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 10.0),
                placed(2, "block", root(), 20.0),
                placed(3, "block", root(), 50.0),
            ])),
        ));
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        assembly.joints = vec![Joint {
            conflicting: false,
            as_built_group: false,
            a: vec![1],
            b: vec![2],
            frame_a: at([30.0, 0.0, 0.0], 0.0),
            frame_b: IDENTITY,
            motion: Motion::Revolute {
                angle: 1.0,
                limits: None,
            },
            flip: true,
            suppressed: true,
        }];
        assembly.remember_placements();
        let notes = place_by_joints(&mut assembly, &BTreeSet::new());
        assert!(notes.is_empty(), "{notes:?}");
        let x = [1, 2].map(|part| world_at(&assembly, &[part]).unwrap()[0][3]);
        assert_eq!(x, [20.0, 50.0]);
        let joint = &assembly.joints[0];
        assert!(joint.suppressed && !joint.conflicting);
        assert!(
            matches!(joint.motion, Motion::Revolute { angle, .. } if angle.abs() < 1e-9),
            "{:?}",
            joint.motion
        );
    }

    #[test]
    fn a_suppressed_joint_has_no_say_in_where_a_holder_goes() {
        // The frame holds two blocks tied to each other. An active joint puts the first where
        // block 1 is, which carries the frame; a suppressed one would ask for another place.
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 10.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "block", root(), 20.0),
                placed(4, "block", root(), 50.0),
            ])),
        ));
        let rigid = |a, b, x: f64, suppressed| Joint {
            conflicting: false,
            as_built_group: false,
            a,
            b,
            frame_a: at([x, 0.0, 0.0], 0.0),
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed,
        };
        let active = [
            rigid(vec![0, 0], vec![0, 1], 20.0, false),
            rigid(vec![1], vec![0, 0], 5.0, false),
        ];
        let off = rigid(vec![2], vec![0, 1], 0.0, true);
        let [first, second] = active.clone();
        for joints in [active.to_vec(), vec![off, first, second]] {
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            assembly.joints = joints;
            assembly.remember_placements();
            let notes = place_by_joints(&mut assembly, &BTreeSet::new());
            assert!(notes.is_empty(), "{notes:?}");
            for (path, x) in [
                (vec![0], 15.0),
                (vec![0, 0], 25.0),
                (vec![0, 1], 45.0),
                (vec![1], 20.0),
                (vec![2], 50.0),
            ] {
                let world = world_at(&assembly, &path).unwrap();
                assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?} {world:?}");
            }
            assert!(assembly.joints.iter().all(|joint| !joint.conflicting));
        }
    }

    #[test]
    fn a_joint_carries_a_holder_through_its_only_origin_body_connector() {
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "mid", inside(0), 10.0),
                placed(2, "block", inside(1), 0.0),
                placed(3, "block", inside(1), 5.0),
                placed(4, "block", inside(0), 40.0),
                placed(5, "block", root(), 20.0),
            ])),
        ));
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        assembly.joints = vec![Joint {
            conflicting: false,
            as_built_group: false,
            a: vec![0, 0, 0],
            b: vec![1],
            frame_a: at([-50.0, 0.0, 0.0], 0.0),
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed: false,
        }];
        let notes = place_by_joints(&mut assembly, &BTreeSet::new());
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [
            (vec![0], 0.0),
            (vec![0, 0], 70.0),
            (vec![0, 0, 0], 70.0),
            (vec![0, 0, 1], 75.0),
            (vec![0, 1], 40.0),
            (vec![1], 20.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn an_unrelated_internal_joint_does_not_bind_an_identity_organizer() {
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 0.0),
                placed(2, "block", inside(0), 10.0),
                placed(3, "block", inside(0), 20.0),
                placed(4, "block", root(), 50.0),
            ])),
        );
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        let rigid = |a, b, frame_a| Joint {
            conflicting: false,
            as_built_group: false,
            a,
            b,
            frame_a,
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed: false,
        };
        assembly.joints = vec![
            rigid(vec![0, 0], vec![1], IDENTITY),
            rigid(vec![0, 1], vec![0, 2], at([10.0, 0.0, 0.0], 0.0)),
        ];
        let notes = place_by_joints(&mut assembly, &BTreeSet::new());
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [
            (vec![0], 0.0),
            (vec![0, 0], 50.0),
            (vec![0, 1], 10.0),
            (vec![0, 2], 20.0),
            (vec![1], 50.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn conflicting_outside_joints_do_not_promote_a_smaller_posed_holder() {
        let model = with_mid(nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "mid", inside(0), 0.0),
                placed(2, "block", inside(1), 5.0),
                placed(3, "block", inside(1), 15.0),
                placed(4, "block", inside(0), 40.0),
            ])),
        ));
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        let to_root = |part, x| Joint {
            conflicting: false,
            as_built_group: false,
            a: vec![],
            b: part,
            frame_a: at([x, 0.0, 0.0], 0.0),
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed: false,
        };
        assembly.joints = vec![to_root(vec![0, 0, 0], 100.0), to_root(vec![0, 0, 1], 200.0)];
        let notes = place_by_joints(
            &mut assembly,
            &BTreeSet::from([vec![0, 0, 0], vec![0, 0, 1]]),
        );
        assert_eq!(notes.len(), 2);
        assert!(assembly.joints.iter().all(|joint| joint.suppressed));
        for (path, x) in [
            (vec![0], 0.0),
            (vec![0, 0], 0.0),
            (vec![0, 0, 0], 5.0),
            (vec![0, 0, 1], 15.0),
            (vec![0, 1], 40.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_child_pose_keeps_the_layout_of_its_identity_holder() {
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "block", inside(0), 5.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "block", root(), 100.0),
            ])),
        );
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        assembly.joints = vec![Joint {
            conflicting: false,
            as_built_group: false,
            a: vec![0, 0],
            b: vec![1],
            frame_a: IDENTITY,
            frame_b: IDENTITY,
            motion: Motion::Rigid,
            flip: true,
            suppressed: false,
        }];
        let notes = place_by_joints(&mut assembly, &BTreeSet::from([vec![0, 1]]));
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [
            (vec![0], 95.0),
            (vec![0, 0], 100.0),
            (vec![0, 1], 125.0),
            (vec![1], 100.0),
        ] {
            assert!(
                near(
                    &world_at(&assembly, &path).unwrap(),
                    &at([x, 0.0, 0.0], 0.0)
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_joint_on_a_holder_of_a_world_posed_child_does_not_move_it() {
        // The holder sits at the origin and its child at x = 5 in the document frame, as an xref
        // occurrence whose current pose is a world pose. A joint from the holder to a block at
        // x = 100 does not close; the block must come to the holder, which stays where it is.
        let build = || {
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 0.0),
                    placed(1, "block", inside(0), 5.0),
                    placed(2, "block", root(), 100.0),
                ])),
            );
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            assembly.joints = vec![Joint {
                conflicting: false,
                as_built_group: false,
                a: vec![0],
                b: vec![1],
                frame_a: IDENTITY,
                frame_b: IDENTITY,
                motion: Motion::Rigid,
                flip: true,
                suppressed: false,
            }];
            assembly
        };
        let child = BTreeSet::from([vec![0, 0]]);
        let mut moved = build();
        place_by_joints_with(&mut moved, &child, &BTreeSet::new(), &BTreeSet::new());
        assert!(
            !near(&world_at(&moved, &[0]).unwrap(), &at([0.0, 0.0, 0.0], 0.0)),
            "the holder moves to the joint when the child's pose follows it"
        );
        let mut kept = build();
        place_by_joints_with(&mut kept, &child, &child, &BTreeSet::new());
        for (path, x) in [(vec![0], 0.0), (vec![0, 0], 5.0), (vec![1], 0.0)] {
            assert!(
                near(&world_at(&kept, &path).unwrap(), &at([x, 0.0, 0.0], 0.0)),
                "{path:?} {:?}",
                world_at(&kept, &path)
            );
        }
    }

    #[test]
    fn a_joint_places_an_empty_holder_of_a_world_posed_child_the_file_stores_no_pose_for() {
        // An empty holder (x = 0) carries a world-posed child at x = 5 and is joined to a
        // carrier at x = 100. With no stored pose the joint places the holder; with one it
        // stays there. The child stays at its world pose either way.
        for (record, holder_x) in [
            (json!({}), 100.0),
            (json!({"transform": at([0.0, 0.0, 0.0], 0.0)}), 0.0),
            (
                json!({"current_pose": {"carrier_record_index": 1, "transform": at([0.0, 0.0, 0.0], 0.0)}}),
                0.0,
            ),
        ] {
            let mut holder = placed(0, "frame", root(), 0.0);
            holder["native_ref"] = json!("f3d:Design/BulkStream.dat:design-component-occurrence#5");
            let (part, mut wire) = nested_wire(
                false,
                Some(json!([
                    holder,
                    placed(1, "block", inside(0), 5.0),
                    placed(2, "block", root(), 100.0),
                ])),
            );
            let mut stored = record.clone();
            stored["id"] = json!("f3d:Design/BulkStream.dat:design-component-occurrence#5");
            wire["native"]["f3d"]["design_component_occurrences"] = json!([stored]);
            let holder_id = wire["model"]["occurrences"][0]["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let unstored = unstored_poses(&wire);
            assert_eq!(unstored.contains(&holder_id), holder_x == 100.0, "{record}");
            let model = Model {
                ir: crate::test_products::read(&wire).into(),
                ..part
            };
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            assembly.joints = vec![Joint {
                conflicting: false,
                as_built_group: false,
                a: vec![1],
                b: vec![0],
                frame_a: IDENTITY,
                frame_b: IDENTITY,
                motion: Motion::Rigid,
                flip: true,
                suppressed: false,
            }];
            let child = BTreeSet::from([vec![0, 0]]);
            let unstored = if unstored.contains(&holder_id) {
                BTreeSet::from([vec![0]])
            } else {
                BTreeSet::new()
            };
            place_by_joints_with(&mut assembly, &child, &child, &unstored);
            for (path, x) in [(vec![0], holder_x), (vec![0, 0], 5.0), (vec![1], holder_x)] {
                assert!(
                    near(
                        &world_at(&assembly, &path).unwrap(),
                        &at([x, 0.0, 0.0], 0.0)
                    ),
                    "{record} {path:?} {:?}",
                    world_at(&assembly, &path)
                );
            }
        }
    }

    #[test]
    fn a_closing_joint_to_the_root_does_not_override_a_child_pose() {
        for open_first in [false, true] {
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 5.0),
                    placed(1, "block", inside(0), 15.0),
                ])),
            );
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            let to_root = |part, x| Joint {
                conflicting: false,
                as_built_group: false,
                a: vec![],
                b: part,
                frame_a: at([x, 0.0, 0.0], 0.0),
                frame_b: IDENTITY,
                motion: Motion::Rigid,
                flip: true,
                suppressed: false,
            };
            let open = to_root(vec![0, 0], 10.0);
            let closed = to_root(vec![0], 5.0);
            assembly.joints = if open_first {
                vec![open, closed]
            } else {
                vec![closed, open]
            };
            let notes = place_by_joints(&mut assembly, &BTreeSet::from([vec![0], vec![0, 0]]));
            assert_eq!(notes.len(), 1);
            assert!(assembly.joints[usize::from(!open_first)].suppressed);
            for (path, x) in [(vec![0], 5.0), (vec![0, 0], 20.0)] {
                assert!(
                    near(
                        &world_at(&assembly, &path).unwrap(),
                        &at([x, 0.0, 0.0], 0.0)
                    ),
                    "{path:?}"
                );
            }
        }
    }

    #[test]
    fn a_closing_group_places_an_isolated_child_pose_in_either_joint_order() {
        for open_first in [false, true] {
            let model = nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 100.0),
                    placed(1, "block", inside(0), 5.0),
                    placed(2, "block", inside(0), 20.0),
                    placed(3, "block", inside(0), 30.0),
                ])),
            );
            let mut assembly = local_components(&model).unwrap().unwrap().0;
            let rigid = |a, b, frame_a| Joint {
                conflicting: false,
                as_built_group: false,
                a,
                b,
                frame_a,
                frame_b: IDENTITY,
                motion: Motion::Rigid,
                flip: true,
                suppressed: false,
            };
            let open = rigid(vec![0, 0], vec![0, 1], IDENTITY);
            let closed = rigid(vec![0, 1], vec![0, 2], at([10.0, 0.0, 0.0], 0.0));
            assembly.joints = if open_first {
                vec![open, closed]
            } else {
                vec![closed, open]
            };
            let notes = place_by_joints(&mut assembly, &BTreeSet::from([vec![0], vec![0, 0]]));
            assert!(notes.is_empty(), "{notes:?}");
            for (path, x) in [
                (vec![0], 100.0),
                (vec![0, 0], 120.0),
                (vec![0, 1], 120.0),
                (vec![0, 2], 130.0),
            ] {
                assert!(
                    near(
                        &world_at(&assembly, &path).unwrap(),
                        &at([x, 0.0, 0.0], 0.0)
                    ),
                    "{path:?}"
                );
            }
            assert!(assembly.joints.iter().all(|joint| !joint.suppressed));
        }
    }

    #[test]
    fn an_outer_joint_places_an_unposed_holder_with_its_internal_joint() {
        for (posed, q, held_at) in [
            (false, 35.0, None),
            (false, 55.0, None),
            (true, 35.0, None),
            (false, 35.0, Some(0.0)),
            (false, 35.0, Some(20.0)),
        ] {
            for outer_first in [false, true] {
                let mut holder = placed(0, "frame", root(), 0.0);
                holder["native_ref"] = json!("f3d:xref:reference#0");
                let model = nested(
                    false,
                    Some(json!([
                        holder,
                        placed(1, "block", inside(0), 5.0),
                        placed(2, "block", inside(0), q),
                        placed(3, "block", root(), 0.0),
                    ])),
                );
                let internal = joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector_at(1, &[], at([30.0, 0.0, 0.0], 0.0)),
                    connector_at(2, &[], facing(IDENTITY)),
                );
                let outer = joint(
                    2,
                    json!({"kind": "fixed"}),
                    connector_at(3, &[], at([100.0, 0.0, 0.0], 0.0)),
                    connector_at(1, &[], facing(IDENTITY)),
                );
                // A is already placed before the outer joint reaches the holder.
                let anchor = joint(
                    3,
                    json!({"kind": "fixed"}),
                    connector(None),
                    connector_at(3, &[], facing(IDENTITY)),
                );
                let mut rows = if outer_first {
                    json!([anchor, outer, internal])
                } else {
                    json!([anchor, internal, outer])
                };
                if let Some(x) = held_at {
                    // Ground the holder, or place it with an earlier joint.
                    rows.as_array_mut().unwrap().insert(
                        1,
                        joint(
                            4,
                            json!({"kind": "fixed"}),
                            connector(None),
                            connector_at(0, &[], facing(at([-x, 0.0, 0.0], 0.0))),
                        ),
                    );
                }
                // The joints are stored in id order; the timeline order is their order here.
                let bound: Vec<(u64, String)> = rows
                    .as_array()
                    .unwrap()
                    .iter()
                    .zip(0..)
                    .map(|(row, ordinal)| (ordinal, row["id"].as_str().unwrap().to_owned()))
                    .collect();
                let bound: Vec<(u64, &str)> =
                    bound.iter().map(|(n, id)| (*n, id.as_str())).collect();
                let mut stored = rows.as_array().unwrap().clone();
                stored.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
                let timeline = with_joints(model.clone(), json!(stored));
                let mut wire =
                    crate::ir_wire::to_value(&with_joint_features(timeline, &bound).ir).unwrap();
                if posed {
                    wire["native"]["f3d"]["xref_references"] = json!([
                        {"id": "f3d:xref:reference#0", "current_pose": {"carrier_record_index": 7}}
                    ]);
                }
                let model = Model {
                    ir: crate::test_products::read(&wire).into(),
                    ..model
                };
                let (assembly, notes) = local_components(&model).unwrap().unwrap();
                let held = posed || held_at.is_some();
                let offset = held_at.unwrap_or(if posed { 0.0 } else { 130.0 - q });
                for (path, x) in [
                    (vec![0], offset),
                    (vec![0, 0], offset + q - 30.0),
                    (vec![0, 1], offset + q),
                ] {
                    assert!(
                        near(
                            &world_at(&assembly, &path).unwrap(),
                            &at([x, 0.0, 0.0], 0.0)
                        ),
                        "posed={posed}, outer_first={outer_first}, path={path:?}"
                    );
                }
                let start = 1 + usize::from(held_at.is_some());
                let outer_index = start + usize::from(!outer_first);
                assert_eq!(assembly.joints[outer_index].suppressed, held);
                assert!(!assembly.joints[start + usize::from(outer_first)].suppressed);
                assert_eq!(notes.len(), usize::from(held), "{notes:?}");
                for joint in assembly.joints.iter().filter(|joint| !joint.suppressed) {
                    let a = world_at(&assembly, &joint.a).unwrap();
                    let b = world_at(&assembly, &joint.b).unwrap();
                    assert!(near(
                        &compose(&compose(&a, &joint.frame_a), &joint.meeting()),
                        &compose(&b, &joint.frame_b)
                    ));
                }
                if held {
                    assert!(notes[0].contains("its parts are placed by other joints"));
                }
            }
        }
    }

    #[test]
    fn joints_that_place_the_parts_of_a_holder_apart_do_not_move_the_holder() {
        // An identity holder whose two blocks are each joined to the origin at a place of its
        // own: the holder is an organizer, so each joint places its block and the holder stays.
        let mut holder = placed(0, "frame", root(), 0.0);
        holder["native_ref"] = json!("f3d:xref:reference#0");
        let model = nested(
            false,
            Some(json!([
                holder,
                placed(1, "block", inside(0), 5.0),
                placed(2, "block", inside(0), 60.0),
            ])),
        );
        let to_origin = |id: u32, key: u32, x: f64| {
            let mut origin = connector(None);
            origin["frame"] = json!(at([x, 0.0, 0.0], 0.0));
            joint(
                id,
                json!({"kind": "fixed"}),
                origin,
                connector_at(key, &[], facing(IDENTITY)),
            )
        };
        let rows = json!([to_origin(1, 1, 100.0), to_origin(2, 2, 200.0)]);
        let (assembly, notes) = local_components(&with_joints(model, rows))
            .unwrap()
            .unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [(vec![0], 0.0), (vec![0, 0], 100.0), (vec![0, 1], 200.0)] {
            let world = world_at(&assembly, &path).unwrap();
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?}: {world:?}");
        }
        assert!(assembly.joints.iter().all(|joint| !joint.suppressed));
    }

    #[test]
    fn a_joint_to_a_part_of_a_holder_leaves_the_parts_nothing_binds_to_it() {
        // An identity holder of two blocks and no joint between them: the joint from the
        // origin to the first places that block alone, and the second stays where it is.
        let mut holder = placed(0, "frame", root(), 0.0);
        holder["native_ref"] = json!("f3d:xref:reference#0");
        let model = nested(
            false,
            Some(json!([
                holder,
                placed(1, "block", inside(0), 5.0),
                placed(2, "block", inside(0), 60.0),
            ])),
        );
        let mut origin = connector(None);
        origin["frame"] = json!(at([100.0, 0.0, 0.0], 0.0));
        let rows = json!([joint(
            1,
            json!({"kind": "fixed"}),
            origin,
            connector_at(1, &[], facing(IDENTITY)),
        )]);
        let (assembly, notes) = local_components(&with_joints(model, rows))
            .unwrap()
            .unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [(vec![0], 0.0), (vec![0, 0], 100.0), (vec![0, 1], 60.0)] {
            let world = world_at(&assembly, &path).unwrap();
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?}: {world:?}");
        }
    }

    #[test]
    fn a_holder_whose_joint_to_another_holds_as_placed_is_not_moved_by_others() {
        // Two identity holders of posed blocks, joined to each other by a joint that holds as
        // the file places them. A joint from the first to the second's block that cannot hold
        // is kept suppressed rather than moving the first holder to meet it.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                posed_child(
                    placed(1, "block", inside(0), 5.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#11"
                ),
                placed(2, "frame", root(), 0.0),
                posed_child(
                    placed(3, "block", inside(2), 70.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#12"
                ),
            ])),
        );
        let model = with_current_poses(
            model,
            &[
                "f3d:Design/BulkStream.dat:design-component-occurrence#11",
                "f3d:Design/BulkStream.dat:design-component-occurrence#12",
            ],
        );
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector_at(0, &[], IDENTITY),
                    connector_at(2, &[], facing(IDENTITY))
                ),
                joint(
                    2,
                    json!({"kind": "fixed"}),
                    connector_at(0, &[], at([100.0, 0.0, 0.0], 0.0)),
                    connector_at(3, &[], facing(IDENTITY))
                ),
            ]),
        );
        let (assembly, _) = local_components(&model).unwrap().unwrap();
        for (path, x) in [(vec![0], 0.0), (vec![0, 0], 5.0), (vec![1, 0], 70.0)] {
            let world = world_at(&assembly, &path).unwrap();
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?}: {world:?}");
        }
        let suppressed: Vec<bool> = assembly.joints.iter().map(|j| j.suppressed).collect();
        assert_eq!(suppressed, [false, true]);
    }

    /// `model` with the `design_component_occurrences` records `ids` carrying current poses,
    /// so the occurrences that name them as their `native_ref` are posed.
    fn with_current_poses(model: Model, ids: &[&str]) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let placed = placed_document(&model);
        let occurrences: Vec<_> = placed["model"]["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .collect();
        let worlds = world_placements(&occurrences).unwrap();
        let records = ids.iter().filter_map(|native| {
            let occurrence = occurrences.iter().find(|row| row["native_ref"] == *native)?;
            let mut pose = worlds[occurrence["id"].as_str().unwrap()];
            for row in &mut pose { row[3] /= 10.0; }
            Some(json!({"id": native, "current_pose": {"carrier_record_index": 3, "transform": pose}}))
        }).collect::<Vec<_>>();
        wire["native"]["f3d"]["design_component_occurrences"] = json!(records);
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        }
    }

    /// Ensures a component `mid` exists. Tree fixtures install it before assigning children.
    fn with_mid(model: Model) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        if wire["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "f3d:model:component#mid")
        {
            return model;
        }
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "f3d:model:component#mid", "kind": "part", "label": "Mid", "bodies": [], "bom_properties": {}}));
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        }
    }

    fn posed_child(mut row: Value, native: &str) -> Value {
        row["native_ref"] = json!(native);
        row
    }

    #[test]
    fn as_built_rigid_group_reframes_holder_without_moving_descendants() {
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 2.0),
                placed(1, "mid", inside(0), 5.0),
                placed(2, "block", inside(1), 3.0),
            ])),
        );
        let mut assembly = local_components(&model).unwrap().unwrap().0;
        let child = world_at(&assembly, &[0, 0]).unwrap();
        let descendant = world_at(&assembly, &[0, 0, 0]).unwrap();
        let frame = at([17.0, 11.0, 4.0], 0.7);
        assembly.joints = vec![Joint {
            conflicting: false,
            as_built_group: true,
            a: vec![],
            b: vec![0],
            frame_a: frame,
            frame_b: IDENTITY,
            suppressed: false,
            motion: Motion::Rigid,
            flip: true,
        }];
        let notes = place_by_joints(&mut assembly, &BTreeSet::new());
        assert!(notes.is_empty(), "{notes:?}");
        assert!(near(&world_at(&assembly, &[0]).unwrap(), &frame));
        assert!(near(&world_at(&assembly, &[0, 0]).unwrap(), &child));
        assert!(near(&world_at(&assembly, &[0, 0, 0]).unwrap(), &descendant));
    }

    #[test]
    fn a_holder_a_joint_moves_carries_the_parts_the_file_poses_inside_it() {
        // The holder sits at its own origin with two posed parts inside it at x = 5 and 30. A
        // joint puts the first part at x = 100, so the holder goes to x = 95 and, in the world,
        // the second part to x = 125: the parts' stored poses are relative to the holder.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                posed_child(
                    placed(1, "block", inside(0), 5.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#11"
                ),
                posed_child(
                    placed(2, "block", inside(0), 30.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#12"
                ),
                placed(3, "block", root(), 0.0),
            ])),
        );
        let model = with_current_poses(
            model,
            &[
                "f3d:Design/BulkStream.dat:design-component-occurrence#11",
                "f3d:Design/BulkStream.dat:design-component-occurrence#12",
            ],
        );
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector(None),
                    connector_at(3, &[], facing(IDENTITY))
                ),
                joint(
                    2,
                    json!({"kind": "fixed"}),
                    connector_at(3, &[], at([100.0, 0.0, 0.0], 0.0)),
                    connector_at(1, &[], facing(IDENTITY))
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [(vec![0], 95.0), (vec![0, 0], 100.0), (vec![0, 1], 125.0)] {
            let world = world_at(&assembly, &path).unwrap();
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?}: {world:?}");
        }
    }

    #[test]
    fn parts_the_file_poses_move_with_a_holder_through_two_levels_of_nesting() {
        // A holder holds a middle component (at x = 10) which holds two posed parts (at 5 and
        // 30). A joint puts the first part at x = 100: holder 85, middle 95, second part 125.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "mid", inside(0), 10.0),
                posed_child(
                    placed(2, "block", inside(1), 5.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#11"
                ),
                posed_child(
                    placed(3, "block", inside(1), 30.0),
                    "f3d:Design/BulkStream.dat:design-component-occurrence#12"
                ),
                placed(4, "block", root(), 0.0),
            ])),
        );
        let model = with_current_poses(
            with_mid(model),
            &[
                "f3d:Design/BulkStream.dat:design-component-occurrence#11",
                "f3d:Design/BulkStream.dat:design-component-occurrence#12",
            ],
        );
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector(None),
                    connector_at(4, &[], facing(IDENTITY))
                ),
                joint(
                    2,
                    json!({"kind": "fixed"}),
                    connector_at(4, &[], at([100.0, 0.0, 0.0], 0.0)),
                    connector_at(2, &[], facing(IDENTITY))
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for (path, x) in [
            (vec![0], 85.0),
            (vec![0, 0], 95.0),
            (vec![0, 0, 0], 100.0),
            (vec![0, 0, 1], 125.0),
        ] {
            let world = world_at(&assembly, &path).unwrap();
            assert!(near(&world, &at([x, 0.0, 0.0], 0.0)), "{path:?}: {world:?}");
        }
    }

    #[test]
    fn joints_that_reach_nothing_placed_are_placed_from_their_outermost_occurrence() {
        // The frame (stored at x = 100) holds block 2 rigidly, and block 2 holds block 1 at
        // its own origin; nothing joins them to the design. The block-to-block joint comes
        // first, yet the frame stays where it is stored and both blocks move to it.
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            nested(false, None),
            json!([
                joint(
                    1,
                    fixed.clone(),
                    connector_at(1, &[], IDENTITY),
                    connector_at(2, &[], IDENTITY)
                ),
                joint(
                    2,
                    fixed,
                    connector_at(0, &[], at([5.0, 0.0, 0.0], 0.0)),
                    connector_at(2, &[], IDENTITY)
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let frame = world_at(&assembly, &[0]).unwrap();
        assert!(near(&frame, &at([100.0, 0.0, 0.0], 0.0)), "{frame:?}");
        // Block 2 faces the frame, and block 1 faces block 2.
        let block_2 = world_at(&assembly, &[0, 1]).unwrap();
        assert!(
            near(&block_2, &facing(at([105.0, 0.0, 0.0], 0.0))),
            "{block_2:?}"
        );
        let block_1 = world_at(&assembly, &[0, 0]).unwrap();
        assert!(near(&block_1, &at([105.0, 0.0, 0.0], 0.0)), "{block_1:?}");
    }

    #[test]
    fn a_part_placed_inside_an_occurrence_stays_when_a_later_joint_moves_the_occurrence() {
        // The design holds block 2 (inside the frame) at x = 50, then the frame at x = 20:
        // moving the frame leaves block 2 where its own joint put it.
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            nested(false, None),
            json!([
                joint(
                    1,
                    fixed.clone(),
                    connector(None),
                    connector_at(2, &[], facing(at([-50.0, 0.0, 0.0], 0.0)))
                ),
                joint(
                    2,
                    fixed,
                    connector(None),
                    connector_at(0, &[], facing(at([-20.0, 0.0, 0.0], 0.0)))
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let frame = world_at(&assembly, &[0]).unwrap();
        assert!(near(&frame, &at([20.0, 0.0, 0.0], 0.0)), "{frame:?}");
        let block = world_at(&assembly, &[0, 1]).unwrap();
        assert!(near(&block, &at([50.0, 0.0, 0.0], 0.0)), "{block:?}");
    }

    #[test]
    fn stored_placements_survive_joint_solving_in_nested_components() {
        let model = with_joints(
            nested(false, None),
            json!([joint(
                1,
                json!({"kind": "revolute"}),
                connector_at(2, &[], IDENTITY),
                connector_at(1, &[], facing(at([10.0, 0.0, 0.0], 0.0)))
            )]),
        );
        let mut assembly = local_assembly(&model).unwrap().unwrap();
        assert!(near(
            &world_at(&assembly, &[0, 1]).unwrap(),
            &at([110.0, 0.0, 0.0], 0.0)
        ));
        assembly.restore_stored_placements();
        assert!(near(
            &world_at(&assembly, &[0, 1]).unwrap(),
            &at([130.0, 0.0, 0.0], 0.0)
        ));
    }

    #[test]
    fn a_contained_pose_keeps_its_child_while_an_unposed_sibling_can_move() {
        let mut frame = placed(0, "frame", root(), 100.0);
        frame["native_ref"] = json!("f3d:xref:reference#1");
        let mut child = placed(1, "block", inside(0), 0.0);
        child["native_ref"] = json!("f3d:xref/member/Design:occurrence#1");
        let mut sibling = placed(2, "block", inside(0), 30.0);
        sibling["native_ref"] = json!("f3d:xref/member/Design:occurrence#2");
        let model = nested(false, Some(json!([frame, child, sibling])));
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector(Some((0, &[]))),
                    connector_at(1, &[], facing(at([-20.0, 0.0, 0.0], 0.0)))
                ),
                joint(
                    2,
                    json!({"kind": "fixed"}),
                    connector(Some((0, &[]))),
                    connector_at(2, &[], facing(at([-40.0, 0.0, 0.0], 0.0)))
                ),
            ]),
        );
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["native"]["f3d"]["xref_references"] = json!([
            {"id": "f3d:xref:reference#1", "contained_poses": [
                {"contained_record_index": 11}
            ]}
        ]);
        wire["native"]["f3d"]["design_component_occurrences"] = json!([
            {"id": "f3d:xref/member/Design:occurrence#1", "record_index": 11},
            {"id": "f3d:xref/member/Design:occurrence#2", "record_index": 12},
        ]);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(near(
            &world_at(&assembly, &[0, 0]).unwrap(),
            &at([100.0, 0.0, 0.0], 0.0)
        ));
        assert!(assembly.joints[0].suppressed);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(near(
            &world_at(&assembly, &[0, 1]).unwrap(),
            &at([140.0, 0.0, 0.0], 0.0)
        ));
        assert!(!assembly.joints[1].suppressed);

        // A reference's own current pose holds the reference, and its contained poses still
        // hold the children they name, while an unposed sibling still needs its joint.
        wire["native"]["f3d"]["xref_references"][0]["current_pose"] =
            json!({"carrier_record_index": 21, "transform": at([10.0, 0.0, 0.0], 0.0)});
        let own_pose = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let (assembly, notes) = local_components(&own_pose).unwrap().unwrap();
        assert!(assembly.joints[0].suppressed);
        assert!(!assembly.joints[1].suppressed);
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn contained_pose_targets_stay_in_their_member_and_owner_scope() {
        let mut wire = json!({
            "model": {"occurrences": [
                {"id": "owner", "native_ref": "f3d:Design:owner"},
                {"id": "insert", "native_ref": "reference", "parent": {"occurrence": "owner"}},
                {"id": "child", "native_ref": "member:child", "parent": {"occurrence": "insert"}},
                {"id": "other", "native_ref": "reference"},
                {"id": "other-child", "native_ref": "member:child", "parent": {"occurrence": "other"}},
                {"id": "nested", "native_ref": "nested-reference", "parent": {"occurrence": "insert"}},
                {"id": "nested-child", "native_ref": "nested:child", "parent": {"occurrence": "nested"}}
            ]},
            "native": {"f3d": {
                "xref_references": [
                    {"id": "reference", "contained_poses": [
                        {"contained_record_index": 11, "owner_record_indices": [5]}
                    ]},
                    {"id": "nested-reference"}
                ],
                "design_component_occurrences": [
                    {"id": "f3d:Design:owner", "record_index": 5},
                    {"id": "member:child", "record_index": 11},
                    {"id": "nested:child", "record_index": 11}
                ]
            }}
        });
        assert_eq!(
            source_posed(&wire),
            BTreeSet::from(["insert".to_owned(), "other".to_owned(), "child".to_owned()])
        );
        // Two candidates with the same record in one instance are ambiguous.
        wire["model"]["occurrences"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "duplicate", "native_ref": "member:child", "parent": {"occurrence": "insert"}
            }));
        assert_eq!(
            source_posed(&wire),
            BTreeSet::from(["insert".to_owned(), "other".to_owned()])
        );
    }

    #[test]
    fn a_member_inside_an_xref_instance_is_written_at_instance_times_inner_local() {
        // The instance is turned and moved; the member inside it has a local of its own (as
        // an inner occurrence of the referenced design does). Its world pose is the instance
        // placement followed by that local, in every nesting depth, never the bare instance.
        let mut instance = placed(0, "frame", root(), 0.0);
        instance["native_ref"] = json!("f3d:xref:reference#1-occurrence-0");
        instance["transform"] = json!(at([100.0, 20.0, 5.0], 0.5));
        let mut inner = placed(1, "frame", inside(0), 0.0);
        inner["transform"] = json!(at([-1.063, -1.921, -0.07], 0.0));
        let mut deeper = placed(2, "block", inside(1), 0.0);
        deeper["transform"] = json!(at([3.0, 4.0, 0.0], 0.25));
        let model = nested(false, Some(json!([instance, inner, deeper])));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["native"]["f3d"]["xref_references"] =
            json!([{"id": "f3d:xref:reference#1-occurrence-0"}]);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let (assembly, _) = local_components(&model).unwrap().unwrap();
        let one = compose(
            &at([100.0, 20.0, 5.0], 0.5),
            &at([-1.063, -1.921, -0.07], 0.0),
        );
        let two = compose(&one, &at([3.0, 4.0, 0.0], 0.25));
        assert!(near(
            &world_at(&assembly, &[0]).unwrap(),
            &at([100.0, 20.0, 5.0], 0.5)
        ));
        let written = world_at(&assembly, &[0, 0]).unwrap();
        assert!(near(&written, &one), "{written:?} != {one:?}");
        assert!(!near(&written, &at([100.0, 20.0, 5.0], 0.5)));
        let written = world_at(&assembly, &[0, 0, 0]).unwrap();
        assert!(near(&written, &two), "{written:?} != {two:?}");
    }

    #[test]
    fn a_joint_native_path_uses_the_deepest_projected_container() {
        let located = |own: Vec<usize>| Located {
            path: own.clone(),
            own,
            shared: None,
        };
        let paths: BTreeMap<&str, Located> = BTreeMap::from([
            ("f3d:model:occurrence#holder", located(vec![0])),
            ("f3d:model:occurrence#part", located(vec![0, 1])),
        ]);
        let worlds = BTreeMap::new();
        let inserted = BTreeMap::new();
        let operand = |path: Value| {
            json!({"container": {"kind": "occurrence", "occurrence": "f3d:model:occurrence#holder",
                "occurrence_path": path}, "object": "x", "subelements": []})
        };
        // A key a placed occurrence carries moves the joint to that occurrence.
        let placed = side_path(&operand(json!(["part"])), &paths, &worlds, &inserted).unwrap();
        assert_eq!(placed.0.own, vec![0, 1]);
        // Native-only nested keys retain the explicitly named container, as on main.
        let holder = side_path(&operand(json!(["gone"])), &paths, &worlds, &inserted).unwrap();
        assert_eq!(holder.0.own, vec![0]);
    }

    #[test]
    fn a_member_documents_joint_is_applied_once_per_insertion_of_the_document() {
        let occurrence = |id: &str, definition: &str| json!({"id": id, "prototype": {"kind": "local", "definition": definition}});
        let rows = [
            occurrence(
                "f3d:model:occurrence#xref-1-0",
                "f3d:xref:product-definition#member",
            ),
            occurrence(
                "f3d:model:occurrence#xref-1-1",
                "f3d:xref:product-definition#member",
            ),
            occurrence(
                "f3d:model:occurrence#xref-2-0",
                "f3d:xref:product-definition#other",
            ),
        ];
        let rows: Vec<&Value> = rows.iter().collect();
        let joint = |id: &str, occurrence: &str| {
            json!({"id": id, "operands": {"kind": "pair", "value": {"connectors": [
                {"operand": {"container": {"kind": "root"}}},
                {"operand": {"container": {"kind": "occurrence", "occurrence": occurrence,
                    "occurrence_path": ["part"]}}}]}}})
        };
        let joints = [
            joint("f3d:key.f3d@model:joint#1", "f3d:model:occurrence#xref-1-0"),
            // A joint of the document's root design, and one of a document inserted once.
            joint("f3d:model:joint#2", "f3d:model:occurrence#xref-1-0"),
            joint("f3d:key.f3d@model:joint#3", "f3d:model:occurrence#xref-2-0"),
        ];
        let applied = per_instance_member_joints(&joints, &rows);
        let named: Vec<(&str, &str)> = applied
            .iter()
            .map(|row| {
                (
                    row["id"].as_str().unwrap(),
                    row.pointer("/operands/value/connectors/1/operand/container/occurrence")
                        .and_then(Value::as_str)
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(
            named,
            [
                ("f3d:key.f3d@model:joint#1", "f3d:model:occurrence#xref-1-0"),
                ("f3d:model:joint#2", "f3d:model:occurrence#xref-1-0"),
                ("f3d:key.f3d@model:joint#3", "f3d:model:occurrence#xref-2-0"),
                ("f3d:key.f3d@model:joint#1", "f3d:model:occurrence#xref-1-1"),
            ]
        );
        // The path inside the document is kept: only the insertion changes.
        assert_eq!(
            applied[3].pointer("/operands/value/connectors/1/operand/container/occurrence_path"),
            Some(&json!(["part"]))
        );
    }

    #[test]
    fn a_joint_moves_its_first_part_to_where_its_frames_meet() {
        // A hinge at block 2's own origin and 10 mm past block 1's, facing it: whatever block
        // 2's stored placement, the joint puts it at x = 110, and block 1 stays.
        let hinge = || {
            (
                connector_at(2, &[], at([0.0, 0.0, 0.0], 0.0)),
                connector_at(1, &[], facing(at([10.0, 0.0, 0.0], 0.0))),
            )
        };
        let (a, b) = hinge();
        let (world, joint, notes) = joined(json!({"kind": "revolute"}), a, b);
        assert!(notes.is_empty(), "{notes:?}");
        assert!(near(&world, &at([110.0, 0.0, 0.0], 0.0)), "{world:?}");
        assert_eq!(joint.frame_a, at([0.0, 0.0, 0.0], 0.0));
        // Turned half a radian, the second frame turns half a radian from the first, so block
        // 2 turns back by as much about the hinge.
        let (a, b) = hinge();
        let (world, _, _) = joined(json!({"kind": "revolute", "angle": 0.5}), a, b);
        assert!(near(&world, &at([110.0, 0.0, 0.0], -0.5)), "{world:?}");
        // A slider 7 mm along the second connector's z, which points down.
        let (a, b) = hinge();
        let (world, _, _) = joined(json!({"kind": "slider", "distance": 7.0}), a, b);
        assert!(near(&world, &at([110.0, 0.0, -7.0], 0.0)), "{world:?}");
        // C0 = C1 * T(5, 0, 0) * Rz(pi/2) * F: the second frame's x points
        // along world x, so the first part sits at x = 115, turned -pi/2.
        let (a, b) = hinge();
        let (world, _, _) = joined(
            json!({"kind": "fixed", "angle": std::f64::consts::FRAC_PI_2,
                   "translation_offset": [5.0, 0.0, 0.0]}),
            a,
            b,
        );
        assert!(
            near(&world, &at([115.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2)),
            "{world:?}"
        );
    }

    #[test]
    fn joint_offsets_close_on_the_second_connector_for_each_frame_sense() {
        let first = at([1.0, 2.0, 3.0], 0.2);
        let second = at([10.0, 20.0, 30.0], -0.3);
        for (kind, source_offset) in [
            (
                json!({"kind": "fixed", "angle": 0.7, "translation_offset": [4.0, 6.0, 8.0]}),
                at([4.0, 6.0, 8.0], 0.7),
            ),
            (json!({"kind": "revolute", "angle": 0.7}), turn(0.7)),
            (
                json!({"kind": "slider", "distance": 7.0, "translation_offset": [4.0, 6.0, 8.0]}),
                at([4.0, 6.0, 15.0], 0.0),
            ),
        ] {
            for (sense, facing) in [("opposed", FACING), ("aligned", IDENTITY)] {
                for anchor_a in [false, true] {
                    for already_closed in [false, true] {
                        let (mut a, mut b) = (at([30.0, 40.0, 50.0], 0.4), IDENTITY);
                        // Derive the missing pose directly from C0 = C1 * offset * facing.
                        let b_to_a = compose(&compose(&second, &source_offset), &facing);
                        let (expected_a, expected_b) = if anchor_a {
                            (a, compose(&compose(&a, &first), &inverse(&b_to_a)))
                        } else {
                            (compose(&compose(&b, &b_to_a), &inverse(&first)), b)
                        };
                        if already_closed {
                            (a, b) = (expected_a, expected_b);
                        }
                        let mut a_row = placed(2, "block", inside(0), 0.0);
                        a_row["transform"] = json!(a);
                        let mut b_row = placed(1, "block", inside(0), 0.0);
                        b_row["transform"] = json!(b);
                        if anchor_a || already_closed {
                            a_row = posed_child(
                                a_row,
                                "f3d:Design/BulkStream.dat:design-component-occurrence#11",
                            );
                        }
                        if !anchor_a || already_closed {
                            b_row = posed_child(
                                b_row,
                                "f3d:Design/BulkStream.dat:design-component-occurrence#12",
                            );
                        }
                        let mut row = joint(
                            1,
                            kind.clone(),
                            connector_at(2, &[], first),
                            connector_at(1, &[], second),
                        );
                        row["operands"]["value"]["frame_sense"] = json!(sense);
                        let model = with_current_poses(
                            with_joints(
                                nested(
                                    false,
                                    Some(json!([placed(0, "frame", root(), 100.0), b_row, a_row])),
                                ),
                                json!([row]),
                            ),
                            &[
                                "f3d:Design/BulkStream.dat:design-component-occurrence#11",
                                "f3d:Design/BulkStream.dat:design-component-occurrence#12",
                            ],
                        );
                        let (assembly, notes) = local_components(&model).unwrap().unwrap();
                        assert!(notes.is_empty(), "{kind}, {sense}, anchor_a={anchor_a}, closed={already_closed}: {notes:?}");
                        let holder = at([100.0, 0.0, 0.0], 0.0);
                        let wa = world_at(&assembly, &[0, 1]).unwrap();
                        let wb = world_at(&assembly, &[0, 0]).unwrap();
                        assert!(
                            near(&wa, &compose(&holder, &expected_a)),
                            "{kind}, {sense}: {wa:?}"
                        );
                        assert!(
                            near(&wb, &compose(&holder, &expected_b)),
                            "{kind}, {sense}: {wb:?}"
                        );
                        let joint = &assembly.joints[0];
                        assert!(!joint.suppressed);
                        assert_eq!(joint.flip, sense == "aligned");
                        assert!(near(&joint.frame_a, &first));
                        // The exact same normalized frames used for placement go to the writer.
                        assert!(near(
                            &compose(&compose(&wa, &joint.frame_a), &joint.meeting()),
                            &compose(&wb, &joint.frame_b),
                        ));
                        assert!(near(
                            &compose(&wa, &first),
                            &compose(&compose(&compose(&wb, &second), &source_offset), &facing),
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn an_offset_joint_is_rechecked_after_outer_joints_place_its_parts() {
        // The internal joint closes at the stored poses: A is 5 mm along B's x.
        // Outer joints then hold A at x = 10 and its holder at x = 20. B travels
        // with the holder, while A stays held. The internal joint must be suppressed.
        let aligned = |mut row: Value| {
            row["operands"]["value"]["frame_sense"] = json!("aligned");
            row
        };
        let root_at = |x| {
            let mut connector = connector(None);
            connector["frame"] = json!(at([x, 0.0, 0.0], 0.0));
            connector
        };
        let model = with_joints(
            nested(
                false,
                Some(json!([
                    placed(0, "frame", root(), 3.0),
                    placed(1, "block", inside(0), 5.0),
                    placed(2, "block", inside(0), 0.0),
                ])),
            ),
            json!([
                aligned(joint(
                    1,
                    json!({"kind": "fixed", "translation_offset": [5.0, 0.0, 0.0]}),
                    connector_at(1, &[], IDENTITY),
                    connector_at(2, &[], IDENTITY)
                )),
                aligned(joint(
                    2,
                    json!({"kind": "fixed"}),
                    root_at(10.0),
                    connector_at(1, &[], IDENTITY)
                )),
                aligned(joint(
                    3,
                    json!({"kind": "fixed"}),
                    root_at(20.0),
                    connector_at(0, &[], IDENTITY)
                )),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert_eq!(
            world_at(&assembly, &[0, 0]),
            Some(at([10.0, 0.0, 0.0], 0.0))
        );
        assert_eq!(
            world_at(&assembly, &[0, 1]),
            Some(at([20.0, 0.0, 0.0], 0.0))
        );
        assert_eq!(
            assembly
                .joints
                .iter()
                .map(|joint| joint.suppressed)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with("joint 1: its parts are placed by other joints"));
    }

    #[test]
    fn a_carriage_offset_keeps_its_three_mm_stored_pose() {
        // Synthetic carriage and rail: C0 at (0, 5, 0), z down Y; C1 at
        // (-40, 8, 0), z up Y. C1 * T(40, 0, 0) * F meets C0 at y = 8
        // when the carriage is at y = 3. The same rule places an unposed carriage.
        let carriage = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 5.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        let rail = [
            [1.0, 0.0, 0.0, -40.0],
            [0.0, 0.0, 1.0, 8.0],
            [0.0, -1.0, 0.0, 0.0],
        ];
        for stored_y in [0.0, 3.0] {
            let mut moving = placed(2, "block", inside(0), 0.0);
            moving["transform"] = json!(at([0.0, stored_y, 0.0], 0.0));
            let model = with_joints(
                nested(
                    false,
                    Some(json!([
                        placed(0, "frame", root(), 0.0),
                        placed(1, "block", inside(0), 0.0),
                        moving
                    ])),
                ),
                json!([joint(
                    1,
                    json!({"kind": "fixed", "angle": 0.0, "translation_offset": [40.0, 0.0, 0.0]}),
                    connector_at(2, &[], carriage),
                    connector_at(1, &[], rail),
                )]),
            );
            let (assembly, notes) = local_components(&model).unwrap().unwrap();
            assert!(notes.is_empty(), "{notes:?}");
            let world = world_at(&assembly, &[0, 1]).unwrap();
            assert!(near(&world, &at([0.0, 3.0, 0.0], 0.0)), "{world:?}");
            assert_eq!(world_at(&assembly, &[0, 0]), Some(IDENTITY));
            let joint = &assembly.joints[0];
            assert!(!joint.flip);
            assert!(!joint.suppressed);
            assert!(near(&joint.frame_a, &carriage));
            assert!(near(
                &compose(&compose(&world, &joint.frame_a), &joint.meeting()),
                &joint.frame_b,
            ));
        }
    }

    #[test]
    fn a_part_joined_by_its_face_stands_on_the_face_it_is_joined_to() {
        // As Fusion stores a pin jointed onto a block: the pin's frame on its bottom face, z
        // out of the face (down), and the block's on its top face 10 mm up, z up. The pin
        // stands on the block, upright, whatever its stored placement.
        let (world, _, notes) = joined(
            json!({"kind": "fixed"}),
            connector_at(2, &[], facing(IDENTITY)),
            connector_at(1, &[], at([0.0, 0.0, 10.0], 0.0)),
        );
        assert!(notes.is_empty(), "{notes:?}");
        assert!(near(&world, &at([100.0, 0.0, 10.0], 0.0)), "{world:?}");
    }

    #[test]
    fn a_frame_named_through_its_container_is_moved_into_the_part_it_is_on() {
        // Block 2's frame, given in the Frame occurrence's space (which places block 2 at
        // x = 30 in it): 30 mm in, it is block 2's own origin.
        let (world, joint, _) = joined(
            json!({"kind": "revolute"}),
            connector_at(0, &["2"], at([30.0, 0.0, 0.0], 0.0)),
            connector_at(1, &[], facing(at([10.0, 0.0, 0.0], 0.0))),
        );
        assert!(near(&joint.frame_a, &IDENTITY), "{:?}", joint.frame_a);
        assert!(near(&world, &at([110.0, 0.0, 0.0], 0.0)), "{world:?}");
    }

    #[test]
    fn revolute_limits_are_kept_and_a_one_sided_one_is_left_out() {
        let (_, joint, notes) = joined(
            json!({"kind": "revolute", "angular_limits": {"kind": "range", "minimum": -1.0, "maximum": 1.0}}),
            connector_at(1, &[], IDENTITY),
            connector_at(2, &[], IDENTITY),
        );
        assert!(notes.is_empty());
        assert_eq!(
            joint.motion,
            Motion::Revolute {
                angle: 0.0,
                limits: Some((-1.0, 1.0))
            }
        );
        let (_, joint, notes) = joined(
            json!({"kind": "revolute", "angular_limits": {"kind": "minimum", "minimum": -1.0}}),
            connector_at(1, &[], IDENTITY),
            connector_at(2, &[], IDENTITY),
        );
        assert!(matches!(
            joint.motion,
            Motion::Revolute { limits: None, .. }
        ));
        assert_eq!(notes, ["joint 1: its limit on one side only is left out"]);
    }

    #[test]
    fn joints_that_place_a_part_two_ways_are_reported_and_suppressed() {
        let rigid = json!({"kind": "fixed"});
        let model = with_joints(
            nested(false, None),
            json!([
                joint(
                    1,
                    rigid.clone(),
                    connector_at(1, &[], IDENTITY),
                    connector_at(2, &[], IDENTITY)
                ),
                joint(
                    2,
                    rigid,
                    connector_at(1, &[], IDENTITY),
                    connector_at(2, &[], at([1.0, 0.0, 0.0], 0.0))
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with("joint 2: its parts are placed by other joints"));
        let suppressed: Vec<bool> = assembly.joints.iter().map(|j| j.suppressed).collect();
        assert_eq!(suppressed, [false, true]);
    }

    #[test]
    fn every_motion_drive_is_reported_even_when_the_joint_cannot_resolve() {
        // Synthetic projection rows exercise loss reporting without assuming a native
        // codec's drive-law representation. Missing connectors deliberately refuse joints.
        let row = json!({"drives": [{"id": "synthetic:drive#1"}, {},
            {"name": "Travel"}]});
        let (kept, notes) = joints(
            &[&row],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert!(kept.is_empty());
        assert_eq!(notes.len(), 4);
        assert!(notes[0].text.contains("drive 1 \"synthetic:drive#1\""));
        assert!(notes[1].text.contains("drive 2 is left out"));
        assert!(notes[2].text.contains("drive 3 \"Travel\""));
        assert!(notes.iter().all(|note| note.text.starts_with("joint 1:")));
        assert!(unsupported_drives(&json!({"drives": []})).is_empty());
        assert!(unsupported_drives(&json!({})).is_empty());
    }

    fn joint(key: u32, kind: Value, a: Value, b: Value) -> Value {
        json!({"id": format!("f3d:model:joint#{key}"), "operands": {"kind": "pair", "value": {"kind": kind, "connectors": [a, b]}}, "suppressed": false, "drives": []})
    }

    /// Block 2 stored 10 mm above block 1, turned 0.3 rad about z, both inside the frame at
    /// x = 100, and joined by one joint `kind`: a frame on block 2's origin facing down, and
    /// one on block 1's facing up. Block 2's placement in the world, the joint and the notes.
    fn on_its_axis(kind: Value) -> (Placement3x4, Joint, Vec<String>) {
        let mut turned = placed(2, "block", inside(0), 0.0);
        turned["transform"] = json!(at([0.0, 0.0, 10.0], 0.3));
        let rows = json!([
            placed(0, "frame", root(), 100.0),
            placed(1, "block", inside(0), 0.0),
            turned
        ]);
        let model = with_joints(
            nested(false, Some(rows)),
            json!([joint(
                1,
                kind,
                connector_at(2, &[], facing(IDENTITY)),
                connector_at(1, &[], IDENTITY)
            )]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        let world = world_at(&assembly, &[0, 1]).unwrap();
        let joint = assembly.joints[0].clone();
        // Wherever it leaves them, the joint holds its parts where they are.
        let a = compose(&world, &joint.frame_a);
        let b = compose(&world_at(&assembly, &[0, 0]).unwrap(), &joint.frame_b);
        assert!(near(&compose(&a, &joint.meeting()), &b), "{joint:?}");
        (world, joint, notes)
    }

    #[test]
    fn a_revolute_whose_parts_turn_on_its_axis_holds_them_as_built() {
        // The parts are placed 0.3 rad apart about the axis; the source's angle of 0.5 rad
        // aligns the frames, so the joint has turned -0.2 rad from there. They stay as placed.
        let (world, joint, notes) = on_its_axis(json!({"kind": "revolute", "angle": 0.5,
            "angular_limits": {"kind": "range", "minimum": -1.0, "maximum": 1.0}}));
        assert!(near(&world, &at([100.0, 0.0, 10.0], 0.3)), "{world:?}");
        let Motion::Revolute { angle, limits } = joint.motion else {
            panic!("{:?}", joint.motion);
        };
        assert!((angle + 0.2).abs() < 1e-9, "{angle}");
        assert_eq!(limits, Some((-1.0, 1.0)));
        assert!(notes.is_empty(), "{notes:?}");
        // The limits hold from the aligned frames: -0.2 rad is inside these.
        let (_, joint, notes) = on_its_axis(json!({"kind": "revolute", "angle": 0.5,
            "angular_limits": {"kind": "range", "minimum": -0.25, "maximum": 0.0}}));
        assert!(matches!(
            joint.motion,
            Motion::Revolute {
                limits: Some(_),
                ..
            }
        ));
        assert!(notes.is_empty(), "{notes:?}");
        // Limits the angle lies outside are left out, with the reason.
        let (_, joint, notes) = on_its_axis(json!({"kind": "revolute", "angle": 0.0,
            "angular_limits": {"kind": "range", "minimum": -0.2, "maximum": 0.2}}));
        assert!(matches!(
            joint.motion,
            Motion::Revolute { limits: None, .. }
        ));
        assert_eq!(
            notes,
            ["joint 1: its limits are left out: its angle lies outside them"]
        );
    }

    #[test]
    fn a_fixed_joint_its_parts_already_meet_either_way_holds_them_as_built() {
        // Block 2 stored where block 1 is, their joint frames coinciding with z the same way:
        // Fusion mated them flipped. They stay; the joint is not turned over to mate them.
        let rows = |turned: f64| {
            let mut second = placed(2, "block", inside(0), 0.0);
            second["transform"] = json!(at([0.0, 0.0, 0.0], turned));
            json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "block", inside(0), 0.0),
                second
            ])
        };
        let joined = |turned: f64| {
            let model = with_joints(
                nested(false, Some(rows(turned))),
                json!([joint(
                    1,
                    json!({"kind": "fixed"}),
                    connector_at(2, &[], IDENTITY),
                    connector_at(1, &[], IDENTITY)
                )]),
            );
            let (assembly, notes) = local_components(&model).unwrap().unwrap();
            assert!(notes.is_empty(), "{notes:?}");
            let world = world_at(&assembly, &[0, 1]).unwrap();
            let joint = assembly.joints[0].clone();
            let a = compose(&world, &joint.frame_a);
            let b = compose(&world_at(&assembly, &[0, 0]).unwrap(), &joint.frame_b);
            assert!(near(&compose(&a, &joint.meeting()), &b), "{joint:?}");
            world
        };
        assert!(near(&joined(0.0), &at([100.0, 0.0, 0.0], 0.0)));
        // Turned about the axis, the parts do not meet as the joint says: it places them.
        assert!(!near(&joined(0.3), &at([100.0, 0.0, 0.0], 0.3)));
    }

    #[test]
    fn a_slider_whose_parts_lie_on_its_axis_holds_them_as_built() {
        let (world, joint, notes) = on_its_axis(json!({"kind": "slider", "distance": 2.0}));
        assert!(near(&world, &at([100.0, 0.0, 10.0], 0.3)), "{world:?}");
        let Motion::Slider { distance, .. } = joint.motion else {
            panic!("{:?}", joint.motion);
        };
        assert!((distance - 10.0).abs() < 1e-9, "{distance}");
        assert!(notes.is_empty(), "{notes:?}");
    }

    /// A block placed at the origin, and a design inserted into this one (as an .f3z carries
    /// it, named `Gripper`) holding a block 5 mm along x, joined by `joints`.
    fn with_inserted_design(joints: Value) -> Model {
        let model = nested(false, Some(json!([])));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut finger = placed(9, "block", json!({}), 5.0);
        finger["id"] = json!("f3d:xref/role-1/model:occurrence#finger");
        finger["parent"] = inside(8);
        wire["model"]["occurrences"] = json!([
            placed(0, "block", root(), 0.0),
            {
                "id": "f3d:model:occurrence#8",
                "prototype": {"kind": "external",
                    "document": {"kind": "path", "path": "gripper.f3d"}},
                "parent": root(),
                "ordinal": 1,
                "transform": IDENTITY,
                "scale": [1.0, 1.0, 1.0],
            },
            finger,
        ]);
        wire["model"]["assembly_joints"] = joints;
        leaf_joint_picks(&mut wire);
        wire["native"]["f3d"]["xref_designs"] = json!([
            {"id": "f3d:xref:design#0", "display_name": "Gripper",
             "target_file_name": "gripper.f3d"},
        ]);
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        }
    }

    /// A connector on the component keyed `key` inside a design inserted into this one.
    fn inserted_connector(key: &str) -> Value {
        json!({"operand": {"container": {"kind": "external", "external_document": {"document_id": "d"}},
              "object": "o", "subelements": [key]},
            "frame": IDENTITY, "detached": false})
    }

    #[test]
    fn a_design_inserted_into_this_one_is_placed_and_joined_as_a_whole() {
        // The joint's frame on the gripper is the finger's own, 5 mm along x inside it: it
        // faces the block's 50 mm up, and the whole gripper stands so the finger's frame is
        // there.
        let model = with_inserted_design(json!([joint(
            1,
            json!({"kind": "fixed"}),
            inserted_connector("finger"),
            connector_at(0, &[], at([0.0, 0.0, 50.0], 0.0)),
        )]));
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let gripper = assembly
            .placements
            .iter()
            .position(|p| assembly.parts[p.part].name == "Gripper")
            .unwrap();
        let inner = assembly.parts[assembly.placements[gripper].part]
            .assembly
            .as_ref()
            .unwrap();
        assert_eq!(inner.placements.len(), 1);
        assert_eq!(inner.placements[0].transform[0][3], 5.0);
        assert_eq!(assembly.joints[0].a, [gripper]);
        let world = world_at(&assembly, &[gripper]).unwrap();
        let finger = at([5.0, 0.0, 0.0], 0.0);
        assert!(
            near(
                &compose(&world, &finger),
                &facing(at([0.0, 0.0, 50.0], 0.0))
            ),
            "{world:?}"
        );
        // A key no component inside it has joins nothing.
        let model = with_inserted_design(json!([joint(
            1,
            json!({"kind": "fixed"}),
            inserted_connector("thumb"),
            connector_at(0, &[], IDENTITY),
        )]));
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(assembly.joints.is_empty());
        assert_eq!(notes, ["joint 1: it joins a component of another design"]);
    }

    /// A connector on occurrence `key`, then on the placements below it that `keys` name,
    /// which the design states by key alone.
    fn keyed_connector(key: u32, keys: &[&str]) -> Value {
        let mut out = connector(Some((key, &[])));
        out["operand"]["native_keys"] = json!(keys);
        out
    }

    /// A placement whose id, in the scope `scope`, ends in `key`.
    fn keyed_placed(
        scope: &str,
        key: &str,
        ordinal: u32,
        definition: &str,
        parent: Value,
        x: f64,
    ) -> Value {
        let mut row = placed(ordinal, definition, parent, x);
        row["id"] = json!(format!("f3d:{scope}/model:occurrence#{key}"));
        row
    }

    #[test]
    fn a_component_placed_twice_takes_each_joint_value_at_its_own_arm() {
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                keyed_placed("a", "finger", 1, "block", inside(0), 10.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "frame", root(), 200.0),
                keyed_placed("b", "finger", 4, "block", inside(3), 20.0),
                placed(5, "block", inside(3), 30.0),
            ])),
        );
        let fixed = |x: f64| json!({"kind": "fixed", "translation_offset": [x, 0.0, 0.0]});
        let model = with_joints(
            model,
            json!([
                joint(
                    1,
                    fixed(5.0),
                    keyed_connector(0, &["finger"]),
                    connector(Some((2, &[])))
                ),
                joint(
                    2,
                    fixed(7.0),
                    keyed_connector(3, &["finger"]),
                    connector(Some((5, &[])))
                ),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let sides: Vec<_> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        assert_eq!(sides, [(vec![0, 0], vec![0, 1]), (vec![1, 0], vec![1, 1])]);
        for (joint, x) in assembly.joints.iter().zip([5.0, 7.0]) {
            assert!(near(&joint.frame_a, &IDENTITY), "{joint:?}");
            assert!(near(&joint.frame_b, &at([x, 0.0, 0.0], 0.0)), "{joint:?}");
        }
    }

    #[test]
    fn keys_that_name_one_placement_join_it_and_the_others_say_why() {
        // Two placements in the frame answer to `mid`; only the first holds a `leaf`.
        let first = keyed_placed("a", "mid", 1, "mid", inside(0), 0.0);
        let leaf = keyed_placed(
            "a",
            "leaf",
            3,
            "block",
            json!({"kind": "occurrence", "occurrence": first["id"]}),
            5.0,
        );
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                first,
                leaf,
                keyed_placed("b", "mid", 2, "mid", inside(0), 50.0),
                placed(4, "block", inside(0), 30.0),
            ])),
        );
        let fixed = json!({"kind": "fixed"});
        let with = |id: u32, keys: &[&str]| {
            joint(
                id,
                fixed.clone(),
                keyed_connector(0, keys),
                connector(Some((4, &[]))),
            )
        };
        let model = with_joints(
            model,
            json!([
                with(1, &["mid", "leaf"]),
                with(2, &["mid"]),
                with(3, &["thumb"]),
            ]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert_eq!(assembly.joints.len(), 1, "{notes:?}");
        assert_eq!(assembly.joints[0].a.len(), 3, "{:?}", assembly.joints[0]);
        assert_eq!(
            notes,
            [
                "joint 2: it joins a component placed more than once, and the file doesn't say \
                 which placement",
                "joint 3: it joins a component that the file doesn't hold",
            ]
        );
    }

    #[test]
    fn an_inserted_placement_is_chosen_by_its_whole_path() {
        let located = |own: Vec<usize>| Located {
            path: own.clone(),
            own,
            shared: None,
        };
        let paths: BTreeMap<&str, Located> = BTreeMap::from([
            ("x#left", located(vec![0])),
            ("x#right", located(vec![1])),
            ("a#part", located(vec![0, 0])),
            ("b#part", located(vec![1, 0])),
        ]);
        let inserted = BTreeMap::from([("a#part", "x#left"), ("b#part", "x#right")]);
        let chosen = |keys: &[&str]| inserted_placement(keys, &paths, &inserted);
        assert_eq!(chosen(&["right", "part"]), Ok("b#part"));
        assert_eq!(chosen(&["part"]), Err(NOT_SAID.to_owned()));
        assert_eq!(chosen(&["gone", "part"]), Err(NOT_SAID.to_owned()));
        assert_eq!(chosen(&["left", "gone"]), Err(NOT_HELD.to_owned()));
    }

    #[test]
    fn fixed_joints_join_the_placements_they_name() {
        let fixed = json!({"kind": "fixed", "angle": 0.25, "translation_offset": [5.0, 0.0, 0.0]});
        let model = with_joints(
            nested(false, None),
            json!([
                // Between the two blocks inside the frame.
                joint(
                    1,
                    fixed.clone(),
                    connector(Some((1, &[]))),
                    connector(Some((2, &[])))
                ),
                // The frame to the design itself.
                joint(2, fixed.clone(), connector(None), connector(Some((0, &[])))),
                // The second block, named through the frame it sits in: its frame is in the
                // frame's space, where the block is stored 30 mm along X.
                joint(
                    3,
                    fixed.clone(),
                    connector(Some((1, &[]))),
                    connector_at(0, &["2"], at([30.0, 0.0, 0.0], 0.0))
                ),
            ]),
        );
        let (assembly, left_out) = local_components(&model).unwrap().unwrap();
        assert!(left_out.is_empty(), "{left_out:?}");
        let sides: Vec<(Vec<usize>, Vec<usize>)> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        assert_eq!(
            sides,
            [
                (vec![0, 0], vec![0, 1]),
                (vec![], vec![0]),
                (vec![0, 0], vec![0, 1])
            ]
        );
        for joint in &assembly.joints {
            assert!(near(&joint.frame_a, &IDENTITY), "{joint:?}");
            assert!(
                near(&joint.frame_b, &at([5.0, 0.0, 0.0], 0.25)),
                "{joint:?}"
            );
        }
    }

    #[test]
    fn a_grounded_nested_occurrence_keeps_its_world_placement() {
        let model = with_joints(
            nested(false, None),
            json!([{"id": "f3d:model:joint#1", "operands": {"kind": "grounded", "value": {"connector": connector_at(0, &["2"], at([8.0, 9.0, 10.0], 0.5)), "offset_frame": at([1.0, 2.0, 3.0], 0.25)}}, "suppressed": false, "drives": []}]),
        );
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        // Held in the component it is in, which can still move: not joined to the design.
        assert!(assembly.joints.is_empty(), "{:?}", assembly.joints);
        assert_eq!(assembly.held, [vec![0, 1]]);
        let world = at([130.0, 0.0, 0.0], 0.0);
        assert_eq!(world_at(&assembly, &[0, 1]), Some(world));
    }

    #[test]
    fn written_joint_reports_limits_not_carried_over() {
        let row = joint(
            1,
            json!({"kind":"revolute"}),
            connector(Some((1, &[]))),
            connector(Some((2, &[]))),
        );
        let model = with_joints(nested(false, None), json!([row]));
        // The design states a limit that only its native settings hold.
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut stated = 0;
        for feature in wire["design"]["features"].as_array_mut().unwrap() {
            let operation = &mut feature["definition"]["operation"];
            if operation["kind"] == "joint" {
                operation["value"]["native_options"]["f3d:limit_maximum"] =
                    json!({"kind": "real", "value": {"kind": "literal", "value": 1.0}});
                stated += 1;
            }
        }
        assert_eq!(stated, 1);
        let model = Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..model
        };
        let (assembly, notes) = local_components(&model).unwrap().unwrap();
        assert_eq!(assembly.joints.len(), 1);
        assert!(notes.iter().any(
            |note| note.contains("joint 1: it is written, but its limits are not carried over")
        ));
    }

    #[test]
    fn joints_that_cannot_be_written_are_left_out_with_the_reason() {
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            nested(false, None),
            json!([
                joint(
                    1,
                    json!({"kind": "ball"}),
                    connector(Some((1, &[]))),
                    connector(Some((2, &[])))
                ),
                joint(
                    2,
                    fixed.clone(),
                    connector(Some((1, &[]))),
                    connector(Some((1, &[])))
                ),
                joint(
                    3,
                    fixed.clone(),
                    connector(Some((1, &[]))),
                    connector(Some((9, &[])))
                ),
                joint(
                    4,
                    fixed.clone(),
                    connector(Some((1, &[]))),
                    json!({"operand": {"container": {"kind": "external", "external_document": {}}, "object": "x", "subelements": []},
                        "frame": IDENTITY, "detached": false})
                ),
            ]),
        );
        let (assembly, left_out) = local_components(&model).unwrap().unwrap();
        assert!(assembly.joints.is_empty());
        assert_eq!(
            left_out,
            [
                "joint 1: ball joints are not converted yet",
                "joint 2: it joins a component to itself",
                "joint 3: it joins a component the design does not place",
                "joint 4: it joins a component of another design",
            ]
        );
    }

    #[test]
    fn a_component_holding_others_converts_wherever_it_is_placed() {
        // Two frames, each holding the two blocks in the same places.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 0.0),
                placed(3, "block", inside(0), 30.0),
                placed(4, "block", inside(1), 0.0),
                placed(5, "block", inside(1), 30.0),
            ])),
        );
        let fixed = json!({"kind": "fixed"});
        let model = with_joints(
            model,
            json!([
                // The frame's own joint, stored once for each frame.
                joint(
                    1,
                    fixed.clone(),
                    connector(Some((4, &[]))),
                    connector(Some((5, &[])))
                ),
                joint(
                    2,
                    fixed.clone(),
                    connector(Some((2, &[]))),
                    connector(Some((3, &[])))
                ),
                // From one frame's block to the other frame's, and to the design.
                joint(
                    3,
                    fixed.clone(),
                    connector(Some((2, &[]))),
                    connector(Some((4, &[])))
                ),
                joint(4, fixed, connector(None), connector(Some((3, &[])))),
            ]),
        );
        let (assembly, left_out) = local_components(&model).unwrap().unwrap();
        assert_eq!(assembly.parts.len(), 1, "one frame, placed twice");
        assert_eq!(assembly.placements.len(), 2);
        // The frame's joint is written once, through the first frame: the design holds the
        // frame once, so both frames' blocks follow it.
        let sides: Vec<_> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        // A joint from one frame's block to something outside that frame cannot hold the block
        // alone, as both frames hold it: it holds that whole frame.
        assert_eq!(
            sides,
            [
                (vec![0, 0], vec![0, 1]),
                (vec![0], vec![1]),
                (vec![], vec![0]),
            ]
        );
        assert_eq!(
            left_out,
            [
                format!("joint 3: {WHOLE_COPY}"),
                format!("joint 4: {WHOLE_COPY}"),
            ]
        );
        // The second frame is placed so that its first block meets the first frame's.
        let first = world_at(&assembly, &[0, 0]).unwrap();
        let second = world_at(&assembly, &[1, 0]).unwrap();
        for axis in 0..3 {
            assert!(
                (first[axis][3] - second[axis][3]).abs() < 1e-9,
                "{first:?} {second:?}"
            );
        }
    }

    #[test]
    fn a_nested_occurrence_named_by_its_key_alone_is_found_inside_its_container() {
        // As inside a design inserted into the frame: the block's id ends in its key but is
        // not built from the frame's.
        let mut block = placed(1, "block", inside(0), 0.0);
        block["id"] = json!("f3d:inserted/model:occurrence#a1");
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 100.0),
                block,
                placed(2, "block", inside(0), 30.0),
            ])),
        );
        let model = with_joints(
            model,
            json!([joint(
                1,
                json!({"kind": "fixed"}),
                connector(Some((0, &["a1"]))),
                connector(Some((2, &[])))
            )]),
        );
        let (assembly, left_out) = local_components(&model).unwrap().unwrap();
        assert!(left_out.is_empty(), "{left_out:?}");
        let sides: Vec<_> = assembly
            .joints
            .iter()
            .map(|j| (j.a.clone(), j.b.clone()))
            .collect();
        assert_eq!(sides, [(vec![0, 0], vec![0, 1])]);
    }

    fn placed(key: u32, definition: &str, parent: Value, x: f64) -> Value {
        json!({
            "id": format!("f3d:model:occurrence#{key}"),
            "prototype": {"kind": "local", "definition": format!("f3d:model:component#{definition}")},
            "parent": parent,
            "ordinal": key,
            "transform": [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
            "scale": [1.0, 1.0, 1.0],
        })
    }

    fn inside(key: u32) -> Value {
        json!({"kind": "occurrence", "occurrence": format!("f3d:model:occurrence#{key}")})
    }

    #[test]
    fn layouts_separate_a_suppressed_child_from_a_shown_one() {
        // Two insertions of one component: its child is suppressed in one and shown in the
        // other. They are different layouts, not copies.
        let mut suppressed = placed(2, "block", inside(0), 0.0);
        suppressed["suppressed"] = json!(true);
        let mut shown = placed(5, "block", inside(3), 0.0);
        shown["suppressed"] = json!(false);
        let rows = [
            placed(0, "frame", root(), 0.0),
            suppressed,
            placed(3, "frame", root(), 50.0),
            shown,
        ];
        let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
        children
            .entry(rows[0]["id"].as_str().unwrap())
            .or_default()
            .push(&rows[1]);
        children
            .entry(rows[2]["id"].as_str().unwrap())
            .or_default()
            .push(&rows[3]);
        let mut layouts = Layouts::default();
        let a = layouts.classify(&rows[0], &children, &ExternalParts::new(), 0);
        let b = layouts.classify(&rows[2], &children, &ExternalParts::new(), 0);
        assert_ne!(a, b);
    }

    #[test]
    fn placements_the_source_hides_are_placed_hidden() {
        // Block 2 is a hidden occurrence; the frame and block 1 are shown.
        let mut hidden_block = placed(2, "block", inside(0), 30.0);
        hidden_block["visible"] = json!(false);
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "block", inside(0), 0.0),
                hidden_block,
            ])),
        );
        let assembly = local_assembly(&model).unwrap().unwrap();
        let frame = assembly.parts[assembly.placements[0].part]
            .assembly
            .as_ref()
            .unwrap();
        let hidden: Vec<bool> = frame.placements.iter().map(|p| p.hidden).collect();
        assert_eq!(hidden, [false, true]);
        assert!(!assembly.placements[0].hidden);

        // When the block's only body is hidden, every placement of it is hidden; the part
        // is placed all the same, so its geometry stays in the design.
        let mut wire = crate::ir_wire::to_value(&nested(false, None).ir).unwrap();
        wire["geometry"]["bodies"][0]["visible"] = json!(false);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..nested(false, None)
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        let frame = assembly.parts[assembly.placements[0].part]
            .assembly
            .as_ref()
            .unwrap();
        assert_eq!(frame.placements.len(), 2);
        assert!(frame.placements.iter().all(|p| p.hidden));
        assert!(frame
            .parts
            .iter()
            .all(|part| !part.ir.geometry.bodies.is_empty()));
    }

    #[test]
    fn a_suppressed_occurrence_is_placed_hidden() {
        let base = placed(1, "block", inside(0), 0.0);
        assert!(!occurrence_hidden(&base, false));
        let mut suppressed = base.clone();
        suppressed["suppressed"] = json!(true);
        assert!(occurrence_hidden(&suppressed, false));
        // Suppression wins over an explicit visible state.
        suppressed["visible"] = json!(true);
        assert!(occurrence_hidden(&suppressed, false));
        assert!(suppresses(&suppressed));
        // Not suppressed: visible state and the part's bodies decide as before.
        let mut shown = base.clone();
        shown["suppressed"] = json!(false);
        assert!(!suppresses(&shown));
        assert!(!occurrence_hidden(&shown, false));
        assert!(occurrence_hidden(&shown, true));
        shown["visible"] = json!(false);
        assert!(occurrence_hidden(&shown, false));
    }

    #[test]
    fn a_suppressed_component_is_placed_hidden_and_reported() {
        let mut suppressed = placed(1, "block", inside(0), 0.0);
        suppressed["suppressed"] = json!(true);
        suppressed["visible"] = json!(true);
        suppressed["name"] = json!("Gone");
        let mut off = placed(2, "block", inside(0), 30.0);
        off["suppressed"] = json!(false);
        let model = nested(
            false,
            Some(json!([placed(0, "frame", root(), 100.0), suppressed, off])),
        );
        let mut report = Report::default();
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::Smart,
            &mut report,
        )
        .unwrap()
        .unwrap();
        let frame = assembly.parts[assembly.placements[0].part]
            .assembly
            .as_ref()
            .unwrap();
        let hidden: Vec<bool> = frame.placements.iter().map(|p| p.hidden).collect();
        assert_eq!(hidden, [true, false]);
        // Placed, not dropped, and still where the file puts it.
        assert_eq!(frame.placements.len(), 2);
        assert_eq!(frame.placements[0].transform[0][3], 0.0);
        let notes: Vec<&crate::Loss> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "suppressed components")
            .collect();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, Severity::Info);
        assert!(notes[0].detail.contains("Gone"));
    }

    #[test]
    fn a_designs_root_component_is_held_where_it_is() {
        // The frame is the document's root component, and the first block the root of a
        // design inserted inside it: both are held; the second block is not.
        let mut frame = placed(0, "frame", root(), 100.0);
        frame["id"] = json!("f3d:model:occurrence#root-0");
        let inside_root =
            json!({"kind": "occurrence", "occurrence": "f3d:model:occurrence#root-0"});
        let mut first = placed(1, "block", inside_root.clone(), 0.0);
        first["id"] = json!("f3d:model:occurrence#root-1");
        let second = placed(2, "block", inside_root, 30.0);
        let assembly = local_assembly(&nested(false, Some(json!([frame, first, second]))))
            .unwrap()
            .unwrap();
        let mut held = assembly.held.clone();
        held.sort();
        assert_eq!(held, [vec![0], vec![0, 0]]);
    }

    #[test]
    fn issue_858_nested_components_keep_rotations_and_translations() {
        // Synthetic cube and neutral Fusion occurrence graph: no reporter geometry.
        // A rotated holder makes flattening and reversed composition observable.
        let mut holder = placed(0, "frame", root(), 40.0);
        holder["transform"] = json!([
            [0.0, -1.0, 0.0, 40.0],
            [1.0, 0.0, 0.0, 20.0],
            [0.0, 0.0, 1.0, 10.0]
        ]);
        let mut child = placed(1, "block", inside(0), 7.0);
        child["transform"] = json!([
            [1.0, 0.0, 0.0, 7.0],
            [0.0, 0.0, -1.0, 3.0],
            [0.0, 1.0, 0.0, 2.0]
        ]);
        let model = nested(
            false,
            Some(json!([holder, child, placed(2, "block", inside(0), 13.0)])),
        );
        let assembly = local_assembly(&model).unwrap().unwrap();
        assert_eq!(assembly.placements.len(), 1, "keep the holder at the root");
        let outer = &assembly.placements[0];
        let inner = assembly.parts[outer.part].assembly.as_ref().unwrap();
        assert_eq!(
            inner.placements.len(),
            2,
            "keep both children in the holder"
        );
        assert_eq!(inner.parts.len(), 1, "reuse the component definition");
        assert_eq!(
            compose(&outer.transform, &inner.placements[0].transform),
            [
                [0.0, 0.0, 1.0, 37.0],
                [1.0, 0.0, 0.0, 27.0],
                [0.0, 1.0, 0.0, 12.0],
            ]
        );
        assert_eq!(
            compose(&outer.transform, &inner.placements[1].transform),
            [
                [0.0, -1.0, 0.0, 40.0],
                [1.0, 0.0, 0.0, 33.0],
                [0.0, 0.0, 1.0, 10.0],
            ]
        );
    }

    #[test]
    fn components_inside_components_become_sub_assemblies() {
        let assembly = local_assembly(&nested(false, None)).unwrap().unwrap();
        assert_eq!(assembly.parts.len(), 1);
        assert_eq!(assembly.placements.len(), 1);
        assert_eq!(assembly.placements[0].transform[0][3], 100.0);
        let frame = &assembly.parts[0];
        assert_eq!(frame.name, "Frame");
        assert!(frame.ir.geometry.bodies.is_empty());
        let inner = frame.assembly.as_ref().unwrap();
        assert_eq!(inner.parts.len(), 1, "Block is read once");
        assert_eq!(inner.parts[0].name, "Block");
        assert_eq!(inner.parts[0].ir.geometry.bodies.len(), 1);
        let xs: Vec<f64> = inner.placements.iter().map(|p| p.transform[0][3]).collect();
        assert_eq!(xs, [0.0, 30.0]);
    }

    #[test]
    fn a_component_holding_others_keeps_its_own_bodies_beside_them() {
        let assembly = local_assembly(&nested(true, None)).unwrap().unwrap();
        let inner = assembly.parts[0].assembly.as_ref().unwrap();
        assert_eq!(inner.parts.len(), 2);
        assert_eq!(inner.own_part, Some(1));
        assert_eq!(inner.parts[1].name, "Frame bodies");
        assert_eq!(inner.placements.len(), 3);
        assert_eq!(inner.placements[2].part, 1);
        assert_eq!(inner.placements[2].transform, IDENTITY);
    }

    /// The x of each block placed in the frame a placement holds, by the part it places.
    fn block_xs(assembly: &Assembly, placement: usize) -> Vec<f64> {
        let frame = &assembly.parts[assembly.placements[placement].part];
        let inner = frame.assembly.as_ref().unwrap();
        inner.placements.iter().map(|p| p.transform[0][3]).collect()
    }

    #[test]
    fn a_component_placed_twice_with_different_children_is_a_definition_per_layout() {
        let mut report = Report::default();
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 0.0),
                placed(3, "block", inside(1), 30.0),
            ])),
        );
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut report,
        )
        .unwrap()
        .unwrap();
        assert_eq!(assembly.parts.len(), 2);
        assert_eq!(assembly.parts[0].name, "Frame");
        assert_eq!(assembly.parts[1].name, "Frame (2)");
        assert_eq!(assembly.placements[0].part, 0);
        assert_eq!(assembly.placements[1].part, 1);
        assert_eq!(block_xs(&assembly, 0), [0.0]);
        assert_eq!(block_xs(&assembly, 1), [30.0]);
        assert!(report.losses().iter().any(|l| l.detail
            == "1 components written as 2 definitions because their instances hold different layouts"));
    }

    #[test]
    fn a_different_set_of_children_is_a_different_layout() {
        let model = nested(
            true,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 0.0),
                placed(3, "block", inside(0), 30.0),
                placed(4, "block", inside(1), 0.0),
            ])),
        );
        let assembly = local_assembly(&model).unwrap().unwrap();
        assert_eq!(assembly.parts.len(), 2);
        let counts: Vec<usize> = (0..2)
            .map(|i| {
                let sub = assembly.parts[assembly.placements[i].part]
                    .assembly
                    .as_ref()
                    .unwrap();
                // The children and the component's own bodies beside them.
                assert!(sub.own_part.is_some());
                sub.placements.len()
            })
            .collect();
        assert_eq!(counts, [3, 2]);
    }

    #[test]
    fn a_layout_that_differs_only_deep_inside_separates_every_level_above_it() {
        // outer > frame > block, the block in a different place in the second outer.
        let (model, mut wire) = nested_wire(
            false,
            Some(json!([
                placed(0, "outer", root(), 0.0),
                placed(1, "outer", root(), 500.0),
                placed(2, "frame", inside(0), 10.0),
                placed(3, "frame", inside(1), 10.0),
                placed(4, "block", inside(2), 0.0),
                placed(5, "block", inside(3), 30.0),
            ])),
        );
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "f3d:model:component#outer", "kind": "part", "label": "Outer", "bodies": [], "bom_properties": {}}));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let assembly = local_assembly(&model).unwrap().unwrap();
        assert_eq!(assembly.parts.len(), 2);
        let names: Vec<&str> = assembly.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Outer", "Outer (2)"]);
        let frames: Vec<&Assembly> = assembly
            .parts
            .iter()
            .map(|outer| {
                let sub = outer.assembly.as_ref().unwrap();
                assert_eq!(sub.parts.len(), 1);
                sub.parts[0].assembly.as_ref().unwrap()
            })
            .collect();
        assert_eq!(frames[0].placements[0].transform[0][3], 0.0);
        assert_eq!(frames[1].placements[0].transform[0][3], 30.0);
        let named: Vec<&str> = assembly
            .parts
            .iter()
            .map(|p| p.assembly.as_ref().unwrap().parts[0].name.as_str())
            .collect();
        assert_eq!(named, ["Frame", "Frame (2)"]);
    }

    #[test]
    fn numeric_noise_below_the_tolerance_does_not_split_a_definition() {
        let mut noisy = placed(3, "block", inside(1), 30.0 + 1e-10);
        noisy["transform"][1][1] = json!(1.0 - 1e-12);
        let mut report = Report::default();
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 30.0),
                noisy,
            ])),
        );
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut report,
        )
        .unwrap()
        .unwrap();
        assert_eq!(assembly.parts.len(), 1);
        assert_eq!(assembly.placements[0].part, assembly.placements[1].part);
        assert!(!report
            .losses()
            .iter()
            .any(|l| l.detail.contains("different layouts")));
        // A difference past the tolerance does split.
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 0.0),
                placed(1, "frame", root(), 100.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "block", inside(1), 30.001),
            ])),
        );
        assert_eq!(local_assembly(&model).unwrap().unwrap().parts.len(), 2);
    }

    #[test]
    fn nested_components_inside_a_missing_parent_convert_as_stored() {
        // The new neutral graph cannot express a parent placement directly. Check
        // the assembly builder's refusal on a malformed projected placed tree.
        let model = nested(false, None);
        let (source, mut document) = slicing::Source::of(&model.ir).unwrap();
        products::project(&mut document["model"]).unwrap();
        document["model"]["occurrences"] = json!([
            placed(0, "block", root(), 0.0),
            placed(1, "block", inside(7), 0.0),
        ]);
        let err = local_components_in_document(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::LastShown,
            &mut Report::default(),
            &source,
            document,
        )
        .unwrap_err();
        assert_eq!(
            err,
            "some components are placed inside components the design does not place"
        );
    }

    #[test]
    fn a_design_of_two_components_projects_its_history_once() {
        use crate::design_history::PROJECTION_CALLS;
        let split = |model: &Model, report: &mut Report| {
            local_components_with_threads(
                model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::LastShown,
                report,
            )
            .unwrap()
            .unwrap()
        };
        let model = with_history();
        let mut expected_report = Report::default();
        let (expected_rows, _) =
            crate::design_history::project(&model.ir, &mut expected_report).unwrap();
        let expected_view = crate::ir_wire::to_value(&model.ir).unwrap();
        let alone = model.clone();
        let expected_parts = split(&alone, &mut expected_report);
        assert!(!expected_report.losses().is_empty());

        PROJECTION_CALLS.with(|calls| calls.set(0));
        let mut report = Report::default();
        // The decode keeps the rows and says what they hold.
        let kept = model.ir.keep_history();
        kept.tell(&mut report);
        assert_eq!(kept.rows(), Some(&expected_rows));
        drop(kept);
        // The components are sliced from them, and the design's own sketches read the rest.
        let parts = split(&model, &mut report);
        let sketches = model.ir.sketch_rows().unwrap();
        assert!(!model.ir.projects_nothing());
        PROJECTION_CALLS.with(|calls| assert_eq!(calls.get(), 1));

        assert!(parts.0.parts.len() >= 2);
        assert_eq!(format!("{parts:?}"), format!("{expected_parts:?}"));
        assert_eq!(format!("{report:?}"), format!("{expected_report:?}"));
        for arena in crate::SKETCH_ARENAS {
            assert_eq!(
                sketches.get(arena),
                expected_view["model"].get(arena),
                "{arena}"
            );
        }
        // One copy, shared by every pass over the sketches.
        assert!(std::sync::Arc::ptr_eq(
            &sketches,
            &model.ir.sketch_rows().unwrap()
        ));
    }

    #[test]
    fn a_design_without_components_is_not_an_assembly() {
        let part = crate::read(
            Format::InventorPart,
            &fixture("synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        assert!(local_assembly(&part).unwrap().is_none());
    }

    #[cfg(feature = "onshape")]
    #[test]
    fn a_lone_onshape_part_studio_without_bodies_is_not_an_assembly() {
        let mut part = crate::read(
            Format::InventorPart,
            &fixture("synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let mut definition: cadmpeg_ir::products::ProductDefinition =
            serde_json::from_value(json!({
                "id": "onshape:model:product-definition#part-studio", "bom_properties": {},
                "storage": {"kind": "file", "document": {"document_id": "design"}},
                "bodies": [], "occurrences": [], "instance_bodies": []
            }))
            .unwrap();
        *part.ir = cadmpeg_ir::CadIr::empty();
        part.ir.model.product_definitions = vec![definition.clone()];
        assert!(local_assembly(&part).unwrap().is_none());
        definition.kind = Some(cadmpeg_ir::products::ProductDefinitionKind::Assembly);
        part.ir.model.product_definitions = vec![definition];
        assert!(local_assembly(&part).unwrap().is_some());
    }

    #[test]
    fn fusion_components_without_bodies_are_reported() {
        let mut report = Report::default();
        let model = crate::read(
            Format::FusionArchive,
            &fixture("design_copy_paste.f3d"),
            &mut report,
        )
        .unwrap();
        assert!(model.assembly.is_none());
        let loss = report
            .losses()
            .iter()
            .find(|loss| loss.subject == "components")
            .unwrap();
        assert_eq!(loss.severity, Severity::Degraded);
        assert!(
            loss.detail
                .contains("cadmpeg does not say which bodies belong to component"),
            "{}",
            loss.detail
        );
    }

    #[test]
    fn file_names_come_from_either_separator() {
        assert_eq!(file_name(r"C:\Work\Parts\Bracket.ipt"), "Bracket.ipt");
        assert_eq!(file_name("/home/a/Bracket.ipt"), "Bracket.ipt");
        assert_eq!(file_name("Bracket.ipt"), "Bracket.ipt");
    }

    #[test]
    fn placements_must_be_rigid_and_whole() {
        let identity = serde_json::json!([[1, 0, 0, 5], [0, 1, 0, 0], [0, 0, 1, 0]]);
        let row =
            |scale: serde_json::Value| serde_json::json!({"transform": identity, "scale": scale});
        assert_eq!(
            transform(&row(serde_json::json!([1, 1, 1]))).unwrap()[0],
            [1.0, 0.0, 0.0, 5.0]
        );
        assert!(transform(&row(serde_json::json!([2, 1, 1]))).is_err());
        assert!(transform(&serde_json::json!({"transform": [[1, 0, 0]]})).is_err());
    }

    #[test]
    fn parallel_slices_keep_parts_names_histories_and_tree_order_identical() {
        let mut unnamed = nested(true, None);
        let mut wire = crate::ir_wire::to_value(&unnamed.ir).unwrap();
        for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
            definition.as_object_mut().unwrap().remove("name");
        }
        *unnamed.ir = crate::test_products::read(&wire);
        for model in [
            nested(true, None),
            unnamed,
            with_history(),
            with_components(true),
        ] {
            let serial = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::LastShown,
                &mut Report::default(),
            );
            let parallel = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                4,
                crate::PartPositions::LastShown,
                &mut Report::default(),
            );
            assert_eq!(format!("{serial:?}"), format!("{parallel:?}"));
        }
    }

    #[test]
    fn borrowed_component_rows_keep_headers_history_placements_and_arena_order() {
        for mut model in [
            nested(true, None),
            with_history(),
            with_components(true),
            with_inserted_design(json!([])),
        ] {
            // Selection must preserve source order, even when ids sort differently.
            model.ir.geometry.points.reverse();
            model.ir.fragment = true;
            let expanded = placed_document(&model);
            let (source, mut document) = slicing::Source::of(&model.ir).unwrap();
            products::project(&mut document["model"]).unwrap();
            let index = slicing::Index::new(&source, &document);
            assert_eq!(source_posed(&expanded), source_posed(&document));
            for occurrence in listed(expanded.pointer("/model/occurrences")) {
                assert_eq!(
                    inserted_design_name(&expanded, occurrence),
                    inserted_design_name(&document, occurrence)
                );
            }
            let mut selections = vec![(HistoryOwner::Root, Vec::new())];
            for definition in &model.ir.model.product_definitions {
                selections.push((
                    HistoryOwner::Definition(definition.id.as_str()),
                    definition.bodies.iter().map(|id| id.as_str()).collect(),
                ));
            }
            selections.push((
                HistoryOwner::Unknown,
                model
                    .ir
                    .geometry
                    .bodies
                    .iter()
                    .map(|body| body.id.as_str())
                    .collect(),
            ));
            for (owner, bodies) in selections {
                let expected = only(&model, &expanded, &bodies, owner, "part".to_owned()).unwrap();
                let actual =
                    only_indexed(&model, &index, &bodies, owner, "part".to_owned()).unwrap();
                assert_eq!(
                    crate::ir_wire::to_value(&actual.ir).unwrap(),
                    crate::ir_wire::to_value(&expected.ir).unwrap()
                );
            }
        }
    }
    #[test]
    fn smart_positions_admit_free_parts_and_reject_bounds_or_nonrigid_copies() {
        use crate::PartPositions;
        for (x, copies, expected, reason) in [
            (10.0, false, 10.0, "current"),
            (1000.0, false, 0.0, "bounds"),
            (10.0, true, 0.0, "instances"),
        ] {
            let model = with_components(true);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            wire["model"]["occurrences"][0]["native_ref"] =
                json!("f3d:Design/BulkStream.dat:design-component-occurrence#11");
            wire["native"]["f3d"]["design_component_occurrences"] = json!([
                {"id":"f3d:Design/BulkStream.dat:design-component-occurrence#11", "transform": at([0.0,0.0,0.0],0.0), "current_pose":{"transform":at([x/10.0,0.0,0.0],0.0)}}
            ]);
            if copies {
                wire["model"]["occurrences"][0]["native_ref"] = json!("f3d:xref:reference#1");
                wire["model"]["occurrences"][1]["native_ref"] = json!("f3d:xref:reference#2");
                wire["native"]["f3d"]["design_component_occurrences"] = json!([]);
                wire["native"]["f3d"]["xref_references"] = json!([
                    {"id":"f3d:xref:reference#1", "relative_path":"same.f3d", "transform": at([0.0,0.0,0.0],0.0), "current_pose":{"transform":at([x/10.0,0.0,0.0],0.0)}},
                    {"id":"f3d:xref:reference#2", "relative_path":"same.f3d", "transform":at([3.0,0.0,0.0],0.0)}
                ]);
            }
            let model = Model {
                ir: crate::test_products::read(&wire).into(),
                ..model
            };
            let mut report = Report::default();
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                1,
                PartPositions::Smart,
                &mut report,
            )
            .unwrap()
            .unwrap();
            assert_eq!(
                assembly.placements[0].transform[0][3], expected,
                "{reason}: {report:?}"
            );
            let counts = report.part_positions().unwrap().1;
            assert_eq!(counts.total(), 2);
            match reason {
                "current" => assert_eq!(counts.current, 1),
                "bounds" => assert_eq!(counts.bounds, 1),
                _ => assert_eq!(counts.instances, 1),
            }
            let shown = local_assembly_with_positions(&model, PartPositions::LastShown)
                .unwrap()
                .unwrap();
            assert_eq!(shown.placements[0].transform[0][3], x);
            let first = local_assembly_with_positions(&model, PartPositions::FirstPlaced)
                .unwrap()
                .unwrap();
            assert_eq!(first.placements[0].transform[0][3], 0.0);
        }
    }

    #[test]
    fn smart_positions_admit_rigid_inserted_copies_independently_of_record_order() {
        for reversed in [false, true] {
            let model = with_components(true);
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let mut third = wire["model"]["occurrences"][1].clone();
            third["id"] = json!("f3d:model:occurrence#third");
            third["transform"] = json!(at([100.0, 0.0, 0.0], 0.0));
            wire["model"]["occurrences"]
                .as_array_mut()
                .unwrap()
                .push(third);
            let file = wire["model"]["product_definitions"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|definition| definition["id"] == "synthetic:fixture:definition#file")
                .unwrap();
            file["occurrences"]
                .as_array_mut()
                .unwrap()
                .push(json!("f3d:model:occurrence#third"));
            wire["model"]["occurrences"][0]["native_ref"] = json!("f3d:xref:reference#1");
            wire["model"]["occurrences"][1]["native_ref"] = json!("f3d:xref:reference#2");
            let mut records = vec![
                json!({"id":"f3d:xref:reference#1","relative_path":"same.f3d","current_pose":{"transform":at([1.0,0.0,0.0],0.0)}}),
                json!({"id":"f3d:xref:reference#2","relative_path":"same.f3d","current_pose":{"transform":at([4.0,0.0,0.0],0.0)}}),
            ];
            if reversed {
                records.reverse();
                wire["model"]["occurrences"]
                    .as_array_mut()
                    .unwrap()
                    .reverse();
            }
            wire["native"]["f3d"]["xref_references"] = json!(records);
            let model = Model {
                ir: crate::test_products::read(&wire).into(),
                ..model
            };
            let mut report = Report::default();
            let (assembly, _) = local_components_with_threads(
                &model,
                &BTreeMap::new(),
                1,
                crate::PartPositions::Smart,
                &mut report,
            )
            .unwrap()
            .unwrap();
            assert_eq!(
                assembly
                    .placements
                    .iter()
                    .map(|p| p.transform[0][3])
                    .collect::<Vec<_>>(),
                vec![10.0, 40.0, 100.0]
            );
            let counts = report.part_positions().unwrap().1;
            assert_eq!(counts.current, 2);
            assert_eq!(counts.first_placed, 1);
            assert_eq!(counts.instances, 0);
        }
    }

    #[test]
    fn smart_positions_reject_a_pose_that_breaks_a_touching_fixed_joint() {
        let model = with_components(true);
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut records = Vec::new();
        for (index, x) in [(0, 10.0), (1, 30.0)] {
            wire["model"]["occurrences"][index]["native_ref"] = json!(format!(
                "f3d:Design/BulkStream.dat:design-component-occurrence#{index}"
            ));
            records.push(json!({"id":format!("f3d:Design/BulkStream.dat:design-component-occurrence#{index}"),"transform":at([if index==0 {0.0}else{3.0},0.0,0.0],0.0),"current_pose":{"transform":at([x/10.0,0.0,0.0],0.0)}}));
        }
        wire["native"]["f3d"]["design_component_occurrences"] = json!(records);
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let model = with_joints(
            model,
            json!([joint(
                1,
                json!({"kind":"fixed"}),
                connector_at(0, &[], at([30.0, 0.0, 0.0], 0.0)),
                connector_at(1, &[], facing(IDENTITY))
            )]),
        );
        let mut report = Report::default();
        let (assembly, _) = local_components_with_threads(
            &model,
            &BTreeMap::new(),
            1,
            crate::PartPositions::Smart,
            &mut report,
        )
        .unwrap()
        .unwrap();
        assert_eq!(assembly.placements[0].transform[0][3], 0.0);
        assert!(report.part_positions().unwrap().1.joints > 0);
    }

    /// `model` with these saved-scene displayed poses (occurrence key, x in mm).
    fn with_displayed(model: &Model, poses: &[(u32, f64)]) -> Model {
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["native"]["f3d"]["display_poses"] = json!(poses
            .iter()
            .map(|(key, x)| json!({
                "id": format!("f3d:scene:display-pose#{key}"), "stream": "world", "byte_offset": 0,
                "path": [1, key], "binding": {"state": "bound", "occurrence": format!("f3d:model:occurrence#{key}")},
                "transform": [[1,0,0,x],[0,1,0,0],[0,0,1,0],[0,0,0,1]]
            }))
            .collect::<Vec<_>>());
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..model.clone()
        }
    }

    /// Two frames, each holding two blocks, so the frame component can be shared.
    fn two_frames() -> Model {
        nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "block", inside(0), 0.0),
                placed(2, "block", inside(0), 30.0),
                placed(3, "frame", root(), 300.0),
                placed(4, "block", inside(3), 0.0),
                placed(5, "block", inside(3), 30.0),
            ])),
        )
    }

    /// One block beside a frame at 100 mm, the block stating no transform of its own.
    fn block_without_transform() -> Model {
        let mut block = placed(1, "block", root(), 0.0);
        block.as_object_mut().unwrap().remove("transform");
        nested(
            false,
            Some(json!([placed(0, "frame", root(), 100.0), block])),
        )
    }

    fn placed_x(model: &Model) -> (Vec<f64>, Vec<String>) {
        let (assembly, _) = local_components_with(model, &BTreeMap::new())
            .unwrap()
            .unwrap();
        (
            assembly
                .placements
                .iter()
                .map(|placement| placement.transform[0][3])
                .collect(),
            assembly
                .left_out
                .iter()
                .map(|left| left.reason.clone())
                .collect(),
        )
    }

    #[test]
    fn a_displayed_pose_places_an_occurrence() {
        let model = with_displayed(&block_without_transform(), &[(1, 40.0)]);
        assert_eq!(placed_x(&model), (vec![100.0, 40.0], vec![]));
    }

    #[test]
    fn an_occurrence_with_no_displayed_pose_uses_its_own_transform() {
        let model = with_displayed(&two_frames(), &[(0, 100.0)]);
        let (x, left_out) = placed_x(&model);
        assert_eq!(x, [100.0, 300.0]);
        assert!(left_out.is_empty());
    }

    #[test]
    fn an_occurrence_with_neither_pose_nor_transform_is_refused_with_a_reason() {
        let (x, left_out) = placed_x(&block_without_transform());
        assert_eq!(x, [100.0]);
        assert_eq!(left_out.len(), 1);
        assert!(left_out[0].contains("states no placement"));
    }

    #[test]
    fn a_refused_placement_does_not_hide_an_independent_unplaced_body() {
        let model = block_without_transform();
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut orphan = wire["geometry"]["bodies"][0].clone();
        orphan["id"] = json!("synthetic:test:body#orphan");
        wire["geometry"]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(orphan);
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":"synthetic:test:component#orphan","kind":"part",
                "bodies":["synthetic:test:body#orphan"],"bom_properties":{},
                "storage":{"kind":"embedded"},"occurrences":[],"instance_bodies":[]
            }));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let (x, left_out) = placed_x(&model);
        assert_eq!(x, [100.0]);
        assert_eq!(left_out.len(), 2);
        assert_eq!(
            left_out
                .iter()
                .filter(|reason| reason.contains("states no placement"))
                .count(),
            1
        );
        assert_eq!(
            left_out
                .iter()
                .filter(|reason| reason.contains("no written occurrence"))
                .count(),
            1
        );
    }

    #[test]
    fn displayed_poses_that_keep_the_relative_placement_keep_a_shared_component_shared() {
        use crate::PartPositions::{FirstPlaced, LastShown, Smart};
        let model = two_frames();
        let first = local_assembly_with_positions(&model, FirstPlaced)
            .unwrap()
            .unwrap();
        // Scene matrices are float32: each instance carries its own rounding.
        let same = with_displayed(
            &model,
            &[
                (0, 100.0002),
                (1, 100.0001),
                (2, 129.9998),
                (3, 300.0003),
                (4, 299.9999),
                (5, 330.0002),
            ],
        );
        for mode in [Smart, LastShown] {
            let shown = local_assembly_with_positions(&same, mode).unwrap().unwrap();
            assert_eq!(shown.parts.len(), first.parts.len(), "{mode:?}");
            assert_eq!(shown.placements.len(), first.placements.len(), "{mode:?}");
        }
        // A block that really sits elsewhere in one instance needs its own copy.
        let differs = with_displayed(
            &model,
            &[
                (0, 100.0),
                (1, 100.0),
                (2, 130.0),
                (3, 300.0),
                (4, 300.0),
                (5, 336.0),
            ],
        );
        let shown = local_assembly_with_positions(&differs, LastShown)
            .unwrap()
            .unwrap();
        assert!(shown.parts.len() > first.parts.len());
    }

    #[test]
    fn a_displayed_holder_that_carries_a_body_outside_the_extent_keeps_its_first_placement() {
        use crate::PartPositions::{FirstPlaced, LastShown, Smart};
        // Only the holder is displayed; its blocks follow it, 4900 mm outside the model.
        let far = with_displayed(&two_frames(), &[(0, 5000.0)]);
        let moved = local_assembly_with_positions(&far, LastShown)
            .unwrap()
            .unwrap();
        assert!(near(
            &world_at(&moved, &[0, 0]).unwrap(),
            &at([5000.0, 0.0, 0.0], 0.0)
        ));
        let mut report = Report::default();
        let (kept, _) =
            local_components_with_threads(&far, &BTreeMap::new(), 1, Smart, &mut report)
                .unwrap()
                .unwrap();
        let first = local_assembly_with_positions(&far, FirstPlaced)
            .unwrap()
            .unwrap();
        for path in [vec![0], vec![0, 0], vec![0, 1], vec![1, 1]] {
            assert!(
                near(
                    &world_at(&kept, &path).unwrap(),
                    &world_at(&first, &path).unwrap()
                ),
                "{path:?}"
            );
        }
        let counts = report.part_positions().unwrap().1;
        assert_eq!((counts.displayed, counts.bounds), (0, 1), "{counts:?}");
        assert_eq!(counts.total(), 6);
        // A part with a pose of its own far outside the model takes its displayed holder
        // back to the first placement too, along with the parts below it.
        let apart = with_displayed(&two_frames(), &[(0, 100.0), (1, 5000.0), (2, 130.0)]);
        let (kept, _) = local_components_with_threads(
            &apart,
            &BTreeMap::new(),
            1,
            Smart,
            &mut Report::default(),
        )
        .unwrap()
        .unwrap();
        for path in [vec![0], vec![0, 0], vec![0, 1]] {
            assert!(
                near(
                    &world_at(&kept, &path).unwrap(),
                    &world_at(&first, &path).unwrap()
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_conflicting_holder_keeps_its_first_placement_inside_a_holder_that_moves() {
        use crate::PartPositions::{FirstPlaced, LastShown, Smart};
        let model = nested(
            false,
            Some(json!([
                placed(0, "frame", root(), 100.0),
                placed(1, "frame", inside(0), 0.0),
                placed(2, "block", inside(1), 0.0),
                placed(3, "block", inside(1), 30.0),
                placed(4, "block", inside(0), 60.0),
            ])),
        );
        // Blocks 2 and 3 ask for frame worlds 100 and 130, which disagree, and the outer
        // frame is shown 1 mm along.
        let shown = with_displayed(&model, &[(0, 101.0), (2, 100.0), (3, 160.0)]);
        let first = local_assembly_with_positions(&shown, FirstPlaced)
            .unwrap()
            .unwrap();
        for mode in [Smart, LastShown] {
            let mut report = Report::default();
            let (placed, _) =
                local_components_with_threads(&shown, &BTreeMap::new(), 1, mode, &mut report)
                    .unwrap()
                    .unwrap();
            assert!(near(
                &world_at(&placed, &[0]).unwrap(),
                &at([101.0, 0.0, 0.0], 0.0)
            ));
            // The conflicted holder stays where it was first placed, not 1 mm along.
            assert!(
                near(
                    &world_at(&placed, &[0, 0]).unwrap(),
                    &world_at(&first, &[0, 0]).unwrap()
                ),
                "{mode:?}"
            );
            assert_eq!(report.part_positions().unwrap().1.holder_conflicts, 1);
        }
    }
}
