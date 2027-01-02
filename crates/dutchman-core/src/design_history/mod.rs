//! A format-neutral projection of CADIR v11 `design` history into the model-history rows
//! that Dutchman's history mappers read.
//!
//! A solid extrusion joining unread input targets creates a new body only when
//! its component has no earlier potentially body-producing feature or cached input body.
//! Otherwise projection names the unread join targets in its refusal.
//!
//! No native reader states a history only in `design` except Solid Edge. The mappers read the
//! `model` arenas (`features`, `sketches`, `sketch_entities`), so a document whose `model`
//! history is empty and whose `design` history is not gets those rows built here, once, right
//! after decoding.
//!
//! The projection copies only what `design` states. A field `design` leaves silent is left out
//! of the row, or written as the row's own `unresolved` state where the row requires the field,
//! so the mapper refuses it with its own reason. A feature of a kind not projected
//! yet, or one whose operands are not projected yet, becomes a `native` row: the mapper reports
//! it as an unmapped feature and the history stops there. What the design does state about such
//! a feature (its kind and values) is kept beside the rows in [`Projected::stated`], never on
//! one. Every projected row carries
//! `source_properties.projected_from = "design"`, and the report says the history came from the
//! design layer.
//!
//! A design of several scopes (one per product definition) or a scope that states each
//! feature's component projects every component's own history: each row names its owner in
//! `product_definition`, the component the design states or the definition of its scope, and a
//! sketch a component uses that another component builds is read from the design wherever it
//! is built. The rows of a component come after those of every component whose sketches it
//! uses. A design of one scope that states no component leaves the rows unowned, as the root's
//! history is.
//!
//! A datum feature (a plane, an axis or a point) is projected from what the design resolved, so
//! the mapper reads its placement and a later feature can use it. A dimension bound to a
//! parameter is projected as the value the design resolved the parameter to, and the row names
//! the parameter in source property `bound_parameter`; a parameter with no resolved value
//! declines the feature, naming the parameter.

mod base_copy;
mod body;
mod body_targets;
mod boolean_scope;
mod carrier;
mod coil;
pub(crate) mod configuration;
mod construction;
mod consumed_picks;
pub(crate) mod datum;
mod dress_up;
mod edge_names;
mod emboss;
mod end_body;
mod extent;
mod face_edges;
pub mod handover;
mod helix;
pub mod hidden;
mod hole;
mod hole_controls;
mod imported;
mod json;
pub(crate) mod left_out;
mod loft;
mod native_picks;
pub mod omitted;
mod ops;
mod parameters;
mod pattern;
mod pattern_compute;
mod pick;
mod picked_face;
pub(crate) use hole_controls::unstored_control;
pub(crate) use pattern::restates_note;
pub(crate) use sweep::unread_control;
mod plane;
mod primitive;
mod profile_reference;
#[cfg(feature = "onshape")]
pub(crate) mod reference;
pub(crate) mod references;
pub mod retention;
mod shape_binder;
mod sheet;
mod sheet_boundary;
mod sketch;
mod spatial;
mod spatial_profiles;
mod split;
mod state_pass;
mod stated;
pub mod states;
mod stored_profile;
mod stored_solid;
mod sweep;
pub(crate) mod timeline;
pub(crate) mod unread_skips;
mod whole_sketches;
mod wire_path;

#[cfg(test)]
pub(crate) mod tests;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use crate::{Report, Severity};

use json::{kind, payload, text};

pub(crate) use parameters::readable as readable_parameter;
pub use parameters::Parameter;
pub(crate) use split::{
    CONSUMED as SPLIT_TOOLS_CONSUMED, CONSUMED_CODE as SPLIT_TOOLS_CONSUMED_CODE,
};
pub use stated::StatedFeature;

/// The design parameters of every scope the design layer states completely, scope by scope.
pub fn parameters(ir: &CadIr) -> Vec<Parameter> {
    if ir.design.parameters.is_empty() {
        return Vec::new();
    }
    let Ok(view) = crate::ir_read::ReadView::of_parameters(ir) else {
        return Vec::new();
    };
    parameters_in(&view)
}

/// The names of the Creo parameters [`parameters`] leaves out because their kind of value is
/// not read or cannot be held.
pub fn unheld_parameters(ir: &CadIr) -> Vec<String> {
    ir.design
        .parameters
        .iter()
        .filter(|row| parameters::unheld(row.id.as_str(), || row.kind.clone()))
        .map(|row| {
            row.name
                .as_ref()
                .map_or_else(|| row.id.as_str(), |name| name.as_str())
                .to_owned()
        })
        .collect()
}

/// The parameters of every scope in `view`.
pub(crate) fn parameters_in(view: &crate::ir_read::ReadView) -> Vec<Parameter> {
    view.design()
        .rows("scopes")
        .iter()
        .filter_map(|scope| text(scope, "definition"))
        .flat_map(|definition| parameters_read(view, definition))
        .collect()
}

/// The design parameters of one scope, complete or none.
pub(crate) fn parameters_read(
    view: &crate::ir_read::ReadView,
    definition: &str,
) -> Vec<parameters::Parameter> {
    parameters::read(view, definition).rows
}

/// Calls `read` with a reader of the numbers of `design`'s dimensions: a literal, or the value
/// of the parameter a dimension binds, stated or worked out from its expression.
#[cfg(feature = "onshape")]
pub(crate) fn with_numbers<T>(
    design: &Value,
    read: impl FnOnce(&dyn Fn(&Value) -> Result<f64, String>) -> T,
) -> T {
    let binder = parameters::Binder::new(design);
    read(&|dimension: &Value| binder.any(dimension))
}

/// The ordered history of one scope, complete or none.
pub(crate) fn timeline_read(
    view: &crate::ir_read::ReadView,
    definition: &str,
) -> Vec<timeline::scoped::Timeline> {
    timeline::scoped::read(view, definition).rows
}

/// The product definition whose design scope owns each sketch, by sketch id: the scope whose
/// timeline holds the sketch's owning feature. A scope the design layer cannot order completely
/// owns none.
pub fn sketch_owners(ir: &CadIr) -> BTreeMap<String, String> {
    let mut owners = BTreeMap::new();
    let Ok(view) = crate::ir_read::ReadView::new(ir) else {
        return owners;
    };
    for scope in view.design().rows("scopes") {
        let Some(definition) = text(scope, "definition") else {
            continue;
        };
        let members: BTreeSet<String> = timeline_read(&view, definition)
            .into_iter()
            .flat_map(|timeline| timeline.members)
            .collect();
        for sketch in view.design().rows("sketches") {
            if let (Some(id), Some(owner)) = (text(sketch, "id"), text(sketch, "owner")) {
                if members.contains(owner) {
                    owners.insert(id.to_owned(), definition.to_owned());
                }
            }
        }
    }
    owners
}

/// One scope's history: its features in the order the source states them.
pub(crate) struct ScopeHistory {
    /// The product definition whose design the scope is.
    pub definition: String,
    pub members: Vec<String>,
    /// The members the source rolled back.
    pub rolled_back: BTreeSet<String>,
    /// The members past the end of a further root that ends before its last step.
    pub ended: BTreeSet<String>,
}

/// Whether `feature` builds nothing in a body: a sketch, a spreadsheet or a node of the tree.
pub(crate) fn builds_no_body(feature: &cadmpeg_ir::design::feature::Feature) -> bool {
    serde_json::to_value(feature).is_ok_and(|row| timeline::independent_group_feature(&row))
}

/// The history of every scope of `design`, scope by scope in the design's own order, or `None`
/// when the design states no history it can order.
pub(crate) fn histories(design: &cadmpeg_ir::document::Design) -> Option<Vec<ScopeHistory>> {
    let history = cadmpeg_ir::document::Design {
        scopes: design.scopes.clone(),
        containers: design.containers.clone(),
        configurations: design.configurations.clone(),
        ..Default::default()
    };
    let order = timeline::order(&serde_json::to_value(&history).ok()?).ok()?;
    Some(
        order
            .scopes
            .into_iter()
            .map(|scope| ScopeHistory {
                definition: scope.definition,
                members: scope.members,
                rolled_back: scope.rolled_back,
                ended: scope.ended,
            })
            .collect(),
    )
}

/// The steps that have no part in the design as it stands: those that are suppressed and those
/// after the timeline marker. Where the design states no order, only the suppressed ones show.
pub(crate) fn inactive(design: &cadmpeg_ir::document::Design) -> BTreeSet<String> {
    let after_marker = histories(design)
        .into_iter()
        .flatten()
        .flat_map(|scope| scope.rolled_back.into_iter().chain(scope.ended));
    let off = design.features.iter().filter(|feature| {
        serde_json::to_value(&feature.suppressed)
            .is_ok_and(|state| literal_bool(&state) == Some(true))
    });
    off.map(|feature| feature.id.as_str().to_owned())
        .chain(after_marker)
        .collect()
}

/// The boolean a dimension states as a literal.
pub(crate) fn literal_bool(dimension: &Value) -> Option<bool> {
    json::literal(dimension).and_then(Value::as_bool)
}

/// The stable report subject of this projection.
const SUBJECT: &str = "design history";

/// Whether an Onshape reader diagnostic says only that the reader didn't replay a step's
/// stored geometry. Sheet-metal controls are read all the same, and rebuilt geometry is
/// checked here, so it refuses no step.
pub(crate) fn replay_only_diagnostic(detail: &str) -> bool {
    detail.starts_with("sheet-metal stored geometry replay is unresolved")
}

/// An extrude ends at a constructed plane, whose stored position replaces its construction.
pub const CODE_PLANE_LIMIT_FIXED: &str = "design-history/plane-limit-fixed";
/// A reading of a sheet-metal step that the source does not state, or cannot be kept.
pub const CODE_SHEET_ASSUMED: &str = "design-history/sheet-metal-assumed";
/// The loss code of a history read from the design layer.
pub const CODE_PROJECTED: &str = "design-history/projected";
/// A step whose body the source does not settle, tried on the only body there is.
pub const CODE_ONLY_BODY: &str = "design-history/target-body-inferred";
/// A target body that the source leaves unread, taken from a timeline that holds only one.
pub const CODE_INFERRED_TARGET: &str = CODE_ONLY_BODY;
/// The regions an extrude used, proved from the bodies stored around it.
pub const CODE_STORED_REGION: &str = "design-history/profile-region-from-body";
/// A removed face of a shell that no input state holds, found by its producer and surface.
pub const CODE_PRODUCED_FACE: &str = "design-history/face-from-producer";
/// Final body identities that could not be attached to timeline producers.
pub const CODE_UNBOUND_PARTS: &str = "design-history/parts-unbound";
/// The loss code of a feature the projection leaves to the mapper as an unmapped feature.
pub const CODE_FEATURE: &str = "design-history/feature-not-projected";
/// The loss code of a history the projection declines as a whole.
pub const CODE_DECLINED: &str = "design-history/not-projected";
/// The loss code of features the source rolled back.
pub const CODE_ROLLED_BACK: &str = "design-history/rolled-back";
/// The loss code of a sketch whose entities the design does not state as construction or not.
pub const CODE_CONSTRUCTION: &str = "design-history/construction-unstated";
/// A datum plane nothing refers to was left out because its position was not read.
pub const CODE_UNPLACED_PLANE: &str = "design-history/unplaced-plane-left-out";
/// The loss code of a step left out because it makes construction geometry only.
pub const CODE_CONSTRUCTION_STEP: &str = "design-history/construction-step";

/// A body copied from another file was brought over without its link to that file.
pub const CODE_LINK_SEVERED: &str = "design-history/linked-copy-severed";

/// A sweep or loft whose source states no body form was written as a solid.
pub const CODE_BODY_FORM: &str = "design-history/body-form-unstated";
/// A step's target body is taken together with the copies a pattern made of it.
pub const CODE_TARGET_COPIES: &str = "design-history/target-with-copies";
/// A sketch entity defined by a form that states no solved curve has no row.
pub const CODE_NO_GEOMETRY: &str = "design-history/entity-without-geometry";
/// A sketch was converted without the letters of one of its texts.
pub const CODE_TEXT_LEFT_OUT: &str = "design-history/text-left-out";
/// What the report says of a joint or rigid group that the design reader could not decode.
pub const UNREAD_JOINT: &str = "this joint can't be read yet. It changes no body, but parts may not sit where the joint puts them.";
/// An Inventor sheet-metal Cut follows the unfolded sheet across its bends.
pub const CODE_CUT_ACROSS_BEND: &str = "design-history/sheet-cut-across-bend";
/// An Inventor sheet-metal Cut makes its walls square to the flat faces.
pub const CODE_CUT_NORMAL: &str = "design-history/sheet-cut-normal";
/// The loss code of sketch texts that are kept as the curves of their outline.
pub const CODE_TEXT_OUTLINE: &str = "design-history/text-as-outline";

/// What the projection wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projected {
    /// Rows written to `model.features`, synthesized sketch features included.
    pub features: usize,
    /// Rows written to `model.sketches`.
    pub sketches: usize,
    /// Features left as `native` rows.
    pub unprojected: usize,
    /// The kind and values of each feature with an operand that was not read, by feature id.
    /// Empty when every feature was read whole.
    pub stated: BTreeMap<String, StatedFeature>,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread copied a design into JSON rows.
    static DESIGN_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the design explicitly stores snapshots in an unordered group, with no recipe.
/// An absent or unreadable timeline alone is insufficient evidence.
pub fn without_design_history(ir: &CadIr) -> bool {
    // Almost every design has an ordered timeline: answer that without copying any row.
    if !matches!(
        ir.design.containers.as_slice(),
        [cadmpeg_ir::design::container::Container::Unordered { .. }]
    ) {
        return false;
    }
    history_design(ir).is_ok_and(|design| states_no_history(&design))
}

/// The design layer as the history readers see it. An evaluation is there for what it
/// evaluates only: its stored records are read typed, and their JSON is many times their size.
pub(crate) fn history_design(ir: &CadIr) -> Result<Value, serde_json::Error> {
    #[cfg(test)]
    DESIGN_COPIES.with(|copies| copies.set(copies.get().saturating_add(1)));
    let mut design = serde_json::to_value(design_without_states(ir))?;
    let evaluations = evaluated(ir)?;
    if let Some(fields) = design.as_object_mut() {
        fields.insert("evaluations".to_owned(), Value::Array(evaluations));
    }
    Ok(design)
}

/// What each evaluation of the design is of, without its stored records.
pub(crate) fn evaluated(ir: &CadIr) -> Result<Vec<Value>, serde_json::Error> {
    ir.design
        .evaluations
        .iter()
        .map(|evaluation| Ok(json!({"of": serde_json::to_value(&evaluation.of)?})))
        .collect()
}

/// The design layer of `ir` without its evaluations.
pub(crate) fn design_without_states(ir: &CadIr) -> cadmpeg_ir::document::Design {
    let source = &ir.design;
    // Every field is named, so that an arena cadmpeg adds cannot be left out unnoticed.
    cadmpeg_ir::document::Design {
        scopes: source.scopes.clone(),
        containers: source.containers.clone(),
        features: source.features.clone(),
        sketches: source.sketches.clone(),
        sketch_entities: source.sketch_entities.clone(),
        sketch_constraints: source.sketch_constraints.clone(),
        spatial_sketches: source.spatial_sketches.clone(),
        spatial_sketch_entities: source.spatial_sketch_entities.clone(),
        spatial_sketch_constraints: source.spatial_sketch_constraints.clone(),
        parameters: source.parameters.clone(),
        spreadsheets: source.spreadsheets.clone(),
        sheet_metal_rules: source.sheet_metal_rules.clone(),
        programs: source.programs.clone(),
        configurations: source.configurations.clone(),
        arrangements: source.arrangements.clone(),
        publications: source.publications.clone(),
        evaluations: Vec::new(),
        names: source.names.clone(),
    }
}

