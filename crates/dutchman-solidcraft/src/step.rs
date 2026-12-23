//! The model's geometry restated as STEP text, the form a SolidCraft Import keeps.

mod bounds;
mod exterior;
mod split;
mod surfaces;
pub(crate) use split::split_sheet_edges;
pub(crate) use surfaces::Item;
pub(crate) use surfaces::{bare_items, holds_geometry, items, restate_items, MARK};

use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::EncodeInput;
use cadmpeg_registry::{build_encoder, Format};
use dutchman_core::{Error, Model, Report, Severity, Stage};
use std::io::{self, Write};

/// The STEP schema written: AP214, which SolidCraft writes and reads natively.
const SCHEMA: &str = "ap214";

/// The name cadmpeg's STEP writer gives a product it has no name for.
const PLACEHOLDER: &str = "'cadmpeg_model'";

/// cadmpeg's code for procedural surfaces its STEP writer had no form for.
const PROCEDURAL_NOT_WRITTEN: &str = "step/geometry.procedural-definition-not-written";

/// The most solids with cavities planned one at a time to find which lose theirs.
const MAX_SOLO_VOID_PLANS: usize = 32;

/// The largest STEP text SolidCraft's reader accepts.
pub(crate) const MAX_STEP_BYTES: usize = 512 << 20;

/// Holds a restatement up to the import limit. Past it the bytes are dropped and only
/// counted, so a refusal can state the size without keeping an oversized STEP in memory.
struct StepBuffer {
    bytes: Vec<u8>,
    limit: usize,
    len: usize,
}

impl StepBuffer {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            len: 0,
        }
    }

    fn exceeded(&self) -> bool {
        self.len > self.limit
    }
}

impl Write for StepBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.len = self.len.saturating_add(bytes.len());
        if self.exceeded() {
            self.bytes = Vec::new();
        } else {
            self.bytes.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn step_too_large(model: &Model, bytes: usize, limit: usize) -> Error {
    if let [body] = model.ir.geometry.bodies.as_slice() {
        let id = body.id.to_string();
        return Error::Encode(format!(
            "body {} needs {bytes} bytes of STEP, over SolidCraft's {limit} byte import limit; simplify it in the source application and convert again",
            body.name.as_deref().unwrap_or(&id)
        ));
    }
    Error::Encode(
        "the design's STEP restatement is over SolidCraft's 512 MB import limit; convert parts separately with `dutchman convert FILE --part N` (use `dutchman diagnose FILE` to find part numbers), or export fewer components from the source application and convert again".to_owned(),
    )
}

/// Restates the model as STEP AP214 text, recording what the restatement drops.
///
/// cadmpeg is third-party code run on models decoded from hostile input, so a panic inside it
/// is caught and returned as [`Error::Encode`] instead of taking the process down.
pub(crate) fn restate(model: &Model, report: &mut Report) -> Result<String, Error> {
    guarded(model, report, MAX_STEP_BYTES, false)
}

/// [`restate`] for text that is stored with [`Container::add_imports`]: a design over the
/// import limit is restated whole when each of its bodies fits an import of its own.
///
/// [`Container::add_imports`]: crate::container::Container::add_imports
pub(crate) fn restate_for_imports(model: &Model, report: &mut Report) -> Result<String, Error> {
    guarded(model, report, MAX_STEP_BYTES, true)
}

fn guarded(model: &Model, report: &mut Report, limit: usize, split: bool) -> Result<String, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        restate_with_limit(model, report, limit, split)
    }))
    .unwrap_or_else(|_| {
        Err(Error::Restate(
            "cadmpeg's STEP writer failed unexpectedly on this model".to_owned(),
        ))
    })
}

/// Whether the model has geometry a STEP restatement can carry, found by planning the
/// restatement without writing it; `Err` with what conversion would say otherwise.
pub(crate) fn restatable(model: &Model) -> Result<(), Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| plan(model).map(|_| ())))
        .unwrap_or_else(|_| {
            Err(Error::Restate(
                "cadmpeg's STEP writer failed unexpectedly on this model".to_owned(),
            ))
        })
}

/// cadmpeg's plan for restating the model as STEP, refused when it carries no geometry.
fn plan(model: &Model) -> Result<cadmpeg_ir::codec::write::ExportPlan, Error> {
    if crate::sketches_only(model) {
        let subject = if model
            .source_file
            .as_deref()
            .is_some_and(|name| name.ends_with(".onshape-bundle"))
        {
            "the Part Studio"
        } else {
            "the design"
        };
        return Err(Error::NoGeometry(format!(
            "{subject} has only sketches, no bodies"
        )));
    }
    geometry_plan(model)
}

/// Check geometry alone, without consulting sketch-only history classification.
pub(crate) fn geometry_restatable(model: &Model) -> Result<(), Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        geometry_plan(model).map(|_| ())
    }))
    .unwrap_or_else(|_| {
        Err(Error::Restate(
            "cadmpeg's STEP writer failed unexpectedly on this model".to_owned(),
        ))
    })
}

fn geometry_plan(model: &Model) -> Result<cadmpeg_ir::codec::write::ExportPlan, Error> {
    geometry_plan_checked(model, true)
}

fn geometry_plan_checked(
    model: &Model,
    check_voids: bool,
) -> Result<cadmpeg_ir::codec::write::ExportPlan, Error> {
    // With no bodies at all, cadmpeg plans an empty file rather than saying so. Without a face,
    // cadmpeg writes what is left (wire edges, points), none of it a solid or a surface.
    if model.ir.geometry.bodies.is_empty() || model.ir.geometry.faces.is_empty() {
        return Err(no_geometry());
    }
    // The writer takes the first shell of a solid as its outer boundary, wherever it was read.
    let ordered = exterior::first(&model.ir);
    let ir = ordered.as_ref().unwrap_or(&model.ir);
    let input =
        EncodeInput::new(ir, model.fidelity.as_ref()).with_target(TargetRequest::Explicit(SCHEMA));
    let plan = build_encoder(Format::Step)
        .plan(input)
        .map_err(|err| Error::Restate(format!("cannot restate the model as STEP: {err}")))?;
    let losses = &plan.report().losses;
    if losses
        .iter()
        .any(|loss| loss.code.to_string() == "step/export.no-exportable-solids")
    {
        return Err(no_geometry());
    }
    // cadmpeg keeps what survives of a body whose faces cannot be bounded (its edges as wires,
    // its vertices as points) and says so once per face: when that is every face, nothing it
    // writes is a solid or a surface.
    let unbounded = losses
        .iter()
        .filter(|loss| loss.code.to_string() == "step/topology.face-no-writable-bounds")
        .count();
    if unbounded >= model.ir.geometry.faces.len() {
        return Err(no_geometry());
    }
    // Native SolidWorks regions can include cavity shells. cadmpeg writes a region of one outer
    // shell and closed void shells as one BREP_WITH_VOIDS, which SolidCraft imports as a single
    // solid with its cavities. When it cannot (a shell with no writable faces, or open shells
    // written as a surface model), the shells would import separately and lose the solid/void
    // relationship; refuse before writing a wrong shape. The same loss on a solid without
    // cavities is a missing face, reported like any other when the part is written.
    if check_voids
        && is_solidworks_part(model)
        && has_multi_shell_solid_region(model)
        && !voids_lost(model, losses).bodies.is_empty()
    {
        return Err(Error::Restate(
            "SolidWorks solid regions with voids that STEP cannot write as closed shells are not supported yet: STEP fallback cannot preserve their solid/void relationship; export STEP from the source application and convert that instead".to_owned(),
        ));
    }
    Ok(plan)
}

/// The solids whose own cavities a STEP restatement loses.
#[derive(Debug, Default, PartialEq)]
struct LostVoids {
    bodies: std::collections::BTreeSet<String>,
    /// Some loss names no solid, so `bodies` holds every solid with cavities instead. See
    /// [`voids_lost`], which settles it from what is written.
    unattributed: bool,
}

