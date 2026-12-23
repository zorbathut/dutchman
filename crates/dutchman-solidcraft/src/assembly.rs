//! Assemblies, as SolidCraft components and occurrences.
//!
//! Each part becomes a component holding the part's feature history, when it maps and checks
//! out as a single part's would, followed by its geometry as a suppressed Import unless the
//! history already is that geometry; else its geometry as a live Import. A part that repeats
//! one written earlier in the assembly (see [`crate::repeats`]) places that component. Each
//! sub-assembly
//! becomes a component whose own parts are components beneath it. Each placement becomes an
//! occurrence of the placed component inside the component of the assembly that places it
//! (the root for the top assembly), at the placement's transform.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Most hidden-occurrence paths written: a hidden occurrence deep inside components placed
/// many times can be reached many ways.
const MAX_HIDDEN_PATHS: usize = 4096;

use dutchman_core::design_history::states::measures::DesignStates;
use dutchman_core::placement::{compose, rigid, IDENTITY};
use dutchman_core::{Assembly, Motion};
use dutchman_core::{
    Check, Error, FeatureOutcome, FeatureStatus, Mode, Model, Outcome, PartHistory, Report,
    Severity, Stage,
};
use serde_json::{json, Value};

use crate::container::{split_import, Container};
use crate::document::{column_major, component_name, feature_name, import_feature, Live, ORIGINAL};
use crate::repeats::{self, PartPath};
use crate::{history, step, verify, SolidCraftWriter, FORMAT, HISTORY};

/// Public callers may build an assembly without the core's read report. Account for
/// reverse bindings that slicing could not attach to any of its component definitions.
fn report_appearance_bindings(model: &Model, report: &mut Report) -> bool {
    fn kept(model: &Model, ids: &mut BTreeSet<String>) {
        if let Some(assembly) = &model.assembly {
            for part in &assembly.parts {
                kept(part, ids);
            }
        } else {
            ids.extend(
                model
                    .ir
                    .model
                    .appearance_bindings
                    .iter()
                    .map(|b| b.id.to_string()),
            );
        }
    }
    fn parents(model: &Model, ids: &BTreeSet<String>, report: &mut Report) {
        let Some(assembly) = &model.assembly else {
            return;
        };
        for binding in &model.ir.model.appearance_bindings {
            if ids.contains(binding.id.as_str()) {
                continue;
            }
            let detail = model.unplaced_appearance_binding(binding);
            if !report
                .losses()
                .iter()
                .any(|loss| loss.subject == "appearance" && loss.detail.ends_with(&detail))
            {
                report.push_appearance(model.unplaced_appearance_cause(binding), detail);
            }
        }
        for part in &assembly.parts {
            parents(part, ids, report);
        }
    }
    let mut ids = BTreeSet::new();
    kept(model, &mut ids);
    parents(model, &ids, report);
    !ids.is_empty()
}

fn unwritten_appearances(part: &Model, report: &mut Report) {
    for binding in &part.ir.model.appearance_bindings {
        let cause = match part.unplaced_appearance_cause(binding) {
            dutchman_core::AppearanceLoss::Other
                if matches!(
                    binding.target.entity,
                    cadmpeg_ir::appearance::AppearanceTarget::Body(_)
                        | cadmpeg_ir::appearance::AppearanceTarget::Face(_)
                ) =>
            {
                dutchman_core::AppearanceLoss::UnwritableBody
            }
            cause => cause,
        };
        report.push_appearance(
            cause,
            format!(
                "Appearance binding {} is left out: its component has no written geometry",
                binding.id
            ),
        );
    }
}

fn planned_work(
    assembly: &Assembly,
    repeats: &BTreeMap<PartPath, PartPath>,
    path: &mut PartPath,
    total: &mut u64,
    weight: &mut u64,
    scope: (usize, &str),
    progress: &dutchman_core::Progress<'_>,
) {
    for (index, part) in assembly.parts.iter().enumerate() {
        path.push(index);
        progress.plan_part_assembly(part, scope.0, scope.1, assembly.parts.len() as u64);
        if !repeats.contains_key(path) {
            *total = total.saturating_add(1);
            *weight = weight.saturating_add((part.ir.design.features.len() as u64).max(1));
            if let Some(sub) = &part.assembly {
                planned_work(
                    sub,
                    repeats,
                    path,
                    total,
                    weight,
                    (std::ptr::from_ref(part) as usize, &part.name),
                    progress,
                );
            }
        }
        path.pop();
    }
}

/// Writes `assembly`, the assembly `model` places, as a SolidCraft design container, and
/// records what became of its parts' histories.
pub(crate) fn write(
    writer: &SolidCraftWriter,
    model: &Model,
    assembly: &Assembly,
    report: &mut Report,
    progress: Option<&dutchman_core::Progress<'_>>,
) -> Result<Vec<u8>, Error> {
    // Use the source catalog before mirrored definitions are added or repeats shared.
    for part in dutchman_core::parts::empty_parts(model) {
        report.push(
            Severity::Degraded,
            format!("part {}", part.number),
            format!(
                "placed as an empty component: \"{}\": {}",
                part.name,
                part.cause.words()
            ),
        );
    }
    let admitted = crate::placements::prepare(assembly, writer.joints, report)?;
    let assembly = &admitted;
    report.set_completeness(assembly.completeness());
    if writer.joints {
        joint_notes(assembly, report);
    } else {
        report.push(
            Severity::Info,
            "joints",
            "assembly joints left out by choice; selected placements retained",
        );
    }
    let has_appearances = report_appearance_bindings(model, report);
    let repeats = repeats::find(assembly);
    if !repeats.is_empty() {
        report.push(
            Severity::Info,
            "assembly",
            format!(
                "{} repeated {word_component} written once: each places the definition it repeats",
                repeats.len(),
                word_component = if repeats.len() == 1 {
                    "component"
                } else {
                    "components"
                }
            ),
        );
    }
    if let Some(p) = progress {
        // Feature counts are available in the resolved plan; a design without history
        // (including an assembly container) costs one unit. Repeated definitions cost once.
        let mut total = 1u64;
        let mut weight = (model.ir.design.features.len() as u64).max(1);
        planned_work(
            assembly,
            &repeats,
            &mut Vec::new(),
            &mut total,
            &mut weight,
            (0, &model.name),
            p,
        );
        p.plan_work(total, weight);
    }
    let source_losses = report.losses().to_vec();
    if let Some(p) = progress {
        p.begin_assembly_for(0, &model.name, assembly.parts.len() as u64);
    }
    let stored = DesignStates::new(model, &source_losses, true);
    let prepared = prepare_parts(writer, assembly, &repeats, report);
    let mut builder = Builder {
        progress,
        source_losses,
        design_file: model.source_file.clone(),
        writer,
        design: &stored,
        prepared,
        container: Container::empty(),
        report,
        next_id: 1,
        components: Vec::new(),
        occurrences: Vec::new(),
        features: Vec::new(),
        params: Vec::new(),
        sheet_rules: Vec::new(),
        taken: BTreeSet::new(),
        looks: BTreeMap::new(),
        face_looks: Vec::new(),
        has_appearances,
        bodies: history::BodyNames::default(),
        names: Vec::new(),
        placed: BTreeMap::new(),
        repeats,
        written: BTreeMap::new(),
        path: Vec::new(),
        histories: Vec::new(),
        outcomes: Vec::new(),
        inner: BTreeMap::new(),
        placements: BTreeMap::new(),
        groups: Vec::new(),
        own_group: None,
        hidden: BTreeSet::new(),
        partial_hidden: BTreeSet::new(),
        reference_sketches: Vec::new(),
        emitted_sketches: BTreeMap::new(),
        design_rows: None,
        slice_sketches: BTreeMap::new(),
        definition_components: BTreeMap::new(),
        written_sketches: BTreeSet::new(),
        unused_sketches: Vec::new(),
        hidden_bodies: Vec::new(),
    };
    let top = builder.assembly(assembly, 0)?;
    builder.hold(&assembly.held, &top);
    let joints = if writer.joints {
        builder.joints(assembly, &top)
    } else {
        Vec::new()
    };
    if builder.features.is_empty() && !crate::geometry_free_assembly(model) {
        return Err(Error::Encode(
            "none of the assembly's parts has geometry SolidCraft can import".to_owned(),
        ));
    }
    let start = builder.features.len();
    let mut hidden = builder.sketches(model);
    hidden.append(&mut builder.reference_sketches);
    hidden.append(&mut builder.unused_sketches);
    if builder.features.len() > start {
        let own = builder
            .own_group
            .and_then(|index| builder.groups.get_mut(index));
        match own {
            Some((_, range)) if range.end == start => range.end = builder.features.len(),
            _ => {
                let base = builder
                    .own_group
                    .and_then(|index| builder.groups.get(index))
                    .map(|(name, _)| name.clone())
                    .unwrap_or_else(|| component_name(&model.name));
                let name = builder.unique(base);
                builder.groups.push((name, start..builder.features.len()));
            }
        }
    }
    let groups = builder.timeline_groups();
    history::base::store(&mut builder.features, &mut builder.container)?;
    let mut doc = json!({
        "format": FORMAT,
        "name": model.name,
        "units": "mm",
        // Filled in last, by moving the rows: `json!` would copy them.
        "params": null,
        "next_id": builder.next_id,
        "components": null,
        "occurrences": null,
        "features": null,
    });
    let mut appearances = serde_json::Map::new();
    if let (false, Some(fields)) = (groups.is_empty(), doc.as_object_mut()) {
        fields.insert("timeline_groups".to_owned(), json!(groups));
    }
    if !builder.looks.is_empty() {
        let looks = std::mem::take(&mut builder.looks).into_iter().collect();
        appearances.insert("bodies".to_owned(), Value::Object(looks));
    }
    if !builder.face_looks.is_empty() {
        let faces = std::mem::take(&mut builder.face_looks);
        appearances.insert("faces".to_owned(), Value::Array(faces));
    }
    if let (false, Some(fields)) = (appearances.is_empty(), doc.as_object_mut()) {
        fields.insert("appearances".to_owned(), Value::Object(appearances));
    }
    if let (Some(first), Some(fields)) = (builder.sheet_rules.first(), doc.as_object_mut()) {
        fields.insert(
            "sheet".to_owned(),
            json!({"active": first.get("name"), "rules": builder.sheet_rules}),
        );
    }
    if let (false, Some(fields)) = (joints.is_empty(), doc.as_object_mut()) {
        fields.insert("assembly".to_owned(), json!({"joints": joints}));
    }
    let (hidden_occurrences, left_shown) = hidden_paths(
        &builder.occurrences,
        &builder.placements,
        &builder.hidden,
        MAX_HIDDEN_PATHS,
    );
    if left_shown != 0 {
        let kind = if builder.partial_hidden.is_empty() {
            "placements the source hides"
        } else {
            "source-hidden or editable-history placements"
        };
        builder.report.push(
            Severity::Degraded,
            "visibility",
            format!(
                "{left_shown} or more {kind} are left shown: hidden \
                 placements are written up to {MAX_HIDDEN_PATHS}"
            ),
        );
    }
    let partial_count = hidden_occurrences
        .iter()
        .filter(|path| {
            path.last()
                .is_some_and(|id| builder.partial_hidden.contains(id))
        })
        .count();
    let source_count = hidden_occurrences.len().saturating_sub(partial_count);
    if source_count != 0 {
        builder.report.push(
            Severity::Info,
            "visibility",
            format!("{source_count} component {word_placement} the source hides {verb_placement} placed hidden",
                word_placement = if source_count == 1 { "placement" } else { "placements" },
                verb_placement = if source_count == 1 { "is" } else { "are" }),
        );
    }
    if partial_count != 0 {
        builder.report.push(
            Severity::Info,
            "visibility",
            format!("{partial_count} editable-history component {word_placement} {verb_placement} placed hidden",
                word_placement = if partial_count == 1 { "placement" } else { "placements" },
                verb_placement = if partial_count == 1 { "is" } else { "are" }),
        );
    }
    let mut visibility = serde_json::Map::new();
    if !hidden.is_empty() {
        visibility.insert("hidden_sketches".to_owned(), json!(hidden));
    }
    if !hidden_occurrences.is_empty() {
        visibility.insert("hidden_occurrences".to_owned(), json!(hidden_occurrences));
    }
    let hidden_bodies = placed_body_names(
        &builder.occurrences,
        &builder.hidden_bodies,
        MAX_HIDDEN_PATHS,
    );
    if !hidden_bodies.is_empty() {
        visibility.insert("hidden_bodies".to_owned(), json!(hidden_bodies));
    }
    if let (false, Some(fields)) = (visibility.is_empty(), doc.as_object_mut()) {
        fields.insert("visibility".to_owned(), Value::Object(visibility));
    }
    let before = builder.outcomes.len();
    if !builder.writer.import_only {
        let projected = builder
            .design_rows
            .get_or_insert_with(|| design_rows(model));
        retain_unassigned_rows(model, projected, &mut builder.outcomes);
    }
    if blocked_since(&builder.outcomes, before) {
        builder
            .histories
            .push((model.name.clone(), unassigned_check()));
    }
    let result = rooted(
        model,
        builder.writer.import_only,
        outcome(&builder.histories, builder.outcomes),
    );
    crate::state_tolerances(builder.report, &result);
    builder.report.set_outcome(result);
    if let Some(fields) = doc.as_object_mut() {
        for (name, rows) in [
            ("params", builder.params),
            ("components", builder.components),
            ("occurrences", builder.occurrences),
            ("features", builder.features),
        ] {
            fields.insert(name.to_owned(), Value::Array(rows));
        }
    }
    builder.container.finish(&doc)
}