/// [`without_design_history`] for a design already serialized.
fn states_no_history(design: &Value) -> bool {
    let containers: Vec<_> = json::rows(design, "containers").collect();
    let [container] = containers.as_slice() else {
        return false;
    };
    // Sketch owners in a root group still describe editable sketch history. Only
    // snapshot features (or no features at all) identify a history-free design.
    let snapshot = json::rows(design, "features").next().is_none()
        || json::rows(design, "features").any(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("stored")
        });
    snapshot
        && kind(container) == Some("unordered")
        && text(payload(container), "kind") == Some("group")
        && json::rows(design, "features").all(|feature| {
            matches!(
                feature
                    .pointer("/definition/operation/kind")
                    .and_then(Value::as_str),
                Some("stored" | "sketch")
            )
        })
}

fn project_without_history(design: &Value, report: &mut Report) -> Option<(Value, Projected)> {
    let sketches = sketch::Sketches::new(design);
    let mut rows = Vec::new();
    let mut entities = Vec::new();
    for record in json::rows(design, "sketches") {
        let id = text(record, "id")?;
        let (row, built_entities, _) = match sketches.build(id) {
            Ok(built) => built,
            Err(reason) => {
                report.push(
                    Severity::Degraded,
                    SUBJECT,
                    format!("sketch not supported yet: {reason}"),
                );
                return None;
            }
        };
        report_texts(&sketches, id, text(record, "name").unwrap_or(id), report);
        rows.push(row);
        entities.extend(built_entities);
    }
    let written = Projected {
        features: 0,
        sketches: rows.len(),
        unprojected: 0,
        stated: BTreeMap::new(),
    };
    let constraints = sketch::constraints(design, &rows);
    report.push(
        Severity::Info,
        SUBJECT,
        "this design was saved without design history; its bodies and sketches are carried across",
    );
    Some((
        json!({
            "features": [],
            "sketches": rows,
            "sketch_entities": entities,
            "sketch_constraints": constraints,
            "spatial_sketches": [],
            "spatial_sketch_entities": [],
            "spatial_sketch_constraints": [],
        }),
        written,
    ))
}

/// Zero-based source timeline ordinals for anonymous validation diagnostics.
pub(crate) fn validation_ordinals(ir: &CadIr) -> BTreeMap<String, usize> {
    history_design(ir)
        .ok()
        .and_then(|design| timeline::order(&design).ok())
        .map(|order| {
            order
                .members
                .into_iter()
                .enumerate()
                .map(|(n, id)| (id, n))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    pub(crate) static PROJECTION_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Builds the model-history rows (`features`, `sketches`, `sketch_entities`) the history
/// mappers read from `ir.design`, as JSON rows of the document view. The document itself keeps
/// no such rows: the design layer is its only history.
///
/// Returns the rows and what they hold, or `None` when the design states no history; a history
/// it declines is named in the report.
pub fn project(ir: &CadIr, report: &mut Report) -> Option<(Value, Projected)> {
    #[cfg(test)]
    PROJECTION_CALLS.with(|calls| calls.set(calls.get() + 1));
    let design = history_design(ir).ok()?;
    project_design(ir, &design, report)
}

/// [`project`], for a document whose reader reported `doubts` about its stored states.
pub(crate) fn project_doubting(
    ir: &CadIr,
    doubts: &states::Doubts,
    links: Option<Links>,
    report: &mut Report,
) -> Option<(Value, Projected)> {
    #[cfg(test)]
    PROJECTION_CALLS.with(|calls| calls.set(calls.get() + 1));
    let design = history_design(ir).ok()?;
    let rewritten = Rewritten {
        doubts: doubts.clone(),
        links,
        ..Rewritten::default()
    };
    let planned = project_planned(ir, &design, &rewritten, report);
    planned.map(|(rows, projected, _)| (rows, projected))
}

/// Whether `subject`, as a source diagnostic states it, is the identity of the step `id`:
/// the whole id, or the source's own key at its end.
pub(crate) fn names_step(id: &str, subject: &str) -> bool {
    id == subject || id.rsplit_once('#').is_some_and(|(_, key)| key == subject)
}

/// Project the serialized design through the same timeline and operation gates.
fn project_design(ir: &CadIr, design: &Value, report: &mut Report) -> Option<(Value, Projected)> {
    let rewritten = Rewritten::default();
    let planned = project_planned(ir, design, &rewritten, report);
    planned.map(|(rows, projected, _)| (rows, projected))
}

/// The designs that linked steps insert, by the step's id, or why one cannot be used.
pub(crate) type Links = BTreeMap<String, Result<String, String>>;

/// Feature records the projection rewrites. The plan borrows them, so its caller keeps them.
#[derive(Default)]
struct Rewritten {
    flat_ends: OnceCell<BTreeMap<String, Value>>,
    every_body: OnceCell<BTreeMap<String, Value>>,
    /// What the reader of the document reported as assumed in its stored states.
    doubts: states::Doubts,
    /// The linked designs, where their bodies were taken out of the document.
    #[cfg_attr(not(feature = "onshape"), allow(dead_code))]
    links: Option<Links>,
}

/// [`project_design`], with the plan the rows were built from. A design saved without history
/// has rows for its sketches and no plan. The plan's input topologies are in the rows.
fn project_planned<'a>(
    ir: &CadIr,
    design: &'a Value,
    rewritten: &'a Rewritten,
    report: &mut Report,
) -> Option<(Value, Projected, Option<Plan<'a>>)> {
    if states_no_history(design) {
        return project_without_history(design, report)
            .map(|(rows, projected)| (rows, projected, None));
    }
    if ir.design.features.is_empty() {
        return None;
    }
    let mut plan = match Plan::with_holders(design, &body_holders(ir)) {
        Ok(plan) => plan,
        Err(reason) => {
            report.push_coded(
                Severity::Degraded,
                SUBJECT,
                CODE_DECLINED,
                format!(
                    "the history in the design layer is not projected yet: {reason}; kept the final geometry"
                ),
            );
            return None;
        }
    };
    #[cfg(feature = "onshape")]
    {
        plan.references = match &rewritten.links {
            Some(links) => links.clone(),
            None => reference::references(ir, &plan.features),
        };
    }
    // A source diagnostic can refuse a particular feature without discarding the
    // recipe before it. Unscoped diagnostics establish no feature boundary.
    for loss in report.losses() {
        let omitted = loss.code.as_deref() == Some("onshape/record.malformed")
            && loss.detail.contains("omitted the feature");
        let refused = matches!(
            loss.code.as_deref(),
            Some("onshape/history.evaluation-boundary-partial" | "onshape/history.not-supported")
        );
        if !(omitted || refused) || replay_only_diagnostic(&loss.detail) {
            continue;
        }
        let Some((_, subject)) = loss.detail.rsplit_once("; subject: ") else {
            continue;
        };
        if subject.is_empty() {
            continue;
        }
        let identities: Vec<_> = plan
            .features
            .iter()
            .filter(|(id, feature)| {
                names_step(id, subject) || text(feature, "native_ref") == Some(subject)
            })
            .map(|(id, feature)| (id.clone(), restates_note(&loss.detail, feature)))
            .collect();
        if !identities.is_empty() {
            for (id, restated) in identities {
                if !restated {
                    plan.order.refusals.insert(id, loss.detail.clone());
                }
            }
            continue;
        }
        // The reader left out a step that has no id, so no step here is known to come before it.
        if omitted {
            if let Some(first) = plan.order.members.first() {
                plan.order
                    .refusals
                    .insert(first.clone(), loss.detail.clone());
            }
            continue;
        }
        let mut names = plan
            .features
            .iter()
            .filter(|(_, feature)| text(feature, "name") == Some(subject));
        if let Some((id, feature)) = names.next() {
            if names.next().is_none() && !restates_note(&loss.detail, feature) {
                plan.order.refusals.insert(id.clone(), loss.detail.clone());
            }
        }
    }

    plan.split_out = ir.fragment;
    plan.placed_components = ir.model.occurrences.iter().any(|occurrence| {
        occurrence.transform != Some(cadmpeg_ir::transform::Transform::identity())
    });
    plan.left_out = left_out::reasons(ir);
    plan.final_solids = ir
        .geometry
        .bodies
        .iter()
        .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
        .count();
    plan.saves_sheet = ir
        .geometry
        .bodies
        .iter()
        .any(|body| body.kind == cadmpeg_ir::topology::BodyKind::Sheet);
    if plan.order.scopes.len() == 1 && ops::one_component_builds(&plan) {
        plan.final_body_count = Some(
            ir.geometry
                .bodies
                .iter()
                .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
                .count(),
        );
        plan.saved_general_count = ir
            .geometry
            .bodies
            .iter()
            .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::General)
            .count();
    }
    plan.saved_solids_only = !ir.geometry.bodies.is_empty()
        && ir
            .geometry
            .bodies
            .iter()
            .all(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid);
    let mut outputs_index = states::StateIndex::new(ir);
    let mut doubts = rewritten.doubts.clone();
    doubts.add(states::Doubts::read(report.losses()));
    outputs_index.doubt(doubts);
    // Both lists are read once, so the check below stays linear in the feature count.
    let referenced = referenced_by_others(&plan.features);
    let sketch_owners: BTreeSet<&str> = json::rows(plan.design, "sketches")
        .filter_map(|sketch| text(sketch, "owner"))
        .collect();
    let may_be_empty: BTreeSet<String> = plan
        .order
        .members
        .iter()
        .filter(|id| plan.may_make_no_geometry(id, &referenced, &sketch_owners))
        .cloned()
        .collect();
    let state_pass::Answers {
        steps,
        result_topologies,
        entities,
    } = state_pass::read(&mut plan, &outputs_index, &may_be_empty);
    plan.base_copies = plan
        .order
        .members
        .iter()
        .filter_map(|id| {
            let feature = plan
                .features
                .get(id)
                .filter(|feature| base_copy::is_base_copy(feature))?;
            // A base feature has no tool result, so the pass read every body it made.
            let stored = steps.get(id).map_or(0, |step| step.made.len());
            let copy = base_copy::project(ir, design, feature, stored);
            Some((id.clone(), copy))
        })
        .collect();
    // Features with neither a stored state of their scope nor one found elsewhere.
    plan.unevaluated = plan
        .order
        .members
        .iter()
        .filter(|id| !outputs_index.has_evaluations(id))
        .filter(|id| {
            !plan
                .input_topologies
                .iter()
                .any(|state| text(state, "input_of") == Some(id.as_str()))
        })
        .cloned()
        .collect();
    for (name, note) in end_body::resolve(ir, &mut plan, &outputs_index, &rewritten.flat_ends) {
        report.push_coded(Severity::Info, &name, CODE_PLANE_LIMIT_FIXED, note);
    }
    let construction::Constructions {
        steps: constructions,
        refusals,
    } = construction::find(&plan, &entities);
    plan.constructions = constructions;
    plan.offset_bodies = end_body::offset_bodies(ir, &plan);
    plan.after_possible_body = after_possible_body(
        &plan.order.members,
        &plan.owners,
        &plan.features,
        &plan.constructions,
    );
    for (id, reason) in refusals {
        plan.order.refusals.entry(id).or_insert(reason);
    }
    let body_targets = body_targets::settle(&mut plan, &rewritten.every_body);
    let mut out = Rows::default();
    plan.result_topologies = result_topologies;
    let named = body_targets.results(&plan.result_topologies);
    plan.result_topologies.extend(named);
    plan.body_targets = body_targets;
    // Attached sketches may pick a linked plane rather than carry a second copy of its solved
    // frame. Give the sketch reader the same proven plane.
    let sketches = sketch::Sketches::with_linked_planes(design, &plan.linked_planes());
    let binder = parameters::Binder::new(design);
    plan.stored_regions = stored_profile::collect(&plan, &sketches, &binder, &outputs_index);
    outputs_index.release_states();
    for id in &plan.order.members {
        // A step refused since the states were read stays, with its reason.
        let geometry_free = steps.get(id).is_some_and(|step| step.unchanged)
            && !plan.order.refusals.contains_key(id);
        if geometry_free {
            report.push_coded(
                Severity::Info,
                plan.features.get(id).and_then(|feature| text(feature, "name")).unwrap_or(id),
                "design-history/no-solid-geometry",
                "the feature was left out because it makes no solid geometry; its complete stored states before and after are equal",
            );
            continue;
        }
        if plan.unused_unplaced_plane(id) {
            report.push_coded(
                Severity::Info,
                plan.features.get(id).and_then(|feature| text(feature, "name")).unwrap_or(id),
                CODE_UNPLACED_PLANE,
                "the datum plane was left out because its position could not be read; nothing in the design refers to it",
            );
            continue;
        }
        plan.feature(id, &sketches, &binder, &mut out, report);
    }
    // Sketches outside the timeline remain reference geometry. Their owning
    // feature supplies identity, not an invented position in editable history.
    for record in json::rows(design, "sketches") {
        let Some(id) = text(record, "id") else {
            continue;
        };
        if out.sketches.iter().any(|row| text(row, "id") == Some(id)) {
            continue;
        }
        if plan.sketch_features.contains_key(id) {
            continue;
        }
        match sketches.build(id) {
            Ok((row, entities, _)) => {
                report_texts(&sketches, id, text(record, "name").unwrap_or(id), report);
                out.sketches.push(row);
                out.entities.extend(entities);
            }
            Err(reason) => report.push(
                Severity::Degraded,
                text(record, "name").unwrap_or(id),
                format!("reference sketch not supported yet: {reason}"),
            ),
        }
    }
    // 3D sketches no timeline row binds stay reference geometry the same way: a later feature
    // may name their curves, and an owner whose own sketch has no stated plane still leaves them.
    for record in json::rows(design, "spatial_sketches") {
        let Some(id) = text(record, "id") else {
            continue;
        };
        if out
            .spatial_sketches
            .iter()
            .any(|row| text(row, "id") == Some(id))
        {
            continue;
        }
        match spatial::project(design, id) {
            Ok((mut row, entities, constraints)) => {
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("construction_notes");
                    if let Some(profiles) = plan.spatial_profiles.sketches.get(id) {
                        fields.insert("profiles".into(), json!(profiles));
                    }
                }
                out.spatial_sketches.push(row);
                out.spatial_entities.extend(entities);
                out.spatial_constraints.extend(constraints);
            }
            Err(reason) => report.push(
                Severity::Info,
                text(record, "name").unwrap_or(id),
                format!("reference 3D sketch not supported yet: {reason}"),
            ),
        }
    }
    // Output identity is optional: never use it to select timeline members.
    let historical_bodies: BTreeSet<&str> = plan
        .input_topologies
        .iter()
        .filter_map(|state| state.get("bodies").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let final_bodies: BTreeSet<&str> = ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.as_str())
        .collect();
    let mut bound = BTreeSet::new();
    for row in &mut out.features {
        if let Some(id) = row.get("id").and_then(Value::as_str) {
            // Stored geometry names the bodies it holds in its own operation.
            let held = plan
                .features
                .get(id)
                .and_then(|f| f.pointer("/definition/operation"))
                .filter(|op| {
                    op.get("kind").and_then(Value::as_str) == Some("stored")
                        && op.get("value").is_some_and(ops::is_imported_solid)
                })
                .and_then(|op| op.pointer("/value/bodies"))
                .and_then(Value::as_array)
                .map(|bodies| {
                    bodies
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                });
            let named = held.is_none();
            let step = steps.get(id);
            let mut outputs = held.unwrap_or_else(|| {
                step.map_or_else(
                    || outputs_index.final_outputs(id),
                    |step| step.final_outputs.clone(),
                )
            });
            if named && outputs.is_empty() {
                outputs = step.map_or_else(
                    || outputs_index.named_outputs(id),
                    |step| step.named_outputs.clone(),
                );
                if plan
                    .features
                    .get(id)
                    .and_then(|f| f.pointer("/definition/operation/kind"))
                    .and_then(Value::as_str)
                    != Some("transform_bodies")
                {
                    let sketch = row
                        .pointer("/definition/value/kind")
                        .and_then(Value::as_str)
                        == Some("sketch");
                    let produced = step.map_or(&[][..], |step| step.made.as_slice());
                    outputs.retain(|id| {
                        final_bodies.contains(id.as_str())
                            || produced.contains(id)
                            || (sketch && historical_bodies.contains(id.as_str()))
                    });
                }
            }
            if !outputs.is_empty() {
                bound.extend(outputs.iter().cloned());
                row["outputs"] = json!(outputs);
            }
        }
    }
    let unbound = ir
        .geometry
        .bodies
        .iter()
        .filter(|body| !bound.contains(body.id.as_str()))
        .count();
    if unbound > 0 && !out.features.is_empty() {
        report.push_coded(
            Severity::Degraded,
            SUBJECT,
            CODE_UNBOUND_PARTS,
            format!("{unbound} final bodies could not be bound to their producing features; timeline rows are kept, but part identities and colors are not bound to those rows"),
        );
    }
    // The last read of the stored states: free them before the rows are assembled.
    drop(outputs_index);
    let (rows, projected) = out.finish(report, &mut plan)?;
    Some((rows, projected, Some(plan)))
}

