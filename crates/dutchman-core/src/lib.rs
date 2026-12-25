//! Format-neutral conversion core for Dutchman.
//!
//! A conversion is a cadmpeg decode (native file → [`Model`], cadmpeg's neutral CADIR)
//! followed by a [`Writer`] ([`Model`] → target format). The writer never sees the native
//! file and the decoder never sees the target; the [`Report`] carries everything that could
//! not be carried across. See `docs/ARCHITECTURE.md`.

#[cfg(test)]
extern crate self as dutchman_core;

pub use dutchman_launcher::{background_command, background_command_with_flags};

pub mod activity;
mod after_state;
pub use after_state::state_after;
mod alibre_companions;
mod assembly;
/// The file name of a bulk export's manifest.
pub const EXPORT_MANIFEST: &str = export_folder::MANIFEST;
mod cam_note;
pub mod camtools;
mod companion;
pub mod contents;
mod decode;
#[doc(hidden)]
pub use decode::check_design;
pub use decode::{body_owners, mesh_only_refusal, omit_bodies, recovery_body_owners};
#[cfg(any(feature = "onshape", feature = "design-port-tests"))]
#[doc(hidden)]
pub use decode::{read_onshape_codec, read_onshape_in_tree};
pub mod design_history;
pub mod drawing;
mod edge_gaps;
mod edge_repair;
pub use edge_gaps::EdgeGap;
mod error;
pub mod estimate;
mod export_folder;
mod format;
mod freecad_losses;
mod fusion_archive;
mod hidden;
mod input_edges;

#[doc(hidden)]
pub use input_edges::{resolved_blend_input, BlendStates, FeatureOrder};
#[allow(dead_code)] // Internal port boundary; converters retain their existing readers.
mod ir_read;
mod ir_retain;
pub mod ir_wire;
mod joints;
mod locate;
mod memory;
mod model_ir;
pub mod module;
pub mod module_host;
pub mod module_package;
mod module_process;
mod names;
#[cfg(feature = "onshape")]
mod onshape;
pub mod openscad;
pub mod package;
pub mod parallel;
mod part_positions;
pub mod parts;
pub mod placement;
mod plain_notes;
pub mod preflight;
mod preview;
pub use preview::{Preview, PREVIEW_CORNER_MM};
mod progress;
pub mod progress_words;
mod refusal;
pub mod safe_output;
pub mod source;
mod source_errors;
mod source_shape;
mod source_version;
pub mod state_parts;
#[cfg(test)]
mod test_products;
pub mod time;
mod up_axis;
mod zip_limits;
pub use module::{BoardBodies, BoardMask, CopperLayers};
pub use part_positions::{PartPositionCounts, PartPositions, PlacementAssumption};
pub use refusal::{
    classify as classify_refusal, clean as clean_refusal, Refusal,
    GENERIC_CATEGORY as GENERIC_REFUSAL,
};
pub use up_axis::{Orientation, SourceUpAxis, UpAxisFinding, UpAxisOrigin, UpAxisReport};
mod report;
pub mod repro;

use std::path::Path;

pub use assembly::{
    frame_aligned, local_assembly, local_assembly_with_positions, nothing_placed, offset_aligned,
    unclaimed_steps, Assembly, Joint, JointNote, LeftOut, LinkedBody, LinkedCopy, MirrorPlane,
    Motion, Parts, Placement, UnclaimedStep, MAX_DEPTH, MAX_PARTS, MAX_PLACEMENTS,
};
pub use error::{CheckFacts, Error, FILE_DID_NOT_CONVERT, RELEASES};
pub use format::Format;
pub use locate::{PartSearch, MAX_SEARCHED};
pub use memory::available_memory;
pub use model_ir::{FeatureRows, History, ModelIr, SKETCH_ARENAS};
pub use progress::{
    elapsed, FeatureGuard, FeatureStep, MeasureGuard, MemberEvent, MemberObserver, Progress,
    ProgressEvent, RunningStep, StepGuard, StepKind,
};

/// The key of [`Model::configuration_geometry`] that holds a part's design with the steps other
/// components hold that change only its bodies. A writer uses it only when its replay matches
/// the stored bodies; the model's own design does not hold them.
pub const WITH_VISITING_STEPS: &str = "dutchman:with-visiting-steps";

/// The neutral model every conversion passes through.
#[derive(Clone, Debug)]
pub struct Model {
    /// The design as cadmpeg's CADIR: exact B-rep, feature history and product structure, in
    /// millimeters and radians, with the history rows projected from it.
    pub ir: ModelIr,
    /// Where each entity came from in the source file, when the decoder recorded it. Writers
    /// that restate geometry through cadmpeg's encoders pass it on.
    pub fidelity: Option<cadmpeg_ir::SourceFidelity>,
    /// The design's name, taken from the input file's name.
    pub name: String,
    /// The input file's name (without its folder), when the model was read from a file.
    pub source_file: Option<String>,
    /// For an assembly: its parts, read from their own files, and where each is placed.
    pub assembly: Option<Assembly>,
    /// The unchanged STEP input, or a Part Studio export retained as a source asset by the codec: writers
    /// hand it on as it is instead of restating the decoded model as STEP.
    pub source_step: Option<String>,
    /// Whether a writer puts the part's solids in one body. A circuit board's overlay is one
    /// closed solid per area, and its plating one per plated hole: each is one thing to the
    /// person, so SolidCraft holds each as one body of several pieces, not a body per piece.
    pub merge_bodies: bool,
    /// For an OpenSCAD script: the evaluated design (parameters, solids, losses). Such a model
    /// has no cadmpeg geometry, and a writer builds its own history from this instead.
    pub openscad: Option<std::sync::Arc<solidcraft_scad::ir::Document>>,
    /// Resolved configuration geometry retained before selecting the saved state.
    pub configuration_geometry:
        std::collections::BTreeMap<String, std::sync::Arc<cadmpeg_ir::CadIr>>,
    /// The measures of the part's display mesh, taken before the mesh was released; see
    /// [`Model::display_preview`].
    pub preview: Option<Preview>,
    /// The body each part copy whose own body the file doesn't store starts from, by the
    /// copy's feature id: read from the file it is linked to.
    pub linked_copies: std::collections::BTreeMap<String, LinkedCopy>,
}

impl Model {
    /// Classifies an assignment no placed component retained, using decoded identities.
    pub fn unplaced_appearance_cause(
        &self,
        binding: &cadmpeg_ir::appearance::AppearanceBinding,
    ) -> AppearanceLoss {
        use cadmpeg_ir::appearance::AppearanceTarget;
        if binding.target.path.is_some() || binding.target.state.is_some() {
            return AppearanceLoss::Other;
        }
        match &binding.target.entity {
            AppearanceTarget::Body(id) => {
                match self.ir.geometry.bodies.iter().find(|b| b.id == *id) {
                    None => AppearanceLoss::TargetAbsent,
                    Some(body) if body.kind == cadmpeg_ir::topology::BodyKind::Wire => {
                        AppearanceLoss::Wire
                    }
                    Some(_) => AppearanceLoss::Other,
                }
            }
            AppearanceTarget::Face(id) if !self.ir.geometry.faces.iter().any(|f| f.id == *id) => {
                AppearanceLoss::TargetAbsent
            }
            AppearanceTarget::Edge(id)
                if self
                    .ir
                    .geometry
                    .shells
                    .iter()
                    .any(|s| s.wire_edges().any(|edge| edge == id)) =>
            {
                AppearanceLoss::Wire
            }
            _ => AppearanceLoss::Other,
        }
    }