/// The body names an import feature lists.
fn body_names_of(feature: &Value) -> Vec<String> {
    feature
        .get("body_names")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Every path from the design to a hidden occurrence, as SolidCraft hides occurrences: the
/// occurrence ids from the root down. A hidden occurrence inside a component placed more than
/// once is hidden in each placement of it. At most `cap` paths are made; the second value
/// counts the paths left out past it (at least that many: making them stops at the cap).
/// The world names SolidCraft gives each placement of the bodies in `bodies` ((component, body
/// name)): the body's own name at the component's first placement, and `name (A/B)` at any
/// other, A/B being the occurrence names along its path from the root (SolidCraft's
/// `Document::world_body_name`). At most `cap` names per body.
fn placed_body_names(occurrences: &[Value], bodies: &[(u64, String)], cap: usize) -> Vec<String> {
    struct Occurrence<'a> {
        id: u64,
        parent: u64,
        component: u64,
        name: &'a str,
    }
    let rows: Vec<Occurrence> = occurrences
        .iter()
        .filter_map(|o| {
            Some(Occurrence {
                id: o.get("id")?.as_u64()?,
                parent: o.get("parent")?.as_u64()?,
                component: o.get("component")?.as_u64()?,
                name: o.get("name").and_then(Value::as_str).unwrap_or(""),
            })
        })
        .collect();
    // Every path from the root to a placement of `component`, outermost occurrence first.
    let paths_to = |component: u64| -> Vec<Vec<&Occurrence>> {
        let mut done = Vec::new();
        let mut partial: Vec<Vec<&Occurrence>> = rows
            .iter()
            .filter(|o| o.component == component)
            .map(|o| vec![o])
            .collect();
        for _ in 0..=rows.len() {
            let mut next = Vec::new();
            for path in partial {
                let Some(parent) = path.first().map(|o| o.parent) else {
                    continue;
                };
                if parent == 0 {
                    done.push(path);
                    continue;
                }
                for outer in rows.iter().filter(|o| o.component == parent) {
                    // Each partial path ends in at least one path, so a wide fan-out of
                    // placements per level is cut here rather than growing round on round.
                    if next.len() >= cap {
                        break;
                    }
                    if !path.iter().any(|o| o.id == outer.id) {
                        let mut longer = vec![outer];
                        longer.extend(path.iter().copied());
                        next.push(longer);
                    }
                }
            }
            if next.is_empty() || done.len() >= cap {
                break;
            }
            partial = next;
        }
        done
    };
    // The path of a component's first placement: its first occurrence, inside the first
    // placement of the component that occurrence sits in.
    let first_path = |component: u64| -> Vec<u64> {
        let mut path = Vec::new();
        let mut c = component;
        for _ in 0..=rows.len() {
            if c == 0 {
                break;
            }
            let Some(o) = rows.iter().find(|o| o.component == c) else {
                break;
            };
            path.insert(0, o.id);
            c = o.parent;
        }
        path
    };
    let mut names = Vec::new();
    for (component, body) in bodies {
        let first = first_path(*component);
        let mut paths = paths_to(*component);
        paths.truncate(cap);
        if paths.is_empty() {
            paths.push(Vec::new());
        }
        for path in paths {
            let ids: Vec<u64> = path.iter().map(|o| o.id).collect();
            let name = if path.is_empty() || ids == first {
                body.clone()
            } else {
                let label: Vec<&str> = path.iter().map(|o| o.name).collect();
                format!("{body} ({})", label.join("/"))
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn hidden_paths(
    occurrences: &[Value],
    placements: &BTreeMap<u64, (u64, [[f64; 4]; 3])>,
    hidden: &BTreeSet<u64>,
    cap: usize,
) -> (Vec<Vec<u64>>, usize) {
    let parent_of: BTreeMap<u64, u64> = occurrences
        .iter()
        .filter_map(|o| Some((o.get("id")?.as_u64()?, o.get("parent")?.as_u64()?)))
        .collect();
    let mut paths = Vec::new();
    let mut left = 0usize;
    for &id in hidden {
        // Paths from the root to `id`, built upwards: each placement of the component the
        // occurrence sits in leads one level out.
        let mut partial = vec![vec![id]];
        for _ in 0..=occurrences.len() {
            let mut next = Vec::new();
            for path in partial {
                let Some(&parent) = path.first().and_then(|first| parent_of.get(first)) else {
                    continue;
                };
                if parent == 0 {
                    if paths.len() < cap {
                        paths.push(path);
                    } else {
                        left += 1;
                    }
                    continue;
                }
                for (&outer, &(component, _)) in placements {
                    if component == parent && !path.contains(&outer) {
                        let mut longer = vec![outer];
                        longer.extend(&path);
                        next.push(longer);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            // Past the cap, the paths still being made are left out too.
            if paths.len() + next.len() > cap.saturating_mul(2) {
                left += next.len();
                break;
            }
            partial = next;
        }
    }
    paths.sort();
    paths.dedup();
    (paths, left)
}

/// The name of the part or sub-assembly that placement indices lead to, for a message.
fn joined_part(assembly: &Assembly, path: &[usize]) -> String {
    let mut level = Some(assembly);
    let mut name = None;
    for index in path {
        let Some((placement, part)) = level.and_then(|level| {
            let placement = level.placements.get(*index)?;
            Some((placement, level.parts.get(placement.part)?))
        }) else {
            return "a part with no name".to_owned();
        };
        name = Some(placement.name.as_deref().unwrap_or(&part.name));
        level = part.assembly.as_ref();
    }
    name.map_or_else(
        || "the top assembly".to_owned(),
        |name| format!("\"{name}\""),
    )
}

/// Reports each joint the assembly leaves out or changes: SolidCraft gets the joints Dutchman
/// converted and no other.
fn joint_notes(assembly: &Assembly, report: &mut Report) {
    for note in &assembly.joint_notes {
        report.push(Severity::Dropped, "joints", note.text.clone());
    }
}

/// What writing an assembly would do with its parts' histories, without restating geometry,
/// writing anything or running SolidCraft.
pub(crate) fn plan(
    writer: &SolidCraftWriter,
    model: &Model,
    assembly: &Assembly,
    report: &mut Report,
) -> Outcome {
    if writer.joints {
        joint_notes(assembly, report);
    } else {
        report.push(
            Severity::Info,
            "joints",
            "assembly joints left out by choice; selected placements retained",
        );
    }
    let mut checks = Vec::new();
    let mut features = Vec::new();
    let repeats = repeats::find(assembly);
    let mut parts = Vec::new();
    repeats::leaves(assembly, &repeats, &mut Vec::new(), &mut parts);
    plan_parts(
        writer,
        &parts,
        model.source_file.as_deref(),
        report,
        &mut checks,
        &mut features,
    );
    let projected = if writer.import_only {
        dutchman_core::FeatureRows::default()
    } else {
        design_rows(model)
    };
    if writer.sketches && !writer.import_only {
        let wire = history::SketchWire::new();
        let (kept, _) = history::sketches_where(model, &wire, report, &|_| true);
        let mut emitted = BTreeMap::<String, Vec<u64>>::new();
        for feature in &kept.features {
            if let Some((id, source)) = feature
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| Some((id, kept.sketch_sources.get(&id)?)))
            {
                emitted.entry(source.clone()).or_default().push(id);
            }
        }
        let mut rows = independent_sketch_outcomes(model, &wire, &emitted, &features);
        if !rows.is_empty() {
            crate::output_links::not_written(&mut rows);
            let check = sketches_check(writer);
            let mut part = part_history(model, &rows, check.clone());
            part.name = format!("{} independent sketches", model.name);
            let name = part.name.clone();
            report.push_part(part);
            checks.push((name, check));
            features.extend(rows);
        }
    }
    let before = features.len();
    retain_unassigned_rows(model, &projected, &mut features);
    if blocked_since(&features, before) {
        checks.push((model.name.clone(), unassigned_check()));
    }
    rooted(model, writer.import_only, outcome(&checks, features))
}

/// Why the design's own sketches, retained as editable sketches with no bodies, are checked.
const SKETCHES_AT_OPENING: &str = "independent editable sketches retained: no bodies to compare; \
     the final check that the design opens replays them";

/// The design's own retained sketches have no source bodies to compare with. They are in the
/// written design, so when SolidCraft checks it, the final opening check replays them and names
/// any that fails: they are then no reason to call the assembly's history unchecked. With no
/// such check, nothing replays them, and that is said.
fn sketches_check(writer: &SolidCraftWriter) -> Check {
    if let Some(why) = writer.memory_refusal() {
        return Check::Unverified(format!(
            "independent editable sketches retained; not replayed: {why}"
        ));
    }
    match writer.selected_evaluator(&writer.verification) {
        Ok(_) => Check::NotApplicable(SKETCHES_AT_OPENING.to_owned()),
        Err(why) => Check::Unverified(format!(
            "independent editable sketches retained; not replayed: {why}"
        )),
    }
}

/// An assembly whose own history is held only in its root's design layer (CADIR v11), which no
/// part's slice carries: when nothing else was written, that unmapped history is the stop.
fn rooted(model: &Model, import_only: bool, mut result: Outcome) -> Outcome {
    if !import_only
        && matches!(result.check, Check::NotApplicable(_))
        && crate::design_history_to_rebuild(model)
    {
        result.check = Check::Flattened(crate::history::DESIGN_ONLY_UNMAPPED.to_owned());
    }
    result
}

fn plan_parts(
    writer: &SolidCraftWriter,
    parts: &[&Model],
    design_file: Option<&str>,
    report: &mut Report,
    checks: &mut Vec<(String, Check)>,
    features: &mut Vec<FeatureOutcome>,
) {
    for part in parts {
        if writer
            .plan_deadline
            .is_some_and(|deadline| dutchman_core::time::Instant::now() >= deadline)
        {
            return;
        }
        // Leaves whose geometry cannot be written contribute no written history.
        if writer.import_only || step::restatable(part).is_err() {
            continue;
        }
        let file = part.source_file.as_deref().unwrap_or(&part.name);
        let mut part_report = Report::default();
        let mut mapping = history::map_until(
            part,
            &mut part_report,
            writer.resolved_version(),
            writer.sketches,
            &own_losses(&part.name, report.losses()),
            writer.plan_deadline,
        );
        writer.plan_blends(&mut mapping);
        mapping.withdraw_notes(&mut part_report);
        crate::output_links::not_written(&mut mapping.features);
        features.extend(mapping.features.iter().cloned().map(|mut feature| {
            feature.name = Some(format!("{file}: {}", feature.name.unwrap_or_default()));
            feature
        }));
        let check = match &mapping.result {
            Ok(history) if history.stop.is_some() => {
                Check::Partial(crate::partial_summary(history))
            }
            Ok(_) => Check::Unverified("not checked: inspect writes nothing".to_owned()),
            Err(reason) => unwritten(
                part,
                &mapping.features,
                reason.clone(),
                history_left_out(report, part, design_file),
            ),
        };
        report.push_part(part_history(part, &mapping.features, check));
        match mapping.result {
            Ok(ref history) if history.stop.is_some() => {
                report.append_prefixed(part_report, file);
                report.push(
                    Severity::Degraded,
                    HISTORY,
                    format!("{file}: {}", crate::partial_summary(history)),
                );
                checks.push((
                    part.name.clone(),
                    Check::Partial(format!(
                        "{}; prefix unverified: inspect writes nothing",
                        crate::partial_summary(history)
                    )),
                ));
            }
            Ok(_) => {
                report.append_prefixed(part_report, file);
                checks.push((
                    part.name.clone(),
                    Check::Unverified("not checked: inspect writes nothing".to_owned()),
                ));
            }
            Err(reason) if !mapping.features.is_empty() => {
                report.append_prefixed(part_report, file);
                report.push(
                    Severity::Info,
                    HISTORY,
                    format!("{file}: flattened: {reason}"),
                );
                checks.push((part.name.clone(), Check::Flattened(reason)));
            }
            Err(_) => report.append_prefixed(part_report, file),
        }
    }
}

/// What became of `part`'s history, from its features and its check.
fn part_history(part: &Model, features: &[FeatureOutcome], check: Check) -> PartHistory {
    let counted = features
        .iter()
        .filter(|f| f.status != FeatureStatus::LeftOut);
    PartHistory {
        name: part.name.clone(),
        check,
        mapped: counted
            .clone()
            .filter(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::NotNeeded))
            .count(),
        rebuilt: counted
            .clone()
            .filter(|f| f.status == FeatureStatus::Mapped && !f.reapplied)
            .count(),
        reapplied: counted
            .clone()
            .filter(|f| f.status == FeatureStatus::Mapped && f.reapplied)
            .count(),
        unchecked: counted
            .clone()
            .filter(|f| f.status == FeatureStatus::Mapped && f.body_unchecked && !f.reapplied)
            .count(),
        needing: counted
            .clone()
            .filter(|f| f.status != FeatureStatus::NotNeeded)
            .count(),
        total: counted.count(),
    }
}

/// Why the decoder left out the history of `part` and wrote its geometry alone, when it did. A
/// design read from a file of its own states its own loss under that file. A component embedded
/// in the design's file has none of its own: it shares the design's, which says why no part of
/// the design has history, not that the design carries none.
fn history_left_out<'r>(
    report: &'r Report,
    part: &Model,
    design_file: Option<&str>,
) -> Option<&'r str> {
    let file = part.source_file.as_deref().unwrap_or(&part.name);
    report.history_left_out(Some(file)).or_else(|| {
        if part.source_file.as_deref() == design_file {
            report.history_left_out(None)
        } else {
            None
        }
    })
}

/// The check of a part whose history was not written for `reason`: flattened when it has
/// source features, including features held only in its design layer, else none applies.
fn unwritten(
    part: &Model,
    features: &[FeatureOutcome],
    reason: String,
    left_out: Option<&str>,
) -> Check {
    // The decoder left this part's history out and wrote its geometry alone: that is its stop.
    if let Some(why) = left_out {
        return Check::Flattened(why.to_owned());
    }
    if features.is_empty() && !crate::design_history_to_rebuild(part) {
        Check::NotApplicable(reason)
    } else {
        Check::Flattened(reason)
    }
}

/// Parts and why, grouped by reason in first-seen order: at most [`LISTED`] names to a reason
/// and [`LISTED`] reasons, the rest counted, so a large assembly gets a short line.
fn parts_by_reason<'a>(parts: impl Iterator<Item = (&'a String, &'a String)>) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (name, why) in parts {
        match groups
            .iter_mut()
            .find(|(reason, _)| *reason == why.as_str())
        {
            Some((_, names)) => names.push(name),
            None => groups.push((why, vec![name])),
        }
    }
    let more = |count: usize| {
        if count > LISTED {
            format!(", and {} more", count - LISTED)
        } else {
            String::new()
        }
    };
    let mut lines: Vec<String> = groups
        .iter()
        .take(LISTED)
        .map(|(why, names)| {
            let shown: Vec<&str> = names.iter().take(LISTED).copied().collect();
            format!("{}{}: {why}", shown.join(", "), more(names.len()))
        })
        .collect();
    if groups.len() > LISTED {
        lines.push(format!("and {} more reasons", groups.len() - LISTED));
    }
    lines.join("; ")
}

/// How many part names, and reasons, a history reason lists before counting the rest.
const LISTED: usize = 3;

/// What became of the parts' histories, as one outcome for the design. Each check comes with
/// the part's name, so a design that is not wholly verified says which parts and why.
fn outcome(histories: &[(String, Check)], features: Vec<FeatureOutcome>) -> Outcome {
    let written: Vec<&(String, Check)> = histories
        .iter()
        .filter(|(_, check)| matches!(check, Check::Verified | Check::Unverified(_)))
        .collect();
    let partial = parts_by_reason(histories.iter().filter_map(|(name, check)| match check {
        Check::Partial(why) => Some((name, why)),
        Check::Flattened(why) if !written.is_empty() => Some((name, why)),
        _ => None,
    }));
    let flattened = parts_by_reason(histories.iter().filter_map(|(name, check)| match check {
        Check::Flattened(why) => Some((name, why)),
        _ => None,
    }));
    let some_partial = !partial.is_empty();
    let check = if some_partial {
        Check::Partial(partial)
    } else if written.is_empty() && !flattened.is_empty() {
        // Parts with source features whose history could not be rebuilt: that is a stop,
        // not an assembly with no history to write.
        Check::Flattened(format!(
            "no part's history could be rebuilt; the parts are placed as geometry: {flattened}"
        ))
    } else if written.is_empty() {
        let sketches = histories.iter().any(
            |(_, check)| matches!(check, Check::NotApplicable(why) if why == SKETCHES_AT_OPENING),
        );
        Check::NotApplicable(if sketches {
            "no part's history was written; the parts are placed as geometry, and the design's \
             own sketches are kept: the final check that the design opens replays them"
                .to_owned()
        } else {
            "no part's history was written; the parts are placed as geometry".to_owned()
        })
    } else if written.iter().all(|(_, check)| *check == Check::Verified) {
        Check::Verified
    } else {
        let unchecked = parts_by_reason(written.iter().filter_map(|(name, check)| match check {
            Check::Unverified(why) => Some((name, why)),
            _ => None,
        }));
        Check::Unverified(format!(
            "not every part's history was checked in SolidCraft: {unchecked}"
        ))
    };
    Outcome {
        mode: if some_partial {
            Mode::PartialHistory
        } else if written.is_empty() {
            Mode::Import
        } else {
            Mode::History
        },
        check,
        features,
    }
}

/// What became of a part's history in its component.
#[derive(Clone, PartialEq, Eq)]
enum Replay {
    /// No history is live: the part's geometry is its live Import.
    None,
    /// The history is live, a Remove takes away the bodies it makes, and the Import of the
    /// rest of the design follows it under this name.
    Rest(String),
    /// The history is live, and the original geometry follows it, suppressed.
    BesideOriginal,
    /// The history is live and is the original geometry itself.
    IsOriginal,
}

/// Owned work for one leaf part. IDs, names, and all shared state belong to Builder.
struct PreparedPart {
    step: Option<String>,
    report: Report,
    history: Option<PreparedHistory>,
    references: Option<(history::History, Report)>,
}

pub(crate) struct PreparedHistory {
    pub(crate) mapping: history::Mapping,
    pub(crate) report: Report,
    pub(crate) checked: Option<verify::Outcome>,
    partial_check: Option<Check>,
    /// The part the history is of, when it is not the part as sliced: the one with the steps
    /// other components hold that change only its bodies.
    visited: Option<Box<Model>>,
}

/// The decode losses the source reported for `part`'s own design. cadmpeg prefixes a loss from
/// a referenced design with `xref <design name>: `; another design's loss is never evidence here.
fn own_losses(name: &str, losses: &[dutchman_core::Loss]) -> Vec<dutchman_core::Loss> {
    let prefix = format!("xref {name}: ");
    losses
        .iter()
        .filter(|loss| loss.detail.starts_with(&prefix))
        .cloned()
        .collect()
}

/// `part`'s history: with the steps other components hold that change only its bodies when the
/// replay with them matches the stored bodies, and without them otherwise.
pub(crate) fn prepare_history(
    writer: &SolidCraftWriter,
    design: &DesignStates<'_>,
    part: &Model,
    step: &str,
    source_losses: &[dutchman_core::Loss],
    progress: Option<&dutchman_core::Progress<'_>>,
) -> Result<PreparedHistory, Error> {
    let prepare =
        |part: &Model| prepare_sliced_history(writer, design, part, step, source_losses, progress);
    let Some(ir) = part
        .configuration_geometry
        .get(dutchman_core::WITH_VISITING_STEPS)
    else {
        return prepare(part);
    };
    let mut visited = part.clone();
    visited.ir = part.ir.beside(ir.as_ref().clone());
    visited
        .configuration_geometry
        .remove(dutchman_core::WITH_VISITING_STEPS);
    // The part's own history may hold such a step as a refused one, which is not the step.
    let stated = |feature: &cadmpeg_ir::design::feature::Feature| {
        serde_json::to_value(&feature.definition).ok()
    };
    let held: BTreeMap<&str, Option<Value>> = part
        .ir
        .design
        .features
        .iter()
        .map(|feature| (feature.id.as_str(), stated(feature)))
        .collect();
    let added: Vec<String> = visited
        .ir
        .design
        .features
        .iter()
        .filter(|feature| held.get(feature.id.as_str()) != Some(&stated(feature)))
        .map(|feature| feature.id.as_str().to_owned())
        .collect();
    let mut with = prepare(&visited)?;
    let rebuilt = rebuilds(&with.mapping.features, &added);
    if rebuilt && verified_whole(&with) {
        with.visited = Some(Box::new(visited));
        return Ok(with);
    }
    let mut without = prepare(part)?;
    if rebuilt && !verified_whole(&without) && keeps_more(&with, &without) {
        with.visited = Some(Box::new(visited));
        return Ok(with);
    }
    without.report.push_coded(
        Severity::Degraded,
        HISTORY,
        "history/visiting-step-unmatched",
        "steps of other components that change this part are left out: its history with them \
         could not be shown to match the original bodies",
    );
    Ok(without)
}

/// Whether the history is complete and its replay matches the original.
fn verified_whole(prepared: &PreparedHistory) -> bool {
    matches!(prepared.checked, Some(verify::Outcome::Matches))
        && prepared
            .mapping
            .result
            .as_ref()
            .is_ok_and(|history| history.stop.is_none())
}

/// Whether each of the `added` rows was rebuilt and, but for a sketch, compared.
fn rebuilds(rows: &[FeatureOutcome], added: &[String]) -> bool {
    !added.is_empty()
        && added.iter().all(|id| {
            rows.iter()
                .find(|row| row.source_id.as_ref() == Some(id))
                .is_some_and(|row| {
                    row.status == FeatureStatus::Mapped && !row.body_unchecked
                        || row.kind == "sketch" && row.status != FeatureStatus::Blocked
                })
        })
}

/// Whether the partial history `with` was compared and keeps every step `without` keeps.
fn keeps_more(with: &PreparedHistory, without: &PreparedHistory) -> bool {
    if !matches!(with.partial_check, Some(Check::Partial(_))) || with.mapping.result.is_err() {
        return false;
    }
    if without.mapping.result.is_err() {
        return true;
    }
    without
        .mapping
        .features
        .iter()
        .filter(|row| matches!(row.status, FeatureStatus::Mapped | FeatureStatus::Frozen))
        .all(|row| {
            with.mapping.features.iter().any(|other| {
                other.source_id == row.source_id
                    && (other.status == row.status || other.status == FeatureStatus::Mapped)
                    && (!other.body_unchecked || row.body_unchecked)
            })
        })
}

fn prepare_sliced_history(
    writer: &SolidCraftWriter,
    design: &DesignStates<'_>,
    part: &Model,
    step: &str,
    source_losses: &[dutchman_core::Loss],
    progress: Option<&dutchman_core::Progress<'_>>,
) -> Result<PreparedHistory, Error> {
    // A slice of the design shares the design's states with every other slice. A part read from
    // a file of its own has its own.
    let own;
    let stored = if part.ir.fragment {
        design
    } else {
        own = DesignStates::new(part, source_losses, false);
        &own
    };
    // The check of the kept steps and the import check share an evaluation of the same bytes.
    let evaluator = writer.final_evaluator();
    let crate::BuiltHistory {
        mut mapping,
        notes: mut part_report,
        checks,
        checked,
        partial: partial_check,
    } = writer.build_history(
        part,
        step,
        stored,
        &own_losses(&part.name, source_losses),
        true,
        progress,
        evaluator.as_ref(),
    )?;
    part_report.append(checks);

    part_report.append(std::mem::take(&mut mapping.notes));
    crate::note_circle_lofts(part, &mapping, checked.as_ref(), &mut part_report);
    mapping.withdraw_notes(&mut part_report);
    crate::report_sketches(&mapping.features, &mut part_report);
    if let Ok(history) = &mapping.result {
        if history.stop.is_some() {
            let original = writer.history_design(part, history, step, Live::Original, false)?;
            writer.check_import(
                part,
                &original,
                &mut part_report,
                progress,
                evaluator.as_ref(),
            );
        }
    }
    if let Ok(history) = &mut mapping.result {
        state_body_names(writer, part, history, step);
    }
    Ok(PreparedHistory {
        mapping,
        report: part_report,
        checked,
        partial_check,
        visited: None,
    })
}

/// States the names of the bodies `history` knows only by SolidCraft's automatic names, which
/// count the bodies of the whole design and so change when the part joins an assembly.
fn state_body_names(
    writer: &SolidCraftWriter,
    part: &Model,
    history: &mut history::History,
    step: &str,
) {
    if writer.memory_refusal().is_some() {
        return;
    }
    // The proof of a blend may be the only check that runs, and is what names its body.
    let Ok(cli) = writer
        .selected_evaluator(&writer.verification)
        .or_else(|_| writer.selected_evaluator(&writer.replay))
    else {
        return;
    };
    let work = crate::work::Budget::calls(writer.timeout, "assembly body names");
    let counted = crate::evaluator::Counted {
        evaluator: cli.as_ref(),
        work: &work,
    };
    let replay = |history: &history::History| {
        let design = writer
            .history_design(part, history, step, Live::History, false)
            .ok()?;
        match verify::replay_named(&counted, writer.timeout, &design) {
            (verify::Outcome::Matches, Some(bodies), Some(names)) => {
                Some(names.into_iter().zip(bodies).collect())
            }
            _ => None,
        }
    };
    // An automatic suffix follows the name it is put after, so it must be measured again.
    if history.state_automatic_names(replay) && history.unstated_cleanup() {
        history.replayed_bodies = replay(history).map(|bodies: history::automatic::NamedBodies| {
            bodies.into_iter().map(|(name, _)| name).collect()
        });
    }
}

fn prepare_part(
    writer: &SolidCraftWriter,
    design: &DesignStates<'_>,
    part: &Model,
    source_losses: &[dutchman_core::Loss],
    progress: Option<&dutchman_core::Progress<'_>>,
) -> Result<PreparedPart, Error> {
    let _preparing = progress.map(|p| p.preparing_part(part));
    #[cfg(all(debug_assertions, not(target_family = "wasm")))]
    crate::slow_part(&part.name);
    let mut report = Report::default();
    let step = if part.ir.geometry.bodies.is_empty() {
        None
    } else {
        Some(step::restate_for_imports(part, &mut report)?)
    };
    let history = match &step {
        Some(step) if !writer.import_only => Some(prepare_history(
            writer,
            design,
            part,
            step,
            source_losses,
            progress,
        )?),
        _ => None,
    };
    let references = if step.is_some() && writer.import_only && writer.sketches {
        let mut notes = Report::default();
        let (references, _) = history::sketches(part, &mut notes);
        Some((references, notes))
    } else {
        None
    };
    Ok(PreparedPart {
        step,
        report,
        history,
        references,
    })
}

fn prepare_parts<'a>(
    writer: &SolidCraftWriter,
    assembly: &'a Assembly,
    repeats: &BTreeMap<PartPath, PartPath>,
    report: &mut Report,
) -> Ahead<'a> {
    if writer.threads == 1 {
        report.set_threads(1, 1);
        return Ahead::default();
    }
    let mut parts = Vec::new();
    repeats::leaves(assembly, repeats, &mut Vec::new(), &mut parts);
    // Include geometry density, not just bodies: preparing one detailed body can keep
    // STEP, history and a replay child alive together. Prepared results stay resident
    // until the coordinator writes them ([`Ahead`] bounds how many).
    let peaks: Vec<_> = parts
        .iter()
        .map(|part| {
            dutchman_core::parallel::part_peak_bytes(
                dutchman_core::parts::entity_count(part),
                part.ir.geometry.bodies.len(),
            )
        })
        .collect();
    let estimate = peaks.iter().copied().max().unwrap_or(256 << 20).max(
        if writer.history_check_skipped().is_none() {
            writer.memory_budget.unwrap_or(0)
        } else {
            0
        },
    );
    // The process floor belongs to a live worker, not to every queued result.
    let retained = parts.iter().fold(0u64, |total, part| {
        total.saturating_add(dutchman_core::parts::entity_count(part).saturating_mul(4 << 10))
    });
    // Small imported parts do not repay thread overhead. In a 256-cube benchmark,
    // 16 workers used about 14 MiB more than serial preparation without saving time.
    let light_imports = parts.iter().zip(&peaks).all(|(part, peak)| {
        *peak == (256 << 20)
            && part.ir.geometry.bodies.len() <= 1
            && (writer.import_only || part.ir.design.features.is_empty())
            && (!writer.sketches || part.ir.design.sketches.is_empty())
    });
    let available = writer.preparation_memory();
    let workers = if (writer.threads == 0 && light_imports)
        || available.is_some_and(|free| retained > free / 2)
    {
        1
    } else {
        dutchman_core::parallel::workers_with_memory(
            writer.threads,
            parts.len(),
            estimate,
            available,
        )
    };
    report.set_threads(writer.threads, workers);
    if workers == 1 {
        return Ahead::default();
    }
    if !writer.import_only {
        // Initialize version detection on the coordinator; workers only read the cache.
        writer.resolved_version();
    }
    Ahead {
        parts,
        taken: 0,
        workers,
        ready: Vec::new().into_iter(),
    }
}