/// An extrude start or end picked on faces of the state after the feature `after`.
struct PinnedExtent<'a> {
    feature: String,
    after: &'a str,
    /// The position as the selection states it.
    at: &'a Value,
    faces: BTreeSet<&'a str>,
}

/// The history the design states, ahead of any row.
///
/// It borrows the serialized design, which holds every stored state: a copy of it would double
/// the memory of a large history.
struct Plan<'a> {
    imported: BTreeMap<String, Result<Value, String>>,
    design: &'a Value,
    /// The row and report note of each `FreeCAD` base feature of the timeline, or why its file
    /// does not state the solid it starts from.
    base_copies: BTreeMap<String, Result<(Value, String), String>>,
    references: BTreeMap<String, Result<String, String>>,
    spatial_profiles: spatial_profiles::Profiles,
    input_topologies: Vec<Value>,
    /// Unread joins whose stored input state holds a body, cannot be read or is ambiguous.
    stored_inputs: BTreeSet<String>,
    /// Features with an earlier possible body producer in their component.
    after_possible_body: BTreeSet<String>,
    /// Positions in `input_topologies` by the feature that reads the state, built at the first
    /// lookup, after every state is collected.
    input_index: OnceCell<BTreeMap<String, Vec<usize>>>,
    input_topology_limit_exceeded: bool,
    /// The entries the topology rows share.
    parts: crate::state_parts::Parts,
    input_topologies_by_feature: BTreeMap<String, Vec<usize>>,
    /// The face carriers of states extrude picks are pinned to, by consumer and by the other
    /// feature whose end state is pinned. An absent entry is a pin to the consumer itself, or
    /// to a feature that is neither earlier in its scope nor later in its timeline.
    pinned_faces: BTreeMap<(String, String), states::PinnedState>,
    proven_joins: BTreeMap<String, String>,
    /// The steps stated as joins that merged nothing, as the states around them show: their
    /// bodies stay apart from the earlier ones.
    separate_joins: BTreeSet<String>,
    /// The bodies each step that removes bodies took out of the model, as the states around it
    /// show, for the steps that pick a body the source does not resolve.
    removed_bodies: BTreeMap<String, Vec<String>>,
    /// For each Boolean or combine with a pick the source does not resolve, what the states
    /// around it show it did to its input bodies, or why they do not show it.
    touched_bodies: BTreeMap<String, Result<states::Touched, String>>,
    /// The bodies each hole with unread targets changes among several, or why none is proven.
    hole_targets: BTreeMap<String, Result<Vec<String>, String>>,
    /// The same for a hole beside a stored state that leaves bodies out. The hole's own size
    /// and axis still have to confirm it.
    hole_changes: BTreeMap<String, Result<states::HoleChange, states::NoChange>>,
    /// The bodies of saved free edges in the input states of those holes.
    hole_wires: BTreeMap<String, BTreeSet<String>>,
    /// The bodies each feature made, for the features a Boolean or hole target names.
    target_producers: BTreeMap<String, Vec<String>>,
    /// The bodies each extrude or revolve changed, for one whose target names a feature that made
    /// several bodies, or why its stored states do not show them.
    step_changes: BTreeMap<String, Result<Vec<String>, String>>,
    /// What each of those features can have made when its own result does not tell.
    target_windows: BTreeMap<String, states::BodyWindow>,
    /// The solids around each pattern that names a seed body by its feature's result.
    seed_solids: BTreeMap<String, states::Solids>,
    axis_producers: BTreeMap<String, String>,
    creation_proofs: BTreeSet<String>,
    creation_producers: BTreeMap<String, String>,
    datum_inputs: BTreeSet<String>,
    unevaluated: BTreeSet<String>,
    /// Why planes and sketches of other components aren't in this part, by id.
    left_out: BTreeMap<String, String>,
    /// The number of solid bodies the finished design or part holds.
    final_solids: usize,
    /// How many bodies the source saves that are not proven to be a solid or a sheet, where
    /// `final_body_count` is stated.
    saved_general_count: usize,
    /// The design is a part cut out of a larger one, whose other components it does not hold.
    split_out: bool,
    /// Whether an occurrence places its component away from the design's frame, or nothing
    /// says that it does not.
    placed_components: bool,
    /// How many solids the source saves, where one component builds them all.
    final_body_count: Option<usize>,
    /// The source saves a sheet body.
    saves_sheet: bool,
    /// Steps that make construction geometry only, left out of the history.
    constructions: BTreeSet<String>,
    /// The offset steps among them whose surface body the writer can build.
    offset_bodies: BTreeMap<String, Value>,
    /// The target lists that name bodies by the steps that made them.
    body_targets: body_targets::BodyTargets,
    result_topologies: Vec<Value>,
    /// The flat faces of the one new solid each loft made, or those a joining loft added, for
    /// lofts with a section whose source names its sketch and not the region.
    made_flats: BTreeMap<String, Vec<states::FlatFace>>,
    order: timeline::Order,
    /// Design feature records by id.
    features: BTreeMap<String, &'a Value>,
    /// The id of the feature row that carries each sketch, by sketch id.
    sketch_features: BTreeMap<String, String>,
    /// The sketches each timeline feature owns and no timeline feature carries, by owner id.
    owned: BTreeMap<String, Vec<String>>,
    /// Complete reference sketches absent from history, emitted at their first consumer.
    borrowed: BTreeSet<String>,
    /// Timeline position of each feature, for input-state selection checks.
    positions: BTreeMap<String, usize>,
    /// The product definition that owns each timeline feature: the component the design states,
    /// else the definition of the scope whose timeline holds it when the design states several
    /// scopes. A feature of a design of one scope that states no component has none, as the
    /// root's history has none.
    owners: BTreeMap<String, Option<String>>,
    /// Whether the source saved at least one body and every saved body is a solid.
    saved_solids_only: bool,
    /// The sketch regions of each extrude whose picks name none, or why the stored bodies
    /// settle no single choice.
    stored_regions: BTreeMap<String, Result<Vec<Value>, String>>,
}