/// The solids of `model` that lose their cavities, given its plan's `losses`: by the subject
/// each loss states and, where one states none, by proof from what is written. What cannot be
/// proven keeps every solid with cavities.
fn voids_lost(model: &Model, losses: &[cadmpeg_ir::report::loss::LossNote]) -> LostVoids {
    let lost = lost_voids(&model.ir, losses);
    if !lost.unattributed {
        return lost;
    }
    match proven_lost_voids(model, &lost.bodies) {
        Some(bodies) => LostVoids {
            bodies,
            unattributed: false,
        },
        None => lost,
    }
}

/// Which of the solids `with_cavities` lose theirs, or `None` when that cannot be shown.
///
/// cadmpeg writes a `BREP_WITH_VOIDS` for each region whose cavities it keeps and for no other,
/// so a whole part with one for every such region has lost none, whatever its other bodies
/// lose. Otherwise each solid with cavities is planned alone: a shell closes or not by its own
/// body's records, so what it loses alone it loses in the whole part. The reverse does not
/// follow (the writer's budgets for fitted surfaces are shared by all bodies), so the whole
/// part must also hold every cavity solid that was written for a solid on its own.
fn proven_lost_voids(
    model: &Model,
    with_cavities: &std::collections::BTreeSet<String>,
) -> Option<std::collections::BTreeSet<String>> {
    if with_cavities.is_empty() {
        return Some(std::collections::BTreeSet::new());
    }
    let whole = written_with_voids(geometry_plan_checked(model, false).ok()?)?;
    let geometry = &model.ir.geometry;
    let solids: std::collections::HashSet<_> = geometry
        .bodies
        .iter()
        .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
        .map(|body| &body.id)
        .collect();
    let regions = geometry
        .regions
        .iter()
        .filter(|region| has_cavities(region, &solids))
        .count();
    if whole == regions {
        return Some(std::collections::BTreeSet::new());
    }
    if with_cavities.len() > MAX_SOLO_VOID_PLANS {
        return None;
    }
    let owners = dutchman_core::recovery_body_owners(&model.ir)?;
    let mut lost = std::collections::BTreeSet::new();
    let mut kept = 0;
    for body in with_cavities {
        let others = geometry
            .bodies
            .iter()
            .map(|other| other.id.to_string())
            .filter(|other| other != body)
            .collect();
        let mut alone = model.clone();
        dutchman_core::omit_bodies(&mut alone.ir, &owners, &others);
        let plan = geometry_plan_checked(&alone, false).ok()?;
        if lost_voids(&alone.ir, &plan.report().losses)
            .bodies
            .is_empty()
        {
            kept += written_with_voids(plan)?;
        } else {
            lost.insert(body.clone());
        }
    }
    (whole == kept).then_some(lost)
}

/// How many solids with cavities `plan` writes. The text is counted as it streams, not kept.
fn written_with_voids(plan: cadmpeg_ir::codec::write::ExportPlan) -> Option<usize> {
    let mut lines = VoidSolidLines::default();
    plan.write_to(&mut lines).ok()?;
    Some(lines.count)
}

/// Counts the `BREP_WITH_VOIDS` records of STEP text, one record a line.
#[derive(Default)]
struct VoidSolidLines {
    /// The start of the line being written, enough to hold its record's number and type.
    head: Vec<u8>,
    count: usize,
}