/// Prepared parts that may wait for the coordinator, for each worker.
const AHEAD_PER_WORKER: usize = 4;

/// The leaf parts prepared on workers ahead of the coordinator, a few at a time, in the order
/// they are written. Each prepared part holds its STEP text and mapped history until it is
/// written, so preparing them all first would hold every component's at once. Empty when the
/// coordinator prepares each part itself.
#[derive(Default)]
struct Ahead<'a> {
    parts: Vec<&'a Model>,
    /// How many of `parts` have been handed to workers.
    taken: usize,
    workers: usize,
    ready: std::vec::IntoIter<Option<PreparedPart>>,
}

impl Ahead<'_> {
    /// The next part's preparation; `None` when the coordinator must prepare it.
    fn take_next(
        &mut self,
        writer: &SolidCraftWriter,
        design: &DesignStates<'_>,
        source_losses: &[dutchman_core::Loss],
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Option<PreparedPart> {
        if let Some(prepared) = self.ready.next() {
            return prepared;
        }
        let count = self.workers.saturating_mul(AHEAD_PER_WORKER);
        let parts: Vec<&Model> = self
            .parts
            .iter()
            .skip(self.taken)
            .take(count)
            .copied()
            .collect();
        if parts.is_empty() {
            return None;
        }
        self.taken += parts.len();
        self.ready = dutchman_core::parallel::prepare_ordered(&parts, self.workers, |part| {
            #[cfg(test)]
            if let Some(hook) = writer.prepare_hook {
                hook(part);
            }
            let result = prepare_part(writer, design, part, source_losses, progress);
            if result.is_ok() {
                if let Some(p) = progress {
                    p.finish_work_for(part, (part.ir.design.features.len() as u64).max(1));
                }
            }
            result
        })
        .into_iter();
        self.ready.next().flatten()
    }
}