impl<'a> Plan<'a> {
    /// Whether the feature is a hole that leaves its target bodies unread.
    fn has_unread_hole_targets(&self, id: &str) -> bool {
        self.features.get(id).is_some_and(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("hole")
                && feature.pointer("/definition/operation/value/targets")
                    == Some(&json!({
                        "kind":"selected", "at":{"kind":"input"}, "picks":{"kind":"unread"}
                    }))
        })
    }

    /// Whether the feature is a join whose target picks the source does not state.
    fn joins_unread_targets(&self, id: &str) -> bool {
        self.features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation/value/output"))
            .is_some_and(ops::unread_join_output)
    }

    /// Whether the feature's join is proven by the states around it.
    fn reads_join_proof(&self, id: &str) -> bool {
        self.features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation/value/output"))
            .is_some_and(ops::reads_join_proof)
    }

    /// The features that a Boolean target, hole target or pattern seed names.
    fn named_producers(&self) -> BTreeSet<&'a str> {
        self.features
            .values()
            .flat_map(|feature| {
                [
                    "/definition/operation/value/output/boolean/targets/picks/value",
                    "/definition/operation/value/targets/picks/value",
                    "/definition/operation/value/seeds/bodies/picks/value",
                ]
                .into_iter()
                .filter_map(|path| feature.pointer(path)?.as_array())
            })
            .flatten()
            .filter_map(body::named_feature)
            .collect()
    }

    /// Whether the feature is a loft whose section is read from the solid it made.
    fn reads_made_solid(&self, id: &str) -> bool {
        self.features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation"))
            .is_some_and(loft::reads_made_solid)
    }

    /// The patterns that name a seed body by a feature's result.
    fn seeded_by_results(&self) -> Vec<String> {
        self.features
            .iter()
            .filter(|(_, feature)| {
                feature
                    .pointer("/definition/operation/value/seeds/bodies/picks/value")
                    .and_then(Value::as_array)
                    .is_some_and(|picks| picks.iter().any(|p| body::named_feature(p).is_some()))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The features the targets of an extrude or a revolve name.
    fn named_targets(&self, id: &str) -> impl Iterator<Item = &str> {
        self.features
            .get(id)
            .filter(|feature| {
                matches!(
                    feature
                        .pointer("/definition/operation/kind")
                        .and_then(Value::as_str),
                    Some("extrude" | "revolve")
                )
            })
            .and_then(|feature| {
                feature.pointer("/definition/operation/value/output/boolean/targets/picks/value")
            })
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(body::named_feature)
    }

    /// Whether the target of the extrude or revolve `id` names a feature that made several bodies.
    fn targets_one_of_several(&self, id: &str) -> bool {
        self.named_targets(id).any(|producer| {
            self.target_producers
                .get(producer)
                .is_some_and(|made| made.len() > 1)
        })
    }

    /// Whether a native feature nothing refers to may be left out, once the states before and
    /// after it are shown to be equal.
    fn may_make_no_geometry(
        &self,
        id: &str,
        referenced: &BTreeSet<&str>,
        sketch_owners: &BTreeSet<&str>,
    ) -> bool {
        self.features.get(id).is_some_and(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("native")
                && feature
                    .pointer("/definition/operation/value/kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| {
                        // Specific native handlers in ops::project keep the first chance,
                        // including handlers that explain why replay must stop.
                        kind.starts_with("sldprt:")
                            && !matches!(
                                kind.rsplit(':').next(),
                                Some(
                                    "tree_node"
                                        | "mirror_shape"
                                        | "JointOrigin"
                                        | "As-built"
                                        | "As-built Joint"
                                )
                            )
                    })
                && unsupported_envelope(feature).is_none()
                && !self.order.refusals.contains_key(id)
                && self.owned.get(id).is_none_or(Vec::is_empty)
                && !referenced.contains(id)
                && !sketch_owners.contains(id)
        })
    }

    /// A plan of `design` alone, without the bodies its definitions hold.
    #[cfg(test)]
    fn new(design: &'a Value) -> Result<Self, String> {
        Self::with_holders(design, &BTreeMap::new())
    }

    /// `holders` names the one definition that holds each body, as [`body_holders`] reads it.
    fn with_holders(design: &'a Value, holders: &BTreeMap<&str, &str>) -> Result<Self, String> {
        let mut order = timeline::order(design)?;
        let features: BTreeMap<String, &Value> = json::rows(design, "features")
            .filter_map(|feature| Some((text(feature, "id")?.to_owned(), feature)))
            .collect();
        for id in &order.members {
            if !features.contains_key(id) {
                return Err(format!(
                    "the timeline names a feature that is not stated ({id})"
                ));
            }
        }
        // Linked documents carry their own scopes for companion conversion. Their
        // features must not also run in the host before the Insert Design.
        let linked: BTreeSet<&str> = features
            .values()
            .filter_map(|feature| {
                let origin = feature.pointer("/definition/operation/value/origin")?;
                (text(origin, "kind") == Some("linked"))
                    .then(|| {
                        origin
                            .pointer("/document/definition")
                            .and_then(Value::as_str)
                    })
                    .flatten()
            })
            .collect();
        let source_members: BTreeSet<String> = order
            .scopes
            .iter()
            .filter(|scope| linked.contains(scope.definition.as_str()))
            .flat_map(|scope| scope.members.iter().cloned())
            .collect();
        order
            .scopes
            .retain(|scope| !linked.contains(scope.definition.as_str()));
        order.members.retain(|id| !source_members.contains(id));
        sort_scopes(design, &features, &mut order)?;
        let several = order.scopes.len() > 1;
        let mut owners = BTreeMap::new();
        for scope in &order.scopes {
            for id in &scope.members {
                let component = features
                    .get(id)
                    .and_then(|feature| text(feature, "component"))
                    .map(str::to_owned);
                owners.insert(
                    id.clone(),
                    component.or_else(|| {
                        several.then(|| {
                            features
                                .get(id)
                                .and_then(|feature| holder_of_bodies(feature, holders))
                                .unwrap_or(&scope.definition)
                                .to_owned()
                        })
                    }),
                );
            }
        }
        let in_timeline: BTreeSet<&str> = order.members.iter().map(String::as_str).collect();
        let sketch_index = sketch::Sketches::new(design);
        let mut sketch_features = BTreeMap::new();
        for id in &order.members {
            if let Some(sketch) = features
                .get(id)
                .copied()
                .and_then(sketch_of)
                .and_then(|id| sketch_index.resolve(id))
            {
                sketch_features.insert(sketch.to_owned(), id.clone());
            }
        }
        let mut owned: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut sketches: Vec<(&str, &str)> = json::rows(design, "sketches")
            .filter_map(|sketch| Some((text(sketch, "id")?, text(sketch, "owner")?)))
            .collect();
        sketches.sort_unstable();
        for (sketch, owner) in sketches {
            if sketch_features.contains_key(sketch) || !in_timeline.contains(owner) {
                continue;
            }
            // A stored body is not a recipe. A later sheet may nevertheless
            // explicitly consume its owned sketch's own solved curves.
            let sheet_consumes = features.values().any(|feature| {
                feature
                    .pointer("/definition/operation/value/kind/value/profile/picks/value")
                    .and_then(Value::as_array)
                    .is_some_and(|picks| {
                        picks.iter().any(|pick| {
                            let target = pick.get("target").unwrap_or(&Value::Null);
                            match kind(target) {
                                Some("sketch") => payload(target).as_str() == Some(sketch),
                                Some("sketch_region") => {
                                    text(payload(target), "sketch") == Some(sketch)
                                }
                                Some("sketch_entity") => {
                                    payload(target).as_str().is_some_and(|id| {
                                        json::rows(design, "sketch_entities").any(|entity| {
                                            text(entity, "id") == Some(id)
                                                && text(entity, "sketch") == Some(sketch)
                                        })
                                    })
                                }
                                _ => false,
                            }
                        })
                    })
            });
            if features
                .get(owner)
                .and_then(|feature| feature.pointer("/definition/operation/kind"))
                .and_then(Value::as_str)
                == Some("stored")
                && !sheet_consumes
            {
                continue;
            }
            sketch_features.insert(sketch.to_owned(), synthetic(owner, sketch));
            owned
                .entry(owner.to_owned())
                .or_default()
                .push(sketch.to_owned());
        }
        // A resolved design sketch need not have a timeline feature (for example a
        // linked reference). Carry its stated content once, immediately before the
        // first consumer. Existing timeline carriers retain their input-state checks.
        let mut borrowed = BTreeSet::new();
        let mut incomplete = BTreeSet::new();
        for consumer in &order.members {
            let Some(operation) = features
                .get(consumer)
                .and_then(|f| f.pointer("/definition/operation/value"))
            else {
                continue;
            };
            let selections = operation
                .get("profile")
                .into_iter()
                .chain(json::rows(operation, "sections").filter_map(|section| section.get("form")));
            for selection in selections {
                let normalized = profile_reference::resolve(selection).ok().flatten();
                let selection = match &normalized {
                    Some(profile_reference::Resolved::Sketch(selection)) => selection,
                    None => selection,
                };
                if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
                    || selection.get("native").is_some()
                {
                    continue;
                }
                let picks = json::rows(selection.get("picks").unwrap_or(&Value::Null), "value");
                for (index, pick) in picks.enumerate() {
                    let target = pick.get("target").unwrap_or(&Value::Null);
                    let sketch = match kind(target) {
                        Some("sketch") => payload(target)
                            .as_str()
                            .and_then(|s| sketch_index.resolve(s)),
                        Some("sketch_region") => {
                            text(payload(target), "sketch").and_then(|s| sketch_index.resolve(s))
                        }
                        Some("sketch_entity") => payload(target)
                            .as_str()
                            .and_then(|s| sketch_index.sketch_of(s)),
                        // A first pick that states only its sketch.
                        Some("native") if index == 0 && pick.get("resolved").is_none() => target
                            .pointer("/value/within")
                            .filter(|within| kind(within) == Some("sketch"))
                            .and_then(|within| payload(within).as_str())
                            .and_then(|s| sketch_index.resolve(s)),
                        _ => None,
                    };
                    let Some(sketch) = sketch else { continue };
                    if sketch_features.contains_key(sketch) || incomplete.contains(sketch) {
                        continue;
                    }
                    let complete = sketch_index.build(sketch).is_ok_and(|(row, entities, _)| {
                        row.pointer("/placement/kind").and_then(Value::as_str) == Some("resolved")
                            && !entities.is_empty()
                            && sketch::unsolved_entities(&sketch_index, sketch).is_empty()
                    });
                    if !complete {
                        incomplete.insert(sketch);
                        continue;
                    }
                    sketch_features.insert(sketch.to_owned(), synthetic(consumer, sketch));
                    owned
                        .entry(consumer.clone())
                        .or_default()
                        .push(sketch.to_owned());
                    borrowed.insert(sketch.to_owned());
                }
            }
        }
        let positions = order
            .members
            .iter()
            .enumerate()
            .map(|(position, id)| (id.clone(), position))
            .collect();
        // No step is known to make construction geometry only yet.
        let after_possible_body =
            after_possible_body(&order.members, &owners, &features, &BTreeSet::new());
        Ok(Self {
            imported: BTreeMap::new(),
            design,
            base_copies: BTreeMap::new(),
            spatial_profiles: spatial_profiles::Profiles::new(design),
            input_topologies: Vec::new(),
            stored_inputs: BTreeSet::new(),
            after_possible_body,
            input_index: OnceCell::new(),
            input_topology_limit_exceeded: false,
            parts: crate::state_parts::Parts::default(),
            input_topologies_by_feature: BTreeMap::new(),
            pinned_faces: BTreeMap::new(),
            proven_joins: BTreeMap::new(),
            separate_joins: BTreeSet::new(),
            removed_bodies: BTreeMap::new(),
            touched_bodies: BTreeMap::new(),
            hole_targets: BTreeMap::new(),
            hole_changes: BTreeMap::new(),
            hole_wires: BTreeMap::new(),
            target_producers: BTreeMap::new(),
            step_changes: BTreeMap::new(),
            target_windows: BTreeMap::new(),
            seed_solids: BTreeMap::new(),
            axis_producers: BTreeMap::new(),
            creation_proofs: BTreeSet::new(),
            creation_producers: BTreeMap::new(),
            datum_inputs: BTreeSet::new(),
            unevaluated: BTreeSet::new(),
            left_out: BTreeMap::new(),
            final_solids: 0,
            saved_general_count: 0,
            split_out: false,
            placed_components: false,
            final_body_count: None,
            saves_sheet: false,
            constructions: BTreeSet::new(),
            offset_bodies: BTreeMap::new(),
            body_targets: body_targets::BodyTargets::default(),
            references: BTreeMap::new(),
            result_topologies: Vec::new(),
            made_flats: BTreeMap::new(),
            positions,
            order,
            features,
            sketch_features,
            owned,
            borrowed,
            owners,
            saved_solids_only: false,
            stored_regions: BTreeMap::new(),
        })
    }

    /// The component whose coordinates the feature is in: the one it states, or else the one
    /// whose timeline holds it.
    fn component(&self, id: &str) -> Option<&str> {
        self.owners.get(id).and_then(Option::as_deref).or_else(|| {
            self.order
                .scopes
                .iter()
                .find(|scope| scope.members.iter().any(|member| member == id))
                .map(|scope| scope.definition.as_str())
        })
    }

    /// `reason`, why the feature stops, with why a plane or sketch it uses isn't in this part.
    fn with_left_out(
        &self,
        feature: &Value,
        sketches: &sketch::Sketches<'_>,
        reason: String,
    ) -> String {
        if self.left_out.is_empty() {
            return reason;
        }
        let why = references::of(feature, None, std::iter::empty::<&Value>())
            .into_iter()
            .filter(|reference| !reference.solved)
            .find_map(|reference| match reference.target {
                references::Target::Feature(id)
                | references::Target::Sketch(id)
                | references::Target::SketchPart(id) => self.left_out.get(&id),
                references::Target::SketchEntity(id) => self.left_out.get(sketches.sketch_of(&id)?),
            });
        match why {
            Some(why) => format!("{reason}; {why}"),
            None => reason,
        }
    }

    /// Every stored input state of the feature. More than one is ambiguous, so all are kept.
    fn input_states<'s>(&'s self, id: &str) -> impl Iterator<Item = &'s Value> {
        self.input_index
            .get_or_init(|| {
                let mut index: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                for (row, state) in self.input_topologies.iter().enumerate() {
                    if let Some(consumer) = text(state, "input_of") {
                        index.entry(consumer.to_owned()).or_default().push(row);
                    }
                }
                index
            })
            .get(id)
            .into_iter()
            .flatten()
            .filter_map(|row| self.input_topologies.get(*row))
    }

    /// The datum features whose linked plane is proven, by their place in the design's feature
    /// list, each a copy that states the plane as its resolved frame. Nothing else in the design
    /// differs, so only these features are copied.
    fn linked_planes(&self) -> BTreeMap<usize, Value> {
        json::rows(self.design, "features")
            .enumerate()
            .filter_map(|(index, feature)| {
                // A linked plane, a datum whose stored frame stands in for its members, or a
                // plane with no frame of its own that rests on a built or an earlier plane.
                let element = "/definition/operation/value/element/value";
                let input = feature
                    .pointer(element)
                    .and_then(|value| value.pointer("/inputs/0/reference"));
                let rests_on_a_plane = feature
                    .pointer("/definition/operation/kind")
                    .and_then(Value::as_str)
                    == Some("datum")
                    && feature
                        .pointer(element)
                        .is_some_and(|value| value.get("resolved").is_none())
                    && input.is_some_and(|reference| {
                        kind(reference) == Some("built")
                            || reference
                                .pointer("/value/picks/value/0/target/kind")
                                .and_then(Value::as_str)
                                == Some("datum")
                    });
                if feature
                    .pointer("/definition/operation/value/link")
                    .is_none()
                    && !datum::stored_member_plane(feature)
                    && !rests_on_a_plane
                {
                    return None;
                }
                let projected = datum::project_in(feature, self).ok()?;
                if kind(&projected) != Some("datum_plane") {
                    return None;
                }
                projected.pointer("/value/frame")?;
                feature
                    .pointer("/definition/operation/value/element/value")
                    .filter(|value| value.is_object())?;
                let mut linked = feature.clone();
                datum::state_plane(&mut linked, &projected);
                Some((index, linked))
            })
            .collect()
    }

    /// A topology row with every list in place.
    fn whole<'v>(&self, row: &'v Value) -> Cow<'v, Value> {
        self.parts.whole(row)
    }

    /// The input rows of `feature`, whole, for the readers that search a list of rows.
    fn whole_inputs(&self, feature: &str) -> Vec<Value> {
        self.input_topologies
            .iter()
            .filter(|row| text(row, "input_of") == Some(feature))
            .map(|row| self.whole(row).into_owned())
            .collect()
    }

    /// The feature the consumer's single stored input state follows, when it states one.
    fn input_after(&self, id: &str) -> Option<&str> {
        let mut states = self
            .input_topologies
            .iter()
            .filter(|s| text(s, "input_of") == Some(id) && s.get("selection_at").is_none());
        let first = states.next()?;
        if states.next().is_some() {
            return None;
        }
        json::state_input_after(first)
    }

    /// The extrude start and end faces picked in the state of another feature. The feature's
    /// own input is among them: which state that is shows once the inputs are read.
    fn pinned_extents(&self) -> Vec<PinnedExtent<'a>> {
        let mut found = Vec::new();
        for id in &self.order.members {
            let Some(operation) = self
                .features
                .get(id)
                .and_then(|f| f.pointer("/definition/operation"))
                .filter(|operation| kind(operation) == Some("extrude"))
            else {
                continue;
            };
            for pointer in EXTRUDE_FACE_SELECTIONS {
                let Some(selection) = operation.pointer(pointer) else {
                    continue;
                };
                let (Some(after), Some(at)) =
                    (extent::pinned_after(selection), selection.get("at"))
                else {
                    continue;
                };
                let faces = selection
                    .pointer("/picks/value")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .take(10_000)
                    .filter_map(|pick| pick.pointer("/resolved/0/value").and_then(Value::as_str))
                    .collect();
                found.push(PinnedExtent {
                    feature: id.clone(),
                    after,
                    at,
                    faces,
                });
            }
        }
        found
    }

    /// Keeps the faces read for each of `extents` that is not pinned to the feature's input.
    /// Each consumer keeps one input topology; these are only its proofs.
    fn collect_pinned_faces(
        &mut self,
        extents: &[PinnedExtent<'_>],
        mut read: BTreeMap<usize, states::PinnedState>,
    ) {
        let mut found: BTreeMap<(String, String), states::PinnedState> = BTreeMap::new();
        for (at, extent) in extents.iter().enumerate() {
            if self.input_after(&extent.feature) == Some(extent.after) {
                continue;
            }
            if let Some(held) = read.remove(&at) {
                let state = found
                    .entry((extent.feature.clone(), extent.after.to_owned()))
                    .or_default();
                state.later = held.later;
                state.faces.extend(held.faces);
            }
        }
        self.pinned_faces = found;
    }

    /// Whether the feature's operation can pick faces or edges of its input state.
    fn reads_input_topology(&self, id: &str) -> bool {
        self.features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation"))
            .is_some_and(|operation| {
                matches!(
                    kind(operation),
                    Some(
                        "datum"
                            | "extrude"
                            | "sweep"
                            | "helical_sweep"
                            | "primitive"
                            | "loft"
                            | "revolve"
                            | "hole"
                            | "thread"
                            | "fillet"
                            | "chamfer"
                            | "shell"
                            | "draft"
                            | "emboss"
                            | "offset"
                            | "sheet_metal"
                            | "move_faces"
                            | "delete_faces"
                            | "replace_faces"
                            | "split"
                            | "pattern"
                            | "transform_bodies"
                            | "delete_bodies"
                            | "combine"
                            | "extract"
                    )
                )
            })
    }

    /// Skip only an unnamed Fusion placeholder with no recipe, stored result or consumer.
    fn skippable_opaque(&self, feature: &Value, operation: &Value, id: &str) -> bool {
        let own_kind = text(payload(operation), "kind");
        kind(operation) == Some("native")
            && own_kind.is_some_and(|kind| kind.starts_with("f3d:"))
            && text(feature, "name").is_none_or(str::is_empty)
            && payload(operation).as_object().is_some_and(|fields| {
                fields.keys().all(|key| {
                    matches!(key.as_str(), "kind" | "native_options" | "source_settings")
                })
            })
            && ["native_options", "source_settings"].iter().all(|key| {
                payload(operation)
                    .get(key)
                    .is_none_or(|v| v.as_object().is_some_and(serde_json::Map::is_empty))
            })
            && self.owned.get(id).is_none_or(Vec::is_empty)
            && !json::rows(self.design, "evaluations").any(|evaluation| {
                contains_reference(evaluation.get("of").unwrap_or(&Value::Null), id)
            })
            && !self.features.iter().any(|(other, feature)| {
                self.positions.get(other) > self.positions.get(id) && input_references(feature, id)
            })
    }

    /// A datum plane with no position read, which no later rebuilding can need: it owns no
    /// sketch, and nothing in the design refers to it or could.
    fn unused_unplaced_plane(&self, id: &str) -> bool {
        self.features.get(id).is_some_and(|feature| {
            datum::unplaced_plane(feature)
                // Its picks or the stored states may still place it.
                && datum::project_in(feature, self).is_err()
                && matches!(suppressed(feature), Ok(None | Some(false)))
                && unsupported_envelope(feature).is_none()
                && !self.order.refusals.contains_key(id)
                && self.owned.get(id).is_none_or(Vec::is_empty)
                && !datum::may_be_referenced(self.design, id)
        })
    }

    /// Writes the rows of one timeline feature: the sketches it owns, then itself.
    fn feature(
        &self,
        id: &str,
        sketches: &sketch::Sketches<'_>,
        binder: &parameters::Binder<'_>,
        out: &mut Rows,
        report: &mut Report,
    ) {
        let Some(feature) = self.features.get(id).copied() else {
            return;
        };
        let name = text(feature, "name").unwrap_or(id).to_owned();
        let state = suppressed(feature);
        let rolled_back = self.order.rolled_back.contains(id);
        let owner_state = state.as_ref().ok().copied().flatten().unwrap_or(false);
        for sketch in self.owned.get(id).into_iter().flatten() {
            let row_id = self
                .sketch_features
                .get(sketch)
                .cloned()
                .unwrap_or_default();
            let label = sketches.name(sketch).unwrap_or(&name).to_owned();
            report_without_geometry(sketches, sketch, &label, report);
            let plane_refusal = json::rows(self.design, "sketches")
                .find(|row| text(row, "id") == Some(sketch))
                .and_then(|row| row.get("plane"))
                .and_then(|plane| unresolved_body_free_reference(plane, &self.features));
            let built = plane_refusal.map_or_else(
                || {
                    sketches.build(sketch).map(|(row, entities, unstated)| {
                        (sketch_operation(sketch), row, entities, unstated)
                    })
                },
                Err,
            );
            out.sketch_feature(
                Header {
                    id: row_id,
                    name: label,
                    suppressed: Some(!self.borrowed.contains(sketch) && owner_state),
                    rolled_back: !self.borrowed.contains(sketch) && rolled_back,
                    native_ref: None,
                    bound: Vec::new(),
                    owner: json::rows(self.design, "sketches")
                        .filter(|_| self.borrowed.contains(sketch))
                        .find(|row| text(row, "id") == Some(sketch))
                        .and_then(|row| {
                            text(row, "component").map(str::to_owned).or_else(|| {
                                text(row, "owner").and_then(|owner| {
                                    self.owners.get(owner).cloned().flatten().or_else(|| {
                                        self.features
                                            .get(owner)
                                            .and_then(|feature| text(feature, "component"))
                                            .map(str::to_owned)
                                    })
                                })
                            })
                        })
                        .or_else(|| self.owners.get(id).cloned().flatten()),
                },
                built,
                report,
            );
        }
        let operation = feature
            .pointer("/definition/operation")
            .unwrap_or(&Value::Null);
        let (suppressed, refusal) = match (&state, unsupported_envelope(feature)) {
            (Err(reason), _) => (None, Some(reason.clone())),
            (Ok(state), refusal) => (*state, self.order.refusals.get(id).cloned().or(refusal)),
        };
        let refusal = refusal.or_else(|| {
            let unresolved = |value: &Value| unresolved_body_free_reference(value, &self.features);
            unresolved(operation).or_else(|| {
                let sketch = sketch_of(feature)?;
                let plane = json::rows(self.design, "sketches")
                    .find(|row| text(row, "id") == Some(sketch))?
                    .get("plane")?;
                unresolved(plane)
            })
        });
        let mut header = Header {
            id: id.to_owned(),
            name,
            suppressed,
            rolled_back,
            native_ref: text(feature, "native_ref").map(str::to_owned),
            bound: Vec::new(),
            owner: self.owners.get(id).cloned().flatten(),
        };
        if self.constructions.contains(id) {
            let mut row = out.row(&header);
            if let Some(properties) = row
                .get_mut("source_properties")
                .and_then(Value::as_object_mut)
            {
                properties.insert("construction_only".into(), json!("true"));
            }
            if let Some(surface) = self.offset_bodies.get(id) {
                set_operation(
                    &mut row,
                    json!({"kind": "surface_offset", "value": surface}),
                );
            } else {
                set_operation(&mut row, native_operation("construction geometry"));
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    CODE_CONSTRUCTION_STEP,
                    "the step was left out because it makes construction geometry only and changes no solid; the rebuilt part must match the original",
                );
            }
            out.features.push(row);
            return;
        }
        // Assembly features do not change the part's body state. Their outcomes come
        // from the assembly mapper, including refusals, rather than stopping this history.
        // So is a joint the reader typed but could not decode. Its row is marked, so that the
        // history mapper reports it as left out.
        let unread_joint = kind(operation) == Some("unresolved")
            && matches!(
                text(payload(operation), "family"),
                Some("joint" | "rigid_group")
            );
        if unread_joint || matches!(kind(operation), Some("joint" | "rigid_group")) {
            let mut row = out.row(&header);
            if unread_joint {
                if let Some(properties) = row
                    .get_mut("source_properties")
                    .and_then(Value::as_object_mut)
                {
                    properties.insert("unread_joint".into(), json!("true"));
                }
                // A suppressed or rolled back step holds nothing, so nothing is missing.
                if header.suppressed != Some(true) && !header.rolled_back {
                    report.push_coded(
                        Severity::Degraded,
                        &header.name,
                        "design-history/joint-not-read",
                        format!("left out: {UNREAD_JOINT}"),
                    );
                }
            }
            set_operation(
                &mut row,
                json!({"kind": "assembly_joint", "value": {"joint": id}}),
            );
            out.features.push(row);
            return;
        }
        // Fusion's component marker owns no body geometry. Keep the same assembly
        // row as the legacy Fusion history so SolidCraft reports it as NotNeeded.
        // Position is only a captured snapshot; final poses live in the assembly arena.
        if kind(operation) == Some("native") {
            match text(payload(operation), "kind") {
                Some("f3d:NewComponent") => {
                    let mut row = out.row(&header);
                    set_operation(&mut row, json!({"kind": "insert_component", "value": {}}));
                    out.features.push(row);
                    return;
                }
                Some("f3d:Position") => return,
                // A grounding, a moved occurrence and the like build nothing: the row stays,
                // under its own kind, without a reason to stop the history at it.
                Some(item)
                    if crate::is_native_occurrence_item(item)
                        && ops::body_free_marker(operation).is_none() =>
                {
                    let mut row = out.row(&header);
                    set_operation(&mut row, native_operation(item));
                    out.features.push(row);
                    return;
                }
                _ => {}
            }
        }
        if refusal.is_none() && self.skippable_opaque(feature, operation, id) {
            let mut row = out.row(&header);
            if let Some(properties) = row
                .get_mut("source_properties")
                .and_then(Value::as_object_mut)
            {
                properties.insert("skipped_opaque_fusion".into(), json!("true"));
            }
            set_operation(&mut row, native_operation("unidentified Fusion operation"));
            out.features.push(row);
            return;
        }
        if kind(operation) == Some("spatial_sketch") {
            let built = refusal.map_or_else(
                || {
                    payload(operation)
                        .as_str()
                        .ok_or_else(|| "the 3D sketch it binds is not resolved".to_owned())
                        .and_then(|id| spatial::project(self.design, id))
                },
                Err,
            );
            match built {
                Ok((mut sketch, entities, constraints)) => {
                    if let Some(notes) = sketch
                        .as_object_mut()
                        .and_then(|s| s.remove("construction_notes"))
                        .and_then(|v| v.as_array().cloned())
                    {
                        for note in notes.iter().filter_map(Value::as_str) {
                            report.push(Severity::Info, &header.name, note);
                        }
                    }
                    if let Some(profiles) = payload(operation)
                        .as_str()
                        .and_then(|id| self.spatial_profiles.sketches.get(id))
                    {
                        if let Some(fields) = sketch.as_object_mut() {
                            fields.insert("profiles".into(), json!(profiles));
                        }
                    }
                    let mut row = out.row(&header);
                    if sketch.get("construction_stated").and_then(Value::as_bool) == Some(false) {
                        if let Some(properties) = row
                            .get_mut("source_properties")
                            .and_then(Value::as_object_mut)
                        {
                            properties.insert("construction_stated".into(), json!("false"));
                        }
                        report.push_coded(
                            Severity::Info,
                            text(&sketch, "name").or_else(|| text(&sketch, "id")).unwrap_or(&header.name),
                            CODE_CONSTRUCTION,
                            "the source did not state which sketch entities are construction geometry; they were read as profile geometry",
                        );
                    }
                    set_operation(
                        &mut row,
                        json!({"kind":"spatial_sketch","value":{"sketch":payload(operation)}}),
                    );
                    out.features.push(row);
                    out.spatial_sketches.push(sketch);
                    out.spatial_entities.extend(entities);
                    out.spatial_constraints.extend(constraints);
                }
                Err(reason) => {
                    out.operation_feature(header, feature, operation, Err(reason), report);
                    out.keep_stated(id, operation, binder);
                }
            }
            return;
        }
        // A Fusion Sketch item that places no sketch has no plane or curves to read. It
        // stays a sketch row, so it does not stop the history.
        if refusal.is_none()
            && id.starts_with("f3d:")
            && kind(operation) == Some("unresolved")
            && payload(operation).get("family").and_then(Value::as_str) == Some("sketch")
        {
            let mut row = out.row(&header);
            set_operation(
                &mut row,
                json!({"kind":"sketch","value":{"sketch":{"kind":"unresolved"}}}),
            );
            out.rolled_back += usize::from(header.rolled_back);
            out.features.push(row);
            return;
        }
        // A block definition has no place of its own: only its placements draw anything.
        if refusal.is_none()
            && sketch_of(feature).is_some_and(|sketch| {
                json::rows(self.design, "sketches")
                    .find(|row| text(row, "id") == Some(sketch))
                    .and_then(|row| row.get("plane"))
                    .and_then(kind)
                    == Some("block")
            })
        {
            let mut row = out.row(&header);
            set_operation(
                &mut row,
                json!({"kind": "sketch_block_definition", "value": {"sketch": null}}),
            );
            out.rolled_back += usize::from(header.rolled_back);
            out.features.push(row);
            return;
        }
        if let Some(sketch) = sketch_of(feature).map(|s| sketches.resolve(s).unwrap_or(s)) {
            let built = match refusal {
                Some(reason) => Err(reason),
                None => {
                    report_without_geometry(sketches, sketch, &header.name, report);
                    sketches.build(sketch).map(|(row, entities, unstated)| {
                        (sketch_operation(sketch), row, entities, unstated)
                    })
                }
            };
            out.sketch_feature(header, built, report);
            // The solved frame does not replace its construction provenance:
            // binders picked by the sketch are still used helpers.
            if let Some(plane) = json::rows(self.design, "sketches")
                .find(|row| text(row, "id") == Some(sketch))
                .and_then(|row| row.get("plane"))
            {
                let mut references = Vec::new();
                crate::assembly::strings(plane, &mut references);
                let dependencies: Vec<String> = references
                    .into_iter()
                    .filter(|reference| *reference != id && self.features.contains_key(*reference))
                    .map(str::to_owned)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                if let Some(row) = out.features.last_mut() {
                    set_dependencies(row, &dependencies);
                }
            }
            return;
        }
        // Keep construction dependencies even when a datum cannot be projected:
        // a refused consumer must not make its picked helpers look unused.
        let datum_dependencies: Vec<String> = if kind(operation) == Some("datum") {
            let mut references = Vec::new();
            crate::assembly::strings(operation, &mut references);
            references
                .into_iter()
                .filter(|reference| *reference != id && self.features.contains_key(*reference))
                .map(str::to_owned)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };
        let (normalized, ignored) = ops::without_no_effect_options(operation);
        // A piece of a sphere or torus is a revolve, so its section is a sketch of its own.
        let piece = if refusal.is_none() && kind(operation) == Some("primitive") {
            let label = format!("{} profile", header.name);
            primitive::piece(
                payload(&normalized),
                id,
                self,
                &format!("{id}/profile"),
                &label,
                binder,
            )
            .map(|piece| piece.map(|piece| (label, piece)))
        } else {
            Ok(None)
        };
        let built = match (refusal, piece) {
            (Some(reason), _) | (None, Err(reason)) => Err(reason),
            (None, Ok(Some((label, piece)))) => {
                let mut dependencies = vec![synthetic(id, "profile")];
                if let Some(placement) = payload(operation).get("placement") {
                    dependencies.extend(ops::datum_references(placement, &self.features));
                }
                out.sketch_feature(
                    Header {
                        id: synthetic(id, "profile"),
                        name: label,
                        suppressed: header.suppressed,
                        rolled_back,
                        native_ref: None,
                        bound: piece.bound,
                        owner: header.owner.clone(),
                    },
                    Ok((
                        sketch_operation(&format!("{id}/profile")),
                        piece.sketch,
                        piece.entities,
                        false,
                    )),
                    report,
                );
                Ok((piece.revolve, dependencies))
            }
            (None, Ok(None)) if kind(operation) == Some("datum") => {
                datum::project_in(feature, self)
                    .map(|projected| (projected, datum_dependencies.clone()))
            }
            (None, Ok(None)) if self.references.contains_key(id) => self
                .references
                .get(id)
                .ok_or_else(|| "the linked design is missing".to_owned())
                .and_then(|value| {
                    value
                        .as_ref()
                        .map(|_| (json!({"kind":"stored_geometry","value":{}}), Vec::new()))
                        .map_err(Clone::clone)
                }),
            (None, Ok(None)) => match self.base_copies.get(id) {
                Some(copy) => copy
                    .as_ref()
                    .map(|(row, _)| (row.clone(), Vec::new()))
                    .map_err(Clone::clone),
                None => ops::project(&normalized, id, self, sketches, binder),
            },
        };
        let built = built
            .and_then(|(definition, mut dependencies)| {
                let mut picks = Vec::new();
                native_pick_producers(&normalized, &mut picks);
                for producer in picks {
                    if self.order.refusals.contains_key(producer)
                        || self
                            .features
                            .get(producer)
                            .and_then(|row| unsupported_envelope(row))
                            .is_some()
                    {
                        return Err(
                            "its native pick producer is ambiguous or not supported yet".into()
                        );
                    }
                    if !self
                        .positions
                        .get(producer)
                        .zip(self.positions.get(id))
                        .is_some_and(|(before, current)| before < current)
                    {
                        return Err(
                            "its native pick producer is not an earlier resolved feature".into(),
                        );
                    }
                    if !dependencies.iter().any(|dependency| dependency == producer) {
                        dependencies.push(producer.to_owned());
                    }
                }
                Ok((definition, dependencies))
            })
            .map_err(|reason| self.with_left_out(feature, sketches, reason));
        let built = self
            .body_targets
            .restrict(id, built, &self.result_topologies);
        // The parameters a projected row's dimensions bound are named on it, so the source's
        // names survive beside the resolved values.
        let evaluated = binder.evaluated();
        let bound = binder.take();
        if built.as_ref().is_ok_and(|(row, _)| {
            row.pointer("/value/removed_faces/kind")
                .and_then(Value::as_str)
                == Some("produced")
        }) {
            report.push_coded(
                Severity::Info,
                &header.name,
                CODE_PRODUCED_FACE,
                "the file stores no model before this step; Dutchman finds its removed face on the earlier extrude by the surface the file states for it",
            );
        }
        if built.is_ok() {
            if normalized
                .pointer("/value/helix/shape/value/taper/value/kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| matches!(kind, "parameter" | "negated"))
            {
                report.push_coded(
                    Severity::Degraded,
                    &header.name,
                    "design-history/helix-taper-resolved",
                    "the zero helix taper is kept as its resolved angle; later changes to its parameter do not carry over",
                );
            }
            if kind(&normalized) == Some("sweep")
                && normalized.pointer("/value/helix").is_none()
                && !bound.is_empty()
            {
                report.push_coded(
                    Severity::Degraded,
                    &header.name,
                    "design-history/sweep-values-resolved",
                    "the sweep holds the values its parameters have; later changes to them do not carry over",
                );
            }
            header.bound = bound;
            if let Some(Ok((_, note))) = self.base_copies.get(id) {
                report.push(Severity::Info, &header.name, note.clone());
            }
            if self.stored_regions.get(id).is_some_and(Result::is_ok) {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    CODE_STORED_REGION,
                    "the file doesn't say which part of the sketch it uses; Dutchman found the one choice that matches the body stored right after this step",
                );
            }
            if kind(operation) == Some("datum") && datum::fixes_a_constructed_plane(operation) {
                report.push_coded(Severity::Info, &header.name, "design-history/option-ignored",
                    "the plane keeps its stored position; the link to what the plane was made from isn't kept");
            }
            if kind(operation) == Some("extrude")
                && operation
                    .pointer("/value/span")
                    .is_some_and(extent::fixes_a_constructed_plane)
            {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    CODE_PLANE_LIMIT_FIXED,
                    "the plane it ends at keeps its stored position; the link to what the plane was made from isn't kept",
                );
            }
            if kind(operation) == Some("extrude")
                && operation
                    .pointer("/value/origin")
                    .is_some_and(extent::starts_at_a_constructed_plane)
            {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    CODE_PLANE_LIMIT_FIXED,
                    "the plane it starts at keeps its stored position; the link to what the plane was made from isn't kept",
                );
            }
            for name in evaluated {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    "design-history/expression-evaluated",
                    format!("the parameter {name} was worked out from its neutral expression"),
                );
            }
            let inferred_target = match kind(operation) {
                Some("hole") => hole::settled_target(operation, id, self),
                Some("extrude" | "revolve" | "sweep" | "loft") => operation
                    .pointer("/value/output")
                    .is_some_and(|output| ops::takes_sole_body(output, id, self))
                    .then_some("its target body is not stated in the file; Dutchman used the only body that exists at this point in the history"),
                _ => None,
            };
            if let Some(note) = inferred_target {
                report.push_coded(Severity::Info, &header.name, CODE_INFERRED_TARGET, note);
            }
            if self.body_targets.counts_copies(id) {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    CODE_TARGET_COPIES,
                    "the design names its target only by the step that made the body; the copies that a pattern or mirror made of that body are taken as part of it",
                );
            }
            for option in ignored {
                report.push_coded(
                    Severity::Info,
                    &header.name,
                    "design-history/option-ignored",
                    format!("ignored {option}: it has no effect on geometry"),
                );
            }
        }
        let only_body = (built.is_ok() && matches!(kind(operation), Some("extrude" | "revolve")))
            .then(|| ops::only_body(operation.pointer("/value/output")?, id, self))
            .flatten();
        if let Some(only) = only_body {
            let what = match only {
                ops::OnlyBody::Target => "the file doesn't settle which body it changes; Dutchman takes the only body there is at this point, and keeps the step only if the finished shape matches the original",
                ops::OnlyBody::First => "it doesn't state which body it joins; Dutchman starts a new body with it, and keeps the step only if the finished shape matches the original",
            };
            report.push_coded(Severity::Info, &header.name, CODE_ONLY_BODY, what);
        }
        let counts_on_one_body = built.is_ok() && ops::counts_on_one_body(operation, id, self);
        report_sheet_cut_options(operation, &header.name, report);
        let linked = built
            .is_ok()
            .then(|| self.references.get(id))
            .flatten()
            .and_then(|value| value.as_ref().ok());
        out.operation_feature(header, feature, operation, built, report);
        out.keep_stated(id, operation, binder);
        if let (Some(only), Some(properties)) = (
            only_body,
            out.features
                .last_mut()
                .and_then(|row| row.get_mut("source_properties"))
                .and_then(Value::as_object_mut),
        ) {
            properties.insert("only_body".into(), json!(only.property()));
        }
        if counts_on_one_body {
            if let Some(properties) = out
                .features
                .last_mut()
                .and_then(|row| row.get_mut("source_properties"))
                .and_then(Value::as_object_mut)
            {
                properties.insert("one_body".into(), json!("unread"));
            }
        }
        if let (Some(reference), Some(properties)) = (
            linked,
            out.features
                .last_mut()
                .and_then(|row| row.get_mut("source_properties"))
                .and_then(Value::as_object_mut),
        ) {
            properties.insert("design_reference".into(), json!(reference));
        }
        if kind(operation) == Some("datum") {
            if let Some(row) = out.features.last_mut() {
                set_dependencies(row, &datum_dependencies);
            }
        }
        if let Some(properties) = out
            .features
            .last_mut()
            .and_then(|row| row.get_mut("source_properties"))
            .and_then(Value::as_object_mut)
        {
            for key in [
                "historical_face_sketch",
                "historical_face_profiles",
                "affected_bodies",
                "tangent_propagation",
            ] {
                if let Some(text) = operation
                    .pointer(&format!(
                        "/value/source_settings/dutchman:{key}/value/value"
                    ))
                    .and_then(Value::as_str)
                {
                    properties.insert(key.to_owned(), json!(text));
                }
            }
        }
    }
}