    /// Explains an assignment that no placed component retained. Body and face
    /// identities are checked exactly, without conflating different instances.
    pub fn unplaced_appearance_binding(
        &self,
        binding: &cadmpeg_ir::appearance::AppearanceBinding,
    ) -> String {
        use cadmpeg_ir::appearance::AppearanceTarget;
        let scope = if binding.target.state.is_some() {
            Some("appearance bindings for an evaluation state are not supported yet")
        } else if binding.target.path.is_some() {
            Some("appearance bindings for one placed instance are not supported yet")
        } else {
            None
        };
        if let Some(reason) = scope {
            return format!("Appearance binding {} is left out: {reason}", binding.id);
        }
        let (kind, id, exists) = match &binding.target.entity {
            AppearanceTarget::Body(id) => (
                "body",
                id.as_str(),
                self.ir.geometry.bodies.iter().any(|body| body.id == *id),
            ),
            AppearanceTarget::Face(id) => (
                "face",
                id.as_str(),
                self.ir.geometry.faces.iter().any(|face| face.id == *id),
            ),
            _ => {
                return format!(
                    "Appearance binding {} is left out: its target has no placed component geometry",
                    binding.id
                );
            }
        };
        let reason = if exists {
            "its target exists in the decoded model but has no placed component geometry"
        } else {
            "its target is absent from the decoded model"
        };
        format!(
            "Appearance binding {} to {kind} {id} is left out: {reason}",
            binding.id
        )
    }
}
pub use plain_notes::{plain_view, row_for, PlainNote, PlainView, Shown, PLAIN_NOTES};
pub use report::{
    AppearanceLoss, Area, BoardInput, Check, Completeness, FeatureOutcome, FeatureOutput,
    FeatureStatus, Inferred, InferredAgainst, InferredSelection, LeftOutGroup, Loss, MissingBody,
    MissingGeometry, MissingReason, Mode, Outcome, OutputMatch, PartHistory, PreviewArea,
    PreviewSize, Report, RestImported, Severity, Size, SourceError, Stage, VolumeDifference,
    HISTORY_CUT,
};
pub use source_shape::{ShapeSource, SourceShape, SourceSolid};

/// Whether a source-native CADIR operation identifies a construction binder. Keep native
/// type recognition in the core, so writers need only handle the neutral helper role.
pub fn is_native_binder(kind: &str) -> bool {
    matches!(
        kind,
        "PartDesign::SubShapeBinder"
            | "PartDesign::ShapeBinder"
            | "fcstd:PartDesign::SubShapeBinder"
            | "fcstd:PartDesign::ShapeBinder"
    )
}

/// Whether a source-native CADIR operation is a coordinate frame the source keeps only as
/// construction references and expressions (a Fusion Coordinate System whose solved frame
/// cadmpeg does not state, or a Fusion joint origin). It builds no geometry; like a binder
/// it is a helper.
pub fn is_native_coordinate_system(kind: &str) -> bool {
    matches!(kind, "CoordinateSystem" | "JointOrigin")
}

/// Whether a source-native CADIR operation creates, places, joins or displays component
/// occurrences only (a Fusion grounding, a cut or copied occurrence). It leaves the shape of
/// every body as it was.
pub fn is_native_occurrence_item(kind: &str) -> bool {
    design_history::states::measures::OCCURRENCE_ITEMS.contains(&kind)
}

/// The native kinds of a Fusion step that makes or changes mesh bodies only.
const MESH_ITEMS: [&str; 6] = [
    "f3d:Mesh",
    "f3d:MeshReduce",
    "f3d:MeshRepair",
    "f3d:MeshRemesh",
    "f3d:MeshSmooth",
    "f3d:MeshReverseNormals",
];

/// Whether an operation, as the document states it, makes or changes mesh bodies only: it leaves
/// every solid as it was. A conversion makes a solid of a mesh, and is no such step.
pub(crate) fn only_meshes(operation: &serde_json::Value) -> bool {
    let text = |path: &str| operation.pointer(path).and_then(serde_json::Value::as_str);
    match text("/kind") {
        Some("native") => text("/value/kind").is_some_and(|kind| MESH_ITEMS.contains(&kind)),
        Some("mesh") => matches!(
            text("/value/kind/kind"),
            Some(
                "reduce"
                    | "repair"
                    | "remesh"
                    | "smooth"
                    | "reverse_normals"
                    | "combine"
                    | "plane_cut"
                    | "remove"
            )
        ),
        _ => false,
    }
}

/// The largest input file Dutchman will open, in bytes. Native CAD files beyond this are
/// rejected up front rather than read into memory.
pub const MAX_INPUT_BYTES: u64 = 1 << 30;