/// The design's components, occurrences and Import features as they are built.
struct Builder<'r> {
    progress: Option<&'r dutchman_core::Progress<'r>>,
    /// The source's decode losses: evidence for each part's history, never written.
    source_losses: Vec<dutchman_core::Loss>,
    /// The design's own source file, which the components embedded in it share.
    design_file: Option<String>,
    prepared: Ahead<'r>,
    writer: &'r SolidCraftWriter,
    /// The states the design stores, which describe all of its components.
    design: &'r DesignStates<'r>,
    container: Container,
    report: &'r mut Report,
    next_id: u64,
    components: Vec<Value>,
    occurrences: Vec<Value>,
    features: Vec<Value>,
    /// The design's parameters, from every part whose history is written.
    params: Vec<Value>,
    /// The sheet rules the parts' histories use, each once by name.
    sheet_rules: Vec<Value>,
    /// Parameter names given so far.
    taken: BTreeSet<String>,
    /// Looks of the bodies the parts' histories make, by body name.
    looks: BTreeMap<String, Value>,
    /// Looks of those bodies' faces, each by a point in its part's own frame, which SolidCraft
    /// applies to every occurrence of the part.
    face_looks: Vec<Value>,
    /// Name every imported body when looks are shared across the design.
    has_appearances: bool,
    /// Body names the parts' histories use so far, kept unique across parts.
    bodies: history::BodyNames,
    /// What became of each part's history.
    histories: Vec<(String, Check)>,
    /// Every part's features, for the outcome.
    outcomes: Vec<FeatureOutcome>,
    /// Component names given so far, kept unique.
    names: Vec<String>,
    /// Occurrences made so far under each component name, for naming the next.
    placed: BTreeMap<String, usize>,
    /// The parts that repeat a part before them, with where that one is.
    repeats: BTreeMap<PartPath, PartPath>,
    /// The component each part became (`None` for a part left out), by where the part is.
    written: BTreeMap<PartPath, Option<(u64, String)>>,
    /// Where the part being written is.
    path: PartPath,
    /// The occurrence each placement of a sub-assembly's became, by the sub-assembly's
    /// component (`None` for a part left out).
    inner: BTreeMap<u64, Vec<Option<u64>>>,
    /// Each occurrence's component and placement in its parent.
    placements: BTreeMap<u64, (u64, [[f64; 4]; 3])>,
    /// Each root design's contiguous feature range, including its nested components.
    groups: Vec<(String, std::ops::Range<usize>)>,
    own_group: Option<usize>,
    /// The occurrences to hide, including retained partial history.
    hidden: BTreeSet<u64>,
    /// Retained-history occurrences, distinguished from source-hidden placements in notes.
    partial_hidden: BTreeSet<u64>,
    reference_sketches: Vec<Value>,
    emitted_sketches: BTreeMap<String, Vec<u64>>,
    /// The whole design's projected feature rows, worked out once and only when needed.
    design_rows: Option<dutchman_core::FeatureRows>,
    /// The component of the first part whose slice of the source holds each sketch (by its
    /// CADIR id): where a sketch no part wrote itself belongs.
    slice_sketches: BTreeMap<String, u64>,
    /// The component written for each component definition (CADIR product definition id), the
    /// outermost one where a sub-assembly and its own bodies share a definition.
    definition_components: BTreeMap<String, u64>,
    /// The CADIR ids of the sketches some part wrote under its own component.
    written_sketches: BTreeSet<String>,
    /// Sketches of written histories that no feature is built on or the source hides: they
    /// start hidden.
    unused_sketches: Vec<Value>,
    /// Bodies written histories rebuild that the source hides: (component, body name).
    hidden_bodies: Vec<(u64, String)>,
}