/// Orders the scopes so that a scope comes after every scope that builds a sketch one of its
/// features uses (designing in the context of an assembly), keeping the design's own order
/// otherwise, and rewrites the flat order to match. Scopes that use each other's sketches have
/// no order, and the history is declined.
fn sort_scopes(
    design: &Value,
    features: &BTreeMap<String, &Value>,
    order: &mut timeline::Order,
) -> Result<(), String> {
    if order.scopes.len() < 2 {
        return Ok(());
    }
    // The scope that builds each sketch: the one whose timeline holds the sketch's feature, or
    // its owner.
    let sketches = sketch::Sketches::new(design);
    let mut builder: BTreeMap<&str, usize> = BTreeMap::new();
    let mut scope_of: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, scope) in order.scopes.iter().enumerate() {
        for id in &scope.members {
            scope_of.insert(id, index);
            if let Some(sketch) = features
                .get(id)
                .copied()
                .and_then(sketch_of)
                .and_then(|id| sketches.resolve(id))
            {
                builder.insert(sketch, index);
            }
        }
    }
    for sketch in json::rows(design, "sketches") {
        if let (Some(id), Some(owner)) = (text(sketch, "id"), text(sketch, "owner")) {
            if let Some(index) = scope_of.get(owner) {
                builder.entry(id).or_insert(*index);
            }
        }
    }
    // `named` holds the needs that a sketch id states as written, `needs` also those found
    // through another spelling or a sketch entity.
    let mut named: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); order.scopes.len()];
    let mut needs = named.clone();
    for (index, scope) in order.scopes.iter().enumerate() {
        for id in &scope.members {
            let Some(feature) = features.get(id) else {
                continue;
            };
            let mut refs = Vec::new();
            crate::assembly::strings(feature.get("definition").unwrap_or(&Value::Null), &mut refs);
            if let Some(need) = named.get_mut(index) {
                need.extend(
                    refs.iter()
                        .filter_map(|id| builder.get(*id).copied())
                        .filter(|there| *there != index),
                );
            }
            if let Some(need) = needs.get_mut(index) {
                need.extend(
                    refs.into_iter()
                        .filter_map(|id| sketches.resolve(id).or_else(|| sketches.sketch_of(id)))
                        .filter_map(|id| builder.get(id).copied())
                        .filter(|there| *there != index),
                );
            }
        }
    }
    // A wider reading must not decline a history that the stated sketch ids can order.
    let sorted = dependency_order(&needs)
        .or_else(|| dependency_order(&named))
        .ok_or("the components' histories use each other's sketches, so they have no order")?;
    let mut scopes: Vec<Option<timeline::ScopeOrder>> = std::mem::take(&mut order.scopes)
        .into_iter()
        .map(Some)
        .collect();
    order.scopes = sorted
        .into_iter()
        .filter_map(|index| scopes.get_mut(index).and_then(Option::take))
        .collect();
    order.members = order
        .scopes
        .iter()
        .flat_map(|scope| scope.members.iter().cloned())
        .collect();
    Ok(())
}