impl Write for VoidSolidLines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for &byte in bytes {
            if byte == b'\n' {
                let record = self.head.strip_prefix(b"#").map(|rest| {
                    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
                    rest.get(digits..).unwrap_or_default()
                });
                if record.is_some_and(|record| record.starts_with(b" = BREP_WITH_VOIDS(")) {
                    self.count += 1;
                }
                self.head.clear();
            } else if self.head.len() < 64 {
                self.head.push(byte);
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Attribute each void loss to the solid regions with several shells it belongs to. A loss of a
/// single-shell solid selects nothing; one without a usable subject marks the answer
/// unattributed, holding every solid with cavities.
fn lost_voids(ir: &cadmpeg_ir::CadIr, losses: &[cadmpeg_ir::report::loss::LossNote]) -> LostVoids {
    let mut losses = losses
        .iter()
        .filter(|loss| loses_void_relationship(&loss.code.to_string()))
        .peekable();
    if losses.peek().is_none() {
        return LostVoids::default();
    }
    let geometry = &ir.geometry;
    let solids: std::collections::HashSet<_> = geometry
        .bodies
        .iter()
        .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
        .map(|body| &body.id)
        .collect();
    let with_cavities: std::collections::BTreeSet<String> = geometry
        .regions
        .iter()
        .filter(|region| has_cavities(region, &solids))
        .map(|region| region.body.to_string())
        .collect();
    // The bodies with cavities that each region stands for: its own, or none.
    let regions: std::collections::HashMap<&str, Option<String>> = geometry
        .regions
        .iter()
        .map(|region| {
            let body = has_cavities(region, &solids).then(|| region.body.to_string());
            (region.id.as_str(), body)
        })
        .collect();
    let shells: std::collections::HashMap<&str, &str> = geometry
        .shells
        .iter()
        .map(|shell| (shell.id.as_str(), shell.region.as_str()))
        .collect();
    let mut owners = None;
    let mut bodies = std::collections::BTreeSet::new();
    for loss in losses {
        let mut attributed = false;
        for id in loss_subject(loss) {
            let region = shells.get(id.as_str()).copied().unwrap_or(id.as_str());
            if let Some(body) = regions.get(region) {
                attributed = true;
                bodies.extend(body.clone());
                continue;
            }
            // A body, or a part of one (a face, an edge) that names no region.
            let owned = owners
                .get_or_insert_with(|| dutchman_core::body_owners(ir))
                .as_ref()
                .and_then(|owners| owners.get(&id));
            if let Some(owned) = owned.filter(|owned| !owned.is_empty()) {
                attributed = true;
                bodies.extend(owned.intersection(&with_cavities).cloned());
            }
        }
        if !attributed {
            return LostVoids {
                bodies: with_cavities,
                unattributed: true,
            };
        }
    }
    LostVoids {
        bodies,
        unattributed: false,
    }
}

fn has_cavities(
    region: &cadmpeg_ir::topology::Region,
    solids: &std::collections::HashSet<&cadmpeg_ir::ids::BodyId>,
) -> bool {
    region.stated_shells().count() > 1 && solids.contains(&region.body)
}

/// The strings in a loss's typed subject, among them the id it names. Subject and entity may
/// be a typed identity wrapper, or missing. Never attribute from message text.
fn loss_subject(loss: &cadmpeg_ir::report::loss::LossNote) -> Vec<String> {
    #[cfg(test)]
    if let Some(subject) = tests::stated_subject(loss) {
        return vec![subject];
    }
    let Ok(value) = serde_json::to_value(loss) else {
        return Vec::new();
    };
    subject_strings(&value)
}

fn subject_strings(loss: &serde_json::Value) -> Vec<String> {
    let mut pending: Vec<_> = ["subject", "entity"]
        .into_iter()
        .filter_map(|key| loss.get(key))
        .collect();
    let mut strings = Vec::new();
    while let Some(value) = pending.pop() {
        match value {
            serde_json::Value::String(text) => strings.push(text.clone()),
            serde_json::Value::Array(values) => pending.extend(values),
            serde_json::Value::Object(values) => pending.extend(values.values()),
            _ => {}
        }
    }
    strings
}

/// Prepare a single consistent source for geometry, history and replay. Successful designs
/// retain their original model. The second plan must preserve every remaining void.
pub(crate) fn recover_voids(model: &Model, report: &mut Report) -> Option<Model> {
    fn visit(
        model: &Model,
        report: &mut Report,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Model> {
        *budget = budget.checked_sub(1)?;
        if depth >= dutchman_core::MAX_DEPTH {
            return None;
        }
        let mut reduced = recover_part_voids(model, report);
        if let Some(assembly) = &model.assembly {
            for (index, part) in assembly
                .parts
                .iter()
                .take(dutchman_core::MAX_PARTS)
                .enumerate()
            {
                if let Some(part) = visit(part, report, depth + 1, budget) {
                    let target = reduced.get_or_insert_with(|| model.clone());
                    if let Some(assembly) = target.assembly.as_mut() {
                        assembly.parts.set(index, part);
                    }
                }
            }
        }
        reduced
    }
    let mut budget = dutchman_core::MAX_PARTS;
    visit(model, report, 0, &mut budget)
}

fn recover_part_voids(model: &Model, report: &mut Report) -> Option<Model> {
    if !is_solidworks_part(model) || !has_multi_shell_solid_region(model) {
        return None;
    }
    let probe = geometry_plan_checked(model, false).ok()?;
    let omitted = voids_lost(model, &probe.report().losses).bodies;
    if omitted.is_empty() {
        return None;
    }
    let owners = dutchman_core::recovery_body_owners(&model.ir)?;
    let mut reduced = model.clone();
    dutchman_core::omit_bodies(&mut reduced.ir, &owners, &omitted);
    // A retained configuration snapshot must not reintroduce the omitted source bodies.
    for snapshot in reduced.configuration_geometry.values_mut() {
        let snapshot = std::sync::Arc::make_mut(snapshot);
        let snapshot_owners = dutchman_core::recovery_body_owners(snapshot)?;
        dutchman_core::omit_bodies(snapshot, &snapshot_owners, &omitted);
        snapshot.design = Default::default();
    }
    if !reduced
        .ir
        .geometry
        .bodies
        .iter()
        .any(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
    {
        return None;
    }
    // Refused like any part if a solid that is kept loses its cavities, or cannot be shown not
    // to: the wrong solids may have been left out.
    geometry_plan(&reduced).ok()?;
    // Retain history only when every output names a final body and retained features
    // have no references into omitted geometry. Unknown intermediate states take the
    // geometry-only path rather than guessing independence.
    let final_ids: std::collections::BTreeSet<_> = model
        .ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.as_str())
        .collect();
    let projected = model.ir.history();
    let features = projected
        .rows()
        .and_then(|rows| rows.get("features"))
        .and_then(serde_json::Value::as_array);
    let outputs = |feature: &serde_json::Value| -> Vec<String> {
        feature
            .get("outputs")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let omitted_features: std::collections::BTreeSet<_> = features
        .into_iter()
        .flatten()
        .filter(|feature| outputs(feature).iter().any(|id| omitted.contains(id)))
        .filter_map(|feature| feature.get("id").and_then(serde_json::Value::as_str))
        .collect();
    let independent = model.ir.design.features.len() <= 10_000
        && !model
            .ir
            .design
            .evaluations
            .iter()
            .any(|state| state.content.is_some())
        && features.is_some_and(|features| {
            features.iter().all(|feature| {
                let outputs = outputs(feature);
                if outputs.iter().any(|id| !final_ids.contains(id.as_str())) {
                    return false;
                }
                let gone = outputs
                    .iter()
                    .filter(|id| omitted.contains(id.as_str()))
                    .count();
                if gone > 0 && gone != outputs.len() {
                    return false;
                }
                let text = feature.to_string();
                text.len() <= 1_000_000
                    && !text.contains("unresolved")
                    && !text.split('"').any(|id| {
                        (gone == 0 && omitted_features.contains(id))
                            || owners.get(id).is_some_and(|bodies| {
                                bodies
                                    .iter()
                                    .any(|body| omitted.contains(body) != (gone > 0))
                            })
                    })
            })
        });
    if independent {
        for id in omitted_features {
            report.push_coded(
                Severity::Dropped,
                id.to_owned(),
                "history/omitted-solid",
                "it makes a solid that is left out",
            );
        }
    } else if !reduced.ir.design.features.is_empty() {
        reduced.ir.design = Default::default();
        report.push(Severity::Degraded, "history", "written without history: one solid is left out, and we can't tell which features depend on it");
    }
    for body in model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| omitted.contains(body.id.as_str()))
    {
        let name = body.name.as_deref().unwrap_or(body.id.as_str());
        let part = model
            .ir
            .model
            .product_definitions
            .iter()
            .find(|part| part.bodies.contains(&body.id))
            .and_then(|part| {
                serde_json::to_value(part).ok().map(|value| {
                    value
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(part.id.as_str())
                        .to_owned()
                })
            })
            .unwrap_or_else(|| model.name.clone());
        report.push_coded_at(Stage::Project, Severity::Dropped, format!("body {name} in part {part}"), "body.voids-not-closed", "left out because STEP cannot preserve its solid/void relationship as closed shells; not supported yet");
    }
    Some(reduced)
}

fn is_solidworks_part(model: &Model) -> bool {
    model.source_file.as_deref().is_some_and(|path| {
        std::path::Path::new(path)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sldprt"))
    })
}

fn has_multi_shell_solid_region(model: &Model) -> bool {
    model.ir.geometry.regions.iter().any(|region| {
        region.stated_shells().count() > 1
            && model.ir.geometry.bodies.iter().any(|body| {
                body.id == region.body && body.kind == cadmpeg_ir::topology::BodyKind::Solid
            })
    })
}

/// The cadmpeg STEP losses after which a region's void shells no longer import as voids.
fn loses_void_relationship(code: &str) -> bool {
    matches!(
        code,
        "step/topology.region-omitted-void-shell"
            | "step/topology.region-no-writable-outer-shell"
            | "step/topology.region-solid-reduced-to-sheet"
    )
}

/// Whether `text`, as [`restate`] wrote it and recorded `losses`, opens a solid as a surface
/// or leaves out faces of the model.
pub(crate) fn opened_or_left_out(text: &str, losses: &Report) -> bool {
    const LOST: [&str; 10] = [
        "step/topology.region-solid-reduced-to-sheet",
        "step/topology.region-no-writable-outer-shell",
        "step/topology.region-omitted-void-shell",
        "step/topology.shell-omitted-outer-face",
        "step/topology.shell-omitted-unclassified-face",
        "step/topology.face-omitted-outer-loop",
        "step/topology.face-omitted-unclassified-loop",
        "step/topology.face-no-writable-bounds",
        "step/geometry.unknown-surface-face-omitted",
        "geometry/faces-not-read",
    ];
    losses.losses().iter().any(|loss| {
        loss.code
            .as_deref()
            .is_some_and(|code| LOST.contains(&code))
    }) || open_closed_shells(text).0 > 0
}

fn no_geometry() -> Error {
    Error::NoGeometry("the model has no solids or surfaces SolidCraft can import".to_owned())
}

fn restate_with_limit(
    model: &Model,
    report: &mut Report,
    limit: usize,
    split: bool,
) -> Result<String, Error> {
    let plan = plan(model)?;
    let endpoints_unstated = serde_json::to_value(&model.ir.geometry)
        .ok()
        .and_then(|geometry| bounds::endpoints_unstated(&geometry))
        .unwrap_or(0);
    if endpoints_unstated > 0 {
        report.push_at(
            Stage::Write,
            Severity::Info,
            "geometry",
            format!(
                "{} face bound(s) use an edge with no stated end vertices: their coedge order is kept as decoded, because endpoints are not evaluated from the edge's curve",
                endpoints_unstated
            ),
        );
    }
    report.extend_from_cadmpeg_export(&plan.report().losses);
    let reduced = plan
        .report()
        .losses
        .iter()
        .filter(|loss| loss.code.to_string() == "step/topology.region-solid-reduced-to-sheet")
        .count();
    if reduced > 0 {
        let what = if reduced == 1 {
            "solid region converted to an open sheet"
        } else {
            "solid regions converted to open sheets"
        };
        report.push_coded_at(
            Stage::Write,
            Severity::Degraded,
            "geometry",
            "geometry/solid-written-open",
            format!(
                "{reduced} {what} in part \"{}\": solid shells are incomplete or open in the STEP text. If the part opens incomplete in SolidCraft, export STEP from the source application and convert that instead",
                model.name
            ),
        );
    }
    crate::missing::written(model, reduced, report);
    if plan
        .report()
        .losses
        .iter()
        .any(|loss| loss.code.to_string() == PROCEDURAL_NOT_WRITTEN)
    {
        if let Some(detail) = unwritten_surfaces(model) {
            report.push(Severity::Degraded, "geometry", detail);
        }
    }

    // A design of several bodies can be stored as one import per body, so only a single
    // import is bounded while it is written.
    let splittable = split && model.ir.geometry.bodies.len() > 1;
    let mut output = StepBuffer::new(if splittable { usize::MAX } else { limit });
    plan.write_to(&mut output)
        .map_err(|err| Error::Restate(format!("cannot write STEP: {err}")))?;
    if output.exceeded() {
        return Err(step_too_large(model, output.len, limit));
    }
    let text = String::from_utf8(output.bytes)
        .map_err(|_| Error::Restate("cadmpeg wrote STEP that is not UTF-8".to_owned()))?;
    let (shells, edges) = open_closed_shells(&text);
    if shells > 0 {
        report.push_at(
            Stage::Write,
            Severity::Degraded,
            "geometry",
            format!(
                "{shells} closed shell(s) in the STEP restatement leave {edges} edge(s) bounding one face or more than two, so they import open or as separate bodies; check the source geometry and convert again"
            ),
        );
    }
    let text = component_product_name(text, &model.name);
    if text.len() > limit {
        if !splittable {
            return Err(step_too_large(model, text.len(), limit));
        }
        // Refuse a body that is too large on its own before any further work is done.
        imports(model, &text, limit)?;
    }
    Ok(text)
}

fn component_product_name(text: String, design: &str) -> String {
    // A restatement is one component, even when its source carries product metadata.
    // Keep the import name used before the STEP writer began retaining product ids.
    let text = if text
        .lines()
        .filter(|line| line.contains("= PRODUCT(") || line.contains("=PRODUCT("))
        .count()
        == 1
    {
        if let Some(id) = import_name(&text) {
            let prefix = format!("PRODUCT('{}',", id.replace('\'', "''"));
            // SolidCraft reads the display name too. Retained product metadata must
            // not split the import's body name from its appearance correspondence.
            let label = text
                .split_once(&prefix)
                .and_then(|(_, rest)| import_name(&format!("#1=PRODUCT({rest}")));
            let paired = label.as_deref() == Some(id.as_str());
            let old = label.filter(|_| paired).map_or(prefix.clone(), |label| {
                format!("{prefix}'{}'", label.replace('\'', "''"))
            });
            let name: String = design
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
                .collect();
            if name.trim().is_empty() {
                text
            } else {
                let replacement = if paired {
                    format!("PRODUCT('{name}','{name}'")
                } else {
                    format!("PRODUCT('{name}',")
                };
                text.replacen(&old, &replacement, 1)
            }
        } else {
            text
        }
    } else {
        text
    };
    name_unnamed_product(text, design)
}

/// The closed shells of written STEP text in which some edge is not used by exactly two
/// oriented edges of the shell's faces, and how many edges that is in all.
fn open_closed_shells(text: &str) -> (usize, usize) {
    use std::collections::HashMap;
    fn refs(args: &str) -> impl Iterator<Item = u64> + '_ {
        args.split('#').skip(1).filter_map(|part| {
            let end = part
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(part.len());
            part.get(..end)?.parse().ok()
        })
    }
    let mut rows: HashMap<u64, (&str, &str)> = HashMap::new();
    for line in text.lines() {
        let Some((id, rest)) = line.split_once('=') else {
            continue;
        };
        let (Some(id), Some((kind, args))) = (
            id.trim().strip_prefix('#').and_then(|id| id.parse().ok()),
            rest.trim_start().split_once('('),
        ) else {
            continue;
        };
        rows.insert(id, (kind.trim(), args));
    }
    let of_kind = |id: u64, kinds: &[&str]| {
        rows.get(&id)
            .filter(|(kind, _)| kinds.contains(kind))
            .map(|(_, args)| *args)
    };
    let (mut shells, mut edges) = (0, 0);
    for (kind, args) in rows.values() {
        if *kind != "CLOSED_SHELL" {
            continue;
        }
        let mut uses: HashMap<u64, usize> = HashMap::new();
        for face in refs(args) {
            let Some(face) = of_kind(face, &["ADVANCED_FACE"]) else {
                continue;
            };
            for bound in
                refs(face).filter_map(|id| of_kind(id, &["FACE_BOUND", "FACE_OUTER_BOUND"]))
            {
                for lp in refs(bound).filter_map(|id| of_kind(id, &["EDGE_LOOP"])) {
                    for oriented in refs(lp).filter_map(|id| of_kind(id, &["ORIENTED_EDGE"])) {
                        for edge in refs(oriented) {
                            *uses.entry(edge).or_default() += 1;
                        }
                    }
                }
            }
        }
        let bad = uses.values().filter(|&&n| n != 2).count();
        if bad > 0 {
            shells += 1;
            edges += bad;
        }
    }
    (shells, edges)
}

/// Split only oversized restatements, at whole-body boundaries. The original text is
/// retained verbatim on the common path, including STEP inputs supplied by the caller.
pub(crate) fn imports(model: &Model, text: &str, limit: usize) -> Result<Vec<String>, Error> {
    if text.len() <= limit {
        return Ok(vec![text.to_owned()]);
    }
    let mut parts = Vec::new();
    for body in &model.ir.geometry.bodies {
        let id = body.id.to_string();
        let part = dutchman_core::with_bodies(model, &[id.as_str()], model.name.clone())
            .map_err(Error::Restate)?;
        match guarded(&part, &mut Report::default(), limit, false) {
            Ok(text) => parts.push(text),
            Err(Error::NoGeometry(_)) => {}
            Err(err) => return Err(err),
        }
    }
    if parts.is_empty() {
        return Err(no_geometry());
    }
    Ok(parts)
}

/// What the procedural surfaces cadmpeg could not restate are, said plainly: a coil's helix
/// surface is left out of the STEP, so the solid it bounds opens with no volume.
fn unwritten_surfaces(model: &Model) -> Option<String> {
    let surfaces = serde_json::to_value(&model.ir.geometry.procedural_surfaces).ok()?;
    let surfaces = surfaces.as_array()?;
    let helices = surfaces
        .iter()
        .filter(|surface| {
            surface
                .get("definition")
                .and_then(|definition| definition.get("kind"))
                .and_then(serde_json::Value::as_str)
                == Some("helix")
        })
        .count();
    match helices {
        0 => None,
        1 => Some(
            "a helix surface (the swept face of a coil or thread) has no form cadmpeg writes \
             to STEP and is left out: the solid it bounds opens without it, with no volume"
                .to_owned(),
        ),
        n => Some(format!(
            "{n} helix surfaces (the swept faces of coils or threads) have no form cadmpeg \
             writes to STEP and are left out: the solids they bound open without them, with \
             no volume"
        )),
    }
}

/// Names the product cadmpeg left unnamed after the design, as SolidCraft does for files it
/// restates through cadmpeg. The name is reduced to plain STEP string characters.
fn name_unnamed_product(step: String, design: &str) -> String {
    let name: String = design
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect();
    if name.trim().is_empty() || !step.contains(PLACEHOLDER) {
        step
    } else {
        step.replace(PLACEHOLDER, &format!("'{name}'"))
    }
}

/// The product name of our single-part STEP restatement, used by SolidCraft
/// when an Import has no explicit body names. STEP escapes a quote by doubling it.
pub(crate) fn import_name(step: &str) -> Option<String> {
    let product = step.lines().find_map(|line| {
        let (_, definition) = line.split_once('=')?;
        definition.trim_start().strip_prefix("PRODUCT(")
    })?;
    let mut chars = product.trim_start().strip_prefix('\'')?.chars().peekable();
    let mut name = String::new();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
            } else {
                return Some(name);
            }
        }
        name.push(c);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_restatements_keep_the_existing_import_name() {
        let step = "#1 = PRODUCT('synthetic:part#1','Part label','',());";
        let named = component_product_name(step.into(), "Stored solid");
        assert_eq!(import_name(&named).as_deref(), Some("Stored solid"));
        assert!(named.contains("'Part label'"));
        let multi = format!("{step}\n#2 = PRODUCT('second','Second','',());");
        assert_eq!(component_product_name(multi.clone(), "Block"), multi);
    }

