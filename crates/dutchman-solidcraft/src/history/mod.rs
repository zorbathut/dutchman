//! The model's feature history, as SolidCraft parametric features.
//!
//! Mapping stops body-building history at its first blocker, retaining independent sketches.
//! The writer keeps this editable prefix hidden beside an import of the final B-rep.
//!
//! The mapping reads the model in CADIR's documented JSON form (`docs/cad-ir.md` in cadmpeg),
//! the stable contract cadmpeg publishes, rather than its Rust accessors. It knows the wire
//! versions in [`IR_VERSIONS`] and refuses others rather than misread them.

pub(crate) mod automatic;
pub(crate) mod base;
mod blend;
mod blocks;
mod body_groups;
mod body_names;
mod cap;
#[cfg(test)]
mod captured_profile_tests;
mod chain;
mod circular_section;
mod constraints;
mod corner_join;
mod crossing;
mod datum;
mod delete_face;
mod dof;
mod draft;
mod edge_path;
mod emboss;
mod end_bodies;
pub(crate) use emboss::{naming_script, picked_name};
mod extrude;
mod face_profile;
pub(crate) mod faces;
mod first_face;
mod helix;
mod helpers;
mod hole;
mod hole_sides;
pub(crate) mod infer;
pub(crate) mod late_join;
mod live;
pub(crate) use live::{drop_names, names_time, settle, NAMES};
mod loft;
mod modify;
mod move_body;
mod move_face;
mod next_end;
mod offset_surface;
mod open_evidence;
mod open_profile;
mod open_region;
pub(crate) mod order;
pub(crate) mod params;
mod part_split;
mod path_corner;
mod pattern;
mod placed_start;
mod primitive;
mod produced;
mod profile;
mod proven_target;
mod reference;
mod refusal;
mod revolve;
mod several_sketches;
mod sheet;
pub(crate) mod sheet_cut;
mod shell;
mod sketch;
mod spatial;
pub(crate) mod spline_loft;
pub(crate) mod stored_states;
mod sweep;
pub(crate) use sketch::written_frame;
mod targets;
mod thin;
mod thin_loft;
mod thread;
mod touch;
mod unchanged_end;
mod unchanged_step;
mod wire;

pub(crate) use blend::stored_result;
pub(crate) use blend::{blend_listed_edges, with_listed_blends};
pub(crate) use extrude::{
    is_open_cut, is_unmeasured, open_region_edges, rebuild_outside, stop_at_first_exit,
    CUTS_SECOND_PART, OUTSIDE_BOUNDS, OUTSIDE_NOTE, OUTSIDE_TARGETS, REACH_UNCHECKED,
    SEVERAL_RESULT, STOPS_AT_FIRST_EXIT,
};
pub(crate) use next_end::{
    end_at_next, end_to, exit_point, first_face, first_stretch_differs, group_differs,
    material_differs, same_bodies, start_at, EXIT_DIFFERS, MAX_GROUP, NEXT_RESULT, NO_ENTRY,
    NO_EXIT, STARTS_OUTSIDE,
};
pub(crate) use open_region::{second_parts, Stop};
pub(crate) use revolve::open::{
    contains as revolved_region_contains, is_region as is_revolved_region,
    needs_result as region_needs_result,
};
pub(crate) use sheet::{renamed_rule, share_rules, RULES as SHEET_RULES};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use dutchman_core::design_history::omitted::OmittedBodies;
use dutchman_core::{FeatureOutcome, FeatureStatus, Model, Report, Severity};
use serde_json::{json, Map, Value};

/// Accepted document versions. In-memory models use cadmpeg's current v11 serializer;
/// topology homes and enum payloads are read in that serializer's wire layout.
const IR_VERSIONS: [&str; 6] = ["6", "7", "8", "9", "10", "11"];

/// The reason of a feature that is not mapped because an earlier one blocks the history.
pub(crate) const AFTER_BLOCKER: &str =
    "after the first blocking feature; kept in the imported final shape";

/// Why a step that is switched off in the source is left out.
pub(crate) const SUPPRESSED: &str = "suppressed in the source";

/// Where a history cut short on request stops, read as "history stopped at ...".
const CUT_STOP: &str = "the feature where its history was cut on request";

/// A replayable history: SolidCraft parameters and features in timeline order.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    /// The bodies called by their source names because a split that divides them mapped.
    pub(crate) split_names: Vec<SplitName>,
    /// Names held by bodies one step made together, each good only while its Combine is held.
    pub(crate) group_names: Vec<body_groups::GroupNames>,
    /// Imported names that previously came from STEP rather than CADIR. They
    /// must not reserve slots in the existing explicit-name allocator.
    pub(crate) default_bodies: BTreeMap<String, String>,
    /// Why the editable timeline stops before the source ends.
    pub(crate) stop: Option<String>,
    /// The source has more than one modeling timeline, and the steps of the others are not
    /// rebuilt. The history may stop for another reason before it reaches them.
    pub(crate) other_timelines: bool,
    /// The names SolidCraft gives the bodies the retained features make, once a replay of
    /// them has shown it; `None` when no replay did. A partial history takes them away again
    /// before the imported final shape, which needs every name.
    pub(crate) replayed_bodies: Option<Vec<String>>,
    /// The name of the first source feature the editable timeline does not hold.
    pub(crate) rest_from: Option<String>,
    /// The source row that emitted each feature, including auxiliary features.
    pub(crate) sources: BTreeMap<u64, usize>,
    /// The source rows written into earlier features, with the fields they changed there.
    pub(crate) consumed: BTreeMap<usize, Vec<Edit>>,
    /// Native sketch identities for emitted sketches, including independent references.
    pub(crate) sketch_sources: BTreeMap<u64, String>,
    /// The sketches whose curves were moved to other places than the source has them in.
    pub(crate) moved_sketches: BTreeSet<u64>,
    /// Each mapped sketch's frame in model space (origin, x axis, y axis), by the id of its
    /// feature.
    pub(crate) frames: BTreeMap<u64, [[f64; 3]; 3]>,
    /// The centers of the bodies the source stores in the state right after a feature, by the
    /// id of the feature it became. Absent when the source doesn't say, which is not "none".
    pub(crate) stored_bodies: BTreeMap<u64, Vec<crate::verify::StoredBody>>,
    /// The bodies a Fusion design stores right after a feature whose own proof needs its result,
    /// by the id of the feature it became.
    pub(crate) stored_results: BTreeMap<u64, Vec<crate::verify::StoredBody>>,
    /// The bodies a Fusion design stores after a source row, for the step-by-step check. Filled
    /// by [`stored_states::measure`] once a history is about to be kept in part.
    pub(crate) stored_states:
        BTreeMap<usize, dutchman_core::design_history::states::measures::StoredStep>,
    pub(crate) params: Vec<Value>,
    /// The name each source parameter of `params` had when they were mapped, by its identity.
    pub(crate) param_names: BTreeMap<String, String>,
    pub(crate) features: Vec<Value>,
    /// The looks of the bodies the history makes, by body name.
    pub(crate) looks: BTreeMap<String, Value>,
    /// Looks of faces of those bodies that differ from their body's, as SolidCraft face looks
    /// (a point on the face, in the frame the body is built in: the design's, or its
    /// component's inside an assembly, which SolidCraft applies to every occurrence).
    pub(crate) face_looks: Vec<Value>,
    /// The sheet rules its sheet-metal features use, as SolidCraft stores them.
    pub(crate) sheet_rules: Vec<Value>,
    /// What was reported about the curves of a 3D sketch that no longer follow the model, by
    /// the sketch's feature id, so it can be taken back if the sketch is not written.
    pub(crate) frozen_notes: BTreeMap<u64, (String, String)>,
    /// The id the next feature after the history takes.
    pub(crate) next_id: u64,
    /// New pattern instance sets must fall back if an attempted replay cannot finish.
    pub(crate) pattern_replay_required: bool,
    /// Newly mapped topological picks cannot replace the original after an inconclusive check.
    pub(crate) topological_replay_required: bool,
    pub(crate) native_loft_replay_required: bool,
    /// The features that import the stored shape of a Combine tool.
    pub(crate) tool_imports: BTreeSet<u64>,
    /// The body that each proven open profile cut takes from, by feature id, where the source
    /// does not name it.
    pub(crate) open_cut_bodies: BTreeMap<u64, crate::verify::CutBody>,
    /// Ids of the resizes a thread wrote on a face only its input state gives. The point that
    /// picks such a face can lie on its rim and take the flat face beside it, and a hole can be
    /// narrowed far on the word of the stored states alone. So each stays only where a comparison
    /// confirmed the bodies ([`History::first_input_resize`]).
    pub(crate) input_resizes: BTreeSet<u64>,
    /// The splits by flat faces whose plane also cuts the body where the faces do not reach, by
    /// feature id, each with the source ids of the body it splits and of the pieces it makes.
    /// SolidCraft splits by the whole plane, so a partial history keeps one only where a stored
    /// state can show the result ([`History::first_split_beyond_tool`]). Where such a state is
    /// stored but its comparison runs out of time, the split stays unconfirmed, so that the
    /// result does not depend on how fast SolidCraft answers.
    pub(crate) splits_beyond_tool: BTreeMap<u64, BTreeSet<String>>,
    /// Source features that became SolidCraft features or needed none.
    pub(crate) mapped: usize,
    /// Of those, the ones that needed no feature: a component insert, a joint, a default plane.
    pub(crate) not_needed: usize,
    /// Of those, the ones kept that re-apply to a base body already holding their result.
    pub(crate) reapplied: usize,
    /// Active source features.
    pub(crate) total: usize,
    /// Features whose input edges or faces wait for SolidCraft's replay before them
    /// ([`prove_blends`]); until then each has no body.
    pub(crate) blends: Vec<blend::Pending>,
    /// Cuts to the next face written as through all, by feature id, with the source feature as
    /// the report names it. Each stays only when the source's bodies prove it ([`next_end`]).
    pub(crate) next_ends: BTreeMap<u64, String>,
    /// The cuts of each such step over several sketches, by the id of its last cut, which is
    /// the one in `next_ends`. They are proven as one step.
    pub(crate) next_groups: BTreeMap<u64, Vec<u64>>,
    /// The sketch plane of each cut in `next_ends` over one sketch, by feature id: its origin
    /// and unit normal.
    pub(crate) next_planes: BTreeMap<u64, ([f64; 3], [f64; 3])>,
    /// Open profile joins with no stored body of their own, by feature id, with the source
    /// feature as the report names it. A later comparison proves them ([`late_join`]).
    pub(crate) late_joins: BTreeMap<u64, String>,
    /// Holes to both sides of their sketch plane: the id of the hole on the other side, with
    /// the id of the hole on the stated side ([`hole_sides`]).
    pub(crate) hole_sides: BTreeMap<u64, u64>,
    /// Ids of sketch features whose source sketch is hidden in the source.
    pub(crate) hidden: Vec<u64>,
    /// Ids of sketch features whose source sketch the source states visible.
    pub(crate) shown: Vec<u64>,
    /// Whether the source program hides a sketch a later feature builds on, unless the user
    /// shows it (SolidWorks, Inventor, Solid Edge, FreeCAD, Alibre and Creo do).
    pub(crate) hides_absorbed: bool,
    /// Names of the bodies the history builds that the source hides (a Fusion body with its
    /// eye off), and of the construction bodies imported beside its steps; a body the
    /// history rebuilds has no STEP of its own, so the writer lists it in
    /// `visibility.hidden_bodies` instead.
    pub(crate) hidden_bodies: Vec<String>,
    /// Why the steps cannot end with every body the source states ([`end_bodies`]). A check
    /// that compares the whole replay decides instead where one ran.
    pub(crate) short_of_bodies: Option<String>,
    /// Each feature that builds a stored surface body: (its id, the CADIR body id).
    pub(crate) surface_bodies: Vec<(u64, String)>,
    /// Ids of features whose source profile is the whole of a sketch with more than one
    /// profile. Which of them it takes isn't stated, so each is kept only when SolidCraft's
    /// check confirms the replay ([`History::first_unconfirmed`]).
    pub(crate) unconfirmed: BTreeSet<u64>,
    /// Ids of offsets of whole cylinders. Which way their distance runs shows only in their
    /// result, so a partial history keeps one only where a comparison confirms it.
    pub(crate) offset_cylinders: Vec<u64>,
    /// Why a feature of `unconfirmed` is there, when it took the only body of its part because
    /// the source doesn't settle which body it changes.
    pub(crate) only_bodies: BTreeMap<u64, &'static str>,
    /// Why a feature of `unconfirmed` is there, when it is written on an assumption: how a sweep
    /// turns its profile along the path, that a join meets only its own target, or which loops of
    /// a profile are holes. Without a check it is refused.
    pub(crate) assumed: BTreeMap<u64, &'static str>,
    /// Ids of flat sheets whose source does not state on which side of the sketch the
    /// thickness lies, each with that thickness (mm; zero when unread). Dutchman takes the
    /// sketch's normal. A partial history keeps one only when the replayed box proves the side
    /// ([`History::first_unproven_side`]).
    pub(crate) unsided: BTreeMap<u64, f64>,
    /// Ids of solid features that take a whole sketch whose holes aren't known. SolidCraft
    /// would fill them, so each is kept only when the source's bodies prove the result
    /// ([`History::first_unproven_holes`]).
    pub(crate) holes_unknown: BTreeSet<u64>,
    /// Ids of solid features that take loops sharing area, where the selection can miss a part
    /// of it. Each is kept only when the source's bodies prove the result, like `holes_unknown`.
    pub(crate) overlap_unknown: BTreeSet<u64>,
    /// Ids of patterns written although the source's compute option isn't known, each with its
    /// source feature. Each is kept only when the source's bodies prove its copies
    /// ([`History::unproven_copies`]).
    pub(crate) copies_unknown: BTreeMap<u64, String>,
    /// Those of [`Self::copies_unknown`] that the source rebuilds instance by instance (Adjust),
    /// by source feature id. Unproven, such a pattern stops the history before it.
    pub(crate) copies_adjusted: BTreeSet<String>,
    /// Ids of thin walls whose side at a region's holes the source does not settle. Each is
    /// kept only when the source's bodies prove the result, like `holes_unknown`.
    pub(crate) wall_sides_unknown: BTreeSet<u64>,
    /// What Dutchman inferred for each feature by measuring every candidate ([`infer`]).
    /// A final shape that differs from the source suspects these features as it suspects
    /// unconfirmed profiles, so the timeline keeps no more than it would without them.
    pub(crate) measured: BTreeMap<u64, &'static str>,
    /// What each source row can do to the body's extent, by row, to tell whether the features
    /// after a stop can still make a retained prefix bigger ([`History::unreachable_prefix`]).
    pub(crate) growth: Vec<Growth>,
    /// The source's rollback position: how many of `features` lie before the rollback bar.
    /// The features after it are real history that stays unsuppressed and live, just past
    /// the bar, so the document's timeline marker is written there and the body the source
    /// stores is the body at the marker. `None` when the source rolls back nothing.
    pub(crate) marker: Option<usize>,
    /// The source row of the first chamfer whose side only its stored state shows, and the
    /// reason it stopped the history without that state.
    pub(crate) stored_side: Option<(usize, String)>,
    /// The first row of [`Mapping::features`] past the rollback bar, when there is one.
    pub(crate) end_row: Option<usize>,
    /// Whether the features past the bar are written suppressed instead of past a marker
    /// ([`Mapping::switch_off_past_end`]).
    pub(crate) switched_off: bool,
    /// The names of the source steps held as frozen shapes ([`base::freeze`],
    /// [`base::freeze_custom`]).
    pub(crate) frozen: Vec<String>,
    /// What was reported about the frozen steps, as (source row, subject, detail), so it can be
    /// taken back when such a step is not written after all. Kept in [`Mapping::references`].
    pub(crate) frozen_losses: Vec<(usize, String, String)>,
    /// The row of the last source feature that builds the geometry the source ends with, whose
    /// result is therefore the source's final shape. `None` when no feature is known to be it.
    pub(crate) last_builder: Option<usize>,
}

/// What a source feature can do to the extent of the bodies before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Growth {
    /// It changes no geometry (a sketch, a datum plane, a suppressed feature).
    Inert,
    /// It only removes material: a cut, an intersection, a hole.
    Removes,
    /// A fillet or chamfer: it rounds or fills edges, and stays inside the box of the body
    /// it rounds. Its volume change is not bounded here.
    Rounds,
    /// It may build material beyond the earlier bodies but leaves them in place.
    Builds,
    /// It may move, split, consume, or delete an earlier body, or what it does is not known, so
    /// the final shape does not say where that body was.
    Displaces,
}

/// Suppresses every feature of `features` that builds or changes a body, leaving sketches,
/// datums and the like live. The features still rebuild when the user unsuppresses them;
/// until then a hidden editable-history copy produces no body of its own, so an export or
/// a measure of the design sees each part once, as the visible original.
pub(crate) fn suppress_bodies(features: &mut [Value]) {
    for feature in features {
        if !keeps_bodies(feature) {
            if let Some(fields) = feature.as_object_mut() {
                fields.insert("suppressed".to_owned(), Value::Bool(true));
            }
        }
    }
}

/// The keys of a feature that list bodies it works on.
const BODY_LISTS: [&str; 4] = ["bodies", "tools", "targets", "participants"];

/// The keys of a feature that name one body it works on.
const BODY_FIELDS: [&str; 3] = ["target", "body", "path_body"];

/// Whether `feature` is a sketch, a datum or the like, which makes and changes no body.
fn keeps_bodies(feature: &Value) -> bool {
    let kind = feature.get("type").and_then(Value::as_str).unwrap_or("");
    kind.starts_with("datum")
        || matches!(
            kind,
            "sketch"
                | "spatial_sketch"
                | "tree_node"
                | "sheet_metal_rule"
                | "reference_image"
                | "cosmetic_thread"
                | "plane"
                | "axis"
                | "point"
        )
        || kind.ends_with("_plane")
        || kind.ends_with("_axis")
}

/// What `feature` can do to the extent of the bodies before it.
fn growth_of(feature: &Value) -> Growth {
    if feature.get("suppressed").and_then(Value::as_bool) == Some(true)
        || unchanged_geometry(feature)
        || construction_only(feature)
        || is_occurrence_item(feature)
    {
        return Growth::Inert;
    }
    let kind = kind(feature);
    if kind.starts_with("datum")
        || matches!(
            kind.as_str(),
            "sketch"
                | "spatial_sketch"
                | "tree_node"
                | "sheet_metal_rule"
                | "reference_image"
                | "cosmetic_thread"
        )
    {
        return Growth::Inert;
    }
    match kind.as_str() {
        "fillet" | "chamfer" => Growth::Rounds,
        "hole" => Growth::Removes,
        // A hole the design states but that was not read keeps only its family.
        "native" if operation(feature).get("kind").and_then(Value::as_str) == Some("hole") => {
            Growth::Removes
        }
        "extrude" | "revolve"
            if matches!(
                operation(feature).get("op").and_then(Value::as_str),
                Some("cut" | "intersect")
            ) =>
        {
            Growth::Removes
        }
        "native" | "unresolved" if names_a_building_operation(feature) => Growth::Builds,
        "extrude" | "revolve" | "sweep" | "helical_sweep" | "loft" | "coil" | "shell" | "draft"
        | "pattern" | "primitive" | "block" | "sphere" | "torus" => Growth::Builds,
        sheet
            if sheet.starts_with("sheet_metal")
                && (sheet.ends_with("flange") || sheet.ends_with("plate")) =>
        {
            Growth::Builds
        }
        _ => Growth::Displaces,
    }
}

/// Whether an operation that was not read still names one that leaves earlier bodies in place:
/// by its family, or by its record class, which is the source's own operation name. A class
/// that says nothing of the operation (`feature`, a custom feature's name) names none.
fn names_a_building_operation(feature: &Value) -> bool {
    let operation = operation(feature);
    let text = |key: &str| operation.get(key).and_then(Value::as_str);
    let Some(name) = text("family").or_else(|| text("kind")) else {
        return false;
    };
    // A step the design left unresolved reads `unresolved <family>`.
    let name = name.strip_prefix("unresolved ").unwrap_or(name);
    // Onshape classes read `Onshape <feature type>: <reason>`, others `<name>` or
    // `<format>:<name>`. The author of a custom feature chose its type name.
    let name = match name.strip_prefix("Onshape ") {
        Some(_) if name.contains("custom FeatureScript") => return false,
        Some(rest) => rest.split(':').next().unwrap_or_default(),
        None => name.rsplit(':').next().unwrap_or_default(),
    };
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    matches!(
        name.as_str(),
        "extrude"
            | "extrusion"
            | "protrusion"
            | "boss"
            | "revolve"
            | "revolution"
            | "sweep"
            | "loft"
            | "pipe"
            | "coil"
            | "rib"
            | "thicken"
            | "shell"
            | "draft"
            | "cut"
            | "hole"
            | "fillhole"
            | "thread"
            | "detailedthread"
            | "fillet"
            | "round"
            | "chamfer"
            | "linearpattern"
            | "circularpattern"
            | "edgeflange"
            | "boxprimitive"
            | "cylinder"
            | "cone"
            | "sphere"
            | "torus"
            | "block"
            | "primitive"
            | "pattern"
            | "helicalsweep"
    )
}

/// The bodies the source stores right after `feature`, to compare its replay with. A base
/// feature written with its body as the design ends doesn't hold that state (later features
/// changed the body), so there is nothing at that point to compare it with.
fn compared_state(
    outcome: &FeatureOutcome,
    feature: &Value,
) -> Option<Vec<crate::verify::StoredBody>> {
    if outcome.final_body {
        return None;
    }
    stored_body_centers(feature)
}

/// The complete, current state the source stores right after `feature`, when it stores exactly
/// one and that state stands on its own.
fn captured_state(
    feature: &Value,
    ctx: &Context,
) -> Option<std::rc::Rc<cadmpeg_ir::design::edit::state_view::ResolvedState>> {
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    let ir = &ctx.source?.ir;
    let id = feature.get("id")?.as_str()?;
    if ir.design.evaluations.len() > 100_000 || ir.design.scopes.len() > 100_000 {
        return None;
    }
    let active_scopes: BTreeSet<_> = ir
        .design
        .scopes
        .iter()
        .map(|scope| (&scope.definition, &scope.active_configuration))
        .collect();
    let owner = feature.get("product_definition").and_then(Value::as_str);
    let mut candidates = ir.design.evaluations.iter().filter(|evaluation| {
        evaluation.content.is_some()
            && active_scopes.contains(&(&evaluation.scope, &evaluation.configuration))
            && owner.is_none_or(|owner| owner == evaluation.scope.as_str())
            && matches!(&evaluation.of,
            Evaluated::State(Position::After(Member::Feature(feature))) if feature.as_str() == id)
    });
    let evaluation = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    // A source-reference-only cache may bind final geometry to an earlier body
    // identity. It is useful for selection, but is not a neutral checkpoint proof.
    if evaluation.native_ref.is_some() {
        return None;
    }
    let content = evaluation.content.as_ref()?;
    if !matches!(
        &content.base,
        cadmpeg_ir::design::evaluation::StateBase::Empty
    ) || !content.delta.poses.is_empty()
        || !content.delta.instance_bodies.is_empty()
    {
        return None;
    }
    if !matches!(
        &evaluation.status,
        cadmpeg_ir::design::evaluation::EvaluationStatus::Current
    ) {
        return None;
    }
    let state = ctx.states()?.resolved_state(evaluation)?;
    // Every reader counts the bodies of the capture.
    let omitted = OmittedBodies::of(&ctx.source?.ir);
    (!omitted.hides(evaluation.scope.as_str(), state.records())).then_some(state)
}

/// Measure a complete single polyhedral body from the captured output, rather
/// than reading the final body's geometry or legacy checkpoint properties.
fn captured_centers(feature: &Value, ctx: &Context) -> Option<Vec<crate::verify::StoredBody>> {
    let state = captured_state(feature, ctx)?;
    let topology = state.records();
    if [
        topology.points.len(),
        topology.vertices.len(),
        topology.edges.len(),
        topology.coedges.len(),
        topology.loops.len(),
        topology.faces.len(),
        topology.shells.len(),
        topology.regions.len(),
        topology.bodies.len(),
        topology.curves.len(),
        topology.surfaces.len(),
    ]
    .into_iter()
    .any(|size| size > 4096)
    {
        return None;
    }
    let records = serde_json::to_value(state.records()).ok()?;
    checkpoint_centers(&records)
}

fn checkpoint_centers(records: &Value) -> Option<Vec<crate::verify::StoredBody>> {
    let rows = |arena: &str| records.get(arena)?.as_array();
    if records
        .as_object()?
        .values()
        .filter_map(Value::as_array)
        .any(|rows| rows.len() > 4096)
        || rows("bodies")?.len() != 1
        || rows("bodies")?.first()?.get("kind")?.as_str()? != "solid"
        || rows("shells")?.iter().any(|shell| {
            shell
                .get("members")
                .and_then(Value::as_array)
                .is_none_or(|members| !members.is_empty())
        })
        || rows("faces")?.is_empty()
        || rows("edges")?.is_empty()
        || rows("points")?.is_empty()
        || rows("surfaces")?.iter().any(|surface| {
            surface.pointer("/geometry/kind").and_then(Value::as_str) != Some("solved")
                || surface
                    .pointer("/geometry/value/kind")
                    .and_then(Value::as_str)
                    != Some("plane")
        })
        || rows("curves")?.iter().any(|curve| {
            curve.pointer("/geometry/kind").and_then(Value::as_str) != Some("solved")
                || curve
                    .pointer("/geometry/value/kind")
                    .and_then(Value::as_str)
                    != Some("line")
        })
    {
        return None;
    }
    // A partial/open cache is not a complete box. Require closed edge incidence
    // and every positional record to be attached to this body's topology.
    for (arena, path, target) in [
        ("regions", "/body", "bodies"),
        ("shells", "/region", "regions"),
        ("faces", "/shell", "shells"),
        ("loops", "/face", "faces"),
        ("coedges", "/owner_loop", "loops"),
        ("coedges", "/edge", "edges"),
        ("edges", "/ends/start", "vertices"),
        ("edges", "/ends/end", "vertices"),
        ("vertices", "/point", "points"),
        ("faces", "/surface", "surfaces"),
        ("edges", "/carrier/curve", "curves"),
    ] {
        let known: BTreeSet<_> = rows(target)?
            .iter()
            .filter_map(|record| record.get("id").and_then(Value::as_str))
            .collect();
        for row in rows(arena)? {
            if !known.contains(row.pointer(path)?.as_str()?) {
                return None;
            }
        }
    }
    let mut incidence = BTreeMap::<&str, usize>::new();
    for coedge in rows("coedges")? {
        let count = incidence.entry(coedge.get("edge")?.as_str()?).or_default();
        *count = count.checked_add(1)?;
    }
    for edge in rows("edges")? {
        if incidence.get(edge.get("id")?.as_str()?).copied() != Some(2) {
            return None;
        }
    }
    let vertices: BTreeSet<_> = rows("edges")?
        .iter()
        .flat_map(|edge| {
            [
                edge.pointer("/ends/start").and_then(Value::as_str),
                edge.pointer("/ends/end").and_then(Value::as_str),
            ]
        })
        .flatten()
        .collect();
    let points: BTreeSet<_> = rows("vertices")?
        .iter()
        .filter(|vertex| {
            vertex
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| vertices.contains(id))
        })
        .filter_map(|vertex| vertex.get("point").and_then(Value::as_str))
        .collect();
    for point in rows("points")? {
        if !points.contains(point.get("id")?.as_str()?) {
            return None;
        }
    }
    let edges: BTreeMap<_, _> = rows("edges")?
        .iter()
        .filter_map(|edge| Some((edge.get("id")?.as_str()?, edge)))
        .collect();
    let coedges: BTreeMap<_, _> = rows("coedges")?
        .iter()
        .filter_map(|coedge| Some((coedge.get("id")?.as_str()?, coedge)))
        .collect();
    for face in rows("faces")? {
        let id = face.get("id")?.as_str()?;
        let owned: BTreeSet<_> = rows("loops")?
            .iter()
            .filter(|ring| ring.get("face").and_then(Value::as_str) == Some(id))
            .filter_map(|ring| ring.get("id").and_then(Value::as_str))
            .collect();
        let loops = face.get("loops")?;
        let named: BTreeSet<_> = match loops.get("kind")?.as_str()? {
            "unspecified" => loops
                .get("loops")?
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<_>>()?,
            "classified" => std::iter::once(loops.get("outer")?)
                .chain(loops.get("inner")?.as_array()?)
                .map(Value::as_str)
                .collect::<Option<_>>()?,
            _ => return None,
        };
        if owned.is_empty() || owned != named {
            return None;
        }
    }
    for ring in rows("loops")? {
        let id = ring.get("id")?.as_str()?;
        if ring.pointer("/boundary/kind")?.as_str()? != "ring" {
            return None;
        }
        let boundary = ring.pointer("/boundary/coedges")?.as_array()?;
        if boundary.len() < 3
            || rows("coedges")?
                .iter()
                .filter(|coedge| coedge.get("owner_loop").and_then(Value::as_str) == Some(id))
                .count()
                != boundary.len()
        {
            return None;
        }
        let mut ends = Vec::new();
        let mut seen = BTreeSet::new();
        for member in boundary {
            let coedge = coedges.get(member.as_str()?)?;
            if coedge.get("owner_loop")?.as_str()? != id {
                return None;
            }
            let edge_id = coedge.get("edge")?.as_str()?;
            if !seen.insert(edge_id) {
                return None;
            }
            let edge = edges.get(edge_id)?;
            ends.push((
                edge.pointer("/ends/start")?.as_str()?,
                edge.pointer("/ends/end")?.as_str()?,
            ));
        }
        let (start, end) = ends.first().copied()?;
        let closes = |start, mut at| {
            for (a, b) in ends.iter().skip(1) {
                if at == *a {
                    at = *b;
                } else if at == *b {
                    at = *a;
                } else {
                    return false;
                }
            }
            at == start
        };
        if !closes(start, end) && !closes(end, start) {
            return None;
        }
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in rows("points")? {
        for (index, key) in ["x", "y", "z"].iter().enumerate() {
            let value = point.get("position")?.get(key)?.as_f64()?;
            if !value.is_finite() {
                return None;
            }
            let lo = min.get_mut(index)?;
            *lo = lo.min(value);
            let hi = max.get_mut(index)?;
            *hi = hi.max(value);
        }
    }
    let center = [
        min.first()? * 0.5 + max.first()? * 0.5,
        min.get(1)? * 0.5 + max.get(1)? * 0.5,
        min.get(2)? * 0.5 + max.get(2)? * 0.5,
    ];
    Some(vec![crate::verify::StoredBody {
        lengths: Some([
            max.first()? - min.first()?,
            max.get(1)? - min.get(1)?,
            max.get(2)? - min.get(2)?,
        ]),
        center,
        exact: true,
        volume: None,
        faces: None,
    }])
}

/// Whether `feature`'s profile is a whole sketch that has more than one profile. cadmpeg
/// doesn't say which of them such a reference takes: a cut that took them all can remove
/// the body Fusion keeps. Onshape's whole sketch takes every region, so nothing is open where
/// its loops lie apart. With a loop inside another, its filter for inner loops decides, and the
/// reference does not state that.
fn whole_of_several(feature: &Value, ctx: &Context) -> bool {
    let Some(profile) = operation(feature).get("profile") else {
        return false;
    };
    let profile = profile::planar(profile);
    profile.get("kind").and_then(Value::as_str) == Some("sketch")
        && profile
            .get("value")
            .and_then(Value::as_str)
            .is_some_and(|sketch| {
                profile::profile_count(ctx, sketch) > 1
                    && !(feature
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.starts_with("onshape:"))
                        && profile::without_inner_loops(ctx, sketch))
            })
}

/// Why a feature that took the only body of its part can't stay unless the finished shape
/// confirms it.
fn only_body(feature: &Value) -> Option<&'static str> {
    match feature
        .pointer("/source_properties/only_body")
        .and_then(Value::as_str)?
    {
        "target" => Some(
            "its target body can't be identified, and the finished shape doesn't confirm that \
             it is the only body there is at this point",
        ),
        _ => Some(
            "it doesn't state which body it joins, and the finished shape doesn't confirm that \
             it starts a new one",
        ),
    }
}

/// Why a sweep whose turn along its path is assumed can't stay unless the finished shape
/// confirms it.
fn assumed_turn(feature: &Value) -> Option<&'static str> {
    (operation_kind(feature) == Some("sweep"))
        .then(|| {
            let definition = operation(feature);
            sweep::assumed_turn(feature, definition)
                .or_else(|| sweep::assumed_sense(feature, definition))
        })
        .flatten()
}

/// Whether `feature` is a flat sheet that states no side of its sketch for its thickness.
fn unsided_sheet(feature: &Value) -> bool {
    operation_kind(feature) == Some("sheet_metal_base_flange")
        && operation(feature).get("side").is_none_or(Value::is_null)
}

fn unsided_why(name: &str) -> String {
    format!(
        "feature \"{name}\": the file does not state on which side of its sketch the sheet lies, \
         and SolidCraft's check could not confirm the side"
    )
}

/// The bodies the source stores in the state right after `feature`: the centers of their
/// boxes, from `id:x,y,z;id:x,y,z` in its `body_centers`, each exact when its id is in
/// `body_centers_exact`. `None` when it has none, which is unknown, when an entry can't be
/// read, or when `body_centers_incomplete` names any body whose center rests on incomplete
/// edge evidence, even if that body has a center entry.
fn stored_body_centers(feature: &Value) -> Option<Vec<crate::verify::StoredBody>> {
    let property = |name: &str| {
        feature
            .pointer(&format!("/source_properties/{name}"))
            .and_then(Value::as_str)
    };
    if property("body_centers_incomplete")
        .is_some_and(|ids| ids.split(';').any(|id| !id.trim().is_empty()))
    {
        return None;
    }
    let exact: std::collections::BTreeSet<&str> = property("body_centers_exact")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect();
    let centers = property("body_centers")?
        .split(';')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let (id, point) = entry.rsplit_once(':')?;
            let point: Vec<f64> = point
                .split(',')
                .map(|value| value.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect::<Option<_>>()?;
            Some(crate::verify::StoredBody {
                lengths: None,
                center: <[f64; 3]>::try_from(point).ok()?,
                exact: exact.contains(id.trim()),
                volume: None,
                faces: None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!centers.is_empty()).then_some(centers)
}

/// Pair measures only with the stored B-rep at this feature, never final geometry.
fn stored_body_faces(feature: &Value, ctx: &Context, centers: &mut [crate::verify::StoredBody]) {
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    let (Some(source), Some(id)) = (ctx.source, feature.get("id").and_then(Value::as_str)) else {
        return;
    };
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let ir = &source.ir;
    if u64::try_from(ir.design.evaluations.len()).map_or(true, |n| n > limits.max_entities) {
        return;
    }
    let mut matches = ir.design.evaluations.iter().filter(|evaluation| {
        evaluation.content.is_some()
            && matches!(&evaluation.of, Evaluated::State(Position::After(Member::Feature(feature))) if feature.as_str() == id)
    });
    let Some(evaluation) = matches.next() else {
        return;
    };
    if matches.next().is_some() {
        return;
    }
    let Some(records) = ctx
        .states()
        .and_then(|states| states.records(evaluation.id.as_str()))
    else {
        return;
    };
    if [
        records.bodies.len(),
        records.regions.len(),
        records.shells.len(),
        records.faces.len(),
    ]
    .into_iter()
    .any(|n| u64::try_from(n).map_or(true, |n| n > limits.max_entities))
    {
        return;
    }
    // A complete captured single-body checkpoint has no legacy center string.
    // Its one body supplies the identity corresponding to the one proven center.
    let omits = OmittedBodies::of(&source.ir).hides(evaluation.scope.as_str(), &records);
    let captured_entry = match (records.bodies.as_slice(), centers.len()) {
        ([body], 1) if !omits => Some(format!("{}:", body.id.as_str())),
        _ => None,
    };
    let Some(entries) = feature
        .pointer("/source_properties/body_centers")
        .and_then(Value::as_str)
        .or(captured_entry.as_deref())
    else {
        return;
    };
    for (entry, center) in entries
        .split(';')
        .filter(|entry| !entry.is_empty())
        .zip(centers)
    {
        let Some((body, _)) = entry.rsplit_once(':') else {
            continue;
        };
        let body = body.trim();
        if records
            .bodies
            .iter()
            .filter(|row| row.id.as_str() == body)
            .count()
            != 1
        {
            continue;
        }
        let regions: std::collections::BTreeSet<_> = records
            .regions
            .iter()
            .filter(|row| row.body.as_str() == body)
            .map(|row| &row.id)
            .collect();
        let shells: std::collections::BTreeSet<_> = records
            .shells
            .iter()
            .filter(|row| regions.contains(&row.region))
            .map(|row| &row.id)
            .collect();
        center.faces = u64::try_from(
            records
                .faces
                .iter()
                .filter(|row| shells.contains(&row.shell))
                .count(),
        )
        .ok();
    }
}

/// Renames the parameters a sketch's equation curves name. `t` is the curve's own variable,
/// which hides a parameter of that name.
fn rename_equations(feature: &mut Map<String, Value>, renamed: &BTreeMap<String, String>) {
    let mut renamed = renamed.clone();
    renamed.remove("t");
    let Some(equations) = feature
        .get_mut("sketch")
        .and_then(|sketch| sketch.get_mut("equations"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for record in equations {
        // A curve in the degrees convention is saved inside a `degrees` record.
        let record = if record.get("degrees").is_some() {
            record.get_mut("degrees")
        } else {
            Some(record)
        };
        let Some(record) = record else {
            continue;
        };
        for key in ["x", "y", "start", "end"] {
            if let Some(Value::String(expr)) = record.get_mut(key) {
                *expr = params::rename_in(expr, &renamed);
            }
        }
    }
}

/// Whether a step makes one body of two.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joins {
    Stated,
    /// It can, and its row does not say whether it did.
    Unsaid,
    No,
}

/// Why the body a step selects by identity has no certain name.
#[derive(Clone, Copy)]
enum Unsure {
    /// Another body has its name too.
    Name,
    /// The identity is that of either of two bodies, which are joined later.
    Body,
}

impl Unsure {
    /// Why a step that selects the body is refused.
    fn selected(self) -> &'static str {
        match self {
            Unsure::Name => "its body name is not unique",
            Unsure::Body => {
                "it selects one of two bodies that are joined later, and which is not certain"
            }
        }
    }
}

impl History {
    /// The timeline marker to write: the rollback position when features of the history lie
    /// past it, `None` when the marker would sit at the end.
    pub(crate) fn timeline_marker(&self) -> Option<usize> {
        self.marker.filter(|marker| *marker < self.features.len())
    }

    /// The features the source's current body is built from: those before the rollback bar.
    pub(crate) fn live_features(&self) -> &[Value] {
        let end = self.timeline_marker().unwrap_or(self.features.len());
        self.features.get(..end).unwrap_or(&self.features)
    }

    /// Whether none of the features builds or changes a body: there are only sketches, datums
    /// and the like. A stored body's import counts as building one.
    pub(crate) fn builds_no_body(&self) -> bool {
        self.features.iter().all(keeps_bodies)
    }

    /// What the source features after this history's last body-building feature can do to its
    /// extent, when none of them can build beyond it: `Some(true)` when they only remove
    /// material, `Some(false)` when some round edges. `None` when a later feature may build,
    /// when nothing builds a body in this history, or when no feature follows.
    pub(crate) fn unreachable_prefix(&self) -> Option<bool> {
        let after = self.growth_after()?;
        if after
            .iter()
            .any(|g| matches!(g, Growth::Builds | Growth::Displaces))
            || after.iter().all(|g| *g == Growth::Inert)
        {
            return None;
        }
        Some(!after.contains(&Growth::Rounds))
    }

    /// Whether the final shape can still refute this history though a later feature may build:
    /// all of them are known to leave earlier bodies in place, so some of each kept body's
    /// surroundings must still be there. It can never confirm the history.
    pub(crate) fn refutable_prefix(&self) -> bool {
        self.growth_after().is_some_and(|after| {
            after.contains(&Growth::Builds) && !after.contains(&Growth::Displaces)
        })
    }

    /// What the source features after this history's last body-building feature do.
    fn growth_after(&self) -> Option<&[Growth]> {
        let last = self
            .live_features()
            .iter()
            .filter(|feature| feature.get("type").and_then(Value::as_str) != Some("sketch"))
            .filter_map(|feature| self.sources.get(&feature.get("id")?.as_u64()?))
            .max()
            .copied()?;
        self.growth.get(last.checked_add(1)?..)
    }

    /// What the features written for source row `row` do to the bodies before them, in a word for
    /// a message, when they join, cut or intersect.
    pub(crate) fn boolean_of(&self, row: usize) -> Option<&'static str> {
        self.features.iter().rev().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            if self.sources.get(&id) != Some(&row) {
                return None;
            }
            match (
                feature.get("type").and_then(Value::as_str)?,
                feature.get("operation").and_then(Value::as_str),
            ) {
                ("sketch", _) => None,
                ("hole", _) => Some("hole"),
                (_, Some("join")) => Some("join"),
                (_, Some("cut")) => Some("cut"),
                (_, Some("intersect")) => Some("intersection"),
                _ => None,
            }
        })
    }

    /// Where the source stores the bodies at the point this history ends, when its last
    /// feature that isn't a sketch says. An earlier feature's count can't speak for a later one.
    pub(crate) fn stored_bodies_at_end(&self) -> Option<&[crate::verify::StoredBody]> {
        let last = self
            .live_features()
            .iter()
            .rev()
            .find(|feature| feature.get("type").and_then(Value::as_str) != Some("sketch"))?;
        self.stored_bodies
            .get(&last.get("id").and_then(Value::as_u64)?)
            .map(Vec::as_slice)
    }

    /// The source row of the first kept offset of whole cylinders that `confirmed` lacks, and
    /// why it cannot stay.
    pub(crate) fn first_offset_cylinder(
        &self,
        confirmed: &BTreeSet<usize>,
    ) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let row = *self.sources.get(&id)?;
            if confirmed.contains(&row) || !self.offset_cylinders.contains(&id) {
                return None;
            }
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            let why = format!(
                "feature \"{name}\": which way its offset moves the cylindrical faces could not \
                 be confirmed against the source's stored bodies, so it is not written yet"
            );
            Some((row, why))
        })
    }

    /// The source row of the first kept split whose plane cuts its body beyond the splitting
    /// faces, where no body stored after it can show that, and why it cannot stay. Where one
    /// can, at the split or at a later kept step, the comparison with it decides. `confirmed`:
    /// see [`Self::first_unconfirmed`].
    pub(crate) fn first_split_beyond_tool(
        &self,
        confirmed: &BTreeSet<usize>,
    ) -> Option<(usize, String)> {
        if self.splits_beyond_tool.is_empty()
            || self
                .stored_bodies_at_end()
                .is_some_and(|stored| !stored.is_empty())
        {
            return None;
        }
        let steps = stored_states::steps(self);
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let row = *self.sources.get(&id)?;
            let made = self.splits_beyond_tool.get(&id)?;
            let settled = confirmed.range(row..).next().is_some()
                || steps.iter().any(|(_, later)| {
                    *later >= row
                        && self
                            .stored_states
                            .get(later)
                            .is_some_and(|stored| crate::verify::states::can_differ(stored, made))
                });
            if settled {
                return None;
            }
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            let why = format!(
                "feature \"{name}\": its splitting face ends before part of the body that the \
                 face's plane crosses. SolidCraft splits by the whole plane, so it would cut that \
                 part too; splitting a body only as far as a face reaches is not supported yet"
            );
            Some((row, why))
        })
    }

    /// `why` nothing decided on this history, with the bodies its steps cannot end with.
    pub(crate) fn with_shortage(&self, why: String) -> String {
        match &self.short_of_bodies {
            Some(short) => format!("{why}; {short}"),
            None => why,
        }
    }

    /// The source row of the first kept feature that may fill a hole of its sketch, and why it
    /// is refused. `proven`: the rows after which the source's stored bodies agree with the
    /// replay in number, volume and face count.
    pub(crate) fn first_unproven_holes(&self, proven: &BTreeSet<usize>) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let row = *self.sources.get(&id)?;
            let why = if self.holes_unknown.contains(&id) {
                "its sketch doesn't say which of its loops are holes"
            } else if self.overlap_unknown.contains(&id) {
                profile::OVERLAPPING
            } else if self.wall_sides_unknown.contains(&id) {
                "the source doesn't say which side of each boundary its thin wall takes \
                 around a hole"
            } else {
                return None;
            };
            if proven.contains(&row) {
                return None;
            }
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            Some((
                row,
                format!("feature \"{name}\": {why}, and nothing stored proves the result"),
            ))
        })
    }

    /// The source features of the patterns whose copies nothing proves. `proven`: the rows
    /// after which the source's stored bodies agree with the replay in number, volume and face
    /// count.
    pub(crate) fn unproven_copies(&self, proven: &BTreeSet<usize>) -> Vec<String> {
        self.copies_unknown
            .iter()
            .filter(|(id, _)| {
                self.sources
                    .get(id)
                    .is_some_and(|row| !proven.contains(row))
            })
            .map(|(_, feature)| feature.clone())
            .collect()
    }

    /// The source row of the first kept feature whose selection needs confirmation,
    /// and why it cannot stay unconfirmed. The bodies after the rows in `confirmed` were
    /// themselves found to match the source's.
    pub(crate) fn first_unconfirmed(&self, confirmed: &BTreeSet<usize>) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            if self
                .sources
                .get(&id)
                .is_some_and(|row| confirmed.contains(row))
            {
                return None;
            }
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            let assumed = self.only_bodies.get(&id).or_else(|| self.assumed.get(&id));
            let why = if let Some(why) = assumed {
                format!("feature \"{name}\": {why}")
            } else if self.unconfirmed.contains(&id) {
                format!(
                    "feature \"{name}\": its profile is the whole of a sketch with several \
                     profiles, and SolidCraft's check could not confirm which it takes"
                )
            } else if self.unsided.contains_key(&id) {
                unsided_why(name)
            } else {
                let kind = self.measured.get(&id)?;
                format!(
                    "feature \"{name}\": its {kind} was inferred by measurement, and \
                     the complete replay does not match the source"
                )
            };
            Some((*self.sources.get(&id)?, why))
        })
    }

    /// Whether a feature of the source row `row` is still written.
    pub(crate) fn keeps(&self, row: usize) -> bool {
        self.features.iter().any(|feature| {
            let id = feature.get("id").and_then(Value::as_u64);
            id.and_then(|id| self.sources.get(&id)) == Some(&row)
        })
    }

    /// The source row of the first kept feature written on an assumption, and why it cannot stay
    /// without a check. `confirmed`: see [`Self::first_unconfirmed`].
    pub(crate) fn first_assumed(&self, confirmed: &BTreeSet<usize>) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let why = self.assumed.get(&id)?;
            let source = *self.sources.get(&id)?;
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            (!confirmed.contains(&source)).then(|| (source, format!("feature \"{name}\": {why}")))
        })
    }

    /// The source row of the first kept feature whose sense of turning is assumed, and why it
    /// cannot stay unless its mirror image was ruled out.
    pub(crate) fn first_assumed_sense(&self) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let why = self.assumed.get(&id)?;
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            (*why == sweep::ASSUMED_SENSE)
                .then(|| self.sources.get(&id))
                .flatten()
                .map(|source| (*source, format!("feature \"{name}\": {why}")))
        })
    }

    /// Marks the sense of the twist of the feature `id` as assumed.
    #[cfg(test)]
    pub(crate) fn assume_sense(&mut self, id: u64) {
        self.unconfirmed.insert(id);
        self.assumed.insert(id, sweep::ASSUMED_SENSE);
    }

    /// Whether the section and the path of every sweep whose sense of turning is assumed are
    /// sketches as the source has them: not drawn for the sweep, moved, or changed by a later step.
    pub(crate) fn twists_read_sketches(&self) -> bool {
        let read = |sweep: &Value, key: &str| {
            sweep.get(key).and_then(Value::as_u64).is_some_and(|id| {
                self.sketch_sources.contains_key(&id)
                    && !self.moved_sketches.contains(&id)
                    && !self.consumed.values().flatten().any(|edit| {
                        edit.feature == id && matches!(edit.key.as_str(), "sketch" | "plane")
                    })
            })
        };
        self.features
            .iter()
            .filter(|feature| {
                feature
                    .get("id")
                    .and_then(Value::as_u64)
                    .and_then(|id| self.assumed.get(&id))
                    == Some(&sweep::ASSUMED_SENSE)
            })
            .all(|sweep| read(sweep, "sketch") && read(sweep, "path_sketch"))
    }

    /// This history with every twist whose sense is assumed turned the other way, or `None`
    /// when it has none.
    pub(crate) fn opposite_twists(&self) -> Option<Self> {
        self.first_assumed_sense()?;
        let mut other = self.clone();
        let mut turned = false;
        for feature in &mut other.features {
            let assumed = feature
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| self.assumed.get(&id));
            if assumed != Some(&sweep::ASSUMED_SENSE) {
                continue;
            }
            if let Some(Value::String(twist)) = feature.get_mut("twist") {
                *twist = sweep::opposite(twist);
                turned = true;
            }
        }
        turned.then_some(other)
    }

    /// The source row of the first kept flat sheet whose side the replayed bodies do not
    /// prove, and why it cannot stay.
    pub(crate) fn first_unproven_side(
        &self,
        replayed: Option<&[crate::verify::Placed]>,
    ) -> Option<(usize, String)> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let thickness = *self.unsided.get(&id)?;
            if self.side_proven(id, thickness, replayed) {
                return None;
            }
            let name = feature.get("name").and_then(Value::as_str).unwrap_or("?");
            Some((*self.sources.get(&id)?, unsided_why(name)))
        })
    }

    /// A sheet on the wrong side is the same sheet moved by its thickness, so only its place
    /// tells the sides apart; a box center compared within the usual tolerance does not. The
    /// side is proven when the sheet is the one feature that shapes a body, the source stores
    /// that body's own box, and every limit of the replayed box is within half a thickness of
    /// the stored one (a move by the thickness shifts some limit by more than that). Anything
    /// unknown proves nothing.
    fn side_proven(
        &self,
        id: u64,
        thickness: f64,
        replayed: Option<&[crate::verify::Placed]>,
    ) -> bool {
        let alone = self.live_features().iter().all(|feature| {
            feature.get("id").and_then(Value::as_u64) == Some(id)
                || feature.get("suppressed").and_then(Value::as_bool) == Some(true)
                || keeps_bodies(feature)
        });
        let (Some([stored]), Some([built])) = (self.stored_bodies_at_end(), replayed) else {
            return false;
        };
        let (true, Some(lengths), Some(center), Some(built_lengths)) =
            (stored.exact, stored.lengths, built.center, built.lengths)
        else {
            return false;
        };
        let slack = thickness / 2.0;
        alone
            && stored
                .center
                .iter()
                .zip(lengths)
                .zip(center.iter().zip(built_lengths))
                .all(|((a, a_length), (b, b_length))| {
                    ((a - a_length / 2.0) - (b - b_length / 2.0)).abs() < slack
                        && ((a + a_length / 2.0) - (b + b_length / 2.0)).abs() < slack
                })
    }

    /// Takes out every feature of the source rows `dropped`, but not their sketches.
    pub(crate) fn drop_rows(&mut self, dropped: &BTreeSet<usize>) {
        let sources = &self.sources;
        self.features.retain(|feature| {
            feature.get("type").and_then(Value::as_str) == Some("sketch")
                || feature
                    .get("id")
                    .and_then(Value::as_u64)
                    .and_then(|id| sources.get(&id))
                    .is_none_or(|row| !dropped.contains(row))
        });
    }

    /// The source row of the first kept thread whose resize nothing but a comparison can
    /// confirm, and none did. `confirmed`: see [`Self::first_unconfirmed`].
    pub(crate) fn first_input_resize(&self, confirmed: &BTreeSet<usize>) -> Option<usize> {
        self.features.iter().find_map(|feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            let source = *self.sources.get(&id)?;
            (self.input_resizes.contains(&id) && !confirmed.contains(&source)).then_some(source)
        })
    }

    /// Source features that became SolidCraft features, but those that only re-apply to a base
    /// body already holding their result.
    pub(crate) fn rebuilt(&self) -> usize {
        self.mapped
            .saturating_sub(self.not_needed)
            .saturating_sub(self.reapplied)
    }

    /// Source features that need one: all active ones but those that need no feature.
    pub(crate) fn needing(&self) -> usize {
        self.total.saturating_sub(self.not_needed)
    }
}

/// Looks and explicit names for bodies carried by an Import, independent of feature history.
pub(crate) fn imported(
    model: &Model,
    step: &str,
    report: &mut Report,
    name_all: bool,
) -> Result<History, dutchman_core::Error> {
    // A STEP input goes to SolidCraft as its own text, whose names and looks the model's
    // appearance bindings do not describe.
    if model.source_step.is_some() {
        return Ok(History::default());
    }
    imported_restated(model, step, report, name_all)
}

/// Like [`imported`], for a part whose `step` was restated from its geometry (an assembly
/// part, whatever text it was read from): the model's own bindings and colors describe it.
pub(crate) fn imported_restated(
    model: &Model,
    step: &str,
    report: &mut Report,
    name_all: bool,
) -> Result<History, dutchman_core::Error> {
    if !name_all
        && model.ir.model.appearance_bindings.is_empty()
        && !model
            .ir
            .geometry
            .bodies
            .iter()
            .any(|body| body.visible == Some(false))
    {
        return Ok(History::default());
    }
    let mut wire = dutchman_core::ir_wire::shapes_to_value(&model.ir)
        .map_err(|err| dutchman_core::Error::Encode(format!("cannot map appearances: {err}")))?;
    body_names::settle(&mut wire);
    let mut ctx = Context::new(wire.get("model").unwrap_or(&Value::Null))
        .with_geometry(wire.get("geometry").unwrap_or(&Value::Null));
    ctx.reading_only = Some(wire::IMPORT_ARENAS);
    ctx.set_source(model);
    let ids: Vec<_> = model
        .ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.as_str())
        .collect();
    let names = faces::import_names(&mut ctx, &ids, Some(step));
    let face_looks = faces::looks(&mut ctx, report);
    let (hidden_bodies, _) = hidden_bodies(&ctx, &Default::default());
    // SolidCraft hides a body by its name: one the import gives no name of its own stays shown.
    let shown = model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| {
            body.visible == Some(false)
                && !matches!(body.kind, cadmpeg_ir::topology::BodyKind::Wire)
                && !ctx.unwritten_bodies.contains(body.id.as_str())
                && !ctx
                    .named_bodies
                    .iter()
                    .any(|(id, name)| id == body.id.as_str() && hidden_bodies.contains(name))
        })
        .count();
    if shown > 0 {
        report.push_coded(
            Severity::Degraded,
            model.source_file.as_deref().unwrap_or(&model.name),
            crate::CODE_BODY_SHOWN,
            format!(
                "{} hidden and could not be told apart by name in the import: hide {} by hand",
                crate::count(
                    shown,
                    "body is shown that the source keeps",
                    "bodies are shown that the source keeps"
                ),
                if shown == 1 { "it" } else { "them" },
            ),
        );
    }
    Ok(History {
        features: if names.is_empty() {
            Vec::new()
        } else {
            vec![serde_json::json!({"body_names": names})]
        },
        looks: ctx.looks,
        face_looks,
        hidden_bodies,
        default_bodies: ctx.default_bodies,
        ..History::default()
    })
}

/// The source's name for a body that a split divides. The extrude that made the body has no
/// output to name it by, since the split changes it, and calls it "Body N".
#[derive(Clone, Debug)]
pub(crate) struct SplitName {
    /// The SolidCraft feature of the split.
    feature: u64,
    made: String,
    given: String,
}

/// What one source feature becomes.
enum Mapped {
    /// SolidCraft needs no feature for it (a principal datum plane).
    Nothing,
    /// This SolidCraft feature.
    Feature(Value),
    /// Written with an earlier feature (an attached plate's bend, a closed corner), and why.
    Consumed(&'static str),
}

impl History {
    /// Whether the history holds the stored shape of a Combine tool. Only a replay that matches
    /// the original shows that the shape stands in place, so no other history with one is shown.
    pub(crate) fn imports_a_tool(&self) -> bool {
        self.features
            .iter()
            .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
            .any(|id| self.tool_imports.contains(&id))
    }

    /// Names inferred from a STEP default select looks, but must not override
    /// the import's existing naming behavior or its automatic body numbering.
    pub(crate) fn preserve_import_names(&mut self) {
        for feature in &mut self.features {
            if feature
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind != "import")
            {
                continue;
            }
            let defaults = feature
                .get("body_names")
                .and_then(Value::as_array)
                .is_some_and(|names| {
                    !names.is_empty()
                        && names.iter().all(|name| {
                            name.as_str()
                                .is_some_and(|name| self.default_bodies.contains_key(name))
                        })
                });
            if defaults {
                if let Some(fields) = feature.as_object_mut() {
                    fields.remove("body_names");
                }
            }
        }
    }

    /// Keep a multi-root original distinct from the editable prefix's body names.
    pub(crate) fn namespace_import_bodies(&mut self, document: &str) {
        // An Import trims the names it is given, so no name may start with white space.
        let rename = |name: &str| format!("{document} ({name})").trim_start().to_owned();
        for feature in &mut self.features {
            if let Some(names) = feature.get_mut("body_names").and_then(Value::as_array_mut) {
                for name in names {
                    if let Some(old) = name.as_str() {
                        *name = Value::String(rename(old));
                    }
                }
            }
        }
        self.looks = std::mem::take(&mut self.looks)
            .into_iter()
            .map(|(name, look)| (rename(&name), look))
            .collect();
        for name in &mut self.hidden_bodies {
            *name = rename(name);
        }
        for face in &mut self.face_looks {
            if let Some(name) = face.get_mut("body") {
                if let Some(old) = name.as_str() {
                    *name = Value::String(rename(old));
                }
            }
        }
        // The new names are explicit; they must not be removed as STEP defaults.
        self.default_bodies.clear();
    }

    pub(crate) fn import_body_names(&self) -> Option<&Value> {
        self.features.first()?.get("body_names").filter(|names| {
            names.as_array().is_some_and(|names| {
                names.iter().all(|name| {
                    name.as_str()
                        .is_some_and(|name| !self.default_bodies.contains_key(name))
                })
            })
        })
    }

    /// Moves the history into component `component` of a design whose features so far end
    /// before id `offset + 1`: every id and sketch reference shifts by `offset`, and each
    /// parameter whose name is in `taken` is renamed (prefixed with `prefix`) everywhere it is
    /// used. The names it ends up with are added to `taken`.
    pub(crate) fn relocate(
        &mut self,
        offset: u64,
        component: u64,
        prefix: &str,
        taken: &mut std::collections::BTreeSet<String>,
    ) {
        self.relocate_sharing(offset, component, prefix, taken, BTreeMap::new());
    }

    /// [`Self::relocate`], where each parameter named by a key of `shared` is one already written
    /// under that key's value: it is dropped here, and what names it follows the one written.
    pub(crate) fn relocate_sharing(
        &mut self,
        offset: u64,
        component: u64,
        prefix: &str,
        taken: &mut std::collections::BTreeSet<String>,
        shared: BTreeMap<String, String>,
    ) {
        self.params.retain(|param| {
            param
                .get("name")
                .and_then(Value::as_str)
                .is_none_or(|name| !shared.contains_key(name))
        });
        self.moved_sketches = std::mem::take(&mut self.moved_sketches)
            .into_iter()
            .filter_map(|id| id.checked_add(offset))
            .collect();
        self.sketch_sources = std::mem::take(&mut self.sketch_sources)
            .into_iter()
            .filter_map(|(id, source)| Some((id.checked_add(offset)?, source)))
            .collect();
        self.frames = std::mem::take(&mut self.frames)
            .into_iter()
            .filter_map(|(id, frame)| Some((id.checked_add(offset)?, frame)))
            .collect();
        let mut renamed = shared;
        // Driven dimensions publish names of their own beside the parameters'.
        let measured = pattern::measured_names(&self.features);
        let names = self
            .params
            .iter()
            .filter_map(|param| param.get("name").and_then(Value::as_str))
            .chain(measured.iter().map(String::as_str));
        for name in names {
            let mut new = name.to_owned();
            let mut n = 1;
            while taken.contains(&new) {
                new = if n == 1 {
                    format!("{prefix}_{name}")
                } else {
                    format!("{prefix}_{name}_{n}")
                };
                n += 1;
            }
            taken.insert(new.clone());
            if new != name {
                renamed.insert(name.to_owned(), new);
            }
        }
        for param in &mut self.params {
            if let Some(fields) = param.as_object_mut() {
                if let Some(name) = fields.get("name").and_then(Value::as_str) {
                    let name = renamed
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| name.to_owned());
                    fields.insert("name".to_owned(), Value::String(name));
                }
                if let Some(expr) = fields.get("expr").and_then(Value::as_str) {
                    let expr = params::rename_in(expr, &renamed);
                    fields.insert("expr".to_owned(), Value::String(expr));
                }
            }
        }
        // A sheet rule whose thickness names a renamed parameter follows it, under a name of its
        // own: the parts of a design share rules by name.
        let mut rules = BTreeMap::new();
        for rule in &mut self.sheet_rules {
            let Some(fields) = rule.as_object_mut() else {
                continue;
            };
            let (Some(name), Some(thickness)) = (
                fields.get("name").and_then(Value::as_str),
                fields.get("thickness").and_then(Value::as_str),
            ) else {
                continue;
            };
            let new = params::rename_in(thickness, &renamed);
            if new == thickness {
                continue;
            }
            let own = name.replace(&format!("({thickness})"), &format!("({new})"));
            rules.insert(name.to_owned(), own.clone());
            fields.insert("name".to_owned(), Value::String(own));
            fields.insert("thickness".to_owned(), Value::String(new));
        }
        for feature in &mut self.features {
            order::shift_sketches(feature, offset);
            let Some(fields) = feature.as_object_mut() else {
                continue;
            };
            if let Some(own) = fields
                .get("rule")
                .and_then(Value::as_str)
                .and_then(|name| rules.get(name))
            {
                fields.insert("rule".to_owned(), Value::String(own.clone()));
            }
            // A path pattern may take its spacing from a measured name.
            if let Some(pattern) = fields.get_mut("pattern").and_then(Value::as_object_mut) {
                if let Some(expr) = pattern.get("spacing").and_then(Value::as_str) {
                    let expr = params::rename_in(expr, &renamed);
                    pattern.insert("spacing".to_owned(), Value::String(expr));
                }
            }
            if let Some(id) = fields.get("id").and_then(Value::as_u64) {
                fields.insert("id".to_owned(), Value::from(id.saturating_add(offset)));
            }
            fields.insert("component".to_owned(), Value::from(component));
            rename_equations(fields, &renamed);
            // Feature distances and angles that name a parameter follow its renaming.
            for (parent, key) in [
                ("extent", "distance"),
                ("extent", "distance2"),
                ("extent", "start_offset"),
                ("", "angle"),
                ("", "pitch"),
                ("", "turns"),
                ("", "height"),
                ("", "radius"),
                ("", "start_setback"),
                ("", "end_setback"),
            ] {
                let slot = if parent.is_empty() {
                    fields.get_mut(key)
                } else {
                    fields.get_mut(parent).and_then(|v| v.get_mut(key))
                };
                if let Some(slot) = slot {
                    if let Some(expr) = slot.as_str() {
                        *slot = Value::String(params::rename_in(expr, &renamed));
                    }
                }
            }
            for key in ["constraints", "wire_constraints"] {
                if let Some(constraints) = fields
                    .get_mut("sketch")
                    .and_then(|sketch| sketch.get_mut(key))
                    .and_then(Value::as_array_mut)
                {
                    for constraint in constraints {
                        for key in ["param", "driven_param"] {
                            let param = constraint.get(key).and_then(Value::as_str);
                            if let Some(new) = param.and_then(|p| renamed.get(p)).cloned() {
                                if let Some(fields) = constraint.as_object_mut() {
                                    fields.insert(key.to_owned(), Value::String(new));
                                }
                            }
                        }
                    }
                }
            }
        }
        for id in self.hidden.iter_mut().chain(self.shown.iter_mut()) {
            *id = id.saturating_add(offset);
        }
        self.next_id = self.next_id.saturating_add(offset);
    }

    /// The sketch features no feature of the history is built on, in timeline order: with a
    /// stopped history, those whose feature is part of the imported shape, and the ones kept
    /// for reference only.
    pub(crate) fn folded_sketches(&self) -> Vec<u64> {
        let used: BTreeSet<u64> = self.features.iter().flat_map(order::sketches).collect();
        self.features
            .iter()
            .filter(|feature| feature.get("type").and_then(Value::as_str) == Some("sketch"))
            .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
            .filter(|id| !used.contains(id))
            .collect()
    }

    /// The sketch features that should start hidden: those the source hides, those no
    /// feature of the history is built on (kept for reference only), and, for a program that
    /// hides absorbed sketches, those a feature is built on. A sketch the source states visible
    /// is never listed. The path of a pattern builds no shape of its own, so it does not count.
    pub(crate) fn hidden_sketches(&self) -> Vec<Value> {
        let used: BTreeSet<u64> = self
            .features
            .iter()
            .filter(|feature| feature.get("type").and_then(Value::as_str) != Some("pattern"))
            .flat_map(order::sketches)
            .collect();
        self.features
            .iter()
            .filter(|feature| feature.get("type").and_then(Value::as_str) == Some("sketch"))
            .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
            .filter(|id| !self.shown.contains(id))
            .filter(|id| !used.contains(id) || self.hidden.contains(id) || self.hides_absorbed)
            .map(Value::from)
            .collect()
    }

    /// Gives every body the name `rename` returns for its own, wherever the history states it.
    fn replace_body_names(&mut self, rename: impl Fn(&str) -> String) {
        self.map_body_names(&|name| Some(rename(name)));
    }

    /// Gives the bodies the splits in `named` divide the names the source has for them, now that
    /// those splits mapped. A name another body has by now is left alone.
    fn name_split_bodies(&mut self, named: Vec<SplitName>) {
        for split in named {
            let taken = self
                .features
                .iter()
                .filter_map(|feature| feature.get("body_names").and_then(Value::as_array))
                .flatten()
                .any(|name| name.as_str() == Some(split.given.as_str()));
            if !taken && self.holds(split.feature) {
                self.replace_body_name(&split.made, &split.given);
                self.split_names.push(split);
            }
        }
    }

    /// Takes the names of [`Self::name_split_bodies`] back for splits the history no longer
    /// holds, so a history cut before a split is what it is without one.
    fn unname_split_bodies(&mut self) {
        for split in std::mem::take(&mut self.split_names) {
            if self.holds(split.feature) {
                self.split_names.push(split);
            } else {
                self.replace_body_name(&split.given, &split.made);
            }
        }
    }

    /// Whether the history has the SolidCraft feature `id`.
    fn holds(&self, id: u64) -> bool {
        self.features
            .iter()
            .any(|feature| feature.get("id").and_then(Value::as_u64) == Some(id))
    }

    /// Every body name the history states: those its steps give, use, color or hide.
    fn known_bodies(&self) -> BTreeSet<String> {
        let given = self
            .features
            .iter()
            .filter_map(|feature| feature.get("body_names").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned);
        let used =
            self.features.iter().flat_map(order::references).filter_map(
                |reference| match reference {
                    order::Reference::Body(name) => Some(name.to_owned()),
                    _ => None,
                },
            );
        given
            .chain(used)
            .chain(self.looks.keys().cloned())
            .chain(self.hidden_bodies.iter().cloned())
            .chain(self.replayed_bodies.iter().flatten().cloned())
            .collect()
    }

    fn replace_body_name(&mut self, old: &str, new: &str) {
        self.replace_body_names(|name| if name == old { new } else { name }.to_owned());
    }

    /// Keeps CADIR's component disambiguation and STEP's numbered default names
    /// in separate allocation sets, updating features and looks together. Returns whether
    /// automatic cleanup names need another replay after renaming.
    pub(crate) fn rename_bodies(&mut self, label: &str, taken: &mut BodyNames) -> bool {
        // SolidCraft would rename a default that another body has. A step that names it needs
        // the new name stated; where none does, the name is left to SolidCraft.
        let named: BTreeSet<String> = self
            .features
            .iter()
            .flat_map(order::references)
            .filter_map(|reference| match reference {
                order::Reference::Body(name) => Some(name.to_owned()),
                _ => None,
            })
            .collect();
        let mut promoted = BTreeSet::new();
        self.default_bodies.retain(|name, base| {
            let taken_elsewhere = taken.imported.contains(base)
                || taken.explicit.contains(base)
                || taken.all.contains(base);
            let keep = !(named.contains(name) && taken_elsewhere);
            if !keep {
                promoted.insert(name.clone());
            }
            keep
        });
        let names: std::collections::BTreeSet<String> = self
            .features
            .iter()
            .filter_map(|feature| feature.get("body_names").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut renamed = BTreeMap::new();
        for name in names
            .iter()
            .filter(|name| !self.default_bodies.contains_key(*name))
        {
            let mut new = name.clone();
            let mut n = 2;
            while taken.explicit.contains(&new)
                || promoted.contains(name) && taken.all.contains(&new)
            {
                new = if n == 2 {
                    format!("{name} ({label})")
                } else {
                    format!("{name} ({label} {n})")
                };
                n += 1;
            }
            taken.explicit.insert(new.clone());
            if new != *name {
                renamed.insert(name.clone(), new);
            }
        }
        // Default names are allocated in import order, including multi-shape
        // products and repeated product names. They never change the explicit
        // allocator above, which did not previously see these imports.
        let mut seen = BTreeSet::new();
        for name in self
            .features
            .iter()
            .filter_map(|feature| feature.get("body_names").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .filter(|name| seen.insert(*name))
        {
            if let Some(base) = self.default_bodies.get(name) {
                let mut new = base.clone();
                let mut n = 2;
                while taken.all.contains(&new) {
                    new = format!("{base} ({n})");
                    n += 1;
                }
                taken.all.insert(new.clone());
                if new != name {
                    renamed.insert(name.to_owned(), new);
                }
            } else {
                taken
                    .all
                    .insert(renamed.get(name).map_or(name, String::as_str).to_owned());
            }
        }
        if renamed.is_empty() {
            self.preserve_import_names();
            return false;
        }
        // Automatic names depend on the explicit names already in the replay state.
        // Renaming an explicit body can change an automatic collision suffix, so those
        // cleanup operands must be measured again rather than textually renamed.
        let replay_cleanup = self
            .replayed_bodies
            .as_ref()
            .is_some_and(|bodies| bodies.iter().any(|name| !names.contains(name)));
        self.map_body_names(&|name| renamed.get(name).cloned());
        self.preserve_import_names();
        replay_cleanup
    }

    /// Gives each body `renamed` answers for its new name, everywhere the history names it.
    fn map_body_names(&mut self, renamed: &impl Fn(&str) -> Option<String>) {
        let rename = |name: &str| renamed(name).unwrap_or_else(|| name.to_owned());
        for feature in &mut self.features {
            for key in std::iter::once("body_names").chain(BODY_LISTS) {
                if let Some(names) = feature.get_mut(key).and_then(Value::as_array_mut) {
                    for name in names {
                        if let Some(old) = name.as_str() {
                            *name = Value::String(rename(old));
                        }
                    }
                }
            }
            for key in BODY_FIELDS {
                if let Some(value) = feature.get_mut(key) {
                    if let Some(old) = value.as_str() {
                        *value = Value::String(rename(old));
                    }
                }
            }
            // An emboss also names the body of the face it is on.
            if feature.get("type").and_then(Value::as_str) == Some("emboss") {
                if let Some(value) = feature.pointer_mut("/face/body") {
                    if let Some(old) = value.as_str() {
                        *value = Value::String(rename(old));
                    }
                }
            }
        }
        self.looks = std::mem::take(&mut self.looks)
            .into_iter()
            .map(|(name, look)| (rename(&name), look))
            .collect();
        for name in &mut self.hidden_bodies {
            *name = rename(name);
        }
        for name in self.replayed_bodies.iter_mut().flatten() {
            *name = rename(name);
        }
        for face in &mut self.face_looks {
            if let Some(fields) = face.as_object_mut() {
                if let Some(old) = fields.get("body").and_then(Value::as_str) {
                    let new = rename(old);
                    fields.insert("body".to_owned(), Value::String(new));
                }
            }
        }
        self.default_bodies = std::mem::take(&mut self.default_bodies)
            .into_iter()
            .map(|(name, base)| (rename(&name), base))
            .collect();
    }
}

/// Explicit CADIR names keep their existing component disambiguation; newly
/// matched default imports use the names previously allocated by SolidCraft.
#[derive(Default)]
pub(crate) struct BodyNames {
    /// The names of live imported bodies.
    imported: BTreeSet<String>,
    explicit: BTreeSet<String>,
    all: BTreeSet<String>,
}

impl BodyNames {
    /// Holds the name of a live body that an Import brings without stating it, numbered as
    /// SolidCraft numbers a repeat. A history written later must not state the same name:
    /// SolidCraft would rename its body, and its steps would act on the imported one.
    pub(crate) fn reserve(&mut self, base: &str) {
        let base = Some(base.trim())
            .filter(|base| !base.is_empty())
            .unwrap_or("Body");
        let mut name = base.to_owned();
        let mut n = 2;
        while self.explicit.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        self.imported.insert(name.clone());
        self.all.insert(name.clone());
        self.explicit.insert(name);
    }

    /// Records that a live Import states `name`.
    pub(crate) fn hold_imported(&mut self, name: &str) {
        self.imported.insert(name.to_owned());
    }

    /// Whether a body of the design already has `name`.
    pub(crate) fn holds(&self, name: &str) -> bool {
        self.explicit.contains(name) || self.all.contains(name)
    }

    pub(crate) fn add_defaults(&mut self, names: impl IntoIterator<Item = String>) {
        self.all.extend(names);
    }
}

impl FromIterator<String> for BodyNames {
    fn from_iter<T: IntoIterator<Item = String>>(iter: T) -> Self {
        let explicit: BTreeSet<_> = iter.into_iter().collect();
        Self {
            imported: BTreeSet::new(),
            all: explicit.clone(),
            explicit,
        }
    }
}

type RowIndex<'a> = OnceCell<HashMap<&'a str, &'a Value>>;
type ChildIndex<'a> = OnceCell<HashMap<&'a str, Vec<&'a Value>>>;

/// How a history uses the body a part copy starts from when only its linked file holds it.
#[derive(Clone, Copy)]
pub(crate) enum Linked<'a> {
    /// Nothing is checked, so the copy stays blocked.
    Planned,
    /// The body is imported. The history counts only once the whole rebuilt part matches the
    /// part the file stores.
    Trial,
    /// The body is not used, for this reason.
    Refused(&'a str),
}

/// The model and what has been mapped so far.
#[derive(Clone)]
pub(crate) struct Context<'a> {
    /// Source for guarded STEP restatement of stored feature bodies.
    source: Option<&'a Model>,
    source_parameters: std::rc::Rc<OnceCell<Vec<crate::source_params::DesignParameter>>>,
    states: Option<std::rc::Rc<dutchman_core::design_history::states::StateIndex<'a>>>,
    /// The order of the source's feature rows, projected once for all of its blends.
    blend_order: std::rc::Rc<OnceCell<dutchman_core::FeatureOrder>>,
    /// The stored state of the source that the last blend read.
    blend_states: std::rc::Rc<std::cell::RefCell<dutchman_core::BlendStates>>,
    /// The CADIR `model` object.
    model: &'a Value,
    /// Current topology, separate from the model records on CADIR v11.
    geometry: &'a Value,
    /// Typed v11 outputs paired by identity with model-history projections.
    design: &'a Value,
    /// The arenas `model` holds when it is a subset of the whole; reading another is a bug,
    /// which a debug build panics on.
    reading_only: Option<&'static [&'static str]>,
    /// Borrowed rows, indexed once on the first lookup in each arena. Geometry walks
    /// otherwise scan whole arenas for every edge, vertex and point they visit.
    rows: BTreeMap<&'a str, RowIndex<'a>>,
    children: BTreeMap<&'static str, ChildIndex<'a>>,
    target_version: crate::SolidCraftVersion,
    next_id: u64,
    /// SolidCraft parameter names by CADIR parameter id.
    params: BTreeMap<String, String>,
    /// Mapped sketches by CADIR sketch id.
    sketches: BTreeMap<String, sketch::Mapped>,
    /// See [`History::next_planes`].
    next_planes: BTreeMap<u64, ([f64; 3], [f64; 3])>,
    /// Where the dimensions of each mapped sketch put its points, by CADIR sketch id.
    coordinates: BTreeMap<String, Vec<[Option<chain::Coordinate>; 2]>>,
    /// Mapped 3D sketches by CADIR spatial sketch id.
    spatial: BTreeMap<String, spatial::Mapped>,
    /// See [`History::frozen_notes`].
    frozen_notes: BTreeMap<u64, (String, String)>,
    /// SolidCraft looks of the bodies the history makes, by body name.
    looks: BTreeMap<String, Value>,
    /// The timeline name each mapped source feature took, by CADIR feature id.
    feature_names: BTreeMap<String, String>,
    feature_ids: BTreeMap<String, u64>,
    /// Source features written as one sweep for each of their sketches.
    composite_sweeps: BTreeSet<String>,
    /// Whether a sweep of a SolidWorks part that turns its section becomes a step.
    builds_twists: bool,
    /// The fields that the step being mapped changed in earlier features.
    edits: Vec<Edit>,
    /// Source ids of bends written with their attached plate.
    consumed_bends: std::collections::BTreeSet<String>,
    /// All features making a composite pattern's instance set, including its seeds.
    pattern_features: BTreeMap<String, Vec<String>>,
    /// Source ids of hollow coils, each written as an outer coil and a cut along it.
    hollow_coils: BTreeSet<String>,
    pattern_replay_required: bool,
    topological_replay_required: bool,
    offset_cylinders: Vec<u64>,
    native_loft_replay_required: bool,
    /// See [`History::input_resizes`].
    input_resizes: BTreeSet<u64>,
    /// See [`History::splits_beyond_tool`].
    splits_beyond_tool: BTreeMap<u64, BTreeSet<String>>,
    /// The source bodies the history makes under their own names: (CADIR body id, name).
    named_bodies: Vec<(String, String)>,
    /// Body identities two bodies have until a later join, with the timeline ordinal of the
    /// step that made the second.
    shared_ids: Vec<(String, u64)>,
    /// The body a source step made, by its source ids, as the replay up to that step proves it
    /// ([`infer::made_alone`]).
    made_alone: BTreeMap<String, String>,
    /// The bodies written as imports that no later step has changed, by written name, with the
    /// records each was written from.
    imported: BTreeMap<String, std::rc::Rc<cadmpeg_ir::document::Topology>>,
    /// Names of the surface bodies the source hides. No later step takes a surface body, so
    /// they are not among `named_bodies`.
    hidden_surfaces: Vec<String>,
    /// [`History::surface_bodies`] as the steps map.
    surface_bodies: Vec<(u64, String)>,
    /// Ids of bodies an earlier step removed.
    removed_bodies: std::collections::BTreeSet<String>,
    /// Ids of bodies an earlier Combine used up as tools.
    combined_bodies: BTreeSet<String>,
    /// Ids in `named_bodies` that name, as a second id, a body another id already names: a
    /// captured history body registered beside the final body it becomes. An alias shares
    /// its body's name without making that name ambiguous.
    body_aliases: std::collections::BTreeSet<String>,
    /// Whether an earlier feature made a body the history could not name. Then the one
    /// named body is not necessarily the only body, so a single-body input state cannot be
    /// taken for it.
    unnamed_bodies: bool,
    /// The bodies of the steps whose solids stay unnamed, because nothing says which is which.
    untold_bodies: BTreeSet<String>,
    /// The source ids of those steps.
    untold_steps: Vec<String>,
    /// Bodies steps made together that a later Combine takes all at once.
    body_groups: Vec<body_groups::Group>,
    /// The names given to each of those groups, and the Combine that consumes it.
    group_names: Vec<body_groups::GroupNames>,
    /// The timeline ordinal of the first feature the rollback bar leaves out.
    rolled_back: Option<u64>,
    /// Mirrors whose copy goes without a name only because the target is too old to give it one.
    unnamed_mirror_copies: Vec<String>,
    /// The source names of split bodies whose extrude could only number them.
    split_names: Vec<SplitName>,
    /// Bodies an earlier feature makes that the final model leaves out, under their names:
    /// ((CADIR producing feature id, feature-local body id), name).
    generated_bodies: Vec<((String, String), String)>,
    /// Trial names that must be discarded unless the complete source body check passes.
    confirming_consumed_bodies: bool,
    /// The bodies part copies start from in their linked files, and how to use them.
    linked: Option<(&'a BTreeMap<String, dutchman_core::LinkedCopy>, Linked<'a>)>,
    default_bodies: BTreeMap<String, String>,
    /// Region of each explicitly named imported shape.
    imported_regions: BTreeMap<String, String>,
    /// Bodies proven to produce no solid/surface shape in the STEP restatement.
    unwritten_bodies: BTreeSet<String>,
    /// Resolved frames of earlier nonbuilding datum planes.
    planes: BTreeMap<String, datum::Frame>,
    /// Whether a feature that builds geometry has been mapped.
    builds: bool,
    /// The sheet thicknesses (mm) its sheet-metal features use, each with its rule's name.
    sheet_rules: Vec<sheet::SheetRule>,
    /// The dimensions of the edge flanges written so far, by SolidCraft feature id.
    sheet_flanges: BTreeMap<u64, sheet::FlangeSize>,
    /// Blends, sweep paths and face profiles waiting for SolidCraft's replay to prove them.
    blends: Vec<blend::Pending>,
    /// Terminal proofs acquire real feature/outcome indices only after mapping succeeds.
    terminal_faces: Vec<face_profile::Proof>,
    /// Features the feature being mapped needs before it (a sketch of a face's boundary).
    extra: Vec<Value>,
    /// Whether exactly one feature of the timeline builds geometry, so the final model's
    /// faces at its end are its own.
    sole_builder: bool,
    /// The blind new-body extrudes mapped so far, by CADIR feature id.
    swept: BTreeMap<String, produced::Swept>,
    /// Set by the feature being mapped: its profile region was not proven against the source.
    profile_unverified: bool,
    profile_exact: bool,
    cap_results: std::rc::Rc<cap::Results>,
    /// Set by the feature being mapped: its profile region disagrees with the source.
    profile_mismatch: bool,
    /// Set by the feature being mapped: it takes a whole sketch that may hold a hole nothing
    /// states.
    holes_unknown: bool,
    /// Set by the feature being mapped: it takes loops sharing area that its selection may not
    /// take whole.
    overlap_unknown: bool,
    /// Whether the caller compares the copies of the pattern being mapped with the original
    /// ([`infer::Host::copies`]).
    copies: infer::Copies,
    /// Set by the feature being mapped, to its source id: it is a pattern kept only where its
    /// copies are proven.
    copies_unknown: Option<String>,
    /// Whether that pattern is one the source rebuilds instance by instance (Adjust).
    copies_adjusted: bool,
    /// Set by the feature being mapped: its thin wall's side around a hole needs proof.
    wall_sides_unknown: bool,
    /// Whether the feature just mapped joins a body that has no name, so that its targets are
    /// left out ([`extrude::UNLISTED_TARGET`]).
    unlisted_target: bool,
    /// Set by the feature being mapped: no stored result proves its start at a face
    /// ([`extrude::UNPROVEN_START`]).
    start_unproven: bool,
    /// Set by the feature being mapped: its to-face or to-shape end was refused on one curved
    /// face, so its stored result may stand in for it.
    curved_end: bool,
    /// Source ids of later features that re-apply to a base body already holding their result.
    reapplied: BTreeSet<String>,
    /// Set by a base feature being mapped with its body as the design ends.
    final_body: bool,
    /// Set by the feature being mapped: a selection the source does not record was inferred.
    inferred: Option<dutchman_core::Inferred>,
    /// The selection's label when it was chosen by measuring every candidate.
    /// A final shape that differs suspects it first.
    measured: Option<&'static str>,
    /// What the design states about each feature with an operand that was not read, by feature
    /// id. Reported, and asked what the feature does to a body; never a step's operands.
    stated: BTreeMap<String, dutchman_core::design_history::StatedFeature>,
    /// Set by the feature being mapped: the source names only its sketch, and measuring found
    /// which of the sketch's profiles it takes, so it doesn't wait for the whole replay.
    profiles_measured: bool,
}

impl<'a> Context<'a> {
    /// The kind the design states for a feature whose row stayed `native` because an operand
    /// was not read.
    fn refused_kind(&self, feature: &Value) -> Option<&str> {
        let id = feature.get("id").and_then(Value::as_str)?;
        let stated = self.stated.get(id)?;
        (stated.reason.is_some() && operation_kind(feature) == Some("native"))
            .then_some(stated.kind.as_str())
    }

    /// Whether a refused feature's stated kind alone says it builds nothing.
    fn refused_reference(&self, feature: &Value) -> bool {
        matches!(
            self.refused_kind(feature),
            Some("sketch" | "spatial_sketch" | "datum")
        )
    }

    /// [`growth_of`], for a refused feature too when its stated kind alone settles it. An
    /// extrude or a sweep can add or remove material, so its effect stays unknown.
    fn growth_of(&self, feature: &Value) -> Growth {
        match growth_of(feature) {
            // The row of a refused sketch or datum names no operation that builds.
            Growth::Builds | Growth::Displaces if self.refused_reference(feature) => Growth::Inert,
            Growth::Builds | Growth::Displaces
                if matches!(self.refused_kind(feature), Some("fillet" | "chamfer")) =>
            {
                Growth::Rounds
            }
            growth => growth,
        }
    }

    fn set_source(&mut self, source: &'a Model) {
        self.source = Some(source);
        self.cap_results = Default::default();
        self.source_parameters = Default::default();
        self.blend_order = Default::default();
        self.blend_states = Default::default();
        self.states = Some(std::rc::Rc::new(
            dutchman_core::design_history::states::StateIndex::new(&source.ir),
        ));
    }

    /// How far, in millimeters, the source allows an end it stores of an edge to lie from its
    /// curve, up to what the edge proof takes.
    fn stored_slack(&self) -> f64 {
        self.source.map_or(0.0, |source| {
            source
                .ir
                .tolerances
                .linear
                .get()
                .min(crate::tolerances::EDGE_STORED_END_MM)
        })
    }

    fn states(&self) -> Option<&dutchman_core::design_history::states::StateIndex<'a>> {
        self.states.as_deref()
    }

    #[cfg(test)]
    fn testing(model: &'a Value) -> Self {
        Self::new(model).with_geometry(model)
    }

    fn new(model: &'a Value) -> Self {
        Context {
            source: None,
            source_parameters: Default::default(),
            states: None,
            blend_order: Default::default(),
            blend_states: Default::default(),
            model,
            geometry: &Value::Null,
            design: &Value::Null,
            reading_only: None,
            children: [("regions", OnceCell::new()), ("faces", OnceCell::new())]
                .into_iter()
                .collect(),
            rows: model
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, rows)| rows.is_array())
                .map(|(name, _)| (name.as_str(), OnceCell::new()))
                .collect(),
            target_version: crate::SolidCraftVersion::default(),
            next_id: 1,
            params: BTreeMap::new(),
            sketches: BTreeMap::new(),
            next_planes: BTreeMap::new(),
            coordinates: BTreeMap::new(),
            spatial: BTreeMap::new(),
            frozen_notes: BTreeMap::new(),
            looks: BTreeMap::new(),
            feature_names: BTreeMap::new(),
            feature_ids: BTreeMap::new(),
            composite_sweeps: BTreeSet::new(),
            builds_twists: false,
            edits: Vec::new(),
            consumed_bends: std::collections::BTreeSet::new(),
            pattern_features: BTreeMap::new(),
            hollow_coils: BTreeSet::new(),
            pattern_replay_required: false,
            topological_replay_required: false,
            offset_cylinders: Vec::new(),
            native_loft_replay_required: false,
            input_resizes: BTreeSet::new(),
            splits_beyond_tool: BTreeMap::new(),
            named_bodies: Vec::new(),
            shared_ids: Vec::new(),
            made_alone: BTreeMap::new(),
            imported: BTreeMap::new(),
            removed_bodies: std::collections::BTreeSet::new(),
            combined_bodies: BTreeSet::new(),
            body_aliases: std::collections::BTreeSet::new(),
            unnamed_bodies: false,
            untold_bodies: BTreeSet::new(),
            untold_steps: Vec::new(),
            body_groups: Vec::new(),
            group_names: Vec::new(),
            rolled_back: None,
            unnamed_mirror_copies: Vec::new(),
            split_names: Vec::new(),
            generated_bodies: Vec::new(),
            confirming_consumed_bodies: false,
            linked: None,
            default_bodies: BTreeMap::new(),
            imported_regions: BTreeMap::new(),
            unwritten_bodies: BTreeSet::new(),
            planes: BTreeMap::new(),
            builds: false,
            hidden_surfaces: Vec::new(),
            surface_bodies: Vec::new(),
            sheet_rules: Vec::new(),
            sheet_flanges: BTreeMap::new(),
            blends: Vec::new(),
            terminal_faces: Vec::new(),
            extra: Vec::new(),
            sole_builder: false,
            swept: BTreeMap::new(),
            profile_unverified: false,
            profile_exact: false,
            cap_results: Default::default(),
            profile_mismatch: false,
            holes_unknown: false,
            overlap_unknown: false,
            copies: infer::Copies::default(),
            copies_unknown: None,
            copies_adjusted: false,
            wall_sides_unknown: false,
            unlisted_target: false,
            start_unproven: false,
            curved_end: false,
            reapplied: BTreeSet::new(),
            final_body: false,
            inferred: None,
            stated: BTreeMap::new(),
            measured: None,
            profiles_measured: false,
        }
    }

    /// The timeline name `feature` keeps: its own, numbered when an earlier feature has it,
    /// since SolidCraft refers to features by name.
    fn unique_name<'b>(
        &self,
        feature: &Value,
        preceding: impl Iterator<Item = &'b Value> + Clone,
    ) -> String {
        let base = feature
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Feature")
            .to_owned();
        let taken = |name: &str| {
            self.feature_names.values().any(|known| known == name)
                || preceding
                    .clone()
                    .any(|feature| feature.get("name").and_then(Value::as_str) == Some(name))
        };
        numbered_name(&base, taken)
    }

    fn with_geometry(mut self, geometry: &'a Value) -> Self {
        self.geometry = geometry;
        self.rows.extend(
            geometry
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, rows)| rows.is_array())
                .map(|(name, _)| (name.as_str(), OnceCell::new())),
        );
        self
    }

    /// Unordered topology children, indexed from their authoritative parent pointers.
    fn children(&self, arena: &str, parent: &str, id: &str) -> &[&'a Value] {
        let Some(index) = self.children.get(arena) else {
            return &[];
        };
        let rows = index.get_or_init(|| {
            let mut rows: HashMap<&str, Vec<&Value>> = HashMap::new();
            for row in self.arena(arena) {
                if let Some(parent) = row.get(parent).and_then(Value::as_str) {
                    rows.entry(parent).or_default().push(row);
                }
            }
            rows
        });
        rows.get(id).map_or(&[], Vec::as_slice)
    }

    /// Whether a body name other than `id`'s own names another body: ids that only alias
    /// one body under its name do not.
    fn body_name_shared(&self, id: &str, name: &str) -> bool {
        !self.body_aliases.contains(id)
            && self.named_bodies.iter().any(|(other, known)| {
                other != id && known == name && !self.body_aliases.contains(other)
            })
    }

    /// The stored input states of `feature`, without those a selection of it pins.
    fn implicit_input_states(&self, feature: &Value) -> impl Iterator<Item = &'a Value> {
        let id = feature.get("id").cloned();
        self.arena("feature_input_topologies")
            .iter()
            .filter(move |state| {
                id.is_some()
                    && state.get("input_of") == id.as_ref()
                    && state.get("selection_at").is_none()
            })
    }

    /// Whether the step in `row` can make one body of two. The places are those the mappers
    /// read a step's Boolean from; the thin walls of an extrude say it in their design record.
    fn joins(&self, row: &Value) -> Joins {
        let operation = operation(row);
        let thin = self
            .design
            .get("features")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|record| record.get("id").is_some() && record.get("id") == row.get("id"))
            .and_then(|record| {
                record.pointer("/definition/operation/value/output/boolean/op/kind")
            });
        let said: Vec<&str> = [
            "/op",
            "/shape/op",
            "/result/operation",
            "/output/boolean/op/kind",
            "/operation",
        ]
        .iter()
        .filter_map(|at| operation.pointer(at))
        .chain(thin)
        .filter_map(Value::as_str)
        .collect();
        if said.contains(&"join") {
            return Joins::Stated;
        }
        if said.contains(&"unresolved") {
            return Joins::Unsaid;
        }
        let unsaid = match operation_kind(row) {
            // A pattern repeats joins, or merges a mirrored body, without saying so.
            Some("pattern" | "knit_surface" | "sew_bodies" | "sheet_metal_bend") => true,
            Some("filled_surface") => {
                operation.get("merge_result").and_then(Value::as_bool) != Some(false)
            }
            Some("boundary_fill") => operation.get("operation").is_none(),
            Some("thicken") => operation.get("result").is_none(),
            // What a step the source does not name did to its bodies is not known.
            Some("native" | "unresolved") | None => true,
            _ => false,
        };
        if unsaid {
            Joins::Unsaid
        } else {
            Joins::No
        }
    }

    /// Whether the body identity `id`, as `source` selects it, can mean either of two bodies:
    /// after the second is made and before a join has made one of them.
    fn either_of_two(&self, id: &str, source: &Value) -> bool {
        let ordinal = |row: &Value| row.get("ordinal").and_then(Value::as_u64);
        let until = ordinal(source);
        self.shared_ids.iter().any(|(shared, made)| {
            if shared != id || until.is_some_and(|until| until <= *made) {
                return false;
            }
            let Some(until) = until else {
                return true;
            };
            // A join of one of the two with something else outputs the identity too, while
            // they are still apart, so it is certain only past the last join that does.
            let mut stated = false;
            let mut apart = false;
            for row in self.arena("features") {
                let Some(at) = ordinal(row).filter(|at| at > made) else {
                    continue;
                };
                if row.get("suppressed").and_then(Value::as_bool) == Some(true)
                    || !row
                        .get("outputs")
                        .and_then(Value::as_array)
                        .is_some_and(|outputs| outputs.iter().any(|out| out.as_str() == Some(id)))
                {
                    continue;
                }
                let joins = self.joins(row);
                stated |= joins == Joins::Stated;
                apart |= joins != Joins::No && at >= until;
            }
            !stated || apart
        })
    }

    /// The name of the body with the identity `id` as `source`, a step, selects it, or why it
    /// could be another body's. None when no earlier step named it. Every step that finds the
    /// body it works on by identity asks this, so that none leaves a question out.
    fn body_at(&self, id: &str, source: &Value) -> Option<Result<&str, Unsure>> {
        let (_, name) = self.named_bodies.iter().find(|(known, _)| known == id)?;
        Some(if self.body_name_shared(id, name) {
            Err(Unsure::Name)
        } else if self.either_of_two(id, source) {
            Err(Unsure::Body)
        } else {
            Ok(name)
        })
    }

    /// Whether a body the history makes already has this name.
    fn body_name_taken(&self, name: &str) -> bool {
        self.named_bodies
            .iter()
            .map(|(_, known)| known)
            .chain(self.generated_bodies.iter().map(|(_, known)| known))
            // A group's names stay its own after its bodies are consumed.
            .chain(
                self.group_names
                    .iter()
                    .flat_map(body_groups::GroupNames::names),
            )
            .any(|known| known == name)
    }

    /// Whether an earlier feature made a body that no name is bound to.
    fn unnamed(&self) -> bool {
        self.unnamed_bodies || !self.body_groups.is_empty()
    }

    /// A feature's output in current geometry, or its own uniquely bound history state.
    fn output_body(&self, feature: &Value, id: &str) -> Option<Value> {
        if let Some(body) = self.row("bodies", id) {
            return Some(body.clone());
        }
        if !crate::VersionGate::ScopedBodies.supported(self.target_version) {
            return None;
        }
        let producer = feature.get("id")?.as_str()?;
        let made = self.states()?.made_by(producer);
        // Naming a consumed result requires the producer's sole stored body.
        // Matching one identity must not discard competing captured results.
        if made.len() != 1 {
            return None;
        }
        let mut bodies = made
            .iter()
            .filter(|body| body.id == id || body.state_of.as_deref() == Some(id));
        let nest = bodies.next()?;
        if bodies.next().is_some() {
            return None;
        }
        let records = self.states()?.topology(nest)?;
        let body = records
            .bodies
            .iter()
            .find(|body| body.id.as_str() == nest.id)?;
        serde_json::to_value(body).ok()
    }

    /// A row of a CADIR arena by id.
    fn row(&self, arena: &str, id: &str) -> Option<&'a Value> {
        let rows = self.rows.get(arena)?.get_or_init(|| {
            let mut rows = HashMap::new();
            for row in self.arena(arena) {
                if let Some(id) = row.get("id").and_then(Value::as_str) {
                    // Match the original scan's first row when ids repeat.
                    rows.entry(id).or_insert(row);
                }
            }
            rows
        });
        rows.get(id).copied()
    }

    /// The SolidCraft expression of the one parameter `feature` owns for the source kind
    /// `kind` (`AlongDistance`, `AlongAngle`) whose magnitude is `magnitude` (mm or radians):
    /// the parameter's name, inside `abs()` when the source signs it, since the feature
    /// carries its direction separately. `None` when no parameter, or several, match.
    fn owned_parameter(&self, feature: &Value, kind: &str, magnitude: f64) -> Option<String> {
        let owner = feature.get("id").and_then(Value::as_str)?;
        let value = |row: &Value| row.pointer("/value/value").and_then(Value::as_f64);
        let mut found = self.arena("parameters").iter().filter(|row| {
            row.get("owner").and_then(Value::as_str) == Some(owner)
                && row
                    .pointer("/properties/source_kind")
                    .and_then(Value::as_str)
                    == Some(kind)
                && value(row)
                    .is_some_and(|v| (v.abs() - magnitude).abs() <= 1e-6 * magnitude.max(1.0))
        });
        let row = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let name = self.params.get(row.get("id").and_then(Value::as_str)?)?;
        Some(if value(row)? < 0.0 {
            format!("abs({name})")
        } else {
            name.clone()
        })
    }

    /// The SolidCraft expression for `value` (mm), a signed length that the source binds
    /// to the parameter named `name`, or to its opposite when `negated`. `None` when the
    /// history does not write that parameter, or its value disagrees.
    fn signed_parameter(&self, name: &str, value: f64, negated: bool) -> Option<String> {
        let tolerance = 1e-6 * value.abs().max(1.0);
        let mut found = None;
        for row in self.parameters_of_source()? {
            if row.name != name {
                continue;
            }
            let Some(crate::source_params::ParameterValue::Length(held)) = row.value.as_ref()
            else {
                continue;
            };
            let Some(written) = self.params.get(row.id.as_str()) else {
                continue;
            };
            let held = if negated { -held.get() } else { held.get() };
            if (held - value).abs() > tolerance {
                continue;
            }
            let expression = if negated {
                format!("-{written}")
            } else {
                written.clone()
            };
            if found.replace(expression).is_some() {
                return None;
            }
        }
        found
    }

    /// The SolidCraft name of the parameter the projected feature binds (its source property
    /// `bound_parameter`, the parameters' source names joined by `, `) that holds `magnitude`
    /// (mm or radians) as its own value. The name is inside `abs()` when the source signs it.
    /// `None` when no bound parameter, or several, hold that value.
    fn bound_parameter(&self, feature: &Value, magnitude: f64) -> Option<String> {
        let names = feature
            .pointer("/source_properties/bound_parameter")?
            .as_str()?;
        let mut found = None;
        let parameters = self.parameters_of_source()?;
        for name in names.split(", ") {
            for row in parameters {
                if row.name != name {
                    continue;
                }
                let value = match row.value.as_ref()? {
                    crate::source_params::ParameterValue::Length(value)
                    | crate::source_params::ParameterValue::Angle(value) => value.get(),
                    _ => continue,
                };
                if (value.abs() - magnitude).abs() > 1e-6 * magnitude.max(1.0) {
                    continue;
                }
                let name = self.params.get(row.id.as_str())?;
                let expression = if value < 0.0 {
                    format!("abs({name})")
                } else {
                    name.clone()
                };
                if found.replace(expression).is_some() {
                    return None;
                }
            }
        }
        found
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// The name of the sheet rule of `thickness` mm, made the first time it is asked for.
    fn sheet_rule(&mut self, thickness: f64) -> String {
        self.sheet_rule_of(thickness, None, None)
    }

    /// The parameters of the source, read once.
    fn parameters_of_source(&self) -> Option<&[crate::source_params::DesignParameter]> {
        let model = self.source?;
        Some(
            self.source_parameters
                .get_or_init(|| crate::source_params::of(model)),
        )
    }

    /// A source parameter of `name` as a length in mm, when the source gives it one.
    fn source_length(&self, name: &str) -> Option<f64> {
        for parameter in self.parameters_of_source()? {
            if parameter.name == name {
                return match parameter.value.as_ref() {
                    Some(crate::source_params::ParameterValue::Length(length)) => {
                        Some(length.get())
                    }
                    _ => None,
                };
            }
        }
        None
    }

    /// The name of the sheet rule of `thickness` mm with the given bend radius and K-factor
    /// (SolidCraft's defaults where `None`), made the first time it is asked for.
    fn sheet_rule_of(
        &mut self,
        thickness: f64,
        radius: Option<f64>,
        k_factor: Option<f64>,
    ) -> String {
        let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            _ => false,
        };
        let relief_width = self.source_length("BendReliefWidth");
        let gap = self.source_length("GapSize");
        if let Some(known) = self.sheet_rules.iter().find(|known| {
            known.thickness_expression.is_none()
                && known.relief_depth.is_none()
                && (known.thickness - thickness).abs() < 1e-9
                && same(known.radius, radius)
                && same(known.k_factor, k_factor)
                && same(known.relief_width, relief_width)
                && same(known.gap, gap)
        }) {
            return known.name.clone();
        }
        let mut name = format!("Sheet {thickness} mm");
        if let Some(radius) = radius {
            name.push_str(&format!(" R{radius}"));
        }
        if let Some(k_factor) = k_factor {
            name.push_str(&format!(" K{k_factor}"));
        }
        self.add_sheet_rule(sheet::SheetRule {
            thickness,
            thickness_expression: None,
            radius,
            k_factor,
            relief_width,
            relief_depth: None,
            gap,
            tear_corner: false,
            corner_relief: None,
            name,
            wanted: None,
        })
    }

    /// Adds `rule` and returns its name: its own, or a numbered one where another rule already
    /// has that name with other values. SolidCraft finds a rule by its name alone. A rule that
    /// is already there is not added again.
    fn add_sheet_rule(&mut self, mut rule: sheet::SheetRule) -> String {
        let known: Vec<Value> = self
            .sheet_rules
            .iter()
            .map(sheet::SheetRule::value)
            .collect();
        let (name, new) = sheet::free_rule_name(&rule.value(), &known);
        if new {
            if name != rule.name {
                rule.wanted = Some(std::mem::replace(&mut rule.name, name.clone()));
            }
            self.sheet_rules.push(rule);
        }
        name
    }

    /// A sampled topology row with every list in place.
    fn whole<'v>(&self, row: &'v Value) -> std::borrow::Cow<'v, Value> {
        dutchman_core::state_parts::whole(self.model, row)
    }

    /// The rows of a CADIR arena.
    fn arena(&self, name: &str) -> &'a [Value] {
        debug_assert!(
            self.reading_only
                .is_none_or(|arenas| arenas.contains(&name)),
            "arena {name:?} is read from a model that holds only {:?}",
            self.reading_only,
        );
        let home = if cadmpeg_ir::document::ArenaName::parse(name)
            .is_some_and(|arena| arena.home() == cadmpeg_ir::document::ArenaHome::Geometry)
        {
            self.geometry
        } else {
            self.model
        };
        home.get(name)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }
}

/// Why a step of an assembly's part that lies past the part's rollback bar is suppressed.
pub(crate) const PAST_END: &str =
    "the source ends this part before this step; it is written suppressed";

/// The history as far as it maps, and what became of each feature.
#[derive(Clone)]
pub(crate) struct Mapping {
    pub(crate) notes: Report,
    /// The replayable history, or why there is none.
    pub(crate) result: Result<History, String>,
    /// Each source feature's status, in timeline order. Every feature is looked at, also after
    /// one that does not map, so a caller can show everything that stands in the way.
    pub(crate) features: Vec<FeatureOutcome>,
    /// Mapped, resolved sketches retained even when the history cannot replay.
    pub(crate) references: History,
    keep_sketches: bool,
    /// Notes about 3D sketches that are then not written, still to be taken out of a report.
    withdrawn: Vec<(String, String)>,
}

impl Mapping {
    /// Suppresses the features past the source's rollback bar, for a part of an assembly. An
    /// assembly's design has one timeline for all parts, so its marker can't end one of them.
    /// Done before the part is checked, so that the check sees what is written.
    ///
    /// Such a step is in the design and rebuilds when it is unsuppressed, but nothing compares
    /// it, so it counts neither as rebuilt nor as lost.
    pub(crate) fn switch_off_past_end(&mut self) {
        let Ok(history) = &mut self.result else {
            return;
        };
        let Some(marker) = history.timeline_marker() else {
            return;
        };
        let sources = &history.sources;
        for feature in history.features.iter_mut().skip(marker) {
            // A sketch kept without a step of its own has no row that could say it is off.
            let has_row = feature
                .get("id")
                .and_then(Value::as_u64)
                .is_some_and(|id| sources.contains_key(&id));
            if !has_row {
                continue;
            }
            if let Some(fields) = feature.as_object_mut() {
                fields.insert("suppressed".to_owned(), Value::Bool(true));
            }
        }
        history.switched_off = true;
        let end = history.end_row.unwrap_or(self.features.len());
        // A sketch past the bar that an earlier step uses was moved before that step
        // ([`History::order`]), so it is live although its row lies past the bar.
        let rows = |features: &[Value]| -> BTreeSet<usize> {
            features
                .iter()
                .filter_map(|feature| history.sources.get(&feature.get("id")?.as_u64()?))
                .copied()
                .collect()
        };
        let (live, off) = history.features.split_at(marker);
        let (live, off) = (rows(live), rows(off));
        for (index, row) in self.features.iter_mut().enumerate().skip(end) {
            let is_live = live.contains(&index) && !off.contains(&index);
            if row.status == FeatureStatus::Mapped && !is_live {
                row.status = FeatureStatus::NotNeeded;
                row.reason = Some(PAST_END.to_owned());
            }
        }
        recount(history, &self.features);
    }

    /// Takes out of `report` what was said about sketches that are not written after all.
    pub(crate) fn withdraw_notes(&mut self, report: &mut Report) {
        // A history can also be given up after its sketches were chosen. Then none is written,
        // unless they are kept for reference.
        if self.result.is_err() && !self.keep_sketches {
            let notes = std::mem::take(&mut self.references.frozen_notes);
            self.withdrawn.extend(notes.into_values());
        }
        let stopped = self.result.is_err();
        for (row, subject, detail) in std::mem::take(&mut self.references.frozen_losses) {
            let Some(outcome) = self.features.get_mut(row) else {
                continue;
            };
            if stopped && outcome.status == FeatureStatus::Frozen {
                outcome.status = FeatureStatus::Blocked;
            }
            if outcome.status == FeatureStatus::Frozen {
                self.references.frozen_losses.push((row, subject, detail));
            } else {
                self.withdrawn.push((subject, detail));
            }
        }
        for (subject, detail) in self.withdrawn.drain(..) {
            report.withdraw(&subject, &detail);
        }
    }
}

/// The names of the features in `written` that are parts of the same source step as `mapped`:
/// the other half of a split extrude or of a hole to both sides, and the earlier bends of an
/// attached contour flange. A later pattern repeats them all.
fn other_parts<'a>(mapped: &Value, written: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let family = mapped.get("type").and_then(Value::as_str);
    if !matches!(family, Some("extrude" | "hole" | "sheet_flange")) {
        return Vec::new();
    }
    written
        .filter(|part| part.get("type").and_then(Value::as_str) == family)
        .filter_map(|part| part.get("name")?.as_str().map(str::to_owned))
        .collect()
}

/// An empty mapped sketch is a retained placeholder, not evidence of source geometry.
fn empty_sketch_reason(mapped: &Value) -> Option<String> {
    if mapped.get("type").and_then(Value::as_str) != Some("sketch") {
        return None;
    }
    let points_empty = mapped
        .pointer("/sketch/points")
        .and_then(Value::as_array)
        .is_some_and(|points| {
            points
                .iter()
                .all(|point| point.get("id").and_then(Value::as_str) == Some("origin"))
        });
    let curves_empty = mapped
        .pointer("/sketch/curves")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty);
    let text_empty = mapped
        .pointer("/sketch/links")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    // A 3D sketch keeps its curves and points as wires, not in these lists.
    let wires_empty = mapped
        .pointer("/sketch/wires")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    let empty = points_empty && curves_empty && text_empty && wires_empty;
    empty.then(|| "Empty sketch placeholder: cadmpeg supplied no drawable sketch geometry; the decoded model does not identify whether this sketch was empty in the source or its curves were not read yet".to_owned())
}

/// Helper decisions remain useful even when other features flatten the history.
pub(crate) fn helper_notes(report: &Report) -> Report {
    let mut kept = Report::default();
    for loss in report.losses().iter().filter(|loss| {
        loss.severity == Severity::Info
            && (loss.detail.starts_with("helper not converted:")
                || (loss.subject == "history"
                    && loss.detail.contains(": Empty sketch placeholder:")))
    }) {
        kept.push_at(
            loss.stage,
            loss.severity,
            loss.subject.clone(),
            loss.detail.clone(),
        );
    }
    kept
}

/// `why`, a step's refusal, checked against SolidCraft 0.69 when the target is older: the step is
/// mapped once more for 0.69 on a copy of the state, and nothing of that mapping is written.
fn older_reason(feature: &Value, ctx: &Context, preceding: &[Value], why: String) -> String {
    if ctx.target_version >= crate::SolidCraftVersion::V0_69_0 {
        return why;
    }
    let mut newer = ctx.clone();
    newer.target_version = crate::SolidCraftVersion::V0_69_0;
    newer.extra.clear();
    let mut preceding = preceding.to_vec();
    let mapped = map_feature(feature, &mut newer, &mut Report::default(), &mut preceding);
    release_reason(why, mapped.map(|_| ()))
}

/// The reason an older target gives, from its own refusal `why` and what 0.69 makes of the step.
/// 0.69 is named only where it maps the step; a refusal that promised it for a step 0.69 can't
/// map either gives way to that release's reason.
fn release_reason(why: String, newer: Result<(), String>) -> String {
    match newer {
        Ok(()) if !why.contains("SolidCraft 0.") => format!(
            "{why}; Dutchman can write this step for SolidCraft 0.69 or newer, where it is checked against the original"
        ),
        Err(reason) if why.contains("SolidCraft 0.69") => reason,
        _ => why,
    }
}

/// Maps the model's history, or says why it cannot be replayed. Losses of a history that is
/// written go to `report`.
pub(crate) fn map(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
) -> Mapping {
    map_with_sketches(model, report, target_version, true)
}

pub(crate) fn map_with_sketches(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
) -> Mapping {
    map_with_profile_check(
        model,
        report,
        target_version,
        keep_sketches,
        &mut infer::Unmeasured,
        None,
    )
}

/// Mapping with a host check for otherwise unresolved sketch-selection candidates.
/// Planning has no check and retains the original profile refusal. `progress` hears of
/// each timeline feature as mapping reaches it.
pub(crate) fn map_with_profile_check(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    check: &mut infer::Check<'_>,
    progress: Option<&dutchman_core::Progress<'_>>,
) -> Mapping {
    map_with_source_profile_check(
        model,
        report,
        target_version,
        keep_sketches,
        check,
        progress,
        &[],
        Linked::Planned,
    )
}

/// Decode losses are read-only evidence, separate from the history losses being written.
/// `linked` says how to use the bodies of linked files.
#[allow(clippy::too_many_arguments)]
pub(crate) fn map_with_source_profile_check(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    check: &mut infer::Check<'_>,
    progress: Option<&dutchman_core::Progress<'_>>,
    source_losses: &[dutchman_core::Loss],
    linked: Linked<'_>,
) -> Mapping {
    map_checked_until(
        model,
        report,
        target_version,
        keep_sketches,
        check,
        progress,
        source_losses,
        None,
        linked,
    )
}

pub(crate) fn map_until(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    source_losses: &[dutchman_core::Loss],
    deadline: Option<dutchman_core::time::Instant>,
    compares_copies: &dyn Fn() -> bool,
) -> Mapping {
    map_checked_until(
        model,
        report,
        target_version,
        keep_sketches,
        &mut infer::Planned(compares_copies),
        None,
        source_losses,
        deadline,
        Linked::Planned,
    )
}

#[allow(clippy::too_many_arguments)]
fn map_checked_until(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    check: &mut infer::Check<'_>,
    progress: Option<&dutchman_core::Progress<'_>>,
    source_losses: &[dutchman_core::Loss],
    deadline: Option<dutchman_core::time::Instant>,
    linked: Linked<'_>,
) -> Mapping {
    let mut features_out = Vec::new();
    let mut references = History::default();
    let mut notes = Report::default();
    let mut result = map_into(
        model,
        &mut notes,
        &mut features_out,
        &mut references,
        target_version,
        keep_sketches,
        false,
        false,
        linked,
        check,
        progress,
        source_losses,
        deadline,
    );
    // A missing consumed identity may be tried only in an isolated complete replay.
    // Failed, unavailable or partial checks leave the original mapping and its blocker.
    if crate::VersionGate::ScopedBodies.supported(target_version)
        && result.as_ref().is_ok_and(|history| {
            history.stop.as_deref().is_some_and(|why| {
                why.contains("it selects a body that an earlier feature has not named")
            })
        })
    {
        let mut trial_notes = Report::default();
        let mut trial_features = Vec::new();
        let mut trial_references = History::default();
        let trial = map_into(
            model,
            &mut trial_notes,
            &mut trial_features,
            &mut trial_references,
            target_version,
            keep_sketches,
            true,
            false,
            linked,
            check,
            progress,
            source_losses,
            deadline,
        );
        if trial.as_ref().is_ok_and(|history| {
            history.stop.is_none()
                && matches!(
                    check.fit(history, None, true, false),
                    infer::Fit::Matches(_)
                )
        }) {
            result = trial;
            notes = trial_notes;
            features_out = trial_features;
            references = trial_references;
            notes.push(
                Severity::Info,
                "history",
                "The source body check confirmed the consumed tool bodies",
            );
        }
    }
    // A sole captured mirror result already has an identity, so it does not
    // enter the missing-identity trial above. Its consumed tool still receives
    // the same complete source check before we report it as confirmed.
    if target_version >= crate::SolidCraftVersion::V0_69_0
        && result.as_ref().is_ok_and(|history| {
            history.stop.is_none()
                && history.features.iter().any(|combine| {
                    combine.get("type").and_then(Value::as_str) == Some("combine")
                        && combine.get("keep_tools").and_then(Value::as_bool) == Some(false)
                        && combine
                            .get("tools")
                            .and_then(Value::as_array)
                            .is_some_and(|tools| {
                                history.features.iter().any(|mirror| {
                                    mirror.get("type").and_then(Value::as_str) == Some("mirror")
                                        && mirror
                                            .get("body_names")
                                            .and_then(Value::as_array)
                                            .is_some_and(|names| {
                                                !names.is_empty()
                                                    && names.iter().all(|name| tools.contains(name))
                                            })
                                })
                            })
                })
                && matches!(
                    check.fit(history, None, true, false),
                    infer::Fit::Matches(_)
                )
        })
        && !notes
            .losses()
            .iter()
            .any(|loss| loss.detail == "The source body check confirmed the consumed tool bodies")
    {
        notes.push(
            Severity::Info,
            "history",
            "The source body check confirmed the consumed tool bodies",
        );
    }
    // Older engines ignore explicit import body names. Keeping a linked-root
    // prefix beside that import would lose the namespace separating its bodies.
    if target_version < crate::SolidCraftVersion::V0_69_0
        && result
            .as_ref()
            .is_ok_and(|history| history.stop.is_some() && history.other_timelines)
    {
        result = Err("partial history with independent roots needs SolidCraft 0.69 or newer to preserve imported body names; the original geometry is retained".to_owned());
    }
    report.append(notes);
    let mut mapping = Mapping {
        notes: Report::default(),
        result,
        features: features_out,
        references,
        keep_sketches,
        withdrawn: Vec::new(),
    };
    discard_reference_sketches(&mut mapping);
    mapping.withdraw_notes(report);
    mapping
}

/// The ids of the source steps that are custom Onshape features: programmed by a user, so the
/// source gives no construction for them. Only the reader's own loss says so, and it names the
/// step. A name shared with a step that did not get that loss names none.
fn custom_features(model: &Model, losses: &[dutchman_core::Loss]) -> BTreeSet<String> {
    use cadmpeg_ir::design::feature::FeatureOperation;
    let mut said: BTreeMap<&str, usize> = BTreeMap::new();
    for loss in losses {
        if loss.code.as_deref() != Some("onshape/history.not-supported") {
            continue;
        }
        if let Some((name, _)) = loss
            .detail
            .strip_prefix("custom FeatureScript feature ")
            .and_then(|rest| rest.split_once(" is not supported yet"))
        {
            let times = said.entry(name).or_default();
            *times = times.saturating_add(1);
        }
    }
    if said.is_empty() {
        return BTreeSet::new();
    }
    let mut named: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for feature in &model.ir.design.features {
        let unread = matches!(
            feature.definition.operation,
            FeatureOperation::Native { .. } | FeatureOperation::Unresolved { .. }
        );
        // The reader names a step without a name by its Onshape id, the end of its own id.
        let id = feature.id.as_str();
        let name = feature
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| id.rsplit_once('#').map(|(_, own)| own));
        if let (true, Some(name)) = (unread, name) {
            named.entry(name).or_default().push(id);
        }
    }
    named
        .into_iter()
        .filter(|(name, ids)| said.get(name).is_some_and(|times| ids.len() <= *times))
        .flat_map(|(_, ids)| ids)
        .map(str::to_owned)
        .collect()
}

/// Whether the step that stops a history is a custom feature with a stored result to stand in
/// for it. Whether that result is a whole body is checked when it is written.
pub(crate) fn custom_freezable(
    model: &Model,
    features: &[FeatureOutcome],
    losses: &[dutchman_core::Loss],
) -> bool {
    let Some(id) = features
        .iter()
        .find(|row| row.status == FeatureStatus::Blocked)
        .and_then(|row| row.source_id.as_deref())
    else {
        return false;
    };
    if !custom_features(model, losses).contains(id) {
        return false;
    }
    let states = dutchman_core::design_history::states::StateIndex::new(&model.ir);
    states.stored_result(id).is_ok() || states.sole_addition(id).is_some()
}

/// The mapping with the first step that can't be rebuilt held as a frozen shape
/// ([`base::freeze`]), and every custom feature with a stored result ([`base::freeze_custom`]).
/// For a step that is no custom feature the caller keeps it only when every other step maps and
/// the complete replay matches the source.
#[allow(clippy::too_many_arguments)]
pub(crate) fn map_frozen(
    model: &Model,
    report: &mut Report,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    check: &mut infer::Check<'_>,
    progress: Option<&dutchman_core::Progress<'_>>,
    source_losses: &[dutchman_core::Loss],
) -> Mapping {
    let mut features = Vec::new();
    let mut references = History::default();
    let result = map_into(
        model,
        report,
        &mut features,
        &mut references,
        target_version,
        keep_sketches,
        false,
        true,
        // A frozen history does not check a linked body, so a part copy stays blocked.
        Linked::Planned,
        check,
        progress,
        source_losses,
        None,
    );
    let mut mapping = Mapping {
        notes: Report::default(),
        result,
        features,
        references,
        keep_sketches,
        withdrawn: Vec::new(),
    };
    order::settle(&mut mapping);
    discard_reference_sketches(&mut mapping);
    mapping
}

/// Whether a stopped history has a step the source stores a complete result for.
pub(crate) fn freezable(model: &Model, features: &[FeatureOutcome]) -> bool {
    let mut blocked = features
        .iter()
        .filter(|row| row.status == FeatureStatus::Blocked)
        .filter(|row| row.reason.as_deref() != Some(AFTER_BLOCKER))
        .filter_map(|row| row.source_id.as_deref())
        .peekable();
    if blocked.peek().is_none() {
        return false;
    }
    let states = dutchman_core::design_history::states::StateIndex::new(&model.ir);
    blocked.any(|id| states.sole_result(id).is_some())
}

/// Keep only sketches that the retained body-building history references, transitively.
fn discard_reference_sketches(mapping: &mut Mapping) {
    if mapping.keep_sketches {
        return;
    }
    mapping.references.features.clear();
    let Ok(history) = &mut mapping.result else {
        return;
    };
    let sketches: BTreeMap<u64, &Value> = history
        .features
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str) == Some("sketch"))
        .filter_map(|f| Some((f.get("id")?.as_u64()?, f)))
        .collect();
    let mut needed: BTreeSet<u64> = history
        .features
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str) != Some("sketch"))
        .flat_map(order::sketches)
        .collect();
    let mut pending: Vec<u64> = needed.iter().copied().collect();
    while let Some(id) = pending.pop() {
        if let Some(sketch) = sketches.get(&id) {
            pending.extend(order::sketches(sketch).filter(|id| needed.insert(*id)));
        }
    }
    let mut removed = Vec::new();
    let mut retained = Vec::new();
    for (index, feature) in std::mem::take(&mut history.features)
        .into_iter()
        .enumerate()
    {
        let id = feature.get("id").and_then(Value::as_u64);
        if feature.get("type").and_then(Value::as_str) == Some("sketch")
            && id.is_none_or(|id| !needed.contains(&id))
        {
            removed.push(index);
            mapping
                .withdrawn
                .extend(id.and_then(|id| history.frozen_notes.remove(&id)));
            if let Some(id) = id {
                mapping.references.frozen_notes.remove(&id);
            }
            if let Some(outcome) = id
                .and_then(|id| history.sources.get(&id))
                .and_then(|&row| mapping.features.get_mut(row))
            {
                outcome.status = FeatureStatus::LeftOut;
                outcome.reason = Some("reference sketch left out by choice".to_owned());
            }
        } else {
            retained.push(feature);
        }
    }
    history.features = retained;
    for blend in &mut history.blends {
        blend.feature = blend
            .feature
            .saturating_sub(removed.partition_point(|&index| index < blend.feature));
    }
    history.mapped = mapping
        .features
        .iter()
        .filter(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::NotNeeded))
        .count();
    history.not_needed = mapping
        .features
        .iter()
        .filter(|f| f.status == FeatureStatus::NotNeeded)
        .count();
    history.reapplied = mapping
        .features
        .iter()
        .filter(|f| f.status == FeatureStatus::Mapped && f.reapplied)
        .count();
    history.total = mapping
        .features
        .iter()
        .filter(|f| f.status != FeatureStatus::LeftOut)
        .count();
}

/// The reason cadmpeg gave when the design's timeline was in the file but its feature history
/// did not decode, in plain words; `None` when the decoder reported no such failure, so the
/// design really has no timeline.
fn undecoded_history(source_losses: &[dutchman_core::Loss]) -> Option<String> {
    let loss = source_losses.iter().find(|loss| {
        loss.code.as_deref().is_some_and(|code| {
            [
                "/design.intent-undecoded",
                "/feature.timeline-undecoded",
                "/design.primary-record-undecoded",
            ]
            .iter()
            .any(|suffix| code.ends_with(suffix))
        })
    })?;
    // The decoder's text ends with what failed, after the last ": ".
    let cause = loss
        .detail
        .rsplit_once(": ")
        .map_or(loss.detail.as_str(), |(_, cause)| cause)
        .trim()
        .trim_end_matches('.');
    let cause = cause.strip_prefix("F3D ").unwrap_or(cause);
    Some(format!(
        "the design's feature timeline is in the file, but cadmpeg could not decode it ({cause})"
    ))
}

/// Whether a mapped feature cuts from or intersects the bodies before it.
fn cuts_a_body(feature: &Value) -> bool {
    matches!(
        feature.get("operation").and_then(Value::as_str),
        Some("cut" | "intersect")
    ) && feature.get("type").and_then(Value::as_str) != Some("sketch")
}

/// Records what a source sketch row states about its display: hidden, shown, or nothing.
fn note_visibility(history: &mut History, source: &Value, id: u64) {
    match source.get("visible").and_then(Value::as_bool) {
        Some(false) => history.hidden.push(id),
        Some(true) => history.shown.push(id),
        None => {}
    }
}

/// Whether the source program hides a sketch a later feature absorbs, unless the user shows
/// it. Fusion keeps a per-sketch light bulb and Onshape states none, so they take only what the
/// file says.
fn hides_absorbed_sketches(model: &Model) -> bool {
    model
        .ir
        .source
        .as_ref()
        .is_some_and(|source| format_hides_absorbed_sketches(source.format()))
}

/// The registry formats of the programs that hide an absorbed sketch by default.
fn format_hides_absorbed_sketches(format: &str) -> bool {
    matches!(
        format,
        "sldprt" | "inventor" | "solidedge" | "fcstd" | "alibre" | "creo"
    )
}

/// The names of the bodies the history builds whose source body is hidden, once each, and those
/// left out because they are `unclear`: they may be another body, which the source shows.
fn hidden_bodies(ctx: &Context, unclear: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let visible = |id: &str| {
        ctx.row("bodies", id)
            .map(|row| row.get("visible").and_then(Value::as_bool) != Some(false))
    };
    let mut names = ctx.hidden_surfaces.clone();
    let mut shown = Vec::new();
    for (id, name) in &ctx.named_bodies {
        if visible(id) != Some(false) || names.contains(name) || shown.contains(name) {
            continue;
        }
        let stands_for_a_shown_one = ctx
            .named_bodies
            .iter()
            .any(|(other, known)| known == name && visible(other) == Some(true));
        if unclear.contains(name) || stands_for_a_shown_one {
            shown.push(name.clone());
        } else {
            names.push(name.clone());
        }
    }
    (names, shown)
}

/// Why a history held only in a CADIR v11 design layer is not rebuilt.
pub(crate) const DESIGN_ONLY_UNMAPPED: &str = "CADIR v11 design-only history is not mapped: the design layer's history was not projected into model history (the design-history entries of the report say why)";

/// The position, among `features` in timeline order, of the first feature the source's
/// rollback bar leaves out, from the design's ordered timeline or body container. `None` when no
/// timeline is rolled back, or the bar sits at the end or at a member that is no row of
/// `features`.
fn rollback_position(ctx: &Context, features: &[&Value]) -> Option<usize> {
    // A reader's own rows come without a design layer when they are a part of an assembly. The
    // rows after the bar say so themselves then.
    let Some(containers) = ctx
        .design
        .get("containers")
        .and_then(Value::as_array)
        .filter(|containers| !containers.is_empty())
    else {
        return features.iter().position(|feature| {
            feature
                .pointer("/source_properties/rolled_back")
                .and_then(Value::as_str)
                == Some("true")
        });
    };
    let ordered = |container: &Value| -> Option<Value> {
        (container.get("kind")?.as_str()? == "ordered").then(|| container.get("value").cloned())?
    };
    let ordered: Vec<Value> = containers.iter().filter_map(ordered).collect();
    fn by_id<'a>(ordered: &'a [Value], id: &str) -> Option<&'a Value> {
        ordered
            .iter()
            .find(|container| container.get("id").and_then(Value::as_str) == Some(id))
    }
    // The first feature a member stands for: itself, or the first one inside a container.
    fn first_feature(member: &Value, ordered: &[Value], depth: u8) -> Option<String> {
        let value = member.get("value")?.as_str()?;
        match member.get("kind")?.as_str()? {
            "feature" => Some(value.to_owned()),
            "container" if depth < 16 => by_id(ordered, value)?
                .get("members")?
                .as_array()?
                .iter()
                .find_map(|member| first_feature(member, ordered, depth + 1)),
            _ => None,
        }
    }
    // A bar ends the whole timeline, so a body only sets one when every step after it that builds
    // is the body's own. A body with nothing but sketches or datums after its end needs none:
    // they stay live and the shape is the same.
    let ends_all = |at: usize| {
        let mut building = features
            .iter()
            .skip(at)
            .filter(|feature| {
                builds_geometry(feature)
                    && kind(feature) != "sketch"
                    && operation_kind(feature) != Some("spatial_sketch")
            })
            .map(|feature| {
                feature
                    .pointer("/source_properties/rolled_back")
                    .and_then(Value::as_str)
                    == Some("true")
            })
            .peekable();
        building.peek().is_some() && building.all(|rolled_back| rolled_back)
    };
    ordered.iter().find_map(|container| {
        // A FreeCAD body is a timeline of its own: it ends at its Tip.
        let body = match container.get("kind")?.as_str()? {
            "timeline" => false,
            "body" => true,
            _ => return None,
        };
        let rollback = container.get("rollback")?;
        if rollback.get("kind")?.as_str()? != "before" {
            return None;
        }
        let id = first_feature(rollback.get("value")?, &ordered, 0)?;
        features
            .iter()
            .position(|feature| feature.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .filter(|at| !body || ends_all(*at))
    })
}

#[allow(clippy::too_many_arguments)]
fn map_into(
    model: &Model,
    report: &mut Report,
    out: &mut Vec<FeatureOutcome>,
    references: &mut History,
    target_version: crate::SolidCraftVersion,
    keep_sketches: bool,
    confirming_consumed_bodies: bool,
    freeze: bool,
    linked: Linked<'_>,
    check: &mut infer::Check<'_>,
    progress: Option<&dutchman_core::Progress<'_>>,
    source_losses: &[dutchman_core::Loss],
    deadline: Option<dutchman_core::time::Instant>,
) -> Result<History, String> {
    if deadline.is_some_and(|deadline| dutchman_core::time::Instant::now() >= deadline) {
        return Err("planning time budget reached".to_owned());
    }
    // One projection answers both whether the design layer projects a history and what it is.
    let projection = model.ir.take_history();
    projection.tell(report);
    let stated = projection.stated().clone();
    if crate::design_only_history(model) {
        return Err(DESIGN_ONLY_UNMAPPED.to_owned());
    }
    let mut document = dutchman_core::ir_wire::without_states(&model.ir, projection.into_rows())
        .map_err(|err| format!("cannot read the model: {err}"))?;
    check_version(&document)?;
    if let Some(fields) = document.as_object_mut() {
        // Their rows are in the model now, and nothing below reads them.
        for home in ["native", "process"] {
            fields.remove(home);
        }
    }
    leave_out_meshes(&mut document);
    // The rows as projected, before this mapper reshapes them. The Onshape reader's own rows
    // stand in their place in the view, so they are not these.
    let projected_order = model.ir.native.namespace("onshape").is_none().then(|| {
        let rows = document
            .pointer("/model/features")
            .and_then(Value::as_array);
        dutchman_core::FeatureOrder::from_rows(rows.map_or(&[], Vec::as_slice))
    });
    restore_sketch_feature_profiles(&mut document, &model.ir);
    body_names::settle(&mut document);
    let source_ir = &model.ir;
    if let Some(model) = document.get_mut("model") {
        blocks::expand(model);
    }
    crossing::state_nested_loops(&mut document);
    for name in crossing::restore_rectangles(&mut document, &model.ir) {
        report.push(
            Severity::Info,
            format!("sketch \"{name}\""),
            "the corners of its rectangle were read out of order; they are back in the order its \
             horizontal and vertical lines state",
        );
    }
    if let Some(model) = document.get_mut("model") {
        bind_captured_face_outputs(model, source_ir);
        prove_captured_transitions(model, source_ir);
        unchanged_end::prove(model, source_ir);
        profile::resolve_sketch_features(model, target_version);
    }
    let wire = document.get("model").unwrap_or(&Value::Null);
    let base_source = captured_base_source(model, wire);
    let (params, param_names) = params::map(model, report);
    references.params = params.clone();
    references.param_names = param_names.clone();
    let mut ctx =
        Context::new(wire).with_geometry(document.get("geometry").unwrap_or(&Value::Null));
    // Base imports use their explicit tool output; face-selection proofs continue
    // to read the original sampled input rows in `wire`.
    ctx.set_source(base_source.as_ref().unwrap_or(model));
    // A source with other stored states is another model, projected when a blend asks.
    if let (None, Some(order)) = (&base_source, projected_order) {
        ctx.blend_order = std::rc::Rc::new(OnceCell::from(order));
    }
    ctx.design = document.get("design").unwrap_or(&Value::Null);
    ctx.target_version = target_version;
    ctx.confirming_consumed_bodies = confirming_consumed_bodies;
    ctx.builds_twists = check.builds_twists();
    ctx.linked = Some((&model.linked_copies, linked));
    ctx.params = param_names;
    ctx.stated = stated;
    let modern_spatial = target_version >= crate::SolidCraftVersion::V0_44_0;
    let is_sketch = |feature: &Value| {
        kind(feature) == "sketch"
            || (modern_spatial && operation_kind(feature) == Some("spatial_sketch"))
    };
    let mut features: Vec<&Value> = ctx.arena("features").iter().collect();
    let no_timeline = features.is_empty();
    features.sort_by_key(|feature| feature.get("ordinal").and_then(Value::as_u64));
    // Suppressed features count too: a caller can suppress a suffix of the timeline (the
    // FreeCAD partial prefix does) while the final model still holds what that suffix built.
    ctx.sole_builder = features
        .iter()
        .filter(|feature| {
            let kind = kind(feature);
            !(is_sketch(feature)
                || construction_only(feature)
                || kind.starts_with("datum")
                || matches!(
                    kind.as_str(),
                    "tree_node" | "sheet_metal_rule" | "reference_image"
                )
                || is_assembly_feature(feature)
                || helpers::is_helper(feature)
                || ctx.refused_reference(feature))
        })
        .count()
        == 1;

    let mut history = History::default();
    let customs = custom_features(model, source_losses);
    // The source rows already reported as cut off by a custom feature's fixed body.
    let mut cut_off: BTreeSet<usize> = BTreeSet::new();
    let mut blocked: Option<String> = None;
    let mut blocked_at_sheet = false;
    // A history cut short on request (`--stop-at-feature`) still carries the finished design's
    // stored shape. No feature it keeps is the source's last, so none is checked against it:
    // the kept prefix stops there, and the rest is that stored shape.
    let cut = source_losses
        .iter()
        .any(|loss| loss.code.as_deref() == Some(dutchman_core::HISTORY_CUT));
    let rollback = rollback_position(&ctx, &features);
    // What the source's body holds is built by the features before the rollback bar; the ones
    // after it are mapped as history but never count as the last builder.
    let live = rollback.unwrap_or(features.len());
    ctx.rolled_back = rollback
        .and_then(|at| features.get(at))
        .and_then(|feature| feature.get("ordinal").and_then(Value::as_u64));
    let last_builder = features.iter().take(live).rposition(|feature| {
        !is_sketch(feature)
            && !ctx.refused_reference(feature)
            && builds_geometry(feature)
            && base::unheld(feature, &ctx).is_none()
    });
    let last_builder = last_builder.filter(|_| !cut);
    history.last_builder = last_builder;
    // Sketches the source keeps without a timeline row of their own (cadmpeg gives some only in
    // its sketch arena). One a feature uses is mapped just before that feature; the others are
    // added after the timeline, below.
    let bound: std::collections::BTreeSet<String> = ctx
        .arena("features")
        .iter()
        .filter_map(|feature| {
            operation(feature)
                .pointer("/sketch/sketch")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    // 3D sketches a `spatial_sketch` feature binds. Once a sketch with no stated plane was left
    // out, the others a feature uses are mapped just before it on targets that carry 3D sketches
    // as sketches; every other history keeps its output.
    let bound_spatial: std::collections::BTreeSet<String> = ctx
        .arena("features")
        .iter()
        .filter(|feature| operation_kind(feature) == Some("spatial_sketch"))
        .filter_map(|feature| {
            operation(feature)
                .get("sketch")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let mut unresolved_sketches = false;
    // What the stored geometry left out held, by identity, with the step that held it.
    let mut unheld: BTreeMap<String, String> = BTreeMap::new();
    let timeline = progress.map(|p| p.features(features.len() as u64));
    let growth: Vec<Growth> = features
        .iter()
        .enumerate()
        .map(|(position, feature)| {
            if position < live {
                ctx.growth_of(feature)
            } else {
                // Past the bar: it builds nothing in the body the source stores.
                Growth::Inert
            }
        })
        .collect();
    for (position, feature) in features.into_iter().enumerate() {
        if let Some(timeline) = &timeline {
            timeline.at(position as u64 + 1, name(feature));
        }
        if rollback == Some(position) {
            history.marker = Some(history.features.len());
            history.end_row = Some(out.len());
        }
        if deadline.is_some_and(|deadline| dutchman_core::time::Instant::now() >= deadline) {
            return Err("planning time budget reached".to_owned());
        }
        let blend_diagnostics = blend::diagnostics(feature, &ctx);
        let stated = feature
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| ctx.stated.get(id))
            .cloned();
        let outcome = |status, reason: Option<String>| FeatureOutcome {
            source_id: feature.get("id").and_then(Value::as_str).map(str::to_owned),
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: blend_diagnostics.clone(),
            output: Default::default(),
            name: name(feature).map(str::to_owned),
            kind: kind(feature),
            status,
            // Every row that did not become a target feature explains why.
            reason: reason
                .filter(|reason| !reason.trim().is_empty())
                .or_else(|| match status {
                    FeatureStatus::Mapped => None,
                    FeatureStatus::NotNeeded => {
                        Some("the target needs no feature for this source row".to_owned())
                    }
                    FeatureStatus::LeftOut => Some("this source feature was left out".to_owned()),
                    FeatureStatus::Blocked => {
                        Some("this source feature is not supported yet".to_owned())
                    }
                    FeatureStatus::Frozen => {
                        Some("this source feature is kept as a frozen shape".to_owned())
                    }
                }),
            ordinal: feature.get("ordinal").and_then(Value::as_u64),
            variant: variant(feature),
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: stated.clone().filter(|_| status == FeatureStatus::Blocked),
        };
        if source_losses.iter().any(|loss| {
            loss.code.as_deref() == Some("history/omitted-solid")
                && feature.get("id").and_then(Value::as_str) == Some(loss.subject.as_str())
        }) {
            let reason = "it makes a solid that is left out";
            refusal::report(feature, reason, report);
            out.push(outcome(FeatureStatus::Blocked, Some(reason.to_owned())));
            continue;
        }
        if feature.get("suppressed").and_then(Value::as_bool) == Some(true) {
            report.push(
                Severity::Info,
                describe(feature),
                "suppressed in the source; left out",
            );
            out.push(outcome(FeatureStatus::LeftOut, Some(SUPPRESSED.to_owned())));
            continue;
        }
        if feature
            .pointer("/source_properties/projected_from")
            .and_then(Value::as_str)
            == Some("design")
            && feature
                .pointer("/source_properties/skipped_opaque_fusion")
                .and_then(Value::as_str)
                == Some("true")
        {
            out.push(outcome(
                FeatureStatus::LeftOut,
                Some(
                    "an unidentified Fusion operation with no stored result was skipped".to_owned(),
                ),
            ));
            continue;
        }
        // A joint the design reader could not decode builds nothing, but it is not a row the
        // target has no use for: what it holds together is missing. The design projection
        // has already noted it.
        if feature
            .pointer("/source_properties/projected_from")
            .and_then(Value::as_str)
            == Some("design")
            && feature
                .pointer("/source_properties/unread_joint")
                .and_then(Value::as_str)
                == Some("true")
        {
            out.push(outcome(
                FeatureStatus::LeftOut,
                Some(dutchman_core::design_history::UNREAD_JOINT.to_owned()),
            ));
            continue;
        }
        if construction_only(feature) && !offset_surface::builds(feature, &ctx) {
            // The projection already reported the step. Nothing proves that no later step needs
            // the surface but the finished part, so the history stays hidden until it matches.
            ctx.topological_replay_required |= blocked.is_none();
            if operation_kind(feature) == Some("surface_offset") {
                report.push(
                    Severity::Info,
                    describe(feature),
                    "the offset surface is left out: it cannot be written for this target; it changes no solid",
                );
            }
            out.push(outcome(
                FeatureStatus::LeftOut,
                Some("makes construction geometry only; changes no solid".to_owned()),
            ));
            continue;
        }
        if unchanged_geometry(feature) {
            report.push(
                Severity::Info,
                describe(feature),
                "changes no geometry in the source; left out",
            );
            out.push(outcome(
                FeatureStatus::LeftOut,
                Some("changes no geometry in the source".to_owned()),
            ));
            continue;
        }
        if !keep_sketches && blocked.is_some() && is_sketch(feature) {
            out.push(outcome(
                FeatureStatus::LeftOut,
                Some("reference sketch left out by choice".to_owned()),
            ));
            continue;
        }
        history.total += 1;
        // Weld annotations consume no body state. Report unsupported beads independently
        // of the body-building prefix, even when cadmpeg orders them before that prefix.
        if operation_kind(feature) == Some("native") {
            match operation(feature).get("kind").and_then(Value::as_str) {
                Some("sldprt:Weld Folder" | "sldprt:Weld Sub Folder" | "sldprt:Detail Folder") => {
                    history.mapped += 1;
                    history.not_needed += 1;
                    out.push(outcome(
                        FeatureStatus::NotNeeded,
                        Some("a folder".to_owned()),
                    ));
                    continue;
                }
                Some("sldprt:Weld Bead") => {
                    let reason = "SolidWorks weld beads are not supported yet; later features continue because beads change no body state";
                    refusal::report(feature, reason, report);
                    out.push(outcome(FeatureStatus::Blocked, Some(reason.to_owned())));
                    continue;
                }
                _ => {}
            }
        }
        let structural = matches!(
            operation_kind(feature),
            Some("datum_principal_plane" | "tree_node" | "sheet_metal_rule" | "reference_image")
        ) || is_assembly_feature(feature)
            || helpers::is_helper(feature);
        if blocked.is_some() && (!is_sketch(feature) || !keep_sketches) && !structural {
            out.push(outcome(
                FeatureStatus::Blocked,
                Some(AFTER_BLOCKER.to_owned()),
            ));
            continue;
        }
        let binding = operation(feature);
        let binding = binding.get("sketch").unwrap_or(&Value::Null);
        let missing_plane = binding.get("kind").and_then(Value::as_str) == Some("planar")
            && binding
                .get("sketch")
                .and_then(Value::as_str)
                .and_then(|id| ctx.row("sketches", id))
                .is_some_and(|sketch| {
                    sketch.pointer("/placement/kind").and_then(Value::as_str) == Some("unresolved")
                });
        if kind(feature) == "sketch"
            && (binding.get("kind").and_then(Value::as_str) == Some("unresolved") || missing_plane)
        {
            // The source states no plane or 3D curves for this sketch (a Fusion sketch on a
            // non-planar face reads this way). Later features name the curves they use
            // directly, so they still map; only this sketch is a loss.
            // A Fusion item that places no sketch reads the same whether the source or
            // the reader lacks it, and leaves later features no curves of its own.
            let unread = !missing_plane
                && feature
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.starts_with("f3d:"));
            let (reason, after) = if unread {
                (
                    "a sketch with no plane or curves that could be read is not supported yet",
                    "",
                )
            } else {
                (
                    "a sketch whose plane or 3D curves the source does not state is not supported yet",
                    "; later features that use its curves continue with them",
                )
            };
            report.push_coded(
                Severity::Degraded,
                describe(feature),
                "history/sketch-unresolved",
                format!("sketch left out: {reason}{after}"),
            );
            out.push(outcome(FeatureStatus::LeftOut, Some(reason.to_owned())));
            unresolved_sketches = true;
            continue;
        }
        map_unbound_sketches(
            feature,
            &bound,
            (modern_spatial && unresolved_sketches).then_some(&bound_spatial),
            &mut ctx,
            report,
            &mut history,
            references,
        );
        let builds = ctx.builds;
        let named_bodies = ctx.named_bodies.len();
        let unnamed_bodies = ctx.unnamed_bodies;
        let body_groups = ctx.body_groups.clone();
        let formed = ctx.group_names.len();
        let before = history.features.len();
        let blends = ctx.blends.len();
        let terminal_faces = ctx.terminal_faces.len();
        ctx.curved_end = false;
        // Asked only for such a pattern: answering looks for SolidCraft.
        ctx.copies = feature
            .get("id")
            .and_then(Value::as_str)
            .filter(|_| {
                operation_kind(feature) == Some("pattern")
                    && pattern::copies_unproven(operation(feature)).is_some()
            })
            .map(|id| check.copies(id))
            .unwrap_or_default();
        let assumed = base::assumed_pick(feature, ctx.design, source_losses);
        let judged = operation_kind(feature) == Some("extrude");
        let split = several_sketches::one_sweep_per_chain(feature, &ctx);
        let feature = split.as_ref().unwrap_or(feature);
        let mapped = if let Some(reason) = base::undecoded_wall(feature, source_losses)
            .or_else(|| base::ambiguous_fillet_edge(feature, source_losses))
            .or_else(|| assumed.clone().filter(|_| !judged))
        {
            Err(reason)
        } else {
            if let Some(body) = infer::made_alone(feature, &ctx, &history, &params, check) {
                if let Some(step) = feature.get("id").and_then(Value::as_str) {
                    ctx.made_alone.insert(step.to_owned(), body);
                }
            }
            let mapped = infer::map(
                feature,
                &mut ctx,
                report,
                &mut history,
                &params,
                last_builder == Some(position),
                check,
            )
            .unwrap_or_else(|| {
                map_feature(feature, &mut ctx, report, &mut history.features)
                    .map_err(|why| older_reason(feature, &ctx, &history.features, why))
            });
            match assumed {
                // The step is kept only if its result is the source's, so a wrong pick
                // can't pass.
                Some(reason) if !mapped.as_ref().is_ok_and(judged_by_result) => {
                    ctx.builds = builds;
                    ctx.named_bodies.truncate(named_bodies);
                    ctx.unnamed_bodies = unnamed_bodies;
                    body_groups::restore(&body_groups, formed, &mut ctx);
                    ctx.extra.clear();
                    ctx.blends.truncate(blends);
                    ctx.terminal_faces.truncate(terminal_faces);
                    ctx.profile_unverified = false;
                    ctx.profile_mismatch = false;
                    ctx.inferred = None;
                    ctx.measured = None;
                    history.features.truncate(before);
                    Err(reason)
                }
                _ => mapped,
            }
        };
        // The source's own end cap can show that a step doesn't take its whole sketch, before
        // anything is replayed.
        let mapped = mapped.or_else(|reason| {
            if !ctx.profile_mismatch || !whole_of_several(feature, &ctx) {
                return Err(reason);
            }
            ctx.builds = builds;
            ctx.named_bodies.truncate(named_bodies);
            ctx.unnamed_bodies = unnamed_bodies;
            body_groups::restore(&body_groups, formed, &mut ctx);
            ctx.extra.clear();
            ctx.blends.truncate(blends);
            ctx.terminal_faces.truncate(terminal_faces);
            history.features.truncate(before);
            ctx.profile_mismatch = false;
            ctx.profile_unverified = false;
            ctx.curved_end = false;
            ctx.inferred = None;
            ctx.measured = None;
            infer::whole_sketch::after_mismatch(
                feature,
                &mut ctx,
                report,
                &mut history,
                &params,
                last_builder == Some(position),
                check,
            )
            .ok_or_else(|| {
                ctx.profile_mismatch = true;
                reason
            })
        });
        // A cut or intersection with no body before it: SolidCraft has nothing to cut and
        // refuses the feature when it replays. A hollow coil brings the body it cuts.
        let brings_body = ctx
            .extra
            .iter()
            .any(|extra| extra.get("operation").and_then(Value::as_str) == Some("new_body"));
        let mapped = mapped.and_then(|mapped| match &mapped {
            Mapped::Feature(built) if !builds && !brings_body && cuts_a_body(built) => Err(
                "it cuts or intersects a body, and no earlier feature in the history builds one"
                    .to_owned(),
            ),
            _ => Ok(mapped),
        });
        let mapped = mapped.and_then(|mapped| match base::names_any(feature, &unheld) {
            Some(id) => Err(format!(
                "it uses what {} holds, and that step was left out because it holds no solid \
                 or surface",
                unheld.get(&id).map_or("an earlier step", String::as_str)
            )),
            None => Ok(mapped),
        });
        let mut imported_body = false;
        let mapped = mapped.or_else(|reason| {
            // Measured inference above has already had its chance. Only a source input
            // proven absent, or an end on a curved face SolidCraft can't take here, can
            // replace a refused recipe with its retained result.
            let absent = base::missing_input(feature, &ctx, source_losses);
            let curved = std::mem::take(&mut ctx.curved_end);
            if !absent && !curved {
                return Err(reason);
            }
            ctx.builds = builds;
            ctx.named_bodies.truncate(named_bodies);
            ctx.unnamed_bodies = unnamed_bodies;
            body_groups::restore(&body_groups, formed, &mut ctx);
            ctx.extra.clear();
            ctx.blends.truncate(blends);
            ctx.terminal_faces.truncate(terminal_faces);
            history.features.truncate(before);
            let imported = base::fallback(feature, &mut ctx).map_err(|why| {
                if absent {
                    format!(
                        "{reason}; the source states no sketch for its profile (it is absent from this design), and {why}"
                    )
                } else {
                    reason.clone()
                }
            })?;
            ctx.profile_unverified = false;
            ctx.profile_mismatch = false;
            ctx.inferred = None;
            ctx.measured = None;
            let (code, detail) = if absent {
                (
                    "history/body-fallback-imported",
                    format!(
                        "Stored result imported because its required profile or path is absent from this design ({reason}); later features continue on this body"
                    ),
                )
            } else {
                (
                    "history/curved-end-imported",
                    format!(
                        "Stored result imported because its extrude end on a curved face can't be rebuilt ({reason}); later features continue on this body"
                    ),
                )
            };
            report.push_coded(Severity::Degraded, describe(feature), code, detail);
            imported_body = true;
            Ok(Mapped::Feature(imported))
        });
        // One step that can't be rebuilt may stand as the body the source stores after it, and
        // so may every custom feature: nothing says how those were built.
        let custom = feature
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| customs.contains(id));
        let mut frozen = None;
        let mapped = mapped.or_else(|reason| {
            if blocked.is_some() || operation_kind(feature) == Some("split_face") {
                return Err(reason);
            }
            let no_body = |why: String| {
                format!("{reason}; it is a custom feature, and no fixed body can stand in for it: {why}")
            };
            if custom && !freeze {
                return Err(match base::custom_result(feature, &ctx) {
                    Ok(_) => reason,
                    Err(why) => no_body(why),
                });
            }
            // Holding the stored result as a frozen shape would import it after all.
            let withheld = matches!(ctx.copies, infer::Copies::Unconfirmed | infer::Copies::Limit);
            if !freeze || (!custom && (withheld || !history.frozen.is_empty())) {
                return Err(reason);
            }
            ctx.builds = builds;
            ctx.named_bodies.truncate(named_bodies);
            ctx.unnamed_bodies = unnamed_bodies;
            body_groups::restore(&body_groups, formed, &mut ctx);
            ctx.extra.clear();
            ctx.blends.truncate(blends);
            ctx.terminal_faces.truncate(terminal_faces);
            history.features.truncate(before);
            let (imported, replaces) = if custom {
                base::freeze_custom(feature, &mut ctx).map_err(no_body)?
            } else {
                match base::freeze(feature, &mut ctx) {
                    Some(imported) => (imported, false),
                    None => return Err(reason),
                }
            };
            ctx.profile_unverified = false;
            ctx.profile_mismatch = false;
            ctx.final_body = false;
            ctx.inferred = None;
            ctx.measured = None;
            let mut losses = vec![(
                describe(feature),
                "history/frozen-step",
                if custom {
                    format!(
                        "Custom feature kept as a fixed body, because the file doesn't say how it is built ({reason}). It holds the body the file stores right after the step, and later features build on it"
                    )
                } else {
                    format!(
                        "Kept as a frozen shape, because this step can't be rebuilt ({reason}). It holds the body the file stores right after the step, and later features build on it; parameters used before it no longer change the shape after it"
                    )
                },
            )];
            if replaces {
                // Every body built so far gives way to the fixed one, and with it what each of
                // these steps still does to the shape.
                for emitted in &history.features {
                    let Some(row) = emitted
                        .get("id")
                        .and_then(Value::as_u64)
                        .and_then(|id| history.sources.get(&id).copied())
                    else {
                        continue;
                    };
                    if keeps_bodies(emitted) || !cut_off.insert(row) {
                        continue;
                    }
                    let earlier = out
                        .get(row)
                        .and_then(|outcome| outcome.name.as_deref())
                        .map_or_else(
                            || "an unnamed feature".to_owned(),
                            |name| format!("feature \"{name}\""),
                        );
                    losses.push((
                        earlier,
                        "history/cut-off-by-custom-feature",
                        format!(
                            "Still editable, but cut off by the custom {}: the fixed body stored after it replaces what this step built, so editing this step no longer changes the shape after it",
                            describe(feature)
                        ),
                    ));
                }
            }
            for (subject, code, detail) in losses {
                report.push_coded(Severity::Degraded, subject.clone(), code, detail.clone());
                references.frozen_losses.push((out.len(), subject, detail));
            }
            history
                .frozen
                .push(name(feature).unwrap_or("an unnamed step").to_owned());
            imported_body = true;
            frozen = Some(reason);
            Ok(Mapped::Feature(imported))
        });
        // Set for a flat sheet whose unstated side the saved body's faces show.
        let mut side_read = false;
        match mapped {
            Ok(Mapped::Nothing) => {
                history.mapped += 1;
                history.not_needed += 1;
                out.push(outcome(
                    FeatureStatus::NotNeeded,
                    if operation_kind(feature) == Some("mirror_components") {
                        Some(MIRRORS_STAY.to_owned())
                    } else {
                        helpers::helix_reason(feature, &ctx)
                    },
                ));
            }
            Ok(Mapped::Consumed(how)) => {
                history.mapped += 1;
                history.not_needed += 1;
                history
                    .consumed
                    .insert(out.len(), std::mem::take(&mut ctx.edits));
                out.push(outcome(FeatureStatus::NotNeeded, Some(how.to_owned())));
            }
            Ok(Mapped::Feature(mut mapped)) => {
                if let Some(fields) = mapped.as_object_mut() {
                    if fields.remove(NEXT_RESULT).is_some() {
                        if let Some(id) = fields.get("id").and_then(Value::as_u64) {
                            history.next_ends.insert(id, describe(feature));
                            if let Some(plane) = ctx.next_planes.remove(&id) {
                                history.next_planes.insert(id, plane);
                            }
                        }
                    }
                    for key in [extrude::BASE_FACE_RESULT, extrude::SHAPE_RESULT] {
                        if fields.contains_key(key) {
                            fields.insert(
                                key.to_owned(),
                                Value::Bool(last_builder == Some(position)),
                            );
                        }
                    }
                }
                if frozen.is_none() {
                    history.mapped += 1;
                    if !imported_body
                        && operation_kind(feature) == Some("extrude")
                        && extrude::has_point_end(operation(feature))
                    {
                        report.push_coded(
                        Severity::Degraded,
                        describe(feature),
                        "history/point-end-fixed",
                        "it ends at a point in the source; that end is now a fixed distance and no longer follows the point",
                    );
                    }
                }
                let mut extras = Vec::new();
                for mut extra in std::mem::take(&mut ctx.extra) {
                    if let Some(fields) = extra.as_object_mut() {
                        if fields.remove(extrude::START_PROFILE).is_some() {
                            report.push_coded(
                                Severity::Info,
                                describe(feature),
                                "history/extrude-start-profile",
                                "Wrote a translated start profile helper sketch with fixed geometry; source sketch constraints are not copied, so the extrusion's section is on its prescribed start plane",
                            );
                        }
                    }
                    let name = ctx.unique_name(&extra, history.features.iter());
                    if let Some(fields) = extra.as_object_mut() {
                        history.tool_imports.extend(base::report_tool_import(
                            fields,
                            &describe(feature),
                            report,
                        ));
                        fields.insert("name".to_owned(), Value::String(name));
                    }
                    sheet::name_bent_sheet(&history.features, &mut extra);
                    history.features.push(extra);
                    extras.push(history.features.len().saturating_sub(1));
                }
                if mapped.get("type").and_then(Value::as_str) == Some("sketch") {
                    references.features.push(mapped.clone());
                    let source =
                        if modern_spatial && operation_kind(feature) == Some("spatial_sketch") {
                            operation(feature)
                                .get("sketch")
                                .and_then(Value::as_str)
                                .and_then(|id| ctx.row("spatial_sketches", id))
                        } else {
                            operation(feature)
                                .pointer("/sketch/sketch")
                                .and_then(Value::as_str)
                                .and_then(|id| ctx.row("sketches", id))
                        };
                    if let (Some(source), Some(output)) =
                        (source, mapped.get("id").and_then(Value::as_u64))
                    {
                        if let Some(source) = source.get("id").and_then(Value::as_str) {
                            references.sketch_sources.insert(output, source.to_owned());
                        }
                    }
                    if let (Some(source), Some(id)) =
                        (source, mapped.get("id").and_then(Value::as_u64))
                    {
                        note_visibility(&mut history, source, id);
                    }
                }
                let name = ctx.unique_name(&mapped, history.features.iter());
                if let Some(fields) = mapped.as_object_mut() {
                    fields.insert("name".to_owned(), Value::String(name.clone()));
                }
                let apart = mapped
                    .as_object_mut()
                    .and_then(|fields| fields.remove(blend::PICK_ORDER))
                    .is_some();
                // A frozen shape repeats nothing, so no later pattern may seed it.
                if let Some(id) = feature
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|_| frozen.is_none())
                {
                    if let Some(output) = mapped.get("id").and_then(Value::as_u64) {
                        ctx.feature_ids.insert(id.to_owned(), output);
                    }
                    let written = extras
                        .iter()
                        .filter_map(|index| history.features.get(*index));
                    let mut halves: Vec<String> = if apart {
                        written
                            .filter(|part| part.get("type") == mapped.get("type"))
                            .filter_map(|part| part.get("name")?.as_str().map(str::to_owned))
                            .collect()
                    } else {
                        other_parts(&mapped, written)
                    };
                    if !halves.is_empty() {
                        halves.push(name.clone());
                        ctx.pattern_features.insert(id.to_owned(), halves);
                    }
                    ctx.feature_names.insert(id.to_owned(), name);
                }
                let axial_note = mapped
                    .as_object_mut()
                    .and_then(|f| f.remove(extrude::AXIAL_NOTE))
                    .and_then(|v| v.as_bool())
                    == Some(true);
                let empty_reason = empty_sketch_reason(&mapped).map(|fallback| {
                    let binding = operation(feature);
                    let spatial = binding.get("sketch").and_then(Value::as_str);
                    // The source can state a 3D sketch's curves and none of them be written.
                    if spatial.is_some_and(|id| {
                        ctx.arena("spatial_sketch_entities")
                            .iter()
                            .any(|row| row.get("sketch").and_then(Value::as_str) == Some(id))
                    }) {
                        return "Empty sketch placeholder: none of its curves could be written"
                            .to_owned();
                    }
                    let sketch_id = spatial
                        .or_else(|| binding.pointer("/sketch/sketch").and_then(Value::as_str));
                    source_losses
                        .iter()
                        .find(|loss| sketch_id.is_some_and(|id| loss.subject == id))
                        .map(|loss| format!("Empty sketch placeholder: {}", loss.detail))
                        .unwrap_or(fallback)
                });
                if let Some(reason) = &empty_reason {
                    report.push(
                        Severity::Info,
                        "history",
                        format!(
                            "Sketch {}: {reason}",
                            feature
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("(unnamed)")
                        ),
                    );
                }
                if operation(feature).get("open_side").is_some() {
                    report.push(
                        Severity::Info,
                        describe(feature),
                        if operation(feature).get("op").and_then(Value::as_str) == Some("join") {
                            "Open profile join extension and boundary lines are helper lines."
                        } else {
                            "Open profile cut extension and boundary lines are helper lines."
                        },
                    );
                }
                if !imported_body && unsided_sheet(feature) {
                    if let Some(against) = sheet::side_from_body(&ctx, &history.features, &mapped) {
                        side_read = true;
                        if let (true, Some(fields)) = (against, mapped.as_object_mut()) {
                            fields.insert("flip".to_owned(), Value::Bool(true));
                        }
                        report.push_coded(
                            Severity::Info,
                            describe(feature),
                            "history/sheet-side-from-body",
                            "The file doesn't state on which side of its sketch the sheet lies; \
                             the saved body's flat faces show it",
                        );
                    }
                }
                // A step that may change a body leaves its imported records behind.
                if frozen.is_some()
                    || !matches!(
                        mapped.get("type").and_then(Value::as_str),
                        Some("import" | "sketch")
                    )
                {
                    ctx.imported.clear();
                }
                sheet::name_bent_sheet(&history.features, &mut mapped);
                history.features.push(mapped);
                if operation(feature).get("both_sides").is_some() {
                    hole_sides::note(&mut history, before);
                }
                if operation(feature).get("additional_sweeps").is_some() && frozen.is_none() {
                    // A frozen shape repeats nothing.
                    let written = history.features.get(before..).unwrap_or_default();
                    several_sketches::note(feature, written, &mut ctx);
                    next_end::note_group(&mut history, before);
                }
                let note = axial_note.then(|| "Axial cylinder end written as a blind distance from its matching stored result cap; input carrier and source result require replay verification".to_owned());
                if let Some(note) = &note {
                    report.push(Severity::Info, describe(feature), note);
                }
                let mut kept = match frozen.take() {
                    Some(reason) => outcome(FeatureStatus::Frozen, Some(reason)),
                    None => outcome(FeatureStatus::Mapped, empty_reason.or(note)),
                };
                kept.output.ids = history
                    .features
                    .iter()
                    .skip(before)
                    .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
                    .collect();
                kept.profile_unverified = std::mem::take(&mut ctx.profile_unverified);
                kept.final_body = std::mem::take(&mut ctx.final_body);
                kept.inferred = ctx.inferred.take();
                kept.reapplied = feature
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| ctx.reapplied.contains(id));
                out.push(kept);
                let main = history.features.len().saturating_sub(1);
                for proof in ctx.terminal_faces.drain(terminal_faces..) {
                    ctx.blends.push(blend::Pending {
                        feature: main,
                        outcome: out.len().saturating_sub(1),
                        subject: describe(feature),
                        edges: Vec::new(),
                        named_edges: Vec::new(),
                        carriers: Vec::new(),
                        angle_chamfer: false,
                        offset_chamfer: false,
                        curvature: false,
                        square_faces: false,
                        unequal: None,
                        face: Some(proof),
                        extra: None,
                        trimmed: false,
                        path: false,
                        chain: false,
                    });
                }

                // One check of the result, after the face proofs, where a split extrude has
                // not asked for one already.
                if history
                    .features
                    .get(main)
                    .is_some_and(|built| built.get(extrude::CURVED_OFFSET_RESULT).is_some())
                    && !ctx
                        .blends
                        .iter()
                        .skip(blends)
                        .any(|pending| pending.extra.is_none() && pending.result_only())
                {
                    ctx.blends.push(extrude::result_only());
                }
                for pending in ctx.blends.iter_mut().skip(blends) {
                    pending.feature = pending
                        .extra
                        .and_then(|index| extras.get(index).copied())
                        .unwrap_or(main);
                    pending.outcome = out.len().saturating_sub(1);
                    pending.subject = describe(feature);
                }
            }
            // The stored states show that the refused step changes no body, so the steps after it
            // work on what stood before it.
            Err(reason) if unchanged_step::proven(feature, &ctx) => {
                report.push_coded(
                    Severity::Degraded,
                    describe(feature),
                    "history/unchanged-step-left-out",
                    format!("changes no geometry in the source; left out: {reason}"),
                );
                ctx.builds = builds;
                ctx.named_bodies.truncate(named_bodies);
                ctx.unnamed_bodies = unnamed_bodies;
                ctx.profile_unverified = false;
                ctx.profile_mismatch = false;
                ctx.final_body = false;
                ctx.inferred = None;
                ctx.measured = None;
                ctx.extra.clear();
                history.features.truncate(before);
                history.total = history.total.saturating_sub(1);
                ctx.blends.truncate(blends);
                ctx.terminal_faces.truncate(terminal_faces);
                body_groups::restore(&body_groups, formed, &mut ctx);
                out.push(outcome(
                    FeatureStatus::LeftOut,
                    Some(format!("changes no geometry in the source: {reason}")),
                ));
            }
            // A Split Face only partitions faces; the body's shape is unchanged. When its
            // tool can't be mapped, the step is left out and later features continue on the
            // unpartitioned faces. A later feature that picks one of the partition's faces
            // finds no match in the replay and is refused with its own reason.
            Err(reason) if operation_kind(feature) == Some("split_face") => {
                report.push_coded(
                    Severity::Degraded,
                    describe(feature),
                    "history/split-face-left-out",
                    format!(
                        "Split Face left out: {reason}; later features continue on the unpartitioned faces"
                    ),
                );
                ctx.builds = builds;
                ctx.profile_unverified = false;
                ctx.inferred = None;
                ctx.measured = None;
                ctx.extra.clear();
                history.features.truncate(before);
                ctx.blends.truncate(blends);
                ctx.terminal_faces.truncate(terminal_faces);
                body_groups::restore(&body_groups, formed, &mut ctx);
                out.push(outcome(FeatureStatus::LeftOut, Some(reason)));
            }
            // Stored geometry with no face adds no shape. It is left out, and only a later
            // step that uses it stops.
            Err(_) if base::unheld(feature, &ctx).is_some() => {
                let step = describe(feature);
                for id in base::unheld(feature, &ctx).into_iter().flatten() {
                    unheld.insert(id, step.clone());
                }
                let reason = "its stored body holds no solid or surface, so SolidCraft has \
                              nothing to import";
                report.push_coded(
                    Severity::Degraded,
                    describe(feature),
                    "history/faceless-body-left-out",
                    format!(
                        "stored geometry left out: {reason}; later features continue without it"
                    ),
                );
                ctx.builds = builds;
                ctx.profile_unverified = false;
                ctx.inferred = None;
                ctx.measured = None;
                ctx.extra.clear();
                history.features.truncate(before);
                ctx.blends.truncate(blends);
                ctx.terminal_faces.truncate(terminal_faces);
                out.push(outcome(FeatureStatus::LeftOut, Some(reason.to_owned())));
            }
            Err(reason) => {
                let reason = if picks_any(operation(feature), &ctx.untold_bodies) {
                    format!("{reason}; {UNTOLD_BODY}")
                } else {
                    reason
                };
                refusal::report(feature, &reason, report);
                ctx.builds = builds;
                ctx.profile_unverified = false;
                ctx.final_body = false;
                ctx.inferred = None;
                ctx.measured = None;
                if std::mem::take(&mut ctx.profile_mismatch) {
                    report.push_coded(
                        Severity::Degraded,
                        describe(feature),
                        "history/profile-region-mismatch",
                        &reason,
                    );
                }
                ctx.extra.clear();
                history.features.truncate(before);
                ctx.blends.truncate(blends);
                ctx.terminal_faces.truncate(terminal_faces);
                body_groups::restore(&body_groups, formed, &mut ctx);
                if blocked.is_none() {
                    blocked_at_sheet = is_sheet_metal(feature);
                    blocked = Some(format!("{}: {reason}", describe(feature)));
                }
                out.push(outcome(FeatureStatus::Blocked, Some(reason)));
            }
        }
        if let Some(step) = feature.get("id").and_then(Value::as_str) {
            let emitted = history.features.get(before..).unwrap_or_default();
            body_groups::named_by(&mut ctx.group_names, step, emitted);
        }
        let measured = ctx.measured.take();
        let holes_unknown = std::mem::take(&mut ctx.holes_unknown);
        let overlap_unknown = std::mem::take(&mut ctx.overlap_unknown);
        let copies_unknown = ctx.copies_unknown.take();
        let copies_adjusted = std::mem::take(&mut ctx.copies_adjusted);
        let wall_sides_unknown = std::mem::take(&mut ctx.wall_sides_unknown);
        let unlisted_target = std::mem::take(&mut ctx.unlisted_target);
        let start_unproven = std::mem::take(&mut ctx.start_unproven);
        let profiles_measured = std::mem::take(&mut ctx.profiles_measured);
        // The stored state is the one after the whole source feature, so only the last
        // feature emitted for it carries it; helpers that precede it (an import of a body
        // the feature then splits) are not checkpoints.
        let last_emitted = history
            .features
            .iter()
            .skip(before)
            .rev()
            .find_map(|emitted| emitted.get("id").and_then(Value::as_u64));
        for emitted in history.features.iter().skip(before) {
            if let Some(id) = emitted.get("id").and_then(Value::as_u64) {
                if let Some(kind) = measured {
                    history.measured.insert(id, kind);
                }
                if matches!(
                    emitted.get("type").and_then(Value::as_str),
                    Some("extrude" | "revolve" | "sweep" | "coil" | "sheet_base")
                ) {
                    if holes_unknown {
                        history.holes_unknown.insert(id);
                    }
                    if overlap_unknown {
                        history.overlap_unknown.insert(id);
                    }
                }
                if wall_sides_unknown
                    && emitted.get("type").and_then(Value::as_str) == Some("extrude")
                {
                    history.wall_sides_unknown.insert(id);
                }
                history.sources.insert(id, out.len().saturating_sub(1));
                if Some(id) == last_emitted {
                    if let Some(source) = &copies_unknown {
                        history.copies_unknown.insert(id, source.clone());
                        if copies_adjusted {
                            history.copies_adjusted.insert(source.clone());
                        }
                    }
                    if let Some(mut centers) = out.last().and_then(|outcome| {
                        compared_state(outcome, feature).or_else(|| {
                            (!outcome.final_body)
                                .then(|| captured_centers(feature, &ctx))
                                .flatten()
                        })
                    }) {
                        stored_body_faces(feature, &ctx, &mut centers);
                        history.stored_bodies.insert(id, centers);
                    }
                    // An outside cut and a face proof compare a result before the whole history
                    // is known. Every other step is compared later.
                    let early = emitted.get(extrude::OUTSIDE_RESULT).is_some()
                        || emitted.get(extrude::CURVED_OFFSET_RESULT).is_some()
                        || ctx
                            .blends
                            .iter()
                            .skip(blends)
                            .any(|pending| pending.face.is_some());
                    if early && out.last().is_some_and(|outcome| !outcome.final_body) {
                        if let Some(bodies) = feature
                            .get("id")
                            .and_then(Value::as_str)
                            .and_then(|id| check.stored(id))
                        {
                            history.stored_results.insert(id, bodies);
                        }
                    }
                }
                if !imported_body && !profiles_measured && whole_of_several(feature, &ctx) {
                    history.unconfirmed.insert(id);
                }
                if let Some(why) = only_body(feature) {
                    history.unconfirmed.insert(id);
                    history.only_bodies.insert(id, why);
                }
                let unlisted = (unlisted_target && Some(id) == last_emitted)
                    .then_some(extrude::UNLISTED_TARGET);
                let start =
                    (start_unproven && Some(id) == last_emitted).then_some(extrude::UNPROVEN_START);
                let assumed = unlisted
                    .or(start)
                    .or_else(|| assumed_turn(feature))
                    .or_else(|| thin::assumed_wall(feature, emitted))
                    .or_else(|| base::assumed_loop_holes(feature, source_losses))
                    .or_else(|| base::assumed_start(feature, ctx.design, source_losses));
                if let Some(why) = assumed.filter(|_| !imported_body) {
                    history.unconfirmed.insert(id);
                    history.assumed.insert(id, why);
                }
                if !imported_body && !side_read && unsided_sheet(feature) {
                    let thickness = sketch::number(operation(feature).get("thickness"));
                    history.unsided.insert(id, thickness.unwrap_or(0.0));
                }
            }
        }
    }
    history.growth = growth;
    history.reapplied = out
        .iter()
        .filter(|f| f.status == FeatureStatus::Mapped && f.reapplied)
        .count();
    // Some decoders supply sketches without timeline rows. Their resolved frames are
    // independent of replayed topology; unresolved attachments are refused by sketch::map.
    for sketch in ctx.arena("sketches") {
        if deadline.is_some_and(|deadline| dutchman_core::time::Instant::now() >= deadline) {
            return Err("planning time budget reached".to_owned());
        }
        let Some(id) = sketch.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !keep_sketches || bound.contains(id) || ctx.sketches.contains_key(id) {
            continue;
        }
        let feature = serde_json::json!({"name": sketch.get("name")});
        let definition = serde_json::json!({"sketch": {"kind": "planar", "sketch": id}});
        match sketch::map(&feature, &definition, &mut ctx, report) {
            Ok(mut mapped) => {
                let name = ctx.unique_name(&mapped, history.features.iter());
                if let Some(fields) = mapped.as_object_mut() {
                    fields.insert("name".to_owned(), Value::String(name));
                }
                if let Some(output) = mapped.get("id").and_then(Value::as_u64) {
                    references.sketch_sources.insert(output, id.to_owned());
                }
                references.features.push(mapped.clone());
                if let Some(id) = mapped.get("id").and_then(Value::as_u64) {
                    note_visibility(&mut history, sketch, id);
                }
                history.features.push(mapped);
            }
            Err(why) => report.push(
                Severity::Degraded,
                describe(&feature),
                format!("sketch left out: {why}"),
            ),
        }
    }
    // A sketch the source states no plane for may still keep its curves as a 3D sketch. When
    // one was left out above, keep the 3D sketches nothing used as reference geometry, unless a
    // planar sketch of the same source sketch is already kept.
    if keep_sketches && modern_spatial && unresolved_sketches {
        let planar: std::collections::BTreeSet<&str> = ctx
            .arena("sketches")
            .iter()
            .filter(|sketch| {
                sketch
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| ctx.sketches.contains_key(id))
            })
            .filter_map(|sketch| sketch.get("native_ref").and_then(Value::as_str))
            .collect();
        for sketch in ctx.arena("spatial_sketches") {
            let Some(id) = sketch.get("id").and_then(Value::as_str) else {
                continue;
            };
            let twin = sketch
                .get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|native| planar.contains(native));
            if twin || bound_spatial.contains(id) || ctx.spatial.contains_key(id) {
                continue;
            }
            let feature = serde_json::json!({"name": sketch.get("name")});
            let definition = serde_json::json!({"sketch": id});
            match spatial::map(&feature, &definition, &mut ctx, report) {
                Ok(mut mapped) => {
                    let name = ctx.unique_name(&mapped, history.features.iter());
                    if let Some(fields) = mapped.as_object_mut() {
                        fields.insert("name".to_owned(), Value::String(name));
                    }
                    references.features.push(mapped.clone());
                    if let Some(id) = mapped.get("id").and_then(Value::as_u64) {
                        note_visibility(&mut history, sketch, id);
                    }
                    history.features.push(mapped);
                }
                Err(why) => report.push(
                    Severity::Degraded,
                    describe(&feature),
                    format!("3D sketch left out: {why}"),
                ),
            }
        }
    }
    params::unsigned_dimensions(references, &ctx);
    references.next_id = ctx.next_id;
    references.frozen_notes = ctx.frozen_notes.clone();
    // A sketch-only design has no source bodies to rebuild, even when native
    // timeline operations remain blocked. Other histories still need a body builder.
    let complete_sketches =
        keep_sketches && crate::sketches_only(model) && !history.features.is_empty();
    // A refused sheet metal step keeps the editable sketches before it as partial history.
    let sheet_prefix = blocked_at_sheet
        && history
            .features
            .iter()
            .any(|feature| feature.get("type").and_then(Value::as_str) == Some("sketch"));
    // Otherwise the sketches come across beside the original as reference sketches.
    if !ctx.builds && !complete_sketches && !sheet_prefix {
        return Err(blocked.unwrap_or_else(|| {
            if no_timeline {
                if dutchman_core::design_history::without_design_history(&model.ir) {
                    return "this design was saved without design history; its bodies and sketches came across".to_owned();
                }
                undecoded_history(source_losses)
                    .unwrap_or_else(|| if model.ir.design.features.is_empty() {
                        "the design carries no feature history".to_owned()
                    } else {
                        "the design has feature history, but no steps could be assigned to this part".to_owned()
                    })
            } else {
                "no feature in the history builds geometry".to_owned()
            }
        }));
    }
    history.stop = blocked.or_else(|| cut.then(|| CUT_STOP.to_owned()));
    history.other_timelines = ctx.arena("features").iter().any(|row| {
        operation(row)
            .get("projection_reason")
            .and_then(Value::as_str)
            .is_some_and(|why| {
                why.contains("multiple modeling timelines") || why.contains("cross-root")
            })
    });
    history.params = params;
    history.param_names = ctx.params.clone();
    params::unsigned_dimensions(&mut history, &ctx);
    let mut appearance_report = Report::default();
    history.face_looks = faces::looks(&mut ctx, &mut appearance_report);
    // A partial prefix becomes a hidden editable copy. Its unnamed final
    // bodies are mapped by the visible original's Import instead.
    if history.stop.is_none() {
        report.append(appearance_report);
    }
    let end = end_bodies::read(
        &history.features,
        |feature| {
            let id = feature.get("id").and_then(Value::as_u64)?;
            out.get(*history.sources.get(&id)?)?.source_id.as_deref()
        },
        &ctx,
    );
    let (hidden, shown) = hidden_bodies(&ctx, &end.unclear);
    history.hidden_bodies = hidden;
    for step in &ctx.untold_steps {
        let step = ctx
            .row("features", step)
            .map_or(crate::HISTORY.to_owned(), describe);
        report.push(Severity::Info, step, UNTOLD_BODIES);
    }
    // A part that ends before its last step holds other bodies than the source's final ones.
    if history.stop.is_none() && history.marker.is_none() {
        history.short_of_bodies = end.short;
        if !shown.is_empty() {
            report.push(
                Severity::Info,
                crate::HISTORY,
                format!(
                    "{} shown: the source hides a body with this history, and also shows one no \
                     step names",
                    crate::count(shown.len(), "rebuilt body is", "rebuilt bodies are")
                ),
            );
        }
    }
    history.surface_bodies = std::mem::take(&mut ctx.surface_bodies);
    history.hides_absorbed = hides_absorbed_sketches(model);
    history.looks = std::mem::take(&mut ctx.looks);
    history.default_bodies = std::mem::take(&mut ctx.default_bodies);
    for rule in &ctx.sheet_rules {
        if let Some(wanted) = &rule.wanted {
            let note = sheet::renamed_rule(wanted, &rule.name);
            report.push(Severity::Info, sheet::RULES, note);
        }
    }
    history.sheet_rules = ctx
        .sheet_rules
        .iter()
        .map(sheet::SheetRule::value)
        .collect();
    history.sketch_sources = ctx
        .sketches
        .iter()
        .map(|(source, mapped)| (mapped.feature, source.clone()))
        .collect();
    history.next_id = ctx.next_id;
    history.pattern_replay_required = ctx.pattern_replay_required;
    history.topological_replay_required = ctx.topological_replay_required;
    history.offset_cylinders = std::mem::take(&mut ctx.offset_cylinders);
    history.native_loft_replay_required = ctx.native_loft_replay_required;
    history.frames = ctx
        .sketches
        .values()
        .map(|sketch| (sketch.feature, [sketch.origin, sketch.x_dir, sketch.y_dir]))
        .collect();
    history.input_resizes = std::mem::take(&mut ctx.input_resizes);
    history.splits_beyond_tool = std::mem::take(&mut ctx.splits_beyond_tool);
    history.blends = std::mem::take(&mut ctx.blends);
    history.name_split_bodies(std::mem::take(&mut ctx.split_names));
    history.group_names = std::mem::take(&mut ctx.group_names);
    history.unname_body_groups(report);
    history.frozen_notes = std::mem::take(&mut ctx.frozen_notes);
    Ok(history)
}

/// The design's own sketches, each mapped as a SolidCraft sketch, for a design whose sketches
/// no feature history carries (an assembly's): every planar sketch that maps, with the
/// parameters their dimensions use, and how many sketches did not map.
pub(crate) fn sketches(model: &Model, report: &mut Report) -> (History, usize) {
    sketches_where(model, &SketchWire::new(), report, &|_| true)
}

/// [`sketches`] for the sketches whose ids `wanted` accepts; the count left out is of those.
/// `cache` is shared between calls on the same model.
pub(crate) fn sketches_where(
    model: &Model,
    cache: &SketchWire,
    report: &mut Report,
    wanted: &dyn Fn(&str) -> bool,
) -> (History, usize) {
    let mut kept = History::default();
    let count = model
        .ir
        .design
        .sketches
        .iter()
        .filter(|sketch| wanted(sketch.id.as_str()))
        .count();
    if count == 0 {
        return (kept, 0);
    }
    if !model.ir.scope_violations().is_empty() || !IR_VERSIONS.contains(&model.ir.ir_version()) {
        return (kept, count);
    }
    // Reference sketches read only the neutral arenas in `wire::SKETCH_ARENAS`. Keep those
    // expanded once, without expanding native records or the rest of the model.
    let Some(wire) = cache
        .wire
        .get_or_init(|| model.ir.sketch_rows().ok())
        .as_deref()
    else {
        return (kept, count);
    };
    // The design's parameters do not depend on which sketches are wanted: map them once.
    let (params, param_names, param_notes) = cache.params.get_or_init(|| {
        let mut notes = Report::default();
        let (params, names) = params::map(model, &mut notes);
        (params, names, notes)
    });
    let mut ctx = Context::new(wire);
    ctx.reading_only = Some(wire::SKETCH_ARENAS);
    ctx.params = param_names.clone();
    let mut left_out = 0;
    for sketch in ctx.arena("sketches") {
        if !sketch.get("id").and_then(Value::as_str).is_some_and(wanted) {
            continue;
        }
        let feature = serde_json::json!({ "name": sketch.get("name") });
        let definition = serde_json::json!({
            "sketch": { "kind": "planar", "sketch": sketch.get("id") },
        });
        // A sketch that does not map is counted, and leaves no notes of its own behind.
        let mut notes = Report::default();
        match sketch::map(&feature, &definition, &mut ctx, &mut notes) {
            Ok(mut mapped) => {
                report.append(notes);
                let name = ctx.unique_name(&mapped, kept.features.iter());
                if let Some(fields) = mapped.as_object_mut() {
                    fields.insert("name".to_owned(), Value::String(name));
                }
                kept.features.push(mapped);
            }
            Err(_) => left_out += 1,
        }
    }
    kept.params = params.clone();
    kept.param_names = param_names.clone();
    params::unsigned_dimensions(&mut kept, &ctx);
    let used = kept
        .features
        .iter()
        .filter_map(|feature| feature.pointer("/sketch/constraints"))
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|constraint| constraint.get("param").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    kept.params = params::needed(kept.params, used);
    // Only the notes about parameters the sketches keep.
    let names: Vec<&str> = kept
        .params
        .iter()
        .filter_map(|param| param.get("name").and_then(Value::as_str))
        .collect();
    for loss in param_notes.losses() {
        let about = |name: &&str| {
            loss.subject == format!("parameter {name}")
                || loss.detail.starts_with(&format!("renamed to {name}:"))
        };
        if names.iter().any(about) {
            report.push_at(loss.stage, loss.severity, &loss.subject, &loss.detail);
        }
    }
    kept.sketch_sources = ctx
        .sketches
        .iter()
        .map(|(source, mapped)| (mapped.feature, source.clone()))
        .collect();
    kept.next_id = ctx.next_id;
    (kept, left_out)
}

/// The arenas the reference sketches read, in the wire form of the model, and the design's
/// parameters as SolidCraft states them with their notes. Each is built the first time it is
/// asked for, so a conversion that maps several groups of sketches builds them once.
#[derive(Default)]
pub(crate) struct SketchWire {
    wire: OnceCell<Option<std::sync::Arc<Value>>>,
    params: OnceCell<(Vec<Value>, BTreeMap<String, String>, Report)>,
}

impl SketchWire {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The feature rows the design layer projects for `ir`, when the wire of `ir` is already
    /// built. `None` when it is not, or when the Onshape reader's own rows stand in their place.
    pub(crate) fn projected_features(&self, ir: &cadmpeg_ir::CadIr) -> Option<&[Value]> {
        if ir.native.namespace("onshape").is_some() {
            return None;
        }
        let wire = self.wire.get()?.as_ref()?;
        // A wire with no feature rows is that of a design that projects none.
        Some(
            wire.get("features")
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice),
        )
    }

    #[cfg(test)]
    fn set(&self, wire: Value) {
        assert!(self.wire.set(Some(wire.into())).is_ok());
    }

    #[cfg(test)]
    fn get(&self) -> Option<&Value> {
        self.wire.get()?.as_deref()
    }
}

/// What SolidCraft rebuilt before each blend, as [`crate::verify::replay_edges`] reports it.
pub(crate) type Replayed = Result<Vec<Result<crate::verify::Replay, String>>, String>;

/// The existing one-source/many-features naming convention, shared by mapping and proving.
fn numbered_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut name = base.to_owned();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// Replace a blend with its independent per-body operations. Keep its original ID last:
/// rollback markers and the source's complete post-feature comparison then include every
/// operation. Added IDs share the source outcome, so replay failures shorten it as a unit.
fn split_blend(
    history: &mut History,
    at: usize,
    source: usize,
    selections: Vec<blend::Selection>,
) -> Result<(), String> {
    let template = history
        .features
        .get(at)
        .cloned()
        .ok_or("the mapped blend is missing")?;
    let base = template
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Blend");
    let last = selections.len().saturating_sub(1);
    let mut features: Vec<Value> = Vec::new();
    for (index, selection) in selections.into_iter().enumerate() {
        let mut feature = template.clone();
        let name = numbered_name(base, |name| {
            history
                .features
                .iter()
                .enumerate()
                .any(|(i, f)| i != at && f.get("name").and_then(Value::as_str) == Some(name))
                || features
                    .iter()
                    .any(|f| f.get("name").and_then(Value::as_str) == Some(name))
        });
        if let Some(fields) = feature.as_object_mut() {
            fields.insert("body".to_owned(), json!(selection.body));
            fields.insert("edges".to_owned(), json!(selection.points));
            fields.insert("name".to_owned(), json!(name));
            if index != last {
                let id = history.next_id;
                history.next_id = history.next_id.saturating_add(1);
                fields.insert("id".to_owned(), json!(id));
                history.sources.insert(id, source);
            }
        }
        features.push(feature);
    }
    if last > 0 {
        let names: Vec<Value> = features
            .iter()
            .filter_map(|f| f.get("name").cloned())
            .collect();
        for target in history.features.iter_mut().skip(at.saturating_add(1)) {
            if !matches!(
                target.get("type").and_then(Value::as_str),
                Some("pattern" | "mirror")
            ) {
                continue;
            }
            let Some(seeds) = target.get_mut("features").and_then(Value::as_array_mut) else {
                continue;
            };
            let matches = seeds
                .iter()
                .filter(|seed| seed.as_str() == Some(base))
                .count();
            if matches == 0 {
                continue;
            }
            if seeds.len().saturating_add(matches.saturating_mul(last)) > pattern::MAX_SEEDS {
                return Err("patterns with more than 10000 seeds are not supported yet".to_owned());
            }
            *seeds = seeds
                .iter()
                .flat_map(|seed| {
                    if seed.as_str() == Some(base) {
                        names.clone()
                    } else {
                        vec![seed.clone()]
                    }
                })
                .collect();
        }
    }
    if let Some(marker) = history.marker.as_mut() {
        if at < *marker {
            *marker = marker.saturating_add(last);
        }
    }
    history.features.splice(at..at.saturating_add(1), features);
    Ok(())
}

/// Settles which face each of an unequal chamfer's per-body features (`at` and the `added` ones
/// after it) takes first, on SolidCraft's own cut: as written when the replay after it has
/// edges on its body where `cuts` put them, else with `flip`. Bodies are disjoint, so each
/// feature is settled on its own. `Ok(true)` when any had to be flipped.
fn orient_unequal(
    history: &mut History,
    at: usize,
    added: usize,
    cuts: &[blend::Cut],
    replay: &mut impl FnMut(&History, &[u64], bool) -> Replayed,
) -> Result<bool, String> {
    let mut flipped = false;
    for index in at..=at.saturating_add(added) {
        let feature = history
            .features
            .get(index)
            .ok_or("the mapped chamfer is missing")?;
        let id = feature
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("the mapped chamfer is missing")?;
        let body = feature
            .get("body")
            .and_then(Value::as_str)
            .ok_or("the mapped chamfer names no body")?
            .to_owned();
        let mut failed = None;
        let mut settled = false;
        for flip in [false, true] {
            if flip {
                if let Some(fields) = history
                    .features
                    .get_mut(index)
                    .and_then(Value::as_object_mut)
                {
                    // A two-offset fillet keeps its face order in its style.
                    match fields.get_mut("style").and_then(Value::as_object_mut) {
                        Some(style) => style.insert("flip".to_owned(), Value::Bool(true)),
                        None => fields.insert("flip".to_owned(), Value::Bool(true)),
                    };
                }
            }
            match replay(history, &[id], false)?.first() {
                Some(Ok(after)) if blend::cut_as(cuts, &body, &after.bodies) => {
                    flipped |= flip;
                    settled = true;
                    break;
                }
                Some(Err(why)) => failed = Some(why.clone()),
                _ => {}
            }
        }
        if !settled {
            return Err(match failed {
                Some(why) => format!("SolidCraft cannot cut it either way round: {why}"),
                None => {
                    "SolidCraft cuts it on other faces than the source either way round".to_owned()
                }
            });
        }
    }
    Ok(flipped)
}

/// What proving a pending feature settled.
enum Proven {
    /// The blend is proven and emitted, with `added` additional per-body operations; `changed`
    /// when it now does something else than in the replays so far: an unequal chamfer had to
    /// take SolidCraft's other face first, or it had no edges before.
    Bodies {
        added: usize,
        changed: bool,
    },
    /// A sweep path bound to the unique earlier body carrying all its edges.
    Path,
    /// A face profile's sketch rewritten on the other side of its plane, if it had to be, and
    /// the regions of it the face covers when they weren't known before.
    Sketch(Option<(Value, Option<Value>)>),
    /// A hole axis signed to enter the proven face.
    Hole(sketch::V3),
    InferredHole(String),
    /// Fields of a step on faces found by their planes: the face points and their body.
    Faces(Vec<(&'static str, Value)>),
}

/// `replay` of the history at `steps` for proving `blends`, with SolidCraft's faces when one of
/// them needs or may use them. When faces only may help ([`blend::Pending::may_use_faces`]) and
/// the replay with them fails, it is replayed without, so blends their edges prove still map.
fn replay_for(
    replay: &mut impl FnMut(&History, &[u64], bool) -> Replayed,
    history: &History,
    steps: &[u64],
    blends: &[blend::Pending],
) -> Replayed {
    let needed = blends.iter().any(|pending| {
        pending.face.as_ref().is_some_and(|f| !f.inferred_body) || pending.needs_faces()
    });
    let optional = !needed && blends.iter().any(blend::Pending::may_use_faces);
    // A replay cannot reach past an emboss SolidCraft has not named yet.
    let unnamed = history.features.iter().position(emboss::unnamed);
    let reached: Vec<u64> = steps
        .iter()
        .copied()
        .filter(|id| {
            unnamed.is_none_or(|unnamed| {
                history
                    .features
                    .iter()
                    .take(unnamed)
                    .any(|f| f.get("id").and_then(Value::as_u64) == Some(*id))
            })
        })
        .collect();
    if reached.is_empty() && !steps.is_empty() {
        return Ok(Vec::new());
    }
    let steps = reached.as_slice();
    let replayed = replay(history, steps, needed || optional);
    if optional && replayed.is_err() {
        return replay(history, steps, false);
    }
    replayed
}

/// Whether `mapped` is kept only if its result matches the source's.
fn judged_by_result(mapped: &Mapped) -> bool {
    matches!(mapped, Mapped::Feature(built) if built.get(extrude::BASE_FACE_RESULT).is_some())
}

/// Why a face extrude on an imported base is refused when no check of the source's result
/// applies to it.
const BASE_FACE_UNPROVEN: &str = "a face extrude on an imported base is not supported yet without a matching source result check";

/// Blocks the outcome `outcome` with `reason`, and makes it the first stop of the history if no
/// earlier feature is.
fn block_outcome(
    features: &mut [FeatureOutcome],
    first: &mut Option<(usize, String)>,
    outcome: usize,
    subject: &str,
    reason: &str,
) {
    if let Some(entry) = features.get_mut(outcome) {
        entry.status = FeatureStatus::Blocked;
        entry.reason = Some(reason.to_owned());
    }
    if first.as_ref().is_none_or(|(at, _)| outcome < *at) {
        *first = Some((outcome, format!("{subject}: {reason}")));
    }
}

/// Writes `proof`'s sketch, on the side `mirrored` says, over the sketch feature the history holds
/// for it. `false` when the history holds none.
fn rewrite_sketch(history: &mut History, proof: &face_profile::Proof, mirrored: bool) -> bool {
    let Ok((sketch, _)) = proof.sketch(mirrored) else {
        return false;
    };
    let Some(fields) = history
        .features
        .iter_mut()
        .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(proof.sketch))
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    for key in ["plane", "sketch"] {
        if let Some(value) = sketch.get(key) {
            fields.insert(key.to_owned(), value.clone());
        }
    }
    true
}

/// Tries each of `caps`, the other faces of the rebuilt body the same as the extrude's face, as
/// the face the extrude starts from, and keeps the first whose result `measure` finds matching
/// the source's. Without one the history is left as it was.
fn other_end_matching(
    history: &mut History,
    face: &face_profile::Proof,
    caps: &[face_profile::Cap],
    measure: &mut impl FnMut(&History, std::time::Duration) -> infer::Fit,
) -> Option<infer::Fit> {
    let at = history
        .features
        .iter()
        .position(|feature| feature.get("id").and_then(Value::as_u64) == Some(face.sketch))?;
    let original = history.features.get(at).cloned()?;
    for cap in caps {
        let Some(moved) = face.shifted(cap.shift) else {
            continue;
        };
        if !rewrite_sketch(history, &moved, cap.mirrored) {
            continue;
        }
        let trial = measure(history, infer::MEASURE_BUDGET);
        let matching = matches!(
            &trial,
            infer::Fit::Matches(found) if found.deviation.is_some_and(|deviation| deviation.within())
        );
        if matching {
            return Some(trial);
        }
    }
    if let Some(slot) = history.features.get_mut(at) {
        *slot = original;
    }
    None
}

/// Names the face of every emboss before position `before`, as SolidCraft picks it on its
/// replay of the history up to the emboss. The first one it cannot name is blocked and recorded
/// in `first`, and nothing from there on is named. `true` when any was named.
fn name_embosses(
    history: &mut History,
    outcomes: &mut [FeatureOutcome],
    before: usize,
    name_face: &mut impl FnMut(&History, u64) -> Result<String, String>,
    first: &mut Option<(usize, String)>,
) -> bool {
    let mut named = false;
    loop {
        let Some((at, feature)) = history
            .features
            .iter()
            .enumerate()
            .take(before)
            .find(|(_, feature)| emboss::unnamed(feature))
        else {
            return named;
        };
        let id = feature.get("id").and_then(Value::as_u64).unwrap_or(0);
        let subject = name(feature).unwrap_or("Emboss").to_owned();
        let source = history.sources.get(&id).copied().unwrap_or(0);
        if first.as_ref().is_some_and(|(stop, _)| source >= *stop) {
            return named;
        }
        match name_face(history, id) {
            Ok(face) => {
                let Some(fields) = history.features.get_mut(at).and_then(Value::as_object_mut)
                else {
                    return named;
                };
                fields.insert("face_names".to_owned(), json!([face]));
                named = true;
            }
            Err(why) => {
                let reason = format!(
                    "SolidCraft builds an emboss only on a face it has named on its replay, and it named none: {why}"
                );
                if let Some(outcome) = outcomes.get_mut(source) {
                    outcome.status = FeatureStatus::Blocked;
                    outcome.reason = Some(reason.clone());
                }
                first.get_or_insert((source, format!("{subject}: {reason}")));
                return named;
            }
        }
    }
}

/// Proves the input edges of every blend of a history that maps, on the bodies `replay`
/// gives for the history before each blend (`replay(history, after)` with the ids of the
/// features each blend follows), and names its body. A blend that cannot be proven blocks
/// the history with the reason; without a replay (`replay` returning `Err`) none can be.
///
/// Each emboss on a picked face takes SolidCraft's name for it from `name_face(history, id)`.
///
/// Then proves each cut to the next face that was written as through all ([`next_end`]). The
/// sides of a hole that drills both ways are settled first, since later proofs replay it.
pub(crate) fn prove_blends(
    mapping: &mut Mapping,
    mut replay: impl FnMut(&History, &[u64], bool) -> Replayed,
    measure: impl FnMut(&History, std::time::Duration) -> infer::Fit,
    mut result: impl FnMut(&mut History, u64, bool, ResultCheck) -> Result<infer::Fit, String>,
    checkpoint: impl FnMut(&History, u64, &str) -> Result<infer::Fit, String>,
    mut name_face: impl FnMut(&History, u64) -> Result<String, String>,
    // The state the source stores after a feature, asked for only when a chamfer needs it.
    mut own: impl FnMut(&str) -> Option<blend::OwnResult>,
) {
    // Strip private source geometry before any render or replay. It is kept only for the
    // proofs, paired with the exact emitted result checkpoint.
    let checks = take_result_samples(mapping);
    let mut pending = placed_start::take(mapping);
    // An end point shows the side of its hole, so those turn before any side is judged.
    let mut refused = hole_sides::settle_ends(mapping, &mut replay);
    refused.extend(placed_start::settle(mapping, &mut pending, &mut replay));
    let boxes = open_evidence::take(mapping);
    let mut stop = hole_sides::settle(mapping, &mut replay);
    prove_inputs(
        mapping,
        checks,
        &mut replay,
        measure,
        &mut result,
        checkpoint,
        &mut name_face,
        &mut own,
    );
    // An earlier step may have had no edges to replay with until its proof.
    refused.extend(hole_sides::settle_ends(mapping, &mut replay));
    stop = stop
        .or_else(|| hole_sides::settle(mapping, &mut replay))
        .or_else(|| hole_sides::unsettled(mapping));
    hole_sides::stop_at(mapping, stop);
    refused.extend(placed_start::settle(mapping, &mut pending, &mut replay));
    refused.extend(placed_start::unsettled(pending));
    // Each stop ends the history before its step, so the earliest one holds.
    for stop in refused {
        hole_sides::stop_at(mapping, Some(stop));
    }
    next_end::prove(mapping, &mut result);
    open_evidence::refuse(mapping, &boxes, &mut result);
    late_join::prove(mapping, &mut result);
}

/// What the result of one step is compared for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ResultCheck {
    /// The shape after a reduced to-shape sweep, or after a step that follows an open join.
    Shape,
    /// That an outside cut leaves nothing beyond its region.
    Outside,
    /// That a cut to the next face, written as through all, cut nothing behind that face.
    NextCut,
    /// That each cut of [`History::next_groups`] meets a wall that no other cut of it removes.
    NextGroup,
    /// That the same cut, ended at the next face, leaves the body the cut through everything does.
    NextWitness,
    /// That the bodies after a step fill the box the file stores there.
    StepBox(dutchman_core::design_history::states::measures::Corners),
    /// That the same cut runs through nothing but the first stretch of material ahead of a
    /// sketch that starts outside the bodies.
    NextStretch,
    /// Writes a cut to the next face, which has material behind that face, to end at the flat
    /// face it leaves through, where that leaves the same bodies.
    NextExit,
    /// That the faces a join makes are faces of the finished body ([`late_join::walls`]).
    FinishedFaces,
}

/// Removes the private result samples from the rows of a history and returns them by row id.
fn take_result_samples(mapping: &mut Mapping) -> Vec<(u64, Value)> {
    let mut checks = Vec::new();
    if let Ok(history) = &mut mapping.result {
        for feature in &mut history.features {
            if let Some(fields) = feature.as_object_mut() {
                if let Some(samples) = fields.remove(extrude::RESULT_SAMPLES) {
                    if let Some(id) = fields.get("id").and_then(Value::as_u64) {
                        checks.push((id, samples));
                    }
                }
            }
        }
    }
    checks
}

#[allow(clippy::too_many_arguments)]
fn prove_inputs(
    mapping: &mut Mapping,
    mut checks: Vec<(u64, Value)>,
    mut replay: impl FnMut(&History, &[u64], bool) -> Replayed,
    measure: impl FnMut(&History, std::time::Duration) -> infer::Fit,
    result: &mut impl FnMut(&mut History, u64, bool, ResultCheck) -> Result<infer::Fit, String>,
    checkpoint: impl FnMut(&History, u64, &str) -> Result<infer::Fit, String>,
    name_face: &mut impl FnMut(&History, u64) -> Result<String, String>,
    own: &mut impl FnMut(&str) -> Option<blend::OwnResult>,
) {
    prove_blend_inputs(
        mapping,
        &mut replay,
        measure,
        result,
        checkpoint,
        name_face,
        own,
    );
    let Ok(history) = &mapping.result else {
        return;
    };
    checks.retain(|(id, _)| {
        history
            .features
            .iter()
            .any(|f| f.get("id").and_then(Value::as_u64) == Some(*id))
    });
    let ids: Vec<u64> = checks.iter().map(|(id, _)| *id).collect();
    if ids.is_empty() {
        return;
    }
    let rebuilt = replay(history, &ids, false);
    let failed = checks.iter().enumerate().find_map(|(at, (id, samples))| {
        let matches = rebuilt
            .as_ref()
            .ok()
            .and_then(|steps| steps.get(at))
            .and_then(|step| step.as_ref().ok())
            .is_some_and(|step| {
                samples
                    .as_array()
                    .filter(|rows| !rows.is_empty())
                    .is_some_and(|rows| {
                        rows.iter().all(|sample| {
                            sketch::v3(Some(sample)).is_some_and(|point| {
                                blend::result_sample_matches(point, &step.bodies)
                            })
                        })
                    })
            });
        (!matches)
            .then(|| history.sources.get(id).copied())
            .flatten()
    });
    if let Some(source) = failed {
        shorten(mapping, source, format!("source feature {}: the prescribed extrusion start, direction, and draft cannot be proven against its stored result edge samples; the whole body is compared, so an earlier step can be the cause; no alternative draft reference or sign was tried; keep the original geometry", source.saturating_add(1)));
    }
}

fn prove_blend_inputs(
    mapping: &mut Mapping,
    mut replay: impl FnMut(&History, &[u64], bool) -> Replayed,
    mut measure: impl FnMut(&History, std::time::Duration) -> infer::Fit,
    result: &mut impl FnMut(&mut History, u64, bool, ResultCheck) -> Result<infer::Fit, String>,
    mut checkpoint: impl FnMut(&History, u64, &str) -> Result<infer::Fit, String>,
    name_face: &mut impl FnMut(&History, u64) -> Result<String, String>,
    own: &mut impl FnMut(&str) -> Option<blend::OwnResult>,
) {
    let Ok(history) = &mut mapping.result else {
        return;
    };
    let mut first = None;
    let before = history
        .blends
        .first()
        .map_or(usize::MAX, |pending| pending.feature);
    name_embosses(
        history,
        &mut mapping.features,
        before,
        name_face,
        &mut first,
    );
    if history.blends.is_empty() {
        if let Some((source, reason)) = first {
            shorten(mapping, source, reason);
        }
        return;
    }
    let after: Vec<Option<u64>> = history
        .blends
        .iter()
        .map(|pending| {
            pending
                .feature
                .checked_sub(1)
                .and_then(|before| history.features.get(before))
                .and_then(|feature| feature.get("id"))
                .and_then(Value::as_u64)
        })
        .collect();
    let steps: Vec<u64> = after.iter().flatten().copied().collect();
    let mut replayed = if steps.is_empty() {
        Ok(Vec::new())
    } else {
        replay_for(&mut replay, history, &steps, &history.blends)
    };
    let blends = std::mem::take(&mut history.blends);
    let mut step = 0usize;
    let mut inserted = 0usize;
    let mut own_results: BTreeMap<String, Option<std::sync::Arc<blend::OwnResult>>> =
        BTreeMap::new();
    let mut unproven = Vec::new();
    // Face extrudes on an imported base before the last feature that builds, with no source
    // result after them: each is judged with the last one's check.
    let mut deferred: Vec<(usize, String)> = Vec::new();
    for (index, (pending, marker)) in blends.iter().zip(&after).enumerate() {
        if name_embosses(
            history,
            &mut mapping.features,
            pending.feature.saturating_add(inserted),
            name_face,
            &mut first,
        ) {
            let remaining: Vec<u64> = after.iter().skip(index).flatten().copied().collect();
            let later = blends.get(index..).unwrap_or_default();
            replayed = replay_for(&mut replay, history, &remaining, later);
            step = 0;
        }
        // Other proven caps of the imported base, checked against the source result.
        let mut caps: Vec<face_profile::Cap> = Vec::new();
        let marked = |key: &str| {
            history
                .features
                .get(pending.feature.saturating_add(inserted))
                .is_some_and(|feature| feature.get(key).is_some())
        };
        // A face proof of a marked feature leaves the result check to the pending made for it.
        let result_marked = marked(extrude::OUTSIDE_RESULT)
            || marked(extrude::SPLIT_RESULT)
            || marked(extrude::CURVED_OFFSET_RESULT);
        let result_only = result_marked && pending.result_only();
        let outside = result_only && marked(extrude::OUTSIDE_RESULT);
        let result_waits = result_marked && !result_only;
        // An offset from a curved face is proven by the result alone.
        let curved_offset = history
            .features
            .get(pending.feature.saturating_add(inserted))
            .filter(|_| result_only)
            .and_then(|feature| feature.get(extrude::CURVED_OFFSET_RESULT))
            .map(extrude::curved_offset_refusal);
        let proven = if result_only {
            if marker.is_some() {
                step = step.saturating_add(1);
            }
            Ok(Proven::Sketch(None))
        } else {
            match (marker, &replayed) {
                (None, _) => Err(if pending.path {
                    "no feature before it builds a body carrying its path".to_owned()
                } else {
                    "no feature before it builds a body to blend".to_owned()
                }),
                (Some(_), Err(why)) => Err(if !pending.path && !pending.edges.is_empty() {
                    format!("its stored input edges cannot be matched to the rebuilt body because SolidCraft replay is unavailable: {why}")
                } else {
                    format!("its input edges are found only on SolidCraft's replay of the history before it, and there is none: {why}")
                }),
                (Some(_), Ok(bodies)) => {
                    let at = bodies.get(step);
                    step = step.saturating_add(1);
                    match at {
                    Some(Ok(before)) => match &pending.face {
                        None => blend::prove(pending, &before.bodies, &before.faces).map_err(|reason| {
                            let source = marker.and_then(|id| history.sources.get(&id)).and_then(|row| row.checked_add(1));
                            blend::at_rebuilt_feature(reason, source)
                        }).and_then(
                            |selections| {
                                if pending.path {
                                    let [selection] = selections.as_slice() else {
                                        return Err("its input edge path crosses several rebuilt bodies, which is not supported yet".to_owned());
                                    };
                                    let fields = history.features
                                        .get_mut(pending.feature.saturating_add(inserted))
                                        .and_then(Value::as_object_mut)
                                        .ok_or("the mapped sweep is missing")?;
                                    fields.insert("path_body".to_owned(), json!(selection.body));
                                    fields.insert("path_edges".to_owned(), json!(selection.points));
                                    return Ok(Proven::Path);
                                }
                                let mut from_stored = None;
                                let cuts = pending
                                    .unequal
                                    .as_ref()
                                    .map(|unequal| {
                                        let source = mapping
                                            .features
                                            .get(pending.outcome)
                                            .and_then(|outcome| outcome.source_id.clone());
                                        let inputs = blend::cut_inputs(
                                            pending,
                                            &selections,
                                            &before.bodies,
                                        )?;
                                        blend::cuts_with_result(
                                            unequal,
                                            &inputs,
                                            &before.bodies,
                                            &before.faces,
                                            |why| {
                                                let source = source?;
                                                let found = own_results
                                                    .entry(source.clone())
                                                    .or_insert_with(|| {
                                                        own(&source).map(std::sync::Arc::new)
                                                    })
                                                    .clone();
                                                // Used when the cuts below succeed: only then
                                                // did it decide a side.
                                                if found.is_some() {
                                                    from_stored = Some(why.to_owned());
                                                }
                                                found
                                            },
                                        )
                                    })
                                    .transpose()?;
                                let added = selections.len().saturating_sub(1);
                                let at = pending.feature.saturating_add(inserted);
                                // A pick known only by its curve gives no point to write before
                                // this proof, so every replay so far ran this blend without edges.
                                let unfilled = history
                                    .features
                                    .get(at)
                                    .and_then(|feature| feature.get("edges"))
                                    .and_then(Value::as_array)
                                    .is_some_and(Vec::is_empty);
                                split_blend(history, at, pending.outcome, selections)?;
                                let flipped = match cuts {
                                    Some(cuts) => {
                                        orient_unequal(history, at, added, &cuts, &mut replay)?
                                    }
                                    None => false,
                                };
                                if let Some(why) = from_stored {
                                    history.stored_side.get_or_insert_with(|| {
                                        (pending.outcome, format!("{}: {why}", pending.subject))
                                    });
                                }
                                Ok(Proven::Bodies {
                                    added,
                                    changed: flipped || unfilled,
                                })
                            },
                        ),
                        Some(face) if face.datum_entry => {
                            face_profile::prove_datum_entry(face, before).map(Proven::Hole)
                        }
                        Some(
                            face @ face_profile::Proof {
                                carried: Some(carried),
                                ..
                            },
                        ) => face_profile::carried::find(face, carried, before).map(|found| {
                            match found {
                                face_profile::carried::Found::Sketch { sketch, profiles } => {
                                    Proven::Sketch(Some((sketch, Some(profiles))))
                                }
                                face_profile::carried::Found::Fields(fields) => {
                                    Proven::Faces(fields)
                                }
                            }
                        }),
                        Some(face) if face.inferred_target => {
                            face_profile::infer_hole_target(face, before).map(Proven::InferredHole)
                        }
                        Some(face) => {
                            let found = face_profile::prove_for_outcome(
                                face, before, mapping.features.get_mut(pending.outcome),
                            );
                            let on_base = history
                                .features
                                .get(pending.feature.saturating_add(inserted))
                                .is_some_and(|feature| {
                                    feature.get(extrude::BASE_FACE_RESULT).is_some()
                                });
                            if found.is_ok() && on_base {
                                caps = face_profile::caps(face, before);
                            }
                            found.and_then(|mirrored| {
                                if let Some(direction) = face.entry_direction(mirrored)? {
                                    Ok(Proven::Hole(direction))
                                } else if mirrored && face.transform_refusal.is_none() {
                                    face.sketch(true)
                                        .map(|(sketch, _)| Proven::Sketch(Some((sketch, None))))
                                } else {
                                    Ok(Proven::Sketch(None))
                                }
                            })
                        }
                    },
                    Some(Err(why)) => Err(format!(
                        "SolidCraft cannot replay the history before it: {why}"
                    )),
                    None => {
                        Err("SolidCraft's replay of the history before it is missing".to_owned())
                    }
                }
                }
            }
        };
        let proven = proven.map_err(|reason| {
            pending
                .face
                .as_ref()
                .and_then(|face| face.transform_refusal)
                .map_or(reason, str::to_owned)
        });
        // A last blend whose edges the proof cannot pin down: measure the nearby rebuilt edges.
        let proven = match proven {
            Err(reason) if pending.face.is_none() && reason.starts_with(blend::UNPROVEN) => {
                let at = pending.feature.saturating_add(inserted);
                let bodies = replayed
                    .as_ref()
                    .ok()
                    .and_then(|steps| steps.get(step.saturating_sub(1)))
                    .and_then(|replay| replay.as_ref().ok())
                    .map(|replay| &replay.bodies);
                match bodies.and_then(|bodies| {
                    infer::edges(history, at, pending.outcome, pending, bodies, &mut measure)
                }) {
                    Some(Ok((selections, inferred))) => {
                        let added = selections.len().saturating_sub(1);
                        split_blend(history, at, pending.outcome, selections).map(|()| {
                            for id in history
                                .features
                                .iter()
                                .skip(at)
                                .take(added.saturating_add(1))
                                .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
                            {
                                history.measured.insert(id, "profile region");
                            }
                            if let Some(outcome) = mapping.features.get_mut(pending.outcome) {
                                outcome.inferred = Some(inferred);
                            }
                            Proven::Bodies {
                                added,
                                changed: false,
                            }
                        })
                    }
                    Some(Err(why)) => Err(format!("{reason}; {why}")),
                    None => Err(reason),
                }
            }
            proven => proven,
        };
        if let Some(unequal) = pending.unequal.as_ref().filter(|u| u.fillet) {
            if let Some(outcome) = mapping.features.get_mut(pending.outcome) {
                outcome.fillet_order_evidence = Some(
                    if proven.is_ok() {
                        unequal.evidence
                    } else {
                        "none"
                    }
                    .to_owned(),
                );
            }
        }
        // The face of a face extrude on an imported base may be recorded at either end of a prism
        // of that profile. When the next feature starts from a face the extrude must have
        // grown, the extrude is written from the end that puts its own end on that face. The
        // last extrude has the source's result to say so instead.
        let proven = match (proven, &pending.face) {
            (Ok(Proven::Sketch(current)), Some(face)) if !caps.is_empty() => {
                let length = history
                    .features
                    .get(pending.feature.saturating_add(inserted))
                    .filter(|feature| {
                        feature
                            .get(extrude::BASE_FACE_RESULT)
                            .and_then(Value::as_bool)
                            == Some(false)
                    })
                    .and_then(|feature| feature.get(extrude::BASE_FACE_LENGTH))
                    .and_then(Value::as_f64);
                let next = blends
                    .get(index.saturating_add(1))
                    .and_then(|p| p.face.as_ref());
                let chosen = length.zip(next).and_then(|(length, next)| {
                    face_profile::cap_ending_at(face, current.is_some(), &caps, length, next)
                });
                match chosen {
                    Some(Some(cap)) => match face
                        .shifted(cap.shift)
                        .map(|moved| moved.sketch(cap.mirrored))
                    {
                        Some(Ok((sketch, _))) => {
                            let profiles = current.and_then(|(_, profiles)| profiles);
                            Ok(Proven::Sketch(Some((sketch, profiles))))
                        }
                        _ => Ok(Proven::Sketch(current)),
                    },
                    _ => Ok(Proven::Sketch(current)),
                }
            }
            (proven, _) => proven,
        };
        let admitted = proven.is_ok();
        let inferred_hole = matches!(&proven, Ok(Proven::InferredHole(_)));
        if !admitted {
            unproven.push(pending.clone());
        }
        match proven {
            Ok(proven @ (Proven::Bodies { .. } | Proven::Path)) => {
                let (added, changed) = match proven {
                    Proven::Bodies { added, changed } => (added, changed),
                    _ => (0, true),
                };
                inserted = inserted.saturating_add(added);
                if (added > 0 || changed) && index.saturating_add(1) < blends.len() {
                    // Later blends must see all per-body operations, including earlier
                    // radius groups, as written. Their original last IDs remain rollback markers.
                    let remaining: Vec<u64> = after
                        .iter()
                        .skip(index.saturating_add(1))
                        .flatten()
                        .copied()
                        .collect();
                    let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                    replayed = replay_for(&mut replay, history, &remaining, later);
                    step = 0;
                }
            }
            // The face's sketch on the other side, which runs along the face's outward normal.
            Ok(Proven::Sketch(mirrored)) => {
                let id = pending.face.as_ref().map(|face| face.sketch);
                let target = history
                    .features
                    .iter_mut()
                    .find(|feature| feature.get("id").and_then(Value::as_u64) == id);
                if let (Some((mirrored, profiles)), Some(target)) = (mirrored, target) {
                    for key in ["plane", "sketch"] {
                        if let (Some(value), Some(fields)) =
                            (mirrored.get(key), target.as_object_mut())
                        {
                            fields.insert(key.to_owned(), value.clone());
                        }
                    }
                    if let (Some(profiles), Some(fields)) = (
                        profiles,
                        history
                            .features
                            .get_mut(pending.feature.saturating_add(inserted))
                            .and_then(Value::as_object_mut),
                    ) {
                        fields.insert("profiles".to_owned(), profiles);
                    }
                    if let Some(feature) = history
                        .features
                        .get_mut(pending.feature.saturating_add(inserted))
                        .filter(|_| pending.face.as_ref().is_some_and(|face| face.world_side))
                    {
                        extrude::turn_travel(feature);
                    }
                    // A one-sided partial revolve was signed for the assumed side.
                    if let Some(fields) = history
                        .features
                        .get_mut(pending.feature.saturating_add(inserted))
                        .and_then(Value::as_object_mut)
                        .filter(|fields| fields.contains_key(revolve::FACE_SIDE))
                    {
                        if let Some(angle) = fields.get("angle").and_then(Value::as_str) {
                            let flipped = revolve::negated(angle);
                            fields.insert("angle".to_owned(), json!(flipped));
                        }
                        let offered = fields
                            .get(live::NAMES)
                            .and_then(|names| names.get("angle"))
                            .and_then(Value::as_str)
                            .map(revolve::negated);
                        if let Some(offered) = offered {
                            live::offer(fields, "angle", offered);
                        }
                    }
                    let start = pending.face.as_ref().and_then(|face| face.mirrored_start);
                    if let (Some(start), Some(id)) = (start, id) {
                        extrude::restate_start(&mut history.features, id, start);
                    }
                    if index.saturating_add(1) < blends.len() {
                        // The extrude now runs the other way, so later proofs need a replay
                        // of the history as it will be written, not the one before the flip.
                        let remaining: Vec<u64> = after
                            .iter()
                            .skip(index.saturating_add(1))
                            .flatten()
                            .copied()
                            .collect();
                        let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                        replayed = replay_for(&mut replay, history, &remaining, later);
                        step = 0;
                    }
                }
            }
            Ok(Proven::InferredHole(body)) => {
                let target = history
                    .features
                    .get_mut(pending.feature.saturating_add(inserted))
                    .and_then(Value::as_object_mut);
                if let Some(fields) = target {
                    fields.insert("body".to_owned(), json!(body));
                }
                if index.saturating_add(1) < blends.len() {
                    let remaining: Vec<u64> = after
                        .iter()
                        .skip(index.saturating_add(1))
                        .flatten()
                        .copied()
                        .collect();
                    let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                    replayed = replay_for(&mut replay, history, &remaining, later);
                    step = 0;
                }
            }
            Ok(Proven::Faces(found)) => {
                if let Some(fields) = history
                    .features
                    .get_mut(pending.feature.saturating_add(inserted))
                    .and_then(Value::as_object_mut)
                {
                    for (key, value) in found {
                        fields.insert(key.to_owned(), value);
                    }
                }
                if index.saturating_add(1) < blends.len() {
                    // Later proofs need the bodies this step leaves, now that it has its faces.
                    let remaining: Vec<u64> = after
                        .iter()
                        .skip(index.saturating_add(1))
                        .flatten()
                        .copied()
                        .collect();
                    let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                    replayed = replay_for(&mut replay, history, &remaining, later);
                    step = 0;
                }
            }
            Ok(Proven::Hole(direction)) => {
                let target = history
                    .features
                    .get_mut(pending.feature.saturating_add(inserted));
                let value = serde_json::json!(direction);
                if let Some(fields) = target.and_then(Value::as_object_mut) {
                    let changed = fields.get("direction") != Some(&value);
                    fields.insert("direction".to_owned(), value);
                    if changed && index.saturating_add(1) < blends.len() {
                        let remaining: Vec<u64> = after
                            .iter()
                            .skip(index.saturating_add(1))
                            .flatten()
                            .copied()
                            .collect();
                        let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                        replayed = replay_for(&mut replay, history, &remaining, later);
                        step = 0;
                    }
                }
            }
            Err(reason) => {
                if let Some(outcome) = mapping.features.get_mut(pending.outcome) {
                    outcome.status = FeatureStatus::Blocked;
                    outcome.reason = Some(reason.clone());
                }
                first.get_or_insert_with(|| {
                    (pending.outcome, format!("{}: {reason}", pending.subject))
                });
            }
        }
        let at = pending.feature.saturating_add(inserted);
        if let Some(fields) = history.features.get_mut(at).and_then(Value::as_object_mut) {
            fields.remove(revolve::FACE_SIDE);
            if !result_waits {
                fields.remove(extrude::OUTSIDE_RESULT);
                fields.remove(extrude::SPLIT_RESULT);
                fields.remove(extrude::CURVED_OFFSET_RESULT);
            }
        }
        let shape_result = history
            .features
            .get_mut(at)
            .and_then(Value::as_object_mut)
            .filter(|_| !result_waits)
            .and_then(|fields| fields.remove(extrude::SHAPE_RESULT))
            .and_then(|v| v.as_bool());
        let hole_result = history
            .features
            .get_mut(at)
            .and_then(Value::as_object_mut)
            .and_then(|fields| fields.remove(hole::ENTRY_RESULT))
            .and_then(|v| v.as_bool());
        if let Some(fields) = history.features.get_mut(at).and_then(Value::as_object_mut) {
            fields.remove(extrude::BASE_FACE_LENGTH);
        }
        // A join in mid-history can have no stored body of its own: a later one proves it.
        let waits =
            admitted && outside && shape_result == Some(false) && late_join::waits(history, at);
        if waits {
            if let Some(id) = history
                .features
                .get(at)
                .and_then(|f| f.get("id"))
                .and_then(Value::as_u64)
            {
                history.late_joins.insert(id, pending.subject.clone());
            }
        }
        if admitted && !waits {
            if let Some(final_state) = shape_result.or(hole_result) {
                let id = history
                    .features
                    .get(at)
                    .and_then(|f| f.get("id"))
                    .and_then(Value::as_u64);
                let final_result = final_state && (hole_result.is_some() || history.stop.is_none());
                let fit = id
                    .map(|id| {
                        let check = if outside {
                            ResultCheck::Outside
                        } else {
                            ResultCheck::Shape
                        };
                        result(history, id, final_result, check)
                    })
                    .unwrap_or_else(|| Err("the mapped cut has no feature identifier".to_owned()));
                let subject = if history
                    .features
                    .get(at)
                    .and_then(|feature| feature.get("operation"))
                    .and_then(Value::as_str)
                    == Some("join")
                {
                    "an open profile join"
                } else {
                    "an outside cut"
                };
                let next = id.is_some_and(|id| history.next_ends.contains_key(&id));
                let why = if outside {
                    match fit {
                        Ok(infer::Fit::Differs(why)) if next => Some(next_end::differs(&why, false)),
                        Ok(infer::Fit::Matches(_)) => None,
                        Ok(infer::Fit::Exhausted(why)) => Some(why),
                        Ok(infer::Fit::Differs(why)) | Err(why) => Some(format!(
                            "{subject} is not proved against the recorded result or final solid; not supported yet: {why}"
                        )),
                        Ok(infer::Fit::Unknown) => Some(format!("{subject} is not proved against the recorded result or final solid; not supported yet: result verification is unavailable")),
                    }
                } else if hole_result.is_some() {
                    match fit {
                        Ok(infer::Fit::Matches(_)) => None,
                        Ok(infer::Fit::Exhausted(why)) => Some(why),
                        Ok(infer::Fit::Differs(why)) => Some(format!(
                            "its inferred hole entry differs from the source result: {why}"
                        )),
                        Ok(infer::Fit::Unknown) => {
                            Some("its inferred hole entry needs a verified final body".to_owned())
                        }
                        Err(why) => Some(format!(
                            "its inferred hole entry is not verified against the final body: {why}"
                        )),
                    }
                } else if let Some(refusal) = curved_offset {
                    match fit {
                        Ok(infer::Fit::Matches(_)) => None,
                        Ok(infer::Fit::Exhausted(why) | infer::Fit::Differs(why)) => {
                            Some(format!("{refusal}: {why}"))
                        }
                        Ok(infer::Fit::Unknown) | Err(_) => Some(refusal.to_owned()),
                    }
                } else {
                    match fit {
                    Ok(infer::Fit::Matches(_)) => None,
                    Ok(infer::Fit::Exhausted(why)) => Some(why),
                    Ok(infer::Fit::Differs(why)) => Some(format!("its reduced to-shape sweep differs from the source result: {why}")),
                    Ok(infer::Fit::Unknown) | Err(_) => Some("its reduced to-shape sweep needs a verified source checkpoint or final body".to_owned()),
                }
                };
                if let Some(why) = why {
                    if let Some(outcome) = mapping.features.get_mut(pending.outcome) {
                        outcome.status = FeatureStatus::Blocked;
                        outcome.reason = Some(why.clone());
                    }
                    first.get_or_insert((pending.outcome, why));
                }
            }
        }
        if let Some(fields) = history
            .features
            .get_mut(at)
            .and_then(Value::as_object_mut)
            .filter(|_| !result_waits)
        {
            fields.remove(extrude::OUTSIDE_BOUNDS);
            fields.remove(extrude::OUTSIDE_TARGETS);
            fields.remove(extrude::SEVERAL_RESULT);
            let note = fields.remove(extrude::OUTSIDE_NOTE);
            if let Some(note) = note.as_ref().and_then(Value::as_str) {
                mapping.notes.push(Severity::Info, &pending.subject, note);
                if note == STOPS_AT_FIRST_EXIT && index.saturating_add(1) < blends.len() {
                    // The cut keeps material the replay before it lacks, so later proofs need
                    // the history as it will be written.
                    let remaining: Vec<u64> = after
                        .iter()
                        .skip(index.saturating_add(1))
                        .flatten()
                        .copied()
                        .collect();
                    let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                    replayed = replay_for(&mut replay, history, &remaining, later);
                    step = 0;
                }
            }
        }
        if inferred_hole
            && mapping
                .features
                .get(pending.outcome)
                .is_some_and(|outcome| outcome.status == FeatureStatus::Mapped)
            // The hole on the other side of the sketch takes the same body.
            && pending.extra.is_none()
        {
            let note = if pending.face.as_ref().is_some_and(|f| f.inferred_body) {
                "its target body is not stated in the file; Dutchman used the only body at this point"
            } else {
                "its target face is not stated in the file; Dutchman used the one face at the hole positions"
            };
            mapping.notes.push(Severity::Info, &pending.subject, note);
        }
        let result_proof = history
            .features
            .get_mut(at)
            .and_then(Value::as_object_mut)
            .and_then(|fields| fields.remove(extrude::BASE_FACE_RESULT))
            .and_then(|value| value.as_bool());
        if admitted && result_proof.is_some() {
            // Matching the selected face on the imported base proves its boundary and
            // outward side, but not that the base and the feature share the source's
            // result frame. Never guess a translation: another face of the same shape is
            // taken only when the rebuilt result then matches the source's.
            let final_state = result_proof == Some(true) && history.stop.is_none();
            let mut fit = if final_state {
                Ok(measure(history, infer::MEASURE_BUDGET))
            } else {
                // Before the end, the source's own result after this feature is the check.
                let id = history
                    .features
                    .get(at)
                    .and_then(|feature| feature.get("id"))
                    .and_then(Value::as_u64);
                let source = mapping
                    .features
                    .get(pending.outcome)
                    .and_then(|outcome| outcome.source_id.as_deref());
                match id.zip(source) {
                    Some((id, source)) => checkpoint(history, id, source),
                    None => Err(NO_RESULT_AFTER.to_owned()),
                }
            };
            if final_state && matches!(fit, Ok(infer::Fit::Differs(_))) && !caps.is_empty() {
                if let Some(face) = &pending.face {
                    if let Some(kept) = other_end_matching(history, face, &caps, &mut measure) {
                        fit = Ok(kept);
                        if index.saturating_add(1) < blends.len() {
                            let remaining: Vec<u64> = after
                                .iter()
                                .skip(index.saturating_add(1))
                                .flatten()
                                .copied()
                                .collect();
                            let later = blends.get(index.saturating_add(1)..).unwrap_or_default();
                            replayed = replay_for(&mut replay, history, &remaining, later);
                            step = 0;
                        }
                    }
                }
            }
            if result_proof == Some(false) && matches!(&fit, Err(why) if why == NO_RESULT_AFTER) {
                // The source states no result after this step: it is judged with the check
                // of the last face extrude of the history.
                deferred.push((pending.outcome, pending.subject.clone()));
                continue;
            }
            let refusal = base_face_refusal(fit);
            // Only the check against the final shape judges the steps deferred to it.
            let earlier = if final_state {
                std::mem::take(&mut deferred)
            } else {
                Vec::new()
            };
            if let Some(reason) = refusal {
                for (outcome, subject) in &earlier {
                    block_outcome(
                        &mut mapping.features,
                        &mut first,
                        *outcome,
                        subject,
                        &reason,
                    );
                }
                block_outcome(
                    &mut mapping.features,
                    &mut first,
                    pending.outcome,
                    &pending.subject,
                    &reason,
                );
            }
        }
    }
    // No later result check came to judge these.
    let unjudged = base_face_refusal(Err(NO_RESULT_AFTER.to_owned()));
    for (outcome, subject) in std::mem::take(&mut deferred) {
        block_outcome(
            &mut mapping.features,
            &mut first,
            outcome,
            &subject,
            unjudged.as_deref().unwrap_or(BASE_FACE_UNPROVEN),
        );
    }
    name_embosses(
        history,
        &mut mapping.features,
        usize::MAX,
        name_face,
        &mut first,
    );
    if first.is_some() {
        history.blends = unproven;
    }
    if let Some((source, reason)) = refuse_unread_picks(mapping, &blends, first, measure) {
        shorten(mapping, source, reason);
    }
}

/// The source stores no result after a feature, so there is nothing to check it against.
pub(crate) const NO_RESULT_AFTER: &str = "the source states no result after this feature";

/// Why a face extrude on an imported base is refused after `fit`, its comparison with the
/// source's result; `None` when the surfaces match.
fn base_face_refusal(fit: Result<infer::Fit, String>) -> Option<String> {
    const REFUSAL: &str = "a face extrude on an imported base is not supported yet without a matching source result check";
    let why = match fit {
        Ok(infer::Fit::Matches(measure)) => match measure.deviation {
            Some(deviation) if deviation.within() => return None,
            Some(deviation) => Some(format!("surfaces differ by {:.6} mm", deviation.max)),
            None => None,
        },
        Ok(infer::Fit::Differs(why)) | Err(why) => Some(why),
        // A spent work budget names itself; it is not a source mismatch.
        Ok(infer::Fit::Exhausted(why)) => return Some(why),
        Ok(infer::Fit::Unknown) => None,
    };
    Some(why.map_or_else(|| REFUSAL.to_owned(), |why| format!("{REFUSAL}: {why}")))
}

/// Where the history stops once the blends with unread edge picks are judged, given where it
/// stops (`first`) without them. Such a blend may round fewer edges than the source did, so it
/// stays only in a history that runs to its end and whose rebuilt part `measure` finds to match
/// the source's final shape: its surfaces, and its number of faces, because a small edge left
/// sharp can lie within the surfaces' allowance.
fn refuse_unread_picks(
    mapping: &mut Mapping,
    blends: &[blend::Pending],
    first: Option<(usize, String)>,
    mut measure: impl FnMut(&History, std::time::Duration) -> infer::Fit,
) -> Option<(usize, String)> {
    let unread: Vec<(&blend::Pending, usize, usize)> = blends
        .iter()
        .filter_map(|pending| {
            let (unread, listed) = pending.unread_picks()?;
            Some((pending, unread, listed))
        })
        .filter(|(pending, _, _)| {
            first
                .as_ref()
                .is_none_or(|(source, _)| pending.outcome < *source)
        })
        .collect();
    let Some((earliest, _, _)) = unread.first() else {
        return first;
    };
    let source = earliest.outcome;
    let fit = match &mapping.result {
        Ok(history) if first.is_none() && history.stop.is_none() => {
            measure(history, infer::MEASURE_BUDGET)
        }
        _ => infer::Fit::Differs("the history stops at a later step".to_owned()),
    };
    let why = match fit {
        infer::Fit::Matches(measure) => match measure.deviation {
            Some(deviation) if !deviation.within() => {
                Some(format!("surfaces differ by {:.6} mm", deviation.max))
            }
            Some(deviation) => match deviation.faces {
                Some((rebuilt, original)) if rebuilt == original => None,
                Some((rebuilt, original)) => Some(format!(
                    "it has {rebuilt} faces and the original {original}"
                )),
                None => Some("the faces were not counted".to_owned()),
            },
            None => Some("the surfaces were not compared".to_owned()),
        },
        infer::Fit::Differs(why) | infer::Fit::Exhausted(why) => Some(why),
        infer::Fit::Unknown => Some("no comparison is available".to_owned()),
    };
    let mut stop = None;
    for (pending, unread, listed) in unread {
        let Some(why) = &why else {
            mapping.notes.push(
                Severity::Info,
                &pending.subject,
                format!(
                    "{unread} of its {listed} selected edges could not be read from the file; \
                     the rebuilt part matches the original without them"
                ),
            );
            continue;
        };
        let reason = format!(
            "{unread} of its {listed} selected edges could not be read from the file, which is \
             supported only when the rebuilt part matches the original: {why}"
        );
        if let Some(outcome) = mapping.features.get_mut(pending.outcome) {
            outcome.status = FeatureStatus::Blocked;
            outcome.reason = Some(reason.clone());
        }
        if pending.outcome == source {
            stop.get_or_insert_with(|| (source, format!("{}: {reason}", pending.subject)));
        }
    }
    stop.or(first)
}

/// Maps, just before `feature`, each sketch it uses that the source keeps without a timeline
/// row (`bound` holds those that have one) and that is not mapped yet, so the feature finds it.
/// A sketch that does not map is left for the feature to refuse with its own reason.
/// `bound_spatial` holds the 3D sketches a timeline row binds, and is `None` when the other 3D
/// sketches are not mapped this way (before 0.44, or when no sketch with an unstated plane was
/// left out).
fn map_unbound_sketches(
    feature: &Value,
    bound: &std::collections::BTreeSet<String>,
    bound_spatial: Option<&std::collections::BTreeSet<String>>,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    references: &mut History,
) {
    let mut used = Vec::new();
    collect_strings(operation(feature), &mut used);
    for id in used {
        let planar = !bound.contains(&id) && !ctx.sketches.contains_key(&id);
        let (sketch, mapped) = match ctx.row("sketches", &id) {
            Some(sketch) if planar => {
                let source = serde_json::json!({"name": sketch.get("name")});
                let definition = serde_json::json!({"sketch": {"kind": "planar", "sketch": id}});
                (sketch, sketch::map(&source, &definition, ctx, report))
            }
            Some(_) => continue,
            None => {
                let Some(sketch) = ctx.row("spatial_sketches", &id) else {
                    continue;
                };
                if bound_spatial.is_none_or(|bound| bound.contains(&id))
                    || ctx.spatial.contains_key(&id)
                {
                    continue;
                }
                let source = serde_json::json!({"name": sketch.get("name")});
                let definition = serde_json::json!({"sketch": id});
                (sketch, spatial::map(&source, &definition, ctx, report))
            }
        };
        let Ok(mut mapped) = mapped else {
            continue;
        };
        let name = ctx.unique_name(&mapped, history.features.iter());
        if let Some(fields) = mapped.as_object_mut() {
            fields.insert("name".to_owned(), Value::String(name));
        }
        if let Some(id) = mapped.get("id").and_then(Value::as_u64) {
            note_visibility(history, sketch, id);
        }
        references.features.push(mapped.clone());
        history.features.push(mapped);
    }
}

/// Every string in `value`, depth first.
fn collect_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect_strings(item, out)),
        Value::Object(fields) => fields.values().for_each(|item| collect_strings(item, out)),
        _ => {}
    }
}

/// The source rows whose bodies a check confirmed against the source's, each on its own: a check
/// of one step adds only that step.
pub(crate) type Confirmed = BTreeSet<usize>;

/// Marks each kept source row that builds or edits a body and isn't `confirmed` as unchecked,
/// and counts them. Sketches make no body, and an import is the source's own geometry.
pub(crate) fn mark_unchecked(mapping: &mut Mapping, confirmed: &Confirmed) -> usize {
    let Ok(history) = &mapping.result else {
        return 0;
    };
    let rows: BTreeSet<usize> = history
        .features
        .iter()
        .filter(|feature| {
            !matches!(
                feature.get("type").and_then(Value::as_str),
                Some("sketch" | "import")
            )
        })
        .filter_map(|feature| history.sources.get(&feature.get("id")?.as_u64()?).copied())
        .collect();
    let mut count = 0;
    for (index, feature) in mapping.features.iter_mut().enumerate() {
        feature.body_unchecked = feature.status == FeatureStatus::Mapped
            && !feature.reapplied
            && rows.contains(&index)
            && !confirmed.contains(&index);
        count += usize::from(feature.body_unchecked);
    }
    count
}

/// A field that a later source row changed in a feature written before it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edit {
    feature: u64,
    key: String,
    held: Option<Value>,
}

impl Edit {
    /// The top-level fields that differ between `before` and `after`, two lists of one length.
    pub(crate) fn between(before: &[Value], after: &[Value]) -> Vec<Self> {
        let mut edits = Vec::new();
        for (old, new) in before.iter().zip(after) {
            let (Some(id), Some(old), Some(new)) = (
                new.get("id").and_then(Value::as_u64),
                old.as_object(),
                new.as_object(),
            ) else {
                continue;
            };
            let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
            for key in keys {
                if old.get(key) != new.get(key) {
                    edits.push(Self {
                        feature: id,
                        key: key.clone(),
                        held: old.get(key).cloned(),
                    });
                }
            }
        }
        edits
    }

    fn undo(self, features: &mut [Value]) {
        let fields = features
            .iter_mut()
            .find(|row| row.get("id").and_then(Value::as_u64) == Some(self.feature))
            .and_then(Value::as_object_mut);
        if let Some(fields) = fields {
            match self.held {
                Some(held) => fields.insert(self.key, held),
                None => fields.remove(&self.key),
            };
        }
    }
}

/// The source rows before the first stop of the corners that made no feature of their own.
pub(crate) fn unchanged_corners(mapping: &Mapping) -> Vec<usize> {
    let mut rows = corners(mapping, "sheet_metal_corner");
    rows.extend(corners(mapping, "sheet_metal_closed_corner"));
    rows
}

fn corners(mapping: &Mapping, kind: &str) -> Vec<usize> {
    mapping
        .features
        .iter()
        .take_while(|feature| feature.status != FeatureStatus::Blocked)
        .enumerate()
        .filter(|(_, feature)| feature.kind == kind && feature.status == FeatureStatus::NotNeeded)
        .map(|(index, _)| index)
        .collect()
}

/// Marks each corner read as changing no shape whose body no check compared, and counts them.
pub(crate) fn mark_unchecked_corners(mapping: &mut Mapping, confirmed: &Confirmed) -> usize {
    let why = "read as changing no shape; its body was not compared";
    mark_corners(mapping, confirmed, "sheet_metal_corner", why)
}

/// Marks each corner written with its flanges whose body no check compared, and counts them.
pub(crate) fn mark_unchecked_closed_corners(mapping: &mut Mapping, confirmed: &Confirmed) -> usize {
    let why = "written with its flanges; its body was not compared";
    mark_corners(mapping, confirmed, "sheet_metal_closed_corner", why)
}

fn mark_corners(mapping: &mut Mapping, confirmed: &Confirmed, kind: &str, why: &str) -> usize {
    if mapping.result.is_err() {
        return 0;
    }
    let mut count = 0;
    for index in corners(mapping, kind) {
        if confirmed.contains(&index) {
            continue;
        }
        if let Some(feature) = mapping.features.get_mut(index) {
            feature.body_unchecked = true;
            feature.reason = Some(why.to_owned());
            count += 1;
        }
    }
    count
}

/// Counts again what `history` holds, after steps were left out of it.
fn recount(history: &mut History, features: &[FeatureOutcome]) {
    history.mapped = features
        .iter()
        .filter(|feature| {
            matches!(
                feature.status,
                FeatureStatus::Mapped | FeatureStatus::NotNeeded
            )
        })
        .count();
    history.not_needed = features
        .iter()
        .filter(|feature| feature.status == FeatureStatus::NotNeeded)
        .count();
    history.reapplied = features
        .iter()
        .filter(|feature| feature.status == FeatureStatus::Mapped && feature.reapplied)
        .count();
}

/// Leaves the source rows `dropped` out of a history that [`shorten`] cut after them. Their
/// sketches stay as every other sketch does.
pub(crate) fn leave_out(mapping: &mut Mapping, dropped: &BTreeSet<usize>, reason: &str) {
    if dropped.is_empty() {
        return;
    }
    let Ok(history) = &mut mapping.result else {
        return;
    };
    history.drop_rows(dropped);
    history.unname_body_groups(&mut mapping.notes);
    for (index, feature) in mapping.features.iter_mut().enumerate() {
        if dropped.contains(&index) && feature.status == FeatureStatus::Mapped {
            feature.status = FeatureStatus::Blocked;
            feature.reason = Some(reason.to_owned());
        }
    }
    recount(history, &mapping.features);
    discard_reference_sketches(mapping);
}

/// Leaves out the offset surface that `why` says SolidCraft refused, as the construction
/// geometry it is, so the steps after it stay. Whether `why` names one.
pub(crate) fn leave_out_refused_surface(mapping: &mut Mapping, why: &str) -> bool {
    let Ok(history) = &mut mapping.result else {
        return false;
    };
    let Some(at) = history.features.iter().position(|feature| {
        feature.get("type").and_then(Value::as_str) == Some("surface_offset")
            && feature
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| why.starts_with(&format!("feature \"{name}\" failed:")))
    }) else {
        return false;
    };
    let removed = history.features.remove(at);
    if let Some(marker) = history.marker.as_mut() {
        if at < *marker {
            *marker = marker.saturating_sub(1);
        }
    }
    mapping
        .references
        .features
        .retain(|feature| feature.get("id") != removed.get("id"));
    if let Some(names) = removed.get("body_names").and_then(Value::as_array) {
        history
            .hidden_bodies
            .retain(|hidden| !names.iter().any(|name| name.as_str() == Some(hidden)));
    }
    history.total = history.total.saturating_sub(1);
    history.mapped = history.mapped.saturating_sub(1);
    let source = removed
        .get("id")
        .and_then(Value::as_u64)
        .and_then(|id| history.sources.remove(&id));
    if let Some(outcome) = source.and_then(|source| mapping.features.get_mut(source)) {
        outcome.status = FeatureStatus::LeftOut;
        outcome.reason = Some("makes construction geometry only; changes no solid".to_owned());
    }
    let step = removed
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("offset surface");
    mapping.notes.push(
        Severity::Info,
        step,
        format!("the offset surface is left out: SolidCraft refused it ({why}); it changes no solid, and the later steps stay"),
    );
    true
}

/// Keeps the prefix before a failed source feature, plus independently placed sketches, each
/// before the first step that uses it.
pub(crate) fn shorten(mapping: &mut Mapping, source: usize, reason: String) {
    cut_at(mapping, source, reason);
    order::settle(mapping);
    discard_reference_sketches(mapping);
}

/// Drops every step of source row `source` and later that is no sketch.
fn cut_at(mapping: &mut Mapping, source: usize, reason: String) {
    let first_blocker = mapping
        .features
        .iter()
        .position(|f| f.status == FeatureStatus::Blocked);
    let Ok(history) = &mut mapping.result else {
        return;
    };
    let unfound: BTreeSet<u64> = history
        .blends
        .iter()
        .filter_map(|pending| pending.face.as_ref()?.unfound_sketch())
        .collect();
    history.features.retain(|feature| {
        // A sketch still waiting for its face has no curves to keep for reference.
        (feature.get("type").and_then(Value::as_str) == Some("sketch")
            && feature
                .get("id")
                .and_then(Value::as_u64)
                .is_none_or(|id| !unfound.contains(&id)))
            || feature
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| history.sources.get(&id))
                .is_some_and(|row| *row < source)
    });
    history.unname_split_bodies();
    history.unname_body_groups(&mut mapping.notes);
    // A step written into the features before it goes with the steps after the stop.
    let consumed = history.consumed.split_off(&source);
    for (index, edits) in consumed.into_iter().rev() {
        for edit in edits.into_iter().rev() {
            edit.undo(&mut history.features);
        }
        if let Some(feature) = mapping
            .features
            .get_mut(index)
            .filter(|feature| feature.status == FeatureStatus::NotNeeded)
        {
            feature.status = FeatureStatus::Blocked;
            feature.reason = Some(reason.clone());
        }
    }
    // Only the 0.44 writer emits wire_constraints. Keep its independent/repaired spatial
    // sketches as reference rows, just like planar sketches, when body history stops.
    let spatial: BTreeSet<usize> = history
        .features
        .iter()
        .filter(|feature| feature.pointer("/sketch/wire_constraints").is_some())
        .filter_map(|feature| {
            feature
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| history.sources.get(&id))
                .copied()
        })
        .collect();
    for (index, feature) in mapping.features.iter_mut().enumerate().skip(source) {
        let sketch = feature.kind == "sketch"
            || (feature.kind == "spatial_sketch" && spatial.contains(&index));
        if matches!(
            feature.status,
            FeatureStatus::Mapped | FeatureStatus::Frozen
        ) && !sketch
        {
            feature.status = FeatureStatus::Blocked;
            feature.reason = Some(reason.clone());
        }
    }
    recount(history, &mapping.features);
    if first_blocker.is_none_or(|first| source <= first) {
        history.stop = Some(reason.clone());
    }
    history.blends.clear();
    if history
        .features
        .iter()
        .all(|f| f.get("type").and_then(Value::as_str) == Some("sketch"))
    {
        mapping.result = Err(reason);
    }
}

/// Takes the vertices and triangles of the display meshes out of a document's JSON view: a step
/// that inserts a mesh takes them from the document itself, and as JSON they can be larger than
/// all the rest of the view. What a mesh is and what it belongs to stay.
fn leave_out_meshes(document: &mut Value) {
    let rows = document
        .pointer_mut("/model/tessellations")
        .and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        if let Some(fields) = row.as_object_mut() {
            fields.remove("mesh");
        }
    }
}

/// Refuses a CADIR wire version the mapping does not know.
fn check_version(document: &Value) -> Result<(), String> {
    let version = document
        .get("ir_version")
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .unwrap_or_default();
    if IR_VERSIONS.contains(&version.as_str()) {
        Ok(())
    } else {
        Err(format!(
            "unsupported CADIR version {version:?} (Dutchman reads {})",
            IR_VERSIONS.join(", ")
        ))
    }
}

/// A whole planar sketch and its producing feature result are equivalent picks.
/// Normalize that equivalence only for the core projection, then retain the
/// feature reference for the existing version, activity, curve and cap proofs.
fn restore_sketch_feature_profiles(document: &mut Value, ir: &cadmpeg_ir::CadIr) {
    if ir.design.features.len() > 4096
        || ir.design.sketch_entities.len() > 4096
        || ir.design.evaluations.len() > 4096
    {
        return;
    }
    let Some(features) = document
        .pointer("/design/features")
        .and_then(Value::as_array)
    else {
        return;
    };
    let producers: BTreeMap<_, _> = features
        .iter()
        .filter(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("sketch")
        })
        .filter_map(|feature| {
            Some((
                feature.get("id")?.as_str()?,
                feature.pointer("/definition/operation/value")?.as_str()?,
            ))
        })
        .collect();
    let mut references = Vec::new();
    for feature in features {
        let family = match feature
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
        {
            Some("extrude") => "extrude",
            Some("revolve") => "revolve",
            _ => continue,
        };
        let Some(selection) = feature.pointer("/definition/operation/value/profile") else {
            continue;
        };
        if selection.as_object().is_none_or(|fields| fields.len() != 2)
            || selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
            || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        {
            continue;
        }
        let Some(picks) = selection.pointer("/picks/value").and_then(Value::as_array) else {
            continue;
        };
        if picks.is_empty()
            || picks.len() > 2
            || picks
                .iter()
                .any(|pick| pick.as_object().is_none_or(|fields| fields.len() != 1))
        {
            continue;
        }
        let result: Vec<_> = picks
            .iter()
            .filter(|pick| {
                pick.pointer("/target/kind").and_then(Value::as_str) == Some("feature_result")
            })
            .filter_map(|pick| pick.pointer("/target/value").and_then(Value::as_str))
            .collect();
        let [producer] = result.as_slice() else {
            continue;
        };
        let Some(sketch) = producers.get(producer).copied() else {
            continue;
        };
        if !picks.iter().all(
            |pick| match pick.pointer("/target/kind").and_then(Value::as_str) {
                Some("feature_result") => {
                    pick.pointer("/target/value").and_then(Value::as_str) == Some(*producer)
                }
                Some("sketch") => {
                    pick.pointer("/target/value").and_then(Value::as_str) == Some(sketch)
                }
                _ => false,
            },
        ) {
            continue;
        }
        if let Some(id) = feature.get("id").and_then(Value::as_str) {
            references.push((
                id.to_owned(),
                (*producer).to_owned(),
                sketch.to_owned(),
                family,
            ));
        }
    }
    if references.is_empty() {
        return;
    }
    // Keep this compatibility proof bounded before cloning a decoded document.
    if [
        ir.geometry.points.len(),
        ir.geometry.vertices.len(),
        ir.geometry.edges.len(),
        ir.geometry.coedges.len(),
        ir.geometry.loops.len(),
        ir.geometry.faces.len(),
        ir.geometry.shells.len(),
        ir.geometry.regions.len(),
        ir.geometry.bodies.len(),
        ir.geometry.curves.len(),
        ir.geometry.surfaces.len(),
    ]
    .into_iter()
    .any(|size| size > 4096)
    {
        return;
    }
    let mut normalized = ir.clone();
    for feature in &mut normalized.design.features {
        let Ok(mut value) = serde_json::to_value(&*feature) else {
            return;
        };
        let Some(id) = value.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some((_, _, sketch, _)) = references.iter().find(|reference| reference.0 == id) else {
            continue;
        };
        let Some(selection) = value.pointer_mut("/definition/operation/value/profile") else {
            continue;
        };
        if let Some(fields) = selection.as_object_mut() {
            fields.insert(
                "picks".to_owned(),
                json!({"kind":"named","value":[{"target":{"kind":"sketch","value":sketch}}]}),
            );
        }
        let Ok(replacement) = serde_json::from_value(value) else {
            return;
        };
        *feature = replacement;
    }
    let Some((projection, _)) =
        dutchman_core::design_history::project(&normalized, &mut Report::default())
    else {
        return;
    };
    let Some(projected) = projection.get("features").and_then(Value::as_array) else {
        return;
    };
    let Some(rows) = document
        .pointer_mut("/model/features")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for (id, producer, _, family) in references {
        let Some(replacement) = projected.iter().find(|row| {
            row.get("id").and_then(Value::as_str) == Some(id.as_str())
                && operation_kind(row) == Some(family)
        }) else {
            continue;
        };
        let Some(row) = rows
            .iter_mut()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(id.as_str()))
        else {
            continue;
        };
        *row = replacement.clone();
        let (path, reference) = if family == "extrude" {
            (
                "/definition/value/value/profile",
                json!({"kind":"planar","value":{"kind":"feature","value":producer}}),
            )
        } else {
            (
                "/definition/value/value/construction/value/profile",
                json!({"kind":"feature","value":producer}),
            )
        };
        if let Some(profile) = row.pointer_mut(path) {
            *profile = reference;
        }
        if let Some(properties) = row
            .get_mut("source_properties")
            .and_then(Value::as_object_mut)
        {
            properties.insert("profile_from_sketch_feature".to_owned(), json!(true));
        }
    }
}

/// Run the existing cap proof for a complete feature-bound line ring, without
/// changing the sketch's loop table or its existing whole-sketch selector.
fn feature_profile_cap(feature: &Value, ctx: &Context) -> Result<bool, String> {
    if !ctx.sole_builder {
        return Ok(false);
    }
    let definition = operation(feature);
    if definition.get("solid").and_then(Value::as_bool) == Some(false)
        || definition.as_object().is_none_or(|fields| {
            fields.keys().any(|key| {
                ![
                    "profile",
                    "direction",
                    "start",
                    "extent",
                    "op",
                    "solid",
                    "feature_input",
                    "every_input_body",
                ]
                .contains(&key.as_str())
            })
        })
    {
        return Ok(false);
    }
    let operation = definition.get("op").and_then(Value::as_str);
    if !(operation == Some("new_body") || operation == Some("join") && !ctx.builds) {
        return Ok(false);
    }
    let Some(reference) = definition.get("profile").map(profile::planar) else {
        return Ok(false);
    };
    let selected;
    let reference = match reference.get("kind").and_then(Value::as_str) {
        Some("sketch")
            if feature
                .pointer("/source_properties/profile_from_sketch_feature")
                .and_then(Value::as_bool)
                == Some(true) =>
        {
            reference
        }
        Some("sketch_regions") => {
            let Some(regions) = reference
                .pointer("/value/regions")
                .and_then(Value::as_array)
                .filter(|regions| !regions.is_empty() && regions.len() <= 4096)
            else {
                return Ok(false);
            };
            let indices: Option<Vec<_>> = regions
                .iter()
                .map(|region| {
                    // Whole loop picks use the same nesting/area proof as selected profiles.
                    // Trimmed boundaries and explicit hole arrangements need their own proof.
                    if region.get("kind")?.as_str()? != "loops"
                        || !region.get("holes")?.as_array()?.is_empty()
                    {
                        return None;
                    }
                    region.get("outer")?.as_u64()
                })
                .collect();
            let Some(indices) = indices else {
                return Ok(false);
            };
            selected = json!({"kind":"sketch_profiles","value":{
                "sketch":reference.pointer("/value/sketch"),"profiles":indices}});
            &selected
        }
        _ => return Ok(false),
    };
    let Some(id) = reference
        .get("value")
        .and_then(Value::as_str)
        .or_else(|| reference.pointer("/value/sketch").and_then(Value::as_str))
    else {
        return Ok(false);
    };
    let Some(mut row) = ctx.row("sketches", id).cloned() else {
        return Ok(false);
    };
    let profiles = if reference.get("kind").and_then(Value::as_str) == Some("sketch_profiles") {
        let Some(profiles) = row
            .get("profiles")
            .and_then(Value::as_array)
            .filter(|profiles| profiles.len() <= 4096)
        else {
            return Ok(false);
        };
        json!(profiles)
    } else {
        if !row
            .get("profiles")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            return Ok(false);
        }
        let Some(profiles) = whole_linear_profile(id, ctx.arena("sketch_entities")) else {
            return Ok(false);
        };
        profiles
    };
    let Some(mapped) = ctx.sketches.get(id) else {
        return Ok(false);
    };
    let end = (|| {
        let side = definition.pointer("/extent/side")?;
        if definition.pointer("/extent/kind")?.as_str()? != "one_sided"
            || side.pointer("/termination/kind")?.as_str()? != "blind"
            || side
                .get("draft")
                .is_some_and(|draft| sketch::number(Some(draft)) != Some(0.0))
            || definition
                .get("extent")?
                .as_object()?
                .keys()
                .any(|key| !["kind", "side"].contains(&key.as_str()))
        {
            return None;
        }
        let length = sketch::number(side.pointer("/termination/length"))?;
        if !length.is_finite() || length <= 0.0 {
            return None;
        }
        let start = match definition.pointer("/start/kind")?.as_str()? {
            "profile_plane" => 0.0,
            "offset_profile_plane" => sketch::number(definition.pointer("/start/offset"))?,
            _ => return None,
        };
        let travel = match definition.pointer("/direction/kind")?.as_str()? {
            "profile_normal" => 1.0,
            "reversed_profile_normal" => -1.0,
            "explicit" => {
                let vector = sketch::unit(sketch::v3(definition.pointer("/direction/vector"))?)?;
                let cosine = sketch::dot(vector, mapped.normal);
                if cosine >= 1.0 - 1e-9 {
                    1.0
                } else if cosine <= -1.0 + 1e-9 {
                    -1.0
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let height = start + travel * length;
        if !height.is_finite() {
            return None;
        }
        Some(cap::End {
            origin: mapped.origin,
            normal: mapped.normal,
            x: mapped.x_dir,
            y: mapped.y_dir,
            height,
            travel,
        })
    })();
    let Some(end) = end else { return Ok(false) };
    if let Some(fields) = row.as_object_mut() {
        fields.insert("profiles".to_owned(), profiles);
    }
    let model = json!({"sketches":[row],"sketch_entities":ctx.arena("sketch_entities")});
    let proof = Context::new(&model).with_geometry(ctx.geometry);
    cap::check(Some(reference), &proof, &end)
}

fn whole_linear_profile(sketch: &str, entities: &[Value]) -> Option<Value> {
    let mut edges = BTreeMap::new();
    for entity in entities.iter().filter(|entity| {
        entity.get("sketch").and_then(Value::as_str) == Some(sketch)
            && entity.get("construction").and_then(Value::as_bool) != Some(true)
    }) {
        match entity.pointer("/geometry/kind")?.as_str()? {
            "point" | "reference_line" => continue,
            "line" => {}
            _ => return None,
        }
        if entity.get("construction").and_then(Value::as_bool) != Some(false) {
            return None;
        }
        let (start, end) = (
            entity.pointer("/geometry/start")?,
            entity.pointer("/geometry/end")?,
        );
        for point in [start, end] {
            for key in ["u", "v"] {
                if !point.get(key)?.as_f64()?.is_finite() {
                    return None;
                }
            }
        }
        if start == end {
            return None;
        }
        edges.insert(entity.get("id")?.as_str()?, (start, end));
    }
    if edges.len() < 3 || edges.len() > 4096 {
        return None;
    }
    let (id, (start, mut at)) = edges.pop_first()?;
    let mut ring = vec![json!({"entity":id,"reversed":false})];
    while at != start {
        let mut candidates = edges
            .iter()
            .filter(|(_, (a, b))| *a == at || *b == at)
            .map(|(id, _)| *id);
        let id = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        let (a, b) = edges.remove(id)?;
        let reversed = b == at;
        at = if reversed { a } else { b };
        ring.push(json!({"entity":id,"reversed":reversed}));
    }
    edges.is_empty().then(|| json!([ring]))
}

/// Compare captured input and output topology before allowing the existing
/// unchanged-transition omission. A missing, ambiguous, posed or inherited cache
/// proves nothing; legacy properties are not used as evidence.
fn prove_captured_transitions(model: &mut Value, ir: &cadmpeg_ir::CadIr) {
    use cadmpeg_ir::design::container::Container;
    use cadmpeg_ir::design::evaluation::{EvaluationStatus, StateBase};
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    if ir.design.evaluations.len() > 4096 || ir.design.containers.len() > 4096 {
        return;
    }
    let Some(features) = model.get_mut("features").and_then(Value::as_array_mut) else {
        return;
    };
    if features.len() > 4096 {
        return;
    }
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let mut resolver = ir.evaluation_resolver();
    for feature in features {
        let Some(id) = feature.get("id").and_then(Value::as_str) else {
            continue;
        };
        // An unsupported profile projects as a native row. Read only the typed
        // operation family and Boolean here so that a proved unchanged cut can
        // still be omitted; all cache and shape checks below remain required.
        let source_cut = ir
            .design
            .features
            .iter()
            .find(|source| source.id.as_str() == id)
            .and_then(|source| serde_json::to_value(&source.definition.operation).ok())
            .is_some_and(|operation| {
                operation.get("kind").and_then(Value::as_str) == Some("extrude")
                    && operation
                        .pointer("/value/output/boolean/kind")
                        .and_then(Value::as_str)
                        == Some("apply")
                    && operation
                        .pointer("/value/output/boolean/op/kind")
                        .and_then(Value::as_str)
                        == Some("cut")
            });
        if !source_cut {
            continue;
        }
        let mut tools = ir.design.evaluations.iter().filter(|evaluation| {
            serde_json::to_value(&evaluation.of)
                .is_ok_and(|of| of == json!({"kind":"tool","value":id}))
        });
        let Some(output) = tools.next() else { continue };
        if tools.next().is_some() {
            continue;
        }
        let mut scopes = ir
            .design
            .scopes
            .iter()
            .filter(|scope| scope.definition == output.scope);
        let Some(scope) = scopes.next() else { continue };
        if scopes.next().is_some() || scope.active_configuration != output.configuration {
            continue;
        }
        let mut positions = Vec::new();
        for container in &ir.design.containers {
            let Container::Ordered { members, .. } = container else {
                continue;
            };
            if members.len() > 4096 {
                continue;
            }
            for (index, member) in members.iter().enumerate() {
                if matches!(member, Member::Feature(feature) if feature.as_str() == id) {
                    let position = index
                        .checked_sub(1)
                        .and_then(|at| members.get(at))
                        .cloned()
                        .map(Position::After)
                        .unwrap_or_else(|| Position::Start(container.id().clone()));
                    positions.push(position);
                }
            }
        }
        let [before] = positions.as_slice() else {
            continue;
        };
        let mut inputs = ir.design.evaluations.iter().filter(|evaluation| {
            evaluation.scope == output.scope
                && evaluation.configuration == output.configuration
                && evaluation.of == Evaluated::State(before.clone())
        });
        let Some(input) = inputs.next() else { continue };
        if inputs.next().is_some() {
            continue;
        }
        let complete = [input, output].into_iter().all(|evaluation| {
            matches!(&evaluation.status, EvaluationStatus::Current)
                && evaluation.content.as_ref().is_some_and(|content| {
                    matches!(&content.base, StateBase::Empty)
                        && content.delta.poses.is_empty()
                        && content.delta.instance_bodies.is_empty()
                        && content.delta.removed.is_empty()
                        && bounded_checkpoint(&content.delta.records)
                })
        });
        if !complete {
            continue;
        }
        let (Ok(input), Ok(output)) = (
            resolver.resolve(&input.id, &limits),
            resolver.resolve(&output.id, &limits),
        ) else {
            continue;
        };
        // An input that leaves bodies out doesn't say the cut had only this one to change.
        if OmittedBodies::of(ir).hides(scope.definition.as_str(), input.records()) {
            continue;
        }
        let (Ok(input), Ok(output)) = (
            serde_json::to_value(input.records()),
            serde_json::to_value(output.records()),
        ) else {
            continue;
        };
        if input == output && checkpoint_centers(&input).is_some() {
            if let Some(properties) = feature
                .get_mut("source_properties")
                .and_then(Value::as_object_mut)
            {
                properties.insert("transition_geometry".to_owned(), json!("unchanged"));
            }
        }
    }
}

fn bounded_checkpoint(topology: &cadmpeg_ir::document::Topology) -> bool {
    [
        topology.points.len(),
        topology.vertices.len(),
        topology.edges.len(),
        topology.coedges.len(),
        topology.loops.len(),
        topology.faces.len(),
        topology.shells.len(),
        topology.regions.len(),
        topology.bodies.len(),
        topology.curves.len(),
        topology.surfaces.len(),
    ]
    .into_iter()
    .all(|size| size <= 4096)
}

/// Keep a base's captured tool output distinct from a sampled input cache at
/// the same position. Only exact final topology and a single output body prove
/// that a later face sweep is being applied to a base already stored as it ends.
fn captured_base_source(source: &Model, model: &Value) -> Option<Model> {
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    if source.assembly.is_some() {
        return None;
    }
    let ir = &source.ir;
    let mut out = BTreeMap::<String, cadmpeg_ir::design::evaluation::Evaluation>::new();
    if ir.design.evaluations.len() > 4096 || ir.geometry.bodies.len() != 1 {
        return None;
    }
    if [
        ir.geometry.points.len(),
        ir.geometry.vertices.len(),
        ir.geometry.edges.len(),
        ir.geometry.coedges.len(),
        ir.geometry.loops.len(),
        ir.geometry.faces.len(),
        ir.geometry.shells.len(),
        ir.geometry.regions.len(),
        ir.geometry.curves.len(),
        ir.geometry.surfaces.len(),
    ]
    .into_iter()
    .any(|size| size > 4096)
    {
        return None;
    }
    let body = ir.geometry.bodies.first()?;
    let Ok(final_geometry) = serde_json::to_value(&ir.geometry) else {
        return None;
    };
    let features = model.get("features").and_then(Value::as_array)?;
    if features.len() > 4096 {
        return None;
    }
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let mut resolver = ir.evaluation_resolver();
    for base in features.iter().filter(|base| {
        operation_kind(base) == Some("base_feature")
            && base.get("suppressed").and_then(Value::as_bool) != Some(true)
    }) {
        let (Some(id), Some(ordinal)) = (
            base.get("id").and_then(Value::as_str),
            base.get("ordinal").and_then(Value::as_u64),
        ) else {
            continue;
        };
        if features.iter().any(|earlier| {
            earlier
                .get("ordinal")
                .and_then(Value::as_u64)
                .is_some_and(|at| at < ordinal)
                && !matches!(growth_of(earlier), Growth::Inert)
        }) {
            continue;
        }
        let mut caches = ir.design.evaluations.iter().filter(|evaluation| {
            serde_json::to_value(&evaluation.of)
                .is_ok_and(|of| of == json!({"kind":"tool","value":id}))
        });
        let Some(cache) = caches.next() else { continue };
        if caches.next().is_some()
            || !matches!(
                &cache.status,
                cadmpeg_ir::design::evaluation::EvaluationStatus::Current
            )
        {
            continue;
        }
        let mut scopes = ir
            .design
            .scopes
            .iter()
            .filter(|scope| scope.definition == cache.scope);
        let Some(scope) = scopes.next() else { continue };
        if scopes.next().is_some() || scope.active_configuration != cache.configuration {
            continue;
        }
        let Some(content) = cache.content.as_ref() else {
            continue;
        };
        if !matches!(
            &content.base,
            cadmpeg_ir::design::evaluation::StateBase::Empty
        ) || !content.delta.poses.is_empty()
            || !content.delta.instance_bodies.is_empty()
        {
            continue;
        }
        let records = &content.delta.records;
        if !content.delta.removed.is_empty()
            || [
                records.points.len(),
                records.vertices.len(),
                records.edges.len(),
                records.coedges.len(),
                records.loops.len(),
                records.faces.len(),
                records.shells.len(),
                records.regions.len(),
                records.bodies.len(),
                records.curves.len(),
                records.surfaces.len(),
            ] != [
                ir.geometry.points.len(),
                ir.geometry.vertices.len(),
                ir.geometry.edges.len(),
                ir.geometry.coedges.len(),
                ir.geometry.loops.len(),
                ir.geometry.faces.len(),
                ir.geometry.shells.len(),
                ir.geometry.regions.len(),
                ir.geometry.bodies.len(),
                ir.geometry.curves.len(),
                ir.geometry.surfaces.len(),
            ]
        {
            continue;
        }
        let Ok(state) = resolver.resolve(&cache.id, &limits) else {
            continue;
        };
        if !serde_json::to_value(state.records()).is_ok_and(|records| records == final_geometry) {
            continue;
        }
        for feature in features.iter().filter(|feature| {
            feature
                .get("ordinal")
                .and_then(Value::as_u64)
                .is_some_and(|at| at > ordinal)
        }) {
            let definition = operation(feature);
            let face = definition
                .get("profile")
                .map(profile::planar)
                .and_then(|profile| profile.get("kind"))
                .and_then(Value::as_str);
            if !matches!(face, Some("historical" | "historical_faces"))
                || !matches!(
                    definition.get("op").and_then(Value::as_str),
                    Some("join" | "cut" | "intersect")
                )
            {
                continue;
            }
            if feature
                .get("outputs")
                .and_then(Value::as_array)
                .is_some_and(|outputs| {
                    outputs.len() == 1
                        && outputs.first().and_then(Value::as_str) == Some(body.id.as_str())
                })
                && feature.get("id").and_then(Value::as_str).is_some()
            {
                out.insert(id.to_owned(), cache.clone());
            }
        }
    }
    if out.is_empty() {
        return None;
    }
    let mut resolved = source.clone();
    let mut changed = false;
    for evaluation in &mut resolved.ir.design.evaluations {
        let Evaluated::State(Position::After(Member::Feature(feature))) = &evaluation.of else {
            continue;
        };
        let Some(cache) = out.get(feature.as_str()) else {
            continue;
        };
        if evaluation.scope == cache.scope && evaluation.configuration == cache.configuration {
            evaluation.content.clone_from(&cache.content);
            evaluation.status.clone_from(&cache.status);
            evaluation.native_ref.clone_from(&cache.native_ref);
            changed = true;
        }
    }
    changed.then_some(resolved)
}

/// A face sweep can modify a body without introducing a new identity. Preserve
/// its single captured output binding so base imports can detect reapplication.
fn bind_captured_face_outputs(model: &mut Value, ir: &cadmpeg_ir::CadIr) {
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let mut resolver = ir.evaluation_resolver();
    if ir.design.evaluations.len() > 100_000 {
        return;
    }
    let Some(features) = model.get_mut("features").and_then(Value::as_array_mut) else {
        return;
    };
    for feature in features {
        let definition = operation(feature);
        if !matches!(
            definition.get("op").and_then(Value::as_str),
            Some("join" | "cut" | "intersect")
        ) {
            continue;
        }
        let Some(profile) = definition.get("profile").map(profile::planar) else {
            continue;
        };
        if !matches!(
            profile.get("kind").and_then(Value::as_str),
            Some("historical" | "historical_faces")
        ) {
            continue;
        }
        let Some(id) = feature.get("id").and_then(Value::as_str) else {
            continue;
        };
        let mut candidates = ir.design.evaluations.iter().filter(|evaluation|
            evaluation.content.is_some() && matches!(&evaluation.of,
                Evaluated::State(Position::After(Member::Feature(feature))) if feature.as_str() == id));
        let Some(evaluation) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some()
            || !matches!(
                &evaluation.status,
                cadmpeg_ir::design::evaluation::EvaluationStatus::Current
            )
        {
            continue;
        }
        let Ok(state) = resolver.resolve(&evaluation.id, &limits) else {
            continue;
        };
        if OmittedBodies::of(ir).hides(evaluation.scope.as_str(), state.records()) {
            continue;
        }
        if let [body] = state.records().bodies.as_slice() {
            if feature
                .get("outputs")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                if let Some(row) = feature.as_object_mut() {
                    row.insert("outputs".to_owned(), json!([body.id.as_str()]));
                }
            }
        }
    }
}

/// Whether the projection found that the step makes construction geometry only.
fn construction_only(feature: &Value) -> bool {
    let property = |key| {
        feature
            .get("source_properties")
            .and_then(|properties| properties.get(key))
            .and_then(Value::as_str)
    };
    property("projected_from") == Some("design") && property("construction_only") == Some("true")
}

/// Only body-building features can be omitted for an unchanged stored transition.
fn unchanged_geometry(feature: &Value) -> bool {
    if feature
        .pointer("/source_properties/transition_geometry")
        .and_then(Value::as_str)
        != Some("unchanged")
    {
        return false;
    }
    let definition = operation(feature);
    let kind = kind(feature);
    !(matches!(
        kind.as_str(),
        "sketch"
            | "spatial_sketch"
            | "tree_node"
            | "sheet_metal_rule"
            | "insert_component"
            | "component_transfer"
            | "mirror_components"
            | "assembly_joint"
            | "reference_image"
            | "cosmetic_thread"
    ) || kind.starts_with("datum")
        || helpers::is_helper(feature)
        || (kind == "base_feature" && base::holds_none(definition)))
}

/// Whether `feature` can change the source's bodies, so that no earlier feature's state is
/// the final one. The caller leaves sketches out: which rows are one depends on the target.
fn builds_geometry(feature: &Value) -> bool {
    let kind = kind(feature);
    feature.get("suppressed").and_then(Value::as_bool) != Some(true)
        && !unchanged_geometry(feature)
        && !is_flat_pattern(feature)
        && !construction_only(feature)
        && !(kind.starts_with("datum")
            || matches!(
                kind.as_str(),
                "tree_node" | "sheet_metal_rule" | "reference_image"
            )
            || is_assembly_feature(feature)
            || helpers::is_helper(feature))
}

/// A flat-pattern record describes the flattened sheet; it changes no solid.
fn is_flat_pattern(feature: &Value) -> bool {
    operation_kind(feature) == Some("native")
        && matches!(
            operation(feature).get("kind").and_then(Value::as_str),
            Some("FlatPattern" | "FlatPatternDefinition")
        )
}

/// One source feature as a SolidCraft feature, or why it cannot be.
/// CADIR supplies placed tessellations, rather than a separate mesh transform.
fn map_mesh(feature: &Value, definition: &Value, ctx: &mut Context) -> Result<Value, String> {
    let selection = definition.get("tessellations").unwrap_or(&Value::Null);
    if selection.get("kind").and_then(Value::as_str) != Some("tessellations") {
        return Err(
            "mesh import needs resolved tessellations; this selection is not supported yet"
                .to_owned(),
        );
    }
    let ids = selection
        .get("value")
        .and_then(Value::as_array)
        .ok_or("mesh import needs resolved tessellation IDs")?;
    let source = ctx
        .source
        .ok_or("mesh import needs decoded mesh geometry")?;
    let bodies = crate::mesh::bodies(source, ctx.target_version);
    let mut meshes = Vec::new();
    for id in ids {
        let body = bodies.iter().find(|body| Some(body.source_id.as_str()) == id.as_str())
            .ok_or("mesh import's tessellation is not available as a decoded mesh body; replay is not supported yet")?;
        meshes.push(json!({"name": body.name, "positions": body.positions,
            "triangles": body.triangles, "corner_normals": body.corner_normals,
            "color": body.color}));
    }
    if meshes.is_empty() {
        return Err("mesh import has no decoded mesh bodies to insert".to_owned());
    }
    let id = ctx.id();
    ctx.builds = true;
    Ok(
        json!({"id": id, "name": name(feature).unwrap_or("Base Mesh Feature"),
        "type": "mesh_import", "suppressed": false, "file": "mesh",
        "meshes": meshes}),
    )
}

/// Takes the internal mark of an open profile join closed over material that a step can have
/// removed, and says so in the report.
fn note_earlier_removal(feature: &Value, mapped: &mut Value, report: &mut Report) {
    if mapped
        .as_object_mut()
        .and_then(|fields| fields.remove(extrude::EARLIER_REMOVAL))
        .is_some()
    {
        let note = if mapped.get("type").and_then(Value::as_str) == Some("revolve") {
            "the closing edge of the open profile runs inside the material of an earlier feature, and a step in between can have removed material there; the stored body decides whether the join is right"
        } else {
            "the closing edge of the open profile runs inside an earlier extrude, and a step in between can have removed material there; the stored body decides whether the join is right"
        };
        report.push(Severity::Info, describe(feature), note);
    }
}

fn map_feature(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    preceding: &mut Vec<Value>,
) -> Result<Mapped, String> {
    several_sketches::refuse_dependent(feature, ctx)?;
    let settled = proven_target::settle(feature, ctx, preceding)?;
    let feature = settled.as_ref().unwrap_or(feature);
    if operation(feature).get("additional_sweeps").is_some() {
        return several_sketches::map(feature, ctx, report, preceding).map(Mapped::Feature);
    }
    if operation(feature)
        .get("unread_sheet_options")
        .and_then(Value::as_bool)
        == Some(true)
        || operation(feature)
            .get("assumptions")
            .and_then(Value::as_array)
            .is_some_and(|assumed| !assumed.is_empty())
    {
        ctx.topological_replay_required = true;
    }
    if let Some(reference) = operation(feature).get("profile").map(profile::planar) {
        if reference.get("kind").and_then(Value::as_str) == Some("sketch_regions") {
            let value = reference.get("value").unwrap_or(&Value::Null);
            if let Some(sketch) = value.get("sketch").and_then(Value::as_str) {
                let missing = value
                    .get("regions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|region| {
                        region.get("kind").and_then(Value::as_str) == Some("loops")
                            && region
                                .get("outer")
                                .and_then(Value::as_u64)
                                .and_then(|index| usize::try_from(index).ok())
                                .and_then(|index| {
                                    ctx.row("sketches", sketch)?
                                        .get("profiles")?
                                        .get(index)?
                                        .as_array()
                                })
                                .is_some_and(Vec::is_empty)
                    });
                if missing {
                    return Err("it selects a sketch profile that does not exist".to_owned());
                }
            }
        }
    }
    // The design projection calls captured face selections `historical`. Keep
    // the face-specific mapper arm, including its input membership and replay proofs.
    let mut normalized = feature.clone();
    for path in [
        "/definition/value/value/profile",
        "/definition/value/value/construction/value/profile",
    ] {
        if let Some(reference) = normalized.pointer_mut(path) {
            let reference = if reference.get("kind").and_then(Value::as_str) == Some("planar") {
                reference.get_mut("value")
            } else {
                Some(reference)
            };
            if let Some(reference) = reference {
                if reference.get("kind").and_then(Value::as_str) == Some("historical")
                    && reference.pointer("/value/faces").is_some()
                {
                    if let Some(fields) = reference.as_object_mut() {
                        fields.insert("kind".into(), json!("historical_faces"));
                    }
                }
            }
        }
    }
    let feature = &normalized;
    let definition = operation(feature);
    if matches!(
        operation_kind(feature),
        Some("datum_principal_plane" | "datum_plane" | "datum_offset_plane")
    ) {
        datum::map(feature, ctx)?;
        if feature
            .pointer("/source_properties/linked_plane")
            .and_then(Value::as_str)
            == Some("true")
            && datum::carried_by_sketches(feature, ctx)
        {
            report.push(
                Severity::Info,
                describe(feature),
                "helper not converted: its source plane is carried by the sketches that use it",
            );
        }
        return Ok(Mapped::Nothing);
    }
    // Coordinate frames build no geometry, but history consumers still need the
    // same resolved-placement proof as users of other construction helpers.
    if is_assembly_feature(feature) {
        return Ok(Mapped::Nothing);
    }
    if helpers::is_helper(feature) {
        return helpers::map(feature, ctx, report);
    }
    if operation_kind(feature) != Some("mesh_import") {
        {
            let ids: BTreeSet<&str> = ctx
                .arena("features")
                .iter()
                .filter(|row| operation_kind(row) == Some("mesh_import"))
                .flat_map(|row| {
                    operation(row)
                        .pointer("/tessellations/value")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .chain(
                            row.get("outputs")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten(),
                        )
                })
                .filter_map(Value::as_str)
                .collect();
            fn uses_mesh(value: &Value, ids: &BTreeSet<&str>) -> bool {
                match value {
                    Value::String(id) => ids.contains(id.as_str()),
                    Value::Array(values) => values.iter().any(|v| uses_mesh(v, ids)),
                    Value::Object(values) => values.values().any(|v| uses_mesh(v, ids)),
                    _ => false,
                }
            }
            if uses_mesh(definition, &ids) {
                return Err(
                    "an operation using a mesh body as an operand is not supported yet".to_owned(),
                );
            }
        }
    }
    match operation_kind(feature) {
        Some("mesh_import") => map_mesh(feature, definition, ctx).map(Mapped::Feature),
        // A folder, a PartDesign Body or another node that orders the tree and builds nothing.
        Some("tree_node" | "sheet_metal_rule") => Ok(Mapped::Nothing),
        // A raster image placed for reference (a Fusion Canvas): it builds no geometry.
        Some("reference_image") => Ok(Mapped::Nothing),
        // A corner the source proves leaves its body as it was (topology included) needs no
        // SolidCraft feature: a corner of one flange, say, with nothing to relieve.
        Some("sheet_metal_corner")
            if definition.get("effect").and_then(Value::as_str) == Some("unchanged") =>
        {
            Ok(Mapped::Nothing)
        }
        // A reusable definition contributes no geometry until an instance inserts it.
        Some("sketch_block_definition") => Ok(Mapped::Nothing),
        Some("sketch_block_instance") => {
            blocks::validate(definition, ctx).map(|()| Mapped::Nothing)
        }
        Some("sketch") => sketch::map(feature, definition, ctx, report).map(Mapped::Feature),
        Some("spatial_sketch") => {
            spatial::map(feature, definition, ctx, report).map(Mapped::Feature)
        }
        Some("extrude") => {
            let proven = feature_profile_cap(feature, ctx).inspect_err(|_| {
                ctx.profile_mismatch = true;
            })?;
            let mut mapped = extrude::map(feature, definition, ctx, preceding)?;
            if proven { ctx.profile_unverified = false; }
            note_earlier_removal(feature, &mut mapped, report);
            Ok(Mapped::Feature(mapped))
        },
        Some("revolve") => {
            let mut mapped = revolve::map(feature, definition, ctx)?;
            note_earlier_removal(feature, &mut mapped, report);
            Ok(Mapped::Feature(mapped))
        }
        Some("loft") => loft::map(feature, definition, ctx, preceding).map(Mapped::Feature),
        Some("sweep") => sweep::map(feature, definition, ctx).map(Mapped::Feature),
        Some("sphere") => primitive::sphere(feature, definition, ctx).map(Mapped::Feature),
        Some("torus") => primitive::torus(feature, definition, ctx).map(Mapped::Feature),
        Some("coil") => primitive::coil(feature, definition, ctx).map(Mapped::Feature),
        Some("helical_sweep") => helix::map(feature, definition, ctx, report, preceding).map(Mapped::Feature),
        Some("primitive") => primitive::placed(feature, definition, ctx).map(Mapped::Feature),
        Some("block") => primitive::block(feature, definition, ctx).map(Mapped::Feature),
        Some("shell") => shell::map(feature, definition, ctx, preceding).map(Mapped::Feature),
        Some("draft") => draft::map(feature, definition, ctx).map(Mapped::Feature),
        Some("emboss") => emboss::map(feature, definition, ctx).map(Mapped::Feature),
        Some("combine") => modify::combine(feature, definition, ctx).map(Mapped::Feature),
        Some("split_face") => modify::split_face(feature, definition, ctx, preceding).map(Mapped::Feature),
        Some("split_body") => modify::split(feature, definition, ctx).map(Mapped::Feature),
        Some("delete_body") => modify::remove(feature, definition, ctx).map(Mapped::Feature),
        Some("mirror_shape") => Err(
            "replacing a source shape with its mirror is not supported yet; SolidCraft mirrors keep the original body".to_owned(),
        ),
        Some("unresolved")
            if matches!(
                definition.get("family").and_then(Value::as_str),
                Some("thread" | "detailed_thread")
            ) =>
        {
            // The decoder found the thread but admitted none of its record layouts, so the
            // design carries no designation, nominal size, pitch, faces or modeled flag:
            // nothing says whether it is a cosmetic annotation or a modeled groove.
            Err("threads whose construction is unresolved are not supported yet: the source's thread record was not decoded, so its designation, size, faces, and whether it is cosmetic or modeled are unknown".to_owned())
        }
        Some("cosmetic_thread") => thread::map(feature, definition, ctx, report).map(Mapped::Feature),
        Some("pattern")
            if definition.pointer("/pattern/kind").and_then(Value::as_str) == Some("mirror")
                && definition
                    .get("seeds")
                    .and_then(Value::as_array)
                    .is_some_and(|seeds| {
                        seeds.iter().any(|seed| {
                            seed.get("kind").and_then(Value::as_str) == Some("bodies")
                        })
                    }) =>
        {
            modify::mirror(feature, definition, ctx).map(Mapped::Feature)
        }
        Some("pattern") if definition.get("compute").and_then(Value::as_str) == Some("unstated")
            && !pattern::adjust_is_identity(definition) => {
            pattern::unstated(feature, definition, ctx, preceding, report).map(Mapped::Feature)
        }
        Some("pattern") if pattern::copies_unproven(definition).is_some()
            && !pattern::adjust_is_identity(definition) => {
            pattern::adjusted(feature, definition, ctx, preceding, report).map(Mapped::Feature)
        }
        Some("pattern") => pattern::map(feature, definition, ctx, preceding).map(Mapped::Feature),
        Some("fillet" | "chamfer") => {
            blend::map(feature, definition, ctx, report).map(Mapped::Feature)
        }
        Some("move_face") => move_face::map(feature, definition, ctx).map(Mapped::Feature),
        Some("surface_offset") => {
            offset_surface::map(feature, definition, ctx).map(Mapped::Feature)
        }
        Some("move_body") => move_body::map(feature, definition, ctx, preceding).map(Mapped::Feature),
        Some("delete_face") => delete_face::map(feature, definition, ctx).map(Mapped::Feature),
        Some("hole") if definition.get("both_sides").is_some() => {
            hole_sides::map(feature, definition, ctx, report).map(Mapped::Feature)
        }
        Some("hole") if placed_start::applies(feature, definition) => {
            placed_start::map(feature, definition, ctx, report).map(Mapped::Feature)
        }
        Some("hole") => hole::map(feature, definition, ctx, report).map(Mapped::Feature),
        Some("sheet_metal") => sheet::typed(feature, definition, ctx, preceding, report),
        Some("sheet_metal_closed_corner") => {
            let before = preceding.to_vec();
            sheet::closed_corner(feature, definition, ctx, preceding, report)?;
            ctx.edits = Edit::between(&before, preceding);
            Ok(Mapped::Consumed("written with its flanges"))
        }
        Some("sheet_metal_base_flange") => {
            sheet::base_flange(feature, definition, ctx).map(Mapped::Feature)
        }
        Some("sheet_metal_contour_flange") => {
            sheet::contour_flange(feature, definition, ctx, preceding).map(Mapped::Feature)
        }
        Some("sheet_metal_edge_flange") => {
            sheet::edge_flange(feature, definition, ctx, preceding, report).map(Mapped::Feature)
        }
        Some("sheet_fold") => {
            sheet::fold(feature, definition, ctx, preceding).map(Mapped::Feature)
        }
        Some("sheet_metal_hem") => Err(sheet::hem_refusal(definition)),
        Some("sheet_metal_attached_plate") => {
            sheet::attached_plate(feature, definition, ctx, preceding).map(Mapped::Feature)
        }
        Some("sheet_metal_bend")
            if feature
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ctx.consumed_bends.contains(id)) =>
        {
            Ok(Mapped::Consumed("mapped with its plate"))
        }
        Some("sheet_metal_bend") => Err(sheet::bend_refusal()),
        Some("stored_geometry") if feature.pointer("/source_properties/design_reference").is_some() => {
            reference::map(feature, feature.pointer("/source_properties/design_reference").unwrap_or(&Value::Null), ctx, report).map(Mapped::Feature)
        }
        Some("stored_geometry") => base::stored(feature, ctx, report).map(Mapped::Feature),
        Some("base_feature") if base::holds_none(definition) => Ok(Mapped::Nothing),
        Some("base_feature") => base::map(feature, definition, ctx).map(Mapped::Feature),
        Some("insert_bodies") => base::insert(feature, definition, ctx).map(Mapped::Feature),
        Some("native") if definition.get("projection_reason").and_then(Value::as_str).is_some() => {
            // Name unsupported typed thin operands even when solid-profile
            // projection refused before extrude dispatch. A successful bridge
            // does not override the projection's other safety checks.
            let _ = thin::map(feature, ctx)?;
            Err(definition.get("projection_reason").and_then(Value::as_str).unwrap_or("its projection is not supported yet").to_owned())
        }
        // Older Fusion decoders retain canvases as native operations. Match the
        // record class, never the editable feature name: a canvas changes no solid.
        Some("native") if definition.get("kind").and_then(Value::as_str) == Some("Canvas") => {
            Ok(Mapped::Nothing)
        }
        // cadmpeg synthesizes this sentinel when body states have no timeline owner.
        // It is evidence of an unplaced change, not a geometry-neutral native row.
        Some("native")
            if feature.get("id").and_then(Value::as_str)
                == Some("f3d:history-tail:feature#body") =>
        {
            Err("a Fusion body-state change has no resolved timeline position; not supported yet: cadmpeg must associate the trailing body states with their owning feature before this history can continue".to_owned())
        }
        Some("native") if is_flat_pattern(feature) => Ok(Mapped::Nothing),
        Some("native")
            if definition
                .get("kind")
                .and_then(Value::as_str)
                .and_then(|name| name.strip_prefix("InventorClass:"))
                .is_some_and(|class| {
                    class.len() == 8 && class.bytes().all(|byte| byte.is_ascii_hexdigit())
                }) =>
        {
            let class = definition
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Err(format!(
                "{class} is not supported yet: cadmpeg retained its native construction; keep the original geometry and report this record class with the feature ID"
            ))
        }
        _ => Err(format!("{} is not mapped yet", kind(feature))),
    }
}

/// How a step that no part lists is reported when it changes no shape: the status and reason
/// it has inside a part. `None` when it could have changed a shape, or its projection failed.
pub(crate) fn shapeless(feature: &Value) -> Option<(FeatureStatus, &'static str)> {
    if feature.get("suppressed").and_then(Value::as_bool) == Some(true) {
        return Some((FeatureStatus::LeftOut, SUPPRESSED));
    }
    if unchanged_geometry(feature) {
        return Some((FeatureStatus::LeftOut, "changes no geometry in the source"));
    }
    let definition = operation(feature);
    let nothing = match operation_kind(feature) {
        Some(
            "datum_principal_plane"
            | "datum_plane"
            | "datum_offset_plane"
            | "datum_point"
            | "datum_axis"
            | "datum_frame"
            | "datum_coordinate_system"
            | "tree_node"
            | "sheet_metal_rule"
            | "reference_image"
            | "sketch_block_definition",
        ) => true,
        Some("sheet_metal_corner") => {
            definition.get("effect").and_then(Value::as_str) == Some("unchanged")
        }
        Some("base_feature") => base::holds_none(definition),
        Some("native") => {
            definition
                .get("projection_reason")
                .is_none_or(Value::is_null)
                && matches!(
                    definition.get("kind").and_then(Value::as_str),
                    Some(
                        "Canvas"
                            | "FlatPattern"
                            | "FlatPatternDefinition"
                            | "sldprt:Weld Folder"
                            | "sldprt:Weld Sub Folder"
                            | "sldprt:Detail Folder"
                    )
                )
        }
        _ => false,
    };
    (nothing || is_assembly_feature(feature))
        .then_some((FeatureStatus::NotNeeded, "changes no shape"))
}

/// What a mirror of components is reported as when its copies are only placed.
pub(crate) const MIRRORS_STAY: &str = "mirrors components; they stay placed";

/// Assembly timeline rows build no part geometry; occurrences and joints carry them. A
/// component transfer copies an occurrence or moves it to another owner: the occurrence
/// tree places the result, whether or not cadmpeg resolves which occurrence it was.
fn is_assembly_feature(feature: &Value) -> bool {
    match operation_kind(feature) {
        Some(
            "insert_component" | "component_transfer" | "mirror_components" | "assembly_joint",
        ) => true,
        // cadmpeg retains unresolved As-built joints as native operations with a stable
        // source tag. Display names may be edited and must never identify an operation.
        Some("native") => {
            matches!(
                feature.get("source_tag").and_then(Value::as_str),
                Some("As-built" | "As-built Joint")
            ) || is_occurrence_item(feature)
        }
        _ => false,
    }
}

/// A native timeline item that works on component occurrences only, as cadmpeg names it.
fn is_occurrence_item(feature: &Value) -> bool {
    operation_kind(feature) == Some("native")
        && operation(feature)
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(dutchman_core::is_native_occurrence_item)
}

/// The tagged operation enum, looking through the definition wrapper.
fn operation_enum(feature: &Value) -> &Value {
    let definition = feature.get("definition").unwrap_or(&Value::Null);
    match definition.get("kind").and_then(Value::as_str) {
        Some("post_process") => definition
            .pointer("/value/operation")
            .unwrap_or(&Value::Null),
        Some("operation") => definition.get("value").unwrap_or(&Value::Null),
        _ => &Value::Null,
    }
}

/// The payload of the feature's operation on the CADIR v11 wire.
fn operation(feature: &Value) -> &Value {
    operation_enum(feature).get("value").unwrap_or(&Value::Null)
}

fn operation_kind(feature: &Value) -> Option<&str> {
    operation_enum(feature).get("kind").and_then(Value::as_str)
}

/// Whether a step is a sheet metal operation, also where it was not projected.
fn is_sheet_metal(feature: &Value) -> bool {
    let name = match operation_kind(feature) {
        Some("native") => operation(feature).get("kind").and_then(Value::as_str),
        kind => kind,
    };
    // An unread step's kind can start with its format, as in `sldprt:sheet_metal_bend`.
    name.and_then(|name| name.rsplit(':').next())
        .is_some_and(|name| name.starts_with("sheet_metal"))
}

/// The CADIR operation name of a feature (`extrude`, `fillet`, …).
fn kind(feature: &Value) -> String {
    if operation_kind(feature) == Some("stored_geometry")
        && feature
            .pointer("/source_properties/design_reference")
            .is_some()
    {
        return "design_reference".into();
    }

    operation_kind(feature).unwrap_or("unknown").to_owned()
}

/// The message for an input selection of a form that is not mapped, naming that form:
/// `noun` is `face`, `edge` or `body`, `kind` the CADIR selection kind that was found.
pub(crate) fn unsupported_selection(noun: &str, kind: Option<&str>) -> String {
    let nouns = if noun == "body" {
        "bodies".to_owned()
    } else {
        format!("{noun}s")
    };
    match kind {
        Some("historical") => {
            format!("a {noun} from an earlier history state is not supported yet")
        }
        Some("historical_set") => {
            format!("{nouns} from an earlier history state are not supported yet")
        }
        Some("historical_partial") => format!(
            "a {noun} selection from an earlier history state with some {nouns} unresolved is \
             not supported yet"
        ),
        Some("native" | "native_set") => format!(
            "a native {noun} reference is not supported yet: cadmpeg does not resolve it to a \
             model {noun}"
        ),
        Some("unresolved") => format!(
            "an unresolved {noun} reference is not supported yet: cadmpeg did not resolve it \
             to a model {noun}"
        ),
        Some("generated") => {
            format!("a {noun} generated by an earlier feature is not supported yet")
        }
        Some("local") => {
            format!("a {noun} local to an earlier feature is not supported yet")
        }
        Some("faces" | "edges" | "bodies") => {
            format!("a {noun} selection in this form is not supported yet")
        }
        Some(other) => format!("a {noun} selection of kind {other} is not supported yet"),
        None => format!("a {noun} selection with no kind is not supported yet"),
    }
}

/// A short description of a feature's form, from its extent, start, hole form or group
/// count. It holds no names and no sizes.
pub(crate) fn variant(feature: &Value) -> Option<String> {
    let op = operation(feature);
    let kind = kind(feature);
    let text = |pointer: &str| op.pointer(pointer).and_then(Value::as_str);
    let end = |termination: Option<&str>| match termination {
        Some("blind") => "blind",
        Some("through_all") => "through all",
        Some("to_face") => "to a face",
        Some("to_plane") => "to a plane",
        Some("to_vertex") => "to a vertex",
        Some("to_first") => "to the first face",
        Some("to_last") => "to the last face",
        Some("to_shape") => "to a shape",
        _ => "other end",
    };
    let mut parts = Vec::new();
    match kind.as_str() {
        "extrude" => {
            parts.push(match text("/extent/kind") {
                Some("symmetric") => "symmetric".to_owned(),
                Some("two_sided") => format!(
                    "two sides, {} and {}",
                    end(text("/extent/first/termination/kind")),
                    end(text("/extent/second/termination/kind"))
                ),
                _ => end(text("/extent/side/termination/kind")).to_owned(),
            });
            match text("/start/kind") {
                Some("from_face") => parts.push("start from a face".to_owned()),
                Some("from_plane") => parts.push("start from a plane".to_owned()),
                Some("offset_profile_plane") => parts.push("offset start".to_owned()),
                _ => {}
            }
        }
        "hole" => {
            let form = op
                .pointer("/shape/construction/value/kind/kind")
                .and_then(Value::as_str)
                .unwrap_or("other");
            parts.push(form.replace('_', " "));
            parts.push(end(text("/extent/kind")).to_owned());
            if op.get("both_sides").is_some() {
                parts.push("to both sides".to_owned());
            }
        }
        "fillet" | "chamfer" => {
            let groups = op
                .get("groups")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if groups > 0 {
                parts.push(format!(
                    "{groups} {} group{}",
                    if kind == "fillet" {
                        "radius"
                    } else {
                        "distance"
                    },
                    if groups == 1 { "" } else { "s" }
                ));
            }
        }
        _ => return None,
    }
    Some(format!("{kind}, {}", parts.join(", ")))
}

/// A feature's source name, else its kind, for the report and the timeline.
fn name(feature: &Value) -> Option<&str> {
    feature
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
}

/// What is said of a step whose several solids get no name.
const UNTOLD_BODIES: &str = "it makes several bodies at once, and the source does not say which \
    is which: they keep SolidCraft's names and default look";

/// What a refused step adds that selects one of those bodies.
const UNTOLD_BODY: &str = "the step that made this body made several at once, and the source does \
    not say which is which";

/// Whether `value` holds one of `ids` as a value of its own.
fn picks_any(value: &Value, ids: &BTreeSet<String>) -> bool {
    match value {
        _ if ids.is_empty() => false,
        Value::String(text) => ids.contains(text),
        Value::Array(rows) => rows.iter().any(|row| picks_any(row, ids)),
        Value::Object(fields) => fields.values().any(|field| picks_any(field, ids)),
        _ => false,
    }
}

/// A feature as the report names it.
fn describe(feature: &Value) -> String {
    match name(feature) {
        Some(name) => format!("feature \"{name}\""),
        None => format!("{} feature", kind(feature)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::design;
    use crate::testing::{cube, design_with as with};

    #[test]
    fn a_selection_before_the_last_join_of_any_kind_is_not_certain() {
        let extrude = |op: &str| json!({"kind": "extrude", "value": {"op": op}});
        let row = |id: &str, ordinal: u64, definition: Value| {
            json!({"id": id, "ordinal": ordinal, "outputs": ["x"],
                "definition": {"kind": "operation", "value": definition}})
        };
        let thin = json!({"features": [{"id": "last", "definition": {"operation": {"value": {
            "output": {"boolean": {"op": {"kind": "join"}}}}}}}]});
        let cases = [
            (
                json!({"kind": "sweep", "value": {"shape": {"op": "join"}}}),
                Value::Null,
            ),
            (
                json!({"kind": "coil", "value": {"result": {"operation": "join"}}}),
                Value::Null,
            ),
            (json!({"kind": "pattern", "value": {}}), Value::Null),
            (extrude("new_body"), thin),
            (extrude("join"), Value::Null),
            (json!({"kind": "native", "value": {}}), Value::Null),
            (json!({"kind": "unresolved", "value": {}}), Value::Null),
            (json!({"value": {}}), Value::Null),
        ];
        for (last, design) in cases {
            let model = json!({
                "bodies": [{"id": "x", "name": "Main"}],
                "features": [
                    row("a", 1, extrude("new_body")),
                    row("b", 2, extrude("new_body")),
                    row("first", 3, extrude("join")),
                    row("last", 5, last.clone()),
                ],
            });
            let mut ctx = Context::testing(&model);
            ctx.design = &design;
            for at in 0..2 {
                extrude::body_names(&model["features"][at], &mut ctx, "new_body").unwrap();
            }
            let selection = json!({"kind": "bodies", "value": ["x"]});
            let selected = |ordinal: u64| {
                modify::body_names(
                    &json!({"id": "by-name", "ordinal": ordinal}),
                    &selection,
                    &ctx,
                )
            };
            assert!(selected(4).is_err(), "{last}");
            assert_eq!(selected(6), Ok(vec!["Main".to_owned()]), "{last}");
        }
    }

    #[test]
    fn two_bodies_joined_later_keep_their_own_names_and_neither_is_picked_silently() {
        let made = |id: &str, ordinal: u64, op: &str| {
            json!({"id": id, "ordinal": ordinal, "outputs": ["x"], "definition": {
                "kind": "operation", "value": {"kind": "extrude", "value": {"op": op}}}})
        };
        let model = json!({
            "bodies": [{"id": "x", "name": "Main"}],
            "features": [
                made("a", 1, "new_body"),
                made("b", 2, "new_body"),
                made("join", 4, "join"),
            ],
        });
        let mut ctx = Context::testing(&model);
        let mut name =
            |at: usize| extrude::body_names(&model["features"][at], &mut ctx, "new_body");
        assert_eq!(name(0), Some(vec!["Main".to_owned()]));
        assert_eq!(name(1), Some(vec!["Main (2)".to_owned()]));
        let selection = json!({"kind": "bodies", "value": ["x"]});
        let selected = |ordinal: u64| {
            modify::body_names(
                &json!({"id": "by-name", "ordinal": ordinal}),
                &selection,
                &ctx,
            )
        };
        assert!(selected(3).is_err());
        assert_eq!(selected(5), Ok(vec!["Main".to_owned()]));
    }

    #[test]
    fn a_base_face_extrude_needs_a_matching_source_result() {
        let fit = |max| {
            infer::Fit::Matches(infer::Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: Some(crate::verify::Deviation {
                    max,
                    size: 10.0,
                    faces: Some((6, 6)),
                }),
            })
        };
        assert_eq!(super::base_face_refusal(Ok(fit(0.0))), None);
        let differs = super::base_face_refusal(Ok(fit(1.5))).unwrap();
        assert!(
            differs.ends_with("surfaces differ by 1.500000 mm"),
            "{differs}"
        );
        let differs =
            super::base_face_refusal(Ok(infer::Fit::Differs("a body's area differs".to_owned())))
                .unwrap();
        assert!(differs.ends_with(": a body's area differs"), "{differs}");
        let missing = super::base_face_refusal(Err(super::NO_RESULT_AFTER.to_owned())).unwrap();
        assert!(
            missing.contains("without a matching source result check")
                && missing.ends_with("the source states no result after this feature"),
            "{missing}"
        );
        assert!(super::base_face_refusal(Ok(infer::Fit::Unknown)).is_some());
        assert!(
            super::base_face_refusal(Ok(infer::Fit::Exhausted("out of time".to_owned()))).is_some()
        );
    }

    #[test]
    fn a_later_pattern_repeats_every_part_of_one_step() {
        let written = [
            json!({"type": "sheet_flange", "name": "Flange (bend 1)"}),
            json!({"type": "sketch", "name": "Sketch"}),
        ];
        let mapped = json!({"type": "sheet_flange", "name": "Flange"});
        assert_eq!(
            other_parts(&mapped, written.iter()),
            ["Flange (bend 1)".to_owned()]
        );
        let remove = json!({"type": "remove", "name": "Copy"});
        assert!(other_parts(&remove, written.iter()).is_empty());
    }

    #[test]
    fn only_sketches_and_datums_build_no_body() {
        let of = |kinds: &[&str]| History {
            features: kinds.iter().map(|kind| json!({"type": kind})).collect(),
            ..History::default()
        };
        assert!(of(&["sketch", "sketch", "datum_plane"]).builds_no_body());
        for kind in ["extrude", "fillet", "import", "remove", "not known"] {
            assert!(!of(&["sketch", kind]).builds_no_body(), "{kind}");
        }
        let untyped = History {
            features: vec![json!({"id": 1})],
            ..History::default()
        };
        assert!(!untyped.builds_no_body());
    }

    #[test]
    fn a_stopped_prefix_is_unreachable_only_when_nothing_after_it_builds() {
        let mut history = History {
            features: vec![
                json!({"id": 1, "type": "sketch"}),
                json!({"id": 2, "type": "extrude"}),
            ],
            sources: [(1, 0), (2, 1)].into(),
            ..History::default()
        };
        history.growth = vec![
            Growth::Inert,
            Growth::Builds,
            Growth::Rounds,
            Growth::Rounds,
        ];
        assert_eq!(history.unreachable_prefix(), Some(false));
        history.growth = vec![
            Growth::Inert,
            Growth::Builds,
            Growth::Removes,
            Growth::Inert,
        ];
        assert_eq!(history.unreachable_prefix(), Some(true));
        history.growth = vec![
            Growth::Inert,
            Growth::Builds,
            Growth::Rounds,
            Growth::Builds,
        ];
        assert_eq!(history.unreachable_prefix(), None);
        // Nothing follows the last retained feature: the whole history has its own check.
        history.growth = vec![Growth::Inert, Growth::Builds, Growth::Inert];
        assert_eq!(history.unreachable_prefix(), None);
    }

    #[test]
    fn an_unread_later_feature_leaves_a_prefix_refutable_unless_one_may_move_it() {
        let mut history = History {
            features: vec![
                json!({"id": 1, "type": "sketch"}),
                json!({"id": 2, "type": "extrude"}),
                json!({"id": 3, "type": "hole"}),
            ],
            sources: [(1, 0), (2, 1), (3, 2)].into(),
            ..History::default()
        };
        let kept = [Growth::Inert, Growth::Builds, Growth::Removes];
        for (after, unreachable, refutable) in [
            // The unread hole after kept holes: the kept body is compared as before a cut.
            (vec![Growth::Removes], Some(true), false),
            (vec![Growth::Removes, Growth::Builds], None, true),
            (vec![Growth::Builds, Growth::Displaces], None, false),
            (vec![Growth::Removes, Growth::Displaces], None, false),
            (vec![Growth::Inert], None, false),
            (vec![], None, false),
        ] {
            history.growth = kept.iter().chain(&after).copied().collect();
            assert_eq!(history.unreachable_prefix(), unreachable, "{after:?}");
            assert_eq!(history.refutable_prefix(), refutable, "{after:?}");
        }
    }

    #[test]
    fn source_features_are_classed_by_what_they_can_do_to_the_bodies_before_them() {
        let with_op = |kind: &str, op: &str| json!({"definition": {"kind": "operation", "value": {"kind": kind, "value": {"op": op}}}});
        assert_eq!(growth_of(&with_op("fillet", "")), Growth::Rounds);
        assert_eq!(growth_of(&with_op("extrude", "cut")), Growth::Removes);
        assert_eq!(growth_of(&with_op("extrude", "join")), Growth::Builds);
        assert_eq!(growth_of(&with_op("revolve", "intersect")), Growth::Removes);
        assert_eq!(growth_of(&with_op("sweep", "cut")), Growth::Builds);
        assert_eq!(growth_of(&with_op("sketch", "")), Growth::Inert);
        assert_eq!(growth_of(&with_op("hole", "")), Growth::Removes);
        for building in ["shell", "sheet_metal_edge_flange"] {
            assert_eq!(
                growth_of(&with_op(building, "")),
                Growth::Builds,
                "{building}"
            );
        }
        for moving in [
            "move_body",
            "delete_body",
            "combine",
            "split_body",
            "native",
            "unresolved",
            "unknown",
        ] {
            assert_eq!(
                growth_of(&with_op(moving, "")),
                Growth::Displaces,
                "{moving}"
            );
        }
        let native = |class: &str| json!({"definition": {"kind": "operation", "value": {"kind": "native", "value": {"kind": class}}}});
        for class in [
            "Protrusion",
            "f3d:EdgeFlange",
            "Onshape extrude: startOffset is not supported yet",
            "Onshape linearPattern: linearPattern features are not supported yet",
        ] {
            assert_eq!(growth_of(&native(class)), Growth::Builds, "{class}");
        }
        for class in [
            "MoveBodies",
            "Scaling",
            "ExtrudeAndMove",
            "feature",
            "InventorFeature",
            "Onshape transform: transform features are not supported yet",
            "Onshape feature: extrude: its face is not resolved",
            "Onshape design scope: its extrude is not resolved",
            "Onshape draft: custom FeatureScript feature Draft is not supported yet",
        ] {
            assert_eq!(growth_of(&native(class)), Growth::Displaces, "{class}");
        }
        // The design layer hands a step it did not read on as a native row naming its family.
        assert_eq!(growth_of(&native("hole")), Growth::Removes);
        for class in ["extrude", "pattern", "helical_sweep", "unresolved loft"] {
            assert_eq!(growth_of(&native(class)), Growth::Builds, "{class}");
        }
        for class in [
            "combine",
            "move_body",
            "unresolved move_object",
            "unresolved",
        ] {
            assert_eq!(growth_of(&native(class)), Growth::Displaces, "{class}");
        }
        let unresolved = |family: &str| json!({"definition": {"kind": "operation", "value": {"kind": "unresolved", "value": {"family": family}}}});
        assert_eq!(growth_of(&unresolved("loft")), Growth::Builds);
        for family in ["move_object", "combine", "delete_face", "move_face", "brep"] {
            assert_eq!(
                growth_of(&unresolved(family)),
                Growth::Displaces,
                "{family}"
            );
        }
        let mut suppressed = with_op("extrude", "join");
        suppressed["suppressed"] = json!(true);
        assert_eq!(growth_of(&suppressed), Growth::Inert);
    }

    /// A row the projection left `native`, and what the design states of it beside the row.
    fn refused(kind: &str) -> (Value, dutchman_core::design_history::StatedFeature) {
        let row = json!({"id": kind, "name": kind, "outputs": ["body#1"], "definition": {
            "kind": "operation", "value": {"kind": "native", "value": {"kind": kind,
                "parameters": {}, "projection_reason": "its picks are not resolved"}}}});
        let stated = dutchman_core::design_history::StatedFeature {
            kind: kind.to_owned(),
            reason: Some("its picks are not resolved".to_owned()),
            values: BTreeMap::from([("output.boolean.op".to_owned(), json!("cut"))]),
            truncated: false,
        };
        (row, stated)
    }

    #[test]
    fn a_refused_feature_is_classed_only_when_its_kind_alone_settles_it() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        // Each kind, what its row alone says, and what it says with the stated kind.
        for (kind, unstated, growth) in [
            ("sketch", Growth::Displaces, Growth::Inert),
            ("spatial_sketch", Growth::Displaces, Growth::Inert),
            ("datum", Growth::Displaces, Growth::Inert),
            ("fillet", Growth::Builds, Growth::Rounds),
            ("chamfer", Growth::Builds, Growth::Rounds),
            // These can add or remove material: the stated Boolean settles nothing here.
            ("extrude", Growth::Builds, Growth::Builds),
            ("revolve", Growth::Builds, Growth::Builds),
            ("sweep", Growth::Builds, Growth::Builds),
            ("loft", Growth::Builds, Growth::Builds),
            // A hole only removes material.
            ("hole", Growth::Removes, Growth::Removes),
            ("shell", Growth::Builds, Growth::Builds),
            ("draft", Growth::Builds, Growth::Builds),
            ("pattern", Growth::Builds, Growth::Builds),
            // A combine consumes bodies.
            ("combine", Growth::Displaces, Growth::Displaces),
        ] {
            let (row, stated) = refused(kind);
            assert_eq!(ctx.growth_of(&row), unstated, "{kind}");
            ctx.stated.insert(kind.to_owned(), stated);
            assert_eq!(ctx.growth_of(&row), growth, "{kind}");
            assert_eq!(ctx.refused_reference(&row), growth == Growth::Inert);
        }
    }

    #[test]
    fn a_feature_with_a_projection_reason_is_never_mapped() {
        let model = json!({});
        for kind in [
            "extrude",
            "revolve",
            "fillet",
            "chamfer",
            "hole",
            "shell",
            "draft",
            "pattern",
            "combine",
            "sweep",
            "loft",
            "sketch",
            "spatial_sketch",
            "datum",
        ] {
            let mut ctx = Context::testing(&model);
            let (row, stated) = refused(kind);
            ctx.stated.insert(kind.to_owned(), stated);
            let mut built = Vec::new();
            let mapped = map_feature(&row, &mut ctx, &mut Report::default(), &mut built);
            assert_eq!(
                mapped.err().as_deref(),
                Some("its picks are not resolved"),
                "{kind}"
            );
            assert!(
                built.is_empty() && ctx.extra.is_empty() && !ctx.builds,
                "{kind}"
            );
        }
    }

    #[test]
    fn a_recovered_final_hole_is_kept_only_when_the_result_matches() {
        type Verdict = fn() -> Result<infer::Fit, String>;
        let cases: [(Verdict, Option<&str>); 4] = [
            (
                || {
                    Ok(infer::Fit::Matches(infer::Measure {
                        against: dutchman_core::InferredAgainst::OriginalShape,
                        deviation: None,
                    }))
                },
                None,
            ),
            (
                || Ok(infer::Fit::Differs("volume".to_owned())),
                Some("differs from the source result: volume"),
            ),
            (
                || Ok(infer::Fit::Unknown),
                Some("needs a verified final body"),
            ),
            (
                || Err("no evaluator".to_owned()),
                Some("not verified against the final body: no evaluator"),
            ),
        ];
        for (verdict, refusal) in cases {
            let placement = json!({"position":{"x":0.0,"y":0.0,"z":0.0},
                "direction":{"x":0.0,"y":0.0,"z":1.0}});
            let mut pending = face_profile::inferred_hole_target(&[placement]).unwrap();
            pending.feature = 1;
            pending.face.as_mut().unwrap().inferred_point_side = true;
            let mut mapping = Mapping {
                notes: Report::default(),
                result: Ok(History {
                    features: vec![
                        json!({"id": 1, "type": "extrude"}),
                        json!({"id": 2, "type": "hole", "_hole_entry_result": true}),
                    ],
                    blends: vec![pending],
                    ..History::default()
                }),
                features: vec![FeatureOutcome {
                    source_id: None,
                    selected_face_ids: Vec::new(),
                    fillet_order_evidence: None,
                    blend_diagnostics: Vec::new(),
                    output: Default::default(),
                    name: None,
                    kind: "hole".to_owned(),
                    status: FeatureStatus::Mapped,
                    reason: None,
                    ordinal: None,
                    variant: None,
                    profile_unverified: false,
                    body_unchecked: false,
                    reapplied: false,
                    final_body: false,
                    inferred: None,
                    stated: None,
                }],
                references: History::default(),
                keep_sketches: false,
                withdrawn: Vec::new(),
            };
            prove_blends(
                &mut mapping,
                |_, after, _| {
                    Ok(after
                        .iter()
                        .map(|_| {
                            Ok(crate::verify::Replay {
                                bodies: vec![(
                                    "round".to_owned(),
                                    vec![crate::verify::ReplayedEdge {
                                        start: [5.0, 0.0, 0.0],
                                        end: [5.0, 0.0, 0.0],
                                        mid: [-5.0, 0.0, 0.0],
                                        length: std::f64::consts::TAU * 5.0,
                                        name: "entry|wall".to_owned(),
                                        index: None,
                                        circle: Some(crate::verify::ReplayedCircle {
                                            center: [0.0, 0.0, 0.0],
                                            axis: [0.0, 0.0, 1.0],
                                            radius: 5.0,
                                            length: std::f64::consts::TAU * 5.0,
                                            whole: true,
                                        }),
                                    }],
                                )],
                                faces: vec![vec![crate::verify::ReplayedFace {
                                    name: "entry".to_owned(),
                                    area: std::f64::consts::PI * 25.0,
                                    normal: Some([0.0, 0.0, 1.0]),
                                    cylinder: None,
                                    point: [0.0, 0.0, 0.0],
                                }]],
                            })
                        })
                        .collect())
                },
                |_, _| infer::Fit::Unknown,
                |_, _, final_state, _| {
                    assert!(final_state);
                    verdict()
                },
                |_, _, _| Ok(infer::Fit::Unknown),
                |_, _| Err(String::new()),
                |_| None,
            );
            let row = &mapping.features[0];
            let noted = mapping
                .notes
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("one face at the hole positions"));
            match refusal {
                None => {
                    assert_eq!(row.status, FeatureStatus::Mapped, "{:?}", row.reason);
                    assert!(noted);
                    let history = mapping.result.unwrap();
                    assert_eq!(history.features[1]["body"], "round");
                    assert!(history.features[1].get("_hole_entry_result").is_none());
                }
                Some(expected) => {
                    assert_eq!(row.status, FeatureStatus::Blocked);
                    assert!(row.reason.as_ref().unwrap().contains(expected));
                    assert!(!noted);
                }
            }
        }
    }

    #[test]
    fn a_split_blend_stays_on_its_side_of_the_rollback_bar() {
        // The chamfer is step 1: the last one before the bar, then the first one past it.
        for (marker, live) in [(2, 3), (1, 1)] {
            let mut history = History {
                features: vec![
                    json!({"id": 1, "name": "Block", "type": "extrude"}),
                    json!({"id": 2, "name": "Edge", "type": "chamfer"}),
                    json!({"id": 3, "name": "Later", "type": "fillet"}),
                ],
                next_id: 4,
                sources: BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
                marker: Some(marker),
                ..History::default()
            };
            let selections = ["First", "Second"].map(|body| blend::Selection {
                body: body.to_owned(),
                points: vec![[0.0; 3]],
            });
            split_blend(&mut history, 1, 1, selections.into()).unwrap();
            assert_eq!(history.features.len(), 4);
            assert_eq!(history.timeline_marker(), Some(live));
        }
    }

    #[test]
    fn split_blends_keep_source_state_and_expand_later_feature_seeds() {
        let mut history = History {
            features: vec![
                json!({"id": 1, "name": "Block", "type": "extrude"}),
                json!({"id": 2, "name": "Treatment", "type": "fillet", "radius": "1 mm"}),
                json!({"id": 3, "name": "Treatment (2)", "type": "pattern", "features": ["Block", "Treatment"]}),
            ],
            next_id: 4,
            sources: BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
            stored_bodies: BTreeMap::from([(2, Vec::new())]),
            ..History::default()
        };
        let original = history.clone();
        split_blend(
            &mut history,
            1,
            1,
            vec![
                blend::Selection {
                    body: "First".to_owned(),
                    points: vec![[0.0; 3]],
                },
                blend::Selection {
                    body: "Second".to_owned(),
                    points: vec![[10.0; 3]],
                },
            ],
        )
        .unwrap();
        assert_eq!(
            history.features[3]["features"],
            json!(["Block", "Treatment", "Treatment (3)"])
        );
        assert_eq!(history.features[1]["id"], 4);
        assert_eq!(history.features[1]["name"], "Treatment");
        assert_eq!(history.features[2]["id"], 2);
        assert_eq!(history.features[2]["name"], "Treatment (3)");
        assert_eq!(history.features[1]["radius"], history.features[2]["radius"]);
        assert_eq!(history.sources.get(&4), Some(&1));
        assert_eq!(history.sources.get(&2), Some(&1));
        let mut rows: Vec<FeatureOutcome> = (0..3)
            .map(|_| FeatureOutcome {
                source_id: None,
                selected_face_ids: Vec::new(),
                fillet_order_evidence: None,
                blend_diagnostics: Vec::new(),
                output: Default::default(),
                name: None,
                kind: "fillet".to_owned(),
                status: FeatureStatus::Mapped,
                reason: None,
                ordinal: None,
                variant: None,
                profile_unverified: false,
                body_unchecked: false,
                reapplied: false,
                final_body: false,
                inferred: None,
                stated: None,
            })
            .collect();
        crate::output_links::history(&mut rows, &history, 10);
        assert_eq!(rows[1].output.ids, [14, 12]);
        assert_eq!(rows[1].output.method, dutchman_core::OutputMatch::Emitted);

        assert_eq!(
            history.stored_bodies.keys().copied().collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(history.next_id, 5);
        let mut over_limit = original;
        over_limit.features[2]["features"] = json!(vec!["Treatment"; pattern::MAX_SEEDS]);
        let selections = ["First", "Second"]
            .into_iter()
            .map(|body| blend::Selection {
                body: body.to_owned(),
                points: vec![[0.0; 3]],
            })
            .collect();
        assert!(split_blend(&mut over_limit, 1, 1, selections)
            .unwrap_err()
            .contains("10000 seeds"));
    }

    #[test]
    fn a_curved_offset_end_is_kept_only_when_its_result_matches() {
        let row = || FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: "extrude".to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        let matches = infer::Fit::Matches(infer::Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: None,
        });
        for (kind, refusal, fit, kept) in ["distance", "translated"]
            .into_iter()
            .zip([extrude::CURVED_DISTANCE, extrude::CURVED_TRANSLATION])
            .flat_map(|(kind, refusal)| {
                [
                    (matches.clone(), true),
                    (infer::Fit::Differs("another volume".to_owned()), false),
                    (infer::Fit::Unknown, false),
                ]
                .map(|(fit, kept)| (kind, refusal, fit, kept))
            })
        {
            let mut end = json!({"id": 2, "name": "End", "type": "extrude"});
            end[extrude::SHAPE_RESULT] = json!(true);
            end[extrude::CURVED_OFFSET_RESULT] = json!(kind);
            let mut mapping = Mapping {
                notes: Report::default(),
                result: Ok(History {
                    features: vec![json!({"id": 1, "name": "Block", "type": "extrude"}), end],
                    sources: BTreeMap::from([(1, 0), (2, 1)]),
                    blends: vec![blend::Pending {
                        feature: 1,
                        outcome: 1,
                        subject: "extrude \"End\"".to_owned(),
                        edges: Vec::new(),
                        named_edges: Vec::new(),
                        carriers: Vec::new(),
                        angle_chamfer: false,
                        offset_chamfer: false,
                        curvature: false,
                        square_faces: false,
                        unequal: None,
                        face: None,
                        extra: None,
                        trimmed: false,
                        path: false,
                        chain: false,
                    }],
                    mapped: 2,
                    total: 2,
                    next_id: 3,
                    ..Default::default()
                }),
                features: vec![row(), row()],
                references: History::default(),
                keep_sketches: false,
                withdrawn: Vec::new(),
            };
            let mut fit = Some(fit);
            prove_blends(
                &mut mapping,
                |_, _, _| Err("no replay".to_owned()),
                |_, _| infer::Fit::Unknown,
                |_, id, last, check| {
                    assert_eq!((id, last, check), (2, true, ResultCheck::Shape));
                    Ok(fit.take().unwrap())
                },
                |_, _, _| Ok(infer::Fit::Unknown),
                |_, _| Err(String::new()),
                |_| None,
            );
            let outcome = &mapping.features[1];
            if kept {
                assert_eq!(outcome.status, FeatureStatus::Mapped, "{outcome:?}");
                let features = &mapping.result.as_ref().unwrap().features;
                assert_eq!(
                    features[1],
                    json!({"id": 2, "name": "End", "type": "extrude"})
                );
            } else {
                assert_eq!(outcome.status, FeatureStatus::Blocked, "{outcome:?}");
                let reason = outcome.reason.as_deref().unwrap();
                assert!(reason.starts_with(refusal), "{reason}");
            }
        }
    }

    #[test]
    fn a_check_of_one_step_clears_only_that_step() {
        let row = |kind: &str| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: kind.to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        let kinds = ["sketch", "extrude", "fillet", "extrude"];
        let mut mapping = Mapping {
            notes: Report::default(),
            result: Ok(History {
                features: (1..)
                    .zip(kinds)
                    .map(|(id, kind)| json!({"id": id, "type": kind}))
                    .collect(),
                sources: [(1, 0), (2, 1), (3, 2), (4, 3)].into(),
                ..History::default()
            }),
            features: kinds.map(row).into(),
            references: History::default(),
            keep_sketches: true,
            withdrawn: Vec::new(),
        };
        for (confirmed, marked) in [
            (vec![], vec![1, 2, 3]),
            (vec![1], vec![2, 3]),
            (vec![1, 3], vec![2]),
            (vec![0, 1, 2, 3], vec![]),
        ] {
            let count = mark_unchecked(&mut mapping, &confirmed.into_iter().collect());
            let found: Vec<usize> = (0..4)
                .filter(|index| mapping.features[*index].body_unchecked)
                .collect();
            assert_eq!((count, found), (marked.len(), marked));
        }
        // A corner read as changing no shape stays unchecked until its body was compared, and
        // one after the stop is not looked at.
        for index in [1, 3] {
            mapping.features[index].kind = "sheet_metal_corner".into();
            mapping.features[index].status = FeatureStatus::NotNeeded;
        }
        mapping.features[2].status = FeatureStatus::Blocked;
        assert_eq!(unchanged_corners(&mapping), [1]);
        assert_eq!(mark_unchecked_corners(&mut mapping, &[1].into()), 0);
        assert_eq!(mark_unchecked_corners(&mut mapping, &Confirmed::new()), 1);
        assert!(mapping.features[1].body_unchecked);
        // A corner written with its flanges is not compared on its own either.
        mapping.features[1].kind = "sheet_metal_closed_corner".into();
        mapping.features[1].body_unchecked = false;
        assert_eq!(unchanged_corners(&mapping), [1]);
        assert_eq!(mark_unchecked_corners(&mut mapping, &Confirmed::new()), 0);
        assert_eq!(
            mark_unchecked_closed_corners(&mut mapping, &Confirmed::new()),
            1
        );
        assert!(mapping.features[1].body_unchecked);
    }

    /// A closed corner is written into its flanges. A stop at a flange, or between the flanges
    /// and the corner, takes the corner and what it changed out of the history.
    #[test]
    fn a_stop_before_a_closed_corner_takes_its_changes_back() {
        let row = |kind: &str, status| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: kind.to_owned(),
            status,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        let before = vec![
            json!({"id": 1, "type": "sheet_base", "rule": "Sheet"}),
            json!({"id": 2, "type": "sheet_flange"}),
            json!({"id": 3, "type": "sheet_flange"}),
        ];
        let mut after = before.clone();
        after[0]["rule"] = json!("Sheet gap");
        after[2]["corner_relief_shape"] = json!("round");
        after.push(json!({"id": 4, "type": "fillet"}));
        let mapping = || Mapping {
            notes: Report::default(),
            result: Ok(History {
                features: after.clone(),
                sources: [(1, 0), (2, 1), (3, 2), (4, 4)].into(),
                consumed: [(3, Edit::between(&before, &after))].into(),
                ..History::default()
            }),
            features: vec![
                row("sheet_metal_base_flange", FeatureStatus::Mapped),
                row("sheet_metal_edge_flange", FeatureStatus::Mapped),
                row("sheet_metal_edge_flange", FeatureStatus::Mapped),
                row("sheet_metal_closed_corner", FeatureStatus::NotNeeded),
                row("fillet", FeatureStatus::Mapped),
            ],
            references: History::default(),
            keep_sketches: true,
            withdrawn: Vec::new(),
        };
        for (stop, kept) in [(2, 2), (3, 3)] {
            let mut mapping = mapping();
            shorten(&mut mapping, stop, "it failed".to_owned());
            assert_eq!(mapping.features[3].status, FeatureStatus::Blocked);
            let history = mapping.result.unwrap();
            assert_eq!(history.features, before[..kept]);
            assert_eq!(history.mapped, stop);
        }
        // A stop after the corner keeps it.
        let mut mapping = mapping();
        shorten(&mut mapping, 4, "it failed".to_owned());
        assert_eq!(mapping.features[3].status, FeatureStatus::NotNeeded);
        assert_eq!(mapping.result.unwrap().features, after[..3]);
    }

    /// The reference sketches map the same from the arenas they read as from the whole
    /// model, and read no other arena (a debug build panics on one).
    #[test]
    fn sketches_read_the_same_from_the_arenas_they_need() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures");
        let mut mapped = 0;
        for name in [
            "design_sketch_constraints.f3d",
            "design_copy_paste.f3d",
            "generated_unit_cube.f3d",
            "container_metadata_only.f3d",
        ] {
            let Ok(model) = dutchman_core::read(
                dutchman_core::Format::FusionArchive,
                &root.join(name),
                &mut Report::default(),
            ) else {
                continue;
            };
            let whole = SketchWire::new();
            whole.set(dutchman_core::ir_wire::to_value(&model.ir).unwrap()["model"].clone());
            let subset = SketchWire::new();
            let (mut a_notes, mut b_notes) = (Report::default(), Report::default());
            let a = sketches_where(&model, &whole, &mut a_notes, &|_| true);
            let b = sketches_where(&model, &subset, &mut b_notes, &|_| true);
            let keys = |wire: &SketchWire| -> Vec<String> {
                wire.get()
                    .and_then(Value::as_object)
                    .map(|rows| rows.keys().cloned().collect())
                    .unwrap_or_default()
            };
            if let Some(held) = subset.get() {
                assert!(keys(&subset)
                    .iter()
                    .all(|k| wire::SKETCH_ARENAS.contains(&k.as_str())));
                let full = whole.get().unwrap();
                for arena in wire::SKETCH_ARENAS {
                    assert_eq!(held.get(arena), full.get(arena), "{name}: {arena}");
                }
            }
            assert_eq!(a.1, b.1, "{name}");
            assert_eq!(a.0.features, b.0.features, "{name}");
            assert_eq!(a.0.params, b.0.params, "{name}");
            assert_eq!(a.0.next_id, b.0.next_id, "{name}");
            assert_eq!(format!("{a_notes:?}"), format!("{b_notes:?}"), "{name}");
            mapped += a.0.features.len();
        }
        assert!(mapped > 0, "no fixture sketch mapped");
    }

    #[test]
    fn unsupported_selections_name_their_form() {
        assert_eq!(
            unsupported_selection("face", Some("historical")),
            "a face from an earlier history state is not supported yet"
        );
        assert!(unsupported_selection("edge", Some("native")).contains("a native edge reference"));
        assert!(unsupported_selection("face", Some("unresolved"))
            .starts_with("an unresolved face reference"));
        assert!(unsupported_selection("face", Some("generated"))
            .starts_with("a face generated by an earlier feature"));
        assert!(
            unsupported_selection("body", Some("local")).contains("local to an earlier feature")
        );
        assert_eq!(
            unsupported_selection("body", Some("historical_set")),
            "bodies from an earlier history state are not supported yet"
        );
        assert!(unsupported_selection("edge", Some("historical_partial"))
            .contains("with some edges unresolved"));
        assert!(unsupported_selection("edge", Some("weird")).contains("of kind weird"));
        assert!(unsupported_selection("edge", None).contains("with no kind"));
    }

    #[test]
    fn variants_describe_the_form_without_sizes() {
        let extrude = json!({"definition": {"kind":"operation", "value": {"kind": "extrude", "value": {"start": {"kind": "from_face"}, "extent": {"kind": "one_sided", "side": {"termination": {"kind": "to_plane"}}}}}}});
        assert_eq!(
            variant(&extrude).as_deref(),
            Some("extrude, to a plane, start from a face")
        );
        let hole = json!({"definition": {"kind":"operation", "value": {"kind": "hole", "value": {"shape": {"construction": {"kind": "form", "value": {"kind": {"kind": "counterbore"}}}, "diameter": 5.0}, "extent": {"kind": "through_all"}}}}});
        assert_eq!(
            variant(&hole).as_deref(),
            Some("hole, counterbore, through all")
        );
        let fillet = json!({"definition": {"kind":"operation", "value": {"kind": "fillet", "value": {"groups": [{"radius": 1.0}, {"radius": 2.0}]}}}});
        assert_eq!(variant(&fillet).as_deref(), Some("fillet, 2 radius groups"));
        assert_eq!(
            variant(
                &json!({"definition": {"kind":"operation", "value": {"kind": "native", "value": {"parameters": {}}}}})
            ),
            None
        );
    }

    #[test]
    fn row_lookups_reuse_one_borrowed_index_per_arena() {
        let faces: Vec<_> = (0..16_384)
            .map(|i| json!({"id": format!("synthetic:face:{i}"), "ordinal": i}))
            .collect();
        let model = json!({"faces": faces, "points": [{"id": "point"}]});
        let ctx = Context::testing(&model);
        assert!(ctx.rows.values().all(|index| index.get().is_none()));
        for row in ctx.arena("faces").iter().rev() {
            let id = row["id"].as_str().unwrap();
            assert!(std::ptr::eq(ctx.row("faces", id).unwrap(), row));
        }
        let index = ctx.rows["faces"].get().unwrap();
        assert_eq!(index.len(), 16_384);
        // Repeated misses also reuse the index; unrelated arenas stay unindexed.
        for _ in 0..16_384 {
            assert!(ctx.row("faces", "missing").is_none());
        }
        assert!(std::ptr::eq(ctx.rows["faces"].get().unwrap(), index));
        assert!(ctx.rows["points"].get().is_none());
        assert!(ctx.row("unknown", "point").is_none());
    }

    #[test]
    fn row_index_keeps_first_duplicate_and_arena_scope() {
        let model = json!({
            "faces": [null, {"id": 7}, {"id": "same", "value": 1},
                      {"id": "same", "value": 2}],
            "points": [{"id": "same", "value": 3}],
            "metadata": {"id": "same"}
        });
        let ctx = Context::testing(&model);
        assert_eq!(ctx.row("faces", "same").unwrap()["value"], 1);
        assert_eq!(ctx.row("points", "same").unwrap()["value"], 3);
        assert!(ctx.row("metadata", "same").is_none());
        assert!(ctx.row("faces", "7").is_none());
        assert!(Context::testing(&Value::Null)
            .row("faces", "same")
            .is_none());
    }

    /// A model-history feature row, as the mappers read it.
    fn feature(key: u32, ordinal: u64, name: &str, definition: Value) -> Value {
        json!({
            "id": format!("f3d:model:feature#{key}"),
            "ordinal": ordinal,
            "name": name,
            "suppressed": false,
            "definition": {"kind": "operation", "value": definition},
            "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [],
        })
    }

    /// A design datum plane (the XY plane). A timeline orders its features by position, so the
    /// legacy ordinal is not stated.
    fn datum(key: u32) -> Value {
        design::datum(key, "XY Plane")
    }

    fn opaque(key: u32, name: &str) -> Value {
        design::native(key, name, "Mystery")
    }

    #[test]
    fn spatial_dimension_parameters_follow_assembly_renaming() {
        let mut history = History {
            params: vec![json!({"name":"rise", "expr":"30 mm", "unit":"mm"})],
            features: vec![
                json!({"id":1, "type":"sketch", "sketch": {"wire_constraints": [{"id":"k1", "type":"distance", "a":{"wire":"w1","index":0}, "b":{"wire":"w1","index":1}, "param":"rise", "value":30.0}]}}),
            ],
            ..History::default()
        };
        let mut taken = ["rise".to_owned()].into_iter().collect();
        history.relocate(10, 2, "Part", &mut taken);
        assert_eq!(history.params[0]["name"], "Part_rise");
        assert_eq!(
            history.features[0]["sketch"]["wire_constraints"][0]["param"],
            "Part_rise"
        );
        assert_eq!(history.features[0]["id"], 11);
    }

    #[test]
    fn equation_and_coil_parameters_follow_assembly_renaming() {
        let mut history = History {
            params: vec![
                json!({"name":"pitch", "expr":"3 mm", "unit":"mm"}),
                json!({"name":"t", "expr":"2 mm", "unit":"mm"}),
            ],
            features: vec![
                json!({"id":1, "type":"sketch", "sketch": {"equations": [
                    {"degrees":{"curve":"s1","start":"0","end":"2 * pi * (pitch / 1 mm)",
                        "x":"(pitch) * t","y":"(t) * pitch"}},
                    {"curve":"s2","start":"0","end":"1","y":"pitch"}]}}),
                json!({"id":2, "type":"coil", "pitch":"pitch", "turns":"pitch / 1 mm"}),
            ],
            ..History::default()
        };
        let mut taken = ["pitch".to_owned(), "t".to_owned()].into_iter().collect();
        history.relocate(10, 2, "Part", &mut taken);
        let equations = &history.features[0]["sketch"]["equations"];
        assert_eq!(
            equations[0]["degrees"]["end"],
            "2 * pi * (Part_pitch / 1 mm)"
        );
        // The curve's variable is not the parameter of the same name.
        assert_eq!(equations[0]["degrees"]["x"], "(Part_pitch) * t");
        assert_eq!(equations[0]["degrees"]["y"], "(t) * Part_pitch");
        assert_eq!(equations[1]["y"], "Part_pitch");
        assert_eq!(history.features[1]["pitch"], "Part_pitch");
        assert_eq!(history.features[1]["turns"], "Part_pitch / 1 mm");
    }

    #[test]
    fn a_sheet_rules_thickness_parameter_follows_assembly_renaming() {
        let mut history = History {
            params: vec![json!({"name":"gauge", "expr":"2 mm", "unit":"mm"})],
            sheet_rules: vec![json!({"name":"Sheet 2 mm (gauge)", "thickness":"gauge"})],
            features: vec![
                json!({"id":1, "type":"sheet_base", "rule":"Sheet 2 mm (gauge)"}),
                json!({"id":2, "type":"sheet_flange", "height":"gauge", "radius":"1 mm"}),
            ],
            ..History::default()
        };
        let mut taken = ["gauge".to_owned()].into_iter().collect();
        history.relocate(10, 2, "Part", &mut taken);
        assert_eq!(history.sheet_rules[0]["thickness"], "Part_gauge");
        assert_eq!(history.sheet_rules[0]["name"], "Sheet 2 mm (Part_gauge)");
        assert_eq!(history.features[0]["rule"], "Sheet 2 mm (Part_gauge)");
        assert_eq!(history.features[1]["height"], "Part_gauge");
        assert_eq!(history.features[1]["radius"], "1 mm");
    }

    #[test]
    fn a_start_offset_parameter_follows_assembly_renaming() {
        let mut history = History {
            params: vec![json!({"name":"lift", "expr":"2 mm", "unit":"mm"})],
            features: vec![json!({"id":1, "type":"extrude", "extent":{"start_offset":"-lift"}})],
            ..History::default()
        };
        let mut taken = ["lift".to_owned()].into_iter().collect();
        history.relocate(10, 2, "Part", &mut taken);
        assert_eq!(history.features[0]["extent"]["start_offset"], "-Part_lift");
    }

    #[test]
    fn hole_location_sketch_follows_relocated_history() {
        let mut history = History {
            features: vec![
                json!({"id":3,"type":"sketch"}),
                json!({"id":4,"type":"hole","points":{"sketch":3,"ids":["p1"]}}),
            ],
            ..History::default()
        };
        history.relocate(10, 2, "Part", &mut Default::default());
        assert_eq!(history.features[0]["id"], 13);
        assert_eq!(history.features[1]["points"]["sketch"], 13);
        assert_eq!(history.features[1]["points"]["ids"], json!(["p1"]));
    }

    #[test]
    fn pattern_path_sketch_follows_relocated_history() {
        let mut history = History {
            features: vec![
                json!({"id":3,"type":"sketch"}),
                json!({"id":4,"type":"pattern",
                    "pattern":{"type":"path","path_sketch":3,"path":["c1"]}}),
            ],
            ..History::default()
        };
        history.relocate(10, 2, "Part", &mut Default::default());
        assert_eq!(history.features[0]["id"], 13);
        assert_eq!(history.features[1]["pattern"]["path_sketch"], 13);
        assert_eq!(history.features[1]["pattern"]["path"], json!(["c1"]));
    }

    #[test]
    fn a_path_pattern_keeps_its_sketch_and_measured_spacing_in_an_assembly() {
        let mut history = History {
            features: vec![
                json!({"id":3,"type":"sketch","sketch":{"constraints":[
                    {"id":"k1","type":"length","l":0,"value":5.0,"driven":true,
                     "driven_param":"Copies_reach"}]}}),
                json!({"id":4,"type":"pattern","pattern":{"type":"path","path_sketch":3,
                    "path":["l1"],"count":"2","spacing":"Copies_reach"}}),
                json!({"id":5,"type":"pattern","pattern":{"type":"path","path_sketch":3,
                    "path":["l1"],"count":"2","spacing":"20 mm"}}),
            ],
            ..History::default()
        };
        assert!(history.folded_sketches().is_empty());
        let mut taken = ["Copies_reach".to_owned()].into_iter().collect();
        history.relocate(10, 2, "Part", &mut taken);
        let measured = &history.features[0]["sketch"]["constraints"][0]["driven_param"];
        assert_eq!(measured, "Part_Copies_reach");
        assert_eq!(history.features[1]["pattern"]["path_sketch"], 13);
        assert_eq!(
            history.features[1]["pattern"]["spacing"],
            "Part_Copies_reach"
        );
        assert_eq!(history.features[2]["pattern"]["spacing"], "20 mm");
        assert!(taken.contains("Part_Copies_reach"));
    }

    #[test]
    fn body_renaming_updates_modify_operands() {
        let mut history = History {
            features: vec![
                json!({"body_names": ["Part"]}),
                json!({"target": "Part", "tools": ["Part"]}),
                json!({"bodies": ["Part"]}),
                json!({"body": "Part"}),
                json!({"targets": ["Part", "Other"]}),
                json!({"participants": ["Part", "Other"]}),
            ],
            ..History::default()
        };
        let mut taken = ["Part".to_owned()].into_iter().collect();
        history.rename_bodies("Second", &mut taken);
        assert_eq!(history.features[0]["body_names"], json!(["Part (Second)"]));
        assert_eq!(history.features[1]["target"], "Part (Second)");
        assert_eq!(history.features[1]["tools"], json!(["Part (Second)"]));
        assert_eq!(history.features[2]["bodies"], json!(["Part (Second)"]));
        assert_eq!(history.features[3]["body"], "Part (Second)");
        assert_eq!(
            history.features[4]["targets"],
            json!(["Part (Second)", "Other"])
        );
        assert_eq!(
            history.features[5]["participants"],
            json!(["Part (Second)", "Other"])
        );
    }

    #[test]
    fn renamed_prefix_requires_fresh_automatic_cleanup_names() {
        let mut history = History {
            features: vec![
                json!({"type":"extrude", "body_names":["Body 1"]}),
                json!({"type":"extrude", "operation":"new_body"}),
            ],
            replayed_bodies: Some(vec!["Body 1".into(), "Body 1 (2)".into()]),
            ..History::default()
        };
        let mut taken = ["Body 1".to_owned()].into_iter().collect();
        assert!(history.rename_bodies("Panel", &mut taken));
        assert_eq!(history.features[0]["body_names"], json!(["Body 1 (Panel)"]));
        // An entirely explicit prefix can still use the textual rename directly.
        history.replayed_bodies = Some(vec!["Body 1 (Panel)".into()]);
        assert!(!history.rename_bodies("Panel", &mut taken));
    }

    #[test]
    fn a_history_does_not_take_the_name_of_an_imported_body() {
        let mut taken = BodyNames::default();
        taken.reserve("Block");
        taken.reserve("Block");
        let mut history = History {
            features: vec![
                json!({"type": "extrude", "body_names": ["Block"]}),
                json!({"type": "chamfer", "body": "Block"}),
            ],
            ..History::default()
        };
        history.rename_bodies("Later", &mut taken);
        assert_eq!(history.features[0]["body_names"], json!(["Block (Later)"]));
        assert_eq!(history.features[1]["body"], "Block (Later)");
        assert!(taken.explicit.contains("Block (2)"));
    }

    #[test]
    fn default_import_names_follow_shape_order_without_reserving_cadir_names() {
        let mut taken: BodyNames = ["Block".to_owned()].into_iter().collect();
        let mut history = History {
            features: vec![json!({"body_names": ["Block", "Block (2)"]})],
            default_bodies: BTreeMap::from([
                ("Block".to_owned(), "Block".to_owned()),
                ("Block (2)".to_owned(), "Block".to_owned()),
            ]),
            looks: BTreeMap::from([("Block".to_owned(), json!({"color": [255, 0, 0]}))]),
            face_looks: vec![json!({"body": "Block (2)", "color": [0, 0, 255]})],
            ..History::default()
        };
        history.rename_bodies("Component", &mut taken);
        assert!(history.features[0].get("body_names").is_none());
        assert_eq!(
            history.default_bodies.keys().cloned().collect::<Vec<_>>(),
            ["Block (2)", "Block (3)"]
        );
        assert_eq!(history.looks["Block (2)"]["color"], json!([255, 0, 0]));
        assert_eq!(history.face_looks[0]["body"], "Block (3)");
        assert_eq!(taken.explicit, BTreeSet::from(["Block".to_owned()]));
        let mut next = History {
            features: vec![json!({"body_names": ["Block (2)"]})],
            ..History::default()
        };
        next.rename_bodies("Later", &mut taken);
        assert_eq!(next.features[0]["body_names"], json!(["Block (2)"]));
    }

    #[test]
    fn known_cadir_versions_are_read_and_others_refused() {
        assert!(check_version(&json!({"ir_version": "6"})).is_ok());
        for version in ["7", "8", "9", "10", "11"] {
            assert!(check_version(&json!({"ir_version": version})).is_ok());
        }
        assert_eq!(
            check_version(&json!({"ir_version": "12"})).unwrap_err(),
            "unsupported CADIR version \"12\" (Dutchman reads 6, 7, 8, 9, 10, 11)"
        );
        assert!(check_version(&json!({})).is_err());
    }

    #[test]
    fn sketches_nothing_is_built_on_or_the_source_hides_start_hidden() {
        let history = History {
            features: vec![
                json!({"id": 1, "type": "sketch"}),
                json!({"id": 2, "type": "sketch"}),
                json!({"id": 3, "type": "sketch"}),
                json!({"id": 4, "type": "sketch"}),
                json!({"id": 5, "type": "extrude", "sketch": 1}),
                json!({"id": 6, "type": "loft", "sections": [{"sketch": 3}]}),
            ],
            hidden: vec![3],
            ..History::default()
        };
        // 1 is extruded and shown; 2 is built on by nothing; 3 is lofted but hidden in the
        // source; 4 is built on by nothing.
        assert_eq!(history.hidden_sketches(), [json!(2), json!(3), json!(4)]);
    }

    #[test]
    fn programs_that_hide_absorbed_sketches_are_the_documented_ones() {
        for format in ["sldprt", "inventor", "solidedge", "fcstd", "alibre", "creo"] {
            assert!(format_hides_absorbed_sketches(format), "{format}");
        }
        for format in ["f3d", "onshape", "step", "rhino", "nx"] {
            assert!(!format_hides_absorbed_sketches(format), "{format}");
        }
    }

    #[test]
    fn an_absorbed_sketch_is_hidden_unless_the_source_shows_it() {
        let features = vec![
            json!({"id": 1, "type": "sketch"}),
            json!({"id": 2, "type": "sketch"}),
            json!({"id": 3, "type": "sketch"}),
            json!({"id": 4, "type": "sketch"}),
            json!({"id": 5, "type": "extrude", "sketch": 1}),
            json!({"id": 6, "type": "extrude", "sketch": 2}),
            json!({"id": 7, "type": "extrude", "sketch": 3}),
        ];
        // 1 is absorbed and states nothing; 2 is absorbed and shown; 3 is absorbed and hidden;
        // 4 is built on by nothing and states nothing.
        let history = |hides_absorbed| History {
            features: features.clone(),
            hidden: vec![3],
            shown: vec![2],
            hides_absorbed,
            ..History::default()
        };
        assert_eq!(
            history(true).hidden_sketches(),
            [json!(1), json!(3), json!(4)]
        );
        // Fusion and Onshape state visibility or leave an absorbed sketch shown.
        assert_eq!(history(false).hidden_sketches(), [json!(3), json!(4)]);
        // A sketch the source shows is shown even when nothing builds on it.
        let mut shown = history(true);
        shown.shown.push(4);
        assert_eq!(shown.hidden_sketches(), [json!(1), json!(3)]);
    }

    #[test]
    fn a_source_sketch_row_states_hidden_shown_or_nothing() {
        let mut history = History::default();
        note_visibility(&mut history, &json!({"visible": false}), 1);
        note_visibility(&mut history, &json!({"visible": true}), 2);
        note_visibility(&mut history, &json!({}), 3);
        assert_eq!((history.hidden, history.shown), (vec![1], vec![2]));
    }

    #[test]
    fn a_model_without_history_is_flattened() {
        let err = map(
            &cube(),
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .unwrap_err();
        assert_eq!(err, "the design carries no feature history");
    }

    fn no_history_reason(losses: &[(&str, &str)]) -> String {
        let mut notes = Report::default();
        for (code, detail) in losses {
            notes.push_coded(Severity::Degraded, *code, code, *detail);
        }
        map_until(
            &cube(),
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
            false,
            notes.losses(),
            None,
            &|| false,
        )
        .result
        .unwrap_err()
    }

    #[test]
    fn a_timeline_cadmpeg_could_not_decode_is_named_instead_of_no_history() {
        let reason = no_history_reason(&[
            ("f3d/geometry.nurbs-surface-carrier", "8 spline surfaces were decoded."),
            (
                "f3d/design.intent-undecoded",
                "Design intent was dropped because its decoding failed, so the dimension-companion and configuration reports were not produced: F3D sheet-metal settings frame or typed link is invalid",
            ),
        ]);
        assert_eq!(
            reason,
            "the design's feature timeline is in the file, but cadmpeg could not decode it (sheet-metal settings frame or typed link is invalid)"
        );
        let reason = no_history_reason(&[(
            "f3d/feature.timeline-undecoded",
            "the timeline record is damaged",
        )]);
        assert!(
            reason.contains("cadmpeg could not decode it (the timeline record is damaged)"),
            "{reason}"
        );
    }

    #[test]
    fn a_design_with_no_timeline_and_no_decoder_failure_keeps_the_plain_reason() {
        let reason = no_history_reason(&[(
            "f3d/geometry.nurbs-surface-carrier",
            "8 spline surfaces were decoded.",
        )]);
        assert_eq!(reason, "the design carries no feature history");
        assert_eq!(
            no_history_reason(&[]),
            "the design carries no feature history"
        );
    }

    #[test]
    fn transition_geometry_preserves_non_body_features() {
        for kind in [
            "sketch",
            "spatial_sketch",
            "datum_principal_plane",
            "datum_plane",
            "datum_offset_plane",
            "datum_axis",
            "datum_point",
            "datum_coordinate_system",
            "binder",
            "tree_node",
            "sheet_metal_rule",
            "insert_component",
            "component_transfer",
            "assembly_joint",
            "reference_image",
            "cosmetic_thread",
        ] {
            let feature = json!({"source_properties": {"transition_geometry": "unchanged"}, "definition": {"kind":"operation", "value": {"kind": kind, "value": {}}}});
            assert!(!unchanged_geometry(&feature), "{kind}");
        }
        let empty_base = json!({"source_properties": {"transition_geometry": "unchanged"}, "definition": {"kind":"operation", "value": {"kind": "base_feature", "value": {"bodies": {"kind": "resolved", "value": {"bodies": []}}}}}});
        assert!(!unchanged_geometry(&empty_base));
    }

    #[test]
    fn datum_planes_alone_build_no_geometry() {
        let model = with(cube(), vec![datum(1), datum(2)], Vec::new());
        let err = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .unwrap_err();
        assert_eq!(err, "no feature in the history builds geometry");
    }

    /// A v11 feature row whose operation is `kind` with payload `value`.
    fn op_row(
        id: &str,
        ordinal: u64,
        name: &str,
        kind: &str,
        value: Value,
        outputs: Value,
    ) -> Value {
        json!({"id": id, "ordinal": ordinal, "name": name, "suppressed": false,
            "definition": {"kind": "operation", "value": {"kind": kind, "value": value}},
            "dependencies": [], "source_properties": {}, "source_content": [], "outputs": outputs})
    }

    #[test]
    fn delete_one_body_keeps_the_other_available() {
        let model = json!({"features":[],"bodies":[
            {"id":"body","name":"First"},{"id":"other","name":"Other"}],
            "feature_input_topologies":[{"id":"input","input_of":"remove","bodies":["body","other"]}]});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies = vec![
            ("body".into(), "First".into()),
            ("other".into(), "Other".into()),
        ];
        let remove = op_row(
            "remove",
            1,
            "Remove",
            "delete_body",
            json!({"mode":"delete_selected","bodies":{"kind":"historical","value":{"state":"input","bodies":["body"]}}}),
            json!([]),
        );
        let mut features = Vec::new();
        let mapped = map_feature(&remove, &mut ctx, &mut Report::default(), &mut features).unwrap();
        let Mapped::Feature(mapped) = mapped else {
            panic!("the removal maps");
        };
        assert_eq!(mapped["type"], "remove");
        assert_eq!(mapped["bodies"], json!(["First"]));
        assert_eq!(
            modify::body_names(
                &json!({}),
                &json!({"kind":"bodies","value":["other"]}),
                &ctx
            )
            .unwrap(),
            ["Other"]
        );
        assert_eq!(
            modify::body_names(&json!({}), &json!({"kind":"bodies","value":["body"]}), &ctx),
            Err("it selects a body that an earlier step removed".to_owned())
        );
    }

    #[test]
    fn a_body_the_final_model_omits_is_named_mirrored_and_removed() {
        let model = json!({"features": [], "feature_result_topologies": [
            {"id": "r", "output_of": "f:extrude", "members": [{"kind": "body", "id": "1"}]}]});
        let mut ctx = Context::testing(&model);
        let extrude = json!({"id": "f:extrude", "name": "Extrude 1", "outputs": []});
        assert_eq!(
            extrude::body_names(&extrude, &mut ctx, "new_body"),
            Some(vec!["Body 1".to_owned()])
        );
        let generated = json!({"kind": "generated", "value": {
            "bodies": [{"feature": "f:extrude", "local_id": "1"}], "native": "n"}});
        let mut features = Vec::new();
        let mirror = op_row(
            "f:mirror",
            3,
            "Mirror 1",
            "pattern",
            json!({"seeds": [{"kind": "bodies", "value": generated}],
                "pattern": {"kind": "mirror", "plane_origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                    "plane_normal": {"x": 1.0, "y": 0.0, "z": 0.0}}}),
            json!(["copy"]),
        );
        let Ok(Mapped::Feature(mapped)) =
            map_feature(&mirror, &mut ctx, &mut Report::default(), &mut features)
        else {
            panic!("the mirror maps");
        };
        assert_eq!(mapped["bodies"], json!(["Body 1"]));
        assert_eq!(mapped["combine"], json!(false));
        let remove = op_row(
            "f:remove",
            4,
            "Remove 1",
            "delete_body",
            json!({"bodies": generated, "mode": "delete_selected"}),
            json!([]),
        );
        let Ok(Mapped::Feature(mapped)) =
            map_feature(&remove, &mut ctx, &mut Report::default(), &mut features)
        else {
            panic!("the removal maps");
        };
        assert_eq!(mapped["type"], "remove");
        assert_eq!(mapped["bodies"], json!(["Body 1"]));
        assert_eq!(
            map_feature(&remove, &mut ctx, &mut Report::default(), &mut features).err(),
            Some("its generated body has no earlier mapped producer".to_owned())
        );
        let keep = op_row(
            "f:keep",
            5,
            "Keep 1",
            "delete_body",
            json!({"bodies": generated, "mode": "keep_selected"}),
            json!([]),
        );
        assert_eq!(
            map_feature(&keep, &mut ctx, &mut Report::default(), &mut features).err(),
            Some("removing every body except the selected ones is not supported yet".to_owned())
        );
        ctx.target_version = "0.30.0".parse().unwrap();
        assert_eq!(
            map_feature(&remove, &mut ctx, &mut Report::default(), &mut features).err(),
            Some(
                "removing a body is written for SolidCraft 0.40 or newer (target 0.30)".to_owned()
            )
        );
    }

    #[test]
    fn an_extruded_body_a_later_feature_changes_keeps_its_name_or_is_numbered() {
        // The final model holds the body with other faces, so the extrude has no outputs. The
        // body keeps the name the final model gives it, and a number without one.
        for (stored, written) in [(json!("Base"), "Base"), (json!(null), "Body 1")] {
            let model = json!({"features": [], "bodies": [{"id": "1", "name": stored}],
                "feature_result_topologies": [
                    {"id": "r", "output_of": "f:extrude",
                        "members": [{"kind": "body", "id": "1"}]}]});
            let mut ctx = Context::testing(&model);
            let extrude = json!({"id": "f:extrude", "outputs": []});
            assert_eq!(
                extrude::body_names(&extrude, &mut ctx, "new_body"),
                Some(vec![written.to_owned()])
            );
            assert!(ctx.split_names.is_empty());
        }
    }

    #[test]
    fn a_split_body_has_its_source_name_only_while_the_split_is_in_the_history() {
        let features = || {
            vec![
                json!({"id": 1, "type": "extrude", "body_names": ["Body 1"]}),
                json!({"id": 2, "type": "split", "body": "Body 1", "body_names": ["Base (1)"]}),
                json!({"id": 3, "type": "remove", "bodies": ["Body 1"]}),
            ]
        };
        let name = || SplitName {
            feature: 2,
            made: "Body 1".into(),
            given: "Base".into(),
        };
        let named = |features: Vec<Value>| {
            let mut history = History {
                features,
                hidden_bodies: vec!["Body 1".into()],
                ..History::default()
            };
            history.name_split_bodies(vec![name()]);
            history
        };
        let mut history = named(features());
        assert_eq!(history.features[0]["body_names"], json!(["Base"]));
        assert_eq!(history.features[1]["body"], "Base");
        assert_eq!(history.features[2]["bodies"], json!(["Base"]));
        assert_eq!(history.hidden_bodies, ["Base"]);
        // A replay that fails after the split keeps the name, and one that fails at the split
        // leaves what a history without it holds.
        history.sources = [(1, 0), (2, 1), (3, 2)].into_iter().collect();
        let shortened = |source: usize| {
            let mut mapping = Mapping {
                notes: Report::default(),
                result: Ok(history.clone()),
                features: Vec::new(),
                references: History::default(),
                keep_sketches: false,
                withdrawn: Vec::new(),
            };
            shorten(&mut mapping, source, "it failed".into());
            mapping.result.unwrap()
        };
        let kept = shortened(2);
        assert_eq!(kept.features, history.features[..2]);
        assert_eq!(kept.hidden_bodies, ["Base"]);
        let cut = shortened(1);
        assert_eq!(cut.features, features()[..1]);
        assert_eq!(cut.hidden_bodies, ["Body 1"]);
        // Neither a split that did not map nor a name in use changes anything.
        let before = features()[..1].to_vec();
        assert_eq!(named(before.clone()).features, before);
        let mut used = features();
        used.push(json!({"id": 4, "type": "extrude", "body_names": ["Base"]}));
        assert_eq!(named(used.clone()).features, used);
    }

    #[test]
    fn a_generated_body_name_is_not_given_to_a_later_body() {
        let model = json!({"features": [], "bodies": [{"id": "b", "name": null}],
            "feature_result_topologies": [
                {"id": "r", "output_of": "f:first", "members": [{"kind": "body", "id": "1"}]}]});
        let mut ctx = Context::testing(&model);
        let first = json!({"id": "f:first", "outputs": []});
        let later = json!({"id": "f:later", "outputs": ["b"]});
        assert_eq!(
            extrude::body_names(&first, &mut ctx, "new_body"),
            Some(vec!["Body 1".to_owned()])
        );
        assert_eq!(
            extrude::body_names(&later, &mut ctx, "new_body"),
            Some(vec!["Body 2".to_owned()])
        );
    }

    #[test]
    fn a_mirror_of_the_one_body_in_its_input_state_joins_when_it_outputs_that_body() {
        let state = |id: &str, of: &str, bodies: Value| {
            json!({"id": id, "input_of": of, "bodies": bodies, "faces": [], "edges": [],
                "vertices": [], "edge_geometry": []})
        };
        let model = json!({"features": [], "bodies": [{"id": "c", "name": null}],
            "feature_input_topologies": [
            state("one", "f:mirror", json!(["one:1"])),
            state("two", "f:two", json!(["two:1", "two:2"])),
            state("other", "f:else", json!(["other:1"]))]});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies.push(("b".into(), "Body 1".into()));
        let seed = |state: &str, body: &str| {
            json!([{"kind": "bodies", "value": {"kind": "historical",
                "value": {"state": state, "bodies": [body], "native": "n"}}}])
        };
        let plane = json!({"kind": "mirror", "plane_origin": {"x": 0.0, "y": 0.0, "z": 0.0},
            "plane_normal": {"x": 0.0, "y": -1.0, "z": 0.0}});
        let mirror = |id: &str, seeds: Value, outputs: Value| {
            op_row(
                id,
                2,
                "Mirror 1",
                "pattern",
                json!({"seeds": seeds, "pattern": plane.clone()}),
                outputs,
            )
        };
        let mut features = Vec::new();
        let mut run = |row: &Value, ctx: &mut Context| match map_feature(
            row,
            ctx,
            &mut Report::default(),
            &mut features,
        ) {
            Ok(Mapped::Feature(mapped)) => Ok(mapped),
            Ok(_) => Err("built nothing".to_owned()),
            Err(reason) => Err(reason),
        };
        let joined = run(
            &mirror("f:mirror", seed("one", "one:1"), json!(["b"])),
            &mut ctx,
        )
        .unwrap();
        assert_eq!(joined["bodies"], json!(["Body 1"]));
        assert_eq!(joined["combine"], json!(true));
        let copied = run(
            &mirror("f:mirror", seed("one", "one:1"), json!(["c"])),
            &mut ctx,
        )
        .unwrap();
        assert_eq!(copied["combine"], json!(false));
        assert_eq!(copied["body_names"], json!(["Body 2"]));
        let removed = modify::remove(
            &json!({"id": "f:remove"}),
            &json!({"mode": "delete_selected", "bodies": {"kind": "bodies", "value": ["c"]}}),
            &mut ctx,
        )
        .unwrap();
        assert_eq!(removed["bodies"], copied["body_names"]);
        assert_eq!(
            run(
                &mirror("f:two", seed("two", "two:1"), json!(["b"])),
                &mut ctx
            )
            .unwrap_err(),
            "a body from an earlier history state is not supported yet when that state holds \
             several bodies"
        );
        assert_eq!(
            run(
                &mirror("f:mirror", seed("other", "other:1"), json!(["b"])),
                &mut ctx
            )
            .unwrap_err(),
            "its input body state belongs to another feature"
        );
        ctx.named_bodies.push(("d".into(), "Body 2".into()));
        assert_eq!(
            run(
                &mirror("f:mirror", seed("one", "one:1"), json!(["b"])),
                &mut ctx
            )
            .unwrap_err(),
            "its one input body is not the one body an earlier feature named"
        );
    }

    #[test]
    fn skipped_opaque_fusion_does_not_block_later_history() {
        let skipped = design::native(1, "", "f3d:opaque");
        let model = with(cube(), vec![skipped, datum(2)], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(mapping.features[0].status, FeatureStatus::LeftOut);
        assert_eq!(
            mapping.features[0].reason.as_deref(),
            Some("an unidentified Fusion operation with no stored result was skipped")
        );
        assert_eq!(mapping.features[1].status, FeatureStatus::NotNeeded);
    }

    #[test]
    fn block_definitions_do_not_block_later_history() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        let mut report = Report::default();
        let mut preceding = Vec::new();
        for sketch in [Value::Null, json!("sketch:1")] {
            let feature = json!({"definition": {"kind": "operation",
                "value": {"kind": "sketch_block_definition", "value": {"sketch": sketch}}}});
            assert!(matches!(
                map_feature(&feature, &mut ctx, &mut report, &mut preceding),
                Ok(Mapped::Nothing)
            ));
        }
    }

    #[test]
    fn a_reference_image_builds_nothing() {
        let model = json!({"features": []});
        let mut ctx = Context::testing(&model);
        let canvas = json!({"id": "f3d:model:feature#7", "ordinal": 7, "name": "Canvas 1", "definition": {"kind": "operation", "value": {"kind": "reference_image", "value": {"asset": "f3d:model:asset#1"}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": []});
        let mut features = Vec::new();
        let mapped = map_feature(&canvas, &mut ctx, &mut Report::default(), &mut features);
        assert!(matches!(mapped, Ok(Mapped::Nothing)));
        assert!(features.is_empty());
    }

    #[test]
    fn localized_validation_reason_blocks_only_the_suffix() {
        let reasons = ["first", "second", "third"].map(|pick| {
            format!("a pick states {pick}, but the document stores no state at its anchor")
        });
        let reason = reasons.join("; ");
        let mut features = (1..=4)
            .map(|n| {
                design::feature(
                    n,
                    &format!("Step {n}"),
                    design::extrude(
                        1,
                        Some(json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"amount","value":{"kind":"literal","value":1.0}}})),
                        json!({"kind":"new_body"}),
                    ),
                )
            })
            .collect::<Vec<_>>();
        features.push(design::feature(
            5,
            "Refused",
            json!({"kind":"native","value":{
            "kind":"dutchman:validation-refused", "native_options":{},
            "source_settings":{"dutchman:validation_reason":{
                "kind":"text","value":{"kind":"literal","value":reason}}}}}),
        ));
        features.push(design::feature(
            6,
            "Later",
            design::extrude(
                1,
                Some(json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"amount","value":{"kind":"literal","value":1.0}}})),
                json!({"kind":"new_body"}),
            ),
        ));
        let model = design::with_design(
            cube(),
            features,
            vec![design::square_sketch(1, 1, 1.0)],
            Vec::new(),
        );
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert!(mapping
            .result
            .unwrap()
            .stop
            .as_deref()
            .unwrap()
            .ends_with(reason.as_str()));
        for name in ["Step 1", "Step 2", "Step 3", "Step 4"] {
            assert_eq!(
                mapping
                    .features
                    .iter()
                    .find(|f| f.name.as_deref() == Some(name))
                    .unwrap()
                    .status,
                FeatureStatus::Mapped
            );
        }
        let refused = mapping
            .features
            .iter()
            .find(|f| f.name.as_deref() == Some("Refused"))
            .unwrap();
        assert_eq!(refused.status, FeatureStatus::Blocked);
        assert_eq!(refused.reason.as_deref(), Some(reason.as_str()));
        assert_eq!(
            mapping
                .features
                .iter()
                .find(|f| f.name.as_deref() == Some("Later"))
                .unwrap()
                .status,
            FeatureStatus::Blocked
        );
    }

    #[test]
    fn unordered_modeling_group_keeps_the_built_prefix() {
        let mut model = design::with_design(
            cube(),
            vec![
                design::feature(
                    1,
                    "Block",
                    design::extrude(
                        1,
                        Some(
                            json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":{"kind":"literal","value":1.0}}}),
                        ),
                        json!({"kind":"new_body"}),
                    ),
                ),
                design::native(2, "Refused", "unknown_operation"),
                design::native(3, "Later", "unknown_operation"),
            ],
            vec![design::square_sketch(1, 1, 1.0)],
            Vec::new(),
        );
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        wire["design"]["containers"][0]["value"]["members"] = json!([
            {"kind":"feature","value":design::feature_id(1)},
            {"kind":"container","value":"synthetic:design:container#group"},
            {"kind":"feature","value":design::feature_id(3)}]);
        wire["design"]["containers"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "kind":"unordered","value":{"id":"synthetic:design:container#group","kind":"group",
                "members":[{"kind":"feature","value":design::feature_id(2)}]}}));
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        let history = mapping.result.unwrap();
        assert!(history.stop.as_deref().unwrap().contains("unordered group"));
        assert!(mapping
            .features
            .iter()
            .any(|f| f.status == FeatureStatus::Mapped));
        let refused = mapping
            .features
            .iter()
            .find(|f| f.name.as_deref() == Some("Refused"))
            .unwrap();
        assert_eq!(refused.status, FeatureStatus::Blocked);
        let later = mapping
            .features
            .iter()
            .find(|f| f.name.as_deref() == Some("Later"))
            .unwrap();
        assert_eq!(later.status, FeatureStatus::Blocked);
    }

    #[test]
    fn tree_nodes_build_nothing_and_block_nothing() {
        let body = design::native(2, "Body", "tree_node");
        let unsupported = design::native(3, "Unsupported", "unknown_operation");
        let later = design::native(4, "Later", "unknown_operation");
        let model = with(cube(), vec![datum(1), body, unsupported, later], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert!(mapping.result.unwrap_err().contains("Unsupported"));
        let statuses: Vec<FeatureStatus> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(
            statuses,
            [
                FeatureStatus::NotNeeded,
                FeatureStatus::NotNeeded,
                FeatureStatus::Blocked,
                FeatureStatus::Blocked,
            ]
        );
        assert_eq!(mapping.features[1].kind, "tree_node");
        for row in &mapping.features {
            assert!(
                row.status == FeatureStatus::Mapped
                    || row
                        .reason
                        .as_deref()
                        .is_some_and(|reason| !reason.trim().is_empty())
            );
        }
    }

    #[test]
    fn components_inserted_and_joints_made_in_the_timeline_stop_the_history() {
        // The design layer does not project a component insertion, a copy or a move, or a joint,
        // so each is a native row and the history stops at the first of them. Before the switch
        // the mapper read them as features that build no geometry and went on.
        let insert = design::native(2, "Component Insert 1", "insert_component");
        let joint = design::native(3, "Joint 1", "assembly_joint");
        let model = with(cube(), vec![datum(1), insert, joint], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(
            mapping.result.unwrap_err(),
            "feature \"Component Insert 1\": the source states only its own kind (\"test:insert_component\")"
        );
        let statuses: Vec<FeatureStatus> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(statuses[0], FeatureStatus::NotNeeded);
        assert_eq!(statuses[1], FeatureStatus::Blocked);
    }

    #[test]
    fn fusion_component_markers_are_not_needed_and_positions_emit_no_feature() {
        let model = with(
            cube(),
            vec![
                datum(1),
                design::native(2, "Component marker", "f3d:NewComponent"),
                design::native(3, "Captured position", "f3d:Position"),
                datum(4),
            ],
            Vec::new(),
        );
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(
            mapping.result.unwrap_err(),
            "no feature in the history builds geometry"
        );
        let statuses: Vec<_> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(statuses, [FeatureStatus::NotNeeded; 3]);
        assert_eq!(mapping.features[1].kind, "insert_component");
    }

    #[test]
    fn a_grounding_or_moved_occurrence_changes_no_shape() {
        // A row as the neutral history keeps it, with the reason a refused one carries.
        let row = |kind: &str| {
            json!({"definition": {"kind": "operation", "value": {"kind": "native", "value": {
                "kind": kind, "parameters": {}, "projection_reason": "not mapped"}}}})
        };
        for kind in ["f3d:Ground", "f3d:CutPaste"] {
            assert_eq!(
                shapeless(&row(kind)),
                Some((FeatureStatus::NotNeeded, "changes no shape")),
                "{kind}"
            );
        }
        for kind in ["f3d:CutPasteBodies", "other:Ground"] {
            assert_eq!(shapeless(&row(kind)), None, "{kind}");
        }
    }

    #[test]
    fn component_copies_and_moves_in_the_timeline_stop_the_history() {
        let copy = design::native(2, "CopyPaste 1", "component_transfer");
        let moved = design::native(3, "CutPaste 1", "component_transfer");
        let model = with(cube(), vec![datum(1), copy, moved], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(
            mapping.result.unwrap_err(),
            "feature \"CopyPaste 1\": the source states only its own kind (\"test:component_transfer\")"
        );
        let statuses: Vec<FeatureStatus> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(statuses[0], FeatureStatus::NotNeeded);
        assert_eq!(statuses[1], FeatureStatus::Blocked);
    }

    #[test]
    fn mirrored_components_build_no_geometry_and_stop_no_later_step() {
        let row = json!({"id": "mirror", "definition": {"kind": "operation",
            "value": {"kind": "mirror_components", "value": {}}}});
        assert!(is_assembly_feature(&row));
        assert!(!builds_geometry(&row));
        assert_eq!(
            shapeless(&row),
            Some((FeatureStatus::NotNeeded, "changes no shape"))
        );
    }

    #[test]
    fn a_placed_datum_plane_is_not_needed() {
        let placed = design::datum_plane(
            2,
            "DatumPlane",
            [0.0, 0.0, 15.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        );
        let model = with(cube(), vec![datum(1), placed], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(
            mapping.result.unwrap_err(),
            "no feature in the history builds geometry"
        );
        let statuses: Vec<FeatureStatus> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(
            statuses,
            [FeatureStatus::NotNeeded, FeatureStatus::NotNeeded]
        );
    }

    #[test]
    fn the_first_unmapped_feature_names_the_reason() {
        let model = with(
            cube(),
            vec![datum(1), opaque(3, "Earlier"), opaque(2, "Later")],
            Vec::new(),
        );
        let err = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .unwrap_err();
        assert_eq!(
            err,
            "feature \"Earlier\": the source states only its own kind (\"test:Mystery\")"
        );
    }

    #[test]
    fn solidworks_weld_rows_keep_their_individual_status() {
        let model = with(
            cube(),
            vec![
                design::native(1, "Renamed", "sldprt:Weld Folder"),
                design::native(2, "Bead", "sldprt:Weld Bead"),
                opaque(3, "Real blocker"),
            ],
            Vec::new(),
        );
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(mapping.features[0].status, FeatureStatus::NotNeeded);
        assert_eq!(mapping.features[1].status, FeatureStatus::Blocked);
        assert!(mapping.features[1]
            .reason
            .as_deref()
            .unwrap()
            .contains("weld beads are not supported yet"));
        assert_eq!(
            mapping.features[2].reason.as_deref(),
            Some("the source states only its own kind (\"test:Mystery\")")
        );
    }

    #[test]
    fn a_native_row_is_not_skipped_for_being_called_a_canvas() {
        let model = with(
            cube(),
            vec![
                datum(1),
                design::native(2, "Reference", "Canvas"),
                opaque(3, "Later"),
            ],
            Vec::new(),
        );
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        // Another source's kind of this name is not proven to build nothing. The
        // refusal names the feature once and includes its typed kind.
        assert_eq!(
            mapping.result.unwrap_err(),
            "feature \"Reference\": the source states only its own kind (\"test:Canvas\")"
        );
        assert_eq!(
            mapping.features.get(1).map(|f| f.status),
            Some(FeatureStatus::Blocked)
        );

        // A display name alone must never exempt an unknown geometry operation.
        let model = with(
            cube(),
            vec![
                datum(1),
                design::native(4, "Canvas", "UnknownSolidOperation"),
            ],
            Vec::new(),
        );
        assert!(map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .is_err());
    }

    #[test]
    fn fusion_unplaced_body_states_stop_with_a_specific_reason() {
        let mut tail = opaque(2, "Synthetic tail");
        tail["id"] = json!("f3d:history-tail:feature#body");
        let model = with(cube(), vec![datum(1), tail], Vec::new());
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        let reason = mapping.result.unwrap_err();
        // The design layer carries a native feature as its own kind alone, so the sentinel id
        // no longer reaches the mapper: the row stops the history with the projection's reason.
        assert!(
            reason.contains("the source states only its own kind"),
            "{reason}"
        );
        assert_eq!(
            mapping.features.last().unwrap().status,
            FeatureStatus::Blocked
        );

        // An editable display name cannot turn an arbitrary native row into a tail.
        let model = with(
            cube(),
            vec![datum(1), opaque(2, "Unprojected body history")],
            Vec::new(),
        );
        let reason = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .unwrap_err();
        assert!(reason.ends_with("the source states only its own kind (\"test:Mystery\")"));
    }

    #[test]
    fn a_flat_pattern_is_not_a_later_body_step() {
        let row = |name: &str| {
            json!({"definition": {"kind": "operation", "value":
                {"kind": "native", "value": {"kind": name}}}})
        };
        assert!(!builds_geometry(&row("FlatPattern")));
        assert!(!builds_geometry(&row("FlatPatternDefinition")));
        assert!(builds_geometry(&row("FlatPatternSomethingElse")));
    }

    #[test]
    fn inventor_flat_patterns_stop_the_history() {
        // Without a proven no-op transition, this synthetic native flat-pattern
        // row stops history and names the feature in its plain-language refusal.
        let model = with(
            cube(),
            vec![
                datum(1),
                design::native(2, "Flat Pattern", "FlatPattern"),
                opaque(3, "Later"),
            ],
            Vec::new(),
        );
        let mapping = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        );
        assert_eq!(
            mapping.result.unwrap_err(),
            "feature \"Flat Pattern\": the source states only its own kind (\"test:FlatPattern\")"
        );
        let statuses: Vec<FeatureStatus> = mapping.features.iter().map(|f| f.status).collect();
        assert_eq!(statuses.get(1), Some(&FeatureStatus::Blocked));
    }

    #[test]
    fn other_native_kinds_still_stop_the_history() {
        let model = with(
            cube(),
            vec![
                datum(1),
                design::native(2, "Flat Pattern 2", "FlatPatternSomethingElse"),
            ],
            Vec::new(),
        );
        let err = map(
            &model,
            &mut Report::default(),
            crate::SolidCraftVersion::default(),
        )
        .result
        .unwrap_err();
        assert_eq!(
            err,
            "feature \"Flat Pattern 2\": the source states only its own kind (\"test:FlatPatternSomethingElse\")"
        );
    }

    /// A stored-geometry feature imports exactly the bodies it outputs, solids and sheets.
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn stored_outputs(outputs: Value) -> Result<Value, String> {
        let mut source = cube();
        *source.ir = cadmpeg_ir::examples::unit_cube().unwrap();
        source.fidelity = None;
        let mut wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
        let template = wire["geometry"].clone();
        for (prefix, label) in [("skin", "Skin"), ("zother", "Other")] {
            let text = serde_json::to_string(&template)
                .unwrap()
                .replace("synthetic:cube:", &format!("synthetic:{prefix}:"));
            let mut copy: Value = serde_json::from_str(&text).unwrap();
            copy["bodies"][0]["name"] = json!(label);
            copy["bodies"][0]["kind"] = json!("sheet");
            for arena in [
                "points", "vertices", "curves", "edges", "coedges", "loops", "surfaces", "faces",
                "shells", "regions", "bodies",
            ] {
                wire["geometry"][arena]
                    .as_array_mut()
                    .unwrap()
                    .extend(copy[arena].as_array().unwrap().iter().cloned());
            }
        }
        // The reader holds each arena in id order, which the appended copies are not in.
        for arena in wire["geometry"].as_object_mut().unwrap().values_mut() {
            if let Some(rows) = arena.as_array_mut() {
                rows.sort_by_key(|row| row["id"].as_str().unwrap_or_default().to_owned());
            }
        }
        let first = wire["geometry"]["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .position(|body| {
                body["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("synthetic:cube:"))
            })
            .unwrap();
        wire["geometry"]["bodies"][first]["name"] = json!("Solid");
        *source.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        let model = &wire["model"];
        let mut ctx = Context::new(model).with_geometry(&wire["geometry"]);
        ctx.set_source(&source);
        let outputs: Value = serde_json::from_str(
            &outputs
                .to_string()
                .replace("b#1", "synthetic:cube:body#0")
                .replace("b#2", "synthetic:skin:body#0")
                .replace("b#3", "synthetic:zother:body#0"),
        )
        .unwrap();
        let stored = json!({"id": "f#1", "ordinal": 0, "name": "Composite1", "suppressed": false, "outputs": outputs, "definition": {"kind": "operation", "value": {"kind": "stored_geometry", "value": {}}}, "dependencies": [], "source_properties": {}, "source_content": []});
        match map_feature(&stored, &mut ctx, &mut Report::default(), &mut Vec::new())? {
            Mapped::Feature(mapped) => Ok(mapped),
            Mapped::Nothing | Mapped::Consumed(_) => Err("mapped to nothing".to_owned()),
        }
    }

    #[test]
    fn stored_geometry_imports_its_solid_and_sheet_outputs_only() {
        let mapped = stored_outputs(json!(["b#1", "b#2"])).unwrap();
        assert_eq!(mapped["type"], "import");
        assert_eq!(mapped["name"], "Composite1");
        assert_eq!(
            mapped["_bodies"],
            json!(["synthetic:cube:body#0", "synthetic:skin:body#0"])
        );
        assert_eq!(mapped["body_names"], json!(["Solid", "Skin"]));
        let sheets = stored_outputs(json!(["b#2", "b#3"])).unwrap();
        assert_eq!(
            sheets["_bodies"],
            json!(["synthetic:skin:body#0", "synthetic:zother:body#0"])
        );
        assert_eq!(sheets["body_names"], json!(["Skin", "Other"]));
    }

    #[test]
    fn only_stored_geometry_without_a_face_is_unheld() {
        let stored = |body: &str| {
            json!({"id": "f#1", "outputs": [body], "definition": {"kind": "operation",
                "value": {"kind": "stored_geometry", "value": {}}}})
        };
        let cube_body = "synthetic:cube:body#0";
        let mut source = cube();
        *source.ir = cadmpeg_ir::examples::unit_cube().unwrap();
        for faces in [true, false] {
            if !faces {
                source.ir.geometry.faces.clear();
            }
            let wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
            let mut ctx = Context::new(&wire["model"]).with_geometry(&wire["geometry"]);
            ctx.set_source(&source);
            let ids = base::unheld(&stored(cube_body), &ctx);
            if faces {
                assert_eq!(ids, None);
            } else {
                let ids = ids.unwrap();
                assert!(ids.contains(cube_body));
                assert!(ids.contains("f#1"));
            }
            // A body the final geometry does not hold may have faces in an earlier state.
            assert_eq!(base::unheld(&stored("synthetic:none:body#0"), &ctx), None);
        }
    }

    #[test]
    fn a_body_with_a_mesh_or_with_unstated_faces_is_not_an_empty_one() {
        use cadmpeg_ir::math::Point3;
        use cadmpeg_ir::tessellation::{Meshed, Tessellation, TessellationId, TessellationMesh};
        use cadmpeg_ir::topology::Unstated;

        let stored = json!({"id": "f#1", "outputs": ["synthetic:cube:body#0"],
            "definition": {"kind": "operation",
                "value": {"kind": "stored_geometry", "value": {}}}});
        let empty = |change: &dyn Fn(&mut cadmpeg_ir::CadIr)| {
            let mut source = cube();
            *source.ir = cadmpeg_ir::examples::unit_cube().unwrap();
            source.ir.geometry.faces.clear();
            change(&mut source.ir);
            let model = json!({});
            let mut ctx = Context::new(&model);
            ctx.set_source(&source);
            base::unheld(&stored, &ctx).is_some()
        };
        assert!(empty(&|_| {}));
        assert!(!empty(&|ir| {
            for shell in &mut ir.geometry.shells {
                shell.unstated = Some(Unstated::Members);
            }
        }));
        assert!(!empty(&|ir| {
            let corner = |x: f64, y: f64| Point3 { x, y, z: 0.0 };
            let mesh = TessellationMesh::List {
                vertices: vec![corner(0.0, 0.0), corner(3.0, 0.0), corner(0.0, 3.0)],
                triangles: vec![[0, 1, 2]],
            };
            let id = TessellationId::mint("synthetic:cube:tessellation#0").unwrap();
            let mut mesh = Tessellation::new(id, mesh, Vec::new()).unwrap();
            mesh.of = Meshed::Body {
                body: ir.geometry.bodies[0].id.clone(),
                faces: Vec::new(),
            };
            ir.model.tessellations.push(mesh);
        }));
    }

    #[test]
    fn the_view_a_history_is_mapped_from_keeps_all_of_a_mesh_but_its_triangles() {
        use cadmpeg_ir::math::Point3;
        use cadmpeg_ir::tessellation::{Tessellation, TessellationId, TessellationMesh};
        let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let corner = |x: f64, y: f64| Point3 { x, y, z: 0.0 };
        let mesh = TessellationMesh::List {
            vertices: vec![corner(0.0, 0.0), corner(3.0, 0.0), corner(0.0, 3.0)],
            triangles: vec![[0, 1, 2]],
        };
        let id = TessellationId::mint("synthetic:cube:tessellation#0").unwrap();
        ir.model
            .tessellations
            .push(Tessellation::new(id, mesh, Vec::new()).unwrap());
        let whole = dutchman_core::ir_wire::to_value(&ir).unwrap();
        let mut view = whole.clone();
        leave_out_meshes(&mut view);
        assert!(whole["model"]["tessellations"][0].get("mesh").is_some());
        assert!(view["model"]["tessellations"][0].get("mesh").is_none());
        view["model"]["tessellations"][0]["mesh"] =
            whole["model"]["tessellations"][0]["mesh"].clone();
        assert_eq!(view, whole);
    }

    #[test]
    fn stored_geometry_already_holding_a_later_feature_is_refused() {
        let stored = |id: &str| json!({"id": id, "ordinal": 0, "name": "Imported1", "outputs": ["synthetic:cube:body#0"], "definition": {"kind": "operation", "value": {"kind": "stored_geometry", "value": {}}}});
        let row = |id: u64, kind: &str, op: &str, outputs: Value| json!({"id": format!("f#{id}"), "ordinal": id, "name": format!("Step {id}"), "outputs": outputs, "definition": {"kind": "operation", "value": {"kind": kind, "value": {"op": op}}}});
        let own = || json!(["synthetic:cube:body#0"]);
        let refusal_of = |id: &str, later: Vec<Value>| {
            let stored = stored(id);
            let mut model = cube();
            *model.ir = cadmpeg_ir::examples::unit_cube().unwrap();
            model.fidelity = None;
            let mut features = vec![stored.clone()];
            features.extend(later);
            let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
            wire["model"]["features"] = json!(features);
            let mut ctx = Context::new(&wire["model"]).with_geometry(&wire["geometry"]);
            ctx.set_source(&model);
            map_feature(&stored, &mut ctx, &mut Report::default(), &mut Vec::new()).err()
        };
        let refusal = |later: Vec<Value>| refusal_of("sldprt:model:feature#1", later);
        // Nothing later, or nothing later that touches this body: it is the imported one.
        assert_eq!(refusal(vec![]), None);
        assert_eq!(
            refusal(vec![
                row(2, "sketch", "", json!([])),
                row(3, "cosmetic_thread", "", json!([])),
                row(4, "extrude", "new_body", json!([])),
                row(5, "extrude", "join", json!(["synthetic:other:body#0"])),
            ]),
            None
        );
        let mut off = row(2, "extrude", "cut", own());
        off["suppressed"] = json!(true);
        assert_eq!(refusal(vec![off]), None);
        // A cut whose face is on the body is in it: a second cut would remove nothing.
        let why = refusal(vec![
            row(2, "sketch", "", json!([])),
            row(3, "extrude", "cut", own()),
        ])
        .unwrap();
        assert!(
            why.contains("it holds the later feature \"Step 3\" already"),
            "{why}"
        );
        // A step that names no body may be in it too, and the first such step is named.
        let why = refusal(vec![
            row(4, "extrude", "cut", own()),
            row(3, "hole", "", json!([])),
        ])
        .unwrap();
        assert!(
            why.contains("it may hold the later feature \"Step 3\" already"),
            "{why}"
        );
        // Other formats leave a feature's bodies out for other reasons.
        assert_eq!(refusal_of("f#1", vec![row(3, "hole", "", json!([]))]), None);
        assert!(refusal_of("f#1", vec![row(3, "extrude", "cut", own())]).is_some());
    }

    #[test]
    fn stored_geometry_without_outputs_is_reported_not_guessed() {
        assert_eq!(stored_outputs(json!([])).unwrap_err(), "it holds no bodies");
    }

    #[test]
    fn suppressed_features_are_left_out_and_reported() {
        let mut hidden = opaque(2, "Hidden");
        hidden["suppressed"] = design::lit(json!(true));
        let model = with(cube(), vec![datum(1), hidden], Vec::new());
        let mut report = Report::default();
        let err = map(&model, &mut report, crate::SolidCraftVersion::default())
            .result
            .unwrap_err();
        assert_eq!(err, "no feature in the history builds geometry");
        // The design layer's own notes about the feature may come first; the suppression is
        // reported under the feature's described name.
        let loss = report
            .losses()
            .iter()
            .find(|loss| loss.subject == "feature \"Hidden\"")
            .unwrap_or_else(|| panic!("{:?}", report.losses()));
        assert!(loss.detail.contains("suppressed in the source"), "{loss:?}");
    }

    #[test]
    fn a_flat_sheet_without_a_stated_side_waits_for_confirmation() {
        let sheet = |side: Value| {
            feature(
                1,
                0,
                "Wall",
                json!({"kind": "sheet_metal_base_flange", "value": {"thickness": 2.0, "side": side}}),
            )
        };
        assert!(unsided_sheet(&sheet(Value::Null)));
        assert!(!unsided_sheet(&sheet(json!("forward"))));
        assert!(!unsided_sheet(&sheet(json!("reverse"))));
        let extrude = feature(1, 0, "Extrude", json!({"kind": "extrude", "value": {}}));
        assert!(!unsided_sheet(&extrude));
    }

    /// A context holding `source` with a sketch on the XY plane for each of `sketches`.
    fn with_sketches<'a>(source: &'a Value, sketches: &[(&str, u64)]) -> Context<'a> {
        let mut ctx = Context::testing(source);
        for &(id, feature) in sketches {
            ctx.sketches.insert(
                id.to_owned(),
                sketch::Mapped {
                    feature,
                    normal: [0.0, 0.0, 1.0],
                    origin: [0.0, 0.0, 0.0],
                    x_dir: [1.0, 0.0, 0.0],
                    y_dir: [0.0, 1.0, 0.0],
                    point_displacement: 0.0,
                    points: Vec::new(),
                    shapes: BTreeMap::new(),
                },
            );
        }
        ctx
    }

    fn circle_in(sketch: &str) -> Value {
        json!({"id": format!("circle-{sketch}"), "sketch": sketch, "construction": false,
            "geometry": {"kind": "circle", "center": {"u": 5.0, "v": 0.0}, "radius": 1.0}})
    }

    #[test]
    fn a_revolve_loft_or_sweep_stored_as_a_join_makes_the_first_body() {
        let source = json!({"sketches": [{"id": "a"}, {"id": "b"}],
            "sketch_entities": [circle_in("a"), circle_in("b")],
            "spatial_sketches": [{"id": "path"}],
            "spatial_sketch_entities": [{"id": "rail", "sketch": "path", "construction": false}]});
        let feature = json!({"id": "f", "name": "Body"});
        let profile = |id: &str| json!({"kind": "sketch", "value": id});

        let mut ctx = with_sketches(&source, &[("a", 1)]);
        let definition = json!({"op": "join", "construction": {"kind": "resolved", "value": {
            "solid": true, "profile": profile("a"),
            "axis": {"origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "direction": {"x": 0.0, "y": 1.0, "z": 0.0}},
            "extent": {"kind": "one_sided",
                "termination": {"kind": "angle", "angle": std::f64::consts::TAU}}}}});
        let row = revolve::map(&feature, &definition, &mut ctx).unwrap();
        assert_eq!(row["operation"], "new_body");

        let mut ctx = with_sketches(&source, &[("a", 1), ("b", 2)]);
        let definition = json!({"op": "join",
            "sections": [{"value": profile("a")}, {"value": profile("b")}]});
        let row = loft::map(&feature, &definition, &mut ctx, &mut Vec::new()).unwrap();
        assert_eq!(row["operation"], "new_body");

        let mut ctx = with_sketches(&source, &[("a", 1)]);
        ctx.spatial.insert(
            "path".to_owned(),
            spatial::Mapped {
                feature: 2,
                wires: BTreeMap::from([("rail".to_owned(), vec!["w1".to_owned()])]),
            },
        );
        let definition = json!({
            "shape": {"kind": "solid", "op": "join",
                "section": {"kind": "profile", "value": profile("a")}},
            "path": {"kind": "spatial_sketch_curves",
                "value": {"sketch": "path", "curves": ["rail"]}}});
        let row = sweep::map(&feature, &definition, &mut ctx).unwrap();
        assert_eq!(row["operation"], "new_body");
    }

    #[test]
    fn only_a_join_onto_a_pattern_copy_is_written_without_its_target() {
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let entities: Vec<Value> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(i, (a, b))| {
                json!({"id": format!("side{i}"), "sketch": "a", "construction": false,
                    "geometry": {"kind": "line", "start": {"u": a[0], "v": a[1]},
                        "end": {"u": b[0], "v": b[1]}}})
            })
            .collect();
        let ring: Vec<Value> = (0..4)
            .map(|i| json!({"entity": format!("side{i}")}))
            .collect();
        let step = |id: &str, ordinal: u64, kind: &str| {
            json!({"id": id, "ordinal": ordinal, "name": id, "outputs": [],
                "definition": {"kind": "operation", "value": {"kind": kind, "value": {}}}})
        };
        let made = |step: &str, bodies: &[&str]| {
            let members: Vec<Value> = bodies
                .iter()
                .map(|id| json!({"kind": "body", "id": id}))
                .collect();
            json!({"id": format!("after {step}"), "output_of": step, "members": members})
        };
        let source = |consumer: &str, maker: &str| {
            json!({"sketches": [{"id": "a", "profiles": [ring]}], "sketch_entities": entities,
                "features": [step("seed", 1, "extrude"), step("copies", 2, maker),
                    step(consumer, 3, "extrude")],
                "feature_input_topologies": [
                    {"id": "before copies", "input_of": "copies", "bodies": ["one"]},
                    {"id": "input", "input_of": consumer, "bodies": ["one", "two"]}],
                "feature_result_topologies": [made("seed", &["one"]),
                    made("copies", &["one", "two"])]})
        };
        let run = |consumer: &str, maker: &str, op: &str| {
            let source = source(consumer, maker);
            let mut ctx = with_sketches(&source, &[("a", 1)]);
            ctx.target_version = crate::SolidCraftVersion::V0_69_0;
            ctx.builds = true;
            ctx.unnamed_bodies = true;
            ctx.named_bodies = vec![("final".to_owned(), "Body 1".to_owned())];
            let definition = json!({"profile": {"kind": "sketch", "value": "a"},
                "direction": {"kind": "profile_normal"}, "start": {"kind": "profile_plane"},
                "extent": {"kind": "one_sided",
                    "side": {"termination": {"kind": "blind", "length": 4.0}}},
                "op": op, "targets": {"kind": "historical",
                    "value": {"state": "input", "bodies": ["two"]}}});
            let feature = json!({"id": consumer, "ordinal": 3, "name": "Boss"});
            let mapped = extrude::map(&feature, &definition, &mut ctx, &[]);
            (mapped, ctx.unlisted_target)
        };
        let (mapped, unlisted) = run("boss", "pattern", "join");
        let mapped = mapped.unwrap();
        assert_eq!(mapped["operation"], "join");
        assert!(mapped.get("targets").is_none() && unlisted);
        for (consumer, maker, op) in [
            ("boss", "pattern", "cut"),
            ("boss", "part_split", "join"),
            ("onshape:boss", "pattern", "join"),
        ] {
            let (mapped, unlisted) = run(consumer, maker, op);
            let why = mapped.unwrap_err();
            assert!(
                why.contains("only some input bodies"),
                "{consumer} {maker} {op}: {why}"
            );
            assert!(!unlisted);
        }
    }

    #[test]
    fn a_shell_finds_a_face_of_the_extrude_mapped_before_it() {
        let design = json!({"features": [{"id": "shell", "definition": {"operation":
                {"kind": "shell", "value": {"thickness": {"kind": "one_side", "value":
                    {"value": {"kind": "parameter", "value": "p"}}}}}}}],
            "parameters": [{"id": "p", "value": {"kind": "number", "value": 1.0},
                "kind": {"kind": "quantity", "value": {"length": 1}}}]});
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let entities: Vec<Value> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(i, (a, b))| {
                json!({"id": format!("side{i}"), "sketch": "a", "construction": false,
                    "geometry": {"kind": "line", "start": {"u": a[0], "v": a[1]},
                        "end": {"u": b[0], "v": b[1]}}})
            })
            .collect();
        let ring: Vec<Value> = (0..4)
            .map(|i| json!({"entity": format!("side{i}")}))
            .collect();
        let source = json!({"sketches": [{"id": "a", "profiles": [ring]}],
            "sketch_entities": entities});
        let creo = crate::testing::from_format("creo");
        let mut ctx = with_sketches(&source, &[("a", 1)]);
        let block = json!({"id": "block", "name": "Block"});
        let definition = json!({"profile": {"kind": "sketch", "value": "a"},
            "direction": {"kind": "profile_normal"}, "start": {"kind": "profile_plane"},
            "extent": {"kind": "one_sided",
                "side": {"termination": {"kind": "blind", "length": 4.0}}},
            "op": "new_body"});
        extrude::map(&block, &definition, &mut ctx, &[]).unwrap();
        ctx.named_bodies = vec![("body".to_owned(), "Body 1".to_owned())];
        ctx.generated_bodies.clear();
        let top = json!({"kind": "plane", "origin": {"x": 0.0, "y": 0.0, "z": 4.0},
            "normal": {"x": 0.0, "y": 0.0, "z": 1.0}});
        let definition = json!({"thickness": 1.0, "outward": false,
            "removed_faces": {"kind": "produced", "value": {"feature": "block",
                "surfaces": [top], "reach": 0.0, "square_only": false}}});
        let row = shell::map(
            &json!({"id": "shell", "name": "Shell"}),
            &definition,
            &mut ctx,
            &[],
        )
        .unwrap();
        assert_eq!(row["faces"][0][2], 4.0);
        assert_eq!(row["thickness"], "1 mm");

        // The same shell, its thickness bound to a parameter the history writes.
        ctx.source = Some(&creo);
        ctx.design = &design;
        ctx.params = BTreeMap::from([("p".to_owned(), "wall".to_owned())]);
        let row = shell::map(
            &json!({"id": "shell", "name": "Shell"}),
            &definition,
            &mut ctx,
            &[],
        )
        .unwrap();
        assert_eq!(row["thickness"], "1 mm");
        assert_eq!(row[live::NAMES]["thickness"], "wall");
    }

    /// A shell of a side face of a 10 mm square that a sketch extrudes 4 mm, before any step has
    /// named a body. `beside` adds a second square, apart from the first, to the sketch, and
    /// `later` the written steps between the extrude and the shell.
    fn shell_of_an_unnamed_body(
        format: &str,
        beside: bool,
        later: &[Value],
    ) -> Result<Value, String> {
        let mut entities = Vec::new();
        let mut profiles = Vec::new();
        for (square, left) in [0.0, 20.0]
            .into_iter()
            .take(1 + usize::from(beside))
            .enumerate()
        {
            let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
            let mut ring = Vec::new();
            for (i, (a, b)) in corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .enumerate()
            {
                let id = format!("side{square}{i}");
                ring.push(json!({"entity": id}));
                entities.push(json!({"id": id, "sketch": "a", "construction": false,
                    "geometry": {"kind": "line", "start": {"u": a[0] + left, "v": a[1]},
                        "end": {"u": b[0] + left, "v": b[1]}}}));
            }
            profiles.push(json!(ring));
        }
        let source = json!({"sketches": [{"id": "a", "profiles": profiles}],
            "sketch_entities": entities});
        let model = crate::testing::from_format(format);
        let mut ctx = with_sketches(&source, &[("a", 1)]);
        let definition = json!({"profile": {"kind": "sketch", "value": "a"},
            "direction": {"kind": "profile_normal"}, "start": {"kind": "profile_plane"},
            "extent": {"kind": "one_sided",
                "side": {"termination": {"kind": "blind", "length": 4.0}}},
            "op": "new_body"});
        let block = extrude::map(
            &json!({"id": "block", "name": "Block"}),
            &definition,
            &mut ctx,
            &[],
        )
        .unwrap();
        assert!(ctx.unnamed_bodies && ctx.named_bodies.is_empty());
        ctx.feature_ids
            .insert("block".to_owned(), block["id"].as_u64().unwrap());
        ctx.source = Some(&model);
        let mut preceding = vec![json!({"id": 1, "type": "sketch"}), block];
        preceding.extend(later.iter().cloned());
        let side = json!({"kind": "plane", "origin": {"x": 0.0, "y": 0.0, "z": 0.0},
            "normal": {"x": 1.0, "y": 0.0, "z": 0.0}});
        let definition = json!({"thickness": 1.0, "outward": false,
            "removed_faces": {"kind": "produced", "value": {"feature": "block",
                "surfaces": [side], "reach": 0.0, "square_only": false}}});
        shell::map(
            &json!({"id": "shell", "name": "Shell"}),
            &definition,
            &mut ctx,
            &preceding,
        )
    }

    #[test]
    fn a_creo_shell_after_one_extrude_needs_no_body_name() {
        let edge = json!({"id": 90, "type": "fillet"});
        for later in [vec![], vec![json!({"id": 91, "type": "sketch"}), edge]] {
            let row = shell_of_an_unnamed_body("creo", false, &later).unwrap();
            assert_eq!(row["faces"], json!([[0.0, 5.0, 2.0]]));
            assert_eq!(row["direction"], "inside");
            // SolidCraft takes the only body there is.
            assert!(row.get("body").is_none());
        }
    }

    #[test]
    fn a_shell_that_could_mean_another_body_is_refused() {
        let refused = Err("its shell target is not a unique earlier named body".to_owned());
        // Another format states the bodies its steps make; one it leaves out stays unread.
        assert_eq!(shell_of_an_unnamed_body("f3d", false, &[]), refused);
        // Two squares apart make two bodies.
        assert_eq!(shell_of_an_unnamed_body("creo", true, &[]), refused);
        for step in [
            json!({"id": 90, "type": "extrude", "operation": "new_body"}),
            json!({"id": 90, "type": "extrude", "operation": "cut"}),
            json!({"id": 90, "type": "import"}),
            json!({"id": 90, "type": "mirror"}),
        ] {
            assert_eq!(shell_of_an_unnamed_body("creo", false, &[step]), refused);
        }
    }

    #[test]
    fn only_the_boxes_limits_prove_the_side_of_a_sheet() {
        use crate::verify::{Placed, StoredBody};

        // A 100 x 50 sheet, 2 thick, on the positive side of its sketch.
        let stored = StoredBody {
            lengths: Some([100.0, 50.0, 2.0]),
            center: [50.0, 25.0, 1.0],
            exact: true,
            volume: None,
            faces: None,
        };
        let placed = |z: f64| Placed {
            lengths: stored.lengths,
            center: Some([50.0, 25.0, z]),
            size: None,
            volume: None,
            faces: None,
        };
        let history = |stored: StoredBody| History {
            features: vec![
                json!({"id": 1, "name": "Sketch 1", "type": "sketch"}),
                json!({"id": 2, "name": "Wall", "type": "sheet_base"}),
            ],
            sources: BTreeMap::from([(1, 0), (2, 1)]),
            stored_bodies: [(2, vec![stored])].into(),
            unsided: BTreeMap::from([(2, 2.0)]),
            ..History::default()
        };
        let right = history(stored);
        assert_eq!(right.first_unproven_side(Some(&[placed(1.0)])), None);
        // The other side is within the center tolerance of a partial history, and unproven.
        let (source, why) = right.first_unproven_side(Some(&[placed(-1.0)])).unwrap();
        assert_eq!(source, 1);
        assert!(why.contains("could not confirm the side"), "{why}");
        // Nothing unknown proves a side.
        assert!(right.first_unproven_side(None).is_some());
        let no_center = Placed {
            center: None,
            ..placed(1.0)
        };
        assert!(right.first_unproven_side(Some(&[no_center])).is_some());
        for unknown in [
            StoredBody {
                exact: false,
                ..stored
            },
            StoredBody {
                lengths: None,
                ..stored
            },
        ] {
            let history = history(unknown);
            assert!(history.first_unproven_side(Some(&[placed(1.0)])).is_some());
        }
        // Another feature shapes the body, so its box no longer says where the sheet is.
        let mut joined = history(stored);
        joined
            .features
            .insert(1, json!({"id": 3, "name": "Block", "type": "extrude"}));
        assert!(joined.first_unproven_side(Some(&[placed(1.0)])).is_some());
        // An unverified complete history with such a sheet stays behind the original.
        assert!(crate::SolidCraftWriter::new().keep_unverified_history_hidden(&right));
    }

    #[test]
    fn a_whole_onshape_sketch_of_separate_outlines_needs_no_confirmation() {
        let circle = |id: &str, sketch: &str, u: f64, radius: f64| {
            json!({"id": id, "sketch": sketch, "construction": false, "geometry": {
                "kind": "circle", "center": {"u": u, "v": 0.0}, "radius": radius}})
        };
        let model = json!({
            "sketches": [
                {"id": "apart", "profiles": [[{"entity": "a", "reversed": false}], [{"entity": "b", "reversed": false}]]},
                {"id": "nested", "profiles": [[{"entity": "c", "reversed": false}], [{"entity": "d", "reversed": false}]]},
            ],
            "sketch_entities": [
                circle("a", "apart", 0.0, 5.0), circle("b", "apart", 20.0, 5.0),
                circle("c", "nested", 0.0, 5.0), circle("d", "nested", 0.0, 2.0),
            ],
        });
        let ctx = Context::testing(&model);
        let waits = |codec: &str, sketch: &str| {
            let mut whole = feature(
                1,
                0,
                "Extrude",
                json!({"kind": "extrude", "value": {
                    "profile": {"kind": "planar", "value": {"kind": "sketch", "value": sketch}}
                }}),
            );
            whole["id"] = json!(format!("{codec}:model:feature#1"));
            whole_of_several(&whole, &ctx)
        };
        assert!(!waits("onshape", "apart"));
        assert!(waits("onshape", "nested"));
        assert!(waits("f3d", "apart"));
    }

    #[test]
    fn a_whole_sketch_of_several_profiles_waits_for_confirmation() {
        let model = json!({"sketches": [
            {"id": "two", "profiles": [[{"entity": "a", "reversed": false}], [{"entity": "b", "reversed": false}]]},
            {"id": "one", "profiles": [[{"entity": "a", "reversed": false}]]},
        ]});
        let ctx = Context::testing(&model);
        let whole = |sketch: &str| {
            feature(
                1,
                0,
                "Extrude",
                json!({"kind": "extrude", "value": {
                    "profile": {"kind": "planar", "value": {"kind": "sketch", "value": sketch}}
                }}),
            )
        };
        assert!(whole_of_several(&whole("two"), &ctx));
        assert!(!whole_of_several(&whole("one"), &ctx));
        let picked = feature(
            1,
            0,
            "Extrude",
            json!({"kind": "extrude", "value": {
                "profile": {"kind": "planar", "value": {"kind": "sketch_profiles",
                    "value": {"sketch": "two", "profiles": [0]}}}
            }}),
        );
        assert!(!whole_of_several(&picked, &ctx));

        let mut history = History {
            features: vec![
                json!({"id": 1, "name": "Sketch 1", "type": "sketch"}),
                json!({"id": 2, "name": "Extrude 1", "type": "extrude"}),
                json!({"id": 3, "name": "Extrude 4", "type": "extrude"}),
            ],
            sources: BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
            ..History::default()
        };
        assert_eq!(history.first_unconfirmed(&BTreeSet::new()), None);
        history.unconfirmed.insert(3);
        let (source, why) = history.first_unconfirmed(&BTreeSet::new()).unwrap();
        assert_eq!(source, 2);
        assert!(
            why.starts_with("feature \"Extrude 4\": its profile is the whole of a sketch"),
            "{why}"
        );
        history.unconfirmed.clear();
        history.unsided.insert(3, 2.0);
        let (source, why) = history.first_unconfirmed(&BTreeSet::new()).unwrap();
        assert_eq!(source, 2);
        assert!(why.contains("could not confirm the side"), "{why}");
        history.unsided.clear();
        history.measured.insert(3, "profile region");
        let (source, why) = history.first_unconfirmed(&BTreeSet::new()).unwrap();
        assert_eq!(source, 2);
        assert!(
            why.contains("its profile region was inferred by measurement"),
            "{why}"
        );
        history.measured.insert(2, "starting face");
        let (source, why) = history.first_unconfirmed(&BTreeSet::new()).unwrap();
        assert_eq!(source, 1);
        assert!(
            why.contains("its starting face was inferred by measurement"),
            "{why}"
        );
        // Only the step's own agreement confirms it, not a later step's.
        let first = |rows: &[usize]| {
            let rows = rows.iter().copied().collect();
            history.first_unconfirmed(&rows).map(|(source, _)| source)
        };
        assert_eq!(first(&[2]), Some(1));
        assert_eq!(first(&[1]), Some(2));
        assert_eq!(first(&[1, 2]), None);
    }

    #[test]
    fn body_centers_with_incomplete_bodies_are_unknown() {
        let feature = json!({"source_properties": {
            "body_centers": "1:0,0,10",
            "body_centers_exact": "1",
            "body_centers_incomplete": "2;3",
        }});
        assert!(stored_body_centers(&feature).is_none());
    }

    #[test]
    fn body_centers_with_incomplete_evidence_are_unknown_even_with_all_centers() {
        let feature = json!({"source_properties": {
            "body_centers": "1:0,0,10;2:5,0,20",
            "body_centers_exact": "1,2",
            "body_centers_incomplete": "2",
        }});
        assert!(stored_body_centers(&feature).is_none());
    }

    #[test]
    fn body_centers_with_empty_incomplete_list_are_usable() {
        let feature = json!({"source_properties": {
            "body_centers": "1:0,0,10;2:5,0,20",
            "body_centers_exact": "1",
            "body_centers_incomplete": "",
        }});
        assert_eq!(
            stored_body_centers(&feature),
            Some(vec![
                crate::verify::StoredBody {
                    lengths: None,
                    center: [0.0, 0.0, 10.0],
                    exact: true,
                    volume: None,
                    faces: None,
                },
                crate::verify::StoredBody {
                    lengths: None,
                    center: [5.0, 0.0, 20.0],
                    exact: false,
                    volume: None,
                    faces: None,
                },
            ])
        );
    }

    #[test]
    fn body_centers_without_incomplete_property_are_usable() {
        let feature = json!({"source_properties": {
            "body_centers": "1:0,0,10;2:5,0,20",
            "body_centers_exact": "1",
        }});
        assert_eq!(
            stored_body_centers(&feature),
            Some(vec![
                crate::verify::StoredBody {
                    lengths: None,
                    center: [0.0, 0.0, 10.0],
                    exact: true,
                    volume: None,
                    faces: None,
                },
                crate::verify::StoredBody {
                    lengths: None,
                    center: [5.0, 0.0, 20.0],
                    exact: false,
                    volume: None,
                    faces: None,
                },
            ])
        );
    }

    #[test]
    fn a_base_feature_holding_its_final_body_has_no_stored_state_to_compare() {
        let feature = json!({"name": "Base Feature 1",
            "source_properties": {"body_centers": "1:0,0,10"}});
        let outcome = |final_body: bool| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: Some("Base Feature 1".to_owned()),
            kind: "base_feature".to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: Some(0),
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body,
            inferred: None,
            stated: None,
        };
        assert_eq!(
            compared_state(&outcome(false), &feature).map(|c| c.len()),
            Some(1)
        );
        assert!(compared_state(&outcome(true), &feature).is_none());
    }

    /// Two per-body features of one unequal chamfer whose bodies need opposite flips: each is
    /// settled on its own body's cut.
    #[test]
    fn unequal_chamfers_settle_their_flip_per_body() {
        let mut history = History {
            features: vec![
                json!({"id": 5, "type": "chamfer", "body": "A"}),
                json!({"id": 6, "type": "chamfer", "body": "B"}),
            ],
            ..History::default()
        };
        let along = [1.0, 0.0, 0.0];
        let cuts = [
            blend::Cut::testing(
                "A",
                along,
                [[0.0, 1.0, 10.0], [0.0, 0.0, 7.0]],
                ([0.0, 0.0, 10.0], [10.0, 0.0, 10.0]),
            ),
            blend::Cut::testing(
                "B",
                along,
                [[20.0, 0.0, 9.0], [20.0, 3.0, 10.0]],
                ([20.0, 0.0, 10.0], [30.0, 0.0, 10.0]),
            ),
        ];
        let edge = |x0: f64, [_, y, z]: [f64; 3]| crate::verify::ReplayedEdge {
            start: [x0, y, z],
            end: [x0 + 10.0, y, z],
            mid: [x0 + 5.0, y, z],
            length: 10.0,
            name: String::new(),
            index: None,
            circle: None,
        };
        // A is cut as the source has it unflipped, B only flipped.
        let mut replays = 0;
        let mut replay = |history: &History, _: &[u64], _: bool| -> Replayed {
            replays += 1;
            let flipped = |id: u64| {
                history
                    .features
                    .iter()
                    .any(|f| f["id"] == id && f["flip"] == true)
            };
            let cut = |name: &str, x0: f64, points: [[f64; 3]; 2], right: bool| {
                let edges = if right {
                    points.iter().map(|&p| edge(x0, p)).collect()
                } else {
                    Vec::new()
                };
                (name.to_owned(), edges)
            };
            let bodies = vec![
                cut("A", 0.0, [[0.0, 1.0, 10.0], [0.0, 0.0, 7.0]], !flipped(5)),
                cut("B", 20.0, [[20.0, 0.0, 9.0], [20.0, 3.0, 10.0]], flipped(6)),
            ];
            Ok(vec![Ok(crate::verify::Replay {
                bodies,
                faces: Vec::new(),
            })])
        };
        assert_eq!(
            orient_unequal(&mut history, 0, 1, &cuts, &mut replay),
            Ok(true)
        );
        assert_eq!(replays, 3);
        assert!(history.features[0].get("flip").is_none());
        assert_eq!(history.features[1]["flip"], true);
    }

    /// A block, then a chamfer and a fillet whose edges are known only by their curves, the
    /// fillet with `unread` more picks that have none.
    fn witness_blends(unread: usize) -> Mapping {
        let row = |id: u64, name: &str, kind: &str| json!({"id": id, "name": name, "type": kind, "edges": []});
        let pending = |feature: usize, y: f64, unread: usize| {
            // The chamfer's edge is a stored line; the round's is known by its ends alone.
            let mut carriers = vec![if feature == 1 {
                blend::Carrier::Line {
                    origin: [0.0, y, 10.0],
                    direction: [1.0, 0.0, 0.0],
                }
            } else {
                blend::Carrier::Segment {
                    start: [0.0, y, 10.0],
                    end: [10.0, y, 10.0],
                }
            }];
            carriers.extend((0..unread).map(|_| blend::Carrier::Unread));
            blend::Pending {
                feature,
                outcome: feature,
                subject: format!("step {feature}"),
                edges: Vec::new(),
                named_edges: Vec::new(),
                carriers,
                angle_chamfer: false,
                offset_chamfer: false,
                curvature: false,
                square_faces: false,
                unequal: None,
                face: None,
                extra: None,
                trimmed: false,
                path: false,
                chain: false,
            }
        };
        let outcome = |kind: &str| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: kind.to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        Mapping {
            notes: Report::default(),
            result: Ok(History {
                features: vec![
                    json!({"id": 1, "name": "Block", "type": "extrude"}),
                    row(2, "Bevel", "chamfer"),
                    row(3, "Round", "fillet"),
                ],
                next_id: 4,
                sources: BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
                blends: vec![pending(1, 0.0, 0), pending(2, 10.0, unread)],
                ..History::default()
            }),
            features: ["extrude", "chamfer", "fillet"].map(outcome).to_vec(),
            references: History::default(),
            keep_sketches: false,
            withdrawn: Vec::new(),
        }
    }

    /// Answers as SolidCraft does: a step fails while a blend up to it selects no edges.
    fn replay_witness_blends(history: &History, after: &[u64]) -> Replayed {
        let edge = |y: f64| crate::verify::ReplayedEdge {
            start: [0.0, y, 10.0],
            end: [10.0, y, 10.0],
            mid: [5.0, y, 10.0],
            length: 10.0,
            name: String::new(),
            index: None,
            circle: None,
        };
        Ok(after
            .iter()
            .map(|id| {
                let empty = history
                    .features
                    .iter()
                    .filter(|feature| feature["id"].as_u64() <= Some(*id))
                    .find(|feature| feature["edges"] == json!([]));
                match empty {
                    Some(feature) => Err(format!(
                        "feature {} failed there: no edges selected",
                        feature["name"]
                    )),
                    None => Ok(crate::verify::Replay {
                        bodies: vec![("Block".to_owned(), vec![edge(0.0), edge(10.0)])],
                        faces: Vec::new(),
                    }),
                }
            })
            .collect())
    }

    fn statuses(mapping: &Mapping) -> Vec<bool> {
        mapping
            .features
            .iter()
            .map(|feature| feature.status == FeatureStatus::Mapped)
            .collect()
    }

    #[test]
    fn a_blend_after_one_known_by_its_curves_is_proven_on_a_replay_with_that_ones_edges() {
        let mut mapping = witness_blends(0);
        let mut replays = 0;
        prove_blends(
            &mut mapping,
            |history, after, _| {
                replays += 1;
                replay_witness_blends(history, after)
            },
            |_, _| panic!("complete picks need no comparison"),
            |_, _, _, _| Ok(infer::Fit::Unknown),
            |_, _, _| Ok(infer::Fit::Unknown),
            |_, _| Err(String::new()),
            |_| None,
        );
        assert_eq!(statuses(&mapping), [true; 3], "{:?}", mapping.features);
        assert_eq!(replays, 2);
        let history = mapping.result.unwrap();
        assert!(history.stop.is_none());
        assert_eq!(history.features[1]["edges"], json!([[5.0, 0.0, 10.0]]));
        assert_eq!(history.features[2]["edges"], json!([[5.0, 10.0, 10.0]]));
    }

    #[test]
    fn a_blend_still_without_edges_keeps_solidcrafts_refusal() {
        let mut mapping = witness_blends(0);
        // Nothing here proves the chamfer, so it stays empty and so does the refusal.
        mapping.result.as_mut().unwrap().blends.remove(0);
        prove_blends(
            &mut mapping,
            |history, after, _| replay_witness_blends(history, after),
            |_, _| infer::Fit::Unknown,
            |_, _, _, _| Ok(infer::Fit::Unknown),
            |_, _, _| Ok(infer::Fit::Unknown),
            |_, _| Err(String::new()),
            |_| None,
        );
        assert_eq!(statuses(&mapping), [true, true, false]);
        let reason = mapping.features[2].reason.as_deref().unwrap();
        assert!(reason.contains("no edges selected"), "{reason}");
    }

    #[test]
    fn a_blend_with_unread_picks_stays_only_when_the_rebuilt_part_matches() {
        let measured = |max: f64, faces| {
            infer::Fit::Matches(infer::Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: Some(crate::verify::Deviation {
                    max,
                    size: 17.0,
                    faces,
                }),
            })
        };
        let unmeasured = infer::Fit::Matches(infer::Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: None,
        });
        let cases = [
            (measured(0.0, Some((8, 8))), None),
            // One edge left sharp: the surfaces are near enough, the faces are not all there.
            (
                measured(0.0, Some((8, 9))),
                Some("it has 8 faces and the original 9"),
            ),
            (measured(0.0, None), Some("the faces were not counted")),
            (measured(2.0, Some((8, 8))), Some("surfaces differ by")),
            (unmeasured, Some("the surfaces were not compared")),
            (
                infer::Fit::Differs("the volumes differ".to_owned()),
                Some("the volumes differ"),
            ),
            (infer::Fit::Unknown, Some("no comparison is available")),
        ];
        for (fit, refusal) in cases {
            let mut mapping = witness_blends(2);
            prove_blends(
                &mut mapping,
                |history, after, _| replay_witness_blends(history, after),
                |history, _| {
                    assert_eq!(history.features[2]["edges"], json!([[5.0, 10.0, 10.0]]));
                    fit.clone()
                },
                |_, _, _, _| Ok(infer::Fit::Unknown),
                |_, _, _| Ok(infer::Fit::Unknown),
                |_, _| Err(String::new()),
                |_| None,
            );
            let kept = refusal.is_none();
            assert_eq!(statuses(&mapping), [true, true, kept], "{fit:?}");
            let history = mapping.result.as_ref().unwrap();
            assert_eq!(history.features.len(), if kept { 3 } else { 2 });
            assert_eq!(history.stop.is_none(), kept);
            let said = match refusal {
                None => mapping.notes.losses()[0].detail.clone(),
                Some(why) => {
                    let reason = mapping.features[2].reason.clone().unwrap();
                    assert!(reason.contains(why), "{reason}");
                    reason
                }
            };
            assert!(said.starts_with("2 of its 3 selected edges"), "{said}");
        }
    }

    /// A history that stops later has no final shape of its own to compare.
    #[test]
    fn a_blend_with_unread_picks_is_refused_when_the_history_stops_after_it() {
        let mut mapping = witness_blends(0);
        let history = mapping.result.as_mut().unwrap();
        history.stop = Some("step 3: not supported yet".to_owned());
        history.blends[0].carriers.push(blend::Carrier::Unread);
        prove_blends(
            &mut mapping,
            |history, after, _| replay_witness_blends(history, after),
            |_, _| panic!("a stopped history is not compared"),
            |_, _, _, _| Ok(infer::Fit::Unknown),
            |_, _, _| Ok(infer::Fit::Unknown),
            |_, _| Err(String::new()),
            |_| None,
        );
        assert_eq!(statuses(&mapping), [true, false, false]);
        let reason = mapping.features[1].reason.as_deref().unwrap();
        assert!(
            reason.starts_with("1 of its 2 selected edges")
                && reason.contains("stops at a later step"),
            "{reason}"
        );
        assert_eq!(mapping.result.unwrap().features.len(), 1);
    }

    /// A two-offset fillet is flipped inside its style, where SolidCraft reads it.
    #[test]
    fn two_offset_fillets_keep_their_flip_in_the_style() {
        let mut history = History {
            features: vec![json!({"id": 5, "type": "fillet", "body": "A",
                "style": {"type": "two_distance", "distance2": "3 mm"}})],
            ..History::default()
        };
        let cuts = [blend::Cut::testing(
            "A",
            [1.0, 0.0, 0.0],
            [[0.0, 1.0, 10.0], [0.0, 0.0, 7.0]],
            ([0.0, 0.0, 10.0], [10.0, 0.0, 10.0]),
        )];
        let mut replay = |history: &History, _: &[u64], _: bool| -> Replayed {
            let flipped = history.features.iter().any(|f| f["style"]["flip"] == true);
            let edges = [[1.0, 10.0], [0.0, 7.0]].map(|[y, z]| crate::verify::ReplayedEdge {
                start: [0.0, y, z],
                end: [10.0, y, z],
                mid: [5.0, y, z],
                length: 10.0,
                name: String::new(),
                index: None,
                circle: None,
            });
            let edges = if flipped { edges.to_vec() } else { Vec::new() };
            Ok(vec![Ok(crate::verify::Replay {
                bodies: vec![("A".to_owned(), edges)],
                faces: Vec::new(),
            })])
        };
        assert_eq!(
            orient_unequal(&mut history, 0, 0, &cuts, &mut replay),
            Ok(true)
        );
        assert!(history.features[0].get("flip").is_none());
    }

    #[test]
    fn a_3d_sketch_is_empty_only_without_wires_and_points() {
        let sketch = |wires: Value| {
            serde_json::json!({"type": "sketch", "sketch": {
                "points": [{"id": "origin"}], "curves": [], "wires": wires}})
        };
        let empty = empty_sketch_reason(&sketch(serde_json::json!([])));
        assert!(empty.is_some_and(|why| why.contains("no drawable sketch geometry")));
        assert!(empty_sketch_reason(&sketch(serde_json::json!([{"id": "w1"}]))).is_none());
    }
}

#[cfg(test)]
mod original_root_names {
    use super::*;

    #[test]
    fn freecad_multi_root_original_names_keep_appearance_bindings() {
        let mut looks = History {
            features: vec![serde_json::json!({"body_names":["First", "Second"]})],
            looks: BTreeMap::from([("First".into(), serde_json::json!({"color":[1,2,3]}))]),
            face_looks: vec![serde_json::json!({"body":"Second","color":[4,5,6]})],
            hidden_bodies: vec!["Second".into()],
            ..History::default()
        };
        looks.namespace_import_bodies("Assembly part");
        assert_eq!(
            looks.import_body_names(),
            Some(&serde_json::json!([
                "Assembly part (First)",
                "Assembly part (Second)"
            ]))
        );
        assert!(looks.looks.contains_key("Assembly part (First)"));
        assert_eq!(
            looks.face_looks.first().unwrap()["body"],
            "Assembly part (Second)"
        );
        assert_eq!(looks.hidden_bodies, ["Assembly part (Second)"]);
    }
}

#[cfg(test)]
mod withdrawn_notes {
    use super::*;

    #[test]
    fn a_history_given_up_late_takes_the_note_on_kept_curves_back() {
        for (keep_sketches, given_up, stays) in [
            (false, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            let note = ("3D sketch \"Rail\"".to_owned(), "1 curve kept".to_owned());
            let notes = BTreeMap::from([(3, note.clone())]);
            let history = History {
                frozen_notes: notes.clone(),
                ..History::default()
            };
            let mut mapping = Mapping {
                notes: Report::default(),
                result: Ok(history),
                features: Vec::new(),
                references: History {
                    frozen_notes: notes,
                    ..History::default()
                },
                keep_sketches,
                withdrawn: Vec::new(),
            };
            if given_up {
                mapping.result = Err("the replay failed".to_owned());
            }
            let mut report = Report::default();
            report.push(Severity::Info, note.0, note.1);
            mapping.withdraw_notes(&mut report);
            assert_eq!(report.losses().len(), usize::from(stays));
        }
    }
}

#[cfg(test)]
mod end_face_chain_tests {
    use super::*;

    /// A drum of radius 10 along z whose ends, a face each, are at `low` and `high`.
    fn drum_between(low: f64, high: f64) -> crate::verify::Replay {
        use crate::verify::{Replay, ReplayedEdge, ReplayedFace};
        let ring = |name: &str, z: f64| ReplayedEdge {
            start: [10.0, 0.0, z],
            mid: [-10.0, 0.0, z],
            end: [10.0, 0.0, z],
            length: std::f64::consts::TAU * 10.0,
            name: name.to_owned(),
            index: None,
            circle: None,
        };
        let end = |name: &str, z: f64, side: f64| ReplayedFace {
            name: name.to_owned(),
            area: std::f64::consts::PI * 100.0,
            normal: Some([0.0, 0.0, side]),
            cylinder: None,
            point: [0.0, 0.0, z],
        };
        Replay {
            bodies: vec![(
                "body".to_owned(),
                vec![ring("low", low), ring("high", high)],
            )],
            faces: vec![vec![end("low", low, -1.0), end("high", high, 1.0)]],
        }
    }

    /// A base drum from 0 to 40 mm, two face extrudes of the same circle: the first 55 mm from
    /// a face recorded at 0 (where the source has it at the other end, 40), the second from the
    /// face at 95 the first leaves.
    fn base_face_chain() -> Mapping {
        let pending = |feature: usize, outcome: usize, proof| blend::Pending {
            feature,
            outcome,
            subject: format!("Extrude {outcome}"),
            edges: Vec::new(),
            named_edges: Vec::new(),
            carriers: Vec::new(),
            curvature: false,
            square_faces: false,
            angle_chamfer: false,
            offset_chamfer: false,
            unequal: None,
            face: Some(proof),
            extra: None,
            trimmed: false,
            path: false,
            chain: false,
        };
        let first = face_profile::testing_disc(0.0, 2);
        let second = face_profile::testing_disc(95.0, 4);
        let extrude = |id: u64, sketch: u64, last: bool, length: f64| {
            let mut feature = json!({"id": id, "type": "extrude", "sketch": sketch});
            feature[extrude::BASE_FACE_RESULT] = json!(last);
            feature[extrude::BASE_FACE_LENGTH] = json!(length);
            feature
        };
        let history = History {
            features: vec![
                json!({"id": 1, "type": "import"}),
                first.sketch(false).unwrap().0,
                extrude(3, 2, false, 55.0),
                second.sketch(false).unwrap().0,
                extrude(5, 4, true, 300.0),
            ],
            sources: [(1, 0), (2, 1), (3, 2), (4, 3), (5, 4)].into(),
            blends: vec![pending(2, 2, first), pending(4, 4, second)],
            ..History::default()
        };
        let outcome = |kind: &str| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: kind.to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        Mapping {
            notes: Report::default(),
            result: Ok(history),
            features: vec![
                outcome("base_feature"),
                outcome("sketch"),
                outcome("extrude"),
                outcome("sketch"),
                outcome("extrude"),
            ],
            references: History::default(),
            keep_sketches: false,
            withdrawn: Vec::new(),
        }
    }

    /// SolidCraft's replay of `base_face_chain`: the drum before the first extrude, and after it
    /// the drum that extrude grew from the end its sketch is on.
    fn replay_chain(history: &History, after: &[u64], _faces: bool) -> Replayed {
        let steps: Vec<Result<crate::verify::Replay, String>> = after
            .iter()
            .map(|id| {
                if *id == 2 {
                    return Ok(drum_between(0.0, 40.0));
                }
                let sketch = history.features.iter().find(|f| f["id"] == 2).unwrap();
                let z = sketch["plane"]["plane"]["origin"][2].as_f64().unwrap();
                Ok(if (z - 40.0).abs() < 1e-6 {
                    drum_between(0.0, 95.0)
                } else {
                    drum_between(-55.0, 40.0)
                })
            })
            .collect();
        Ok(steps)
    }

    fn no_checkpoint(_: &History, _: u64, _: &str) -> Result<infer::Fit, String> {
        Err(NO_RESULT_AFTER.to_owned())
    }

    fn matching(_: &History, _: std::time::Duration) -> infer::Fit {
        infer::Fit::Matches(infer::Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: Some(crate::verify::Deviation {
                max: 0.0,
                size: 100.0,
                faces: None,
            }),
        })
    }

    #[test]
    fn a_face_extrude_chain_takes_the_end_the_next_face_shows_and_is_judged_by_the_last_result() {
        let mut mapping = base_face_chain();
        prove_blends(
            &mut mapping,
            replay_chain,
            matching,
            |_, _, _, _| Ok(infer::Fit::Unknown),
            no_checkpoint,
            |_, _| Err(String::new()),
            |_| None,
        );
        assert!(
            mapping
                .features
                .iter()
                .all(|feature| feature.status == FeatureStatus::Mapped),
            "{:?}",
            mapping.features
        );
        let history = mapping.result.unwrap();
        let sketch = history.features.iter().find(|f| f["id"] == 2).unwrap();
        // Written on the end at 40, running outward to 95, which is where the second face is.
        assert!((sketch["plane"]["plane"]["origin"][2].as_f64().unwrap() - 40.0).abs() < 1e-6);
        assert!(history.features.iter().all(|feature| {
            feature.get(extrude::BASE_FACE_RESULT).is_none()
                && feature.get(extrude::BASE_FACE_LENGTH).is_none()
        }));
    }

    /// Without the other end tried, the extrude stays on the recorded face and is refused.
    #[test]
    fn a_last_face_extrude_takes_the_other_end_only_when_the_source_result_then_matches() {
        for matches in [true, false] {
            let mut mapping = base_face_chain();
            if let Ok(history) = &mut mapping.result {
                history.blends.truncate(1);
                history.features.truncate(3);
                history.features[2][extrude::BASE_FACE_RESULT] = json!(true);
            }
            let height = |history: &History| {
                let sketch = history.features.iter().find(|f| f["id"] == 2).unwrap();
                sketch["plane"]["plane"]["origin"][2].as_f64().unwrap()
            };
            let mut tried = Vec::new();
            prove_blends(
                &mut mapping,
                replay_chain,
                |history, budget| {
                    let z = height(history);
                    tried.push(z);
                    if matches && (z - 40.0).abs() < 1e-6 {
                        matching(history, budget)
                    } else {
                        infer::Fit::Differs(format!("measured from {z:.0}"))
                    }
                },
                |_, _, _, _| Ok(infer::Fit::Unknown),
                no_checkpoint,
                |_, _| Err(String::new()),
                |_| None,
            );
            // The recorded face is measured first, then the other end.
            assert_eq!(tried.len(), 2, "{tried:?}");
            assert!(tried[0].abs() < 1e-6 && (tried[1] - 40.0).abs() < 1e-6);
            let outcome = &mapping.features[2];
            if matches {
                assert_eq!(outcome.status, FeatureStatus::Mapped, "{outcome:?}");
                assert!((height(mapping.result.as_ref().unwrap()) - 40.0).abs() < 1e-6);
            } else {
                assert_eq!(outcome.status, FeatureStatus::Blocked);
                // The reason is the recorded face's own difference.
                let reason = outcome.reason.as_deref().unwrap();
                assert!(reason.contains("measured from 0"), "{reason}");
            }
        }
    }

    #[test]
    fn a_face_extrude_chain_whose_last_result_differs_is_blocked_from_its_first_extrude() {
        let mut mapping = base_face_chain();
        prove_blends(
            &mut mapping,
            replay_chain,
            |_, _| {
                infer::Fit::Differs("a body sits 55.000 mm from the original's position".to_owned())
            },
            |_, _, _, _| Ok(infer::Fit::Unknown),
            no_checkpoint,
            |_, _| Err(String::new()),
            |_| None,
        );
        for (row, status) in [(2, FeatureStatus::Blocked), (4, FeatureStatus::Blocked)] {
            let outcome = &mapping.features[row];
            assert_eq!(outcome.status, status);
            assert!(
                outcome
                    .reason
                    .as_deref()
                    .unwrap()
                    .contains("a body sits 55.000 mm"),
                "{outcome:?}"
            );
        }
        assert_eq!(mapping.features[0].status, FeatureStatus::Mapped);
    }

    #[test]
    fn a_face_extrude_before_a_feature_that_is_not_one_has_no_result_to_be_judged_by() {
        let mut mapping = base_face_chain();
        // The last feature is not a face extrude on the base: nothing checks the first.
        if let Ok(history) = &mut mapping.result {
            history.blends.truncate(1);
            history.features.truncate(3);
        }
        prove_blends(
            &mut mapping,
            replay_chain,
            matching,
            |_, _, _, _| Ok(infer::Fit::Unknown),
            no_checkpoint,
            |_, _| Err(String::new()),
            |_| None,
        );
        let outcome = &mapping.features[2];
        assert_eq!(outcome.status, FeatureStatus::Blocked);
        let reason = outcome.reason.as_deref().unwrap();
        assert!(
            reason.starts_with(BASE_FACE_UNPROVEN) && reason.ends_with(NO_RESULT_AFTER),
            "{reason}"
        );
    }

    #[test]
    fn a_history_with_an_imported_tool_is_shown_only_when_its_replay_matched() {
        let writer =
            crate::SolidCraftWriter::new().target_version(Some(crate::SolidCraftVersion::V0_69_0));
        let mut history = History {
            features: vec![json!({"id": 5, "type": "import"})],
            replayed_bodies: Some(vec!["Body1".to_owned()]),
            ..History::default()
        };
        assert!(writer.writes_rest_visibly(&history));
        assert!(!writer.keep_unverified_history_hidden(&history));
        history.tool_imports.insert(5);
        assert!(!writer.writes_rest_visibly(&history));
        assert!(writer.keep_unverified_history_hidden(&history));
        // A history cut before the Combine holds the import no more.
        history.features.clear();
        assert!(!history.imports_a_tool());
    }
}

#[cfg(test)]
mod release_reason_tests {
    use super::release_reason;

    #[test]
    fn only_a_step_069_maps_names_it() {
        let plain = || "not supported yet".to_owned();
        let promised = || "this target needs SolidCraft 0.69 or newer".to_owned();
        let other = || Err("no body is stored after the step".to_owned());
        assert!(release_reason(plain(), Ok(())).contains("SolidCraft 0.69 or newer"));
        assert_eq!(release_reason(plain(), other()), plain());
        assert_eq!(release_reason(promised(), Ok(())), promised());
        assert_eq!(
            release_reason(promised(), other()),
            "no body is stored after the step"
        );
        let earlier = "requires SolidCraft 0.52 or newer".to_owned();
        assert_eq!(release_reason(earlier.clone(), Ok(())), earlier);
    }
}