/// The scopes in an order where each follows the ones it needs, else as given. `None` when
/// they need each other.
fn dependency_order(needs: &[BTreeSet<usize>]) -> Option<Vec<usize>> {
    let mut done: BTreeSet<usize> = BTreeSet::new();
    let mut sorted = Vec::new();
    while sorted.len() < needs.len() {
        let next = (0..needs.len()).find(|index| {
            !done.contains(index) && needs.get(*index).is_some_and(|need| need.is_subset(&done))
        })?;
        done.insert(next);
        sorted.push(next);
    }
    Some(sorted)
}

/// Names each option of an Inventor sheet-metal Cut that is on, also when the Cut itself is
/// refused. cadmpeg states a Cut as an extrusion with both options as literal native options,
/// and leaves one out when it could not read it. Whether the cut touches a bend is not known
/// here, so an option that is on is always named.
fn report_sheet_cut_options(operation: &Value, name: &str, report: &mut Report) {
    for (key, code, detail) in [
        (
            "inventor:cut_across_bends",
            CODE_CUT_ACROSS_BEND,
            "the sheet-metal cut option \"Cut Across Bend\" is not supported yet: it cuts the unfolded sheet, and a SolidCraft cut goes straight through the folded part; check this cut where it meets a bend",
        ),
        (
            "inventor:cut_normal_to_flat",
            CODE_CUT_NORMAL,
            "the sheet-metal cut option \"Cut Normal\" is not supported yet: it makes the cut's walls square to the flat faces, and a SolidCraft cut keeps them along the cut direction; check this cut where it meets a slanted wall",
        ),
    ] {
        let on = payload(operation)
            .get("native_options")
            .and_then(|options| options.get(key))
            .filter(|option| kind(option) == Some("bool"))
            .and_then(|option| literal_bool(payload(option)));
        if on == Some(true) {
            report.push_coded(Severity::Degraded, name, code, detail);
        }
    }
}

/// Says which texts of a sketch are left out, and what the others lose.
fn report_texts(sketches: &sketch::Sketches<'_>, sketch: &str, subject: &str, report: &mut Report) {
    let outlines = sketches.texts_kept_as_outlines(sketch);
    if !outlines.is_empty() {
        report.push_coded(
            Severity::Degraded,
            subject.to_owned(),
            CODE_TEXT_OUTLINE,
            format!(
                "kept as the lines and splines of the letters, so the words and the font are not editable yet: {}",
                outlines.join(", ")
            ),
        );
    }
    for (id, fate) in sketches.texts(sketch) {
        match fate {
            sketch::Fate::Set { notes, .. } => {
                for note in notes {
                    report.push(
                        Severity::Degraded,
                        subject.to_owned(),
                        format!("sketch text {id}: {note}"),
                    );
                }
            }
            // Stored outlines are reported above.
            sketch::Fate::Drawn if !outlines.is_empty() => {}
            sketch::Fate::Drawn => report.push(
                Severity::Info,
                subject.to_owned(),
                format!(
                    "the letters of the sketch text {id} are written as the curves the source draws, not as editable text"
                ),
            ),
            sketch::Fate::LeftOut(reason) => report.push_coded(
                Severity::Degraded,
                subject.to_owned(),
                CODE_TEXT_LEFT_OUT,
                format!(
                    "the sketch text {id} {reason}, so its letters are left out; the sketch's \
                     other curves are kept"
                ),
            ),
        }
    }
}

/// Says which entities of a sketch the design defines without a curve: they carry no
/// geometry, so the sketch has no row for them (not needed, rather than lost).
fn report_without_geometry(
    sketches: &sketch::Sketches<'_>,
    sketch: &str,
    subject: &str,
    report: &mut Report,
) {
    report_texts(sketches, sketch, subject, report);
    let unsolved = sketch::unsolved_entities(sketches, sketch);
    if unsolved.is_empty() {
        return;
    }
    report.push_coded(
        Severity::Info,
        subject.to_owned(),
        CODE_NO_GEOMETRY,
        format!(
            "the sketch entities {} are defined by a form that states no curve, so they carry no geometry and have no row",
            unsolved.join(", ")
        ),
    );
}

fn sketch_operation(sketch: &str) -> Value {
    json!({"kind": "sketch", "value": {"sketch": {"kind": "planar", "sketch": sketch}}})
}

/// Each body that exactly one product definition holds, with that definition.
fn body_holders(ir: &CadIr) -> BTreeMap<&str, &str> {
    let mut holders = BTreeMap::new();
    for definition in &ir.model.product_definitions {
        for body in &definition.bodies {
            holders
                .entry(body.as_str())
                .and_modify(|held| *held = None)
                .or_insert_with(|| Some(definition.id.as_str()));
        }
    }
    holders
        .into_iter()
        .filter_map(|(body, held)| Some((body, held?)))
        .collect()
}

/// The one definition that holds every body a stored feature names. A base feature states its
/// bodies, so it belongs with them when it states no component of its own, whichever
/// component's timeline lists it.
fn holder_of_bodies<'a>(feature: &Value, holders: &BTreeMap<&str, &'a str>) -> Option<&'a str> {
    let operation = feature.pointer("/definition/operation")?;
    if kind(operation) != Some("stored") {
        return None;
    }
    let mut bodies = payload(operation).get("bodies")?.as_array()?.iter();
    let holder = |body: &Value| holders.get(body.as_str()?).copied();
    let first = holder(bodies.next()?)?;
    bodies
        .all(|body| holder(body) == Some(first))
        .then_some(first)
}

/// The features with an earlier step of their component that can have made a body.
fn after_possible_body(
    members: &[String],
    owners: &BTreeMap<String, Option<String>>,
    features: &BTreeMap<String, &Value>,
    constructions: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut after = BTreeSet::new();
    let mut producing = BTreeSet::new();
    for id in members {
        let owner = owners.get(id).cloned();
        if producing.contains(&owner) {
            after.insert(id.clone());
        }
        let operation = features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation"));
        if !constructions.contains(id)
            && !matches!(operation.and_then(kind), Some("sketch" | "datum"))
        {
            producing.insert(owner);
        }
    }
    after
}

/// The sketch a feature of the `sketch` operation names.
pub(crate) fn sketch_of(feature: &Value) -> Option<&str> {
    let operation = feature.pointer("/definition/operation")?;
    (kind(operation) == Some("sketch")).then(|| payload(operation).as_str())?
}

/// The id of the feature row that carries a sketch no timeline feature carries: its owner's id
/// and the sketch's key, so the same document gives the same ids on every decode.
pub(crate) fn synthetic(owner: &str, sketch: &str) -> String {
    let key = sketch.split_once('#').map_or(sketch, |(_, key)| key);
    format!("{owner}/sketch/{key}")
}

/// The suppression the design states. The inner `None` is a state the source does not state.
fn suppressed(feature: &Value) -> Result<Option<bool>, String> {
    let Some(state) = feature.get("suppressed") else {
        return Ok(None);
    };
    match json::literal(state) {
        Some(Value::Bool(state)) => Ok(Some(*state)),
        _ => Err("its suppression is bound to a parameter, which is not projected yet".to_owned()),
    }
}