/// Encodes the neutral [`Model`] into a target format. This is the plugin seam: a target
/// (SolidCraft today) implements it and depends on nothing else in Dutchman.
pub trait Writer {
    /// Additional portable files needed by an encoded design, written beside its output.
    /// The default writer produces one self-contained file.
    fn companion_files(&self, _encoded: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Error> {
        Ok(Vec::new())
    }

    /// Writes with local running-step progress when a frontend requests it.
    fn write_with_progress(
        &self,
        model: &Model,
        out: &mut dyn std::io::Write,
        report: &mut Report,
        _progress: Option<&Progress<'_>>,
    ) -> Result<(), Error> {
        self.write(model, out, report)
    }

    /// The file extension this writer produces, without the dot.
    fn extension(&self) -> &'static str;

    /// Whether this writer accepts an output suffix, including legacy names.
    fn accepts_extension(&self, extension: &str) -> bool {
        extension.eq_ignore_ascii_case(self.extension())
    }

    /// Writes `model` to `out`, recording anything it drops in `report`.
    fn write(
        &self,
        model: &Model,
        out: &mut dyn std::io::Write,
        report: &mut Report,
    ) -> Result<(), Error>;
}

/// Decodes the file at `input` (already identified as `format`) into the neutral model,
/// recording anything dropped in `report`.
pub fn read(format: Format, input: &Path, report: &mut Report) -> Result<Model, Error> {
    read_in(format, input, &PartSearch::default(), report)
}

/// Resolves an assembly's file references without reading its parts.
/// Uses the same guarded decoder and part search as conversion.
pub fn assembly_references(
    input: &Path,
    search: &PartSearch,
) -> Result<Vec<std::path::PathBuf>, Error> {
    // A Fusion assembly from a bulk export: the designs it inserts that conversion will place,
    // that is, the ones an insertion of the file matches and that can be read. A design the
    // manifest lists that nothing matches, or that cannot be read, is not placed inside the
    // assembly, so it stays a result of its own.
    if Format::from_path(input) == Some(Format::FusionArchive) {
        // Only an assembly the manifest lists designs for is read.
        let lists = export_folder::inserted(input, search.project.as_deref())
            .and_then(Result::ok)
            .is_some_and(|inserted| !inserted.references.is_empty());
        if !lists {
            return Ok(Vec::new());
        }
        let decode = |format: Format, path: &Path, report: &mut Report| {
            decode_file(
                format,
                path,
                report,
                None,
                search.copper,
                search.board_bodies,
                search.board_mask,
                search.board_variant.as_deref(),
                search.models_dir.as_deref(),
                &search.layers,
            )
        };
        let Ok(model) = decode(Format::FusionArchive, input, &mut Report::default()) else {
            return Ok(Vec::new());
        };
        return Ok(assembly::placed_files(
            &model,
            input,
            search.project.as_deref(),
            &decode,
        ));
    }
    // A rebuilt .f3z carries the designs its manifest entry lists inside it.
    if Format::from_path(input) == Some(Format::FusionMultiDocument) {
        return Ok(export_folder::inserted(input, search.project.as_deref())
            .and_then(Result::ok)
            .map(|inserted| inserted.references.into_iter().map(|r| r.file).collect())
            .unwrap_or_default());
    }
    let format = Format::from_path(input).ok_or_else(|| Error::UnknownFormat {
        path: input.to_path_buf(),
    })?;
    // The codec reads an Alibre assembly's components itself; they are listed so a diagnostic
    // bundle carries the files the conversion read.
    if format == Format::AlibreAssembly && format.can_convert() {
        let model = decode_file(
            format,
            input,
            &mut Report::default(),
            None,
            search.copper,
            search.board_bodies,
            search.board_mask,
            search.board_variant.as_deref(),
            search.models_dir.as_deref(),
            &search.layers,
        )?;
        return Ok(alibre_companions::component_files(input, &model));
    }
    if !format.is_assembly() || !format.can_convert() {
        return Ok(Vec::new());
    }
    let model = decode_file(
        format,
        input,
        &mut Report::default(),
        None,
        search.copper,
        search.board_bodies,
        search.board_mask,
        search.board_variant.as_deref(),
        search.models_dir.as_deref(),
        &search.layers,
    )?;
    let value = assembly::products::occurrences(&model.ir.model).map_err(Error::Assembly)?;
    let finder = locate::Finder::new(search);
    let folder = assembly::input_folder(input);
    let mut references: std::collections::BTreeSet<_> = value
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_PLACEMENTS)
        // SolidWorks keeps external references below local assembly holders. Inventor
        // reads nested placements from each sub-assembly's own file instead.
        .filter(|row| {
            format == Format::SolidWorksAssembly
                || row
                    .pointer("/parent/kind")
                    .and_then(serde_json::Value::as_str)
                    == Some("root")
        })
        .filter_map(|row| {
            row.pointer("/prototype/document/path")
                .and_then(serde_json::Value::as_str)
        })
        .filter(|stored| {
            let name = stored.rsplit(['/', '\\']).next().unwrap_or_default();
            matches!(
                Format::from_path(Path::new(name)),
                Some(
                    Format::InventorPart
                        | Format::InventorAssembly
                        | Format::SolidWorksPart
                        | Format::SolidWorksAssembly
                )
            )
        })
        .filter_map(|stored| {
            let found = if format == Format::SolidWorksAssembly {
                finder.sibling_first(stored, folder)
            } else {
                finder.locate(stored, folder)
            };
            found.ok().map(|found| found.path)
        })
        .collect();
    if format == Format::SolidWorksAssembly {
        // Local sub-assembly holders retain the source document's stem rather than an
        // external path. Match their neutral source names to assembly files too, so a
        // saved copy of a placed sub-assembly is not converted again as a project root.
        let definitions: std::collections::BTreeMap<_, _> = model
            .ir
            .model
            .product_definitions
            .iter()
            .map(|definition| (definition.id.as_str(), definition))
            .collect();
        for row in value.as_array().into_iter().flatten().take(MAX_PLACEMENTS) {
            // The document root is a definition the file itself holds, placed by a
            // synthetic row. Its name is the input's own, so it is not a reference.
            // Its direct children can themselves be saved local sub-assemblies.
            if row
                .get("file_root_component")
                .and_then(serde_json::Value::as_bool)
                == Some(true)
            {
                continue;
            }
            let definition = row
                .pointer("/prototype/definition")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| definitions.get(id))
                .filter(|definition| definition.bodies.is_empty());
            let Some(name) = definition.and_then(|definition| definition.source_name.as_deref())
            else {
                continue;
            };
            if let Ok(found) = finder.sibling_first(&format!("{name}.sldasm"), folder) {
                references.insert(found.path);
            }
        }
    }
    Ok(references.into_iter().collect())
}

/// Reads the full drawing graph without requiring a 3D body or filtering hidden bodies.
pub fn read_drawings(input: &Path, report: &mut Report) -> Result<Model, Error> {
    let format = Format::from_path(input).ok_or_else(|| Error::UnknownFormat {
        path: input.to_path_buf(),
    })?;
    if !format.can_convert() || format.is_drawing() {
        return Err(Error::NotSupportedYet { format });
    }
    check_input(input)?;
    let bytes = std::fs::read(input).map_err(|source| Error::Io {
        path: input.to_path_buf(),
        source,
    })?;
    decode::drawings(format, input, &bytes, report)
}

/// [`read`], finding the files an assembly places as `search` says, when they are not at
/// their stored paths.
pub fn read_in(
    format: Format,
    input: &Path,
    search: &PartSearch,
    report: &mut Report,
) -> Result<Model, Error> {
    read_with_progress(format, input, search, report, None)
}