impl Builder<'_> {
    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Adds `assembly`'s parts as components beneath component `parent` (0: the root), and its
    /// placements as occurrences inside it; returns the occurrence each placement became.
    fn assembly(&mut self, assembly: &Assembly, parent: u64) -> Result<Vec<Option<u64>>, Error> {
        let mut components = Vec::with_capacity(assembly.parts.len());
        let mut level = BTreeSet::new();
        for (index, part) in assembly.parts.iter().enumerate() {
            let start = self.features.len();
            self.path.push(index);
            let component = match self.repeats.get(&self.path) {
                Some(first) => {
                    let first = self.written.get(first).cloned().flatten();
                    first.map(|(id, _)| (id, self.unique(component_name(&part.name))))
                }
                None => {
                    let component = self.part(part, parent)?;
                    if let Some(p) = self.progress {
                        p.finish_work_for(part, (part.ir.design.features.len() as u64).max(1));
                    }
                    self.written.insert(self.path.clone(), component.clone());
                    component
                }
            };
            if let Some(p) = self.progress {
                p.finish_assembly_part(part);
            }
            self.path.pop();
            if let (Some((id, _)), Some(Some(definition))) =
                (&component, assembly.definitions.get(index))
            {
                if level.insert(definition.clone()) {
                    self.definition_components.insert(definition.clone(), *id);
                }
            }
            if parent == 0 {
                if let Some((_, name)) = &component {
                    if assembly.own_part == Some(index) {
                        self.own_group = Some(self.groups.len());
                    }
                    self.groups.push((name.clone(), start..self.features.len()));
                }
            }
            components.push(component);
        }
        let mut occurrences = Vec::with_capacity(assembly.placements.len());
        for (index, placement) in assembly.placements.iter().enumerate() {
            let transform = if self.writer.joints {
                &placement.transform
            } else {
                assembly
                    .stored_placements
                    .get(index)
                    .unwrap_or(&placement.transform)
            };
            let mut transform = match rigid(transform) {
                Ok((rotation, false)) => rotation,
                result => {
                    let kind = result.err().unwrap_or("unresolved reflected placement");
                    self.report.push_at(Stage::Write, Severity::Dropped, "placements", format!(
                        "Occurrence index {index} ({}) is left out: {kind}; check its source placement and convert again",
                        placement.name.as_deref().unwrap_or("unnamed")
                    ));
                    occurrences.push(None);
                    continue;
                }
            };
            if parent == 0 && self.writer.should_stand_up() {
                transform = compose(&dutchman_core::placement::STAND_UP_Y_TO_Z, &transform);
            }
            let Some(Some((component, name))) = components.get(placement.part).cloned() else {
                occurrences.push(None);
                continue;
            };
            let count = self.placed.entry(name.clone()).or_insert(0);
            *count += 1;
            let label = placement
                .name
                .clone()
                .unwrap_or_else(|| format!("{name}:{count}"));
            let id = self.id();
            self.occurrences.push(json!({
                "id": id,
                "name": label,
                "component": component,
                "parent": parent,
                "grounded": false,
                "transform": column_major(&transform),
            }));
            self.placements.insert(id, (component, transform));
            if placement.hidden {
                self.hidden.insert(id);
            }
            occurrences.push(Some(id));
        }
        Ok(occurrences)
    }

    fn timeline_groups(&mut self) -> Vec<Value> {
        if self.groups.len() < 2 {
            return Vec::new();
        }
        let mut groups = Vec::new();
        for (name, range) in std::mem::take(&mut self.groups) {
            let features: Vec<Value> = self
                .features
                .get(range)
                .unwrap_or_default()
                .iter()
                .filter_map(|feature| feature.get("id").cloned())
                .collect();
            if features.is_empty() {
                continue;
            }
            let id = self.id();
            self.report.push(
                Severity::Info,
                "timeline folders",
                format!(
                    "\"{name}\": {} {word_feature} grouped",
                    features.len(),
                    word_feature = if features.len() == 1 {
                        "feature"
                    } else {
                        "features"
                    }
                ),
            );
            groups.push(json!({"id": id, "name": name, "features": features, "parent": null}));
        }
        groups
    }

    /// Joints in the frames the core places their parts by. Source offsets are already
    /// folded into those frames; write both snaps and the frame sense unchanged so the
    /// SolidCraft solver closes A * motion * facing = B at those placements.
    fn joints(&mut self, assembly: &Assembly, top: &[Option<u64>]) -> Vec<Value> {
        let mut out = Vec::new();
        // The joints the source suppresses. They hold nothing.
        let mut off = BTreeSet::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for joint in &assembly.joints {
            let (Some((a, _)), Some((b, _))) =
                (self.resolve(&joint.a, top), self.resolve(&joint.b, top))
            else {
                self.report.push(
                    Severity::Dropped,
                    "joints",
                    format!(
                        "the joint between {} and {} is left out: a part it joins was left out",
                        joined_part(assembly, &joint.a),
                        joined_part(assembly, &joint.b)
                    ),
                );
                continue;
            };
            // Each frame is in its own part, and the parts are placed where the joint puts
            // them (B's frame facing A's, moved by the joint's value), so solving moves nothing.
            let (kind, values, limits) = match &joint.motion {
                Motion::Rigid => ("rigid", json!([]), json!([])),
                Motion::Revolute { angle, limits } => (
                    "revolute",
                    json!([angle]),
                    json!([limits.map(|(min, max)| [min, max])]),
                ),
                Motion::Slider { distance, limits } => (
                    "slider",
                    json!([distance]),
                    json!([limits.map(|(min, max)| [min, max])]),
                ),
            };
            let (a_frame, b_frame) = (joint.frame_a, joint.frame_b);
            let id = self.id();
            *counts.entry(kind).or_insert(0) += 1;
            let mut row = json!({
                "id": id,
                "name": format!("{} {}", title(kind), counts.get(kind).copied().unwrap_or(1)),
                "kind": kind,
                "a": {"occurrence": a, "snap": snap(&a_frame)},
                "b": {"occurrence": b, "snap": snap(&b_frame)},
                "values": values,
                "limits": limits,
                "flip": joint.flip,
                "offset": 0.0,
                "angle": 0.0,
            });
            if let (true, Some(fields)) = (joint.suppressed, row.as_object_mut()) {
                fields.insert("suppressed".to_owned(), json!(true));
            }
            if joint.suppressed && !joint.conflicting {
                off.insert(out.len());
            }
            out.push(row);
        }
        self.report.set_joints(
            counts
                .iter()
                .map(|(kind, n)| ((*kind).to_owned(), u64::try_from(*n).unwrap_or(u64::MAX)))
                .collect(),
        );
        let holding: Vec<&Value> = out
            .iter()
            .enumerate()
            .filter(|(index, _)| !off.contains(index))
            .map(|(_, row)| row)
            .collect();
        self.ground(&holding);
        if !out.is_empty() {
            let kinds: Vec<String> = counts
                .iter()
                .map(|(kind, n)| format!("{n} {kind}"))
                .collect();
            self.report.push(
                Severity::Info,
                "joints",
                format!(
                    "{} {word_joint} written as built ({}), holding their parts as placed{}",
                    out.len(),
                    kinds.join(", "),
                    if off.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "; {} suppressed in the original file, holding nothing",
                            off.len()
                        )
                    },
                    word_joint = if out.len() == 1 { "joint" } else { "joints" }
                ),
            );
        }
        out
    }

    /// Grounds each held placement: held where it is in what holds it, as a design's root
    /// component is held by the document, or by the occurrence that inserts the design.
    fn hold(&mut self, held: &[Vec<usize>], top: &[Option<u64>]) {
        for path in held {
            let Some((id, _)) = self.resolve(path, top) else {
                continue;
            };
            if let Some(occurrence) = self
                .occurrences
                .iter_mut()
                .find(|occurrence| occurrence.get("id").and_then(Value::as_u64) == Some(id))
            {
                occurrence["grounded"] = json!(true);
            }
        }
    }

    /// Grounds one occurrence in each set of occurrences the joints tie together but none
    /// ties to the design and none of which is held already: the second side of the set's
    /// first joint, the side a joint moves the other towards. A source that grounds nothing
    /// leaves SolidCraft's solver free to move the whole set; holding that side keeps every
    /// part where the source places it. `joints` leaves out those the source suppresses,
    /// which tie nothing together.
    fn ground(&mut self, joints: &[&Value]) {
        let side = |row: &Value, key: &str| row.pointer(&format!("/{key}/occurrence"))?.as_u64();
        // Union-find over the occurrences the joints name, 0 being the design.
        let mut parent: BTreeMap<u64, u64> = BTreeMap::new();
        fn root(parent: &BTreeMap<u64, u64>, mut at: u64) -> u64 {
            let mut steps = 0;
            while let Some(&up) = parent.get(&at) {
                if up == at || steps > parent.len() {
                    break;
                }
                at = up;
                steps += 1;
            }
            at
        }
        for row in joints {
            let (Some(a), Some(b)) = (side(row, "a"), side(row, "b")) else {
                continue;
            };
            parent.entry(a).or_insert(a);
            parent.entry(b).or_insert(b);
            let (ra, rb) = (root(&parent, a), root(&parent, b));
            if ra != rb {
                // The design's own set keeps 0 as its root, so it is never grounded again.
                let (keep, join) = if rb == 0 { (rb, ra) } else { (ra, rb) };
                parent.insert(join, keep);
            }
        }
        // A set the source holds a part of already is held.
        let mut grounded: BTreeSet<u64> = self
            .occurrences
            .iter()
            .filter(|row| row.get("grounded").and_then(Value::as_bool) == Some(true))
            .filter_map(|row| row.get("id").and_then(Value::as_u64))
            .filter(|id| parent.contains_key(id))
            .map(|id| root(&parent, id))
            .collect();
        for row in joints {
            let (Some(a), Some(b)) = (side(row, "a"), side(row, "b")) else {
                continue;
            };
            let set = root(&parent, a);
            if set == 0 || root(&parent, 0) == set || !grounded.insert(set) {
                continue;
            }
            let joint = row.get("name").and_then(Value::as_str).unwrap_or("a joint");
            if let Some(occurrence) = self
                .occurrences
                .iter_mut()
                .find(|occurrence| occurrence.get("id").and_then(Value::as_u64) == Some(b))
            {
                occurrence["grounded"] = json!(true);
                let name = occurrence
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("an occurrence")
                    .to_owned();
                self.report.push(
                    Severity::Info,
                    "joints",
                    format!(
                        "\"{name}\" is grounded, inferred: the source grounds none of the parts \
                         its joints tie together, so the fixed side of \"{joint}\" holds them"
                    ),
                );
            }
        }
    }

    /// The occurrence a placement path leads to (0, the design itself, for an empty path) and
    /// its placement in the world.
    fn resolve(&self, path: &[usize], top: &[Option<u64>]) -> Option<(u64, [[f64; 4]; 3])> {
        let mut occurrence = 0;
        let mut world = IDENTITY;
        let mut level = top;
        for (depth, index) in path.iter().enumerate() {
            occurrence = (*level.get(*index)?)?;
            let (component, placement) = self.placements.get(&occurrence)?;
            world = compose(&world, placement);
            if depth + 1 < path.len() {
                level = self.inner.get(component)?;
            }
        }
        Some((occurrence, world))
    }

    /// The component a part or sub-assembly becomes, with its name; `None` when it has
    /// geometry SolidCraft cannot show and is left out. A part with no bodies at all, as a
    /// component empty in its source, becomes an empty component, so joints to it still hold.
    fn part(&mut self, part: &Model, parent: u64) -> Result<Option<(u64, String)>, Error> {
        let prepared = if part.assembly.is_none() {
            self.prepared
                .take_next(self.writer, self.design, &self.source_losses, self.progress)
        } else {
            None
        };
        let _preparing = self.progress.map(|p| {
            p.step(
                dutchman_core::StepKind::Preparing,
                Some(&part.name),
                None,
                None,
            )
        });
        #[cfg(all(debug_assertions, not(target_family = "wasm")))]
        if prepared.is_none() && part.assembly.is_none() {
            crate::slow_part(&part.name);
        }
        let mut prepared_history = None;
        let mut prepared_references = None;
        let step = match prepared {
            Some(prepared) => {
                self.report.append(prepared.report);
                prepared_history = prepared.history;
                prepared_references = prepared.references;
                prepared.step
            }
            None => match &part.assembly {
                Some(_) => None,
                None if part.ir.geometry.bodies.is_empty() => None,
                None => match step::restate_for_imports(part, self.report) {
                    Ok(step) => Some(step),
                    Err(err) => {
                        let file = part.source_file.as_deref().unwrap_or(&part.name);
                        self.report
                            .push(Severity::Dropped, file, format!("left out: {err}"));
                        crate::missing::left_out(part, self.report);
                        unwritten_appearances(part, self.report);
                        return Ok(None);
                    }
                },
            },
        };
        let component = self.id();
        let name = self.unique(component_name(&part.name));
        self.components
            .push(json!({"id": component, "name": name, "parent": parent}));
        match (&part.assembly, step) {
            (Some(sub), _) => {
                if let Some(p) = self.progress {
                    p.begin_assembly_for(
                        std::ptr::from_ref(part) as usize,
                        &part.name,
                        sub.parts.len() as u64,
                    );
                }
                let occurrences = self.assembly(sub, component)?;
                if let Some(p) = self.progress {
                    p.end_assembly();
                }
                self.inner.insert(component, occurrences);
            }
            (None, Some(step)) => {
                let replayed = self.history(
                    part,
                    &step,
                    component,
                    &name,
                    prepared_history,
                    prepared_references,
                )?;
                if replayed == Replay::IsOriginal {
                    return Ok(Some((component, name)));
                }
                let payloads = self
                    .container
                    .add_imports(part, &step, step::MAX_STEP_BYTES)?;
                let first = payloads
                    .first()
                    .map(|payload| payload.0.clone())
                    .ok_or_else(|| Error::Encode("the STEP import has no payload".into()))?;
                let id = self.id();
                let (label, suppressed) = match &replayed {
                    Replay::BesideOriginal => (ORIGINAL.to_owned(), true),
                    Replay::Rest(label) => (label.clone(), false),
                    _ => (feature_name(part), false),
                };
                let mut imported =
                    import_feature(part, id, &label, Some(component), suppressed, &first);
                if matches!(replayed, Replay::None | Replay::Rest(_)) {
                    let mut looks =
                        history::imported_restated(part, &step, self.report, self.has_appearances)?;
                    looks.rename_bodies(&name, &mut self.bodies);
                    if let (Some(names), Some(fields)) =
                        (looks.import_body_names(), imported.as_object_mut())
                    {
                        fields.insert("body_names".to_owned(), names.clone());
                    }
                    self.hidden_bodies.extend(
                        looks
                            .hidden_bodies
                            .iter()
                            .map(|body| (component, body.clone())),
                    );
                    self.looks.append(&mut looks.looks);
                    self.face_looks.append(&mut looks.face_looks);
                }
                let pieces = if part.merge_bodies && replayed == Replay::None {
                    body_names_of(&imported)
                } else {
                    Vec::new()
                };
                if payloads.len() > 1 {
                    let split = split_import(&imported, &payloads, || Ok(self.id()))?;
                    self.features.extend(split);
                } else {
                    self.features.push(imported);
                }
                if let Some((target, tools)) = pieces.split_first().filter(|(_, t)| !t.is_empty()) {
                    // The pieces share no face, so SolidCraft keeps them in the first one's body.
                    let id = self.id();
                    let label = self.unique(format!("{name} (one body)"));
                    self.features.push(json!({
                        "id": id,
                        "type": "combine",
                        "name": label,
                        "suppressed": false,
                        "target": target,
                        "tools": tools,
                        "operation": "join",
                        "keep_tools": false,
                    }));
                    // The joined pieces are no bodies of their own: they keep no look.
                    for tool in tools {
                        self.looks.remove(tool);
                    }
                }
            }
            (None, None) => unwritten_appearances(part, self.report),
        }
        Ok(Some((component, name)))
    }

    /// Adds `part`'s feature history to component `component` when it maps and its replay
    /// checks out (or cannot be checked), as for a single part; says whether it did.
    fn history(
        &mut self,
        part: &Model,
        step: &str,
        component: u64,
        name: &str,
        prepared: Option<PreparedHistory>,
        references: Option<(history::History, Report)>,
    ) -> Result<Replay, Error> {
        let file = part.source_file.as_deref().unwrap_or(&part.name).to_owned();
        for sketch in &part.ir.design.sketches {
            self.slice_sketches
                .entry(sketch.id.to_string())
                .or_insert(component);
        }
        if self.writer.import_only {
            if self.writer.sketches {
                self.mark_written(part);
                let mut references = match references {
                    Some((references, report)) => {
                        self.report.append(report);
                        references
                    }
                    None => history::sketches(part, self.report).0,
                };
                self.remember_sketch_outputs(&references);
                references.relocate(self.next_id - 1, component, &prefix(name), &mut self.taken);
                self.next_id = references.next_id;
                self.reference_sketches.extend(
                    references
                        .features
                        .iter()
                        .filter_map(|f| f.get("id").cloned()),
                );
                self.features.append(&mut references.features);
                self.params.append(&mut references.params);
            }
            return Ok(Replay::None);
        }
        let PreparedHistory {
            mapping,
            report: mut part_report,
            checked,
            partial_check,
            visited,
        } = match prepared {
            Some(prepared) => prepared,
            None => prepare_history(
                self.writer,
                self.design,
                part,
                step,
                &self.source_losses,
                self.progress,
            )?,
        };
        let part = visited.as_deref().unwrap_or(part);
        if visited.is_some() && self.writer.sketches {
            for sketch in &part.ir.design.sketches {
                self.slice_sketches
                    .entry(sketch.id.to_string())
                    .or_insert(component);
            }
        }
        let outcome_start = self.outcomes.len();
        self.outcomes
            .extend(mapping.features.iter().cloned().map(|mut feature| {
                feature.name = Some(format!("{file}: {}", feature.name.unwrap_or_default()));
                feature.output = Default::default();
                feature
            }));
        let mut history = match mapping.result {
            Ok(history) => history,
            Err(reason) => {
                if !mapping.features.is_empty() {
                    self.report.push(
                        Severity::Info,
                        HISTORY,
                        format!("{file}: flattened: {reason}"),
                    );
                }
                let mut references = mapping.references;
                if !self.writer.sketches {
                    references.features.clear();
                }
                let kept = references.features.len();
                let left_out = part.ir.design.sketches.len().saturating_sub(kept);
                if kept > 0 {
                    self.mark_written(part);
                    if let Some(rows) = self.outcomes.get_mut(outcome_start..) {
                        for (row, source) in rows.iter_mut().zip(&mapping.features) {
                            row.output = source.output.clone();
                        }
                        crate::output_links::retain(rows, &references.features, self.next_id - 1);
                    }
                    self.remember_sketch_outputs(&references);
                    references.relocate(
                        self.next_id - 1,
                        component,
                        &prefix(name),
                        &mut self.taken,
                    );
                    self.next_id = references.next_id;
                    self.reference_sketches.extend(
                        references
                            .features
                            .iter()
                            .filter_map(|f| f.get("id").cloned()),
                    );
                    self.features.append(&mut references.features);
                    self.params.append(&mut references.params);
                }
                if self.writer.sketches && (kept > 0 || left_out > 0) {
                    let noun = if kept == 1 { "sketch" } else { "sketches" };
                    let detail = if left_out > 0 {
                        format!("kept {kept} {noun} for reference; {left_out} left out")
                    } else {
                        format!("kept {kept} {noun} for reference")
                    };
                    part_report.push(Severity::Info, "sketches", detail);
                }
                self.report.append_prefixed(part_report, &file);
                let left_out = history_left_out(self.report, part, self.design_file.as_deref())
                    .map(str::to_owned);
                let check = unwritten(part, &mapping.features, reason, left_out.as_deref());
                if matches!(check, Check::Flattened(_)) {
                    self.histories.push((part.name.clone(), check.clone()));
                }
                self.report
                    .push_part(part_history(part, &mapping.features, check));
                return Ok(Replay::None);
            }
        };
        let summary = self.writer.history_summary(&history);
        // A history that could not be checked, written for a writer that keeps such a history
        // hidden: the original stays the part's visible model, as for a single part.
        let mut unverified_hidden = false;
        let check = if let Some(check) = partial_check {
            if let Check::Partial(why) = &check {
                self.report
                    .push(Severity::Degraded, HISTORY, format!("{file}: {why}"));
            }
            check
        } else {
            match checked.unwrap_or(verify::Outcome::Unverified("not checked".to_owned())) {
                verify::Outcome::Matches => {
                    self.report.push(
                        Severity::Info,
                        HISTORY,
                        format!("{file}: {summary}; verified against the original in SolidCraft"),
                    );
                    Check::Verified
                }
                verify::Outcome::Unverified(why)
                    if self.writer.keep_unverified_history_hidden(&history) =>
                {
                    self.report.push_at(
                        Stage::SolidCraft,
                        Severity::Degraded,
                        HISTORY,
                        format!(
                            "{file}: {summary}; unverified: {why}; kept hidden beside the original, which stays the visible model"
                        ),
                    );
                    unverified_hidden = true;
                    Check::Unverified(why)
                }
                verify::Outcome::Unverified(why) => {
                    self.report.push_at(
                        Stage::SolidCraft,
                        Severity::Info,
                        HISTORY,
                        format!("{file}: {summary}; unverified: {why}"),
                    );
                    Check::Unverified(why)
                }
                verify::Outcome::Differs(why) => {
                    self.report
                        .append_prefixed(history::helper_notes(&part_report), &file);
                    let reason = format!("replay differs ({why})");
                    self.report.push(
                        Severity::Info,
                        HISTORY,
                        format!("{file}: flattened: {reason}"),
                    );
                    self.report.push_part(part_history(
                        part,
                        &mapping.features,
                        Check::Flattened(reason.clone()),
                    ));
                    self.histories
                        .push((part.name.clone(), Check::Flattened(reason)));
                    return Ok(Replay::None);
                }
            }
        };
        let partial = history.stop.is_some();
        self.report.append_prefixed(part_report, &file);
        if partial && history::base::only_stored(&history) {
            // Nothing in it could be edited: the visible Import already is the part.
            self.report.push(
                Severity::Info,
                HISTORY,
                format!("{file}: the kept history is only stored bodies; no hidden copy written"),
            );
            self.report
                .push_part(part_history(part, &mapping.features, check.clone()));
            self.histories.push((part.name.clone(), check));
            return Ok(Replay::None);
        }
        if history.rename_bodies(name, &mut self.bodies) && partial {
            let names = match self.writer.selected_evaluator(&self.writer.verification) {
                Ok(cli) => {
                    let design =
                        self.writer
                            .history_design(part, &history, step, Live::History, false)?;
                    let (outcome, _, names) =
                        verify::replay_named(cli.as_ref(), self.writer.timeout, &design);
                    matches!(outcome, verify::Outcome::Matches)
                        .then_some(names)
                        .flatten()
                }
                Err(_) => None,
            };
            if names.is_none() {
                self.report.push(Severity::Degraded, HISTORY, format!(
                    "{file}: cleanup body names after assembly renaming could not be verified; editable history kept hidden beside the original"
                ));
            }
            history.replayed_bodies = names;
        }
        let rest = partial && self.writer.writes_rest_visibly(&history);
        let hidden = (partial && !rest) || unverified_hidden;
        let whole = !hidden && !rest && history::base::whole(&history, part);
        let component = if hidden {
            let child = self.id();
            let occurrence = self.id();
            let label = if partial {
                "Editable history (partial)"
            } else {
                "Editable history (unverified)"
            };
            self.components
                .push(crate::document::editable_history_component(
                    child,
                    label,
                    component,
                    self.writer.resolved_version(),
                ));
            self.occurrences.push(json!({"id": occurrence, "name": format!("{label}:1"), "component": child, "parent": component, "grounded": true, "transform": column_major(&IDENTITY)}));
            // The prefix belongs to the part definition; each placement inherits its hide.
            self.placements.insert(occurrence, (child, IDENTITY));
            self.hidden.insert(occurrence);
            self.partial_hidden.insert(occurrence);
            child
        } else {
            component
        };
        if let Some(rows) = self.outcomes.get_mut(outcome_start..) {
            for (row, source) in rows.iter_mut().zip(&mapping.features) {
                row.output = source.output.clone();
            }
            crate::output_links::history(rows, &history, self.next_id - 1);
        }
        self.remember_sketch_outputs(&history);
        history.relocate(self.next_id - 1, component, &prefix(name), &mut self.taken);
        if rest {
            // The bodies it made are removed before the import, which takes their names.
            history.looks.clear();
            history.face_looks.clear();
            history.hidden_bodies.clear();
        } else if hidden {
            // The visible Import already is the part: the hidden copy builds no second body.
            history::suppress_bodies(&mut history.features);
        }
        self.mark_written(part);
        self.unused_sketches.extend(history.hidden_sketches());
        self.hidden_bodies.extend(
            history
                .hidden_bodies
                .iter()
                .map(|body| (component, body.clone())),
        );
        self.next_id = history.next_id;
        // No replay compares an assembly part's names, so its numbers stay.
        history::drop_names(&mut history.features);
        debug_assert_eq!(
            history::order::forward(&history.features),
            None,
            "a step is written before what it uses"
        );
        self.features.append(&mut history.features);
        if let Some(bodies) = history
            .replayed_bodies
            .take()
            .filter(|bodies| rest && !bodies.is_empty())
        {
            let id = self.id();
            self.features.push(json!({
                "id": id,
                "name": crate::document::REMOVE,
                "type": "remove",
                "suppressed": false,
                "component": component,
                "bodies": bodies,
            }));
        }
        self.params.append(&mut history.params);
        for rule in history.sheet_rules.drain(..) {
            if !self
                .sheet_rules
                .iter()
                .any(|known| known.get("name") == rule.get("name"))
            {
                self.sheet_rules.push(rule);
            }
        }
        self.looks.append(&mut history.looks);
        self.face_looks.append(&mut history.face_looks);
        self.report
            .push_part(part_history(part, &mapping.features, check.clone()));
        self.histories.push((part.name.clone(), check));
        Ok(match (hidden, whole) {
            (true, _) => Replay::None,
            (false, _) if rest => {
                Replay::Rest(crate::document::rest_name(history.rest_from.as_deref()))
            }
            (false, true) => Replay::IsOriginal,
            (false, false) => Replay::BesideOriginal,
        })
    }

    fn remember_sketch_outputs(&mut self, history: &history::History) {
        let offset = self.next_id.saturating_sub(1);
        for feature in &history.features {
            let Some(id) = feature.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if let (Some(source), Some(output)) =
                (history.sketch_sources.get(&id), id.checked_add(offset))
            {
                let ids = self.emitted_sketches.entry(source.clone()).or_default();
                if !ids.contains(&output) {
                    ids.push(output);
                }
            }
        }
    }

    /// Records that `part` wrote its slice's sketches under its own component.
    fn mark_written(&mut self, part: &Model) {
        self.written_sketches
            .extend(part.ir.design.sketches.iter().map(|s| s.id.to_string()));
    }

    /// Adds the sketches of the assembly's own file that no part wrote, those that map, hidden
    /// for reference as a flattened part's are, and returns their ids. A sketch in a part's
    /// slice of the source (the sketches its component owns) goes under that part's
    /// component, so a component's sketches sit with it; one that no part holds, such as a
    /// sketch of the design's own root component, goes to the design itself (SolidCraft's root
    /// component). The sketch is written once for the component, whatever number of times the
    /// component is placed.
    fn sketches(&mut self, model: &Model) -> Vec<Value> {
        if !self.writer.sketches {
            return Vec::new();
        }
        let owners = sketch_owners(model);
        let definitions =
            serde_json::to_value(&model.ir.model.product_definitions).unwrap_or_default();
        let component_owner = |owner: &str| {
            definitions.as_array().into_iter().flatten().any(|row| {
                row.get("id").and_then(Value::as_str) == Some(owner)
                    && row.pointer("/storage/kind").and_then(Value::as_str) != Some("file")
            })
        };
        let mut groups: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
        let mut unplaced_owner = 0;
        for sketch in &model.ir.design.sketches {
            let id = sketch.id.to_string();
            if self.written_sketches.contains(&id) {
                continue;
            }
            let owner = owners.get(&id);
            let component = match owner.and_then(|d| self.definition_components.get(d)) {
                Some(component) => *component,
                None => {
                    let home = self.slice_sketches.get(&id).copied().unwrap_or(0);
                    unplaced_owner +=
                        usize::from(owner.is_some_and(|id| component_owner(id)) && home == 0);
                    home
                }
            };
            groups.entry(component).or_default().insert(id);
        }
        let mut hidden = Vec::new();
        let (mut homed, mut homed_left_out) = (0, 0);
        let wire = history::SketchWire::new();
        for (component, ids) in groups {
            let (mut kept, left_out) =
                history::sketches_where(model, &wire, self.report, &|id| ids.contains(id));
            let count = kept.features.len();
            if component == 0 {
                if count > 0 || left_out > 0 {
                    let noun = if count == 1 { "sketch" } else { "sketches" };
                    let mut detail =
                        format!("kept {count} {noun} in the design itself, for reference");
                    if unplaced_owner > 0 {
                        detail.push_str(&format!(
                            "; {unplaced_owner} owned by a component the design does not write"
                        ));
                    }
                    if left_out > 0 {
                        detail.push_str(&format!("; {left_out} left out"));
                    }
                    self.report.push(Severity::Info, "sketches", detail);
                }
            } else {
                homed += count;
                homed_left_out += left_out;
            }
            if count == 0 {
                continue;
            }
            let offset = self.next_id.saturating_sub(1);
            self.remember_sketch_outputs(&kept);
            kept.relocate(offset, component, &prefix(&model.name), &mut self.taken);
            self.next_id = kept.next_id;
            hidden.extend(
                kept.features
                    .iter()
                    .filter_map(|feature| feature.get("id").cloned()),
            );
            self.features.append(&mut kept.features);
            self.params.append(&mut kept.params);
        }
        if homed > 0 || homed_left_out > 0 {
            let noun = if homed == 1 { "sketch" } else { "sketches" };
            let detail = if homed_left_out > 0 {
                format!(
                    "kept {homed} {noun} under the component that holds them, for reference; \
                     {homed_left_out} left out"
                )
            } else {
                format!("kept {homed} {noun} under the component that holds them, for reference")
            };
            self.report.push(Severity::Info, "sketches", detail);
        }
        if !self.writer.import_only {
            let rows =
                independent_sketch_outcomes(model, &wire, &self.emitted_sketches, &self.outcomes);
            if !rows.is_empty() {
                let check = sketches_check(self.writer);
                let mut part = part_history(model, &rows, check.clone());
                part.name = format!("{} independent sketches", model.name);
                let name = part.name.clone();
                self.report.push_part(part);
                self.histories.push((name, check));
                self.outcomes.extend(rows);
            }
        }
        hidden
    }

    fn unique(&mut self, base: String) -> String {
        let mut name = base.clone();
        let mut n = 2;
        while self.names.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        self.names.push(name.clone());
        name
    }
}