    #[test]
    fn retained_product_names_follow_the_component_import_name() {
        let step = "#1 = PRODUCT('source','source','',());";
        let named = component_product_name(step.into(), "Block");
        assert!(named.contains("PRODUCT('Block','Block'"));
        assert_eq!(import_name(&named).as_deref(), Some("Block"));
    }

    #[test]
    fn bounded_imports_preserve_small_text_and_refuse_a_large_body() {
        let model = crate::testing::cube();
        let text = restate(&model, &mut Report::default()).unwrap();
        assert_eq!(
            imports(&model, &text, text.len()).unwrap(),
            vec![text.clone()]
        );
        let err = imports(&model, &text, 1).unwrap_err().to_string();
        assert!(err.contains("body "));
        assert!(err.contains("bytes of STEP"));
        assert!(err.contains("simplify"));
    }

    #[test]
    fn oversized_restatement_splits_at_body_boundaries() {
        let model = two_cubes();
        let text = restate(&model, &mut Report::default()).unwrap();
        let chunks = imports(&model, &text, text.len() - 1).unwrap();
        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|chunk| chunk.len() < text.len()));
        assert!(chunks.iter().all(|chunk| import_name(chunk).is_some()));
    }

    #[test]
    fn oversized_design_of_several_bodies_is_restated_for_splitting() {
        let model = two_cubes();
        let text = restate(&model, &mut Report::default()).unwrap();
        let limit = text.len() - 1;
        assert_eq!(
            restate_with_limit(&model, &mut Report::default(), limit, true).unwrap(),
            text
        );
        // A caller that stores one import still refuses the whole design.
        let err = restate_with_limit(&model, &mut Report::default(), limit, false).unwrap_err();
        assert!(err.to_string().contains("dutchman convert FILE --part N"));
        // One body over the limit on its own cannot be split further.
        let err = restate_with_limit(&model, &mut Report::default(), 32, true).unwrap_err();
        assert!(matches!(err, Error::Encode(_)));
        assert!(err
            .to_string()
            .contains("simplify it in the source application"));
    }

    fn two_cubes() -> Model {
        cubes(2)
    }

    fn cubes(count: u64) -> Model {
        fn renumber(value: &mut serde_json::Value, by: u64) {
            match value {
                serde_json::Value::String(text) => {
                    if let Some((prefix, number)) = text.rsplit_once('#') {
                        if let Ok(number) = number.parse::<u64>() {
                            *text = format!("{prefix}#{}", number + by);
                        }
                    }
                }
                serde_json::Value::Array(values) => {
                    values.iter_mut().for_each(|value| renumber(value, by))
                }
                serde_json::Value::Object(values) => {
                    values.values_mut().for_each(|value| renumber(value, by))
                }
                _ => {}
            }
        }
        let mut model = crate::testing::cube();
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let first = wire["geometry"].clone();
        for copy in 1..count {
            let mut next = first.clone();
            renumber(&mut next, copy * 100000);
            for (key, values) in next.as_object().unwrap() {
                if let (Some(target), Some(extra)) =
                    (wire["geometry"][key].as_array_mut(), values.as_array())
                {
                    target.extend(extra.iter().cloned());
                    // cadmpeg requires every arena in id order.
                    target.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
                }
            }
        }
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model
    }

    #[test]
    fn bounded_step_buffer_counts_but_drops_an_oversized_payload() {
        let mut output = StepBuffer::new(4);
        output.write_all(b"STEP").unwrap();
        assert_eq!(output.bytes, b"STEP");
        assert!(!output.exceeded());
        output.write_all(b"!").unwrap();
        output.write_all(b"more").unwrap();
        assert!(output.exceeded());
        assert_eq!(output.len, 9);
        assert!(output.bytes.is_empty());
    }

    #[test]
    fn restatement_limit_preserves_bytes_and_refuses_one_large_body() {
        let mut model = crate::testing::cube();
        model.name = "Synthetic design with a longer product name".into();
        let mut bytes = Vec::new();
        plan(&model).unwrap().write_to(&mut bytes).unwrap();
        let raw_len = bytes.len();
        let expected = component_product_name(String::from_utf8(bytes).unwrap(), &model.name);
        assert!(expected.len() > raw_len);
        for split in [false, true] {
            // Naming the product must not push an otherwise accepted stream over the limit.
            assert!(matches!(
                restate_with_limit(&model, &mut Report::default(), raw_len, split),
                Err(Error::Encode(_))
            ));
            let actual =
                restate_with_limit(&model, &mut Report::default(), expected.len(), split).unwrap();
            assert_eq!(actual, expected);
            let err = restate_with_limit(&model, &mut Report::default(), 32, split).unwrap_err();
            assert!(matches!(err, Error::Encode(_)));
            let message = err.to_string();
            assert!(message.contains(&format!("needs {raw_len} bytes of STEP")));
            assert!(message.contains("simplify it in the source application"));
        }
    }

    #[test]
    fn solidworks_multiple_shell_regions_are_refused_before_export() {
        let mut model = crate::testing::cube();
        model.source_file = Some("synthetic.SLDPRT".into());
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let shell = wire["geometry"]["regions"][0]["shells"][0].clone();
        let mut extra = wire["geometry"]["shells"][0].clone();
        extra["id"] = serde_json::json!("f3d:brep:shell#999999");
        extra["members"] = serde_json::json!([]);
        wire["geometry"]["shells"]
            .as_array_mut()
            .unwrap()
            .push(extra);
        wire["geometry"]["regions"][0]["shells"] =
            serde_json::json!([shell, "f3d:brep:shell#999999"]);
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        let err = restate(&model, &mut Report::default()).unwrap_err();
        assert!(err.to_string().contains("solid/void relationship"));
        assert!(restatable(&model).is_err());
        model.ir.geometry.bodies[0].kind = cadmpeg_ir::topology::BodyKind::Sheet;
        assert!(geometry_restatable(&model).is_ok());
    }

    fn with_bad_void(model: Model) -> Model {
        with_bad_void_in(model, 0)
    }

    /// A cavity shell with no faces in the region at `region`.
    fn with_bad_void_in(mut model: Model, region: usize) -> Model {
        model.source_file = Some("synthetic.sldprt".into());
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let mut shell = wire["geometry"]["shells"][0].clone();
        shell["id"] = serde_json::json!("f3d:brep:shell#999999");
        shell["members"] = serde_json::json!([]);
        shell["region"] = wire["geometry"]["regions"][region]["id"].clone();
        wire["geometry"]["shells"]
            .as_array_mut()
            .unwrap()
            .push(shell);
        wire["geometry"]["regions"][region]["shells"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!("f3d:brep:shell#999999"));
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model
    }

    // The body whose region holds the cavity shell `with_bad_void` adds.
    fn cavity_body(model: &Model) -> String {
        model
            .ir
            .geometry
            .regions
            .iter()
            .find(|region| {
                region
                    .stated_shells()
                    .any(|shell| shell.as_str() == "f3d:brep:shell#999999")
            })
            .unwrap()
            .body
            .to_string()
    }

    #[test]
    fn void_recovery_keeps_one_solid_and_reports_dropped_body() {
        let model = with_bad_void(two_cubes());
        let mut report = Report::default();
        let reduced = recover_voids(&model, &mut report).unwrap();
        assert_eq!(reduced.ir.geometry.bodies.len(), 1);
        assert!(geometry_plan(&reduced).is_ok());
        assert_eq!(
            report
                .losses()
                .iter()
                .filter(|loss| loss.code.as_deref() == Some("body.voids-not-closed")
                    && loss.severity == Severity::Dropped)
                .count(),
            1
        );
    }

    #[test]
    fn all_void_bodies_keep_the_original_refusal() {
        let model = with_bad_void(crate::testing::cube());
        assert!(recover_voids(&model, &mut Report::default()).is_none());
        assert!(geometry_plan(&model).err().unwrap().to_string().contains("SolidWorks solid regions with voids that STEP cannot write as closed shells are not supported yet"));
    }

    #[test]
    fn void_recovery_preserves_other_parts_and_every_placement() {
        let bad = with_bad_void(two_cubes());
        let good = crate::testing::cube();
        let expected = restate(&good, &mut Report::default()).unwrap();
        let placements: Vec<_> = [0, 1, 0]
            .into_iter()
            .enumerate()
            .map(|(index, part)| dutchman_core::Placement {
                unproven: false,
                name: Some(format!("Occurrence {index}")),
                part,
                transform: [
                    [1.0, 0.0, 0.0, index as f64 * 10.0],
                    [0.0, 1.0, 0.0, 7.0],
                    [0.0, 0.0, 1.0, 3.0],
                ],
                hidden: false,
            })
            .collect();
        let mut root = crate::testing::cube();
        root.assembly = Some(dutchman_core::Assembly {
            own_part: None,
            parts: vec![bad, good].into(),
            definitions: vec![],
            identities: vec![],
            placements: placements.clone(),
            joints: vec![],
            left_out: vec![],
            held: vec![],
            joint_notes: vec![],
            stored_placements: placements
                .iter()
                .map(|placement| placement.transform)
                .collect(),
        });
        let reduced = recover_voids(&root, &mut Report::default()).unwrap();
        let assembly = reduced.assembly.unwrap();
        assert_eq!(assembly.placements, placements);
        assert_eq!(assembly.parts[0].ir.geometry.bodies.len(), 1);
        assert_eq!(
            expected,
            restate(&assembly.parts[1], &mut Report::default()).unwrap()
        );
    }

    #[test]
    fn unknown_void_loss_subject_omits_all_cavity_bodies() {
        let model = with_bad_void(two_cubes());
        let probe = geometry_plan_checked(&model, false).unwrap();
        let mut losses = serde_json::to_value(&probe.report().losses).unwrap();
        for loss in losses.as_array_mut().unwrap() {
            loss.as_object_mut().unwrap().remove("subject");
            loss.as_object_mut().unwrap().remove("entity");
        }
        let losses: Vec<cadmpeg_ir::report::loss::LossNote> =
            serde_json::from_value(losses).unwrap();
        let cavity = cavity_body(&model);
        assert_eq!(
            lost_voids(&model.ir, &losses),
            LostVoids {
                bodies: [cavity].into_iter().collect(),
                unattributed: true,
            }
        );
    }

    type Subject = Box<dyn Fn(&cadmpeg_ir::report::loss::LossNote) -> String>;

    thread_local! {
        static SUBJECT: std::cell::RefCell<Option<Subject>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The subject a test gives a loss: cadmpeg's writer does not state one yet.
    pub(super) fn stated_subject(loss: &cadmpeg_ir::report::loss::LossNote) -> Option<String> {
        SUBJECT.with_borrow(|subject| subject.as_ref().map(|subject| subject(loss)))
    }

    fn with_subject<T>(
        subject: impl Fn(&cadmpeg_ir::report::loss::LossNote) -> String + 'static,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                SUBJECT.set(None);
            }
        }
        let _reset = Reset;
        SUBJECT.set(Some(Box::new(subject)));
        run()
    }

    /// Gives every void loss the region it is about, as the writer is to do.
    fn with_subjects<T>(run: impl FnOnce() -> T) -> T {
        with_subject(
            |loss| {
                let mut words = loss.message.split_whitespace();
                words.find(|word| *word == "region").unwrap();
                words.next().unwrap().to_owned()
            },
            run,
        )
    }

    /// The last body, which `with_bad_void` leaves alone, with a face on a surface that was
    /// not read.
    fn with_open_plain_solid(mut model: Model) -> Model {
        let plain = plain_body(&model);
        let owners = dutchman_core::body_owners(&model.ir).unwrap();
        let face = model
            .ir
            .geometry
            .faces
            .iter()
            .find(|face| owners[face.id.as_str()].contains(&plain))
            .unwrap();
        let surface = face.surface.to_string();
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let row = wire["geometry"]["surfaces"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == surface.as_str())
            .unwrap();
        row["geometry"] = serde_json::json!({"kind": "solved", "value": {"kind": "unknown"}});
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model
    }

    /// The body of the last region: neither `with_bad_void` nor `with_good_void` changes it.
    fn plain_body(model: &Model) -> String {
        model.ir.geometry.regions.last().unwrap().body.to_string()
    }

    /// Two solids, the first with a closed cavity: the shell of a third cube.
    fn with_good_void() -> Model {
        with_good_void_among(3)
    }

    /// [`with_good_void`] made from `count` cubes, which leaves `count - 1` solids.
    fn with_good_void_among(count: u64) -> Model {
        let mut model = cubes(count);
        model.source_file = Some("synthetic.sldprt".into());
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let geometry = &mut wire["geometry"];
        let first = geometry["regions"][0]["id"].clone();
        let gone = geometry["regions"].as_array_mut().unwrap().remove(1);
        let cavity = gone["shells"][0].clone();
        geometry["regions"][0]["shells"]
            .as_array_mut()
            .unwrap()
            .push(cavity.clone());
        for shell in geometry["shells"].as_array_mut().unwrap() {
            if shell["id"] == cavity {
                shell["region"] = first.clone();
            }
        }
        geometry["bodies"]
            .as_array_mut()
            .unwrap()
            .retain(|body| body["id"] != gone["body"]);
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model
    }

    fn count(step: &str, entity: &str) -> usize {
        step.matches(&format!("{entity}(")).count()
    }

    /// Writes the design with nothing to check it, and returns the check it ends with.
    fn converted(model: &Model, report: &mut Report) -> Result<dutchman_core::Check, Error> {
        use dutchman_core::Writer;
        let mut bytes = Vec::new();
        crate::SolidCraftWriter::new()
            .verification(crate::Verification::Off)
            .write(model, &mut bytes, report)?;
        assert!(!bytes.is_empty());
        Ok(report.outcome().unwrap().check.clone())
    }

    fn assert_partial(check: &dutchman_core::Check, says: &str) {
        let dutchman_core::Check::Partial(why) = check else {
            panic!("expected a partial result, not {check:?}");
        };
        assert!(why.contains(says), "{why}");
    }

    fn left_out(report: &Report) -> Vec<String> {
        report
            .losses()
            .iter()
            .filter(|loss| loss.code.as_deref() == Some("body.voids-not-closed"))
            .map(|loss| loss.subject.clone())
            .collect()
    }

    #[test]
    fn an_open_plain_solid_keeps_the_solid_with_good_cavities() {
        let whole = with_good_void();
        let step = restate(&whole, &mut Report::default()).unwrap();
        assert_eq!(count(&step, "BREP_WITH_VOIDS"), 1);
        assert_eq!(count(&step, "MANIFOLD_SOLID_BREP"), 1);

        let model = with_open_plain_solid(whole);
        with_subjects(|| {
            assert!(recover_voids(&model, &mut Report::default()).is_none());
            let step = restate(&model, &mut Report::default()).unwrap();
            assert_eq!(count(&step, "BREP_WITH_VOIDS"), 1);
            assert_eq!(count(&step, "SHELL_BASED_SURFACE_MODEL"), 1);

            let mut report = Report::default();
            let check = converted(&model, &mut report).unwrap();
            assert_partial(&check, "1 of its 2 solids opens as an open surface");
            assert!(left_out(&report).is_empty());
        });
    }

    #[test]
    fn an_open_plain_solid_is_reported_as_without_cavities() {
        // The same part without the cavity: the report says the same of the open solid.
        let mut model = with_open_plain_solid(two_cubes());
        model.source_file = Some("synthetic.sldprt".into());
        let check = converted(&model, &mut Report::default()).unwrap();
        assert_partial(&check, "1 of its 2 solids opens as an open surface");
    }

    #[test]
    fn a_bad_cavity_is_left_out_beside_a_good_plain_solid() {
        let model = with_bad_void(two_cubes());
        let plain = plain_body(&model);
        for subjects in [false, true] {
            let run = || {
                let mut report = Report::default();
                let reduced = recover_voids(&model, &mut report).unwrap();
                assert_eq!(reduced.ir.geometry.bodies.len(), 1);
                assert_eq!(reduced.ir.geometry.bodies[0].id.to_string(), plain);
                assert_eq!(left_out(&report).len(), 1);
            };
            if subjects {
                with_subjects(run);
            } else {
                run();
            }
        }
    }

    #[test]
    fn a_bad_cavity_is_left_out_beside_an_open_plain_solid() {
        let model = with_open_plain_solid(with_bad_void(two_cubes()));
        let (bad, plain) = (cavity_body(&model), plain_body(&model));
        let name = |id: &str| {
            let mut bodies = model.ir.geometry.bodies.iter();
            let body = bodies.find(|body| body.id.as_str() == id).unwrap();
            body.name.clone().unwrap_or_else(|| id.to_owned())
        };
        let run = || {
            let mut report = Report::default();
            let reduced = recover_voids(&model, &mut report).unwrap();
            assert_eq!(reduced.ir.geometry.bodies.len(), 1);
            assert_eq!(reduced.ir.geometry.bodies[0].id.to_string(), plain);
            let left_out = left_out(&report);
            assert_eq!(left_out.len(), 1);
            assert!(left_out[0].starts_with(&format!("body {}", name(&bad))));

            let check = converted(&model, &mut Report::default()).unwrap();
            assert_partial(&check, "it opens as an open surface, not a solid");
        };
        run();
        with_subjects(run);
    }

    #[test]
    fn a_sound_hollow_solid_beside_an_open_body_is_written_as_a_partial_result() {
        let whole = with_good_void();
        let plain = plain_body(&whole);
        let region = whole
            .ir
            .geometry
            .regions
            .iter()
            .find(|region| region.body.as_str() == plain)
            .unwrap()
            .id
            .to_string();
        let model = with_open_plain_solid(whole);
        // No subjects: the writer states none.
        assert!(recover_voids(&model, &mut Report::default()).is_none());
        let step = restate(&model, &mut Report::default()).unwrap();
        assert_eq!(count(&step, "BREP_WITH_VOIDS"), 1);
        assert_eq!(count(&step, "SHELL_BASED_SURFACE_MODEL"), 1);
        let mut lines = VoidSolidLines::default();
        lines.write_all(step.as_bytes()).unwrap();
        assert_eq!(lines.count, 1);

        let mut report = Report::default();
        let check = converted(&model, &mut report).unwrap();
        assert_partial(&check, "1 of its 2 solids opens as an open surface");
        assert!(left_out(&report).is_empty());
        // The open body is named, by its region.
        assert!(report.losses().iter().any(|loss| {
            loss.code.as_deref() == Some("step/topology.region-solid-reduced-to-sheet")
                && loss.detail.contains(&format!("region {region} "))
        }));
    }

    #[test]
    fn a_damaged_hollow_solid_beside_an_open_body_is_still_refused() {
        let model = with_open_plain_solid(with_bad_void(two_cubes()));
        let bad = cavity_body(&model);
        let err = restate(&model, &mut Report::default()).unwrap_err();
        assert!(err.to_string().contains("solid/void relationship"), "{err}");
        // Recovery leaves that solid out: it is never written.
        let reduced = recover_voids(&model, &mut Report::default()).unwrap();
        assert!(reduced
            .ir
            .geometry
            .bodies
            .iter()
            .all(|body| body.id.as_str() != bad));
        let step = restate(&reduced, &mut Report::default()).unwrap();
        assert_eq!(count(&step, "BREP_WITH_VOIDS"), 0);
    }

    #[test]
    fn of_two_hollow_solids_only_the_damaged_one_is_left_out() {
        // Three solids: a sound hollow one, a damaged hollow one and an open plain one.
        let model = with_open_plain_solid(with_bad_void_in(with_good_void_among(4), 1));
        let bad = cavity_body(&model);
        let good = model.ir.geometry.regions[0].body.to_string();
        let probe = geometry_plan_checked(&model, false).unwrap();
        assert_eq!(
            voids_lost(&model, &probe.report().losses),
            LostVoids {
                bodies: [bad.clone()].into_iter().collect(),
                unattributed: false,
            }
        );
        let mut report = Report::default();
        let reduced = recover_voids(&model, &mut report).unwrap();
        assert_eq!(left_out(&report).len(), 1);
        assert_eq!(reduced.ir.geometry.bodies.len(), 2);
        assert!(reduced
            .ir
            .geometry
            .bodies
            .iter()
            .any(|body| body.id.as_str() == good));
        let step = restate(&reduced, &mut Report::default()).unwrap();
        assert_eq!(count(&step, "BREP_WITH_VOIDS"), 1);
        assert_eq!(count(&step, "SHELL_BASED_SURFACE_MODEL"), 1);
    }

    #[test]
    fn void_losses_belong_to_the_solid_their_subject_names() {
        let model = with_open_plain_solid(with_good_void());
        let probe = geometry_plan_checked(&model, false).unwrap();
        let losses = probe.report().losses.clone();
        let geometry = &model.ir.geometry;
        let plain = plain_body(&model);
        let cavity = geometry.regions[0].body.to_string();
        assert_ne!(cavity, plain);
        let owners = dutchman_core::body_owners(&model.ir).unwrap();
        // The solid itself, its region, a shell and a face all name it.
        for body in [&cavity, &plain] {
            let region = geometry
                .regions
                .iter()
                .find(|region| region.body.as_str() == body)
                .unwrap();
            let face = geometry
                .faces
                .iter()
                .find(|face| owners[face.id.as_str()].contains(body))
                .unwrap();
            for id in [
                body.clone(),
                region.id.to_string(),
                region.stated_shells().last().unwrap().to_string(),
                face.id.to_string(),
            ] {
                let lost = with_subject(move |_| id.clone(), || lost_voids(&model.ir, &losses));
                assert!(!lost.unattributed);
                assert_eq!(lost.bodies.contains(&cavity), *body == cavity);
                assert!(!lost.bodies.contains(&plain));
            }
        }
        // A subject that names nothing in the design is as good as none.
        let lost = with_subject(|_| "elsewhere".into(), || lost_voids(&model.ir, &losses));
        assert!(lost.unattributed);
        assert_eq!(lost.bodies, [cavity].into_iter().collect());
    }

    #[test]
    fn a_subject_is_read_from_typed_fields_only() {
        let id = "synthetic:region#1";
        for loss in [
            serde_json::json!({"subject": id}),
            serde_json::json!({"entity": {"kind": "region", "id": id}}),
        ] {
            assert!(subject_strings(&loss).iter().any(|text| text == id));
        }
        assert!(subject_strings(&serde_json::json!({"message": id})).is_empty());
    }

    #[test]
    fn independent_good_body_history_survives_an_omitted_feature() {
        let mut model = with_bad_void(two_cubes());
        let bad = cavity_body(&model);
        let good = model
            .ir
            .geometry
            .bodies
            .iter()
            .find(|body| body.id.to_string() != bad)
            .unwrap()
            .id
            .to_string();
        // Each feature is an imported solid that states the final body it holds.
        let imported = |body: &str| {
            serde_json::json!({"kind":"stored","value":{
                "bodies":[body], "tessellations":[], "origin":{"kind":"imported"},
                "native_options":{}, "source_settings":{}}})
        };
        model = crate::testing::designed(
            model,
            vec![
                crate::testing::design_feature(1, "Bad solid", imported(&bad)),
                crate::testing::design_feature(2, "Good solid", imported(&good)),
            ],
            Vec::new(),
            Vec::new(),
        );
        let mut report = Report::default();
        let reduced = recover_voids(&model, &mut report).unwrap();
        assert_eq!(reduced.ir.design.features.len(), 2);
        let outcome = crate::SolidCraftWriter::new().plan(&reduced, &mut report);
        assert!(
            outcome
                .features
                .iter()
                .any(|feature| feature.name.as_deref() == Some("Bad solid")
                    && feature.reason.as_deref() == Some("it makes a solid that is left out")),
            "{:?} {:?}",
            outcome
                .features
                .iter()
                .map(|f| (&f.name, &f.status, &f.reason))
                .collect::<Vec<_>>(),
            report.losses()
        );
        assert!(outcome
            .features
            .iter()
            .any(|feature| feature.name.as_deref() == Some("Good solid")
                && feature.status == dutchman_core::FeatureStatus::Mapped));
    }

    #[test]
    fn passing_design_retains_identical_step_bytes() {
        let model = two_cubes();
        let before = restate(&model, &mut Report::default()).unwrap();
        assert!(recover_voids(&model, &mut Report::default()).is_none());
        assert_eq!(before, restate(&model, &mut Report::default()).unwrap());
    }

    #[test]
    fn only_losses_that_break_a_void_refuse_a_multi_shell_region() {
        assert!(loses_void_relationship(
            "step/topology.region-omitted-void-shell"
        ));
        assert!(loses_void_relationship(
            "step/topology.region-solid-reduced-to-sheet"
        ));
        assert!(!loses_void_relationship(
            "step/topology.face-no-writable-bounds"
        ));
    }

    #[test]
    fn default_import_names_read_the_written_product_and_escaped_quotes() {
        assert_eq!(
            import_name("#1 = PRODUCT('Bracket','id','',());"),
            Some("Bracket".into())
        );
        assert_eq!(
            import_name("#1=PRODUCT('Ray''s bracket','id','',());"),
            Some("Ray's bracket".into())
        );
        assert_eq!(import_name("#1=PRODUCT('unfinished"), None);
        assert_eq!(import_name("#1=MANIFOLD_SOLID_BREP('',#2);"), None);
    }

    /// A tetrahedron's STEP faces: `drop` leaves the named face out of the closed shell.
    fn tetrahedron(drop: Option<usize>) -> String {
        let faces = [(10, 20), (11, 21), (12, 22), (13, 23)];
        let mut text = String::new();
        // Edges 1..=6; each face is a loop of three oriented edges.
        let loops = [[1, 2, 3], [1, 4, 5], [2, 5, 6], [3, 4, 6]];
        for (i, (face, lp)) in faces.iter().enumerate() {
            text += &format!("#{} = ADVANCED_FACE('',(#{}),#90,.T.);\n", face, lp + 100);
            text += &format!("#{} = FACE_OUTER_BOUND('',#{},.T.);\n", lp + 100, lp);
            let edges: Vec<String> = loops[i]
                .iter()
                .enumerate()
                .map(|(k, e)| {
                    text += &format!(
                        "#{} = ORIENTED_EDGE('',*,*,#{},.T.);\n",
                        lp * 10 + k as i32,
                        e
                    );
                    format!("#{}", lp * 10 + k as i32)
                })
                .collect();
            text += &format!("#{} = EDGE_LOOP('',({}));\n", lp, edges.join(","));
        }
        let listed: Vec<String> = faces
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != drop)
            .map(|(_, (face, _))| format!("#{face}"))
            .collect();
        text + &format!("#99 = CLOSED_SHELL('',({}));\n", listed.join(","))
    }

    #[test]
    fn a_closed_shell_missing_a_face_is_counted_by_its_unpaired_edges() {
        assert_eq!(open_closed_shells(&tetrahedron(None)), (0, 0));
        assert_eq!(open_closed_shells(&tetrahedron(Some(3))), (1, 3));
    }

    #[test]
    fn an_incomplete_shell_report_does_not_change_the_written_geometry() {
        let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
        // Leave the shell's face list alone: one referenced face is absent.
        // cadmpeg writes the surviving faces as an open sheet and reports the
        // reduction; diagnostics must preserve that output exactly.
        ir.geometry.faces.pop();
        let model = Model {
            ir: ir.into(),
            fidelity: None,
            name: "Synthetic incomplete cube".into(),
            source_file: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
            assembly: None,
        };
        let mut original = Vec::new();
        plan(&model).unwrap().write_to(&mut original).unwrap();
        let original = component_product_name(String::from_utf8(original).unwrap(), &model.name);
        let mut report = Report::default();
        let written = restate(&model, &mut report).unwrap();
        assert_eq!(written, original);
        assert!(written.contains("SHELL_BASED_SURFACE_MODEL"));
        assert_eq!(open_closed_shells(&written), (0, 0));
        assert!(report.losses().iter().any(|loss| {
            loss.stage == Stage::Write
                && loss.severity == Severity::Degraded
                && loss.subject == "geometry"
                && loss
                    .detail
                    .starts_with("1 solid region converted to an open sheet")
        }));
        assert!(!report.losses().iter().any(|loss| loss
            .detail
            .contains("closed shell(s) in the STEP restatement")));
    }

    #[test]
    fn an_unknown_surface_opens_a_closed_input_and_names_the_part() {
        assert_unwritten_surface_names_part(serde_json::json!({
            "kind": "solved", "value": {"kind": "unknown"}
        }));
    }

    #[test]
    fn an_unresolved_procedural_surface_names_the_part_written_open() {
        assert_unwritten_surface_names_part(serde_json::json!({
            "kind": "procedural",
            "value": {"construction": "synthetic:cover:procedural_surface#missing"}
        }));
    }

    fn assert_unwritten_surface_names_part(surface: serde_json::Value) {
        let ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut wire = dutchman_core::ir_wire::to_value(&ir).unwrap();
        wire["geometry"]["surfaces"][0]["geometry"] = surface;
        let model = Model {
            ir: dutchman_core::ir_wire::from_value(wire).unwrap().into(),
            fidelity: None,
            name: "Synthetic cover".into(),
            source_file: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
            assembly: None,
        };
        let mut report = Report::default();
        let text = restate(&model, &mut report).unwrap();
        assert!(text.contains("OPEN_SHELL"));
        assert!(!text.contains("MANIFOLD_SOLID_BREP"));
        assert_eq!(text.matches("ADVANCED_FACE(").count(), 5);
        assert!(report.losses().iter().any(|loss| {
            loss.stage == Stage::Write
                && loss.severity == Severity::Degraded
                && loss.code.as_deref() == Some("geometry/solid-written-open")
                && loss.detail.contains("in part \"Synthetic cover\"")
                && loss.detail.contains("converted to an open sheet")
        }));
    }

    #[test]
    fn a_solid_reduced_to_a_sheet_gets_a_counted_degraded_loss() {
        let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let removed = ir.geometry.edges[0].curve().unwrap().clone();
        ir.geometry.edges[0].carrier = cadmpeg_ir::topology::EdgeCarrier::Free;
        ir.geometry.curves.retain(|curve| curve.id != removed);
        let model = Model {
            ir: ir.into(),
            fidelity: None,
            name: "Synthetic open cube".into(),
            source_file: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
            assembly: None,
        };
        let mut report = Report::default();
        let step = restate(&model, &mut report).unwrap();
        assert!(step.contains("SHELL_BASED_SURFACE_MODEL"));
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.severity == Severity::Degraded
                && loss.stage == Stage::Write
                && loss.subject == "geometry"
                && loss
                    .detail
                    .starts_with("1 solid region converted to an open sheet")));
        let mut sheet = model;
        sheet.ir.geometry.bodies[0].kind = cadmpeg_ir::topology::BodyKind::Sheet;
        let mut report = Report::default();
        restate(&sheet, &mut report).unwrap();
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("solid region converted")));
    }

    #[test]
    fn names_the_placeholder_product_after_the_design() {
        let step =
            "FILE_NAME('cadmpeg_model');\n#1=PRODUCT('cadmpeg_model','cadmpeg_model','',(#2));";
        assert_eq!(
            name_unnamed_product(step.to_owned(), "Bracket v2"),
            "FILE_NAME('Bracket v2');\n#1=PRODUCT('Bracket v2','Bracket v2','',(#2));"
        );
    }

    #[test]
    fn keeps_the_placeholder_when_the_name_has_no_plain_characters() {
        let step = "PRODUCT('cadmpeg_model')";
        assert_eq!(name_unnamed_product(step.to_owned(), "'''"), step);
    }

    #[test]
    fn strips_quotes_from_the_design_name() {
        let step = "PRODUCT('cadmpeg_model')";
        assert_eq!(
            name_unnamed_product(step.to_owned(), "it's"),
            "PRODUCT('its')"
        );
    }
}