/// Reads with coarse progress, including each separate assembly part file.
pub fn read_with_progress(
    format: Format,
    input: &Path,
    search: &PartSearch,
    report: &mut Report,
    progress: Option<&Progress<'_>>,
) -> Result<Model, Error> {
    if !format.is_assembly() && format != Format::FusionMultiDocument {
        if let Some(progress) = progress {
            progress.designs_total(1);
        }
    }
    let read = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let finder = locate::Finder::new(search);
    let decode_design =
        |format: Format, path: &Path, report: &mut Report| -> Result<Model, Error> {
            let model = decode_file(
                format,
                path,
                report,
                progress,
                search.copper,
                search.board_bodies,
                search.board_mask,
                search.board_variant.as_deref(),
                search.models_dir.as_deref(),
                &search.layers,
            )?;
            source_version::record(report, path, input, &model.ir.native);
            // The codec owns Fusion archive members; do not count the whole archive as one.
            if format != Format::FusionMultiDocument {
                if let Some(progress) = progress {
                    let first = read.lock().is_ok_and(|mut read| {
                        read.insert(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
                    });
                    if first {
                        progress.design_read();
                    }
                    if format.is_assembly() {
                        progress.stage(Stage::Input);
                    }
                }
            }
            Ok(model)
        };
    let mut model = assembly::read(
        format,
        input,
        report,
        &decode_design,
        &finder,
        &mut Vec::new(),
    )?;
    for path in finder.paths() {
        names::saw_stored(&path, report);
    }
    if let Some(searched) = finder.searched_note() {
        report.push_at(Stage::Input, Severity::Info, "parts search", searched);
    }
    // A Fusion assembly from a bulk export: the designs it inserts are in the export folder.
    let inserted = if format == Format::FusionArchive {
        if let (Some(progress), Some(Ok(listing))) = (
            progress,
            export_folder::inserted(input, search.project.as_deref()),
        ) {
            progress.designs_total(1 + listing.references.len() as u64);
        }
        assembly::resolve_inserted(
            &model,
            input,
            search.project.as_deref(),
            report,
            &decode_design,
            &finder,
            &mut Vec::new(),
        )
    } else {
        assembly::ExternalParts::new()
    };
    local_components_with(
        &mut model,
        &inserted,
        finder.threads,
        search.part_positions,
        report,
    );
    report.note_part_positions(search.part_positions);
    if matches!(format, Format::FusionArchive | Format::FusionMultiDocument) {
        record_up_axis(&model, input, search, report);
    } else {
        record_format_up_axis(format, &model, report);
    }
    Ok(model)
}

/// Records the up axis of a SolidWorks file, which its own model settles. Every way to read a
/// file calls this, so an automatic orientation is the same for all of them.
fn record_format_up_axis(format: Format, model: &Model, report: &mut Report) {
    if matches!(format, Format::SolidWorksPart | Format::SolidWorksAssembly) {
        report.record_up_axis(up_axis::for_format(format, up_axis::from_file(model)), None);
    }
}

/// Records the up axis the export folder states for the Fusion design at `input`. An assembly
/// is one frame: its root design's axis counts, and a design it inserts that states another
/// is named.
fn record_up_axis(model: &Model, input: &Path, search: &PartSearch, report: &mut Report) {
    let top = search.project.as_deref();
    let root = up_axis::resolve(
        up_axis::from_file(model),
        export_folder::up_axis(input, top),
    );
    let mut differing: Vec<String> = Vec::new();
    if let Some(Ok(listing)) = export_folder::inserted(input, top) {
        for reference in &listing.references {
            let part = export_folder::up_axis(&reference.file, top);
            if part.axis != SourceUpAxis::Unknown && part.axis != root.axis {
                let name = reference
                    .file
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                differing.push(format!("{name} is {}-up", part.axis.name().to_uppercase()));
            }
        }
    }
    let disagreement = (!differing.is_empty()).then(|| {
        let shown: Vec<&str> = differing.iter().take(5).map(String::as_str).collect();
        format!(
            "inserted designs state another up axis than the root design ({}{}); the root's \
             axis ({}) applies to the whole assembly",
            shown.join("; "),
            if differing.len() > shown.len() {
                "; ..."
            } else {
                ""
            },
            root.axis.name()
        )
    });
    report.record_up_axis(root, disagreement);
}

/// Gathers the components a single file places itself into `model.assembly`, and records the
/// assembly's completeness.
fn local_components(
    model: &mut Model,
    threads: usize,
    positions: PartPositions,
    report: &mut Report,
) {
    local_components_with(
        model,
        &assembly::ExternalParts::new(),
        threads,
        positions,
        report,
    );
}

/// [`local_components`], with the inserted designs read from a bulk export's folder, by the
/// id of the insertion they fill.
fn local_components_with(
    model: &mut Model,
    inserted: &assembly::ExternalParts,
    threads: usize,
    positions: PartPositions,
    report: &mut Report,
) {
    if model.assembly.is_none() {
        match assembly::local(model, inserted, threads, positions, report) {
            assembly::Components::None => {}
            // The writer reports the assembly's joint notes: what it leaves out depends on
            // what it can build.
            // A STEP file's own product structure around one part placed once is no assembly to
            // build: the file goes to SolidCraft as it is.
            assembly::Components::Assembly(components)
                if model.source_step.is_some()
                    && components.parts.len() == 1
                    && components.placements.len() == 1
                    && components.joints.is_empty()
                    && components.left_out.is_empty() => {}
            assembly::Components::Assembly(components) => {
                model.assembly = Some(*components);
            }
            assembly::Components::Unplaceable(reason) => report.push(
                Severity::Degraded,
                "components",
                format!(
                    "the design places components, but {reason}; it converts as stored, so \
                     placements beyond the stored geometry are not shown"
                ),
            ),
        }
    }
    if let Some(assembly) = &model.assembly {
        report.set_completeness(assembly.completeness());
    } else if let Some(completeness) = assembly::flattened_completeness(model, report) {
        report.set_completeness(completeness);
    }
    let missing = missing_linked_components(model, inserted);
    let fusion_f3d = model
        .source_file
        .as_deref()
        .and_then(|file| Path::new(file).extension())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("f3d"));
    if fusion_f3d {
        report.record_missing_inserted_designs(&missing);
    } else {
        report.record_missing_links(&missing);
    }
}

/// Occurrences whose design is a linked document the file doesn't contain: the reader states
/// their prototype as unresolved, or refers to an empty definition that is unresolved or, in a
/// Fusion design, stored in a document that was not read. Their placement plays no part.
fn missing_linked_components(model: &Model, inserted: &assembly::ExternalParts) -> Vec<String> {
    let (Ok(definitions), Ok(occurrences)) = (
        serde_json::to_value(&model.ir.model.product_definitions),
        serde_json::to_value(&model.ir.model.occurrences),
    ) else {
        return Vec::new();
    };
    missing_linked_component_names(&definitions, &occurrences, inserted)
}

fn missing_linked_component_names(
    definitions: &serde_json::Value,
    occurrences: &serde_json::Value,
    inserted: &assembly::ExternalParts,
) -> Vec<String> {
    // The placeholder is either a definition with no bodies and no children, or no definition
    // at all (readers that name the unresolved prototype without stating it).
    let definitions: std::collections::HashMap<&str, &serde_json::Value> = definitions
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let empty = |id: &str| {
        definitions.get(id).is_none_or(|row| {
            ["bodies", "occurrences"].iter().all(|key| {
                row.get(*key)
                    .and_then(serde_json::Value::as_array)
                    .is_none_or(Vec::is_empty)
            })
        })
    };
    let unread = |id: &str| {
        id.starts_with("f3d:")
            && definitions.get(id).is_some_and(|row| {
                row.pointer("/storage/kind")
                    .and_then(serde_json::Value::as_str)
                    == Some("external")
            })
    };
    occurrences
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            // An insertion the export folder filled is placed, or left out with its own reason.
            !row.get("id")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|id| inserted.contains_key(id))
        })
        .filter_map(|row| {
            // Definition-owned products name the prototype directly by id. Keep the older
            // tagged forms too; an unresolved suffix alone must not hide stored geometry.
            let unresolved = row
                .pointer("/prototype/kind")
                .and_then(serde_json::Value::as_str)
                == Some("unresolved")
                || row
                    .get("prototype")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| {
                        row.pointer("/prototype/definition")
                            .and_then(serde_json::Value::as_str)
                    })
                    .is_some_and(|definition| {
                        (definition.ends_with("/unresolved") || unread(definition))
                            && empty(definition)
                    });
            unresolved.then(|| {
                row.get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            })
        })
        .collect()
}

/// The part of `model` holding only `bodies` (CADIR body ids) and what they are made of, named
/// `name`; why it cannot stand alone, else.
pub fn with_bodies(model: &Model, bodies: &[&str], name: String) -> Result<Model, String> {
    let document = crate::ir_wire::model_to_value(&model.ir).map_err(|err| err.to_string())?;
    assembly::geometry_only(model, &document, bodies, name)
}

/// Reads a design from its contents alone, without the file system: for a sandboxed
/// importer (such as a SolidCraft plugin) that is handed a file's bytes and nothing else.
/// `name` is the file's name; only its stem and extension are used. Parts an assembly keeps in
/// other files are not read: only what the file itself holds converts.
pub fn read_bytes(
    format: Format,
    name: &Path,
    bytes: &[u8],
    report: &mut Report,
) -> Result<Model, Error> {
    if !format.can_convert() {
        return Err(Error::NotSupportedYet { format });
    }
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(Error::TooLarge {
            path: name.to_path_buf(),
            bytes: bytes.len() as u64,
            limit: MAX_INPUT_BYTES,
        });
    }
    report.saw(&name.display().to_string());
    names::saw_stored(&name.display().to_string(), report);
    let mut model = decode_bytes(format, name, bytes, report, None)?;
    local_components(&mut model, 1, PartPositions::Smart, report);
    report.note_part_positions(PartPositions::Smart);
    record_format_up_axis(format, &model, report);
    Ok(model)
}