/// A joint kind's name for the joints' own names.
fn title(kind: &str) -> &'static str {
    match kind {
        "revolute" => "Revolute",
        "slider" => "Slider",
        _ => "Rigid",
    }
}

/// A SolidCraft joint origin at a placement: its origin, and its z and x axes.
fn snap(frame: &[[f64; 4]; 3]) -> Value {
    let column = |c: usize| -> [f64; 3] {
        [0, 1, 2].map(|r| {
            frame
                .get(r)
                .and_then(|row| row.get(c))
                .copied()
                .unwrap_or(0.0)
        })
    };
    json!({"type": "frame", "origin": column(3), "z": column(2), "x": column(0)})
}

/// The whole design's feature rows, none when it states no history: those kept with the model.
/// Without kept rows, working them out is slow on a large assembly, so callers keep the result.
fn design_rows(model: &Model) -> dutchman_core::FeatureRows {
    model.ir.feature_rows()
}

/// Why an assembly with steps of no part is only partly rebuilt.
fn unassigned_check() -> Check {
    Check::Partial(
        "some read steps could not be assigned to a part; the original geometry is retained"
            .to_owned(),
    )
}

/// Whether a step after the first `before` of `rows` was left out of the rebuilt history.
fn blocked_since(rows: &[FeatureOutcome], before: usize) -> bool {
    rows.iter()
        .skip(before)
        .any(|row| row.status == FeatureStatus::Blocked)
}

/// Gives every read step that no part lists a row with its reason, so the rows add up to the
/// steps of the source.
// True when one of the added steps could have changed a shape.
fn retain_unassigned_rows(
    model: &Model,
    rows: &[Value],
    reported: &mut Vec<FeatureOutcome>,
) -> bool {
    let mut unproven = false;
    let mut listed: BTreeSet<String> = reported
        .iter()
        .filter_map(|row| row.source_id.clone())
        .collect();
    let missing: Vec<(&str, &Value)> = rows
        .iter()
        .filter_map(|row| Some((row.get("id").and_then(Value::as_str)?, row)))
        .filter(|(id, _)| listed.insert((*id).to_owned()))
        .collect();
    if missing.is_empty() {
        return false;
    }
    let ids: Vec<String> = missing.iter().map(|(id, _)| (*id).to_owned()).collect();
    let reasons = dutchman_core::unclaimed_steps(&model.ir, &ids);
    let stated: BTreeMap<&str, Value> = model
        .ir
        .design
        .features
        .iter()
        .filter(|feature| listed.contains(feature.id.as_str()))
        .filter_map(|feature| Some((feature.id.as_str(), serde_json::to_value(feature).ok()?)))
        .collect();
    for (id, row) in missing {
        let stated = stated.get(id);
        let kind = stated
            .and_then(|feature| feature.pointer("/definition/operation/kind"))
            .or_else(|| row.pointer("/definition/value/kind"))
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let suppressed = stated
            .and_then(|feature| feature.get("suppressed"))
            .and_then(|state| state.get("value").unwrap_or(state).as_bool())
            == Some(true);
        // The occurrences hold where components are, whether or not the source's own step for a
        // placement is resolved.
        let places = kind == "place"
            || (kind == "unresolved"
                && stated
                    .and_then(|feature| feature.pointer("/definition/operation/value/family"))
                    .and_then(Value::as_str)
                    == Some("place"));
        let (status, reason) = if suppressed {
            (FeatureStatus::LeftOut, "suppressed in the source")
        } else if matches!(kind, "sketch" | "spatial_sketch" | "datum") {
            (FeatureStatus::NotNeeded, "no rebuilt step uses it")
        } else if places {
            (FeatureStatus::NotNeeded, "changes no shape")
        } else if let Some(stated) = history::shapeless(row) {
            stated
        } else {
            match reasons.get(id) {
                Some(step) if !step.needed => (FeatureStatus::NotNeeded, step.reason.as_str()),
                Some(step) => (FeatureStatus::Blocked, step.reason.as_str()),
                None => (
                    FeatureStatus::Blocked,
                    "the step was read, but its part ownership or output could not be proven; the original geometry is retained",
                ),
            }
        };
        unproven |= status == FeatureStatus::Blocked;
        reported.push(FeatureOutcome {
            body_unchecked: false,
            source_id: Some(id.to_owned()),
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: row.get("name").and_then(Value::as_str).map(str::to_owned),
            kind: kind.to_owned(),
            status,
            reason: Some(reason.to_owned()),
            ordinal: row.get("ordinal").and_then(Value::as_u64),
            variant: None,
            profile_unverified: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        });
    }
    unproven
}

/// The feature rows the design layer projects for `model`: those `wire` holds, else projected
/// now. A projection reads the whole history, so a source is projected once.
fn source_features<'w>(model: &Model, wire: &'w history::SketchWire) -> Cow<'w, [Value]> {
    if let Some(rows) = wire.projected_features(&model.ir) {
        return Cow::Borrowed(rows);
    }
    Cow::Owned(model.ir.feature_rows().to_vec())
}

/// A source sketch emitted outside a body's timeline is still an editable source feature.
/// Associate it with the ids recorded during emission, without inferring a link from a name.
fn independent_sketch_outcomes(
    model: &Model,
    wire: &history::SketchWire,
    emitted: &BTreeMap<String, Vec<u64>>,
    reported: &[FeatureOutcome],
) -> Vec<FeatureOutcome> {
    // Every outcome names an emitted sketch, so without one there is no history to read.
    if emitted.values().all(Vec::is_empty) {
        return Vec::new();
    }
    let file = model.source_file.as_deref().unwrap_or(&model.name);
    source_features(model, wire)
        .iter()
        .filter_map(|source| {
            if source.get("suppressed").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let sketch = source
                .pointer("/definition/value/value/sketch/sketch")
                .and_then(Value::as_str)?;
            if source
                .pointer("/definition/value/kind")
                .and_then(Value::as_str)
                != Some("sketch")
            {
                return None;
            }
            let ids = emitted.get(sketch)?;
            if ids.is_empty() {
                return None;
            }
            let ordinal = source.get("ordinal").and_then(Value::as_u64)?;
            let name = format!(
                "{file}: {}",
                source
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            );
            if reported.iter().any(|row| {
                row.kind == "sketch"
                    && row.ordinal == Some(ordinal)
                    && row.name.as_deref() == Some(name.as_str())
            }) {
                return None;
            }
            Some(FeatureOutcome {
                source_id: source.get("id").and_then(Value::as_str).map(str::to_owned),
                selected_face_ids: Vec::new(),
                fillet_order_evidence: None,
                blend_diagnostics: Vec::new(),
                output: dutchman_core::FeatureOutput {
                    ids: ids.clone(),
                    method: dutchman_core::OutputMatch::Emitted,
                },
                name: Some(name),
                kind: "sketch".to_owned(),
                status: FeatureStatus::Mapped,
                reason: None,
                ordinal: Some(ordinal),
                variant: None,
                profile_unverified: false,
                body_unchecked: false,
                reapplied: false,
                final_body: false,
                inferred: None,
                stated: None,
            })
        })
        .collect()
}

/// The component definition that owns each sketch of `model`, by sketch id: the one listing
/// it, else the one that owns the feature building it.
fn sketch_owners(model: &Model) -> BTreeMap<String, String> {
    if !model.ir.scope_violations().is_empty() {
        return BTreeMap::new();
    }
    dutchman_core::design_history::sketch_owners(&model.ir)
}