/// A refusal for what a feature states outside its operation that changes its result.
fn unsupported_envelope(feature: &Value) -> Option<String> {
    if let Some(reason) = feature
        .pointer(
            "/definition/operation/value/source_settings/dutchman:projection_refusal/value/value",
        )
        .and_then(Value::as_str)
    {
        return Some(reason.to_owned());
    }

    if text(feature, "id").is_some_and(|id| id.starts_with("onshape:"))
        && feature.get("unstated").is_some()
        && feature
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
            == Some("hole")
    {
        if let Some(reason) = hole_controls::refusal(feature) {
            return Some(reason);
        }
    }

    // Picks by surface carry no count of their own: a face the reader left out would stay shut.
    if feature.get("unstated").is_some()
        && feature
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
            == Some("shell")
        && feature
            .pointer("/definition/operation/value/removed/picks/value/0/target/kind")
            .and_then(Value::as_str)
            == Some("native")
    {
        return Some("not all of its shell's open faces are read".into());
    }

    // Datums validate provenance and apply their own fully resolved placement.
    if feature
        .pointer("/definition/operation/kind")
        .and_then(Value::as_str)
        == Some("datum")
    {
        return None;
    }

    if feature.get("unstated").is_some()
        && feature
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
            == Some("stored")
        && feature
            .pointer("/definition/operation/value/tessellations")
            .and_then(Value::as_array)
            .is_some_and(|ids| !ids.is_empty())
    {
        return Some("a mesh is not stated by the reader; replay of an incomplete mesh import is not supported yet".into());
    }

    for (key, what) in [
        ("placement", "a placement of its result"),
        ("driven_by", "a driving feature"),
    ] {
        if feature.get(key).is_some() {
            return Some(format!("it states {what}, which is not projected yet"));
        }
    }
    None
}

/// The rows written so far.
#[derive(Default)]
struct Rows {
    features: Vec<Value>,
    spatial_sketches: Vec<Value>,
    spatial_entities: Vec<Value>,
    spatial_constraints: Vec<Value>,
    sketches: Vec<Value>,
    entities: Vec<Value>,
    unprojected: usize,
    rolled_back: usize,
    stated: BTreeMap<String, StatedFeature>,
}

/// What every feature row states about the feature itself.
struct Header {
    id: String,
    name: String,
    suppressed: Option<bool>,
    rolled_back: bool,
    native_ref: Option<String>,
    /// The names of the parameters the feature's dimensions are bound to.
    bound: Vec<String>,
    /// The product definition that owns the feature.
    owner: Option<String>,
}

type BuiltSketch = Result<(Value, Value, Vec<Value>, bool), String>;
type BuiltOperation = Result<(Value, Vec<String>), String>;

impl Rows {
    fn row(&self, header: &Header) -> Value {
        let mut properties = serde_json::Map::new();
        properties.insert("projected_from".to_owned(), json!("design"));
        if header.rolled_back {
            properties.insert("rolled_back".to_owned(), json!("true"));
        }
        if !header.bound.is_empty() {
            properties.insert("bound_parameter".to_owned(), json!(header.bound.join(", ")));
        }
        let mut row = json!({
            "id": header.id,
            "ordinal": self.features.len(),
            "name": header.name,
            "dependencies": [],
            "source_properties": properties,
            "source_content": [],
            "outputs": [],
        });
        if let Some(object) = row.as_object_mut() {
            if let Some(state) = header.suppressed {
                object.insert("suppressed".to_owned(), json!(state));
            }
            if let Some(native_ref) = &header.native_ref {
                object.insert("native_ref".to_owned(), json!(native_ref));
            }
            if let Some(owner) = &header.owner {
                object.insert("product_definition".to_owned(), json!(owner));
            }
        }
        row
    }

    fn sketch_feature(&mut self, header: Header, built: BuiltSketch, report: &mut Report) {
        let mut row = self.row(&header);
        let reason = match built {
            Ok((operation, sketch, entities, unstated)) => {
                set_operation(&mut row, operation);
                if let Some(note) = sketch.get("block_expansion_note") {
                    if let Some(properties) = row
                        .get_mut("source_properties")
                        .and_then(Value::as_object_mut)
                    {
                        properties.insert("block_expansion_note".into(), note.clone());
                    }
                }
                if unstated {
                    if let Some(properties) = row
                        .get_mut("source_properties")
                        .and_then(Value::as_object_mut)
                    {
                        properties.insert("construction_stated".to_owned(), json!("false"));
                    }
                }
                if admits_sketch(&row, &sketch, &entities) {
                    if unstated {
                        let subject = sketch
                            .get("name")
                            .and_then(Value::as_str)
                            .or_else(|| sketch.get("id").and_then(Value::as_str))
                            .unwrap_or(&header.name)
                            .to_owned();
                        report.push_coded(
                            Severity::Info,
                            subject,
                            CODE_CONSTRUCTION,
                            "the source did not state which sketch entities are construction geometry; they were read as profile geometry",
                        );
                    }
                    self.rolled_back += usize::from(header.rolled_back);
                    self.features.push(row);
                    self.sketches.push(sketch);
                    self.entities.extend(entities);
                    return;
                }
                "its rows are not accepted".to_owned()
            }
            Err(reason) => reason,
        };
        self.native(
            &header,
            "sketch",
            &native_operation("sketch"),
            &reason,
            report,
        );
        // A sketch's values are its curves, which the refusal leaves unread.
        if let Some(stated) = StatedFeature::of(&json!({"kind": "sketch"}), Some(&reason)) {
            self.stated.insert(header.id, stated);
        }
    }

    /// Keeps the kind and values `operation` states when the row just written for feature `id`
    /// lacks an operand: the feature was refused, or its row leaves a pick unresolved.
    fn keep_stated(&mut self, id: &str, operation: &Value, binder: &parameters::Binder<'_>) {
        let reason = self
            .features
            .last()
            .and_then(|row| row.pointer("/definition/value/value/projection_reason"))
            .and_then(Value::as_str);
        if reason.is_none() && !stated::leaves_unread(payload(operation)) {
            return;
        }
        if let Some(mut stated) = StatedFeature::of(operation, reason) {
            stated.read(operation, binder);
            // The names of these parameters belong to no row.
            binder.take();
            self.stated.insert(id.to_owned(), stated);
        }
    }

    fn operation_feature(
        &mut self,
        header: Header,
        feature: &Value,
        operation: &Value,
        built: BuiltOperation,
        report: &mut Report,
    ) {
        // These SolidWorks rows describe folders or display-only beads, never body state.
        // Keep their stated kind so the mapper can distinguish them from solid operations.
        if kind(operation) == Some("native")
            && matches!(
                text(payload(operation), "kind"),
                Some(
                    "sldprt:Weld Folder"
                        | "sldprt:Weld Sub Folder"
                        | "sldprt:Detail Folder"
                        | "sldprt:Weld Bead"
                )
            )
        {
            let mut row = self.row(&header);
            set_operation(
                &mut row,
                native_operation(text(payload(operation), "kind").unwrap_or("native")),
            );
            if admits(&row) {
                self.rolled_back += usize::from(header.rolled_back);
                self.features.push(row);
                return;
            }
        }
        if built.is_ok() && ops::body_free_marker(operation).is_some() {
            report.push_coded(
                Severity::Info,
                &header.name,
                "design-history/body-free-item-omitted",
                "left out: this reference item is not needed for the body",
            );
        }
        let label = kind(operation).unwrap_or("unknown");
        let reason = match built {
            Ok((mut definition, dependencies)) => {
                let helix_sweep = definition
                    .pointer_mut("/value/construction")
                    .and_then(Value::as_object_mut)
                    .and_then(|fields| fields.remove("require_axis_plane"));
                // What the row cannot say itself, told once the row is accepted.
                let notes = definition
                    .get_mut("value")
                    .and_then(Value::as_object_mut)
                    .and_then(|value| value.remove("construction_notes"));
                let mut row = self.row(&header);
                set_dependencies(&mut row, &dependencies);
                if kind(operation) == Some("datum") && payload(operation).get("link").is_some() {
                    if let Some(properties) = row
                        .get_mut("source_properties")
                        .and_then(Value::as_object_mut)
                    {
                        properties.insert("linked_plane".into(), json!("true"));
                    }
                }
                if kind(operation) == Some("native") {
                    if let Some(tag @ ("As-built" | "As-built Joint")) = operation
                        .pointer("/value/kind")
                        .and_then(Value::as_str)
                        .and_then(|kind| kind.rsplit(':').next())
                    {
                        if let Some(fields) = row.as_object_mut() {
                            fields.insert("source_tag".into(), json!(tag));
                        }
                    }
                }
                if definition
                    .pointer("/value/source_vertex_limit")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    let offset_start =
                        operation.pointer("/value/origin").and_then(kind) == Some("offset");
                    report.push_coded(
                        Severity::Degraded,
                        &header.name,
                        "history/point-end-fixed",
                        if offset_start {
                            "The source extrusion ended at a vertex; it is now a fixed length measured from its offset start."
                        } else {
                            "The source extrusion ended at a vertex; it is now a fixed length measured from the profile plane."
                        },
                    );
                }
                // A plane made from other geometry has its own note already.
                if definition.pointer("/value/source_plane_limit") == Some(&json!(true))
                    && !operation
                        .pointer("/value/span")
                        .is_some_and(extent::fixes_a_constructed_plane)
                {
                    report.push_coded(
                        Severity::Info,
                        &header.name,
                        CODE_PLANE_LIMIT_FIXED,
                        "the plane it ends at keeps its stored position; the extrusion no longer follows the plane",
                    );
                }
                if let Some(fields) = definition.get_mut("value").and_then(Value::as_object_mut) {
                    fields.remove("source_vertex_limit");
                    fields.remove("source_plane_limit");
                }
                let unread_sheet_options = definition
                    .pointer("/value/unread_sheet_options")
                    .and_then(Value::as_bool)
                    == Some(true);
                let unread_source_settings_count = definition
                    .pointer("/value/unread_source_settings_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if label == "curve"
                    && operation
                        .pointer("/value/definition/kind")
                        .and_then(Value::as_str)
                        == Some("helix")
                {
                    if let Some(properties) = row
                        .get_mut("source_properties")
                        .and_then(Value::as_object_mut)
                    {
                        properties.insert("helix_path".into(), json!("true"));
                    }
                }
                if let Some(center) = helix_sweep {
                    if let Some(properties) = row
                        .get_mut("source_properties")
                        .and_then(Value::as_object_mut)
                    {
                        properties.insert("helix_sweep".into(), json!(center.to_string()));
                    }
                }
                let unread_bend_relief = definition
                    .pointer("/value/unread_bend_relief")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                // What a sweep or loft row was written without, from either option map.
                let option_names: Option<Vec<String>> = definition
                    .pointer("/value/native_option_names")
                    .and_then(Value::as_array)
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                let unstated_body = definition.pointer("/value/unstated_body").is_some();
                // A copy of another file's body whose own file stores the result.
                let link_severed = kind(operation) == Some("stored")
                    && operation
                        .pointer("/value/origin/kind")
                        .and_then(Value::as_str)
                        == Some("linked")
                    && kind(&definition) == Some("base_feature")
                    && definition
                        .pointer("/value/bodies/kind")
                        .and_then(Value::as_str)
                        == Some("resolved");
                let assumptions: Vec<String> = definition
                    .pointer("/value/assumptions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                let read_options = definition
                    .get_mut("value")
                    .and_then(Value::as_object_mut)
                    .and_then(|fields| fields.remove(sheet::READ_OPTIONS))
                    .unwrap_or(Value::Null);
                set_operation(&mut row, definition);
                if admits(&row) {
                    self.rolled_back += usize::from(header.rolled_back);
                    for assumption in assumptions {
                        report.push_coded(
                            Severity::Info,
                            &header.name,
                            CODE_SHEET_ASSUMED,
                            assumption,
                        );
                    }
                    if link_severed {
                        report.push_coded(
                            Severity::Degraded,
                            &header.name,
                            CODE_LINK_SEVERED,
                            "it is a copy of a body from another file; the stored solid comes over, and the link to that file is severed, so later changes of that file are not followed",
                        );
                    }
                    if let Some(note) = body::new_component_note(operation) {
                        report.push_coded(
                            Severity::Degraded,
                            &header.name,
                            "design-history/combine-new-component",
                            note,
                        );
                    }
                    let options = payload(operation)
                        .get("native_options")
                        .and_then(Value::as_object)
                        .filter(|options| !options.is_empty());
                    if label == "datum" {
                        if datum::stored_member_plane(feature) {
                            report.push_coded(
                                Severity::Degraded,
                                &header.name,
                                "design-history/datum-members-unread",
                                "Part of the plane's definition was not read; its stored frame supplies the placement.",
                            );
                        }

                        if let Some(options) = options {
                            report.push_coded(
                                Severity::Info,
                                &header.name,
                                "design-history/native-options-kept",
                                format!(
                                    "datum provenance kept as notes: {}",
                                    options.keys().cloned().collect::<Vec<_>>().join(", ")
                                ),
                            );
                        }
                    } else if (label == "helical_sweep" && options.is_some())
                        || (matches!(label, "sweep" | "loft") && option_names.is_some())
                        || (unread_sheet_options
                            && (options.is_some() || unread_source_settings_count == 0))
                    {
                        let family = match label {
                            "helical_sweep" => "helix",
                            "loft" => "loft",
                            "sweep" => "sweep",
                            _ => "sheet-metal native",
                        };
                        let keys = option_names
                            .or_else(|| {
                                options.map(|options| {
                                    options
                                        .keys()
                                        .filter(|key| !sheet::is_read(&read_options, key))
                                        .cloned()
                                        .collect()
                                })
                            })
                            .map(|names| names.join(", "))
                            .filter(|keys| !keys.is_empty())
                            .unwrap_or_else(|| "sheet-metal rule options".to_owned());
                        report.push_coded(Severity::Info, &header.name, "design-history/native-options-unread", format!("{family} options were not read: {keys}; only a comparison of the rebuilt geometry with the original confirms the result"));
                    }
                    if unstated_body {
                        report.push_coded(
                            Severity::Info,
                            &header.name,
                            CODE_BODY_FORM,
                            "the source does not state whether this makes a solid or a surface; it was written as a solid because every saved body is one; only a comparison of the rebuilt geometry with the original confirms the result",
                        );
                    }
                    if let Some(shape) = unread_bend_relief {
                        report.push_coded(
                            Severity::Info,
                            &header.name,
                            "design-history/native-options-unread",
                            format!("sheet-metal bend relief shape was not read: {shape}; rebuilt geometry must match the original"),
                        );
                    }
                    if unread_source_settings_count > 0 {
                        report.push_coded(
                            Severity::Info,
                            &header.name,
                            "design-history/native-options-unread",
                            format!("sheet-metal source settings were not read: {unread_source_settings_count} keys; only a comparison of the rebuilt geometry with the original confirms the result"),
                        );
                    }
                    for note in notes
                        .as_ref()
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        report.push(Severity::Info, &header.name, note);
                    }
                    self.features.push(row);
                    return;
                }
                "its row is not accepted".to_owned()
            }
            Err(reason) => reason,
        };
        let reason = match (kind(operation), payload(operation).get("kind").and_then(Value::as_str)) {
            (Some("native"), Some(name)) if name.ends_with(":sheet_metal_attached_plate") =>
                "attached plates are not supported yet: this native feature does not state profile, side, attachment, or a paired bend reference".to_owned(),
            (Some("native"), Some(name)) if name.ends_with(":sheet_metal_bend") =>
                "attached-plate bends are not supported yet: this native feature does not state a bend-to-plate reference (plate), attachment, relief, or transition".to_owned(),
            _ => reason,
        };
        let native = match kind(operation) {
            Some("native") => text(payload(operation), "kind").unwrap_or(label).to_owned(),
            Some("unresolved") => payload(operation)
                .get("family")
                .and_then(Value::as_str)
                .map_or_else(
                    || "unresolved".to_owned(),
                    |family| format!("unresolved {family}"),
                ),
            _ => label.to_owned(),
        };
        self.native(&header, label, &native_operation(&native), &reason, report);
    }