/// Decodes one file, without reading the parts an assembly places.
#[allow(clippy::too_many_arguments)]
fn decode_file(
    format: Format,
    input: &Path,
    report: &mut Report,
    progress: Option<&Progress<'_>>,
    copper: module::CopperLayers,
    bodies: module::BoardBodies,
    mask: module::BoardMask,
    variant: Option<&str>,
    models_dir: Option<&Path>,
    layers: &[module::LayerMapping],
) -> Result<Model, Error> {
    if !format.can_convert() {
        return Err(Error::NotSupportedYet { format });
    }
    if let Some(progress) = progress {
        progress.stage(Stage::Input);
    }
    if format.needs_module() {
        names::saw_path(input, report);
        check_input(input)?;
        if let Some(progress) = progress {
            progress.stage(Stage::Decode);
        }
        let program = module::select(
            dutchman_launcher::module_candidates(module::ELECTRONICS),
            report,
        )
        .ok_or(Error::NotSupportedYet { format })?;
        let model = module::read_board_layers_with(
            &program,
            input,
            copper,
            bodies,
            mask,
            variant,
            models_dir,
            layers,
            &Default::default(),
            report,
        )?;
        return source::finish_decoded(format, model, false, report);
    }
    let input_name = input.file_name().map(|name| name.to_string_lossy());
    let opening = progress.map(|p| p.step(StepKind::Opening, input_name.as_deref(), None, None));
    names::saw_path(input, report);
    check_input(input)?;
    let bytes = std::fs::read(input).map_err(|source| Error::Io {
        path: input.to_path_buf(),
        source,
    })?;
    drop(opening);
    decode_bytes(format, input, &bytes, report, progress)
}

/// Decodes one file's `bytes` (named `input`) into the neutral model, the way
/// [`decode_file`] does once it has read them.
fn decode_bytes(
    format: Format,
    input: &Path,
    bytes: &[u8],
    report: &mut Report,
    progress: Option<&Progress<'_>>,
) -> Result<Model, Error> {
    source::decode_source_bytes(format, input, bytes, false, report, progress)
}

/// Converts the file at `input` into `output` through `writer`, replacing an existing output.
///
/// The output file is only written once the whole conversion has succeeded.
/// Required companion files are written beside it; edited companions are always kept.
pub fn convert(input: &Path, output: &Path, writer: &dyn Writer) -> Result<Report, Error> {
    convert_to(input, output, writer, true)
}

/// [`convert`], replacing an existing `output` only when `replace` is set; otherwise an
/// existing output is refused as [`Error::OutputExists`], before anything is read, and again
/// when writing if one appeared meanwhile.
pub fn convert_to(
    input: &Path,
    output: &Path,
    writer: &dyn Writer,
    replace: bool,
) -> Result<Report, Error> {
    convert_traced(
        input,
        output,
        writer,
        replace,
        &PartSearch::default(),
        &mut |_| {},
    )
}

/// [`convert_to`], finding an assembly's files as `search` says (see [`read_in`]), and telling
/// `on_stage` as each stage begins: decoding (with projection, which cadmpeg does as it
/// reads), then mapping and writing, then writing the file.
pub fn convert_traced(
    input: &Path,
    output: &Path,
    writer: &dyn Writer,
    replace: bool,
    search: &PartSearch,
    on_stage: &mut dyn FnMut(Stage),
) -> Result<Report, Error> {
    convert_impl(input, output, writer, replace, search, on_stage, None, None)
}

/// Which part of a design to convert alone (see [`parts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartSelection {
    /// The part's number, from 1.
    pub number: usize,
    /// For a sub-assembly: also the parts inside it.
    pub children: bool,
    /// Cut the part's history after this feature (see [`parts::stop_at_feature`]).
    pub stop_at_feature: Option<usize>,
}

/// [`convert_with_progress`] for one part of the design only, by its number. The whole
/// design is still read; only the part is mapped and written.
pub fn convert_part_with_progress(
    input: &Path,
    output: &Path,
    writer: &dyn Writer,
    replace: bool,
    search: &PartSearch,
    part: PartSelection,
    progress: &Progress<'_>,
) -> Result<Report, Error> {
    progress.run(|| {
        convert_impl(
            input,
            output,
            writer,
            replace,
            search,
            &mut |_| {},
            Some(progress),
            Some(part),
        )
    })
}