#[cfg(test)]
#[test]
fn a_part_keeps_only_the_decode_losses_of_its_own_design() {
    let mut report = Report::default();
    for design in ["Panel", "Panel Copy", "Other"] {
        report.push_coded(
            Severity::Degraded,
            "source",
            "f3d/feature.extrude-profile-sketch-absent",
            format!("xref {design}: Extrude scope record 950 names an absent Sketch"),
        );
    }
    let own = own_losses("Panel", report.losses());
    assert_eq!(own.len(), 1);
    assert!(own[0].detail.starts_with("xref Panel: "));
    assert!(own_losses("Missing", report.losses()).is_empty());
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
fn a_sketch_belongs_to_the_scope_whose_timeline_holds_its_owning_feature() {
    // The design layer is the only owner of a sketch: the scope whose timeline holds the feature
    // that owns it. (A component's own list of sketches, which used to override this, is gone.)
    let mut wire = serde_json::to_value(cadmpeg_ir::CadIr::empty()).unwrap();
    let (owner_a, owner_b) = ("test:design:component#a", "test:design:component#b");
    let (timeline_a, timeline_b) = ("test:design:container#a", "test:design:container#b");
    let (feature_a, feature_b) = ("test:design:feature#a", "test:design:feature#b");
    let (first, second, stray) = (
        "test:design:sketch#first",
        "test:design:sketch#second",
        "test:design:sketch#stray",
    );
    let native = json!({"kind": "native", "value": {"kind": "test:Sketch", "native_options": {}, "source_settings": {}}});
    let sketch = |id: &str, owner: &str| {
        json!({"id": id, "owner": owner, "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {}},
            "solve": {"status": "current"}, "loops": [], "native_options": {}, "source_settings": {}})
    };
    let design = &mut wire["design"];
    design["scopes"] = json!([
        {"definition": owner_a, "roots": [timeline_a], "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []},
        {"definition": owner_b, "roots": [timeline_b], "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []},
    ]);
    design["containers"] = json!([
        {"kind": "ordered", "value": {"id": timeline_a, "kind": "timeline", "members": [{"kind": "feature", "value": feature_a}], "folders": [], "rollback": {"kind": "end"}}},
        {"kind": "ordered", "value": {"id": timeline_b, "kind": "timeline", "members": [{"kind": "feature", "value": feature_b}], "folders": [], "rollback": {"kind": "end"}}},
    ]);
    design["features"] = json!([
        {"id": feature_a, "name": "A", "definition": {"operation": native}},
        {"id": feature_b, "name": "B", "definition": {"operation": native}},
    ]);
    design["sketches"] = json!([
        sketch(first, feature_a),
        sketch(second, feature_b),
        sketch(stray, "test:design:feature#elsewhere"),
    ]);
    let model = Model {
        ir: dutchman_core::ir_wire::from_str(&wire.to_string())
            .unwrap()
            .into(),
        fidelity: None,
        name: "synthetic".to_owned(),
        source_file: None,
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        preview: None,
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
    };
    assert_eq!(
        sketch_owners(&model),
        BTreeMap::from([
            (first.to_owned(), owner_a.to_owned()),
            (second.to_owned(), owner_b.to_owned()),
        ])
    );
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
fn independent_sketches_reuse_the_history_the_sketch_wire_projected() {
    const STEPS: usize = 64;
    let mut wire = serde_json::to_value(cadmpeg_ir::CadIr::empty()).unwrap();
    let timeline = "test:design:container#1";
    let feature = |n: usize| format!("test:design:feature#{n}");
    let sketch = |n: usize| format!("test:design:sketch#{n}");
    let axis = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let members: Vec<Value> = (1..=STEPS)
        .map(|n| json!({"kind": "feature", "value": feature(n)}))
        .collect();
    let features: Vec<Value> = (1..=STEPS)
        .map(|n| {
            json!({"id": feature(n), "name": format!("Section {n}"),
                "definition": {"operation": {"kind": "sketch", "value": sketch(n)}}})
        })
        .collect();
    let sketches: Vec<Value> = (1..=STEPS)
        .map(|n| {
            json!({"id": sketch(n), "owner": feature(n),
                "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                    "resolved": {"origin": axis(0.0, 0.0, 0.0), "x_axis": axis(1.0, 0.0, 0.0),
                        "y_axis": axis(0.0, 1.0, 0.0), "z_axis": axis(0.0, 0.0, 1.0)}},
                "solve": {"status": "current"}, "loops": [], "native_options": {}, "source_settings": {}})
        })
        .collect();
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": "test:design:component#1", "roots": [timeline],
        "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": timeline, "kind": "timeline",
        "members": members, "folders": [], "rollback": {"kind": "end"}}}]);
    design["features"] = json!(features);
    design["sketches"] = json!(sketches);
    let model = Model {
        preview: None,
        ir: dutchman_core::ir_wire::from_str(&wire.to_string())
            .unwrap()
            .into(),
        fidelity: None,
        name: "synthetic".to_owned(),
        source_file: None,
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
    };
    let empty = history::SketchWire::new();
    let held = history::SketchWire::new();
    history::sketches_where(&model, &held, &mut Report::default(), &|_| true);
    let projected = source_features(&model, &empty);
    let reused = source_features(&model, &held);
    assert!(matches!(projected, Cow::Owned(_)));
    // Borrowed rows are the ones already projected: no second projection ran.
    assert!(matches!(reused, Cow::Borrowed(_)));
    assert_eq!(reused.len(), STEPS);
    assert_eq!(projected, reused);

    let emitted: BTreeMap<String, Vec<u64>> =
        (1..=STEPS).map(|n| (sketch(n), vec![n as u64])).collect();
    let first = independent_sketch_outcomes(&model, &empty, &emitted, &[]);
    let second = independent_sketch_outcomes(&model, &held, &emitted, &[]);
    assert_eq!(second.len(), STEPS);
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    // A sketch already reported is not reported again, and none written means none reported.
    assert!(independent_sketch_outcomes(&model, &held, &emitted, &second).is_empty());
    assert!(independent_sketch_outcomes(&model, &held, &BTreeMap::new(), &[]).is_empty());
}

#[cfg(test)]
#[test]
fn a_design_wide_left_out_history_is_every_embedded_components_stop_not_an_absence() {
    let part = |source_file: Option<&str>| Model {
        preview: None,
        ir: cadmpeg_ir::CadIr::empty().into(),
        fidelity: None,
        name: "Bracket".to_owned(),
        source_file: source_file.map(str::to_owned),
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
    };
    let mut report = Report::default();
    report.push_coded_at(
        Stage::Project,
        Severity::Degraded,
        "history",
        "history/left-out-for-checks",
        "left out: a reason",
    );
    // Embedded in the design's own file: the design's reason is the component's.
    assert_eq!(
        history_left_out(&report, &part(Some("a.f3d")), Some("a.f3d")),
        Some("left out: a reason")
    );
    // Read from a file of its own: its history is its own to lose.
    assert_eq!(
        history_left_out(&report, &part(Some("b.f3d")), Some("a.f3d")),
        None
    );
    // A design that left no history out leaves none out of its components.
    assert_eq!(
        history_left_out(&Report::default(), &part(Some("a.f3d")), Some("a.f3d")),
        None
    );
}