    /// Writes a feature as an unmapped `native` row and says why.
    fn native(
        &mut self,
        header: &Header,
        label: &str,
        operation: &Value,
        reason: &str,
        report: &mut Report,
    ) {
        let mut row = self.row(header);
        let mut operation = operation.clone();
        if let Some(fields) = operation.get_mut("value").and_then(Value::as_object_mut) {
            fields.insert("projection_reason".into(), json!(reason));
        }
        set_operation(&mut row, operation);
        self.unprojected += 1;
        report.push_coded(
            Severity::Degraded,
            &header.name,
            CODE_FEATURE,
            format!(
                "the {label} feature is not projected from the design layer yet: {reason}; the history stops here"
            ),
        );
        self.features.push(row);
    }

    /// Assembles the rows. They are moved: `json!` would copy every one of them. The plan loses
    /// its input and result topologies to the rows, except the inputs of steps that keep no
    /// input in the rows.
    fn finish(self, report: &mut Report, plan: &mut Plan<'_>) -> Option<(Value, Projected)> {
        if self.features.is_empty() {
            return None;
        }
        let written = Projected {
            features: self.features.len(),
            sketches: self.sketches.len(),
            unprojected: self.unprojected,
            stated: self.stated,
        };
        // What a shell's side or a blend's picks were proved from isn't part of the written design.
        for fields in plan
            .input_topologies
            .iter_mut()
            .filter_map(Value::as_object_mut)
        {
            fields.remove("shell_complete");
            fields.remove("shell_result");
            fields.remove("blend_result");
            fields.remove("corner_changes");
        }
        let admitted: BTreeSet<_> = self
            .features
            .iter()
            .filter(|row| {
                text(row, "id").is_none_or(|id| !id.starts_with("onshape:"))
                    || row
                        .pointer("/definition/value/kind")
                        .and_then(Value::as_str)
                        != Some("native")
                    || text(row, "id")
                        .and_then(|id| plan.features.get(id))
                        .and_then(|feature| feature.pointer("/definition/operation/kind"))
                        .and_then(Value::as_str)
                        .is_some_and(|kind| {
                            !matches!(kind, "native" | "unresolved" | "fillet" | "chamfer")
                        })
            })
            .filter_map(|row| text(row, "id").map(str::to_owned))
            .collect();
        let (inputs, refused): (Vec<Value>, Vec<Value>) =
            std::mem::take(&mut plan.input_topologies)
                .into_iter()
                .partition(|state| text(state, "input_of").is_some_and(|id| admitted.contains(id)));
        plan.input_topologies = refused;
        let constraints = sketch::constraints(plan.design, &self.sketches);
        let mut rows: serde_json::Map<String, Value> = [
            ("sketch_constraints", Value::from(constraints)),
            ("feature_input_topologies", Value::from(inputs)),
            (
                "feature_result_topologies",
                Value::from(std::mem::take(&mut plan.result_topologies)),
            ),
            ("features", Value::from(self.features)),
            ("sketches", Value::from(self.sketches)),
            ("sketch_entities", Value::from(self.entities)),
            ("spatial_sketches", Value::from(self.spatial_sketches)),
            (
                "spatial_sketch_entities",
                Value::from(self.spatial_entities),
            ),
            (
                "spatial_sketch_constraints",
                Value::from(self.spatial_constraints),
            ),
        ]
        .into_iter()
        .map(|(name, rows)| (name.to_owned(), rows))
        .collect();
        let entries = std::mem::take(&mut plan.parts).into_entries();
        if !entries.is_empty() {
            rows.insert(crate::state_parts::ARENA.to_owned(), Value::from(entries));
        }
        if self.rolled_back > 0 {
            report.push_coded(
                Severity::Degraded,
                SUBJECT,
                CODE_ROLLED_BACK,
                format!(
                    "the source rolled its history back before {} of {} features; they are projected as active features because model history has no rolled-back state",
                    self.rolled_back,
                    plan.order.members.len()
                ),
            );
        }
        report.push_coded(
            Severity::Info,
            SUBJECT,
            CODE_PROJECTED,
            format!(
                "the history was read from the design layer: {} features and {} sketches; every projected row carries source property projected_from=design",
                written.features, written.sketches
            ),
        );
        Some((Value::Object(rows), written))
    }
}

/// A feature row the mappers cannot run, standing for a feature that is not projected yet.
fn native_operation(label: &str) -> Value {
    json!({"kind": "native", "value": {"kind": label, "parameters": {}}})
}

/// Whether the row reads as a model-history feature: every row is handed to the mappers, which
/// refuse a row they cannot read with their own reason.
fn admits(_row: &Value) -> bool {
    true
}

fn admits_sketch(_row: &Value, _sketch: &Value, _entities: &[Value]) -> bool {
    true
}

fn set_dependencies(row: &mut Value, dependencies: &[String]) {
    if let Some(object) = row.as_object_mut() {
        object.insert("dependencies".to_owned(), json!(dependencies));
    }
}

fn set_operation(row: &mut Value, operation: Value) {
    if let Some(object) = row.as_object_mut() {
        object.insert(
            "definition".to_owned(),
            json!({"kind": "operation", "value": operation}),
        );
    }
}

/// Preserve the provenance of native picks after resolving their input identities.
fn native_pick_producers<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::Array(rows) => {
            for row in rows {
                native_pick_producers(row, out);
            }
        }
        Value::Object(fields) => {
            if value.pointer("/target/kind").and_then(Value::as_str) == Some("native")
                && value
                    .pointer("/target/value/within/kind")
                    .and_then(Value::as_str)
                    == Some("feature")
            {
                if let Some(producer) = value
                    .pointer("/target/value/within/value")
                    .and_then(Value::as_str)
                {
                    out.push(producer);
                }
            }
            for child in fields.values() {
                native_pick_producers(child, out);
            }
        }
        _ => {}
    }
}

/// Internal admission checks for the Solid Edge design-layer port.
#[cfg(test)]
mod solid_edge_admission {
    use super::*;

    fn project_solid_edge(
        format: crate::Format,
        ir: &CadIr,
        report: &mut Report,
    ) -> Result<Option<(Value, Projected)>, &'static str> {
        match format {
            crate::Format::SolidEdgePart | crate::Format::SolidEdgeSheetMetal => {
                let result = project(ir, report);
                if let Some((rows, projected)) = &result {
                    if projected.unprojected > 0 {
                        for feature in rows
                            .get("features")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            if feature
                                .pointer("/definition/value/kind")
                                .and_then(Value::as_str)
                                == Some("native")
                            {
                                report.push_coded(
                                    Severity::Degraded,
                                    feature.get("name").and_then(Value::as_str).unwrap_or("Solid Edge feature"),
                                    CODE_FEATURE,
                                    "this Solid Edge design operation is not supported yet; kept the final geometry",
                                );
                            }
                        }
                    }
                }
                Ok(result)
            }
            _ => Err("design-port history for this document kind is not supported yet"),
        }
    }

    #[test]
    fn parts_match_shared_extrude_and_revolve_projection() {
        for operation in [
            tests::extrude(1, Some(tests::blind(10.0)), tests::new_body()),
            tests::revolve(
                1,
                json!({"kind":"between","start":{"kind":"at_origin"},
                    "end":{"kind":"amount","value":{"kind":"literal","value":std::f64::consts::TAU}}}),
            ),
        ] {
            let ir = tests::design_only(
                vec![tests::feature(1, "Feature", operation)],
                vec![tests::square_sketch(1, 1)],
                None,
            );
            for format in [
                crate::Format::SolidEdgePart,
                crate::Format::SolidEdgeSheetMetal,
            ] {
                let actual = project_solid_edge(format, &ir, &mut Report::default())
                    .unwrap()
                    .unwrap();
                let expected = project(&ir, &mut Report::default()).unwrap();
                assert_eq!(actual, expected);
                assert_eq!(actual.1.unprojected, 0);
            }
        }
    }

    #[test]
    fn parts_use_shared_projection_and_assemblies_are_refused_without_mutation() {
        let ir = tests::design_only(
            vec![tests::feature(
                1,
                "Unsupported hem",
                tests::native("solidedge:hem"),
            )],
            vec![],
            None,
        );
        let before = crate::ir_wire::to_value(&ir).unwrap();
        for format in [
            crate::Format::SolidEdgePart,
            crate::Format::SolidEdgeSheetMetal,
        ] {
            let mut report = Report::default();
            let actual = project_solid_edge(format, &ir, &mut report)
                .unwrap()
                .unwrap();
            let expected = project(&ir, &mut Report::default()).unwrap();
            assert_eq!(actual, expected);
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("this Solid Edge design operation")));
        }
        let mut report = Report::default();
        assert!(
            project_solid_edge(crate::Format::SolidEdgeAssembly, &ir, &mut report)
                .unwrap_err()
                .contains("not supported yet")
        );
        assert!(report.losses().is_empty());
        assert_eq!(before, crate::ir_wire::to_value(&ir).unwrap());
    }
}

#[cfg(test)]
mod visibility_retention_tests;

// Traverse typed JSON references without interpreting native file bytes.
fn contains_reference(value: &Value, id: &str) -> bool {
    match value {
        Value::String(value) => value == id,
        Value::Array(values) => values.iter().any(|value| contains_reference(value, id)),
        Value::Object(values) => values.values().any(|value| contains_reference(value, id)),
        _ => false,
    }
}

/// The features that another feature's definition, placement, or driver names.
fn referenced_by_others<'a>(features: &BTreeMap<String, &'a Value>) -> BTreeSet<&'a str> {
    fn collect<'a>(
        value: &'a Value,
        owner: &str,
        features: &BTreeMap<String, &Value>,
        found: &mut BTreeSet<&'a str>,
    ) {
        match value {
            Value::String(id) if id != owner && features.contains_key(id) => {
                found.insert(id);
            }
            Value::Array(values) => {
                for value in values {
                    collect(value, owner, features, found);
                }
            }
            Value::Object(values) => {
                for value in values.values() {
                    collect(value, owner, features, found);
                }
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    for (owner, record) in features {
        for key in ["definition", "placement", "driven_by"] {
            if let Some(value) = record.get(key) {
                collect(value, owner, features, &mut found);
            }
        }
    }
    found
}

fn input_references(value: &Value, id: &str) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|value| input_references(value, id)),
        Value::Object(values) => values.iter().any(|(key, value)| {
            (key == "inputs" && contains_reference(value, id)) || input_references(value, id)
        }),
        _ => false,
    }
}

/// Whether `state` is the implicit input topology of `feature`, not a state a selection pins.
fn implicit_input_of(state: &Value, feature: &str) -> bool {
    text(state, "input_of") == Some(feature) && state.get("selection_at").is_none()
}

/// Where an extrude states the faces its start and end lie on.
const EXTRUDE_FACE_SELECTIONS: [&str; 3] = [
    "/value/origin/value/faces",
    "/value/span/start/value/target",
    "/value/span/end/value/target",
];

/// The features whose end states the start and end faces of an extrude are pinned to.
pub(crate) fn extrude_face_pins(feature: &Value) -> Vec<String> {
    let operation = feature
        .pointer("/definition/operation")
        .filter(|operation| kind(operation) == Some("extrude"));
    EXTRUDE_FACE_SELECTIONS
        .iter()
        .filter_map(|pointer| extent::pinned_after(operation?.pointer(pointer)?))
        .map(str::to_owned)
        .collect()
}

/// Pins the start and end faces of an extrude to the features `to` gives for those they are
/// pinned to. A pin it gives none for stays.
pub(crate) fn repin_extrude_faces(feature: &mut Value, to: &BTreeMap<String, String>) {
    let Some(operation) = feature
        .pointer_mut("/definition/operation")
        .filter(|operation| kind(operation) == Some("extrude"))
    else {
        return;
    };
    for pointer in EXTRUDE_FACE_SELECTIONS {
        let Some(selection) = operation.pointer_mut(pointer) else {
            continue;
        };
        let after = extent::pinned_after(selection).and_then(|after| to.get(after));
        if let (Some(after), Some(member)) = (after, selection.pointer_mut("/at/value/value/value"))
        {
            *member = json!(after);
        }
    }
}

/// The `at` of each pinned pick selection within `value`, to a bounded depth and count.
fn pinned_selections<'v>(
    value: &'v Value,
    skipped: &[&Value],
    depth: usize,
    pins: &mut Vec<&'v Value>,
) {
    if depth > 12 || pins.len() >= 256 || skipped.iter().any(|s| std::ptr::eq(*s, value)) {
        return;
    }
    match value {
        Value::Object(fields) => {
            if let (Some(at), Some(_)) = (fields.get("at"), fields.get("picks")) {
                if kind(at) == Some("pinned") && !pins.contains(&at) {
                    pins.push(at);
                }
            }
            for child in fields.values().take(256) {
                pinned_selections(child, skipped, depth + 1, pins);
            }
        }
        Value::Array(rows) => {
            for child in rows.iter().take(10_000) {
                pinned_selections(child, skipped, depth + 1, pins);
            }
        }
        _ => {}
    }
}

/// Resolve a blend seed against its own input evaluation, with bounded state composition.
pub fn resolve_blend_input(ir: &cadmpeg_ir::CadIr, feature: &str) -> Result<Value, String> {
    states::blend_input(ir, feature)
        .ok_or_else(|| "the blend input evaluation is not available yet".to_owned())
}

/// Preserve a typed operation when only its stored input topology is absent.
/// The source selection is provenance, never a substitute topology identity.
fn unresolved_topology(
    result: Result<serde_json::Value, String>,
    source: Option<&serde_json::Value>,
    operand: &str,
) -> Result<serde_json::Value, String> {
    match result {
        Err(reason)
            if matches!(
                reason.as_str(),
                "its input topology is missing"
                    | "its resolved historical input topology is missing"
            ) =>
        {
            Ok(serde_json::json!({"kind":"unresolved", "value":{
                "operand":operand, "reason":reason, "source":source
            }}))
        }
        other => other,
    }
}

/// Resolved carriers already state the geometry their provenance refers to. An omitted
/// helper must otherwise be refused by its consumer, rather than cutting at the helper.
fn unresolved_body_free_reference(
    value: &Value,
    features: &BTreeMap<String, &Value>,
) -> Option<String> {
    match value {
        Value::String(id) => {
            let feature = features.get(id)?;
            let operation = feature.pointer("/definition/operation")?;
            ops::body_free_marker(operation)?;
            Some(format!(
                "reference {id} ({}) is not supported yet: its geometry is not resolved",
                text(feature, "name").unwrap_or(id)
            ))
        }
        Value::Array(values) => values
            .iter()
            .find_map(|v| unresolved_body_free_reference(v, features)),
        Value::Object(fields) => {
            if fields.get("resolved").is_some_and(Value::is_object) {
                return None;
            }
            fields
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "native_options" | "source_settings"))
                .find_map(|(_, v)| unresolved_body_free_reference(v, features))
        }
        _ => None,
    }
}