/// Converts with stage, document, and elapsed progress and a five-second heartbeat.
pub fn convert_with_progress(
    input: &Path,
    output: &Path,
    writer: &dyn Writer,
    replace: bool,
    search: &PartSearch,
    progress: &Progress<'_>,
) -> Result<Report, Error> {
    progress.run(|| {
        convert_impl(
            input,
            output,
            writer,
            replace,
            search,
            &mut |_| {},
            Some(progress),
            None,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn convert_impl(
    input: &Path,
    output: &Path,
    writer: &dyn Writer,
    replace: bool,
    search: &PartSearch,
    on_stage: &mut dyn FnMut(Stage),
    progress: Option<&Progress<'_>>,
    part: Option<PartSelection>,
) -> Result<Report, Error> {
    let mut stage = |stage| {
        on_stage(stage);
        if let Some(progress) = progress {
            progress.stage(stage);
        }
    };
    stage(Stage::Input);
    if safe_output::same_file(input, output) {
        return Err(Error::Encode(format!(
            "{}: the output is the input file; choose another output",
            output.display()
        )));
    }
    check_output(output, writer)?;
    if !replace && output.exists() {
        return Err(Error::OutputExists {
            path: output.to_path_buf(),
        });
    }
    let format = Format::from_path(input).ok_or_else(|| Error::UnknownFormat {
        path: input.to_path_buf(),
    })?;

    let mut report = Report::default();
    if progress.is_none() {
        stage(Stage::Decode);
    }
    let mut model = read_with_progress(format, input, search, &mut report, progress)?;
    if let Some(part) = part {
        let total = parts::catalog(&model).len();
        model = parts::select(&model, part.number, part.children)
            .map_err(|why| Error::Assembly(why.to_string()))?;
        if let Some(number) = part.stop_at_feature {
            let features = parts::history_length(&model);
            model = parts::stop_at_feature(&model, number)
                .map_err(|why| Error::Assembly(why.to_string()))?;
            let detail = format!("its history stops at feature {number} of {features}");
            if number < features {
                report.push_coded(Severity::Info, "part", report::HISTORY_CUT, detail);
            } else {
                report.push(Severity::Info, "part", detail);
            }
        }
        report.push(
            Severity::Info,
            "part",
            format!(
                "only part {} of {total} was converted ({})",
                part.number,
                if part.children {
                    "with the parts inside it"
                } else {
                    "alone"
                }
            ),
        );
    }

    if let Some(sink) = progress.and_then(|p| p.members.as_ref()) {
        sink.model(&model);
    }

    // Encode in memory so a failed conversion never leaves a partial file behind.
    let mut bytes = Vec::new();
    stage(Stage::Map);
    writer.write_with_progress(&model, &mut bytes, &mut report, progress)?;
    stage(Stage::Write);
    let output_name = output.file_name().map(|name| name.to_string_lossy());
    let _writing = progress.map(|p| p.step(StepKind::Writing, output_name.as_deref(), None, None));
    let companions = writer.companion_files(&bytes)?;
    write_companions(output, companions)?;
    write_output(output, &bytes, replace)?;
    Ok(report)
}

/// Writes the files an output needs beside it, never over a file with other content.
pub fn write_companions(output: &Path, companions: Vec<(String, Vec<u8>)>) -> Result<(), Error> {
    let parent = output.parent().unwrap_or(Path::new("."));
    let mut pending = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (name, data) in companions {
        if name.is_empty()
            || name.contains(['/', '\\', ':'])
            || name == "."
            || name == ".."
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err(Error::Encode(
                "A linked design has no portable output file name".into(),
            ));
        }
        let path = parent.join(&name);
        if output
            .file_name()
            .and_then(|file| file.to_str())
            .is_some_and(|file| file.eq_ignore_ascii_case(&name))
        {
            return Err(Error::Encode(format!(
                "{}: this output name is needed by a linked design; choose another output name",
                path.display()
            )));
        }
        // Links are content-addressed. Reusing identical bytes is safe; replacing a
        // different design would change the meaning of another file's link.
        if let Ok(metadata) = std::fs::metadata(&path) {
            if metadata.len() != data.len() as u64 || !metadata.is_file() {
                return Err(companion_conflict(&path));
            }
        }
        match std::fs::read(&path) {
            Ok(existing) if existing == data => {}
            Ok(_) => return Err(companion_conflict(&path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                pending.push((path, data))
            }
            Err(source) => return Err(Error::Io { path, source }),
        }
    }
    for (path, data) in pending {
        companion::write(&path, &data)?;
    }
    Ok(())
}

fn companion_conflict(path: &Path) -> Error {
    Error::Encode(format!(
        "{}: a linked design already exists with different content; choose another output folder to keep that design",
        path.display()
    ))
}

/// Writes `bytes` to `output`; when `replace` is not set, only if no file is there.
fn write_output(output: &Path, bytes: &[u8], replace: bool) -> Result<(), Error> {
    // Lets a test stop a conversion in its write stage: a write no longer waits on a named pipe.
    if std::env::var_os("DUTCHMAN_TEST_STALL_WRITE").is_some() {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    map_output_error(output, safe_output::write(output, bytes, replace))
}

#[cfg(test)]
fn write_output_with(
    output: &Path,
    replace: bool,
    fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), Error> {
    map_output_error(output, safe_output::write_with(output, replace, fill))
}

fn map_output_error(output: &Path, result: std::io::Result<()>) -> Result<(), Error> {
    result.map_err(|source| match source.kind() {
        std::io::ErrorKind::AlreadyExists => Error::OutputExists {
            path: output.to_path_buf(),
        },
        kind @ (std::io::ErrorKind::StorageFull | std::io::ErrorKind::PermissionDenied)
            if !source.to_string().contains("the file is read-only") =>
        {
            let folder = output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let advice = if kind == std::io::ErrorKind::StorageFull {
                "is full; free up space or choose another output folder"
            } else {
                "is not writable; check its permissions or choose another output folder"
            };
            Error::Io {
                path: output.to_path_buf(),
                source: std::io::Error::new(
                    kind,
                    format!("output folder {} {advice}", folder.display()),
                ),
            }
        }
        _ => Error::Io {
            path: output.to_path_buf(),
            source,
        },
    })
}

fn check_output(output: &Path, writer: &dyn Writer) -> Result<(), Error> {
    let matches = output
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| writer.accepts_extension(ext));
    if matches {
        Ok(())
    } else {
        Err(Error::WrongOutputExtension {
            path: output.to_path_buf(),
            expected: writer.extension(),
        })
    }
}

fn check_input(input: &Path) -> Result<(), Error> {
    let meta = std::fs::metadata(input).map_err(|source| Error::Io {
        path: input.to_path_buf(),
        source,
    })?;
    if !meta.is_file() {
        return Err(Error::NotAFile {
            path: input.to_path_buf(),
        });
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err(Error::TooLarge {
            path: input.to_path_buf(),
            bytes: meta.len(),
            limit: MAX_INPUT_BYTES,
        });
    }
    Ok(())
}

pub use progress::{AssemblyProgress, WorkProgress};

mod english;
pub use english::{join_list, Conjunction};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unproven_positions_in_a_flattened_design_override_verified_replay() {
        // Synthetic cube geometry and aggregate reader findings: no expanded local
        // occurrence tree, so replay sees exactly the same stored-frame source.
        let mut model = read(
            Format::FusionArchive,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated_unit_cube.f3d"),
            &mut Report::default(),
        )
        .unwrap();
        model.ir.model.occurrences.clear();
        model.assembly = None;
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let template = wire["geometry"]["bodies"][0].clone();
        let mut bodies = Vec::new();
        let mut definitions = Vec::new();
        for index in 0..3 {
            let id = if index == 0 {
                template["id"].as_str().unwrap().to_owned()
            } else {
                format!("synthetic:test:body#block-{index}")
            };
            let mut body = template.clone();
            body["id"] = json!(id);
            bodies.push(body);
            definitions.push(json!({
                "id": format!("synthetic:test:component#block-{index}"), "kind": "part",
                "bodies": [id], "bom_properties": {},
                "storage": {"kind": "embedded"}, "occurrences": [],
                "instance_bodies": []
            }));
        }
        wire["geometry"]["bodies"] = json!(bodies);
        wire["model"]["product_definitions"] = json!(definitions);
        *model.ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        for codes in [
            vec!["f3d/assembly.local-occurrence-path-pose-unresolved"],
            vec!["f3d/assembly.local-occurrence-envelope-native"],
            vec!["f3d/assembly.stored-frame-occurrence"],
            vec![
                "f3d/assembly.local-occurrence-envelope-native",
                "f3d/assembly.local-occurrence-path-pose-unresolved",
            ],
        ] {
            for outcome_first in [false, true] {
                let mut report = Report::default();
                let outcome = Outcome {
                    mode: Mode::History,
                    check: Check::Verified,
                    features: Vec::new(),
                };
                if outcome_first {
                    report.set_outcome(outcome.clone());
                }
                for code in &codes {
                    report.push_coded(
                        Severity::Degraded,
                        "local components",
                        code,
                        "3 local carriers could not be applied",
                    );
                }
                local_components(&mut model, 1, PartPositions::FirstPlaced, &mut report);
                if !outcome_first {
                    report.set_outcome(outcome);
                }
                assert!(model.assembly.is_none());
                assert_eq!(model.ir.geometry.bodies.len(), 3);
                let counts = report.completeness().unwrap();
                assert_eq!(counts.placed, 0);
                assert_eq!(counts.unplaced_count(), 3);
                assert_eq!(counts.placements(), 3);
                assert_eq!(
                    counts.unplaced_message().unwrap(),
                    "3 parts couldn't be placed (their position in the archive couldn't be read)."
                );
                assert!(matches!(report.outcome().unwrap().check, Check::Partial(_)));
            }
        }
        let mut report = Report::default();
        local_components(&mut model, 1, PartPositions::FirstPlaced, &mut report);
        assert!(report.completeness().is_none());
    }

    #[test]
    fn a_fusion_f3d_with_inserted_designs_missing_says_to_export_an_f3z() {
        let mut report = Report::default();
        let mut model = read(
            Format::FusionArchive,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated_unit_cube.f3d"),
            &mut report,
        )
        .unwrap();
        assert_eq!(
            model.source_file.as_deref(),
            Some("generated_unit_cube.f3d")
        );
        // Synthetic: two insertions whose source designs the reader states as unresolved.
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        // On this CADIR, an insertion whose design is not in the file is a part definition
        // with no bodies, as in `missing_links_are_reported_but_embedded_components_are_complete`.
        wire["model"]["product_definitions"] = json!([{
            "id": "synthetic:assembly:component#part/unresolved", "kind": "part",
            "bodies": [], "bom_properties": {}
        }]);
        let prototype =
            json!({"kind": "local", "definition": "synthetic:assembly:component#part/unresolved"});
        wire["model"]["occurrences"] = json!([
            {"id": "synthetic:assembly:occurrence#1", "ordinal": 1, "name": "Component Insert",
             "parent": {"kind": "root"}, "prototype": prototype,
             "transform": [[1,0,0,0],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]},
            {"id": "synthetic:assembly:occurrence#2", "ordinal": 2, "name": "Component Insert",
             "parent": {"kind": "root"}, "prototype": prototype,
             "transform": [[1,0,0,0],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]}
        ]);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        local_components(&mut model, 1, PartPositions::FirstPlaced, &mut report);
        let dropped: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.severity == Severity::Dropped)
            .collect();
        assert_eq!(dropped.len(), 3, "{dropped:?}");
        assert!(dropped[2].detail.starts_with(
            "2 inserted components come from other Fusion designs that this .f3d doesn't \
             contain; convert the whole export folder (or its zip) so the inserted designs \
             come along, or export the assembly as a Fusion Archive (.f3z) from Fusion's \
             File > Export."
        ));
    }

    #[test]
    fn missing_links_are_reported_but_embedded_components_are_complete() {
        let mut model = read(
            Format::FusionArchive,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated_unit_cube.f3d"),
            &mut Report::default(),
        )
        .unwrap();
        // The older tagged form of a missing design names no definition at all.
        assert_eq!(
            missing_linked_component_names(
                &json!([]),
                &json!([{"id": "synthetic:assembly:occurrence#1", "name": "Component",
                    "prototype": {"kind": "unresolved"}}]),
                &assembly::ExternalParts::new()
            ),
            vec!["Component"]
        );
        let body = model.ir.geometry.bodies[0].id.clone();
        // A missing design, then a component embedded
        // after breaking its link. All identities and product structure are synthetic.
        for (prototype, bodies, missing) in [
            (
                json!({"kind": "local", "definition": "synthetic:assembly:component#part/unresolved"}),
                json!([]),
                true,
            ),
            (
                json!({"kind": "local", "definition": "synthetic:assembly:component#part/unresolved"}),
                json!([body]),
                false,
            ),
        ] {
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            wire["model"]["product_definitions"] = json!([{
                "id": "synthetic:assembly:component#part/unresolved", "kind": "part",
                "bodies": bodies, "bom_properties": {}
            }]);
            wire["model"]["occurrences"] = json!([{
                "id": "synthetic:assembly:occurrence#1", "ordinal": 1, "name": "Component",
                "parent": {"kind": "root"}, "prototype": prototype,
                "transform": [[1,0,0,0],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]
            }]);
            *model.ir = crate::test_products::read(&wire);
            let names = missing_linked_components(&model, &assembly::ExternalParts::new());
            assert_eq!(names, if missing { vec!["Component"] } else { vec![] });
            let mut report = Report::default();
            report.set_completeness(Completeness {
                placed: 1,
                placed_empty: 0,
                unplaced: Default::default(),
                left_out: Vec::new(),
            });
            report.record_missing_links(&names);
            report.set_outcome(Outcome {
                mode: Mode::History,
                check: Check::Verified,
                features: Vec::new(),
            });
            let losses: Vec<_> = report
                .losses()
                .iter()
                .filter(|loss| loss.subject == "linked components")
                .collect();
            if missing {
                assert_eq!(losses.len(), 1);
                assert_eq!(losses[0].severity, Severity::Dropped);
                assert!(matches!(
                    report.outcome().unwrap().check,
                    Check::Unverified(_)
                ));
                assert_eq!(report.completeness().unwrap().left_out[0].count, 1);
            } else {
                assert!(losses.is_empty());
                assert_eq!(report.outcome().unwrap().check, Check::Verified);
                assert!(report.completeness().unwrap().left_out.is_empty());
            }
        }
    }

    #[test]
    fn linked_designs_not_in_the_file_are_left_out_with_or_without_a_pose() {
        let cube = read(
            Format::FusionArchive,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated_unit_cube.f3d"),
            &mut Report::default(),
        )
        .unwrap();
        let body = cube.ir.geometry.bodies[0].id.clone();
        let at = |x: f64| json!([[1, 0, 0, x], [0, 1, 0, 0], [0, 0, 1, 0]]);
        // All identities and product structure are synthetic. The second linked design has
        // only its own transform in one run and no placement at all in the other.
        for stated in [true, false] {
            let mut model = cube.clone();
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            let linked = |key: &str| {
                json!({"id": format!("f3d:fixture:definition#{key}"),
                    "storage": {"kind": "external", "path": format!("{key}.f3d")},
                    "bom_properties": {}, "bodies": [], "occurrences": [], "instance_bodies": []})
            };
            wire["model"]["product_definitions"] = json!([
                {"id": "synthetic:fixture:definition#file", "storage": {"kind": "file", "document": {}},
                    "bom_properties": {}, "bodies": [], "instance_bodies": [],
                    "occurrences": ["f3d:synthetic:occurrence#local",
                        "f3d:synthetic:occurrence#posed", "f3d:synthetic:occurrence#moved"]},
                {"id": "synthetic:fixture:definition#local", "storage": {"kind": "embedded"},
                    "bom_properties": {}, "bodies": [body], "occurrences": [],
                    "instance_bodies": []},
                linked("posed"),
                linked("moved")
            ]);
            let placed = |key: &str, definition: &str, name: &str, x: f64| {
                json!({"id": format!("f3d:synthetic:occurrence#{key}"), "name": name,
                    "prototype": definition, "transform": at(x), "overrides": []})
            };
            let mut moved = placed("moved", "f3d:fixture:definition#moved", "Moved", 20.0);
            if !stated {
                moved.as_object_mut().unwrap().remove("transform");
            }
            wire["model"]["occurrences"] = json!([
                placed("local", "synthetic:fixture:definition#local", "Local", 0.0),
                placed("posed", "f3d:fixture:definition#posed", "Posed", 10.0),
                moved
            ]);
            wire["native"]["f3d"]["display_poses"] = json!([{
                "id": "f3d:synthetic:display-pose#posed", "stream": "world", "byte_offset": 0,
                "path": [1, 2],
                "binding": {"state": "bound", "occurrence": "f3d:synthetic:occurrence#posed"},
                "transform": [[1, 0, 0, 30], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1]]
            }]);
            *model.ir = crate::test_products::read(&wire);
            let mut report = Report::default();
            local_components(&mut model, 1, PartPositions::LastShown, &mut report);
            let completeness = report.completeness().unwrap();
            assert_eq!(completeness.placed, 1, "{completeness:?}");
            assert_eq!(completeness.left_out.len(), 1, "{completeness:?}");
            assert_eq!(completeness.left_out_count(), 2);
            assert_eq!(
                Some(completeness.left_out[0].reason.as_str()),
                report.missing_links_message()
            );
            let mut names = report.missing_link_names().to_vec();
            names.sort();
            assert_eq!(names, ["Moved", "Posed"]);
        }
    }

    #[test]
    fn missing_links_beside_root_bodies_alone_are_still_counted() {
        // The design keeps its own bodies at the root and places only linked components it
        // doesn't contain: no local component makes an assembly. All identities are synthetic.
        let mut model = read(
            Format::FusionArchive,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated_unit_cube.f3d"),
            &mut Report::default(),
        )
        .unwrap();
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        wire["model"]["product_definitions"] = json!([]);
        wire["model"]["occurrences"] = json!([1, 2, 3].map(|key| json!({
            "id": format!("synthetic:assembly:occurrence#{key}"), "ordinal": key,
            "name": format!("Linked {key}"), "parent": {"kind": "root"},
            "prototype": format!("synthetic:assembly:occurrence#{key}/unresolved"),
            "transform": [[1,0,0,0],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]
        })));
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        local_components(&mut model, 1, PartPositions::LastShown, &mut report);
        assert!(model.assembly.is_none());
        let (count, why) = report.missing_links().unwrap();
        assert_eq!(count, 3);
        assert!(why.starts_with("3 inserted components come from other Fusion designs"));
        report.set_outcome(Outcome {
            mode: Mode::History,
            check: Check::Verified,
            features: Vec::new(),
        });
        assert!(matches!(
            report.outcome().unwrap().check,
            Check::Unverified(_)
        ));
    }
}

#[cfg(test)]
mod output_checks {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn full_disk_cleans_partial_output_and_preserves_existing_design() {
        use std::io::Write as _;
        struct FullDisk;
        impl std::io::Write for FullDisk {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        for replace in [false, true] {
            if replace {
                std::fs::write(&output, b"existing design").unwrap();
            }
            let error = write_output_with(&output, replace, |file| {
                file.write_all(b"partial design")?;
                FullDisk.write_all(b"rest")
            })
            .unwrap_err();
            let message = error.to_string();
            assert!(message.contains(&dir.path().display().to_string()));
            assert!(message.contains("is full; free up space"));
            if replace {
                assert_eq!(std::fs::read(&output).unwrap(), b"existing design");
            } else {
                assert!(!output.exists());
            }
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                usize::from(replace)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn read_only_output_folder_explains_permissions_and_leaves_no_output() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = write_output(&output, b"design", false);
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // Privileged users can write to a read-only directory; exercise the error path too.
        let error = match result {
            Err(error) => error,
            Ok(()) => {
                std::fs::remove_file(&output).unwrap();
                write_output_with(&output, false, |_| {
                    Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                })
                .unwrap_err()
            }
        };
        let message = error.to_string();
        assert!(message.contains(&dir.path().display().to_string()));
        assert!(message.contains("is not writable; check its permissions"));
        assert!(!output.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn design_is_absent_until_atomic_publication() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        let bytes = b"synthetic design bytes";
        let (paused, reached) = std::sync::mpsc::channel();
        let (resume, proceed) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let output = &output;
            let worker = scope.spawn(move || {
                safe_output::MID_WRITE.with(|slot| {
                    slot.replace(Some(Box::new(move || {
                        paused.send(()).unwrap();
                        proceed
                            .recv_timeout(std::time::Duration::from_secs(10))
                            .unwrap();
                    })));
                });
                write_output(output, bytes, false)
            });
            reached
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            // Release the writer even if an assertion below fails.
            let absent = !output.exists();
            let staged: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
            let partial = std::fs::read(staged.first().unwrap().as_ref().unwrap().path()).unwrap();
            resume.send(()).unwrap();
            worker.join().unwrap().unwrap();
            assert!(absent, "the final name must stay absent during the write");
            assert_eq!(staged.len(), 1, "stage beside the destination");
            assert_eq!(partial, bytes.get(..bytes.len() / 2).unwrap());
        });
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_appearing_after_precheck_is_preserved_until_replacement_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        assert!(!output.exists());
        std::fs::write(&output, b"another design").unwrap();
        assert!(matches!(
            write_output(&output, b"converted", false),
            Err(Error::OutputExists { .. })
        ));
        assert_eq!(std::fs::read(&output).unwrap(), b"another design");
        write_output(&output, b"converted", true).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"converted");
    }

    #[test]
    fn accepted_suffixes_do_not_probe_the_default_and_errors_still_name_it() {
        struct ProbedWriter(Cell<usize>);
        impl Writer for ProbedWriter {
            fn extension(&self) -> &'static str {
                self.0.set(self.0.get() + 1);
                "sc"
            }

            fn accepts_extension(&self, extension: &str) -> bool {
                matches!(extension, "sc" | "solidcraft")
            }

            fn write(
                &self,
                _: &Model,
                _: &mut dyn std::io::Write,
                _: &mut Report,
            ) -> Result<(), Error> {
                Ok(())
            }
        }
        let writer = ProbedWriter(Cell::new(0));
        assert!(check_output(Path::new("design.sc"), &writer).is_ok());
        assert!(check_output(Path::new("design.solidcraft"), &writer).is_ok());
        assert_eq!(writer.0.get(), 0);
        assert!(matches!(
            check_output(Path::new("design.txt"), &writer),
            Err(Error::WrongOutputExtension { expected: "sc", .. })
        ));
        assert_eq!(writer.0.get(), 1);
    }
}