/// A component name as a parameter-name prefix: letters, digits and underscores.
fn prefix(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if cleaned.starts_with(|c: char| c.is_ascii_alphabetic()) {
        cleaned
    } else {
        format!("c_{cleaned}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod hidden_tests {
    use super::*;

    #[test]
    fn a_hidden_rebuilt_body_is_hidden_at_every_placement_by_its_world_name() {
        // Component 10 is placed twice at the root and holds one placement of component 20.
        let occurrences = vec![
            json!({"id": 1, "parent": 0, "component": 10, "name": "A:1"}),
            json!({"id": 2, "parent": 0, "component": 10, "name": "A:2"}),
            json!({"id": 3, "parent": 10, "component": 20, "name": "B:1"}),
        ];
        let bodies = [(10, "Peg".to_owned()), (20, "Pin".to_owned())];
        assert_eq!(
            placed_body_names(&occurrences, &bodies, 10),
            ["Peg", "Peg (A:2)", "Pin", "Pin (A:2/B:1)"]
        );
        // A body of a component nothing places keeps its own name.
        assert_eq!(
            placed_body_names(&occurrences, &[(30, "Loose".to_owned())], 10),
            ["Loose"]
        );
        // The cap bounds the names per body.
        assert_eq!(placed_body_names(&occurrences, &bodies[..1], 1), ["Peg"]);
    }

    #[test]
    fn a_wide_fan_out_of_placements_stays_within_the_cap() {
        // Components 10, 20 and 30, each placed 60 times inside the one before: 216000 paths
        // to a body of 30, of which only the first few are named.
        let mut occurrences = Vec::new();
        let mut id = 0;
        for (component, parent) in [(10, 0), (20, 10), (30, 20)] {
            for n in 1..=60 {
                id += 1;
                occurrences.push(json!({"id": id, "parent": parent, "component": component,
                    "name": format!("C{component}:{n}")}));
            }
        }
        let names = placed_body_names(&occurrences, &[(30, "Deep".to_owned())], 5);
        assert_eq!(names.len(), 5, "{names:?}");
        assert_eq!(names[0], "Deep");
    }

    #[test]
    fn hidden_paths_past_the_cap_are_counted_as_left_shown() {
        // Component 10 is placed by occurrences 1 and 2 at the root, and holds hidden 3.
        let occurrences = vec![
            json!({"id": 1, "parent": 0, "component": 10}),
            json!({"id": 2, "parent": 0, "component": 10}),
            json!({"id": 3, "parent": 10, "component": 20}),
        ];
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let placements: BTreeMap<u64, (u64, [[f64; 4]; 3])> = [
            (1, (10, identity)),
            (2, (10, identity)),
            (3, (20, identity)),
        ]
        .into();
        let hidden = BTreeSet::from([3]);
        let (paths, left) = hidden_paths(&occurrences, &placements, &hidden, 8);
        assert_eq!(paths, [vec![1, 3], vec![2, 3]]);
        assert_eq!(left, 0);
        let (paths, left) = hidden_paths(&occurrences, &placements, &hidden, 1);
        assert_eq!(paths.len(), 1);
        assert_eq!(left, 1);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod prepare_tests {
    use super::*;
    use dutchman_core::{Format, Writer};

    #[test]
    fn a_left_out_joint_names_both_parts() {
        let cube = dutchman_core::read(
            Format::InventorPart,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../dutchman-core/tests/fixtures/synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let place = |name: Option<&str>, part| dutchman_core::Placement {
            unproven: false,
            hidden: false,
            name: name.map(str::to_owned),
            part,
            transform: IDENTITY,
        };
        let holding = |parts: Vec<Model>, placements| Assembly {
            parts: parts.into(),
            placements,
            own_part: None,
            joints: Vec::new(),
            left_out: Vec::new(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
            identities: Vec::new(),
            definitions: Vec::new(),
        };
        let mut arm = cube.clone();
        arm.name = "Arm".to_owned();
        let mut frame = cube;
        frame.name = "Frame".to_owned();
        frame.assembly = Some(holding(vec![arm], vec![place(None, 0)]));
        let assembly = holding(vec![frame], vec![place(Some("Frame:2"), 0)]);
        assert_eq!(joined_part(&assembly, &[0]), "\"Frame:2\"");
        assert_eq!(joined_part(&assembly, &[0, 0]), "\"Arm\"");
        assert_eq!(joined_part(&assembly, &[]), "the top assembly");
        assert_eq!(joined_part(&assembly, &[3]), "a part with no name");
    }

    #[test]
    fn a_worker_panic_retries_the_part_serially_without_changing_the_design() {
        let part = dutchman_core::read(
            Format::InventorPart,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../dutchman-core/tests/fixtures/synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let mut model = part.clone();
        let mut second = part.clone();
        second.name = "Forced panic".to_owned();
        model.assembly = Some(Assembly {
            parts: vec![part, second].into(),
            placements: vec![
                dutchman_core::Placement {
                    unproven: false,
                    hidden: false,
                    name: None,
                    part: 0,
                    transform: IDENTITY,
                },
                dutchman_core::Placement {
                    unproven: false,
                    hidden: false,
                    name: None,
                    part: 1,
                    transform: IDENTITY,
                },
            ],
            own_part: None,
            joints: Vec::new(),
            left_out: Vec::new(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
            identities: Vec::new(),
            definitions: Vec::new(),
        });
        let serial = SolidCraftWriter::new()
            .verification(crate::Verification::Off)
            .threads(1);
        let mut parallel = serial.clone().threads(4);
        // Exercise actual workers even when the surrounding test suite has little free memory.
        parallel.prepare_available = Some(8 << 30);
        parallel.prepare_hook = Some(|part| {
            if part.name == "Forced panic" {
                panic!("forced part preparation panic");
            }
        });
        let mut expected = Vec::new();
        let mut expected_report = Report::default();
        serial
            .write(&model, &mut expected, &mut expected_report)
            .unwrap();
        let mut actual = Vec::new();
        let mut actual_report = Report::default();
        let events = std::sync::Mutex::new(Vec::new());
        let callback = |event| events.lock().unwrap().push(event);
        let progress = dutchman_core::Progress::new(&callback);
        parallel
            .write_with_progress(&model, &mut actual, &mut actual_report, Some(&progress))
            .unwrap();
        let events = events.into_inner().unwrap();
        assert!(events
            .iter()
            .any(|event| event
                .running
                .as_ref()
                .is_some_and(|step| step.name.as_deref() == Some("Forced panic")
                    && step.kind == dutchman_core::StepKind::Preparing)));
        assert!(events
            .last()
            .unwrap()
            .running
            .as_ref()
            .unwrap()
            .name
            .is_none());
        assert_eq!(expected, actual);
        assert_eq!(actual_report.threads(), Some((4, 2)));
        let mut automatic = Vec::new();
        let mut automatic_report = Report::default();
        serial
            .clone()
            .threads(0)
            .write(&model, &mut automatic, &mut automatic_report)
            .unwrap();
        assert_eq!(automatic, expected);
        assert_eq!(automatic_report.threads(), Some((0, 1)));
        actual_report.set_threads(1, 1);
        assert_eq!(format!("{expected_report:?}"), format!("{actual_report:?}"));
    }

    #[test]
    fn nested_assembly_progress_reaches_all_planned_work() {
        let part = dutchman_core::read(
            Format::InventorPart,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../dutchman-core/tests/fixtures/synthetic_cube.ipt"),
            &mut Report::default(),
        )
        .unwrap();
        let mut model = part.clone();
        let mut second = part.clone();
        second.name = "Right".to_owned();
        model.assembly = Some(Assembly {
            parts: vec![part, second].into(),
            placements: vec![
                dutchman_core::Placement {
                    unproven: false,
                    hidden: false,
                    name: None,
                    part: 0,
                    transform: IDENTITY,
                },
                dutchman_core::Placement {
                    unproven: false,
                    hidden: false,
                    name: None,
                    part: 1,
                    transform: IDENTITY,
                },
            ],
            own_part: None,
            joints: Vec::new(),
            left_out: Vec::new(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
            identities: Vec::new(),
            definitions: Vec::new(),
        });

        model.name = "Box".into();
        let mut nested = model.clone();
        nested.name = "Frame".into();
        model.assembly.as_mut().unwrap().parts = vec![nested].into();
        model.assembly.as_mut().unwrap().placements.truncate(1);
        for threads in [1, 4] {
            let events = std::sync::Mutex::new(Vec::new());
            let callback = |event| events.lock().unwrap().push(event);
            let progress = dutchman_core::Progress::new(&callback);
            let mut writer = SolidCraftWriter::new()
                .verification(crate::Verification::Off)
                .threads(threads);
            writer.prepare_available = Some(8 << 30);
            let mut report = Report::default();
            writer
                .write_with_progress(&model, &mut Vec::new(), &mut report, Some(&progress))
                .unwrap();
            assert_eq!(
                report.threads(),
                Some((threads, if threads == 1 { 1 } else { 2 }))
            );
            let events = events.into_inner().unwrap();
            let jobs: Vec<_> = events.iter().filter_map(|e| e.job.as_ref()).collect();
            assert!(jobs
                .windows(2)
                .all(|p| p[0].done <= p[1].done && p[0].work_done <= p[1].work_done));
            let last = jobs.last().unwrap();
            assert_eq!(last.total, 4);
            assert_eq!(last.done, last.total);
            assert_eq!(last.work_done, last.work_total);
            for name in ["Box", "Frame"] {
                let levels: Vec<_> = events
                    .iter()
                    .filter_map(|e| e.assembly.as_ref())
                    .filter(|a| a.name == name)
                    .collect();
                assert!(!levels.is_empty());
                assert!(levels.windows(2).all(|p| p[0].done <= p[1].done));
                assert_eq!(levels.last().unwrap().done, levels.last().unwrap().total);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod outcome_tests {
    use super::*;

    fn named(name: &str, check: Check) -> (String, Check) {
        (name.to_owned(), check)
    }

    #[test]
    fn an_assembly_says_which_parts_were_not_checked_and_why() {
        let check = outcome(
            &[
                named("Bracket", Check::Verified),
                named(
                    "Plate",
                    Check::Unverified("timed out after 300 s".to_owned()),
                ),
            ],
            Vec::new(),
        )
        .check;
        let Check::Unverified(why) = check else {
            panic!("{check:?}")
        };
        assert!(why.contains("Plate: timed out after 300 s"), "{why}");
        assert!(!why.contains("Bracket"), "{why}");
    }

    #[test]
    fn sketches_with_no_bodies_do_not_stop_a_verified_assembly() {
        let sketches = Check::NotApplicable("no bodies to compare".to_owned());
        assert_eq!(
            outcome(
                &[
                    named("Bracket", Check::Verified),
                    named("Design independent sketches", sketches)
                ],
                Vec::new(),
            )
            .check,
            Check::Verified
        );
    }

    #[test]
    fn parts_whose_history_could_not_be_rebuilt_are_a_stop_not_an_absence_of_history() {
        let check = outcome(
            &[
                named(
                    "Bracket",
                    Check::Flattened("native is not mapped yet".to_owned()),
                ),
                named(
                    "Screw",
                    Check::NotApplicable("no feature history".to_owned()),
                ),
            ],
            Vec::new(),
        )
        .check;
        let Check::Flattened(why) = check else {
            panic!("{check:?}")
        };
        assert!(why.contains("Bracket: native is not mapped yet"), "{why}");

        let none = outcome(
            &[named(
                "Screw",
                Check::NotApplicable("no feature history".to_owned()),
            )],
            Vec::new(),
        );
        assert!(
            matches!(none.check, Check::NotApplicable(_)),
            "{:?}",
            none.check
        );
    }
    #[test]
    fn many_unchecked_parts_are_grouped_by_reason_and_counted() {
        let mut histories: Vec<(String, Check)> = (0..500)
            .map(|n| named(&format!("P{n}"), Check::Unverified("timed out".to_owned())))
            .collect();
        histories.push(named("Q", Check::Unverified("no SolidCraft".to_owned())));
        let Check::Unverified(why) = outcome(&histories, Vec::new()).check else {
            panic!("not unverified")
        };
        assert!(why.contains("P0, P1, P2, and 497 more: timed out"), "{why}");
        assert!(why.contains("Q: no SolidCraft"), "{why}");
        assert!(why.len() < 200, "{why}");
    }
}

#[cfg(test)]
mod feature_history_accounting_tests {
    use super::*;

    fn model(ir: cadmpeg_ir::CadIr) -> Model {
        Model {
            preview: None,
            ir: ir.into(),
            fidelity: None,
            name: "Synthetic assembly".to_owned(),
            source_file: None,
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        }
    }

    #[test]
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn every_source_step_no_part_holds_has_one_row_with_its_reason() {
        let mut wire = serde_json::to_value(cadmpeg_ir::CadIr::empty()).unwrap();
        let root = "test:design:component#root";
        let timeline = "test:design:container#root";
        let id = |n: usize| format!("test:design:feature#{n}");
        let native = |kind: &str| json!({"kind":"native","value":{"kind":kind,"native_options":{},"source_settings":{}}});
        let steps = [
            ("Unclaimed shape", native("test:Extrude"), false),
            (
                "Unused sketch",
                json!({"kind":"sketch","value":"test:design:sketch#1"}),
                false,
            ),
            ("Suppressed shape", native("test:Fillet"), true),
            ("Placement", native("f3d:Position"), false),
            (
                "Component Insert",
                json!({"kind":"unresolved","value":{"family":"place","native_options":{},"source_settings":{}}}),
                false,
            ),
        ];
        let members: Vec<_> = (1..=steps.len())
            .map(|n| json!({"kind":"feature","value":id(n)}))
            .collect();
        wire["design"]["scopes"] = json!([{
            "definition":root,"roots":[timeline],"active_arrangements":[],
            "occurrences":{},"current":[],"unproduced":[]
        }]);
        wire["design"]["containers"] = json!([{"kind":"ordered","value":{
            "id":timeline,"kind":"timeline","members":members,
            "folders":[],"rollback":{"kind":"end"}
        }}]);
        wire["design"]["features"] = steps
            .iter()
            .enumerate()
            .map(|(n, (name, operation, suppressed))| {
                let mut row =
                    json!({"id":id(n + 1),"name":name,"definition":{"operation":operation}});
                if *suppressed {
                    row["suppressed"] = json!({"kind":"literal","value":true});
                }
                row
            })
            .collect();
        let model = model(dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap());
        let source = design_rows(&model);
        let mut rows = Vec::new();
        retain_unassigned_rows(&model, &source, &mut rows);
        // Rebuilt plus named rows are the source's steps, its placement aside.
        assert_eq!(rows.len(), steps.len() - 1);
        let row = |name: &str| {
            rows.iter()
                .find(|row| row.name.as_deref() == Some(name))
                .unwrap()
        };
        let shape = row("Unclaimed shape");
        assert_eq!(shape.source_id, Some(id(1)));
        assert_eq!(shape.status, FeatureStatus::Blocked);
        assert!(shape.reason.as_deref().unwrap().contains("no stored state"));
        assert_eq!(row("Unused sketch").status, FeatureStatus::NotNeeded);
        assert_eq!(row("Suppressed shape").status, FeatureStatus::LeftOut);
        assert_eq!(row("Component Insert").status, FeatureStatus::NotNeeded);
        assert!(blocked_since(&rows, 0));
        // Only a shape step leaves the history incomplete.
        assert!(!blocked_since(&rows, 1));
        // A second pass adds nothing.
        retain_unassigned_rows(&model, &source, &mut rows);
        assert_eq!(rows.len(), steps.len() - 1);
    }

    #[test]
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn a_primitive_no_part_holds_has_a_row_and_changes_no_other_row() {
        let mut wire = serde_json::to_value(cadmpeg_ir::CadIr::empty()).unwrap();
        let timeline = "test:design:container#root";
        let step = "test:design:feature#1";
        let size = json!({"kind":"literal","value":4.0});
        wire["design"]["scopes"] = json!([{
            "definition":"test:design:component#root","roots":[timeline],
            "active_arrangements":[],"occurrences":{},"current":[],"unproduced":[]
        }]);
        wire["design"]["containers"] = json!([{"kind":"ordered","value":{
            "id":timeline,"kind":"timeline","members":[{"kind":"feature","value":step}],
            "folders":[],"rollback":{"kind":"end"}
        }}]);
        wire["design"]["features"] = json!([{"id":step,"name":"Unused box",
            "definition":{"operation":{"kind":"primitive","value":{
                "shape":{"kind":"box","value":{"size":[size,size,size]}},
                "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}},
                "native_options":{},"source_settings":{}}}}}]);
        let model = model(dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap());
        let mut rows = Vec::new();
        assert!(retain_unassigned_rows(
            &model,
            &design_rows(&model),
            &mut rows
        ));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source_id.as_deref(), Some(step));
        assert_eq!(rows[0].name.as_deref(), Some("Unused box"));
        assert_eq!(rows[0].kind, "primitive");
        assert_eq!(rows[0].status, FeatureStatus::Blocked);
        assert!(rows[0]
            .reason
            .as_deref()
            .unwrap()
            .contains("no stored state"));
    }

    #[test]
    fn feature_history_keeps_unmatched_steps_and_deduplicates_by_identity() {
        let source = [
            json!({"id":"first-step", "name":"Step", "ordinal":0}),
            json!({"id":"second-step", "name":"Step", "ordinal":1}),
            json!({"id":"unmatched-step", "ordinal":2}),
        ];
        let empty = model(cadmpeg_ir::CadIr::empty());
        let mut rows = Vec::new();
        retain_unassigned_rows(&empty, &source, &mut rows);
        retain_unassigned_rows(&empty, &source, &mut rows);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.status == FeatureStatus::Blocked
            && row
                .reason
                .as_deref()
                .is_some_and(|reason| reason.contains("no stored state"))));
    }

    #[test]
    fn feature_history_suppressed_step_is_left_out_and_keeps_the_design_complete() {
        let source = json!({"features":[{"id":"hole", "suppressed":true,
            "definition":{"kind":"operation", "value":{"kind":"extrude", "value":{}}}}]});
        let mut rows = Vec::new();
        assert!(!retain_unassigned_rows(
            &model(cadmpeg_ir::CadIr::empty()),
            source["features"].as_array().unwrap(),
            &mut rows
        ));
        assert_eq!(rows[0].status, FeatureStatus::LeftOut);
        assert_eq!(rows[0].reason.as_deref(), Some("suppressed in the source"));
    }

    #[test]
    fn feature_history_datum_plane_is_not_needed_and_keeps_the_design_complete() {
        let source = json!({"features":[{"id":"plane",
            "definition":{"kind":"operation", "value":{"kind":"datum_plane", "value":{}}}}]});
        let mut rows = Vec::new();
        assert!(!retain_unassigned_rows(
            &model(cadmpeg_ir::CadIr::empty()),
            source["features"].as_array().unwrap(),
            &mut rows
        ));
        assert_eq!(rows[0].status, FeatureStatus::NotNeeded);
    }

    #[test]
    fn feature_history_unassigned_shape_step_stays_blocked() {
        let source = json!({"features":[
            {"id":"plane", "definition":{"kind":"operation", "value":{"kind":"datum_plane", "value":{}}}},
            {"id":"boss", "definition":{"kind":"operation", "value":{"kind":"extrude", "value":{}}}}
        ]});
        let mut rows = Vec::new();
        assert!(retain_unassigned_rows(
            &model(cadmpeg_ir::CadIr::empty()),
            source["features"].as_array().unwrap(),
            &mut rows
        ));
        assert_eq!(rows[1].status, FeatureStatus::Blocked);
    }

    #[test]
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn steps_of_a_removed_body_are_not_needed_and_keep_the_design_complete() {
        let cube = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut wire = serde_json::to_value(&cube).unwrap();
        let root = wire["model"]["product_definitions"][0]["id"].clone();
        let timeline = "test:design:container#root";
        let id = |n: usize| format!("test:design:feature#{n}");
        let native = json!({"kind":"native","value":{"kind":"test:Shape",
            "native_options":{},"source_settings":{}}});
        wire["design"]["scopes"] = json!([{
            "definition":root,"roots":[timeline],"active_arrangements":[],
            "occurrences":{},"current":[],"unproduced":[]
        }]);
        wire["design"]["containers"] = json!([{"kind":"ordered","value":{
            "id":timeline,"kind":"timeline",
            "members":[{"kind":"feature","value":id(1)},{"kind":"feature","value":id(2)}],
            "folders":[],"rollback":{"kind":"end"}
        }}]);
        wire["design"]["features"] = json!([
            {"id":id(1),"name":"Helper","definition":{"operation":native}},
            {"id":id(2),"name":"Remove","definition":{"operation":native}}
        ]);
        let mut body = wire["geometry"]["bodies"][0].clone();
        body["id"] = json!("synthetic:helper:body#0");
        let mut records = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        records["bodies"] = json!([body]);
        let empty = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        let state = |n: usize, records: &Value| {
            json!({"id":format!("test:design:evaluation#{n}"),"scope":root,"status":"current",
                "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":id(n)}}},
                "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],
                    "names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}})
        };
        let mut last = state(2, &empty);
        last["content"]["base"] = json!({"kind":"evaluation","value":"test:design:evaluation#1"});
        last["content"]["delta"]["removed"] =
            json!([{"kind":"body","value":"synthetic:helper:body#0"}]);
        wire["design"]["evaluations"] = json!([state(1, &records), last]);
        let model = model(dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap());
        let mut rows = Vec::new();
        assert!(!retain_unassigned_rows(
            &model,
            &design_rows(&model),
            &mut rows
        ));
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert_eq!(row.status, FeatureStatus::NotNeeded);
            assert!(row.reason.as_deref().unwrap().contains("removed later"));
        }
        assert!(!blocked_since(&rows, 0));
    }

    #[test]
    fn feature_history_empty_design_adds_no_steps() {
        let mut rows = Vec::new();
        retain_unassigned_rows(&model(cadmpeg_ir::CadIr::empty()), &[], &mut rows);
        assert!(rows.is_empty());
    }
}