#[cfg(test)]
mod missing_links_tests {
    use super::missing_linked_component_names;
    use serde_json::json;

    #[test]
    fn unresolved_prototypes_keep_both_tagged_forms_and_definition_ids() {
        let definitions = json!([
            {"id":"link/unresolved", "storage":{"kind":"external"}, "bodies":[], "occurrences":[]},
            {"id":"body/unresolved", "bodies":["body"], "occurrences":[]},
            {"id":"assembly/unresolved", "bodies":[], "occurrences":["child"]},
            {"id":"local", "storage":{"kind":"embedded"}, "bodies":[], "occurrences":[]}
        ]);
        let occurrences = json!([
            {"name":"direct", "prototype":"link/unresolved"},
            {"name":"tagged", "prototype":{"kind":"local", "definition":"link/unresolved"}},
            {"name":"old", "prototype":{"kind":"unresolved"}},
            {"name":"absent", "prototype":"absent/unresolved"},
            {"name":"old absent", "prototype":{"definition":"absent/unresolved"}},
            {"name":"stored body", "prototype":"body/unresolved"},
            {"name":"stored children", "prototype":"assembly/unresolved"},
            {"name":"tagged body", "prototype":{"definition":"body/unresolved"}},
            {"name":"tagged children", "prototype":{"definition":"assembly/unresolved"}},
            {"name":"local empty", "prototype":"local"}
        ]);
        assert_eq!(
            missing_linked_component_names(
                &definitions,
                &occurrences,
                &crate::assembly::ExternalParts::new()
            ),
            ["direct", "tagged", "old", "absent", "old absent"]
        );
    }

    #[test]
    fn a_solidworks_assembly_is_not_its_own_reference() {
        use super::*;
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for fixture in [
            "local_cubes.sldasm",
            "nested_cubes.sldasm",
            "placed_cubes.sldasm",
        ] {
            let source = fixtures.join(fixture);
            let model = decode_file(
                Format::SolidWorksAssembly,
                &source,
                &mut Report::default(),
                None,
                module::CopperLayers::Outer,
                module::BoardBodies::Standard,
                module::BoardMask::default(),
                None,
                None,
                &[],
            )
            .unwrap();
            // Save the assembly under the name its own root component carries (a placed
            // sub-assembly's name is a reference, so only the root counts).
            let roots: Vec<_> = model
                .ir
                .model
                .product_definitions
                .iter()
                .filter(|definition| {
                    matches!(
                        definition.storage,
                        cadmpeg_ir::products::Storage::File { source: None, .. }
                    )
                })
                .filter_map(|definition| definition.source_name.clone())
                .collect();
            for name in roots {
                let dir = tempfile::tempdir().unwrap();
                let input = dir.path().join(format!("{name}.sldasm"));
                if std::fs::copy(&source, &input).is_err() {
                    continue;
                }
                let found = assembly_references(&input, &PartSearch::default()).unwrap();
                let own = input.canonicalize().unwrap();
                assert!(
                    found
                        .iter()
                        .all(|path| path.canonicalize().unwrap_or_else(|_| path.clone()) != own),
                    "{fixture} saved as {name}.sldasm lists itself: {found:?}"
                );
            }
        }
    }
}

mod plurals;
pub use plurals::counted_text;

#[doc(hidden)]
pub mod spline;
