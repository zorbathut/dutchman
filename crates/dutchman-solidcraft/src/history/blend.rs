//! Blends picked exclusively from their own historical input-edge geometry, including
//! stored base-feature edges preserved by the core before hidden shapes are removed, on the bodies
//! SolidCraft rebuilds from the history before the blend, never on the final body.
//!
//! Mapping keeps each selected input edge ([`Pending`]); once SolidCraft has replayed the
//! mapped history ([`crate::verify::replay_edges`]), [`prove`] finds it among the edges of the
//! bodies the blend starts from. SolidCraft reports each rebuilt edge's ends, the point
//! halfway along it and its length, but no carrier or tangent, so the rule is:
//!
//! - The input edge must be a straight line (its midpoint on the segment between its ends and
//!   its tangent along that segment) or a circular arc (its tangent square to the radius of
//!   the circle through its ends and midpoint, in that circle's plane). An open ellipse or
//!   spline edge that neither test takes is picked where one rebuilt edge has its ends and a
//!   midpoint on its curve ([`curve`]). Other curves and closed curves other than circles are refused. A closed
//!   circle requires the exact carrier its input edge stores in the input topology, with a
//!   full-turn parameter range.
//! - Closed circles additionally require inspect.measure to confirm each rebuilt circular
//!   carrier's center, axis, radius and analytic length. A circle must have one complete,
//!   non-overlapping covering by rebuilt circular pieces
//!   on exactly one body (a history edge id names no body, so two bodies with the same rim are
//!   refused). Their geometry, not their seams, identifies the circle. Picks use
//!   each proven piece's midpoint.
//! - A straight edge may match a complete non-overlapping rebuilt partition on one body.
//!   Open circular arcs may also match a complete measured partition on one body.
//!   A measured open circular arc may match both ends, carrier and analytic length even
//!   when its display midpoint differs. Otherwise an open edge's midpoint must lie on
//!   exactly one rebuilt edge across every body: within the segment
//!   of a straight one (a length equal to its chord proves it straight), or at the midpoint of
//!   a curved one. Anything else, including two rebuilt edges through it, is refused.
//! - That edge must have the input edge's ends, in either order, and its length. A line's is
//!   its chord. SolidCraft measures a curved edge along its display polyline, whose points lie
//!   on the curve, so an arc's rebuilt length must lie above the chord and at most the arc's
//!   `radius × angle`; with the ends and the midpoint matched, that circle is the input's.
//!   A straight rebuilt edge then lies along the input tangent; a curved one is not checked
//!   for a tangent SolidCraft does not report.
//! - A 45-degree chamfer has equal setbacks only where its faces meet square ([`square`]). A
//!   straight edge's neighbors must be straight and square, or, on SolidCraft 0.46.1 or newer,
//!   SolidCraft's replay must name two square planes as its faces. A curved edge's faces must
//!   be a plane square to its circle's axis and a coaxial cylinder of its radius. An edge proven
//!   from its faces also needs every edge SolidCraft's tangent chain carries the chamfer on to
//!   proven the same way ([`chain_square`]).
//! - A chamfer measured by offsetting the faces by `d` sets each back `d × cot(θ/2)` where the
//!   faces meet at `θ`, while SolidCraft's distances are measured along the faces. The two cut
//!   the same only where the faces meet square, so such a chamfer needs the same proof. Its two
//!   distances then trade faces, which the order proof below settles from the source's body.
//!
//! A chamfer with unequal setbacks also needs the face its distance runs along. The source
//! does not say which; [`cuts`] takes the order that puts the chamfer where the source's final
//! body has it: for a straight edge, its face on a planar face of that body, between that
//! face's boundary edges; for a full circle between a plane square to its axis and a coaxial
//! cylinder, its two edges on circles of that body. SolidCraft takes the face facing up most
//! first unless the chamfer is flipped, so the history then replays each body's chamfer and
//! keeps whichever way puts its edges there, on that body and along its input edges
//! ([`cut_as`]).
//!
//! A two-offset fillet (tangency weight 1) is SolidCraft's `two_distance` fillet, whose section
//! is the same tangent conic between square faces. CADIR binds its first offset to the forward coedge face, or the first face set.
//! Stored-result faces (or final faces when absent) only cross-check this order.
//! An open curved edge is accepted only
//! where it runs on tangentially to a straight one, which settles the order for it.

mod curve;
mod order;

use std::collections::{BTreeMap, BTreeSet};

use dutchman_core::{Report, Severity};
use serde_json::{json, Map, Value};

use super::infer::Fit;
use super::live::Slot;
use super::sketch::{cross, dot, number, unit, v3, Mapped, V3};
use super::{describe, name, spatial, Context};
use crate::verify::{ReplayedBodies, ReplayedEdge, ReplayedFace};

mod variable;

const LIMIT: usize = 256;
/// How far apart, in millimeters, two positions may be and still be the same.
const TOLERANCE: f64 = crate::tolerances::EDGE_POSITION_MM;
/// How far from square or parallel two unit directions may be.
const ANGLE: f64 = crate::tolerances::EDGE_DIRECTION;
const INPUT: &str =
    "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet";
/// How every failed edge proof's reason starts.
pub(crate) const UNPROVEN: &str = INPUT;
const INPUT_NONE: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: no rebuilt edge passes through it";
/// How far, in millimeters, the nearest rebuilt edge must be for the reason to blame the rebuilt
/// body rather than the tolerance.
const NEAR: f64 = crate::tolerances::EDGE_BLAME_MM;
const INPUT_MANY: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: more than one rebuilt edge passes through it";
const INPUT_ENDS: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: the rebuilt edge through it has other ends";
const INPUT_LENGTH: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: the rebuilt edge through it has another length";
const INPUT_KIND: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: the rebuilt edge through it is not the same kind of curve";
const INPUT_TANGENT: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: the rebuilt edge through it does not run along its tangent";
const INPUT_SOURCE: &str = "its input edge midpoint cannot be proven to select exactly one rebuilt edge yet: its own source geometry is inconsistent";
const DIMENSION: &str = "its blend dimension is not a positive finite length";
/// How far, in millimeters, an unequal chamfer's edges may be from a source face's plane or from
/// SolidCraft's edges.
const PLANE: f64 = 1e-5;
/// Most faces of the source's final body an unequal chamfer is looked for on.
const PLANES: usize = 100_000;
/// Most boundary edge uses of those faces looked through.
const LINES: usize = 1_000_000;
const SIDES: &str = "the two faces of its input edge cannot be told apart on SolidCraft's replay before it, so which face takes the distance cannot be proven yet";
const RING_SIDES: &str = "the faces of its circular input edge are not proven to be a plane square to its axis and a coaxial cylinder on SolidCraft's replay before it, so where the chamfer runs cannot be proven yet";
/// Why a chamfer's reference face stays refused. A reason follows it where one is known.
pub(crate) const REFERENCE: &str = "its chamfer reference face is not supported yet: SolidCraft has no reference-face selector for distance2 or angle; flip only switches the face facing most upward and the other face";
const CURVED_PICK: &str = "unequal chamfers on curved edges picked by their faces or a witness carrier are not supported yet";
const SQUARE: &str =
    "distance-and-angle chamfers on non-perpendicular input faces are not supported yet";
const BESIDE_CURVE: &str = "45-degree distance-and-angle chamfers on straight edges beside curved edges need SolidCraft 0.46.1 or newer; choose a newer target to keep this feature editable";
const OFFSET_SQUARE: &str = "its chamfer distances offset the faces, and SolidCraft's run along the faces: the two cut the same only where the faces meet at a right angle, which is not proven here; other faces are not supported yet";
const OFFSET_BESIDE_CURVE: &str = "offset-face chamfers on straight edges beside curved edges need SolidCraft 0.46.1 or newer; choose a newer target to keep this feature editable";
const UNSHOWN: &str = "the source's final body has no chamfer face where either face order puts it, so which face takes the distance cannot be proven yet";
const BOTH: &str = "the source's final body has a chamfer face both ways round, so which face takes the distance cannot be proven yet";
/// Set by [`map`] on an edge group whose source set blends only the edges it lists.
const LISTED: &str = "dutchman_listed_only";
const TWO_OFFSET_WEIGHT: &str =
    "two-offset fillets without a tangency weight of 1 are not supported yet";
const TWO_OFFSET_CURVE: &str = "two-offset fillets on curved edges that do not run on from a straight input edge are not supported yet: which face takes which offset cannot be proven";
const TWO_OFFSET_SQUARE: &str =
    "two-offset fillets on non-perpendicular input faces are not supported yet";
const TWO_OFFSET_UNSHOWN: &str = "two-offset fillets need the source faces to show where each offset ends, and they do not either way round, which is not supported yet";
const TWO_OFFSET_BOTH: &str =
    "two-offset fillets whose offsets the source body shows both ways round are not supported yet";
const CURVATURE: &str = "curvature-continuous fillets are not supported yet: SolidCraft's curvature-continuous fillet has a different fullness, which would change the fillet's shape";
/// The first SolidCraft release whose `type: curvature` fillet can take the source's fullness.
/// Up to 0.60.1 its fullness is fixed (equal in area to the circular fillet), while Fusion's
/// differs, so the volumes differ by a few parts in ten thousand: too little for replay checks to
/// catch reliably. None is known yet.
const CURVATURE_BUILT_FROM: Option<crate::SolidCraftVersion> = None;
const G2_GEOMETRY: &str = "curvature-continuous fillets require straight edges between planar faces with planar end faces; curved edges or non-planar faces are not supported yet";
const SETS_UNREAD: &str = "its source set records cannot be read, so whether it runs on along tangent edges cannot be proven yet";
const OVERLAPPING_CHAINS: &str = "overlapping blend groups with different tangent-chain settings are not supported yet: their combined edge selection cannot be proven equivalent";
const SETS_UNMATCHED: &str = "its source sets do not line up with its edge groups, so which of them run on along tangent edges cannot be told yet";

type Segment = (V3, V3);

/// A blend whose input edges wait for SolidCraft's replay of the history before it.
#[derive(Clone, Debug)]
pub(crate) struct Pending {
    /// The blend's index in the mapped features.
    pub(crate) feature: usize,
    /// Its source feature's index in the mapping's outcomes.
    pub(crate) outcome: usize,
    /// Its source feature, as the report names it.
    pub(crate) subject: String,
    pub(super) edges: Vec<Input>,
    pub(super) named_edges: Vec<NamedEdge>,
    /// Edges known only by the carrier the source's witness states.
    pub(super) carriers: Vec<Carrier>,
    /// A 45-degree chamfer, written as an equal-distance one.
    pub(super) angle_chamfer: bool,
    /// A chamfer whose distances offset the faces, written with them as distances along the
    /// faces.
    pub(super) offset_chamfer: bool,
    pub(super) curvature: bool,
    /// Its edges may be proven square from SolidCraft's replayed faces
    /// ([`crate::VersionGate::SquareFaceChamfer`]), with every edge its tangent chain carries
    /// it on to; otherwise a straight edge needs square straight neighbors.
    pub(super) square_faces: bool,
    /// A chamfer with unequal setbacks, whose faces wait for [`cuts`] and SolidCraft's cut.
    pub(super) unequal: Option<Unequal>,
    /// For an extrude of a face of the model as it was earlier, instead of a blend: the face
    /// to find ([`super::face_profile`]); `edges` is then empty.
    pub(super) face: Option<super::face_profile::Proof>,
    /// The blend is the `n`th extra feature its source feature emits before its main one.
    pub(super) extra: Option<usize>,
    /// An earlier group of the same source blend may have shortened its straight edges.
    pub(super) trimmed: bool,
    /// These edges form a sweep path on one actual body.
    pub(super) path: bool,
    /// The open tangent chain of a variable fillet, in order from its start: SolidCraft is given
    /// its first edge and runs the radius law along its own tangent chain from it.
    pub(super) chain: bool,
}

impl Pending {
    /// Whether it states no input edge or face, so only the feature's result can be checked.
    pub(crate) fn result_only(&self) -> bool {
        self.face.is_none()
            && self.edges.is_empty()
            && self.named_edges.is_empty()
            && self.carriers.is_empty()
    }

    pub(crate) fn needs_circle_carriers(&self) -> bool {
        // An unstated hole entry has no source edge list. Its rebuilt boundary
        // may still contain arcs or complete circular rims that must be measured.
        self.face
            .as_ref()
            .is_some_and(|face| face.inferred_target && !face.inferred_body)
            || self.edges.iter().any(|edge| near(edge.ends.0, edge.ends.1))
            || self.edges.iter().any(|edge| !edge.straight)
            || self
                .carriers
                .iter()
                .any(|carrier| matches!(carrier, Carrier::Circle { .. }))
            || self
                .face
                .as_ref()
                .is_some_and(|face| face.carried.is_some())
    }

    /// How many of its edge picks the source gives no geometry for, and how many it lists.
    /// `None` when every pick has some.
    pub(super) fn unread_picks(&self) -> Option<(usize, usize)> {
        let unread = self
            .carriers
            .iter()
            .filter(|carrier| matches!(carrier, Carrier::Unread))
            .count();
        (unread > 0).then_some((unread, self.carriers.len()))
    }

    /// Whether proving it needs SolidCraft's faces of the bodies before it: a chamfer that
    /// depends on which faces meet at a full circle, or a 45-degree chamfer on a curved edge.
    pub(super) fn needs_faces(&self) -> bool {
        !self.named_edges.is_empty()
            || self.curvature
            || (self.square_only()
                && self.square_faces
                && self.edges.iter().any(|input| !input.straight))
            || ((self.square_only() || self.unequal.is_some())
                && self.edges.iter().any(|input| input.circle.is_some()))
    }

    /// Whether SolidCraft's faces may prove it where its edges alone cannot: a 45-degree chamfer
    /// of a straight edge beside a curve, which has no straight neighbors to show it square, on
    /// a target that proves it from faces. A replay that cannot give them is retried without,
    /// so a chamfer its edges prove keeps its history ([`super::replay_for`]).
    pub(super) fn may_use_faces(&self) -> bool {
        self.square_only() && self.square_faces
    }

    /// Whether it maps only where its edges' faces meet square.
    fn square_only(&self) -> bool {
        self.angle_chamfer || self.offset_chamfer
    }

    /// Why it is refused where its faces are not proven to meet square.
    fn not_square(&self) -> &'static str {
        if self.offset_chamfer {
            OFFSET_SQUARE
        } else {
            SQUARE
        }
    }
}

type OffsetSides = Vec<(V3, V3)>;

/// A chamfer's setbacks when they differ, or a two-offset fillet's: `distance` along the face it
/// is measured on, and the other face's own distance or the angle from the first face.
#[derive(Clone, Debug)]
pub(crate) struct Unequal {
    distance: f64,
    second: Second,
    /// The source's final planar faces, for chamfers on straight edges.
    faces: Vec<SourceFace>,
    /// The source's final circular edges, for chamfers on full circles.
    circles: Vec<CutCircle>,
    /// For an input edge the source's reference face settles: its midpoint, the unit normal of
    /// the plane the first distance runs along, and that of the plane the second runs along.
    firsts: Vec<(V3, V3, V3)>,
    /// The source states a reference face that Dutchman cannot identify: the source's final
    /// body alone settles the order, as where none is stated.
    unnamed: bool,
    /// A two-offset fillet: each offset ends on its own support face, not on one blend face.
    pub(super) fillet: bool,
    pub(super) evidence: &'static str,
    binding: Option<Result<OffsetSides, String>>,
}

/// Circle geometry used to locate an unequal chamfer's resulting edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CutCircle {
    centre: V3,
    axis: V3,
    radius: f64,
}

/// A planar face of the source's final body.
#[derive(Clone, Debug)]
struct SourceFace {
    normal: V3,
    /// Its plane's offset along `normal`.
    offset: f64,
    /// Its straight boundary edges.
    lines: Vec<Segment>,
}

#[derive(Clone, Copy, Debug)]
enum Second {
    Distance(f64),
    /// In radians, strictly between 0 and a right angle.
    Angle(f64),
}

/// Where an unequal chamfer meets the two faces of one edge of `body`: lines along the edge
/// through these points, on the face that takes the distance first, over the edge's `span`.
/// Around a full circle, they are instead circles about its axis through these points.
#[derive(Clone, Debug)]
pub(crate) struct Cut {
    body: String,
    along: V3,
    points: [V3; 2],
    span: Segment,
    /// The input circle and its unit outward direction at the points.
    around: Option<(CutCircle, V3)>,
    /// For a two-offset fillet, the direction into the face each of `points` lies on.
    supports: Option<[V3; 2]>,
}

/// One selected input edge, from its feature input topology.
#[derive(Clone, Debug)]
pub(super) struct Input {
    /// The point at the middle of its carrier's parameter interval.
    point: V3,
    /// Its start and end, the same point on a closed edge.
    ends: Segment,
    tangent: V3,
    /// Its length: the chord of a line, the arc's, or the circumference.
    length: f64,
    straight: bool,
    /// Authoritative closed source circle, from its input edge's own carrier, and its owning
    /// replay body when the input topology holds exactly one body that is a unique earlier name.
    circle: Option<(Circle, Option<String>)>,
    /// How far, in millimeters, the source allows its stored ends to lie from where its curve
    /// ends.
    slack: f64,
    /// Set for an elliptical or spline edge.
    curve: Option<curve::Curve>,
}

impl Input {
    pub(super) fn is_curve(&self) -> bool {
        self.curve.is_some()
    }

    pub(super) fn is_closed(&self) -> bool {
        self.circle.is_some()
    }

    /// An entire line or arc of the already mapped owning sketch, in model coordinates.
    /// Matching only ends would confuse the two arcs between the same vertices.
    pub(super) fn matches_sketch_curve(
        &self,
        mapped: &Mapped,
        curve: &super::sketch::Curve,
    ) -> bool {
        if !curve.pieces.is_empty() || self.is_closed() || self.curve.is_some() {
            return false;
        }
        let at = |index: Option<usize>| {
            index
                .and_then(|index| mapped.points.get(index))
                .map(|(_, point)| mapped.world(*point))
        };
        let (Some(start), Some(end)) = (at(curve.start), at(curve.end)) else {
            return false;
        };
        if !same(self.ends, (start, end)) {
            return false;
        }
        if curve.kind == "line" && self.straight {
            return same_length(self.length, distance(start, end))
                && on_segment(self.point, (start, end))
                && parallel(sub(end, start), self.tangent);
        }
        if curve.kind != "arc" || self.straight {
            return false;
        }
        let (Some(center), Some(normal)) = (at(curve.center), unit(mapped.normal)) else {
            return false;
        };
        let (a, b) = (sub(start, center), sub(end, center));
        let radius = distance(start, center);
        let Some(along) = unit(a) else { return false };
        let turn = dot(cross(a, b), normal)
            .atan2(dot(a, b))
            .rem_euclid(std::f64::consts::TAU);
        let mid = add(
            center,
            scale(
                add(
                    scale(along, (turn / 2.0).cos()),
                    scale(cross(normal, along), (turn / 2.0).sin()),
                ),
                radius,
            ),
        );
        (distance(end, center) - radius).abs() <= TOLERANCE
            && near(self.point, mid)
            && same_length(self.length, radius * turn)
            && parallel(cross(normal, sub(mid, center)), self.tangent)
    }
}

pub(super) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    report: &mut Report,
) -> Result<Value, String> {
    let kind = super::operation_kind(feature).ok_or("its blend kind is not resolved")?;
    let groups = definition
        .get("groups")
        .and_then(Value::as_array)
        .filter(|groups| !groups.is_empty() && groups.len() <= LIMIT)
        .ok_or("its edge groups are missing")?;
    refuse_unmodeled(definition, kind, groups)?;
    let curvatures = source_curvatures(feature, kind, groups.len())?;
    if curvatures.iter().any(|v| *v)
        && CURVATURE_BUILT_FROM.is_none_or(|first| ctx.target_version < first)
    {
        return Err(CURVATURE.to_owned());
    }
    let groups: Vec<Value> = groups
        .iter()
        .zip(source_chains(feature, kind, groups.len())?)
        .zip(curvatures)
        .enumerate()
        .map(|(index, ((group, chain), curvature))| {
            let mut group = group.clone();
            if let Some(fields) = group.as_object_mut() {
                fields.insert("dutchman_curvature".to_owned(), json!(curvature));
                fields.insert("dutchman_set_index".to_owned(), json!(index));
            }
            if let Some(fields) = group.as_object_mut() {
                let stated = fields
                    .remove("tangent_chain")
                    .and_then(|chain| chain.as_bool());
                if chain.or(stated) == Some(false) {
                    fields.insert(LISTED.to_owned(), json!(true));
                }
            }
            group
        })
        .collect();
    refuse_mixed_overlaps(&groups)?;
    // SolidCraft blends take one size each: one feature per group, in source order. A later
    // group's edges may be shortened by an earlier one where they meet.
    let mut mapped = Vec::new();
    let mut taken: Vec<(Value, BTreeSet<(String, String)>)> = Vec::new();
    for group in &folded(feature, &groups, ctx) {
        let Some(group) = without_taken(group, &mut taken) else {
            continue;
        };
        let trimmed = !mapped.is_empty();
        mapped.push(self::group(feature, kind, &group, ctx, report, trimmed)?);
    }
    let last = mapped.len().saturating_sub(1);
    let mut main = None;
    for (index, (out, mut pending)) in mapped.into_iter().enumerate() {
        if index == last {
            main = Some(out);
        } else {
            pending.extra = Some(ctx.extra.len());
            ctx.extra.push(out);
        }
        ctx.blends.push(pending);
    }
    main.ok_or_else(|| "its edge groups are missing".to_owned())
}

fn stated(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        _ => true,
    }
}

/// Words in a source option name that change where or how far a blend runs beyond the radius or
/// distance this mapping reads.
const UNMODELED_WORDS: &[&str] = &[
    "setback", "corner", "overflow", "roll", "miter", "vertex", "keep",
];

/// Exact defaults named by cadmpeg's pinned Fusion set records. Do not infer defaults from
/// substrings or coerce types: an unfamiliar spelling or value has unknown semantics.
fn default_blend_option(kind: &str, key: &str, value: &Value) -> bool {
    match (kind, key) {
        ("fillet", "rolling_ball_corner") => value.as_bool() == Some(true),
        ("chamfer", "corner_type") => value.as_str() == Some("chamfer"),
        _ => false,
    }
}

/// Refuse a blend that states anything its SolidCraft mapping does not carry: vertex setbacks or
/// corner and overflow options, a group field other than its edges and one size, or a size with
/// a second value, so the blend never comes through with a size or shape the source did not have.
fn refuse_unmodeled(definition: &Value, kind: &str, groups: &[Value]) -> Result<(), String> {
    let what = |key: &str| {
        format!("it states {key}, which is not supported yet: SolidCraft's blend would not match the source's")
    };
    let Some(fields) = definition.as_object() else {
        return Err("its blend is malformed".to_owned());
    };
    for (key, value) in fields {
        if ![
            "groups",
            "flip_direction",
            "native_options",
            "source_settings",
        ]
        .contains(&key.as_str())
            && stated(value)
        {
            return Err(what(key));
        }
    }
    for arena in ["native_options", "source_settings"] {
        let Some(options) = definition.get(arena).and_then(Value::as_object) else {
            continue;
        };
        for (key, value) in options {
            let lower = key.to_ascii_lowercase();
            if stated(value)
                && UNMODELED_WORDS.iter().any(|word| lower.contains(word))
                && !default_blend_option(kind, key, value)
            {
                return Err(what(key));
            }
        }
    }
    let size = if kind == "fillet" { "radius" } else { "spec" };
    for group in groups {
        let Some(fields) = group.as_object() else {
            return Err("its edge group is malformed".to_owned());
        };
        for (key, value) in fields {
            let offset = kind == "chamfer" && key == "measure" && value == "offset_faces";
            if ![
                "edges",
                "radius",
                "spec",
                "tangency_weight",
                "reference",
                "reference_flip",
                // The source set's side; each group's order is proven on the source body.
                "flip_direction",
                "tangent_chain",
            ]
            .contains(&key.as_str())
                && !offset
                && stated(value)
            {
                return Err(what(key));
            }
        }
        let Some(law) = group.get(size).and_then(Value::as_object) else {
            continue;
        };
        let known: &[&str] = match law.get("kind").and_then(Value::as_str) {
            Some("constant") => &["kind", "radius"],
            Some("chordal") => &["kind", "chord_length"],
            Some("asymmetric") => &["kind", "offset_one", "offset_two"],
            Some("distance") => &["kind", "distance"],
            Some("two_distances") => &["kind", "first", "second"],
            Some("distance_angle") => &["kind", "distance", "angle"],
            // Other laws are refused by name where they are read.
            _ => continue,
        };
        for (key, value) in law {
            if !known.contains(&key.as_str()) && stated(value) {
                return Err(what(&format!("{key} in its {size}")));
            }
        }
    }
    Ok(())
}

/// What SolidCraft adds to the refusal of a blend when the tangent chains it ran the blend along
/// reach past the picked edges.
const CHAIN_HINT: &str = "with it off, tangent_chain: false, only the picked edges are blended";

/// Makes the blend of `features` that SolidCraft refused in `why` for its tangent chains, and the
/// other blends of its source step (`sources`), blend only their listed edges, and says where
/// they are. A step over several bodies is several blends, and its source lists the edges of all
/// of them the same way: one left on its chains would round edges the source keeps sharp. Empty,
/// with nothing changed, for another refusal; for a variable fillet, whose radius law needs the
/// chain; and for a blend of one edge, which does not show that its source lists the edges of a
/// chain itself.
pub(crate) fn blend_listed_edges(
    features: &mut [Value],
    sources: &BTreeMap<u64, usize>,
    why: &str,
) -> Vec<usize> {
    if !why.contains(CHAIN_HINT) {
        return Vec::new();
    }
    let chained = |feature: &Value| {
        let blend = matches!(
            feature.get("type").and_then(Value::as_str),
            Some("fillet" | "chamfer")
        );
        let variable = feature.pointer("/style/type").and_then(Value::as_str) == Some("variable");
        blend && !variable && feature.get("tangent_chain").is_none()
    };
    let source = |feature: &Value| {
        let id = feature.get("id").and_then(Value::as_u64)?;
        sources.get(&id).copied()
    };
    let Some(refused) = features.iter().position(|feature| {
        feature
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| why.starts_with(&format!("feature \"{name}\" failed:")))
    }) else {
        return Vec::new();
    };
    let Some(feature) = features.get(refused) else {
        return Vec::new();
    };
    let several = feature
        .get("edges")
        .and_then(Value::as_array)
        .is_some_and(|edges| edges.len() > 1);
    if !chained(feature) || !several {
        return Vec::new();
    }
    let step = source(feature);
    let mut changed = Vec::new();
    for (at, feature) in features.iter_mut().enumerate() {
        let same = at == refused || (step.is_some() && source(feature) == step);
        if !same || !chained(feature) {
            continue;
        }
        if let Some(fields) = feature.as_object_mut() {
            fields.insert("tangent_chain".to_owned(), json!(false));
            changed.push(at);
        }
    }
    changed
}

/// Runs `attempt` on `history` again for as long as it fails on a blend's tangent chains and
/// `listed_only` can put blends on their listed edges. `listed` takes their names. A proof replays
/// the history before the whole one is checked, so it has to make the same choice the check does.
pub(crate) fn with_listed_blends<H>(
    history: &mut H,
    listed: &mut Vec<String>,
    mut listed_only: impl FnMut(&mut H, &str) -> Vec<String>,
    mut attempt: impl FnMut(&mut H) -> Result<Fit, String>,
) -> Result<Fit, String> {
    loop {
        let fit = attempt(history);
        let why = match &fit {
            Ok(Fit::Differs(why) | Fit::Exhausted(why)) | Err(why) => why,
            Ok(_) => return fit,
        };
        let names = listed_only(history, why);
        if names.is_empty() {
            return fit;
        }
        listed.extend(names);
    }
}

/// Check before mapping any group: deduplication must not discard a tangent continuation,
/// and retaining both groups would blend an edge the first group has already replaced.
/// Equal propagation settings keep the existing folding and deduplication behavior.
fn refuse_mixed_overlaps(groups: &[Value]) -> Result<(), String> {
    fn selection(group: &Value) -> Option<(&str, &Vec<Value>)> {
        let selection = group.get("edges")?;
        if selection.get("kind").and_then(Value::as_str) != Some("historical") {
            return None;
        }
        Some((
            selection.pointer("/value/state")?.as_str()?,
            selection.pointer("/value/edges")?.as_array()?,
        ))
    }
    for (index, group) in groups.iter().enumerate() {
        let Some((state, edges)) = selection(group) else {
            continue;
        };
        for earlier in groups.iter().take(index) {
            if (group.get(LISTED) == Some(&Value::Bool(true)))
                == (earlier.get(LISTED) == Some(&Value::Bool(true)))
            {
                continue;
            }
            if let Some((other_state, other_edges)) = selection(earlier) {
                if state == other_state && edges.iter().any(|edge| other_edges.contains(edge)) {
                    return Err(OVERLAPPING_CHAINS.to_owned());
                }
            }
        }
    }
    Ok(())
}

fn source_curvatures(feature: &Value, kind: &str, groups: usize) -> Result<Vec<bool>, String> {
    if kind != "fillet" {
        return Ok(vec![false; groups]);
    }
    let Some(text) = feature
        .pointer("/source_properties/fillet:sets")
        .and_then(Value::as_str)
    else {
        return Ok(vec![false; groups]);
    };
    let records: Value = serde_json::from_str(text).map_err(|_| SETS_UNREAD)?;
    let sets = records
        .get("sets")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty() && s.len() <= LIMIT)
        .ok_or(SETS_UNREAD)?;
    let flags: Vec<bool> = sets
        .iter()
        .map(|s| s.get("curvature_continuity").and_then(Value::as_bool) == Some(true))
        .collect();
    if flags.len() == groups {
        return Ok(flags);
    }
    match flags.first() {
        Some(first) if flags.iter().all(|v| v == first) => Ok(vec![*first; groups]),
        _ => Err(SETS_UNMATCHED.to_owned()),
    }
}

/// Whether each of a blend's `groups` edge groups runs on along tangent edges, where the source's
/// own set records say so and CADIR does not: Fusion keeps a fillet's or chamfer's sets, one per
/// edge group in group order, in `fillet:sets` or `chamfer:sets`. `None` where the source does not
/// say; SolidCraft then runs the blend on along tangent edges, as the source's blend does. A
/// curvature-continuous fillet set is handled separately by the version and geometry proofs.
fn source_chains(feature: &Value, kind: &str, groups: usize) -> Result<Vec<Option<bool>>, String> {
    let key = if kind == "fillet" {
        "fillet:sets"
    } else {
        "chamfer:sets"
    };
    let Some(records) = feature
        .get("source_properties")
        .and_then(|properties| properties.get(key))
    else {
        return Ok(vec![None; groups]);
    };
    let sets = records
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|list| list.get("sets").and_then(Value::as_array).cloned())
        .filter(|sets| !sets.is_empty() && sets.len() <= LIMIT)
        .ok_or(SETS_UNREAD)?;
    let chains: Vec<Option<bool>> = sets
        .iter()
        .map(|set| set.get("tangent_chain").and_then(Value::as_bool))
        .collect();
    if chains.len() == groups {
        return Ok(chains);
    }
    // Sets the decoder could not pair one to one with groups still bind when they all agree.
    match chains.first() {
        Some(first) if chains.iter().all(|chain| chain == first) => Ok(vec![*first; groups]),
        _ => Err(SETS_UNMATCHED.to_owned()),
    }
}

/// `groups` with each group folded into the group before it when both have the same size, select
/// edges of one input topology, and an edge of each runs on smoothly into an edge of the other.
/// The source blends such groups together. As two SolidCraft blends, the first would run its
/// round on along the second group's edges and leave the second no edge to pick.
fn folded(feature: &Value, groups: &[Value], ctx: &Context) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for group in groups {
        if group.pointer("/radius/kind").and_then(Value::as_str) == Some("asymmetric") {
            out.push(group.clone());
            continue;
        }
        if let Some(last) = out.last_mut() {
            if let Some(ids) = smooth_continuation(feature, last, group, ctx) {
                if let Some(list) = last
                    .pointer_mut("/edges/value/edges")
                    .and_then(Value::as_array_mut)
                {
                    for id in ids {
                        if !list.contains(&id) {
                            list.push(id);
                        }
                    }
                    continue;
                }
            }
        }
        out.push(group.clone());
    }
    out
}

/// The edge ids of `later` when it continues `earlier` smoothly ([`folded`]), else `None`.
fn smooth_continuation(
    feature: &Value,
    earlier: &Value,
    later: &Value,
    ctx: &Context,
) -> Option<Vec<Value>> {
    // One blend takes one tangent-chain setting, so only groups that agree on it are folded.
    let size = |group: &Value| {
        json!([
            group.get("radius"),
            group.get("spec"),
            group.get("tangency_weight"),
            group.get("measure"),
            group.get("dutchman_curvature"),
            group.get(LISTED),
            group.get("reference"),
            group.get("reference_flip")
        ])
    };
    let selection = |group: &Value| {
        group
            .get("edges")
            .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
            .cloned()
    };
    // A radius law runs along its own chain: joining two would move every station.
    if variable::is(earlier) {
        return None;
    }
    let (first, mut second) = (selection(earlier)?, selection(later)?);
    let state = |s: &Value| s.pointer("/value/state").cloned();
    if size(earlier) != size(later) || state(&first)? != state(&second)? {
        return None;
    }
    // Only the later group's own edges can continue the earlier ones: an edge both list runs on
    // into itself, and is left to `without_taken`.
    let held = first.pointer("/value/edges").and_then(Value::as_array)?;
    let own: Vec<Value> = second
        .pointer("/value/edges")
        .and_then(Value::as_array)?
        .iter()
        .filter(|id| !held.contains(id))
        .cloned()
        .collect();
    if own.is_empty() {
        return None;
    }
    *second.pointer_mut("/value/edges")? = Value::Array(own);
    let (a, _) = historical(feature, &first, ctx).ok()?;
    let (b, _) = historical(feature, &second, ctx).ok()?;
    if !a.iter().any(|a| b.iter().any(|b| run_on(a, b))) {
        return None;
    }
    second
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .cloned()
}

/// Whether open edges `a` and `b` meet end to end along one tangent.
fn run_on(a: &Input, b: &Input) -> bool {
    let ends = |input: &Input| -> Option<[(V3, V3); 2]> {
        Some([
            (input.ends.0, end_tangent(input, input.ends.0)?),
            (input.ends.1, end_tangent(input, input.ends.1)?),
        ])
    };
    let (Some(x), Some(y)) = (ends(a), ends(b)) else {
        return false;
    };
    x.iter().any(|(p, t)| {
        y.iter()
            .any(|(q, u)| near(*p, *q) && unit(*u).is_some_and(|u| parallel(*t, u)))
    })
}

/// Whether every open curved edge of `inputs` runs on, through other inputs, from a straight one.
fn runs_on_from_straight(inputs: &[Input]) -> bool {
    let mut proven: Vec<&Input> = inputs.iter().filter(|input| input.straight).collect();
    let mut left: Vec<&Input> = inputs
        .iter()
        .filter(|input| !input.straight && !input.is_closed())
        .collect();
    while !left.is_empty() {
        let (reached, rest): (Vec<&Input>, Vec<&Input>) = left
            .into_iter()
            .partition(|input| proven.iter().any(|known| run_on(known, input)));
        if reached.is_empty() {
            return false;
        }
        proven.extend(reached);
        left = rest;
    }
    true
}

/// The direction of open `input` at its end `end`: a line's own, or an arc's tangent there.
/// `None` for a closed edge, which runs on into nothing else.
fn end_tangent(input: &Input, end: V3) -> Option<V3> {
    if input.is_closed() || input.curve.is_some() || near(input.ends.0, input.ends.1) {
        return None;
    }
    if input.straight {
        return Some(sub(input.ends.1, input.ends.0));
    }
    let (center, normal) = circle_through(input.point, input.ends)?;
    Some(cross(normal, sub(end, center)))
}

/// `group` without the historical edges an earlier group of the same size already takes, or
/// `None` when it takes no edge of its own. A source can list an edge twice, once by itself and
/// once through a face set; blending it twice would ask SolidCraft for a second blend on an
/// edge the first has already replaced. Groups of different sizes keep every edge.
fn without_taken(
    group: &Value,
    taken: &mut Vec<(Value, BTreeSet<(String, String)>)>,
) -> Option<Value> {
    // Dropping an edge from a variable fillet's chain would move its stations.
    if variable::is(group) {
        return Some(group.clone());
    }
    let size = json!([
        group.get("radius"),
        group.get("spec"),
        group.get("tangency_weight"),
        group.get("measure"),
        group.get("dutchman_curvature"),
        group.get("reference"),
        group.get("reference_flip")
    ]);
    let selection = group.get("edges");
    let state = selection
        .and_then(|s| s.pointer("/value/state"))
        .and_then(Value::as_str);
    let edges = selection
        .filter(|s| s.get("kind").and_then(Value::as_str) == Some("historical"))
        .and_then(|s| s.pointer("/value/edges"))
        .and_then(Value::as_array);
    let (Some(state), Some(edges)) = (state, edges) else {
        return Some(group.clone());
    };
    let ids: Vec<(String, String)> = edges
        .iter()
        .filter_map(Value::as_str)
        .map(|edge| (state.to_owned(), edge.to_owned()))
        .collect();
    if ids.len() != edges.len() {
        return Some(group.clone());
    }
    let slot = match taken.iter().position(|(known, _)| *known == size) {
        Some(slot) => slot,
        None => {
            taken.push((size, BTreeSet::new()));
            taken.len().saturating_sub(1)
        }
    };
    let seen = &mut taken.get_mut(slot)?.1;
    let own: Vec<(String, String)> = ids.into_iter().filter(|id| !seen.contains(id)).collect();
    if own.is_empty() {
        return None;
    }
    if own.len() == edges.len() {
        seen.extend(own);
        return Some(group.clone());
    }
    let mut kept = group.clone();
    if let Some(list) = kept
        .pointer_mut("/edges/value/edges")
        .and_then(Value::as_array_mut)
    {
        list.retain(|edge| {
            edge.as_str()
                .is_some_and(|edge| own.iter().any(|(_, id)| id == edge))
        });
    }
    seen.extend(own);
    Some(kept)
}

/// One edge group of a blend as a SolidCraft blend, with the proof its edges wait for.
fn group(
    feature: &Value,
    kind: &str,
    group: &Value,
    ctx: &mut Context,
    report: &mut Report,
    trimmed: bool,
) -> Result<(Value, Pending), String> {
    let curvature = group.get("dutchman_curvature").and_then(Value::as_bool) == Some(true);
    if curvature && group.pointer("/radius/kind").and_then(Value::as_str) != Some("constant") {
        return Err(
            "curvature-continuous fillets with a non-constant radius are not supported yet"
                .to_owned(),
        );
    }
    let mut radius_law = None;
    let mut out = Map::new();
    out.insert("type".to_owned(), json!(kind));
    out.insert("suppressed".to_owned(), json!(false));
    let two_offsets = group.pointer("/radius/kind").and_then(Value::as_str) == Some("asymmetric");
    // A tangency weight of exactly 1 blends with a circular cross-section: the fillet's faces
    // are circular cylinders and tori, as an unweighted fillet's are.
    let weighted = match group.get("tangency_weight").filter(|v| !v.is_null()) {
        None => false,
        Some(weight) if kind == "fillet" && number(Some(weight)) == Some(1.0) => true,
        Some(_) if kind == "fillet" => {
            return Err("fillets with a tangency weight are not supported yet".to_owned())
        }
        // SolidCraft's chamfer takes no weight; leaving it out could change the chamfer.
        Some(_) => return Err("chamfers with a tangency weight are not supported yet".to_owned()),
    };
    let offset_chamfer = group.get("measure").and_then(Value::as_str) == Some("offset_faces");
    let mut setbacks = None;
    if kind == "fillet" {
        let law = group.get("radius").ok_or("its radius is not given")?;
        match law.get("kind").and_then(Value::as_str) {
            Some("constant") => {
                out.insert("radius".to_owned(), json!(length(law.get("radius"))?));
                if let Some(name) = number(law.get("radius")).and_then(|radius| {
                    super::live::expression(ctx, feature, Slot::FilletRadius, radius)
                }) {
                    super::live::offer(&mut out, "radius", name);
                }
                out.insert(
                    "style".to_owned(),
                    json!({"type": if curvature { "curvature" } else { "constant" }}),
                );
            }
            Some("chordal") => {
                // SolidCraft's chord style takes the same width the source gives: the distance
                // between the fillet's two contact lines, whatever angle the faces meet at.
                out.insert("radius".to_owned(), json!(length(law.get("chord_length"))?));
                out.insert("style".to_owned(), json!({"type": "chord"}));
            }
            Some("asymmetric") => {
                if !weighted {
                    return Err(TWO_OFFSET_WEIGHT.to_owned());
                }
                if !crate::VersionGate::TwoDistanceFillet.supported(ctx.target_version) {
                    return Err(format!(
                        "two-offset fillets need SolidCraft 0.68 or newer (target {})",
                        ctx.target_version.minor()
                    ));
                }
                let (first, second) = (law.get("offset_one"), law.get("offset_two"));
                out.insert("radius".to_owned(), json!(length(first)?));
                out.insert(
                    "style".to_owned(),
                    json!({"type": "two_distance", "distance2": length(second)?}),
                );
                setbacks = Some((
                    number(first).ok_or(DIMENSION)?,
                    Second::Distance(number(second).ok_or(DIMENSION)?),
                ));
            }
            Some("variable") => {
                radius_law = Some(variable::radius_law(law, ctx.target_version)?);
            }
            _ => {
                return Err(
                    "fillets other than constant-radius or chord-length are not supported yet"
                        .to_owned(),
                );
            }
        }
    }
    if kind != "fillet" {
        let mut second_setback = None;
        let spec = group
            .get("spec")
            .ok_or("its chamfer dimensions are not given")?;
        let distance = match spec.get("kind").and_then(Value::as_str) {
            Some("distance") => spec.get("distance"),
            Some("two_distances") if number(spec.get("first")) == number(spec.get("second")) => {
                spec.get("first")
            }
            Some("distance_angle")
                if number(spec.get("angle"))
                    .is_some_and(|a| (a - std::f64::consts::FRAC_PI_4).abs() <= 1e-12) =>
            {
                spec.get("distance")
            }
            Some("two_distances") => {
                out.insert("distance2".to_owned(), json!(length(spec.get("second"))?));
                let second = number(spec.get("second")).ok_or(DIMENSION)?;
                second_setback = Some(Second::Distance(second));
                spec.get("first")
            }
            // Where offset faces meet square, the distance runs along the first face and the angle
            // opens from it, as SolidCraft's do. `prove` refuses other faces.
            Some("distance_angle") => {
                let angle = number(spec.get("angle"))
                    .filter(|a| *a > 0.0 && *a < std::f64::consts::FRAC_PI_2)
                    .ok_or("its chamfer angle is not between 0 and 90 degrees")?;
                // Whole degrees stay whole: the radian value carries rounding noise.
                let degrees = (angle.to_degrees() * 1e9).round() / 1e9;
                out.insert("angle".to_owned(), json!(format!("{degrees} deg")));
                second_setback = Some(Second::Angle(angle));
                spec.get("distance")
            }
            _ => return Err("its chamfer dimensions are not resolved".to_owned()),
        };
        out.insert("distance".to_owned(), json!(length(distance)?));
        // Only an equal-distance size: the other forms have two values, and which face
        // takes which is settled by proof.
        if let Some(name) = (spec.get("kind").and_then(Value::as_str) == Some("distance"))
            .then(|| number(distance))
            .flatten()
            .and_then(|distance| {
                super::live::expression(ctx, feature, Slot::ChamferDistance, distance)
            })
        {
            super::live::offer(&mut out, "distance", name);
        }
        if let Some(second) = second_setback {
            setbacks = Some((number(distance).ok_or(DIMENSION)?, second));
        }
    }
    // A source that resolves tangent propagation itself lists every edge it blends, as does a
    // source set that does not run on along tangent edges ([`source_chains`]). SolidCraft would
    // otherwise blend each listed edge's tangent chain with it.
    // A variable fillet's selection is proven to be SolidCraft's whole tangent chain, and its
    // radius law needs the chain left on.
    let listed_only = group.get(LISTED).and_then(Value::as_bool) == Some(true)
        || feature
            .pointer("/source_properties/tangent_propagation")
            .and_then(Value::as_str)
            .is_some();
    if listed_only && radius_law.is_none() {
        if !crate::VersionGate::BlendListedEdges.supported(ctx.target_version) {
            return Err(format!(
                "blending only its listed edges needs SolidCraft 0.40 or newer (target {})",
                ctx.target_version.minor()
            ));
        }
        out.insert("tangent_chain".to_owned(), json!(false));
    }
    let selection = group.get("edges").ok_or("its input edges are not given")?;
    let angle_chamfer = setbacks.is_none()
        && group.pointer("/spec/kind").and_then(Value::as_str) == Some("distance_angle");
    let named_edges = if selection.get("kind").and_then(Value::as_str) == Some("faces_edge") {
        if curvature || offset_chamfer || (kind == "fillet" && setbacks.is_some()) {
            return Err(
                "generated-face edge picks for this blend treatment are not supported yet"
                    .to_owned(),
            );
        }
        named_edges(selection, ctx)?
    } else {
        Vec::new()
    };
    let carriers = if selection.get("kind").and_then(Value::as_str) == Some("carrier_edge") {
        if curvature || (kind == "fillet" && setbacks.is_some()) {
            return Err(
                "witness-carrier edge picks for this blend treatment are not supported yet"
                    .to_owned(),
            );
        }
        carrier_edges(selection, ctx)?
    } else {
        Vec::new()
    };
    let (inputs, points) = match selection.get("kind").and_then(Value::as_str) {
        Some("faces_edge" | "carrier_edge") => (Vec::new(), Vec::new()),
        Some("historical") => historical(feature, selection, ctx).map_err(|why| if two_offsets { format!("{}: {why}", order::UNRESOLVED) } else { why })?,
        Some("generated") => generated(selection, ctx)?,
        _ if two_offsets => return Err(order::UNRESOLVED.to_owned()),
        Some("native" | "resolved") if ctx.source.is_some() => {
            let source = ctx.source.ok_or("its stored source model is missing")?;
            let id = feature.get("id").and_then(Value::as_str).ok_or("its feature identity is missing")?;
            let order = || {
                ctx.blend_order
                    .get_or_init(|| dutchman_core::FeatureOrder::projected(&source.ir))
            };
            let Some(state) = dutchman_core::resolved_blend_input(
                &source.ir,
                id,
                order,
                &mut ctx.blend_states.borrow_mut(),
            )?
            else {
                return Err(if selection.get("kind").and_then(Value::as_str) == Some("resolved") {
                    "its resolved edges are not proven members of an earlier stored feature result; that edge selection is not supported yet".to_owned()
                } else {
                    super::unsupported_selection("edge", Some("native"))
                });
            };
            let selection = json!({"kind": "historical", "value": {"edges": state.get("edges")}});
            stored_inputs(feature, &selection, &state, ctx)?
        }
        Some("unresolved") => {
            return Err(selection.pointer("/value/reason").and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| super::unsupported_selection("edge", Some("unresolved"))))
        }
        found @ Some("native") => {
            return Err(super::unsupported_selection("edge", found))
        }
        Some("historical_partial") => {
            return Err("some of its edges are not resolved in its input topology".to_owned())
        }
        Some("resolved") => {
            return Err("its resolved edges are not proven members of an earlier stored feature result; that edge selection is not supported yet".to_owned())
        }
        _ => return Err("blends require edges from their own feature input topology; edges of the final body are not supported yet".to_owned()),
    };
    let (inputs, points) = match radius_law {
        None => (inputs, points),
        Some(_) if inputs.iter().any(|input| input.curve.is_some()) => {
            return Err(
                "variable-radius fillets on elliptical or spline edges are not supported yet"
                    .to_owned(),
            )
        }
        Some(law) => {
            let chain = law.along(selection, inputs, ctx)?;
            out.insert("radius".to_owned(), json!(law.radius));
            out.insert("style".to_owned(), law.style(chain.start));
            let first = chain.edges.first().map(|edge| edge.point);
            (chain.edges, first.into_iter().collect())
        }
    };
    let chain = group.pointer("/radius/kind").and_then(Value::as_str) == Some("variable");
    if curvature && inputs.iter().any(|input| !input.straight) {
        return Err(G2_GEOMETRY.to_owned());
    }
    let square_faces = crate::VersionGate::SquareFaceChamfer.supported(ctx.target_version);
    if (angle_chamfer || offset_chamfer)
        && !square_faces
        && inputs
            .iter()
            .any(|input| !input.straight && input.circle.is_none())
    {
        let chamfers = if offset_chamfer {
            "offset-face chamfers"
        } else {
            "45-degree distance-and-angle chamfers"
        };
        return Err(format!(
            "{chamfers} on open circular arcs need SolidCraft 0.46.1 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    if two_offsets && !runs_on_from_straight(&inputs) {
        return Err(TWO_OFFSET_CURVE.to_owned());
    }
    let (proof_ctx, evidence) = result_context(feature, ctx, two_offsets)?;
    let unequal = match setbacks {
        Some(_) if !two_offsets && inputs.iter().any(|input| !input.straight && input.circle.is_none()) => return Err(
            "unequal chamfers on curved input edges other than full circles are not supported yet"
                .to_owned(),
        ),
        Some((distance, second)) => {
            let reference = group.get("reference").filter(|v| !v.is_null());
            let unnamed = reference
                .is_some_and(|r| r.get("kind").and_then(Value::as_str) == Some("unread"));
            let firsts = match reference.filter(|_| !unnamed) {
                Some(reference) => {
                    first_planes(feature, group, reference, selection, &inputs, ctx)?
                }
                None => Vec::new(),
            };
            Some(Unequal {
                distance,
                second,
                firsts,
                unnamed,
                // Edges picked by their faces or a carrier are known only once rebuilt.
                faces: if inputs.iter().any(|input| input.straight)
                    || !named_edges.is_empty()
                    || !carriers.is_empty()
                {
                    proof_ctx.iter().map(source_faces).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect()
                } else {
                    Vec::new()
                },
                circles: if inputs.iter().any(|input| input.circle.is_some()) {
                    proof_ctx.iter().map(source_circles).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect()
                } else {
                    Vec::new()
                },
                fillet: two_offsets,
                evidence: if two_offsets { "schema convention" } else { evidence },
                binding: two_offsets.then(|| order::binding(feature, group, ctx, &inputs)),
            })
        }
        None => None,
    };
    out.insert("edges".to_owned(), json!(points));
    let id = ctx.id();
    out.insert("id".to_owned(), json!(id));
    out.insert(
        "name".to_owned(),
        json!(name(feature)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Blend{id}"))),
    );
    let pending = Pending {
        feature: 0,
        outcome: 0,
        subject: String::new(),
        edges: inputs,
        named_edges,
        carriers,
        angle_chamfer,
        offset_chamfer,
        curvature,
        square_faces,
        unequal,
        face: None,
        extra: None,
        // An edge an earlier group shortened would move the stations: require it whole.
        trimmed: trimmed && !chain,
        path: false,
        chain,
    };
    if weighted && !curvature && !two_offsets {
        report.push(
            Severity::Info,
            describe(feature),
            "tangency weight 1.0 treated as a circular fillet",
        );
    }
    Ok((Value::Object(out), pending))
}

/// The planes of the two faces each of `inputs` runs between, in the order the source's chamfer
/// measures its distances: the reference face's first, unless `reference_flip` swaps them. Each
/// is `(the input's midpoint, first plane's normal, second plane's normal)`. Every edge must
/// belong to the one stored input topology the reference names, border exactly two faces of it
/// of which exactly one is the reference's, and both must be planes through the edge, meeting
/// at an angle. Anything unproven keeps [`REFERENCE`]'s refusal, with the reason.
fn first_planes(
    feature: &Value,
    group: &Value,
    reference: &Value,
    selection: &Value,
    inputs: &[Input],
    ctx: &Context,
) -> Result<Vec<(V3, V3, V3)>, String> {
    let refuse = |why: &str| format!("{REFERENCE}; here, {why}");
    if reference.get("kind").and_then(Value::as_str) != Some("historical")
        || selection.get("kind").and_then(Value::as_str) != Some("historical")
    {
        return Err(refuse(
            "its reference face and its edges are not both faces and edges of one stored input topology",
        ));
    }
    let state_id = reference
        .pointer("/value/state")
        .and_then(Value::as_str)
        .filter(|id| selection.pointer("/value/state").and_then(Value::as_str) == Some(id))
        .ok_or_else(|| refuse("its reference face is not in the input topology of its edges"))?;
    let state = ctx
        .row("feature_input_topologies", state_id)
        .filter(|state| state.get("input_of") == feature.get("id"))
        .ok_or_else(|| refuse("its input topology is missing"))?;
    let state = ctx.whole(state);
    let state: &Value = &state;
    let named = reference
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .filter(|faces| !faces.is_empty() && faces.len() <= LIMIT)
        .ok_or_else(|| refuse("its reference faces are missing"))?;
    let ids = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|ids| ids.len() == inputs.len())
        .ok_or_else(|| refuse("its edges are not those it was proven on"))?;
    let rows = |key: &str| {
        state
            .get(key)
            .and_then(Value::as_array)
            .filter(|rows| rows.len() <= 10_000)
    };
    let (edges, surfaces) = rows("edge_geometry")
        .zip(rows("face_geometry"))
        .ok_or_else(|| refuse("its input faces have no stored geometry"))?;
    let flip = match group.get("reference_flip") {
        None | Some(Value::Null) => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| refuse("which side it flips to is not a stated yes or no"))?,
    };
    let plane = |face: &str| -> Result<(V3, V3), String> {
        let mut found = surfaces
            .iter()
            .filter(|row| row.get("face").and_then(Value::as_str) == Some(face));
        let surface = found
            .next()
            .filter(|_| found.next().is_none())
            .and_then(|row| row.get("surface"))
            .ok_or_else(|| refuse("a face of its edge has no single stored surface"))?;
        if surface.get("kind").and_then(Value::as_str) != Some("plane") {
            return Err(refuse("a face of its edge is not a plane"));
        }
        let origin = v3(surface.get("origin"));
        let normal = v3(surface.get("normal")).and_then(unit);
        origin
            .zip(normal)
            .ok_or_else(|| refuse("a face of its edge has no stated plane"))
    };
    let mut planes = Vec::new();
    for (input, id) in inputs.iter().zip(ids) {
        let mut samples = edges.iter().filter(|row| row.get("edge") == Some(id));
        let sample = samples
            .next()
            .filter(|_| samples.next().is_none())
            .ok_or_else(|| refuse("its edge has no single stored geometry"))?;
        let faces: Vec<&str> = sample
            .get("faces")
            .and_then(Value::as_array)
            .map(|faces| faces.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let &[a, b] = faces.as_slice() else {
            return Err(refuse("its edge does not border exactly two stored faces"));
        };
        if a == b {
            return Err(refuse("its edge does not border exactly two stored faces"));
        }
        let held = |face: &str| named.iter().any(|name| name.as_str() == Some(face));
        let (reference_face, other) = match (held(a), held(b)) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            (false, false) => {
                return Err(refuse(
                    "its reference face is not a face of one of its edges",
                ))
            }
            (true, true) => {
                return Err(refuse(
                    "its reference faces name both faces of one of its edges",
                ))
            }
        };
        let ((origin, on_reference), (other_origin, on_other)) =
            (plane(reference_face)?, plane(other)?);
        // A face of the edge passes through its midpoint and runs along its tangent.
        let holds = |origin: V3, normal: V3| {
            dot(sub(input.point, origin), normal).abs() <= TOLERANCE
                && dot(input.tangent, normal).abs() <= ANGLE
        };
        if !holds(origin, on_reference)
            || !holds(other_origin, on_other)
            || parallel(on_reference, on_other)
        {
            return Err(refuse(
                "its two planes do not meet at an angle along the edge",
            ));
        }
        planes.push(if flip {
            (input.point, on_other, on_reference)
        } else {
            (input.point, on_reference, on_other)
        });
    }
    Ok(planes)
}

/// Recovery may fill gaps, but cannot replace evidence already recorded at this step.
fn sample_agrees(partial: &Value, sample: &Value) -> bool {
    let same_point = |key| match partial.get(key) {
        None | Some(Value::Null) => true,
        Some(value) => match (v3(Some(value)), v3(sample.get(key))) {
            (Some(a), Some(b)) => near(a, b),
            _ => false,
        },
    };
    let ends = match (v3(partial.get("start")), v3(partial.get("end"))) {
        (Some(a), Some(b)) => match (v3(sample.get("start")), v3(sample.get("end"))) {
            (Some(c), Some(d)) => (near(a, c) && near(b, d)) || (near(a, d) && near(b, c)),
            _ => false,
        },
        _ => same_point("start") && same_point("end"),
    };
    let faces = match partial.get("faces").and_then(Value::as_array) {
        Some(faces) if !faces.is_empty() => sample
            .get("faces")
            .and_then(Value::as_array)
            .is_some_and(|got| {
                got.len() == faces.len() && faces.iter().all(|face| got.contains(face))
            }),
        _ => true,
    };
    let kind = partial
        .get("curve_kind")
        .filter(|v| !v.is_null())
        .is_none_or(|kind| sample.get("curve_kind") == Some(kind));
    ends && faces && kind && same_point("interior")
}

/// Recover only from an earlier snapshot of the same unchanged body. Historical ids
/// alone do not identify geometry in the final body or in an unrelated input state.
fn recover_sample(
    feature: &Value,
    state: &Value,
    edge: &Value,
    partial: Option<&Value>,
    ctx: &Context,
) -> Option<Value> {
    let writers = state.get("body_writers")?.as_array()?;
    let writer = writers.first()?;
    if writers.len() != 1
        || state.get("bodies")?.as_array()?.len() != 1
        || state.get("bodies")?.as_array()?.first()? != writer.get("body")?
    {
        return None;
    }
    let ordinal = feature.get("ordinal")?.as_u64()?;
    let features = ctx.arena("features");
    if features.len() > 10_000 {
        return None;
    }
    let mut candidates = Vec::new();
    let mut exact = Vec::new();
    let mut budget = 100_000usize;
    for earlier in ctx.arena("feature_input_topologies") {
        let mut owners = features
            .iter()
            .filter(|f| f.get("id") == earlier.get("input_of"));
        let Some(owner) = owners.next() else {
            continue;
        };
        if owners.next().is_some() || owner.get("ordinal")?.as_u64()? >= ordinal {
            continue;
        }
        if earlier.get("bodies") != state.get("bodies")
            || earlier.get("body_writers") != state.get("body_writers")
        {
            continue;
        }
        let earlier = ctx.whole(earlier);
        let geometry = earlier.get("edge_geometry")?.as_array()?;
        let members = earlier.get("edges")?.as_array()?;
        if geometry.len() > 10_000 || members.len() > 10_000 {
            return None;
        }
        for sample in geometry {
            budget = budget.checked_sub(1)?;
            let id = sample.get("edge")?;
            if members.iter().filter(|m| *m == id).count() != 1 {
                continue;
            }
            let identity = id == edge;
            let ends = partial.is_some_and(|p| {
                let (Some(a), Some(b), Some(c), Some(d)) = (
                    v3(p.get("start")),
                    v3(p.get("end")),
                    v3(sample.get("start")),
                    v3(sample.get("end")),
                ) else {
                    return false;
                };
                (near(a, c) && near(b, d)) || (near(a, d) && near(b, c))
            });
            let faces = partial
                .and_then(|p| p.get("faces"))
                .and_then(Value::as_array)
                .filter(|f| f.len() == 2 && f.first() != f.get(1))
                .is_some_and(|f| {
                    sample
                        .get("faces")
                        .and_then(Value::as_array)
                        .is_some_and(|g| g.len() == 2 && f.iter().all(|id| g.contains(id)))
                });
            if identity {
                exact.push(sample.clone());
            } else if ends || faces {
                // Count candidates before testing completeness: an unsupported second
                // carrier is still an ambiguity, never permission to choose the first.
                candidates.push(sample.clone());
            }
        }
    }
    let candidates = if exact.is_empty() { candidates } else { exact };
    let [sample] = candidates.as_slice() else {
        return None;
    };
    if partial.is_some_and(|partial| !sample_agrees(partial, sample)) {
        return None;
    }
    let mut sample = sample.clone();
    sample.as_object_mut()?.insert("edge".into(), edge.clone());
    Some(sample)
}

/// Input edges selected in the blend's own feature input topology, with their midpoints.
pub(super) fn historical(
    feature: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<(Vec<Input>, Vec<V3>), String> {
    let state_id = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .ok_or("its input topology is not resolved")?;
    let states = ctx.arena("feature_input_topologies");
    if states.len() > 10_000 {
        return Err("its input topology exceeds the blend resolution limit".to_owned());
    }
    let mut states = states
        .iter()
        .filter(|state| state.get("id").and_then(Value::as_str) == Some(state_id));
    let state = states.next().ok_or("its input topology is missing")?;
    if states.next().is_some() || state.get("input_of") != feature.get("id") {
        return Err("its input topology does not uniquely belong to this feature".to_owned());
    }
    stored_inputs(feature, selection, &ctx.whole(state), ctx)
}

fn stored_inputs(
    feature: &Value,
    selection: &Value,
    state: &Value,
    ctx: &Context,
) -> Result<(Vec<Input>, Vec<V3>), String> {
    let ids = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty() && ids.len() <= LIMIT)
        .ok_or("its input edge selection is empty or exceeds the blend limit")?;
    let members = state
        .get("edges")
        .and_then(Value::as_array)
        .ok_or("its input edges are missing")?;
    let geometry = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if members.len() > 10_000 || geometry.len() > 10_000 {
        return Err("its input topology exceeds the blend resolution limit".to_owned());
    }
    // An input edge id names no body. Ownership is known only when the input topology
    // holds a single body and that body is a unique earlier named one.
    let owner = state
        .get("bodies")
        .and_then(Value::as_array)
        .filter(|bodies| bodies.len() == 1)
        .and_then(|bodies| bodies.first())
        .and_then(Value::as_str)
        .and_then(|body| ctx.named_bodies.iter().find(|(known, _)| known == body))
        .map(|(_, name)| name)
        .filter(|name| ctx.named_bodies.iter().filter(|(_, n)| n == *name).count() == 1)
        .cloned();
    let slack = ctx.stored_slack();
    let mut inputs = Vec::new();
    let mut points = Vec::new();
    for edge in ids {
        if !edge.is_string() || members.iter().filter(|member| *member == edge).count() != 1 {
            return Err(
                "its selected edge is not a unique member of its input topology".to_owned(),
            );
        }
        let mut samples = geometry
            .iter()
            .filter(|sample| sample.get("edge") == Some(edge));
        let stored = samples.next();
        if samples.next().is_some() {
            return Err("its selected input edge has repeated geometry".to_owned());
        }
        let recovered;
        let sample = if stored.is_some_and(|s| {
            ["interior", "start", "end", "tangent"]
                .iter()
                .all(|key| v3(s.get(*key)).is_some())
        }) {
            stored.ok_or("its selected input edge has no geometry")?
        } else {
            recovered = if selection.get("kind").and_then(Value::as_str) == Some("historical") {
                recover_sample(feature, state, edge, stored, ctx)
            } else {
                None
            };
            recovered
                .as_ref()
                .or(stored)
                .ok_or(if geometry.is_empty() {
                    "its input edge geometry is missing"
                } else {
                    "its selected input edge has no geometry"
                })?
        };
        let point = v3(sample.get("interior")).ok_or("its input edge midpoint is missing")?;
        let ends = (
            v3(sample.get("start")).ok_or("its input edge start is missing")?,
            v3(sample.get("end")).ok_or("its input edge end is missing")?,
        );
        let tangent = v3(sample.get("tangent"))
            .and_then(unit)
            .ok_or("its input edge tangent is missing")?;
        if near(point, ends.0) || near(point, ends.1) {
            return Err(INPUT_SOURCE.to_owned());
        }
        if near(ends.0, ends.1)
            && selection.get("kind").and_then(Value::as_str) == Some("historical_edges")
        {
            return Err("sweep paths on closed or ambiguous input edge chains need a proven start and traversal direction, which is not supported yet".to_owned());
        }
        let input = if near(ends.0, ends.1) {
            if !crate::VersionGate::ClosedCircleBlend.supported(ctx.target_version) {
                return Err(
                    "blends on closed input circles need SolidCraft 0.44 patch 1 or newer"
                        .to_owned(),
                );
            }
            // History input ids never address the geometry edge arena: the carrier is
            // the one the input topology stores beside the edge's samples.
            if sample.pointer("/carrier/curve").is_none() {
                return Err("its closed input edge has no resolved historical curve carrier, which is not supported yet".to_owned());
            }
            let circle = Circle::stored(sample, ends.0, point, tangent).ok_or(
                "blends on closed input curves other than proven circles are not supported yet",
            )?;
            Input {
                point,
                ends,
                tangent,
                length: std::f64::consts::TAU * circle.radius,
                straight: false,
                circle: Some((circle, owner.clone())),
                slack,
                curve: None,
            }
        } else if on_segment(point, ends) && parallel(sub(ends.1, ends.0), tangent) {
            Input {
                point,
                ends,
                tangent,
                length: distance(ends.0, ends.1),
                straight: true,
                circle: None,
                slack,
                curve: None,
            }
        } else if let Some(length) =
            arc_length(point, ends, tangent).filter(|_| !on_segment(point, ends))
        {
            Input {
                point,
                ends,
                tangent,
                length,
                straight: false,
                circle: None,
                slack,
                curve: None,
            }
        } else if let Some(curve) = curve::read(sample, point, ends) {
            // Only what neither proof above takes is read by its carrier.
            Input {
                point,
                ends,
                tangent,
                length: curve.length(),
                straight: false,
                circle: None,
                slack,
                curve: Some(curve),
            }
        } else if on_segment(point, ends) {
            return Err(INPUT_SOURCE.to_owned());
        } else {
            return Err(
                "blends on curved input edges other than circular arcs, ellipses and splines are not supported yet"
                    .to_owned(),
            );
        };
        // A curved edge's faces are proven square on SolidCraft's replay ([`prove`]).
        inputs.push(input);
        points.push(point);
    }
    Ok((inputs, points))
}

/// Establish one open traversal in source order. Carriers may run against traversal;
/// closed chains and multiple successful starts need a source traversal we cannot save yet.
pub(super) fn connected(inputs: &[Input]) -> Result<(), String> {
    const TRAVERSAL: &str = "sweep paths on closed or ambiguous input edge chains need a proven start and traversal direction, which is not supported yet";
    let Some(first) = inputs.first() else {
        return Err(
            "its selected input edges do not form a connected path in source order".to_owned(),
        );
    };
    if inputs.iter().any(Input::is_closed) {
        return Err(TRAVERSAL.to_owned());
    }
    if inputs.len() == 1 {
        return Ok(());
    }
    let mut starts = 0usize;
    let mut closed = false;
    for (start, mut at) in [(first.ends.0, first.ends.1), (first.ends.1, first.ends.0)] {
        let mut visited = vec![start, at];
        let mut success = true;
        for input in inputs.iter().skip(1) {
            at = if near(at, input.ends.0) && !near(at, input.ends.1) {
                input.ends.1
            } else if near(at, input.ends.1) && !near(at, input.ends.0) {
                input.ends.0
            } else {
                success = false;
                break;
            };
            closed |= visited.iter().any(|point| near(at, *point));
            visited.push(at);
        }
        if success {
            starts = starts.saturating_add(1);
        }
    }
    if closed || starts > 1 {
        Err(TRAVERSAL.to_owned())
    } else if starts == 1 {
        Ok(())
    } else {
        Err("its selected input edges do not form a connected path in source order".to_owned())
    }
}

/// A source face family with a proven producer in the emitted timeline.
#[derive(Clone, Debug)]
pub(super) struct NamedFace {
    name: String,
    family: bool,
}

impl NamedFace {
    fn matches(&self, name: &str) -> bool {
        if self.family {
            name.starts_with(&self.name)
        } else {
            name == self.name
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct NamedEdge {
    faces: [NamedFace; 2],
    ends: Vec<NamedFace>,
    indexed: bool,
}

const GENERATED_FACE: &str =
    "its blend face is not generated by a replayed feature with a supported face role yet";
const NO_SHARED_EDGE: &str =
    "its blend selection has no edge between the two generated faces on the input body";
const MANY_SHARED_EDGES: &str = "its blend selection is ambiguous: more than one edge joins the generated faces and its source discriminator cannot disambiguate them yet";

fn named_face(value: &Value, ctx: &Context) -> Result<NamedFace, String> {
    if value.get("kind").and_then(Value::as_str) != Some("generated") {
        return Err(GENERATED_FACE.to_owned());
    }
    let value = value.get("value").ok_or(GENERATED_FACE)?;
    if value.get("kind").and_then(Value::as_str) != Some("face")
        || value.get("index").is_some_and(|v| !v.is_null())
    {
        return Err("its generated blend face has a source generator or index whose replay correspondence is not supported yet".to_owned());
    }
    let producer = value
        .get("feature")
        .and_then(Value::as_str)
        .ok_or(GENERATED_FACE)?;
    let output = ctx.feature_ids.get(producer).ok_or(GENERATED_FACE)?;
    let feature = ctx
        .arena("features")
        .iter()
        .find(|f| f.get("id").and_then(Value::as_str) == Some(producer))
        .ok_or(GENERATED_FACE)?;
    if super::operation_kind(feature) != Some("extrude") {
        return Err("its generated blend face producer is not an extrusion; face provenance for that feature is not supported yet".to_owned());
    }
    let (_, sketch, _, _) = sweep(feature, ctx)?;
    // These are the cap and wall names assigned by SolidCraft's extrusion
    // builder. A side role without a generator denotes the whole wall family;
    // only unique adjacency can choose a member of that family.
    let (suffix, family) = match value.pointer("/role/kind").and_then(Value::as_str) {
        Some("start") => ("bottom", false),
        Some("end") => ("top", false),
        Some("side") => ("side:", true),
        _ => {
            return Err(
                "its generated blend face role has no replay face correspondence yet".to_owned(),
            )
        }
    };
    if let Some(generator) = value.get("generator").filter(|v| !v.is_null()) {
        if !family || generator.get("kind").and_then(Value::as_str) != Some("sketch_entity") {
            return Err("its generated blend face has a generator whose replay correspondence is not supported yet".to_owned());
        }
        let entity = generator
            .get("value")
            .and_then(Value::as_str)
            .ok_or(GENERATED_FACE)?;
        let curve = sketch.curve(entity).ok_or(GENERATED_FACE)?;
        if !curve.pieces.is_empty() {
            return Err("its generated blend face comes from a split sketch curve, whose face correspondence is not supported yet".to_owned());
        }
        return Ok(NamedFace {
            name: format!("F{output}:side:{}", curve.id),
            family: false,
        });
    }
    Ok(NamedFace {
        name: format!("F{output}:{suffix}"),
        family,
    })
}

fn named_edges(selection: &Value, ctx: &Context) -> Result<Vec<NamedEdge>, String> {
    if ctx.target_version < crate::SolidCraftVersion::V0_60_0 {
        return Err("blend edges named by generated faces need SolidCraft 0.60.0 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    let rows = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty() && rows.len() <= LIMIT)
        .ok_or("its generated-face edge selection is empty or exceeds the blend limit")?;
    rows.iter()
        .map(|row| {
            let faces = row
                .get("faces")
                .and_then(Value::as_array)
                .filter(|faces| faces.len() == 2)
                .ok_or("its bounded blend edge does not name exactly two faces")?;
            let first = named_face(faces.first().ok_or(GENERATED_FACE)?, ctx)?;
            let second = named_face(faces.get(1).ok_or(GENERATED_FACE)?, ctx)?;
            let ends = row
                .get("ends")
                .and_then(Value::as_array)
                .filter(|ends| ends.len() <= 2)
                .ok_or("its bounded blend edge end faces are missing or exceed the limit")?;
            Ok(NamedEdge {
                faces: [first, second],
                ends: ends
                    .iter()
                    .map(|face| named_face(face, ctx))
                    .collect::<Result<_, _>>()?,
                indexed: row.get("index").is_some_and(|value| !value.is_null()),
            })
        })
        .collect()
}

// SolidCraft numbers repeated edge names after the adjacent face pair. The
// suffix identifies a replay occurrence, not the source's Bounded index.
fn named_edge_faces<'a>(
    edge: &ReplayedEdge,
    faces: &'a [ReplayedFace],
) -> Option<[&'a ReplayedFace; 2]> {
    if let Some(pair) = edge_faces(edge, faces) {
        return Some(pair);
    }
    let (name, occurrence) = edge.name.rsplit_once('#')?;
    if occurrence.is_empty()
        || occurrence.len() > 10
        || !occurrence.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let mut unnumbered = edge.clone();
    unnumbered.name = name.to_owned();
    edge_faces(&unnumbered, faces)
}

fn prove_named(
    rows: &[NamedEdge],
    bodies: &ReplayedBodies,
    faces: &[Vec<ReplayedFace>],
) -> Result<Vec<Selection>, String> {
    let mut chosen = BTreeSet::new();
    let mut selections: Vec<Selection> = Vec::new();
    for row in rows {
        for query in row.faces.iter().chain(&row.ends) {
            if !faces.iter().flatten().any(|face| query.matches(&face.name)) {
                return Err(
                    "its generated blend face is missing from the replayed input body".to_owned(),
                );
            }
        }
        let mut candidates = Vec::new();
        for (b, (_, edges)) in bodies.iter().enumerate() {
            let body_faces: &[ReplayedFace] = faces.get(b).map_or(&[], Vec::as_slice);
            for (e, edge) in edges.iter().enumerate() {
                let Some([a, z]) = named_edge_faces(edge, body_faces) else {
                    continue;
                };
                let [first, second] = &row.faces;
                if !((first.matches(&a.name) && second.matches(&z.name))
                    || (first.matches(&z.name) && second.matches(&a.name)))
                {
                    continue;
                }
                // End faces must actually meet a vertex of this edge. An
                // incident edge supplies the topological face identity there.
                let at_end = |query: &NamedFace, point: V3| {
                    edges.iter().any(|neighbor| {
                        (near(point, neighbor.start) || near(point, neighbor.end))
                            && named_edge_faces(neighbor, body_faces).is_some_and(|pair| {
                                pair.iter().any(|face| query.matches(&face.name))
                            })
                    })
                };
                let fits_ends = match row.ends.as_slice() {
                    [] => true,
                    [end] => at_end(end, edge.start) || at_end(end, edge.end),
                    [first, second] => {
                        (at_end(first, edge.start) && at_end(second, edge.end))
                            || (at_end(second, edge.start) && at_end(first, edge.end))
                    }
                    _ => false,
                };
                if !fits_ends {
                    continue;
                }
                candidates.push((b, e));
                if candidates.len() > LIMIT {
                    return Err(MANY_SHARED_EDGES.to_owned());
                }
            }
        }
        let (b, e) = match candidates.as_slice() {
            [] => return Err(NO_SHARED_EDGE.to_owned()),
            [one] => *one,
            _ if row.indexed => {
                return Err(format!(
                    "{MANY_SHARED_EDGES}; source indexes are not replay edge indexes"
                ))
            }
            _ => return Err(MANY_SHARED_EDGES.to_owned()),
        };
        if !chosen.insert((b, e)) {
            return Err("its input edge selection repeats a rebuilt edge".to_owned());
        }
        let (body, edges) = bodies.get(b).ok_or(NO_SHARED_EDGE)?;
        let edge = edges.get(e).ok_or(NO_SHARED_EDGE)?;
        if !select_midpoint(&mut selections, body, edge, edges) {
            return Err(
                "its resolved generated-face edge has an ambiguous replay selection point"
                    .to_owned(),
            );
        }
    }
    Ok(selections)
}

/// Add `edge`'s midpoint to its body's selection. False when another edge of the body passes
/// through that point too, so it picks neither.
fn select_midpoint(
    selections: &mut Vec<Selection>,
    body: &str,
    edge: &ReplayedEdge,
    edges: &[ReplayedEdge],
) -> bool {
    let hits = edges
        .iter()
        .filter(|other| {
            if straight(other) {
                on_segment(edge.mid, (other.start, other.end))
            } else {
                near(edge.mid, other.mid)
            }
        })
        .count();
    if hits != 1 {
        return false;
    }
    if let Some(selection) = selections.iter_mut().find(|s| s.body == body) {
        selection.points.push(edge.mid);
    } else {
        selections.push(Selection {
            body: body.to_owned(),
            points: vec![edge.mid],
        });
    }
    true
}

const CARRIER: &str = "its edge witness carrier is incomplete";

/// Samples of each polynomial piece of a spline witness. The chords then stand within the edge
/// position tolerance of the curve for the edges a part holds.
const SPLINE_SAMPLES: usize = 16384;

/// The point halfway along a polyline by length, and its length.
fn halfway(points: &[V3]) -> Option<(V3, f64)> {
    let chords = || points.iter().zip(points.iter().skip(1));
    let total: f64 = chords().map(|(&a, &b)| distance(a, b)).sum();
    let mut left = total / 2.0;
    for (&a, &b) in chords() {
        let chord = distance(a, b);
        if chord >= left && chord > 0.0 {
            return Some((add(a, scale(sub(b, a), left / chord)), total));
        }
        left -= chord;
    }
    None
}

/// The straight edge or curve an edge pick's witness states, in model coordinates.
#[derive(Clone, Debug)]
pub(super) enum Carrier {
    Segment {
        start: V3,
        end: V3,
    },
    Line {
        origin: V3,
        direction: V3,
    },
    Circle {
        circle: CutCircle,
        /// An arc's ends, which choose between several rebuilt edges on the circle.
        ends: Option<Segment>,
    },
    /// An open spline, sampled from its first end to its last.
    Spline {
        points: Vec<V3>,
    },
    /// The source names the edge and gives no geometry for it, so no rebuilt edge is chosen.
    Unread,
}

impl Carrier {
    /// The line or circle a witness states.
    pub(super) fn read(curve: &Value) -> Result<Self, String> {
        let point = |key: &str| v3(curve.get(key)).ok_or(CARRIER);
        match curve.get("kind").and_then(Value::as_str) {
            Some("line") => Ok(Self::Line {
                origin: point("origin")?,
                direction: unit(point("direction")?).ok_or(CARRIER)?,
            }),
            Some("circle") => Ok(Self::Circle {
                circle: CutCircle {
                    centre: point("center")?,
                    axis: unit(point("axis")?).ok_or(CARRIER)?,
                    radius: number(curve.get("radius"))
                        .filter(|radius| *radius > TOLERANCE)
                        .ok_or(CARRIER)?,
                },
                ends: None,
            }),
            _ => Err(CARRIER.to_owned()),
        }
    }

    /// Whether the whole rebuilt `edge` lies on this carrier.
    pub(super) fn holds(&self, edge: &ReplayedEdge) -> bool {
        match *self {
            Self::Segment { start, end } => {
                straight(edge)
                    && ((near(start, edge.start) && near(end, edge.end))
                        || (near(start, edge.end) && near(end, edge.start)))
            }
            Self::Line { origin, direction } => {
                straight(edge)
                    && [edge.start, edge.end].into_iter().all(|point| {
                        let along = scale(direction, dot(sub(point, origin), direction));
                        near(point, add(origin, along))
                    })
            }
            Self::Circle { circle, .. } => {
                let measured = edge.circle.as_ref().map(|found| {
                    near(found.center, circle.centre)
                        && same_length(found.radius, circle.radius)
                        && parallel(found.axis, circle.axis)
                });
                // Two ends and a midpoint fix an open arc's circle. A closed edge gives only
                // two distinct points, so it needs its own measured carrier.
                !straight(edge)
                    && measured.unwrap_or(!closed(edge))
                    && [edge.start, edge.mid, edge.end].into_iter().all(|point| {
                        dot(sub(point, circle.centre), circle.axis).abs() <= TOLERANCE
                            && (distance(point, circle.centre) - circle.radius).abs() <= TOLERANCE
                    })
            }
            Self::Spline { ref points } => {
                let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
                    return false;
                };
                same((first, last), (edge.start, edge.end))
                    && halfway(points).is_some_and(|(middle, total)| {
                        near(edge.mid, middle) && same_length(edge.length, total)
                    })
            }
            Self::Unread => false,
        }
    }

    /// The whole edge an open spline witness states. Its two ends, the point halfway along it
    /// and its length must all be a rebuilt edge's, so a part of the spline proves nothing.
    fn spline(curve: &Value) -> Result<Self, String> {
        let (_, points) = spatial::nurbs(Some(curve), Some(SPLINE_SAMPLES)).map_err(|_| CARRIER)?;
        match (points.first(), points.last()) {
            (Some(&first), Some(&last)) if !near(first, last) => Ok(Self::Spline { points }),
            _ => Err(CARRIER.to_owned()),
        }
    }

    /// Whether `edge` has the ends this arc states, in either order.
    fn ends_at(&self, edge: &ReplayedEdge) -> bool {
        matches!(*self, Self::Circle { ends: Some(ends), .. } if same(ends, (edge.start, edge.end)))
    }
}

fn carrier_edges(selection: &Value, ctx: &Context) -> Result<Vec<Carrier>, String> {
    let rows = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty() && rows.len() <= LIMIT)
        .ok_or("its witness-carrier edge selection is empty or exceeds the blend limit")?;
    rows.iter()
        .map(|row| {
            if let Some(producer) = row.get("feature").and_then(Value::as_str) {
                if !ctx.feature_ids.contains_key(producer) {
                    return Err(
                        "the feature that generated its edge is not replayed before it".to_owned(),
                    );
                }
            }
            if row.get("unread").and_then(Value::as_bool) == Some(true) {
                return Ok(Carrier::Unread);
            }
            if let Some(segment) = row.get("segment") {
                let start = v3(segment.get("start")).ok_or(CARRIER)?;
                let end = v3(segment.get("end")).ok_or(CARRIER)?;
                if near(start, end) {
                    return Err(CARRIER.to_owned());
                }
                return Ok(Carrier::Segment { start, end });
            }
            let curve = row.get("curve").unwrap_or(&Value::Null);
            if curve.get("kind").and_then(Value::as_str) == Some("nurbs") {
                return Carrier::spline(curve);
            }
            let mut carrier = Carrier::read(curve)?;
            if let (Carrier::Circle { ends, .. }, Some(stated)) = (&mut carrier, row.get("ends")) {
                *ends = Some((
                    v3(stated.get(0)).ok_or(CARRIER)?,
                    v3(stated.get(1)).ok_or(CARRIER)?,
                ));
            }
            Ok(carrier)
        })
        .collect()
}

/// The pieces of a witness segment that the rebuilt body holds split in two or more edges. A
/// segment that is only part of a longer edge selects nothing: a blend there would run on past
/// the source's edge.
fn split_segment(
    carrier: &Carrier,
    bodies: &ReplayedBodies,
) -> Result<Vec<(usize, usize)>, String> {
    const NONE: &str = "no rebuilt edge lies on its edge witness carrier";
    let Carrier::Segment { start, end } = *carrier else {
        return Err(NONE.to_owned());
    };
    let length = distance(start, end);
    let tangent = unit(sub(end, start)).ok_or(CARRIER)?;
    let source = Straight {
        ends: (start, end),
        point: scale(add(start, end), 0.5),
        tangent,
        length,
    };
    if let Some(chain) = partition(&source, bodies)? {
        return Ok(chain);
    }
    let longer = bodies.iter().flat_map(|(_, edges)| edges).any(|edge| {
        straight(edge)
            && on_segment(start, (edge.start, edge.end))
            && on_segment(end, (edge.start, edge.end))
    });
    Err(if longer {
        "its edge witness is only part of a rebuilt edge, which is not supported yet".to_owned()
    } else {
        NONE.to_owned()
    })
}

/// Each witness carrier must hold exactly one edge of the rebuilt input body, except a segment
/// that the body holds in several pieces ([`split_segment`]). Where an arc's
/// circle holds several, its ends must pick one of them. An unread pick chooses nothing here:
/// [`super::prove_blends`] keeps such a blend only when the whole rebuilt part matches.
fn prove_carriers(carriers: &[Carrier], bodies: &ReplayedBodies) -> Result<Vec<Selection>, String> {
    let mut chosen = BTreeSet::new();
    let mut selections = Vec::new();
    for carrier in carriers {
        if matches!(carrier, Carrier::Unread) {
            continue;
        }
        let mut on: Vec<_> = bodies
            .iter()
            .enumerate()
            .flat_map(|(b, (body, edges))| {
                edges
                    .iter()
                    .enumerate()
                    .filter(|(_, edge)| carrier.holds(edge))
                    .map(move |(e, edge)| (b, e, body, edge, edges))
            })
            .collect();
        if on.len() > 1 && on.iter().any(|(_, _, _, edge, _)| carrier.ends_at(edge)) {
            on.retain(|(_, _, _, edge, _)| carrier.ends_at(edge));
        }
        let mut on = on.into_iter();
        let found = match (on.next(), on.next()) {
            (Some((b, e, ..)), None) => vec![(b, e)],
            (Some(_), Some(_)) => {
                return Err(
                    "more than one rebuilt edge lies on its edge witness carrier".to_owned(),
                )
            }
            (None, _) => split_segment(carrier, bodies)?,
        };
        for (b, e) in found {
            let (body, edges) = bodies.get(b).ok_or(INPUT)?;
            let edge = edges.get(e).ok_or(INPUT)?;
            if !chosen.insert((b, e)) {
                return Err("its input edge selection repeats a rebuilt edge".to_owned());
            }
            if !select_midpoint(&mut selections, body, edge, edges) {
                return Err(
                    "its witness-carrier edge has an ambiguous replay selection point".to_owned(),
                );
            }
        }
    }
    Ok(selections)
}

/// Edges an extrusion or a sheet-metal base flange generated from its sketch, as cadmpeg names
/// them by the sketch entity and its role: a sketch point's side edge (role 18), or a sketch
/// line where the sweep starts (role 2) or ends (role 10). Each is a straight edge, proven on
/// SolidCraft's rebuilt body like any input edge.
fn generated(selection: &Value, ctx: &Context) -> Result<(Vec<Input>, Vec<V3>), String> {
    const GENERATED: &str = "its generated edge reference is malformed";
    let edges = selection
        .pointer("/value/edges")
        .and_then(Value::as_array)
        .filter(|edges| !edges.is_empty() && edges.len() <= LIMIT)
        .ok_or("its generated edge selection is empty or exceeds the blend limit")?;
    let mut inputs = Vec::new();
    let mut points = Vec::new();
    for edge in edges {
        let producer = edge
            .get("feature")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or(GENERATED)?;
        let local = edge
            .get("local_id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or(GENERATED)?;
        // CADIR identities are opaque, nonblank references. Only this resolved
        // sketch-entity form supplies enough geometry to reconstruct an edge.
        let (entity, role) = local
            .split_once(":sketch-entity:")
            .and_then(|(_, rest)| rest.rsplit_once(":role:"))
            .filter(|(entity, role)| !entity.is_empty() && !role.is_empty())
            .ok_or("its generated edge identity has no resolved source geometry, which is not supported yet")?;
        let definition = ctx
            .arena("features")
            .iter()
            .find(|feature| feature.get("id").and_then(Value::as_str) == Some(producer))
            .ok_or("the feature that generated its edge is missing")?;
        let (sketch, mapped, direction, depth) = sweep(definition, ctx)?;
        let geometry = ctx
            .arena("sketch_entities")
            .iter()
            .find(|row| {
                row.get("id").and_then(Value::as_str) == Some(entity)
                    && row.get("sketch").and_then(Value::as_str) == Some(sketch)
            })
            .and_then(|row| row.get("geometry"))
            .ok_or("the sketch entity its edge was generated from is missing")?;
        let at = |key: &str| -> Option<V3> {
            let position = geometry.get(key)?;
            Some(mapped.world([number(position.get("u"))?, number(position.get("v"))?]))
        };
        let travel = scale(direction, depth);
        let ends = match (role, geometry.get("kind").and_then(Value::as_str)) {
            ("18", Some("point")) => {
                let from = at("position").ok_or(GENERATED)?;
                (from, add(from, travel))
            }
            ("2" | "10", Some("line")) => {
                let offset = if role == "10" { travel } else { [0.0; 3] };
                (
                    add(at("start").ok_or(GENERATED)?, offset),
                    add(at("end").ok_or(GENERATED)?, offset),
                )
            }
            _ => return Err("this kind of generated edge is not mapped yet".to_owned()),
        };
        if near(ends.0, ends.1) {
            return Err("its generated edge has no length".to_owned());
        }
        let point = scale(add(ends.0, ends.1), 0.5);
        let tangent = unit(sub(ends.1, ends.0)).ok_or(GENERATED)?;
        inputs.push(Input {
            point,
            ends,
            tangent,
            length: distance(ends.0, ends.1),
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        });
        points.push(point);
    }
    Ok((inputs, points))
}

/// The sketch a generating feature sweeps, with its mapping, and the direction and length of
/// the sweep from the sketch plane: an extrusion's one-sided blind depth, or a base flange's
/// thickness on the side it is drawn.
fn sweep<'a>(
    feature: &'a Value,
    ctx: &'a Context,
) -> Result<(&'a str, &'a Mapped, V3, f64), String> {
    const GENERATED: &str = "its generated edge reference is malformed";
    let kind = super::operation_kind(feature);
    let definition = super::operation(feature);
    if !matches!(kind, Some("extrude" | "sheet_metal_base_flange")) {
        return Err(
            "its edge was generated by a feature other than an extrusion or a base flange, which is not supported yet"
                .to_owned(),
        );
    }
    let sketch = definition
        .get("profile")
        .map(super::profile::planar)
        .and_then(|reference| reference.pointer("/value/sketch"))
        .and_then(Value::as_str)
        .ok_or(GENERATED)?;
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("the sketch its edge was generated from is not an earlier mapped sketch")?;
    if kind == Some("sheet_metal_base_flange") {
        let thickness = number(definition.get("thickness"))
            .filter(|t| t.is_finite() && *t > 0.0)
            .ok_or("its edge's base flange has no thickness")?;
        let normal = match definition.get("side").and_then(Value::as_str) {
            None | Some("forward") => mapped.normal,
            Some("reverse") => scale(mapped.normal, -1.0),
            Some(_) => {
                return Err(
                    "its edge's base flange is thick on both sides of its sketch, which is not supported yet"
                        .to_owned(),
                )
            }
        };
        let direction = unit(normal).ok_or("its edge's base flange direction is not resolved")?;
        return Ok((sketch, mapped, direction, thickness));
    }
    if definition.pointer("/start/kind").and_then(Value::as_str) != Some("profile_plane") {
        return Err(
            "its edge's extrusion starts away from its sketch, which is not supported yet"
                .to_owned(),
        );
    }
    let side = definition
        .pointer("/extent/side")
        .filter(|_| definition.pointer("/extent/kind").and_then(Value::as_str) == Some("one_sided"))
        .and_then(Value::as_object)
        .filter(|side| side.keys().all(|key| key == "termination"))
        .ok_or("its edge's extrusion is not one-sided, which is not supported yet")?;
    let depth = side
        .get("termination")
        .filter(|end| end.get("kind").and_then(Value::as_str) == Some("blind"))
        .and_then(|end| number(end.get("length")))
        .filter(|depth| depth.is_finite() && *depth > 0.0)
        .ok_or("its edge's extrusion has no blind depth")?;
    let direction = match definition
        .pointer("/direction/kind")
        .and_then(Value::as_str)
    {
        Some("profile_normal") => Some(mapped.normal),
        Some("explicit") => definition
            .pointer("/direction/vector")
            .and_then(|vector| v3(Some(vector))),
        _ => None,
    }
    .and_then(unit)
    .ok_or("its edge's extrusion direction is not resolved")?;
    Ok((sketch, mapped, direction, depth))
}

/// One independent body's selection, in order of first appearance in the input edges.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Selection {
    pub(crate) body: String,
    pub(crate) points: Vec<V3>,
}

/// Attach the source timeline checkpoint, not a guessed root cause. The measured
/// distance is from an input pick to a rebuilt edge, not a whole-body deviation.
pub(super) fn at_rebuilt_feature(reason: String, feature: Option<usize>) -> String {
    let Some(feature) = feature else {
        return reason;
    };
    let suffix = "so the body SolidCraft rebuilds before it differs from the source there";
    if reason.ends_with(suffix) {
        return format!("{}so the body rebuilt through source feature {feature} differs from the source there; check this feature and its predecessors", reason.trim_end_matches(suffix));
    }
    reason
}

/// Match open edges against the rebuilt history and closed circles within their source body.
/// Unequal chamfer face order is settled separately by `cuts`.
pub(crate) fn prove(
    pending: &Pending,
    bodies: &ReplayedBodies,
    faces: &[Vec<ReplayedFace>],
) -> Result<Vec<Selection>, String> {
    if let Some(Err(why)) = pending.unequal.as_ref().and_then(|u| u.binding.as_ref()) {
        return Err(why.clone());
    }
    // The faces a 45-degree chamfer's edges may be proven square from.
    let square_faces = |b: usize| -> &[ReplayedFace] {
        if pending.square_faces {
            faces.get(b).map_or(&[], Vec::as_slice)
        } else {
            &[]
        }
    };
    if !pending.named_edges.is_empty() || !pending.carriers.is_empty() {
        let selections = if pending.named_edges.is_empty() {
            prove_carriers(&pending.carriers, bodies)?
        } else {
            prove_named(&pending.named_edges, bodies, faces)?
        };
        if pending.square_only() {
            for (b, input, edge, edges) in picked(&selections, bodies)? {
                if !square(&input, edge, edges, square_faces(b)) {
                    return Err(unsquare(pending, &input, edge, edges));
                }
            }
        }
        return Ok(selections);
    }
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    let mut picks = Vec::new();
    for input in &pending.edges {
        if chosen.len() >= LIMIT {
            return Err("its rebuilt edge path exceeds the blend limit".to_owned());
        }
        if near(input.ends.0, input.ends.1) {
            let (circle, body) = input.circle.as_ref().ok_or(INPUT_SOURCE)?;
            for (b, e, point) in circle.prove(bodies, body.as_deref())? {
                if chosen.len() >= LIMIT {
                    return Err("its rebuilt edge path exceeds the blend limit".to_owned());
                }
                if chosen.contains(&(b, e)) {
                    return Err("its input edge selection repeats a rebuilt edge".to_owned());
                }
                if pending.square_only() || pending.unequal.is_some() {
                    let edge = bodies
                        .get(b)
                        .and_then(|(_, edges)| edges.get(e))
                        .ok_or(INPUT)?;
                    if circle_sides(
                        CutCircle::from(circle),
                        input.point,
                        edge,
                        faces.get(b).map_or(&[], Vec::as_slice),
                    )
                    .is_none()
                    {
                        return Err(if pending.unequal.is_some() {
                            RING_SIDES.to_owned()
                        } else {
                            pending.not_square().to_owned()
                        });
                    }
                }
                chosen.push((b, e));
                picks.push(point);
            }
            continue;
        }
        if let Some(curve) = &input.curve {
            let (b, e) = curve::select(input, curve, bodies)?;
            let edges = &bodies.get(b).ok_or(INPUT)?.1;
            let edge = edges.get(e).ok_or(INPUT)?;
            if chosen.len() >= LIMIT || chosen.contains(&(b, e)) {
                return Err("its input edge selection repeats a rebuilt edge".to_owned());
            }
            if pending.square_only() && !square(input, edge, edges, square_faces(b)) {
                return Err(unsquare(pending, input, edge, edges));
            }
            chosen.push((b, e));
            picks.push(input.point);
            continue;
        }
        if input.straight && !pending.path && !pending.trimmed && pending.unequal.is_none() {
            if let Some(chain) = straight_chain(input, bodies)? {
                for (b, e) in chain {
                    let edges = &bodies.get(b).ok_or(INPUT)?.1;
                    let edge = edges.get(e).ok_or(INPUT)?;
                    if chosen.len() >= LIMIT || chosen.contains(&(b, e)) {
                        return Err(
                            "its rebuilt edge path exceeds the blend limit or repeats an edge"
                                .to_owned(),
                        );
                    }
                    if pending.square_only() && !square(input, edge, edges, square_faces(b)) {
                        return Err(unsquare(pending, input, edge, edges));
                    }
                    let hits = bodies
                        .iter()
                        .flat_map(|(_, edges)| edges)
                        .filter(|other| {
                            if straight(other) {
                                on_segment(edge.mid, (other.start, other.end))
                            } else {
                                near(edge.mid, other.mid)
                            }
                        })
                        .count();
                    if hits != 1 {
                        return Err(INPUT_MANY.to_owned());
                    }
                    chosen.push((b, e));
                    picks.push(edge.mid);
                }
                continue;
            }
        }
        if !input.straight && !pending.path && !pending.trimmed && pending.unequal.is_none() {
            if let Some(chain) = open_arc_chain(input, bodies)? {
                for (b, e) in chain {
                    let edges = &bodies.get(b).ok_or(INPUT)?.1;
                    let edge = edges.get(e).ok_or(INPUT)?;
                    if chosen.len() >= LIMIT || chosen.contains(&(b, e)) {
                        return Err(INPUT_MANY.to_owned());
                    }
                    if pending.square_only() && !square(input, edge, edges, square_faces(b)) {
                        return Err(unsquare(pending, input, edge, edges));
                    }
                    let hits = bodies
                        .iter()
                        .flat_map(|(_, edges)| edges)
                        .filter(|other| {
                            if straight(other) {
                                on_segment(edge.mid, (other.start, other.end))
                            } else {
                                near(edge.mid, other.mid)
                                    || measured_open_arc_point(edge.mid, other)
                            }
                        })
                        .count();
                    if hits != 1 {
                        return Err(INPUT_MANY.to_owned());
                    }
                    chosen.push((b, e));
                    picks.push(edge.mid);
                }
                continue;
            }
        }
        let mut on = Vec::new();
        for (b, (_, edges)) in bodies.iter().enumerate() {
            for (e, edge) in edges.iter().enumerate() {
                let hit = if straight(edge) {
                    on_segment(input.point, (edge.start, edge.end))
                } else {
                    near(input.point, edge.mid) || measured_open_arc(input, edge)
                };
                if hit {
                    on.push((b, e));
                }
            }
        }
        let [(b, e)] = on.as_slice() else {
            return Err(match nearest(input.point, bodies) {
                _ if !on.is_empty() => INPUT_MANY.to_owned(),
                Some(far) if far > NEAR => format!(
                    "{INPUT_NONE}; the nearest rebuilt edge is {far:.1} mm away, so the body \
                     SolidCraft rebuilds before it differs from the source there"
                ),
                Some(far) => format!(
                    "{INPUT_NONE}; the nearest rebuilt edge is {far:.1e} mm away, outside the \
                     {TOLERANCE:e} mm tolerance"
                ),
                None => format!("{INPUT_NONE}; the rebuilt history has no edges"),
            });
        };
        let edges = bodies
            .get(*b)
            .map(|(_, edges)| edges.as_slice())
            .ok_or(INPUT)?;
        let edge = edges.get(*e).ok_or(INPUT)?;
        // A straight edge an earlier group shortened still runs along the input edge, inside it.
        let shortened = pending.trimmed
            && input.straight
            && straight(edge)
            && on_segment(edge.start, input.ends)
            && on_segment(edge.end, input.ends);
        if !shortened {
            if straight(edge) != input.straight {
                return Err(INPUT_KIND.to_owned());
            }
            let slack = if same(input.ends, (edge.start, edge.end)) {
                0.0
            } else if !pending.path && stored_ends_fit(input, edge) {
                input.slack
            } else {
                return Err(INPUT_ENDS.to_owned());
            };
            // A curved sweep path needs its exact measured arc; other edges use the rebuilt
            // length check, which allows a curve's displayed polyline.
            let fits = if pending.path && !input.straight {
                let measured = measured_arc_length(edge).ok_or(
                    "its curved input path edge has no proven rebuilt circular arc measurement yet",
                )?;
                same_length(measured, input.length)
            } else {
                rebuilt_length(edge, input, slack)
            };
            if !fits {
                return Err(INPUT_LENGTH.to_owned());
            }
        }
        if input.straight && !parallel(sub(edge.end, edge.start), input.tangent) {
            return Err(INPUT_TANGENT.to_owned());
        }
        // A 45-degree chamfer has equal setbacks only where its faces meet square, and an
        // offset-face chamfer has its distances along the faces only there.
        if pending.square_only() && !square(input, edge, edges, square_faces(*b)) {
            return Err(unsquare(pending, input, edge, edges));
        }
        if chosen.contains(&(*b, *e)) {
            return Err("its input edge selection repeats a rebuilt edge".to_owned());
        }
        chosen.push((*b, *e));
        picks.push(if measured_open_arc(input, edge) {
            edge.mid
        } else {
            input.point
        });
    }
    if chosen.is_empty() {
        return Err(INPUT.to_owned());
    }
    if pending.path
        && chosen
            .first()
            .is_some_and(|(body, _)| chosen.iter().any(|(other, _)| body != other))
    {
        return Err(
            "its input edge path crosses several rebuilt bodies, which is not supported yet"
                .to_owned(),
        );
    }
    if pending.curvature {
        for (b, e) in &chosen {
            let edges = &bodies.get(*b).ok_or(INPUT)?.1;
            let edge = edges.get(*e).ok_or(INPUT)?;
            if !curvature_geometry(edge, edges, faces.get(*b).map_or(&[], Vec::as_slice)) {
                return Err(G2_GEOMETRY.to_owned());
            }
        }
    }
    if pending.chain {
        variable::prove_whole(&chosen, bodies)?;
        picks.truncate(1);
        chosen.truncate(1);
    }
    let mut selections: Vec<Selection> = Vec::new();
    for ((body, _), point) in chosen.iter().zip(picks) {
        let name = bodies.get(*body).map(|(name, _)| name).ok_or(INPUT)?;
        if let Some(selection) = selections.iter_mut().find(|s| s.body == *name) {
            selection.points.push(point);
        } else {
            selections.push(Selection {
                body: name.clone(),
                points: vec![point],
            });
        }
    }
    Ok(selections)
}

type Picked<'a> = (usize, Input, &'a ReplayedEdge, &'a [ReplayedEdge]);

/// Each selected rebuilt edge: its body's index, the edge as an input edge, the edge itself and
/// its body's edges.
fn picked<'a>(
    selections: &[Selection],
    bodies: &'a ReplayedBodies,
) -> Result<Vec<Picked<'a>>, String> {
    let mut found = Vec::new();
    for selection in selections {
        let (index, edges) = bodies
            .iter()
            .enumerate()
            .find_map(|(index, (body, edges))| {
                (*body == selection.body).then_some((index, edges.as_slice()))
            })
            .ok_or(INPUT)?;
        for &point in &selection.points {
            let edge = edges.iter().find(|edge| edge.mid == point).ok_or(INPUT)?;
            let input = Input {
                point,
                ends: (edge.start, edge.end),
                tangent: unit(sub(edge.end, edge.start)).unwrap_or_default(),
                length: edge.length,
                straight: straight(edge),
                circle: None,
                slack: 0.0,
                curve: None,
            };
            found.push((index, input, edge, edges));
        }
    }
    Ok(found)
}

/// The input edges [`cuts`] works from: those the source stored, or, for edges picked by their
/// faces or a witness carrier, the rebuilt edges `selections` chose, which must be straight.
pub(super) fn cut_inputs(
    pending: &Pending,
    selections: &[Selection],
    bodies: &ReplayedBodies,
) -> Result<Vec<Input>, String> {
    if !pending.edges.is_empty() {
        return Ok(pending.edges.clone());
    }
    picked(selections, bodies)?
        .into_iter()
        .map(|(_, input, _, _)| {
            if input.straight {
                Ok(input)
            } else {
                Err(CURVED_PICK.to_owned())
            }
        })
        .collect()
}

/// A measured carrier can prove an arc even when its display samples use another parameter.
fn measured_open_arc(input: &Input, edge: &ReplayedEdge) -> bool {
    if input.straight || !same(input.ends, (edge.start, edge.end)) {
        return false;
    }
    let Some(carrier) = edge.circle.as_ref() else {
        return false;
    };
    let center = carrier.center;
    let Some(normal) = unit(carrier.axis) else {
        return false;
    };
    let Some(x) = unit(sub(input.ends.0, center)) else {
        return false;
    };
    let Some(y) = unit(cross(normal, x)) else {
        return false;
    };
    let circle = Circle {
        center,
        radius: carrier.radius,
        normal,
        x,
        y,
    };
    circle.interval(edge).is_some_and(|(start, end)| {
        circle.angle(input.point).is_some_and(|angle| {
            (angle - start).rem_euclid(std::f64::consts::TAU) <= end - start + ANGLE
        })
    }) && measured_arc_length(edge).is_some_and(|length| same_length(length, input.length))
}

/// Source result witnesses need containment, not unique selection. Missing
/// circular measurements cannot establish containment away from exact samples.
pub(super) fn result_sample_matches(point: V3, bodies: &ReplayedBodies) -> bool {
    bodies.iter().flat_map(|(_, edges)| edges).any(|edge| {
        if straight(edge) {
            on_segment_tolerant(point, (edge.start, edge.end))
        } else {
            near(point, edge.start)
                || near(point, edge.mid)
                || near(point, edge.end)
                || measured_open_arc_point(point, edge)
        }
    })
}

/// Test a pick against the measured circular span, including arcs with different samples.
fn measured_open_arc_point(point: V3, edge: &ReplayedEdge) -> bool {
    let Some(carrier) = edge.circle.as_ref() else {
        return false;
    };
    let Some(normal) = unit(carrier.axis) else {
        return false;
    };
    let Some(x) = unit(sub(edge.start, carrier.center)) else {
        return false;
    };
    let Some(y) = unit(cross(normal, x)) else {
        return false;
    };
    let circle = Circle {
        center: carrier.center,
        radius: carrier.radius,
        normal,
        x,
        y,
    };
    circle.interval(edge).is_some_and(|(start, end)| {
        circle.angle(point).is_some_and(|angle| {
            (angle - start).rem_euclid(std::f64::consts::TAU) <= end - start + ANGLE
        })
    })
}

/// Prove an open circular arc as a measured partition, using arc distance for gaps
/// and overlaps. This never extends the input to a longer rebuilt arc.
fn open_arc_chain(
    input: &Input,
    bodies: &ReplayedBodies,
) -> Result<Option<Vec<(usize, usize)>>, String> {
    let Some((center, normal)) = circle_through(input.point, input.ends) else {
        return Ok(None);
    };
    let radius = distance(input.point, center);
    let x = unit(sub(input.ends.0, center)).ok_or(INPUT_SOURCE)?;
    let circle = Circle {
        center,
        normal,
        radius,
        x,
        y: unit(cross(normal, x)).ok_or(INPUT_SOURCE)?,
    };
    let source = ReplayedEdge {
        start: input.ends.0,
        end: input.ends.1,
        mid: input.point,
        length: input.length,
        name: String::new(),
        index: None,
        circle: Some(crate::verify::ReplayedCircle {
            center,
            axis: normal,
            radius,
            length: input.length,
            whole: false,
        }),
    };
    let Some((start, end)) = circle.interval(&source) else {
        return Ok(None);
    };
    let span = end - start;
    let mut pieces = Vec::new();
    let mut body = None;
    for (b, (_, edges)) in bodies.iter().enumerate() {
        for (e, edge) in edges.iter().enumerate() {
            let Some((a, z)) = circle.interval(edge) else {
                // Missing measurements must not hide an otherwise coincident candidate.
                if edge.circle.is_none()
                    && [edge.start, edge.mid, edge.end].into_iter().all(|point| {
                        circle.angle(point).is_some_and(|angle| {
                            (angle - start).rem_euclid(std::f64::consts::TAU) <= span + ANGLE
                        })
                    })
                {
                    return Ok(None);
                }
                continue;
            };
            let mut offset = (a - start).rem_euclid(std::f64::consts::TAU);
            if (std::f64::consts::TAU - offset) * radius <= TOLERANCE {
                offset = 0.0;
            }
            let finish = offset + z - a;
            if offset > span || finish > span + TOLERANCE / radius {
                continue;
            }
            if body.is_some_and(|previous| previous != b) || pieces.len() >= LIMIT {
                return Err(INPUT_MANY.to_owned());
            }
            body = Some(b);
            pieces.push((offset, finish, b, e));
        }
    }
    if pieces.len() < 2 {
        return Ok(None);
    }
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut covered = 0.0;
    for &(a, z, _, _) in &pieces {
        if (a - covered).abs() * radius > TOLERANCE {
            return Err(INPUT.to_owned());
        }
        covered = z;
    }
    if (covered - span).abs() * radius > TOLERANCE {
        return Err(INPUT.to_owned());
    }
    Ok(Some(
        pieces.into_iter().map(|(_, _, b, e)| (b, e)).collect(),
    ))
}

/// Accept only a complete, non-overlapping partition on exactly one body. Never extend a
/// source edge to a longer rebuilt edge or bridge a gap with a tolerance scaled by position.
fn straight_chain(
    input: &Input,
    bodies: &ReplayedBodies,
) -> Result<Option<Vec<(usize, usize)>>, String> {
    let source = Straight {
        ends: input.ends,
        point: input.point,
        tangent: input.tangent,
        length: input.length,
    };
    partition(&source, bodies)
}

/// A straight source edge: its ends, a point on it, its direction and its length.
struct Straight {
    ends: Segment,
    point: V3,
    tangent: V3,
    length: f64,
}

/// The rebuilt pieces of one body that together are `source`, or `None` when no body splits it.
fn partition(
    source: &Straight,
    bodies: &ReplayedBodies,
) -> Result<Option<Vec<(usize, usize)>>, String> {
    let direction = unit(sub(source.ends.1, source.ends.0)).ok_or(INPUT_SOURCE)?;
    let mut chains = Vec::new();
    for (b, (_, edges)) in bodies.iter().enumerate() {
        let mut pieces = Vec::new();
        for (e, edge) in edges.iter().enumerate() {
            if straight(edge)
                && on_segment_tolerant(edge.start, source.ends)
                && on_segment_tolerant(edge.end, source.ends)
                && on_segment(edge.mid, (edge.start, edge.end))
                && parallel(sub(edge.end, edge.start), source.tangent)
            {
                let a = dot(sub(edge.start, source.ends.0), direction);
                let z = dot(sub(edge.end, source.ends.0), direction);
                pieces.push((a.min(z), a.max(z), e));
            }
        }
        if pieces.len() < 2 {
            continue;
        }
        if pieces.len() > LIMIT {
            return Err(INPUT_MANY.to_owned());
        }
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut end = 0.0;
        let mut chain = Vec::new();
        for (a, z, e) in pieces {
            if (a - end).abs() > TOLERANCE {
                chain.clear();
                break;
            }
            end = z;
            chain.push((b, e));
        }
        if !chain.is_empty() && (end - source.length).abs() <= TOLERANCE {
            chains.push(chain);
        }
    }
    if chains.len() > 1 {
        return Err(INPUT_MANY.to_owned());
    }
    // A coincident edge on another body still makes the selection ambiguous.
    if let Some(chain) = chains.first() {
        if bodies.iter().enumerate().any(|(b, (_, edges))| {
            b != chain.first().map_or(usize::MAX, |p| p.0)
                && edges.iter().any(|edge| {
                    if straight(edge) {
                        on_segment(source.point, (edge.start, edge.end))
                    } else {
                        near(source.point, edge.mid)
                    }
                })
        }) {
            return Err(INPUT_MANY.to_owned());
        }
    }
    Ok(chains.pop())
}

/// Which face of each input edge an unequal chamfer takes its distance on. Of the two faces on
/// either side of the edge, as SolidCraft rebuilt them before the chamfer, exactly one order must
/// put the chamfer where the source's final body has it: its face on a planar face of that body,
/// between boundary edges along both of its lines; or, around a full circle, both its edges on
/// circles of that body. `faces` are each body's faces, in the order of `bodies`.
pub(crate) fn cuts(
    unequal: &Unequal,
    inputs: &[Input],
    bodies: &ReplayedBodies,
    faces: &[Vec<ReplayedFace>],
) -> Result<Vec<Cut>, String> {
    let through = |input: &Input, edge: &ReplayedEdge| match &input.circle {
        Some((circle, _)) => circle.interval(edge).is_some(),
        None => straight(edge) && on_segment(input.point, (edge.start, edge.end)),
    };
    inputs
        .iter()
        // A two-offset fillet's open curved edges take the order of the straight edge they run
        // on from ([`runs_on_from_straight`]).
        .filter(|input| {
            !unequal.fillet || input.straight || input.circle.is_some() || input.is_closed()
        })
        .map(|input| {
            let (index, body, edge, edges) = bodies
                .iter()
                .enumerate()
                .find_map(|(index, (body, edges))| {
                    if input
                        .circle
                        .as_ref()
                        .is_some_and(|(_, owner)| owner.as_ref().is_some_and(|o| o != body))
                    {
                        return None;
                    }
                    let edge = edges.iter().find(|edge| through(input, edge))?;
                    Some((index, body, edge, edges.as_slice()))
                })
                .ok_or(INPUT)?;
            let [a, b] = match &input.circle {
                Some((circle, _)) => {
                    let circle = CutCircle::from(circle);
                    let faces = faces.get(index).map_or(&[][..], Vec::as_slice);
                    circle_sides(circle, input.point, edge, faces).ok_or(RING_SIDES)?
                }
                _ => sides(edge, edges).ok_or(SIDES)?,
            };
            if unequal.fillet && dot(a, b).abs() > ANGLE {
                return Err(TWO_OFFSET_SQUARE.to_owned());
            }
            if let Some(binding) = &unequal.binding {
                let binding = binding.as_ref().map_err(Clone::clone)?;
                let mut directions = binding.iter().filter(|(point, _)| near(*point, input.point));
                let (_, first) = directions.next().ok_or(order::UNRESOLVED)?;
                if directions.next().is_some() { return Err(order::UNRESOLVED.to_owned()); }
                let agrees = |side| dot(*first, side) >= 1.0 - ANGLE;
                let (first, second) = match (agrees(a), agrees(b)) {
                    (true, false) => (a, b),
                    (false, true) => (b, a),
                    _ => return Err("the source offset sides do not match SolidCraft's input faces".to_owned()),
                };
                let cut = unequal.cut(input, body, first, second).ok_or(order::UNRESOLVED)?;
                let opposite = unequal.cut(input, body, second, first).ok_or(order::UNRESOLVED)?;
                if !cut.shown(unequal) && opposite.shown(unequal) {
                    return Err("the fillet's stored-result or final-face evidence contradicts the schema offset side convention".to_owned());
                }
                return Ok(cut);
            }
            let mut orders: Vec<Cut> = [(a, b), (b, a)]
                .into_iter()
                .filter(|(first, second)| unequal.follows_reference(input, *first, *second))
                .filter_map(|(first, second)| unequal.cut(input, body, first, second))
                .filter(|cut| cut.shown(unequal))
                .collect();
            // Equal offsets put the same lines on the faces either way round.
            let equal = unequal.fillet
                && matches!(unequal.second, Second::Distance(second)
                    if (second - unequal.distance).abs() <= PLANE);
            if orders.len() > 1 && !equal {
                return Err(if unequal.fillet {
                    TWO_OFFSET_BOTH.to_owned()
                } else {
                    unequal.unsettled(BOTH)
                });
            }
            orders.pop().ok_or_else(|| {
                if unequal.fillet {
                    TWO_OFFSET_UNSHOWN.to_owned()
                } else if unequal.firsts.iter().any(|(at, ..)| near(*at, input.point)) {
                    unequal.contradiction(input, body, [a, b])
                } else {
                    unequal.unsettled(UNSHOWN)
                }
            })
        })
        .collect()
}

/// Whether SolidCraft's `body` after an unequal chamfer has edges along each of its `cuts` on
/// that body: straight ones over the stretch of their input edges, or closed ones all around
/// their circles.
pub(crate) fn cut_as(cuts: &[Cut], body: &str, bodies: &ReplayedBodies) -> bool {
    let edges = || {
        bodies
            .iter()
            .filter(|(name, _)| name == body)
            .flat_map(|(_, edges)| edges)
    };
    cuts.iter().filter(|cut| cut.body == body).all(|cut| {
        cut.points.iter().all(|&point| match cut.around {
            None => edges().any(|edge| straight(edge) && cut.runs((edge.start, edge.end), point)),
            Some((circle, outward)) => circle
                .ring(point, outward)
                .is_some_and(|ring| ring.carrier(outward).prove(bodies, Some(body)).is_ok()),
        })
    })
}

/// The directions, square to a full `circle` at `point` on it, in which the two faces of its
/// rebuilt `edge` run away from it: a plane square to its axis, outward or inward, and a coaxial
/// cylinder of its radius, along its axis either way. SolidCraft names the faces in the edge's
/// name; `faces` are those of its body.
fn circle_sides(
    circle: CutCircle,
    point: V3,
    edge: &ReplayedEdge,
    faces: &[ReplayedFace],
) -> Option<[V3; 2]> {
    let [a, b] = edge_faces(edge, faces)?;
    let (plane, cylinder) = if a.normal.is_some() { (a, b) } else { (b, a) };
    let normal = plane.normal.and_then(unit)?;
    let barrel = cylinder.cylinder?;
    let off_axis = |at: V3| {
        let off = sub(at, circle.centre);
        distance(off, scale(circle.axis, dot(off, circle.axis)))
    };
    let square = parallel(normal, circle.axis)
        && dot(sub(plane.point, circle.centre), circle.axis).abs() <= PLANE
        && parallel(barrel.axis, circle.axis)
        && off_axis(barrel.origin) <= PLANE
        && (barrel.radius - circle.radius).abs() <= PLANE;
    if !square {
        return None;
    }
    // Where each face lies: the plane's point off the circle, the cylinder's off its plane.
    let across = off_axis(plane.point) - circle.radius;
    let along = dot(sub(cylinder.point, circle.centre), circle.axis);
    if across.abs() <= PLANE || along.abs() <= PLANE {
        return None;
    }
    let outward = circle.outward(point)?;
    Some([
        scale(outward, across.signum()),
        scale(circle.axis, along.signum()),
    ])
}

/// The two faces of its body that SolidCraft names in a rebuilt `edge`'s name, `A|B`; `None`
/// unless each name is that of exactly one face. A face a blend made names the edge it rounds,
/// as in `F2:blend(F1:-x|F1:-y)`, so the split ignores a bar inside brackets.
fn curvature_geometry(edge: &ReplayedEdge, edges: &[ReplayedEdge], faces: &[ReplayedFace]) -> bool {
    let planar = |edge: &ReplayedEdge| {
        edge_faces(edge, faces).is_some_and(|pair| pair.iter().all(|f| f.normal.is_some()))
    };
    straight(edge)
        && planar(edge)
        && [edge.start, edge.end].iter().all(|end| {
            let neighbors: Vec<_> = edges
                .iter()
                .filter(|other| {
                    other.name != edge.name && (near(other.start, *end) || near(other.end, *end))
                })
                .collect();
            !neighbors.is_empty() && neighbors.iter().all(|other| planar(other))
        })
}

fn edge_faces<'a>(edge: &ReplayedEdge, faces: &'a [ReplayedFace]) -> Option<[&'a ReplayedFace; 2]> {
    let mut depth = 0usize;
    let mut split = None;
    for (at, c) in edge.name.char_indices() {
        match c {
            '(' => depth = depth.checked_add(1)?,
            ')' => depth = depth.checked_sub(1)?,
            '|' if depth == 0 && split.replace(at).is_some() => return None,
            _ => {}
        }
    }
    let at = split.filter(|_| depth == 0)?;
    let face = |name: &str| -> Option<&'a ReplayedFace> {
        let mut found = faces.iter().filter(|face| face.name == name);
        let face = found.next()?;
        found.next().is_none().then_some(face)
    };
    Some([
        face(edge.name.get(..at)?)?,
        face(edge.name.get(at.checked_add(1)?..)?)?,
    ])
}

/// Whether the faces of the rebuilt `edge` the `input` edge matched meet square, so a 45-degree
/// chamfer there has equal setbacks. A straight edge's neighbors at both ends are straight and
/// square to each other, or its two faces are planes square to each other. An open arc's faces
/// are a plane square to the axis of the circle through its ends and midpoint, and a coaxial
/// cylinder of its radius ([`circle_sides`]). An edge proven from its faces also needs its
/// tangent chain square ([`chain_square`]). `faces` are those of the edge's body.
fn square(
    input: &Input,
    edge: &ReplayedEdge,
    edges: &[ReplayedEdge],
    faces: &[ReplayedFace],
) -> bool {
    if input.straight {
        return right_angle(edge, edges)
            || (square_planes(edge, faces) && chain_square(edge, edges, faces));
    }
    // Faces square to each other along an ellipse or a spline are not proven here.
    if input.curve.is_some() {
        return false;
    }
    let circle = match &input.circle {
        Some((circle, _)) => CutCircle::from(circle),
        None => {
            let Some((centre, axis)) = circle_through(input.point, input.ends) else {
                return false;
            };
            CutCircle {
                centre,
                axis,
                radius: distance(input.point, centre),
            }
        }
    };
    circle_sides(circle, input.point, edge, faces).is_some() && chain_square(edge, edges, faces)
}

/// Why a 45-degree chamfer of the rebuilt `edge` is refused when [`square`] fails: a straight
/// edge beside a curved one on a target older than
/// [`crate::VersionGate::SquareFaceChamfer`] names the release that proves it from its faces.
fn unsquare(
    pending: &Pending,
    input: &Input,
    edge: &ReplayedEdge,
    edges: &[ReplayedEdge],
) -> String {
    let beside_curve = edges.iter().any(|other| {
        !straight(other)
            && [edge.start, edge.end]
                .into_iter()
                .any(|vertex| near(vertex, other.start) || near(vertex, other.end))
    });
    if input.straight && !pending.square_faces && beside_curve {
        if pending.offset_chamfer {
            OFFSET_BESIDE_CURVE.to_owned()
        } else {
            BESIDE_CURVE.to_owned()
        }
    } else {
        pending.not_square().to_owned()
    }
}

/// Whether SolidCraft names two planes square to each other as a rebuilt `edge`'s faces.
fn square_planes(edge: &ReplayedEdge, faces: &[ReplayedFace]) -> bool {
    edge_faces(edge, faces).is_some_and(|[a, b]| match (a.normal, b.normal) {
        (Some(a), Some(b)) => unit(a)
            .zip(unit(b))
            .is_some_and(|(a, b)| dot(a, b).abs() <= ANGLE),
        _ => false,
    })
}

/// The circle a curved rebuilt `edge` lies on: SolidCraft's measured carrier when the replay
/// gives one, else the circle through its ends and midpoint. `None` for a curve too flat to
/// give a circle.
fn edge_circle(edge: &ReplayedEdge) -> Option<CutCircle> {
    if let Some(circle) = &edge.circle {
        return Some(CutCircle {
            centre: circle.center,
            axis: unit(circle.axis)?,
            radius: circle.radius,
        });
    }
    let (centre, axis) = circle_through(edge.mid, (edge.start, edge.end))?;
    Some(CutCircle {
        centre,
        axis,
        radius: distance(edge.mid, centre),
    })
}

/// The unit tangent of a rebuilt `edge` at its end `vertex`: along a straight one, or square to
/// the radius of its circle ([`edge_circle`]) for a curved one. `None` for a closed or
/// degenerate edge, or a curve too flat to give a circle.
fn end_direction(edge: &ReplayedEdge, vertex: V3) -> Option<V3> {
    if straight(edge) {
        return unit(sub(edge.end, edge.start));
    }
    let circle = edge_circle(edge)?;
    unit(cross(circle.axis, sub(vertex, circle.centre)))
}

/// Most a neighbor's direction may lean towards an edge's, as the cosine of the angle between
/// them, for [`chain_square`] to take it as plainly not run on to (about 10 degrees).
const TRANSVERSE: f64 = 0.985;

/// Whether every edge SolidCraft's tangent chain carries a chamfer of the rebuilt `edge` on to,
/// among its body's `edges`, meets its faces square: a line between two square planes, a curve
/// between a plane square to its circle's axis and a coaxial cylinder of its radius. Only a
/// neighbor that plainly turns away ([`TRANSVERSE`]) is left out; one near the edge's direction
/// must be proven, and one whose direction cannot be told stops the proof, as does a chain
/// longer than the blend limit. `faces` are those of the body.
fn chain_square(edge: &ReplayedEdge, edges: &[ReplayedEdge], faces: &[ReplayedFace]) -> bool {
    let is = |a: &ReplayedEdge, b: &ReplayedEdge| {
        same((a.start, a.end), (b.start, b.end)) && near(a.mid, b.mid)
    };
    let mut seen: Vec<&ReplayedEdge> = vec![edge];
    let mut queue: Vec<&ReplayedEdge> = vec![edge];
    while let Some(current) = queue.pop() {
        for vertex in [current.start, current.end] {
            let Some(along) = end_direction(current, vertex) else {
                return false;
            };
            for other in edges {
                if !(near(vertex, other.start) || near(vertex, other.end))
                    || seen.iter().any(|known| is(known, other))
                {
                    continue;
                }
                let Some(direction) = end_direction(other, vertex) else {
                    return false;
                };
                if dot(direction, along).abs() <= TRANSVERSE {
                    continue;
                }
                let proven = if straight(other) {
                    square_planes(other, faces)
                } else {
                    edge_circle(other).is_some_and(|circle| {
                        circle_sides(circle, other.mid, other, faces).is_some()
                    })
                };
                if !proven || seen.len() >= LIMIT {
                    return false;
                }
                seen.push(other);
                queue.push(other);
            }
        }
    }
    true
}

/// The directions, square to a straight `edge`, in which its two faces run away from it: those
/// of the other edges at each of its ends. Both ends must give the same two.
fn sides(edge: &ReplayedEdge, edges: &[ReplayedEdge]) -> Option<[V3; 2]> {
    let along = unit(sub(edge.end, edge.start))?;
    let at = |vertex: V3| -> Option<[V3; 2]> {
        let mut directions: Vec<V3> = Vec::new();
        for other in edges {
            if same((other.start, other.end), (edge.start, edge.end))
                || !(near(vertex, other.start) || near(vertex, other.end))
            {
                continue;
            }
            let away = sub(other.mid, vertex);
            let across = unit(sub(away, scale(along, dot(away, along))))?;
            if !directions
                .iter()
                .any(|seen| dot(*seen, across) >= 1.0 - ANGLE)
            {
                directions.push(across);
            }
        }
        match directions.as_slice() {
            [a, b] if dot(*a, *b) > ANGLE - 1.0 => Some([*a, *b]),
            _ => None,
        }
    };
    let [a, b] = at(edge.start)?;
    let [c, d] = at(edge.end)?;
    let agree = |x: V3, y: V3| dot(x, y) >= 1.0 - ANGLE;
    ((agree(a, c) && agree(b, d)) || (agree(a, d) && agree(b, c))).then_some([a, b])
}

impl Unequal {
    /// Whether the faces running `first` and `second` from the `input` edge are the ones the
    /// source's reference face puts the first and second distance on. True where the source
    /// states no reference face for this edge.
    fn follows_reference(&self, input: &Input, first: V3, second: V3) -> bool {
        self.firsts
            .iter()
            .filter(|(at, ..)| near(*at, input.point))
            .all(|(_, on_first, on_second)| {
                // The plane holds both the edge and the direction the face runs from it.
                let holds = |normal: V3, run: V3| {
                    dot(normal, input.tangent).abs() <= ANGLE && dot(normal, run).abs() <= ANGLE
                };
                holds(*on_first, first) && holds(*on_second, second)
            })
    }

    /// Why neither order of `a` and `b` is both what the reference face states and what the
    /// source's final body shows.
    fn contradiction(&self, input: &Input, body: &str, [a, b]: [V3; 2]) -> String {
        let orders = [(a, b), (b, a)];
        let why = if !orders
            .iter()
            .any(|&(first, second)| self.follows_reference(input, first, second))
        {
            "its reference face and the other face of the edge are not the two faces SolidCraft rebuilds there"
        } else if orders.iter().any(|&(first, second)| {
            self.cut(input, body, first, second)
                .is_some_and(|cut| cut.shown(self))
        }) {
            "the source's final body has the first distance on the other face than its reference face states"
        } else {
            "the source's final body has no chamfer face where its reference face puts the distances"
        };
        format!("{REFERENCE}; here, {why}")
    }

    /// `why` the source's final body does not settle the order, naming the reference face
    /// where the source states one that cannot be identified.
    fn unsettled(&self, why: &str) -> String {
        if self.unnamed {
            format!("{REFERENCE}; here, which face the file names cannot be read yet, and {why}")
        } else {
            why.to_owned()
        }
    }

    /// Where the chamfer meets the faces running `first` and `second` from the `input` edge of
    /// `body`, with its distance on the first; `None` when they never meet.
    fn cut(&self, input: &Input, body: &str, first: V3, second: V3) -> Option<Cut> {
        let (point, along) = (input.point, input.tangent);
        let on_first = add(point, scale(first, self.distance));
        let on_second = match self.second {
            Second::Distance(distance) => add(point, scale(second, distance)),
            Second::Angle(angle) => {
                // From the first face toward the edge, turned by the angle toward the second.
                let toward = unit(sub(second, scale(first, dot(second, first))))?;
                let run = add(scale(first, -angle.cos()), scale(toward, angle.sin()));
                let reach = -self.distance * dot(cross(first, second), along)
                    / dot(cross(run, second), along);
                let at = add(on_first, scale(run, reach));
                if !(reach.is_finite() && reach > 0.0 && dot(sub(at, point), second) > 0.0) {
                    return None;
                }
                at
            }
        };
        let around = input.circle.as_ref().and_then(|(circle, _)| {
            let circle = CutCircle::from(circle);
            Some((circle, circle.outward(point)?))
        });
        Some(Cut {
            body: body.to_owned(),
            along,
            points: [on_first, on_second],
            span: input.ends,
            around,
            supports: self.fillet.then_some([first, second]),
        })
    }
}

impl From<&Circle> for CutCircle {
    fn from(circle: &Circle) -> Self {
        Self {
            centre: circle.center,
            axis: circle.normal,
            radius: circle.radius,
        }
    }
}

impl CutCircle {
    /// The circle through the start of a closed edge and the `point` halfway along it, with
    /// `tangent` there: those two lie opposite on it, and the tangent is square to the diameter
    /// between them. `None` for any other closed curve this proves nothing about.
    #[cfg(test)]
    fn closed(start: V3, point: V3, tangent: V3) -> Option<CutCircle> {
        let diameter = sub(point, start);
        let radius = dot(diameter, diameter).sqrt() / 2.0;
        if !(radius.is_finite() && radius > TOLERANCE)
            || dot(unit(diameter)?, tangent).abs() > ANGLE
        {
            return None;
        }
        Some(CutCircle {
            centre: add(start, scale(diameter, 0.5)),
            axis: unit(cross(diameter, tangent))?,
            radius,
        })
    }

    /// Use the same measured carrier and complete path proof as the selected input circle.
    fn carrier(&self, outward: V3) -> Circle {
        Circle {
            center: self.centre,
            normal: self.axis,
            radius: self.radius,
            x: outward,
            y: cross(self.axis, outward),
        }
    }

    /// The unit direction from the axis out to `point`, in the circle's plane.
    fn outward(&self, point: V3) -> Option<V3> {
        let off = sub(point, self.centre);
        unit(sub(off, scale(self.axis, dot(off, self.axis))))
    }

    /// The coaxial circle through `point`, which must lie out from the axis along `outward`.
    fn ring(&self, point: V3, outward: V3) -> Option<CutCircle> {
        let off = sub(point, self.centre);
        let height = dot(off, self.axis);
        let radius = dot(off, outward);
        (radius > TOLERANCE).then(|| CutCircle {
            centre: add(self.centre, scale(self.axis, height)),
            axis: self.axis,
            radius,
        })
    }

    /// Whether `other` is the same circle within `tolerance`.
    fn same(&self, other: &CutCircle, tolerance: f64) -> bool {
        distance(self.centre, other.centre) <= tolerance
            && parallel(self.axis, other.axis)
            && (self.radius - other.radius).abs() <= tolerance
    }
}

impl Cut {
    /// Whether the source's final body shows this cut: on one of its planar faces, or around
    /// a circle, both its edges on circles of that body.
    fn shown(&self, unequal: &Unequal) -> bool {
        match self.around {
            None => match self.supports {
                None => unequal.faces.iter().any(|face| self.on_face(face)),
                Some(supports) => self.points.iter().zip(supports).all(|(&point, toward)| {
                    unequal.faces.iter().any(|face| {
                        dot(face.normal, toward).abs() <= ANGLE && self.on_line(face, point)
                    })
                }),
            },
            Some((circle, outward)) => self.points.iter().all(|&point| {
                circle.ring(point, outward).is_some_and(|ring| {
                    unequal
                        .circles
                        .iter()
                        .any(|source| ring.same(source, PLANE))
                })
            }),
        }
    }

    /// Whether `face` holds this cut: both its lines on the face's plane, each along a boundary
    /// edge of the face.
    fn on_face(&self, face: &SourceFace) -> bool {
        self.points.iter().all(|&point| self.on_line(face, point))
    }

    /// Whether the cut's line through `point` is a boundary edge of `face`, on its plane.
    fn on_line(&self, face: &SourceFace, point: V3) -> bool {
        dot(face.normal, self.along).abs() <= ANGLE
            && (dot(face.normal, point) - face.offset).abs() <= PLANE
            && face.lines.iter().any(|&line| self.runs(line, point))
    }

    /// Whether `segment` lies on the cut's line through `point` and overlaps its input edge.
    fn runs(&self, (a, b): Segment, point: V3) -> bool {
        let across = |x: V3| {
            let off = sub(x, point);
            let off = sub(off, scale(self.along, dot(off, self.along)));
            dot(off, off).sqrt()
        };
        let at = |x: V3| dot(sub(x, point), self.along);
        let (low, high) = (at(a).min(at(b)), at(a).max(at(b)));
        let (from, to) = (
            at(self.span.0).min(at(self.span.1)),
            at(self.span.0).max(at(self.span.1)),
        );
        parallel(sub(b, a), self.along)
            && across(a) <= PLANE
            && across(b) <= PLANE
            && high.min(to) - low.max(from) > PLANE
    }
}

#[cfg(test)]
impl Cut {
    pub(crate) fn testing(body: &str, along: V3, points: [V3; 2], span: Segment) -> Self {
        Cut {
            body: body.to_owned(),
            along,
            points,
            span,
            around: None,
            supports: None,
        }
    }
}

/// Prefer topology explicitly bound to this feature, never a later feature's result.
fn result_context<'a>(
    feature: &Value,
    ctx: &Context<'a>,
    fillet: bool,
) -> Result<(Vec<Context<'a>>, &'static str), String> {
    let id = feature.get("id").and_then(Value::as_str);
    let nests: Vec<&Value> = ctx
        .arena("history_bodies")
        .iter()
        .filter(|nest| {
            fillet && id.is_some() && nest.get("produced_by").and_then(Value::as_str) == id
        })
        .collect();
    if nests.len() > PLANES {
        return Err("too many stored fillet result bodies to prove face order".to_owned());
    }
    // Resolve each local topology separately before combining geometric evidence.
    if nests.is_empty() {
        return Ok((
            vec![Context::new(ctx.model).with_geometry(ctx.geometry)],
            "final faces",
        ));
    }
    let mut contexts = Vec::new();
    let mut faces = 0usize;
    let mut edges = 0usize;
    for nest in nests {
        let topology = nest
            .get("topology")
            .ok_or("the fillet's stored result topology is missing")?;
        let local = Context::new(topology).with_geometry(topology);
        faces = faces.saturating_add(local.arena("faces").len());
        edges = edges.saturating_add(local.arena("edges").len());
        if faces > PLANES || edges > LINES {
            return Err(
                "the fillet's stored result has too many faces or edges to prove face order"
                    .to_owned(),
            );
        }
        contexts.push(local);
    }
    Ok((contexts, "own result state"))
}

/// The source's final planar faces with their straight boundary edges.
fn source_faces(ctx: &Context) -> Result<Vec<SourceFace>, String> {
    let faces = ctx.arena("faces");
    if faces.len() > PLANES {
        return Err(format!(
            "the source's final body has more than {PLANES} faces to find an unequal chamfer on"
        ));
    }
    let mut found = Vec::new();
    let mut total = 0usize;
    for face in faces {
        let Some((normal, offset)) = face_plane(ctx, face) else {
            continue;
        };
        let mut lines = Vec::new();
        for id in super::cap::face_loops(face) {
            let coedges = ctx
                .row("loops", id)
                .and_then(|lp| lp.pointer("/boundary/coedges"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            for coedge in coedges {
                let points = coedge
                    .as_str()
                    .and_then(|id| ctx.row("coedges", id))
                    .and_then(|coedge| ctx.row("edges", coedge.get("edge")?.as_str()?))
                    .and_then(|edge| super::cap::edge_points(ctx, edge));
                if let Some([a, b]) = points.as_deref() {
                    lines.push((*a, *b));
                }
                total = total.saturating_add(1);
                if total > LINES {
                    return Err(format!(
                        "the source's final body has more than {LINES} face edges to find an unequal chamfer on"
                    ));
                }
            }
        }
        found.push(SourceFace {
            normal,
            offset,
            lines,
        });
    }
    Ok(found)
}

/// The circles the source's final edges run along.
fn source_circles(ctx: &Context) -> Result<Vec<CutCircle>, String> {
    let edges = ctx.arena("edges");
    if edges.len() > LINES {
        return Err(format!(
            "the source's final body has more than {LINES} edges to find an unequal chamfer on"
        ));
    }
    Ok(edges
        .iter()
        .filter_map(|edge| {
            let curve = ctx.row("curves", edge.pointer("/carrier/curve")?.as_str()?)?;
            let geometry = curve.pointer("/geometry/value")?;
            if geometry.get("kind").and_then(Value::as_str) != Some("circle") {
                return None;
            }
            Some(CutCircle {
                centre: v3(geometry.get("center"))?,
                axis: v3(geometry.get("axis")).and_then(unit)?,
                radius: number(geometry.get("radius")).filter(|r| *r > 0.0)?,
            })
        })
        .collect())
}

/// A planar face's unit normal and its plane's offset along it.
fn face_plane(ctx: &Context, face: &Value) -> Option<(V3, f64)> {
    let surface = ctx.row("surfaces", face.get("surface")?.as_str()?)?;
    let geometry = surface.pointer("/geometry/value")?;
    if geometry.get("kind").and_then(Value::as_str) != Some("plane") {
        return None;
    }
    let normal = v3(geometry.get("normal")).and_then(unit)?;
    Some((normal, dot(normal, v3(geometry.get("origin"))?)))
}

/// How far `point` is from the nearest rebuilt edge: the segment of a straight one; for a closed
/// one, at least how far it is from the sphere its start and midpoint span; for another curved
/// one the nearest of its ends and midpoint, which SolidCraft reports and the curve passes
/// through.
fn measured_arc_length(edge: &ReplayedEdge) -> Option<f64> {
    let measured = edge.circle.as_ref().filter(|circle| !circle.whole)?;
    let normal = unit(measured.axis)?;
    [edge.start, edge.mid, edge.end]
        .into_iter()
        .all(|point| {
            let radial = sub(point, measured.center);
            dot(radial, normal).abs() <= TOLERANCE
                && (distance(point, measured.center) - measured.radius).abs() <= TOLERANCE
        })
        .then_some(measured.length)
}

/// An exact stored source circle, never a circle fitted to historical samples.
#[derive(Clone, Debug)]
struct Circle {
    center: V3,
    radius: f64,
    x: V3,
    y: V3,
    normal: V3,
}

const CLOSED: &str = "its closed input edge cannot be proven to have a circular carrier and exactly one complete, non-overlapping rebuilt edge path yet";

impl Circle {
    fn stored(sample: &Value, seam: V3, opposite: V3, tangent: V3) -> Option<Self> {
        let carrier = sample.get("carrier")?;
        let range = carrier.get("range")?.as_array()?;
        let [a, b] = range.as_slice() else {
            return None;
        };
        if (number(Some(b))? - number(Some(a))? - std::f64::consts::TAU).abs() > ANGLE {
            return None;
        }
        let geometry = carrier.get("curve")?;
        if geometry.get("kind")?.as_str()? != "circle" {
            return None;
        }
        let center = v3(geometry.get("center"))?;
        let normal = unit(v3(geometry.get("axis"))?)?;
        let radius = number(geometry.get("radius"))?;
        let x = unit(sub(seam, center))?;
        let circle = Self {
            center,
            radius,
            x,
            y: unit(cross(normal, x))?,
            normal,
        };
        if radius <= TOLERANCE
            || circle.angle(seam).is_none()
            || circle.angle(opposite).is_none()
            || !near(scale(add(seam, opposite), 0.5), center)
            || dot(x, tangent).abs() > ANGLE
            || dot(normal, tangent).abs() > ANGLE
        {
            return None;
        }
        Some(circle)
    }

    fn angle(&self, point: V3) -> Option<f64> {
        let radial = sub(point, self.center);
        if dot(radial, self.normal).abs() > TOLERANCE
            || (distance(point, self.center) - self.radius).abs() > TOLERANCE
        {
            return None;
        }
        Some(dot(radial, self.y).atan2(dot(radial, self.x)))
    }

    /// An oriented angular interval containing the midpoint. Its three positions must be
    /// on the source circle; the mesh length must lie between their chords and the arc.
    fn interval(&self, edge: &ReplayedEdge) -> Option<(f64, f64)> {
        let carrier = edge.circle.as_ref()?;
        let tilt = cross(carrier.axis, self.normal);
        if !near(carrier.center, self.center)
            || (carrier.radius - self.radius).abs() > TOLERANCE
            || !parallel(carrier.axis, self.normal)
            // Bound the displacement of the whole circle, including the points the
            // seam samples do not cover, using the existing position tolerance.
            || dot(tilt, tilt).sqrt() * self.radius > TOLERANCE
        {
            return None;
        }
        let tau = std::f64::consts::TAU;
        let start = self.angle(edge.start)?;
        let mid = self.angle(edge.mid)?;
        let end = self.angle(edge.end)?;
        let (first, turn) = if near(edge.start, edge.end) {
            if !near(scale(add(edge.start, edge.mid), 0.5), self.center) {
                return None;
            }
            (0.0, tau)
        } else {
            let forward = (end - start).rem_euclid(tau);
            let middle = (mid - start).rem_euclid(tau);
            if middle <= ANGLE || (middle - forward).abs() <= ANGLE {
                return None;
            }
            if middle < forward {
                (start.rem_euclid(tau), forward)
            } else {
                (end.rem_euclid(tau), tau - forward)
            }
        };
        let lower = distance(edge.start, edge.mid) + distance(edge.mid, edge.end);
        let upper = self.radius * turn;
        let measured_length = if carrier.whole {
            self.radius * tau
        } else {
            upper
        };
        if !same_length(carrier.length, measured_length) {
            return None;
        }
        if !edge.length.is_finite()
            || edge.length + TOLERANCE < lower
            || edge.length > upper + TOLERANCE
        {
            return None;
        }
        Some((first, first + turn))
    }

    fn prove(
        &self,
        bodies: &ReplayedBodies,
        selected_body: Option<&str>,
    ) -> Result<Vec<(usize, usize, V3)>, String> {
        let tau = std::f64::consts::TAU;
        let mut chosen = Vec::new();
        let mut intervals = Vec::new();
        let mut body = None;
        for (b, (name, edges)) in bodies.iter().enumerate() {
            if selected_body.is_some_and(|selected| name != selected) {
                continue;
            }
            for (e, edge) in edges.iter().enumerate() {
                // An unmeasured curve through these positions could be the same circle.
                // Ignoring it would turn an ambiguous source selection into a unique one.
                if edge.circle.is_none()
                    && [edge.start, edge.mid, edge.end]
                        .into_iter()
                        .all(|point| self.angle(point).is_some())
                {
                    return Err(CLOSED.to_owned());
                }
                let Some((start, end)) = self.interval(edge) else {
                    continue;
                };
                if body.is_some_and(|previous| previous != b) || chosen.len() >= LIMIT {
                    return Err(CLOSED.to_owned());
                }
                body = Some(b);
                chosen.push((b, e, edge.mid));
                intervals.push((start, end.min(tau)));
                if end > tau {
                    intervals.push((0.0, end - tau));
                }
            }
        }
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = 0.0;
        for (start, end) in intervals {
            // Both overlaps and gaps fail. Compare arc distance using the existing length
            // tolerance, rather than accepting a total turn that could count a piece twice.
            if (start - covered).abs() * self.radius > TOLERANCE {
                return Err(CLOSED.to_owned());
            }
            covered = end;
        }
        if chosen.is_empty() || (covered - tau).abs() * self.radius > TOLERANCE {
            return Err(CLOSED.to_owned());
        }
        Ok(chosen)
    }
}

/// How far (mm) a rebuilt edge may be from an input edge's midpoint and still be a candidate
/// for it when the proof above fails. The proofs that fail on the public corpus find the
/// nearest rebuilt edge 0.1 mm or 1.0 mm away when the bodies agree elsewhere, and 5 mm or
/// more away when an earlier feature rebuilt a different body, which no edge choice mends.
pub(crate) const CANDIDATE_DISTANCE: f64 = 2.0;
/// Rebuilt edges kept per unproven input edge, nearest first.
const CANDIDATES_PER_EDGE: usize = 3;

/// The edge selections a blend whose proof failed could take: for each input edge, the
/// rebuilt edges of its kind (straight or curved) within [`CANDIDATE_DISTANCE`] of its
/// midpoint, nearest first, picked at their own nearest point; every combination that uses
/// no rebuilt edge twice. `None` when an input edge has none, or the combinations number more
/// than `cap`, so the refusal stands.
pub(crate) fn candidates(
    pending: &Pending,
    bodies: &ReplayedBodies,
    cap: usize,
) -> Option<Vec<Vec<Selection>>> {
    if pending.face.is_some()
        || pending.unequal.is_some()
        || pending.chain
        || pending.edges.is_empty()
        || pending.edges.len() > cap
        // An elliptical or spline edge is taken only where it is proven.
        || pending.edges.iter().any(|input| input.curve.is_some())
    {
        return None;
    }
    let mut per_input: Vec<Vec<(usize, usize, V3)>> = Vec::new();
    let mut combinations = 1usize;
    for input in &pending.edges {
        let mut near: Vec<(f64, usize, usize, V3)> = Vec::new();
        for (b, (_, edges)) in bodies.iter().enumerate() {
            for (e, edge) in edges.iter().enumerate() {
                if straight(edge) != input.straight {
                    continue;
                }
                let (gap, at) = closest(input.point, edge);
                if gap.is_finite() && gap <= CANDIDATE_DISTANCE {
                    near.push((gap, b, e, at));
                }
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(CANDIDATES_PER_EDGE);
        if near.is_empty() {
            return None;
        }
        combinations = combinations.saturating_mul(near.len());
        if combinations > cap {
            return None;
        }
        per_input.push(near.into_iter().map(|(_, b, e, at)| (b, e, at)).collect());
    }
    let mut out = Vec::new();
    let mut choice = vec![0usize; per_input.len()];
    loop {
        let picked: Vec<(usize, usize, V3)> = choice
            .iter()
            .zip(&per_input)
            .filter_map(|(&i, options)| options.get(i).copied())
            .collect();
        let distinct = picked
            .iter()
            .enumerate()
            .all(|(i, a)| picked.iter().skip(i + 1).all(|b| (a.0, a.1) != (b.0, b.1)));
        let square = !pending.square_only()
            || picked.iter().all(|&(b, e, _)| {
                bodies.get(b).is_some_and(|(_, edges)| {
                    edges.get(e).is_some_and(|edge| right_angle(edge, edges))
                })
            });
        if distinct && square && picked.len() == per_input.len() {
            let mut selections: Vec<Selection> = Vec::new();
            // A pick must lie on exactly one rebuilt edge, or SolidCraft refuses it up front.
            let alone = picked.iter().all(|&(b, e, at)| {
                bodies.iter().enumerate().all(|(ob, (_, edges))| {
                    edges.iter().enumerate().all(|(oe, edge)| {
                        (ob, oe) == (b, e)
                            || !(straight(edge) && on_segment(at, (edge.start, edge.end)))
                    })
                })
            });
            // Skip only this combination; the advance below must still run.
            if alone {
                for (b, _, at) in picked {
                    let name = bodies.get(b).map(|(name, _)| name.clone())?;
                    if let Some(selection) = selections.iter_mut().find(|s| s.body == name) {
                        selection.points.push(at);
                    } else {
                        selections.push(Selection {
                            body: name,
                            points: vec![at],
                        });
                    }
                }
                out.push(selections);
            }
        }
        // The next combination, the last input edge turning fastest.
        let mut position = choice.len();
        loop {
            let Some(slot) = position.checked_sub(1) else {
                return Some(out);
            };
            position = slot;
            let (Some(index), Some(options)) = (choice.get_mut(slot), per_input.get(slot)) else {
                return Some(out);
            };
            *index += 1;
            if *index < options.len() {
                break;
            }
            *index = 0;
        }
    }
}

/// How far `point` is from `edge`, and the point of the edge it is nearest: on the segment of
/// a straight one; for a curved one the nearest of its ends and midpoint, which SolidCraft
/// reports and the curve passes through, of which only the midpoint picks the edge alone.
fn closest(point: V3, edge: &ReplayedEdge) -> (f64, V3) {
    if straight(edge) {
        let direction = sub(edge.end, edge.start);
        let length2 = dot(direction, direction).max(f64::MIN_POSITIVE);
        let t = dot(sub(point, edge.start), direction) / length2;
        let gap = distance(point, add(edge.start, scale(direction, t.clamp(0.0, 1.0))));
        // The pick is the edge's own midpoint: on the edge, off the ends where it would touch
        // the neighboring edges, and never between two parallel edges.
        (gap, add(edge.start, scale(direction, 0.5)))
    } else {
        let gap = [edge.start, edge.mid, edge.end]
            .into_iter()
            .map(|at| distance(point, at))
            .fold(f64::INFINITY, f64::min);
        (gap, edge.mid)
    }
}

/// How far `point` is from the nearest rebuilt edge: the segment of a straight one; for a curved
/// one the nearest of its ends and midpoint, which SolidCraft reports and the curve passes through.
fn nearest(point: V3, bodies: &ReplayedBodies) -> Option<f64> {
    bodies
        .iter()
        .flat_map(|(_, edges)| edges)
        .map(|edge| {
            if straight(edge) {
                let direction = sub(edge.end, edge.start);
                let length2 = dot(direction, direction).max(f64::MIN_POSITIVE);
                let t = (dot(sub(point, edge.start), direction) / length2).clamp(0.0, 1.0);
                distance(point, add(edge.start, scale(direction, t)))
            } else if closed(edge) {
                let centre = scale(add(edge.start, edge.mid), 0.5);
                (distance(point, centre) - distance(edge.start, centre)).abs()
            } else {
                [edge.start, edge.mid, edge.end]
                    .into_iter()
                    .map(|at| distance(point, at))
                    .fold(f64::INFINITY, f64::min)
            }
        })
        .filter(|d| d.is_finite())
        .min_by(f64::total_cmp)
}

/// Whether the faces either side of a straight `edge` meet square, judged at both its ends by
/// the two other edges there, which must be straight: the corner of a prism.
fn right_angle(edge: &ReplayedEdge, edges: &[ReplayedEdge]) -> bool {
    let Some(along) = unit(sub(edge.end, edge.start)) else {
        return false;
    };
    [edge.start, edge.end].into_iter().all(|vertex| {
        let mut directions = Vec::new();
        for other in edges {
            if same((other.start, other.end), (edge.start, edge.end)) {
                continue;
            }
            let far = if near(vertex, other.start) {
                other.end
            } else if near(vertex, other.end) {
                other.start
            } else {
                continue;
            };
            if !straight(other) {
                return false;
            }
            let d = sub(far, vertex);
            let across = sub(d, scale(along, dot(d, along)));
            match unit(across) {
                Some(across) => directions.push(across),
                None => return false,
            }
        }
        match directions.as_slice() {
            [a, b] => dot(*a, *b).abs() <= ANGLE,
            _ => false,
        }
    })
}

/// The length of the circular arc from `ends.0` through `point` to `ends.1`, when `tangent`
/// is the tangent at `point` of the circle through the three; `None` for any other curve.
fn arc_length(point: V3, ends: Segment, tangent: V3) -> Option<f64> {
    let (center, normal) = circle_through(point, ends)?;
    let radius = distance(point, center);
    let out = unit(sub(point, center))?;
    if dot(out, tangent).abs() > ANGLE || dot(normal, tangent).abs() > ANGLE {
        return None;
    }
    let angle = |p: V3, q: V3| {
        let (u, v) = (sub(p, center), sub(q, center));
        let c = cross(u, v);
        dot(c, c).sqrt().atan2(dot(u, v))
    };
    let length = radius * (angle(ends.0, point) + angle(point, ends.1));
    (length.is_finite() && length > 0.0).then_some(length)
}

/// The center and unit normal of the circle through `ends.0`, `point` and `ends.1`; `None`
/// when the three are too close to a line.
fn circle_through(point: V3, ends: Segment) -> Option<(V3, V3)> {
    let a = sub(ends.0, point);
    let b = sub(ends.1, point);
    let normal = cross(a, b);
    let n2 = dot(normal, normal);
    if !n2.is_finite() || n2 <= TOLERANCE * TOLERANCE * dot(a, a) * dot(b, b) {
        return None;
    }
    let towards = sub(scale(b, dot(a, a)), scale(a, dot(b, b)));
    let offset = scale(cross(towards, normal), 1.0 / (2.0 * n2));
    Some((add(point, offset), unit(normal)?))
}

/// Whether SolidCraft's edge is straight: as long as its chord.
fn straight(edge: &ReplayedEdge) -> bool {
    let chord = distance(edge.start, edge.end);
    chord > TOLERANCE && same_length(edge.length, chord)
}

/// Whether SolidCraft's edge is closed: it ends where it starts, with a length.
fn closed(edge: &ReplayedEdge) -> bool {
    near(edge.start, edge.end) && edge.length > TOLERANCE
}

/// Whether `edge`'s reported length fits `input`. A straight edge's is exact. SolidCraft
/// reports a curved edge's length along the polyline it displays, whose points lie on the
/// curve: never shorter than the chord between its ends, never longer than the curve. Two
/// polylines of one arc differ only in how finely they follow it. Each end may lie `slack`
/// further out than the source stores it.
fn rebuilt_length(edge: &ReplayedEdge, input: &Input, slack: f64) -> bool {
    let fits = |longest: f64| {
        same_length(edge.length, longest) || (edge.length - longest).abs() <= 2.0 * slack
    };
    if input.straight {
        return fits(input.length);
    }
    let chord = distance(edge.start, edge.end);
    edge.length.is_finite()
        && edge.length > chord
        && !same_length(edge.length, chord)
        && (edge.length <= input.length || fits(input.length))
}

/// Whether `edge` is `input` with ends the source stored within its own tolerance. The middle
/// of the source's curve must still be the middle of the rebuilt edge, so that the curve itself
/// ends where the rebuilt edge does.
fn stored_ends_fit(input: &Input, edge: &ReplayedEdge) -> bool {
    let close = |a: V3, b: V3| {
        a.iter()
            .zip(b)
            .all(|(a, b)| (a - b).abs() <= TOLERANCE + input.slack)
    };
    let (start, end) = input.ends;
    near(input.point, edge.mid)
        && ((close(start, edge.start) && close(end, edge.end))
            || (close(start, edge.end) && close(end, edge.start)))
}

fn same_length(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOLERANCE * a.abs().max(b.abs()).max(1.0)
}

fn parallel(direction: V3, tangent: V3) -> bool {
    unit(direction).is_some_and(|direction| (dot(direction, tangent).abs() - 1.0).abs() <= ANGLE)
}

fn length(value: Option<&Value>) -> Result<String, String> {
    number(value)
        .filter(|v| *v > 0.0)
        .map(|v| format!("{v} mm"))
        .ok_or_else(|| DIMENSION.to_owned())
}

fn near(a: V3, b: V3) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= TOLERANCE)
}

// Clamp only the projection used for the distance test, retaining the fixed position tolerance.
fn on_segment_tolerant(point: V3, (a, b): Segment) -> bool {
    let direction = sub(b, a);
    let length2 = dot(direction, direction);
    if !length2.is_finite() || length2 <= 0.0 {
        return false;
    }
    let t = (dot(sub(point, a), direction) / length2).clamp(0.0, 1.0);
    near(point, add(a, scale(direction, t)))
}

/// The point of the segment from `a` to `b` nearest `point`.
fn closest_on(point: V3, (a, b): Segment) -> V3 {
    let direction = sub(b, a);
    let length2 = dot(direction, direction).max(f64::MIN_POSITIVE);
    let t = (dot(sub(point, a), direction) / length2).clamp(0.0, 1.0);
    add(a, scale(direction, t))
}

fn on_segment(point: V3, (a, b): Segment) -> bool {
    let direction = sub(b, a);
    let length2 = dot(direction, direction);
    if !length2.is_finite() || length2 <= 0.0 {
        return false;
    }
    let t = dot(sub(point, a), direction) / length2;
    if !(0.0..=1.0).contains(&t) {
        return false;
    }
    let closest = [0, 1, 2]
        .map(|i| a.get(i).copied().unwrap_or(0.0) + t * direction.get(i).copied().unwrap_or(0.0));
    near(point, closest)
}

fn same(a: Segment, b: Segment) -> bool {
    (near(a.0, b.0) && near(a.1, b.1)) || (near(a.0, b.1) && near(a.1, b.0))
}

fn sub(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| a.get(i).copied().unwrap_or(0.0) - b.get(i).copied().unwrap_or(0.0))
}

fn add(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0))
}

fn scale(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}

fn distance(a: V3, b: V3) -> f64 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

pub(super) fn diagnostics(feature: &Value, ctx: &Context) -> Vec<[String; 4]> {
    order::diagnostics(feature, ctx)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{json, Value};

    use super::{generated, historical, recover_sample, Context};
    use crate::history::sketch::Mapped;

    fn proof(edges: Vec<super::Input>) -> super::Pending {
        super::Pending {
            feature: 0,
            outcome: 0,
            subject: "Treatment".to_owned(),
            edges,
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
        }
    }

    fn straight_input(x: f64) -> super::Input {
        super::Input {
            point: [x, 0.0, 5.0],
            ends: ([x, 0.0, 0.0], [x, 0.0, 10.0]),
            tangent: [0.0, 0.0, 1.0],
            length: 10.0,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        }
    }

    fn rebuilt(input: &super::Input) -> crate::verify::ReplayedEdge {
        crate::verify::ReplayedEdge {
            start: input.ends.0,
            end: input.ends.1,
            mid: input.point,
            length: input.length,
            name: String::new(),
            index: None,
            circle: None,
        }
    }

    fn circle_input() -> super::Input {
        super::Input {
            point: [-5.0, 0.0, 10.0],
            ends: ([5.0, 0.0, 10.0], [5.0, 0.0, 10.0]),
            tangent: [0.0, -1.0, 0.0],
            length: 10.0 * std::f64::consts::PI,
            straight: false,
            circle: Some((
                super::Circle {
                    center: [0.0, 0.0, 10.0],
                    radius: 5.0,
                    x: [1.0, 0.0, 0.0],
                    y: [0.0, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
                Some("Rim".to_owned()),
            )),
            slack: 0.0,
            curve: None,
        }
    }

    /// A seam rotated away from the source seam, split into any number of arc pieces.
    fn circle_pieces(count: usize) -> Vec<crate::verify::ReplayedEdge> {
        let at = |a: f64| [5.0 * a.cos(), 5.0 * a.sin(), 10.0];
        let turn = std::f64::consts::TAU / count as f64;
        (0..count)
            .map(|i| {
                let start = 0.37 + i as f64 * turn;
                crate::verify::ReplayedEdge {
                    start: at(start),
                    mid: at(start + turn / 2.0),
                    end: at(start + turn),
                    length: 5.0 * turn,
                    name: format!("piece{i}"),
                    index: Some(i),
                    circle: Some(crate::verify::ReplayedCircle {
                        center: [0.0, 0.0, 10.0],
                        axis: [0.0, 0.0, 1.0],
                        radius: 5.0,
                        length: 10.0 * std::f64::consts::PI,
                        whole: true,
                    }),
                }
            })
            .collect()
    }

    #[test]
    fn divergence_names_the_rebuilt_checkpoint_without_blaming_its_origin() {
        let reason = format!("{}; the nearest rebuilt edge is 0.8 mm away, so the body SolidCraft rebuilds before it differs from the source there", super::INPUT_NONE);
        let annotated = super::at_rebuilt_feature(reason.clone(), Some(3));
        assert!(annotated.contains("0.8 mm away"));
        assert!(annotated.contains("rebuilt through source feature 3"));
        assert!(annotated.contains("predecessors"));
        assert_eq!(super::at_rebuilt_feature(reason.clone(), None), reason);
        let ambiguous = super::INPUT_MANY.to_owned();
        assert_eq!(
            super::at_rebuilt_feature(ambiguous.clone(), Some(3)),
            ambiguous
        );
    }

    #[test]
    fn split_open_arcs_require_a_complete_unique_measured_partition() {
        let at = |a: f64| [5.0 * a.cos(), 5.0 * a.sin(), 10.0];
        let mut input = circle_input();
        input.ends = (at(0.0), at(2.0));
        input.point = at(1.0);
        input.tangent = [-1.0_f64.sin(), 1.0_f64.cos(), 0.0];
        input.length = 10.0;
        input.circle = None;
        let piece = |a: f64, z: f64| crate::verify::ReplayedEdge {
            start: at(a),
            end: at(z),
            mid: at((a + z) / 2.0),
            length: 5.0 * (z - a),
            name: String::new(),
            index: None,
            circle: Some(crate::verify::ReplayedCircle {
                center: [0.0, 0.0, 10.0],
                axis: [0.0, 0.0, 1.0],
                radius: 5.0,
                length: 5.0 * (z - a),
                whole: false,
            }),
        };
        let pending = proof(vec![input]);
        let edges = vec![piece(0.0, 0.8), piece(0.8, 2.0)];
        let bodies = vec![("Arc".to_owned(), edges.clone())];
        let selected = super::prove(&pending, &bodies, &[]).unwrap();
        assert_eq!(selected[0].points.len(), edges.len());
        assert!(edges
            .iter()
            .all(|edge| selected[0].points.contains(&edge.mid)));
        for wrong in [
            vec![piece(0.0, 0.7), piece(0.8, 2.0)],
            vec![piece(0.0, 0.9), piece(0.8, 2.0)],
            vec![piece(0.0, 0.8), piece(0.8, 2.1)],
        ] {
            assert!(super::prove(&pending, &vec![("Arc".to_owned(), wrong)], &[]).is_err());
        }
        // Longer carriers, incomplete spans and reversed traversal cannot
        // silently broaden a source selection.
        for wrong in [
            vec![piece(-0.2, 0.8), piece(0.8, 2.0)],
            vec![piece(0.0, 0.8), piece(0.8, 1.9)],
        ] {
            assert!(super::prove(&pending, &vec![("Arc".to_owned(), wrong)], &[]).is_err());
        }
        for path in [false, true] {
            let mut restricted = pending.clone();
            restricted.path = path;
            restricted.trimmed = !path;
            assert!(super::prove(&restricted, &bodies, &[]).is_err());
        }
        let mut ambiguous = bodies.clone();
        ambiguous.push((
            "Unmeasured".to_owned(),
            vec![crate::verify::ReplayedEdge {
                circle: None,
                ..piece(0.0, 0.8)
            }],
        ));
        assert!(super::prove(&pending, &ambiguous, &[]).is_err());
        let mut missing = edges.clone();
        missing[0].circle = None;
        assert!(super::prove(&pending, &vec![("Arc".to_owned(), missing)], &[]).is_err());
        let mut duplicate = bodies;
        duplicate.push(("Other".to_owned(), edges));
        assert!(super::prove(&pending, &duplicate, &[]).is_err());
    }

    #[test]
    fn split_straight_blend_edges_require_one_complete_unambiguous_partition() {
        let input = straight_input(0.0);
        let mut a = rebuilt(&input);
        a.end[2] = 5.0;
        a.mid[2] = 2.5;
        a.length = 5.0;
        let mut b = a.clone();
        b.start[2] = 5.0;
        b.end[2] = 10.0;
        b.mid[2] = 7.5;
        let pending = proof(vec![input]);
        let bodies = vec![("A".to_owned(), vec![a.clone(), b.clone()])];
        let picks = super::prove(&pending, &bodies, &[]).unwrap();
        assert_eq!(picks[0].points, vec![a.mid, b.mid]);
        // Gaps, overlaps, and pieces on separate bodies cannot prove a partition.
        for start in [4.0, 6.0] {
            let mut changed = b.clone();
            changed.start[2] = start;
            changed.length = 10.0 - start;
            changed.mid[2] = (10.0 + start) / 2.0;
            assert!(
                super::prove(&pending, &vec![("A".into(), vec![a.clone(), changed])], &[]).is_err()
            );
        }
        assert!(super::prove(
            &pending,
            &vec![("A".into(), vec![a.clone()]), ("B".into(), vec![b.clone()])],
            &[]
        )
        .is_err());
        assert!(super::prove(
            &pending,
            &vec![("A".into(), vec![a.clone(), b.clone(), b])],
            &[]
        )
        .is_err());
    }

    #[test]
    fn closed_circles_prove_geometry_across_moved_seams_and_split_paths() {
        let pending = proof(vec![circle_input()]);
        for count in [1, 2, 3, 8] {
            let edges = circle_pieces(count);
            let selected =
                super::prove(&pending, &vec![("Rim".to_owned(), edges.clone())], &[]).unwrap();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].body, "Rim");
            assert_eq!(
                selected[0].points,
                edges.iter().map(|e| e.mid).collect::<Vec<_>>()
            );
            let reversed: Vec<_> = edges
                .into_iter()
                .rev()
                .map(|e| crate::verify::ReplayedEdge {
                    start: e.end,
                    end: e.start,
                    ..e
                })
                .collect();
            assert!(super::prove(&pending, &vec![("Rim".to_owned(), reversed)], &[]).is_ok());
            // model.edges reports mesh lengths, below the analytic circular length. A
            // polygon through the start, midpoint and end supplies the lower bound.
            let meshed: Vec<_> = circle_pieces(count)
                .into_iter()
                .map(|mut e| {
                    let lower = super::distance(e.start, e.mid) + super::distance(e.mid, e.end);
                    e.length = (lower + e.length) / 2.0;
                    e
                })
                .collect();
            assert!(super::prove(&pending, &vec![("Rim".to_owned(), meshed)], &[]).is_ok());
            let pieces: Vec<_> = circle_pieces(count)
                .into_iter()
                .map(|mut e| {
                    let carrier = e.circle.as_mut().unwrap();
                    carrier.whole = count == 1;
                    carrier.length = e.length;
                    e
                })
                .collect();
            assert!(super::prove(&pending, &vec![("Rim".to_owned(), pieces)], &[]).is_ok());
        }
    }

    #[test]
    fn closed_circle_paths_refuse_gaps_overlaps_wrong_geometry_and_ambiguous_bodies() {
        let pending = proof(vec![circle_input()]);
        let edges = circle_pieces(3);
        let refuses =
            |edges| assert!(super::prove(&pending, &vec![("Rim".to_owned(), edges)], &[]).is_err());
        refuses(edges[..2].to_vec());
        // Equal total turn cannot hide a duplicated piece and a missing piece.
        refuses(vec![edges[0].clone(), edges[0].clone(), edges[2].clone()]);
        let mut wrong = edges.clone();
        wrong[1].circle = None;
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].circle.as_mut().unwrap().axis = [0.0, 1.0, 0.0];
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].circle.as_mut().unwrap().center[0] += 1.0;
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].circle.as_mut().unwrap().radius += 0.1;
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].mid[2] += 0.1;
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].mid[0] += 0.1;
        refuses(wrong);
        let mut wrong = edges.clone();
        wrong[1].length *= 2.0;
        refuses(wrong);
        assert!(super::prove(
            &pending,
            &vec![
                ("Rim".to_owned(), edges.clone()),
                ("Rim".to_owned(), edges.clone())
            ],
            &[]
        )
        .is_err());
        let duplicate = proof(vec![circle_input(), circle_input()]);
        assert!(super::prove(&duplicate, &vec![("Rim".to_owned(), edges)], &[]).is_err());
    }

    #[test]
    fn closed_circles_select_only_a_known_source_body_and_refuse_ambiguous_rims() {
        let edges = circle_pieces(3);
        let bodies = vec![
            ("Other".to_owned(), edges.clone()),
            ("Rim".to_owned(), edges.clone()),
        ];
        let selected = super::prove(&proof(vec![circle_input()]), &bodies, &[]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].body, "Rim");
        assert_eq!(
            selected[0].points,
            edges.iter().map(|e| e.mid).collect::<Vec<_>>()
        );
        // A circle on another body cannot stand in for the selected body's missing rim.
        assert!(super::prove(
            &proof(vec![circle_input()]),
            &vec![("Other".to_owned(), edges.clone())],
            &[]
        )
        .is_err());
        // Without a known owner (the input topology holds several bodies), a rim that two
        // bodies both have does not say which one the selection means.
        let mut unowned = circle_input();
        unowned.circle.as_mut().unwrap().1 = None;
        assert!(super::prove(&proof(vec![unowned.clone()]), &bodies, &[]).is_err());
        assert!(super::prove(&proof(vec![unowned]), &vec![bodies[1].clone()], &[]).is_ok());
    }

    #[test]
    fn source_circle_requires_the_input_edges_own_full_turn_circle_carrier() {
        let sample = json!({"edge": "edge", "carrier": {"range": [0.0, std::f64::consts::TAU],
            "curve": {"kind": "circle", "center": {"x": 0.0, "y": 0.0, "z": 10.0},
                "axis": {"x": 0.0, "y": 0.0, "z": 1.0}, "radius": 5.0}}});
        let stored = |sample: &Value| {
            let input = circle_input();
            super::Circle::stored(sample, input.ends.0, input.point, input.tangent)
        };
        assert!(stored(&sample).is_some());
        // The range may also run from zero around from the other side of the seam.
        let mut shifted = sample.clone();
        shifted["carrier"]["range"] = json!([-std::f64::consts::PI, std::f64::consts::PI]);
        assert!(stored(&shifted).is_some());
        for (path, value) in [
            ("/carrier/curve/kind", json!("ellipse")),
            ("/carrier/curve/radius", json!(3.0)),
            ("/carrier/curve/center/x", json!(1.0)),
            ("/carrier/curve/axis/y", json!(1.0)),
            ("/carrier/range/1", json!(std::f64::consts::PI)),
        ] {
            let mut changed = sample.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(stored(&changed).is_none(), "{path}");
        }
        let mut absent = sample.clone();
        absent.as_object_mut().unwrap().remove("carrier");
        assert!(stored(&absent).is_none());
    }

    #[test]
    fn an_ellipse_selection_cannot_choose_another_bodys_circle_after_seams_move() {
        let model = |curve: Value| {
            json!({
                "feature_input_topologies": [{"id": "state", "input_of": "blend", "edges": ["ellipse"], "bodies": ["a"],
                    "edge_geometry": [{"edge": "ellipse", "start": {"x": 5, "y": 0, "z": 10},
                        "end": {"x": 5, "y": 0, "z": 10}, "interior": {"x": -5, "y": 0, "z": 10},
                        "tangent": {"x": 0, "y": -1, "z": 0},
                        "carrier": {"range": [0, std::f64::consts::TAU], "curve": curve}}]}],
                // Not the history ids: nothing in the geometry arenas names this edge.
                "bodies": [{"id": "a"}, {"id": "b"}],
            })
        };
        let model = model(json!({
            "kind": "ellipse", "center": {"x": 0, "y": 0, "z": 10},
            "axis": {"x": 0, "y": 0, "z": 1}, "major_direction": {"x": 1, "y": 0, "z": 0},
            "major_radius": 5, "minor_radius": 3}));
        let mut ctx = Context::testing(&model);
        ctx.target_version = crate::SolidCraftVersion::V0_44_1;
        ctx.named_bodies = vec![
            ("a".to_owned(), "Ellipse".to_owned()),
            ("b".to_owned(), "Rim".to_owned()),
        ];
        let selection = json!({"value": {"state": "state", "edges": ["ellipse"]}});
        let reason = super::historical(&json!({"id": "blend"}), &selection, &ctx).unwrap_err();
        assert!(reason.contains("closed input curves other than proven circles"));
        let mut circular_source = model.clone();
        circular_source["feature_input_topologies"][0]["edge_geometry"][0]["carrier"]["curve"] = json!({"kind": "circle",
            "center": {"x": 0, "y": 0, "z": 10}, "axis": {"x": 0, "y": 0, "z": 1}, "radius": 5});
        let mut circular_ctx = Context::testing(&circular_source);
        circular_ctx.target_version = ctx.target_version;
        circular_ctx.named_bodies = ctx.named_bodies.clone();
        let (inputs, _) =
            super::historical(&json!({"id": "blend"}), &selection, &circular_ctx).unwrap();
        // The state's one body is the unique earlier named owner.
        assert_eq!(
            inputs[0].circle.as_ref().unwrap().1.as_deref(),
            Some("Ellipse")
        );
        let mut ellipse = rebuilt(&circle_input());
        ellipse.start = [0.0, 3.0, 10.0];
        ellipse.mid = [0.0, -3.0, 10.0];
        ellipse.end = ellipse.start;
        let bodies = vec![
            ("Ellipse".to_owned(), vec![ellipse]),
            ("Rim".to_owned(), circle_pieces(1)),
        ];
        // These replay samples still allow the other body's genuine circle. They cannot
        // turn the refused elliptical source into a circular source selection.
        let selected = super::prove(&proof(vec![circle_input()]), &bodies, &[]).unwrap();
        assert_eq!(selected[0].body, "Rim");
    }

    #[test]
    fn a_closed_circle_needs_its_plane_even_when_its_two_sample_positions_match() {
        let input = circle_input();
        let mut edge = rebuilt(&input);
        edge.circle = circle_pieces(1)[0].circle.clone();
        assert!(super::prove(
            &proof(vec![input.clone()]),
            &vec![("Rim".to_owned(), vec![edge.clone()])],
            &[]
        )
        .is_ok());
        // A tilt that passes the direction tolerance still moves this circle far beyond
        // the position tolerance; the seam and midpoint remain unchanged.
        edge.circle.as_mut().unwrap().axis = [0.0, 1e-4, (1.0_f64 - 1e-8).sqrt()];
        assert!(super::prove(
            &proof(vec![input.clone()]),
            &vec![("Rim".to_owned(), vec![edge.clone()])],
            &[]
        )
        .is_err());
        // A circle in XZ has precisely the same seam, midpoint and circumference here.
        edge.circle.as_mut().unwrap().axis = [0.0, 1.0, 0.0];
        assert!(super::prove(
            &proof(vec![input]),
            &vec![("Rim".to_owned(), vec![edge])],
            &[]
        )
        .is_err());
    }

    #[test]
    fn an_unmeasured_coincident_curve_cannot_be_ignored_when_proving_a_circle() {
        let known = circle_pieces(1);
        for mut unknown in [circle_pieces(1).remove(0), circle_pieces(3).remove(0)] {
            unknown.circle = None;
            let bodies = vec![
                ("Rim".to_owned(), known.clone()),
                ("Unmeasured".to_owned(), vec![unknown.clone()]),
            ];
            assert!(super::prove(&proof(vec![circle_input()]), &bodies, &[]).is_ok());
            let mut same_body = known.clone();
            same_body.push(unknown);
            assert!(super::prove(
                &proof(vec![circle_input()]),
                &vec![("Rim".to_owned(), same_body)],
                &[]
            )
            .is_err());
        }
    }

    #[test]
    fn circle_carriers_and_paths_match_in_the_sources_placed_coordinates() {
        let vector = |p: [f64; 3]| [0.6 * p[0] - 0.8 * p[2], p[1], 0.8 * p[0] + 0.6 * p[2]];
        let point = |p| super::add(vector(p), [10_000.0, -20_000.0, 3_000.0]);
        let mut input = circle_input();
        input.point = point(input.point);
        input.ends = (point(input.ends.0), point(input.ends.1));
        input.tangent = vector(input.tangent);
        let circle = &mut input.circle.as_mut().unwrap().0;
        circle.center = point(circle.center);
        circle.x = vector(circle.x);
        circle.y = vector(circle.y);
        circle.normal = vector(circle.normal);
        let edges: Vec<_> = circle_pieces(3)
            .into_iter()
            .map(|mut edge| {
                edge.start = point(edge.start);
                edge.mid = point(edge.mid);
                edge.end = point(edge.end);
                let circle = edge.circle.as_mut().unwrap();
                circle.center = point(circle.center);
                circle.axis = vector(circle.axis);
                edge
            })
            .collect();
        assert!(super::prove(&proof(vec![input]), &vec![("Rim".to_owned(), edges)], &[]).is_ok());
    }

    #[test]
    fn a_split_circle_and_following_line_share_the_blend_limit() {
        let circle = circle_input();
        let line = straight_input(20.0);
        let mut edges = circle_pieces(super::LIMIT);
        edges.push(rebuilt(&line));
        let pending = proof(vec![circle, line]);
        let reason = super::prove(&pending, &vec![("Rim".to_owned(), edges)], &[]).unwrap_err();
        assert!(reason.contains("exceeds the blend limit"), "{reason}");
    }

    #[test]
    fn proof_groups_bodies_and_edges_by_first_appearance() {
        let (a, b, c) = (
            straight_input(0.0),
            straight_input(20.0),
            straight_input(30.0),
        );
        let bodies = vec![
            ("A".to_owned(), vec![rebuilt(&a)]),
            ("B".to_owned(), vec![rebuilt(&b), rebuilt(&c)]),
        ];
        let pending = proof(vec![c.clone(), a.clone(), b.clone()]);
        assert_eq!(
            super::prove(&pending, &bodies, &[]).unwrap(),
            vec![
                super::Selection {
                    body: "B".to_owned(),
                    points: vec![c.point, b.point]
                },
                super::Selection {
                    body: "A".to_owned(),
                    points: vec![a.point]
                },
            ]
        );
    }

    #[test]
    fn splitting_keeps_every_edge_check_and_trimmed_group_check() {
        let (a, b) = (straight_input(0.0), straight_input(20.0));
        let bodies = vec![
            ("A".to_owned(), vec![rebuilt(&a)]),
            ("B".to_owned(), vec![rebuilt(&b)]),
        ];
        let pending = proof(vec![a.clone(), b.clone()]);
        for changed in 0..4 {
            let mut bad = bodies.clone();
            match changed {
                0 => bad[1].1[0].end[2] = 9.0,
                1 => bad[1].1[0].length = 11.0,
                2 => bad[1].1[0].start[0] += 1.0,
                _ => bad.push(("Ambiguous".to_owned(), vec![rebuilt(&b)])),
            }
            assert!(super::prove(&pending, &bad, &[]).is_err());
        }
        let mut repeated = pending.clone();
        repeated.edges.push(a);
        assert!(super::prove(&repeated, &bodies, &[])
            .unwrap_err()
            .contains("repeats"));
        let mut tangent = pending.clone();
        tangent.edges[1].tangent = [1.0, 0.0, 0.0];
        assert!(super::prove(&tangent, &bodies, &[]).is_err());
        let mut shortened = bodies.clone();
        shortened[1].1[0].start[2] = 1.0;
        shortened[1].1[0].end[2] = 9.0;
        shortened[1].1[0].length = 8.0;
        assert!(super::prove(&pending, &shortened, &[]).is_err());
        let mut trimmed = pending.clone();
        trimmed.trimmed = true;
        assert_eq!(super::prove(&trimmed, &shortened, &[]).unwrap().len(), 2);
        let mut angle = pending;
        angle.angle_chamfer = true;
        // Bare edges have no perpendicular incident faces to prove at either end.
        assert!(super::prove(&angle, &bodies, &[])
            .unwrap_err()
            .contains("non-perpendicular"));
    }

    #[test]
    fn edge_candidates_are_the_near_rebuilt_edges_of_each_kind_in_every_distinct_combination() {
        let (a, b) = (straight_input(0.0), straight_input(20.0));
        let mut near = rebuilt(&a);
        for point in [&mut near.start, &mut near.end, &mut near.mid] {
            point[0] += 0.5;
        }
        let mut arc = rebuilt(&a);
        arc.length = 12.0;
        let bodies = vec![
            ("A".to_owned(), vec![rebuilt(&b), near.clone(), arc]),
            ("B".to_owned(), vec![rebuilt(&a)]),
        ];
        // The straight edges 0 and 0.5 mm away, nearest first; the arc and the far edge are not.
        let found = super::candidates(&proof(vec![a.clone()]), &bodies, 24).unwrap();
        assert_eq!(
            found,
            vec![
                vec![super::Selection {
                    body: "B".to_owned(),
                    points: vec![a.point]
                }],
                vec![super::Selection {
                    body: "A".to_owned(),
                    points: vec![near.mid]
                }],
            ]
        );
        // Two inputs near the same two edges: only the combinations using both edges.
        let twice = super::candidates(&proof(vec![a.clone(), a.clone()]), &bodies, 24).unwrap();
        assert_eq!(twice.len(), 2);
        // Nothing near enough, or more combinations than allowed: no candidates.
        assert!(super::candidates(&proof(vec![straight_input(50.0)]), &bodies, 24).is_none());
        assert!(super::candidates(&proof(vec![a.clone(), a]), &bodies, 3).is_none());
    }

    #[test]
    fn edge_candidate_work_stops_are_repeatable_with_slow_measurements() {
        use super::super::{
            infer::{self, Fit, Measure},
            History,
        };
        let input = straight_input(0.5);
        let bodies = vec![(
            "Synthetic body".to_owned(),
            vec![rebuilt(&straight_input(0.0)), rebuilt(&straight_input(1.0))],
        )];
        let history = History {
            features: vec![json!({"id":1,"type":"fillet","name":"Treatment","radius":"1 mm"})],
            next_id: 2,
            ..History::default()
        };
        for delay in [
            std::time::Duration::ZERO,
            std::time::Duration::from_millis(2),
        ] {
            for _ in 0..4 {
                let mut measure = |_: &History, _: std::time::Duration| {
                    std::thread::sleep(delay);
                    Fit::Matches(Measure {
                        against: dutchman_core::InferredAgainst::OriginalShape,
                        deviation: None,
                    })
                };
                let result = crate::work::with_limit("edge selection inference", 1, || {
                    infer::edges(
                        &history,
                        0,
                        0,
                        &proof(vec![input.clone()]),
                        &bodies,
                        &mut measure,
                    )
                });
                let why = result.unwrap().unwrap_err();
                assert_eq!(
                    why,
                    "edge selection inference exhausted its work budget of 1 proof steps"
                );
            }
        }
    }

    #[test]
    fn candidates_between_two_parallel_edges_are_picked_on_the_edges_themselves() {
        // Two parallel straight edges 1 mm apart, different lengths, as on a 1 mm land; the
        // source's pick lies halfway between them.
        let long = crate::verify::ReplayedEdge {
            start: [54.0, 0.75, 18.0],
            end: [54.0, 12.25, 18.0],
            mid: [54.0, 6.5, 18.0],
            length: 11.5,
            name: String::new(),
            index: None,
            circle: None,
        };
        let short = crate::verify::ReplayedEdge {
            start: [55.0, 2.0, 18.0],
            end: [55.0, 11.0, 18.0],
            mid: [55.0, 6.5, 18.0],
            length: 9.0,
            name: String::new(),
            index: None,
            circle: None,
        };
        let between = super::Input {
            point: [54.5, 3.75, 18.0],
            ends: ([54.5, 2.0, 18.0], [54.5, 5.5, 18.0]),
            tangent: [0.0, 1.0, 0.0],
            length: 3.5,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let bodies = vec![("B".to_owned(), vec![long.clone(), short.clone()])];
        let found = super::candidates(&proof(vec![between]), &bodies, 24).unwrap();
        assert_eq!(found.len(), 2);
        let picks: Vec<_> = found
            .iter()
            .flat_map(|s| s.iter().flat_map(|s| s.points.clone()))
            .collect();
        assert!(
            picks.contains(&long.mid) && picks.contains(&short.mid),
            "{picks:?}"
        );
        for pick in picks {
            let hits = [&long, &short]
                .iter()
                .filter(|e| super::on_segment(pick, (e.start, e.end)))
                .count();
            assert_eq!(hits, 1, "{pick:?} must lie on exactly one edge");
        }
    }

    #[test]
    fn split_straight_edges_require_complete_unique_coverage() {
        let input = straight_input(0.0);
        let mut a = rebuilt(&input);
        a.end[2] = 4.0;
        a.mid[2] = 2.0;
        a.length = 4.0;
        let mut b = rebuilt(&input);
        b.start[2] = 4.0;
        b.mid[2] = 7.0;
        b.length = 6.0;
        let pending = proof(vec![input]);
        let bodies = vec![("B".to_owned(), vec![a.clone(), b.clone()])];
        let selected = super::prove(&pending, &bodies, &[]).unwrap();
        assert_eq!(selected[0].points, vec![a.mid, b.mid]);
        b.start[2] += 0.1;
        b.length -= 0.1;
        assert!(super::prove(&pending, &vec![("B".to_owned(), vec![a, b])], &[]).is_err());
        let mut duplicate = bodies.clone();
        duplicate.push(("Other".to_owned(), bodies[0].1.clone()));
        assert!(super::prove(&pending, &duplicate, &[]).is_err());
    }

    #[test]
    fn measured_arc_matches_ends_and_carrier_without_matching_display_midpoint() {
        let mut input = circle_input();
        input.ends = ([5.0, 0.0, 10.0], [-5.0, 0.0, 10.0]);
        input.point = [0.0, 5.0, 10.0];
        input.tangent = [-1.0, 0.0, 0.0];
        input.length = 5.0 * std::f64::consts::PI;
        input.circle = None;
        let mut edge = circle_pieces(2).remove(0);
        edge.start = input.ends.0;
        edge.end = input.ends.1;
        edge.mid = [3.0, 4.0, 10.0];
        edge.length = 14.0;
        let carrier = edge.circle.as_mut().unwrap();
        carrier.whole = false;
        carrier.length = input.length;
        let pending = proof(vec![input]);
        assert!(super::measured_open_arc(&pending.edges[0], &edge));
        assert_eq!(
            super::prove(&pending, &vec![("B".to_owned(), vec![edge.clone()])], &[]).unwrap()[0]
                .points,
            vec![edge.mid]
        );
        edge.mid[1] = -4.0;
        assert!(!super::measured_open_arc(&pending.edges[0], &edge));
    }

    #[test]
    fn split_chain_handles_noise_reversal_and_rejects_ambiguous_coverage() {
        let input = straight_input(0.0);
        let piece = |a: f64, b: f64| {
            let mut edge = rebuilt(&input);
            edge.start[2] = a;
            edge.end[2] = b;
            edge.mid[2] = (a + b) / 2.0;
            edge.length = (b - a).abs();
            edge
        };
        let edges = vec![piece(3.0, -1e-9), piece(7.0, 3.0), piece(10.0 + 1e-9, 7.0)];
        let bodies = vec![("B".to_owned(), edges.clone())];
        let mut pending = proof(vec![input.clone()]);
        assert_eq!(
            super::prove(&pending, &bodies, &[]).unwrap()[0].points,
            edges.iter().map(|e| e.mid).collect::<Vec<_>>()
        );
        for pieces in [
            vec![piece(0.0, 6.0), piece(4.0, 10.0)],
            vec![piece(0.0, 10.0), piece(2.0, 4.0)],
            vec![piece(-0.01, 3.0), piece(3.0, 10.0)],
        ] {
            assert!(
                super::straight_chain(&input, &vec![("B".to_owned(), pieces)])
                    .unwrap()
                    .is_none()
            );
        }
        let mut ambiguous = bodies.clone();
        ambiguous.push(("Other".to_owned(), vec![rebuilt(&input)]));
        assert!(super::straight_chain(&input, &ambiguous).is_err());
        let many = (0..=super::LIMIT)
            .map(|i| {
                let n = (super::LIMIT + 1) as f64;
                piece(10.0 * i as f64 / n, 10.0 * (i + 1) as f64 / n)
            })
            .collect();
        assert!(super::straight_chain(&input, &vec![("B".to_owned(), many)]).is_err());
        pending.path = true;
        assert!(super::prove(&pending, &bodies, &[]).is_err());
        pending.path = false;
        pending.trimmed = true;
        let selected = super::prove(&pending, &bodies, &[]).unwrap();
        assert_eq!(selected[0].points, vec![input.point]);
        pending.trimmed = false;
        pending.unequal = Some(unequal(super::Second::Distance(2.0), Vec::new()));
        assert!(super::prove(&pending, &bodies, &[]).is_err());
        pending.unequal = None;
        pending.angle_chamfer = true;
        assert!(super::prove(&pending, &bodies, &[]).is_err());
    }

    #[test]
    fn measured_arcs_reject_noisy_complements_and_keep_the_correct_half() {
        let mut input = circle_input();
        input.ends = ([5.0, 0.0, 10.0], [-5.0, 0.0, 10.0]);
        input.point = [0.0, 5.0, 10.0];
        input.length = 5.0 * std::f64::consts::PI;
        input.circle = None;
        let mut edge = circle_pieces(2).remove(0);
        edge.start = input.ends.0;
        edge.end = input.ends.1;
        edge.mid = [3.0, 4.0, 10.0];
        edge.length = 15.0;
        edge.circle.as_mut().unwrap().whole = false;
        edge.circle.as_mut().unwrap().length = input.length;
        let mut wrong = edge.clone();
        wrong.start[1] = 1e-8;
        wrong.mid = [0.0, -5.0, 10.0];
        assert!(!super::measured_open_arc(&input, &wrong));
        let pending = proof(vec![input.clone()]);
        assert!(pending.needs_circle_carriers());
        assert_eq!(
            super::prove(
                &pending,
                &vec![("B".to_owned(), vec![wrong, edge.clone()])],
                &[]
            )
            .unwrap()[0]
                .points,
            vec![edge.mid]
        );
        std::mem::swap(&mut edge.start, &mut edge.end);
        assert!(super::measured_open_arc(&input, &edge));
        edge.circle = None;
        assert!(!super::measured_open_arc(&input, &edge));
        assert!(super::prove(&pending, &vec![("B".to_owned(), vec![edge.clone()])], &[]).is_err());
        edge.mid = input.point;
        assert!(super::prove(&pending, &vec![("B".to_owned(), vec![edge])], &[]).is_ok());
    }

    #[test]
    fn measured_arcs_accept_major_and_shallow_arcs() {
        for (radius, sweep) in [
            (5.0, 1.5 * std::f64::consts::PI),
            (1000.0, 5.0_f64.to_radians()),
        ] {
            let at = |a: f64| [radius * a.cos(), radius * a.sin(), 10.0];
            let mut input = circle_input();
            input.ends = (at(0.0), at(sweep));
            input.point = at(sweep / 2.0);
            input.point[0] += 1e-9;
            input.length = radius * sweep;
            input.circle = None;
            let mut edge = circle_pieces(2).remove(0);
            edge.start = input.ends.0;
            edge.end = input.ends.1;
            edge.mid = at(sweep * 0.4);
            edge.length = input.length;
            let carrier = edge.circle.as_mut().unwrap();
            carrier.radius = radius;
            carrier.whole = false;
            carrier.length = input.length;
            assert!(super::measured_open_arc(&input, &edge));
        }
    }

    #[test]
    fn main_split_straight_edges_require_complete_unique_coverage() {
        let input = straight_input(0.0);
        let mut a = rebuilt(&input);
        a.end[2] = 4.0;
        a.mid[2] = 2.0;
        a.length = 4.0;
        let mut b = rebuilt(&input);
        b.start[2] = 4.0;
        b.mid[2] = 7.0;
        b.length = 6.0;
        let pending = proof(vec![input]);
        let bodies = vec![("B".to_owned(), vec![a.clone(), b.clone()])];
        let selected = super::prove(&pending, &bodies, &[]).unwrap();
        assert_eq!(selected[0].points, vec![a.mid, b.mid]);
        b.start[2] += 0.1;
        b.length -= 0.1;
        assert!(super::prove(&pending, &vec![("B".to_owned(), vec![a, b])], &[]).is_err());
        let mut duplicate = bodies.clone();
        duplicate.push(("Other".to_owned(), bodies[0].1.clone()));
        assert!(super::prove(&pending, &duplicate, &[]).is_err());
    }

    #[test]
    fn main_measured_arc_matches_ends_and_carrier_without_matching_display_midpoint() {
        let mut input = circle_input();
        input.ends = ([5.0, 0.0, 10.0], [-5.0, 0.0, 10.0]);
        input.point = [0.0, 5.0, 10.0];
        input.tangent = [-1.0, 0.0, 0.0];
        input.length = 5.0 * std::f64::consts::PI;
        input.circle = None;
        let mut edge = circle_pieces(2).remove(0);
        edge.start = input.ends.0;
        edge.end = input.ends.1;
        edge.mid = [3.0, 4.0, 10.0];
        edge.length = 14.0;
        let carrier = edge.circle.as_mut().unwrap();
        carrier.whole = false;
        carrier.length = input.length;
        let pending = proof(vec![input]);
        assert!(super::measured_open_arc(&pending.edges[0], &edge));
        assert_eq!(
            super::prove(&pending, &vec![("B".to_owned(), vec![edge.clone()])], &[]).unwrap()[0]
                .points,
            vec![edge.mid]
        );
        edge.mid[1] = -4.0;
        assert!(!super::measured_open_arc(&pending.edges[0], &edge));
    }

    #[test]
    fn stored_ends_may_miss_the_rebuilt_ones_by_the_tolerance_of_the_source() {
        const OFF: f64 = 1e-5;
        let selected = |input: &super::Input, edge: &crate::verify::ReplayedEdge| {
            super::prove(
                &proof(vec![input.clone()]),
                &vec![("B".to_owned(), vec![edge.clone()])],
                &[],
            )
        };
        let line = straight_input(0.0);
        // A quarter circle, reported with the length of its displayed polyline.
        let mut arc = circle_input();
        arc.ends = ([5.0, 0.0, 10.0], [0.0, 5.0, 10.0]);
        arc.point = super::scale([1.0, 1.0, 0.0], 5.0 * std::f64::consts::FRAC_1_SQRT_2);
        arc.point[2] = 10.0;
        arc.tangent = super::scale([-1.0, 1.0, 0.0], std::f64::consts::FRAC_1_SQRT_2);
        arc.length = 2.5 * std::f64::consts::PI;
        arc.circle = None;
        for (mut input, along) in [(line, [0.0, 0.0, 1.0]), (arc, [-1.0, 0.0, 0.0])] {
            let mut edge = rebuilt(&input);
            if !input.straight {
                edge.length -= 1e-3;
            }
            edge.end = super::add(edge.end, super::scale(along, OFF));
            // The source states no tolerance.
            let refused = selected(&input, &edge).unwrap_err();
            assert!(refused.contains("has other ends"), "{refused}");
            input.slack = OFF;
            assert_eq!(
                selected(&input, &edge).unwrap()[0].points,
                vec![input.point]
            );
            // The same ends, the other way around.
            let mut turned = edge.clone();
            std::mem::swap(&mut turned.start, &mut turned.end);
            assert!(selected(&input, &turned).is_ok());
            // Further out than the source allows.
            let mut far = edge.clone();
            far.end = super::add(far.end, super::scale(along, OFF));
            assert!(selected(&input, &far).is_err());
            // Another middle: the curve itself ends elsewhere.
            let mut shifted = edge.clone();
            shifted.mid = super::add(shifted.mid, super::scale(input.tangent, OFF));
            assert!(selected(&input, &shifted).is_err());
            // A sweep path runs between the source's own ends.
            let mut path = proof(vec![input.clone()]);
            path.path = true;
            assert!(super::prove(&path, &vec![("B".to_owned(), vec![edge])], &[]).is_err());
        }
    }

    #[test]
    fn a_refused_midpoint_says_which_proof_failed() {
        let (a, b) = (straight_input(0.0), straight_input(20.0));
        let pending = proof(vec![a.clone()]);
        let reason =
            |bodies: &super::ReplayedBodies| super::prove(&pending, bodies, &[]).unwrap_err();
        // No rebuilt edge nearby: the body rebuilt before the blend differs from the source.
        let far = reason(&vec![("B".to_owned(), vec![rebuilt(&b)])]);
        assert!(far.contains("no rebuilt edge passes through it"), "{far}");
        assert!(far.contains("20.0 mm away"), "{far}");
        assert!(far.contains("differs from the source"), "{far}");
        // An edge just off the midpoint is the tolerance, not a different body.
        let mut off = rebuilt(&a);
        off.start[0] += 1e-4;
        off.end[0] += 1e-4;
        off.mid[0] += 1e-4;
        let close = reason(&vec![("A".to_owned(), vec![off])]);
        assert!(close.contains("outside the"), "{close}");
        assert!(!close.contains("differs"), "{close}");
        // Two rebuilt edges through the midpoint are ambiguous.
        let two = reason(&vec![("A".to_owned(), vec![rebuilt(&a), rebuilt(&a)])]);
        assert!(two.contains("more than one rebuilt edge"), "{two}");
        // One edge through it that is not the input edge.
        let mut longer = rebuilt(&a);
        longer.end[2] = 12.0;
        longer.length = 12.0;
        let shape = reason(&vec![("A".to_owned(), vec![longer.clone()])]);
        assert!(shape.contains("has other ends"), "{shape}");
        // A curved input edge through the same ends and midpoint, longer than the input arc.
        let mut curved = proof(vec![super::Input {
            straight: false,
            circle: None,
            slack: 0.0,
            curve: None,
            length: 12.0,
            ..a.clone()
        }]);
        let mut arc = rebuilt(&a);
        arc.length = 13.0;
        assert!(
            super::prove(&curved, &vec![("A".to_owned(), vec![arc.clone()])], &[])
                .unwrap_err()
                .contains("another length")
        );
        // SolidCraft's polyline length of the same arc is shorter than the arc, longer than
        // the chord.
        arc.length = 11.0;
        let arcs = vec![("A".to_owned(), vec![arc.clone()])];
        assert!(super::prove(&curved, &arcs, &[]).is_ok());
        // A curved rebuilt edge through a straight input edge's midpoint.
        let bent = reason(&arcs);
        assert!(bent.contains("not the same kind"), "{bent}");
        curved.edges[0].length = 11.0;
        assert!(super::prove(&curved, &arcs, &[]).is_ok());
        let mut skew = pending.clone();
        skew.edges[0].tangent = [1.0, 0.0, 0.0];
        assert!(
            super::prove(&skew, &vec![("A".to_owned(), vec![rebuilt(&a)])], &[])
                .unwrap_err()
                .contains("along its tangent")
        );
        assert!(super::prove(&pending, &vec![], &[])
            .unwrap_err()
            .contains("no edges"));
    }

    #[test]
    fn a_rebuilt_arc_is_proven_from_its_display_polyline_length() {
        // A quarter circle of radius 3 mm; SolidCraft measures it along four chords.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let (point, ends, tangent) = (
            [3.0 * h, 3.0 * h, 0.0],
            ([3.0, 0.0, 0.0], [0.0, 3.0, 0.0]),
            [-h, h, 0.0],
        );
        let length = super::arc_length(point, ends, tangent).unwrap();
        assert!((length - 1.5 * std::f64::consts::PI).abs() < 1e-9);
        let input = super::Input {
            point,
            ends,
            tangent,
            length,
            straight: false,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let polyline = 24.0 * (std::f64::consts::PI / 16.0).sin();
        let edge = |length: f64| crate::verify::ReplayedEdge {
            start: ends.0,
            end: ends.1,
            mid: point,
            length,
            name: String::new(),
            index: None,
            circle: None,
        };
        let pending = proof(vec![input]);
        for fits in [polyline, length] {
            assert!(super::prove(&pending, &vec![("A".to_owned(), vec![edge(fits)])], &[]).is_ok());
        }
        for wrong in [length * 1.01, 3.0 * 2f64.sqrt()] {
            assert!(
                super::prove(&pending, &vec![("A".to_owned(), vec![edge(wrong)])], &[]).is_err()
            );
        }
    }

    #[test]
    fn a_blend_refused_for_its_tangent_chains_takes_its_listed_edges_only() {
        let why = "feature \"Round\" failed: synthetic: a blend past its faces (tangent \
            propagation blended the picked edges' tangent chain with them; with it off, \
            tangent_chain: false, only the picked edges are blended)";
        let round = json!({"name": "Round", "type": "fillet", "edges": [[0, 0, 0], [1, 0, 0]],
            "style": {"type": "constant"}});
        let mut features = vec![json!({"name": "Base", "type": "extrude"}), round.clone()];
        let none = std::collections::BTreeMap::new();
        assert_eq!(super::blend_listed_edges(&mut features, &none, why), [1]);
        assert_eq!(features[1]["tangent_chain"], false);
        // Once is all there is to try.
        assert!(super::blend_listed_edges(&mut features, &none, why).is_empty());
        for (key, value) in [
            ("edges", json!([[0, 0, 0]])),
            ("style", json!({"type": "variable"})),
            ("type", json!("hole")),
        ] {
            let mut other = round.clone();
            other[key] = value;
            let mut features = vec![other.clone()];
            assert!(super::blend_listed_edges(&mut features, &none, why).is_empty());
            assert_eq!(features, [other]);
        }
        let mut features = vec![round];
        let another = "feature \"Round\" failed: the blend is larger than its faces";
        assert!(super::blend_listed_edges(&mut features, &none, another).is_empty());
    }

    #[test]
    fn the_blends_of_one_source_step_take_their_listed_edges_together() {
        let why = "feature \"Round\" failed: synthetic (with it off, tangent_chain: false, only \
            the picked edges are blended)";
        let blend = |id: u64, name: &str, edges: usize| {
            json!({"id": id, "name": name, "type": "fillet",
                "edges": vec![json!([0, 0, 0]); edges]})
        };
        let mut features = vec![
            blend(1, "Earlier", 2),
            blend(2, "Round", 2),
            blend(3, "Round (2)", 1),
        ];
        let sources = [(1, 0), (2, 1), (3, 1)].into_iter().collect();
        assert_eq!(
            super::blend_listed_edges(&mut features, &sources, why),
            [1, 2]
        );
        assert_eq!(features[2]["tangent_chain"], false);
        assert!(features[0].get("tangent_chain").is_none());
    }

    #[test]
    fn a_proof_runs_again_after_blends_take_their_listed_edges() {
        let mut listed = Vec::new();
        let mut chained = true;
        let fit = super::with_listed_blends(
            &mut chained,
            &mut listed,
            |chained, why| match std::mem::take(chained) {
                true => vec![why.to_owned()],
                false => Vec::new(),
            },
            |chained| match *chained {
                true => Err("refused".to_owned()),
                false => Ok(super::Fit::Unknown),
            },
        );
        assert!(matches!(fit, Ok(super::Fit::Unknown)));
        assert_eq!(listed, ["refused"]);
        // A refusal that nothing can change is returned once.
        let fit = super::with_listed_blends(
            &mut chained,
            &mut listed,
            |_, _| Vec::new(),
            |_| Ok(super::Fit::Differs("another".to_owned())),
        );
        assert!(matches!(fit, Ok(super::Fit::Differs(why)) if why == "another"));
    }

    #[test]
    fn tangent_chain_keeps_straight_and_curved_picks_with_polyline_lengths() {
        // A tangent chain can contain both a line and an arc left by an earlier round.
        // SolidCraft reports the arc length as display chords, not its analytic length.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let arc = super::Input {
            point: [6.0 * h, 6.0 * h, 0.0],
            ends: ([6.0, 0.0, 0.0], [0.0, 6.0, 0.0]),
            tangent: [-h, h, 0.0],
            length: 3.0 * std::f64::consts::PI,
            straight: false,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let line = super::Input {
            point: [6.0, -4.0, 0.0],
            ends: ([6.0, -8.0, 0.0], arc.ends.0),
            tangent: [0.0, 1.0, 0.0],
            length: 8.0,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let mut replayed_arc = rebuilt(&arc);
        replayed_arc.length = 48.0 * (std::f64::consts::PI / 16.0).sin();
        // Reversing a replayed edge must not reverse or replace the source selection.
        std::mem::swap(&mut replayed_arc.start, &mut replayed_arc.end);
        let bodies = vec![(
            "Rounded body".to_owned(),
            vec![rebuilt(&line), replayed_arc],
        )];
        let pending = proof(vec![arc.clone(), line.clone()]);
        assert_eq!(
            super::prove(&pending, &bodies, &[]).unwrap(),
            vec![super::Selection {
                body: "Rounded body".to_owned(),
                points: vec![arc.point, line.point],
            }]
        );
        // Every expanded chain member still needs proof, even when the initial pick fits.
        let mut missing = bodies.clone();
        let _ = missing[0].1.pop();
        assert!(super::prove(&pending, &missing, &[])
            .unwrap_err()
            .contains("no rebuilt edge"));
        let mut duplicate = bodies.clone();
        duplicate.push(("Other body".to_owned(), vec![rebuilt(&arc)]));
        assert!(super::prove(&pending, &duplicate, &[])
            .unwrap_err()
            .contains("more than one"));
    }

    #[test]
    fn unsupported_radius_laws_never_reach_body_splitting() {
        for radius in [
            json!({"kind": "variable"}),
            json!({"kind": "asymmetric"}),
            json!({"kind": "unresolved"}),
            json!({"kind": "setback"}),
        ] {
            let model = json!({});
            let mut ctx = Context::testing(&model);
            let feature = json!({"name": "Treatment", "definition": {"kind": "operation", "value": {"kind": "fillet", "value": {"groups": [{"radius": radius}]}}}});
            let error = super::map(
                &feature,
                super::super::operation(&feature),
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap_err();
            assert!(error.contains("not supported yet"), "{error}");
            assert!(ctx.blends.is_empty());
            assert!(ctx.extra.is_empty());
        }
    }

    /// Input edges of blend `f`: `a` along x and `b` along y from its end, and `p` and `q`, two
    /// halves of one straight line that run on smoothly into each other.
    fn blend_edges() -> Value {
        let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
        let line = |edge: &str, start: [f64; 3], end: [f64; 3]| {
            let mid = [0, 1, 2].map(|i| (start[i] + end[i]) / 2.0);
            json!({"edge": edge, "start": p(start), "end": p(end), "interior": p(mid),
                "tangent": p([0, 1, 2].map(|i| end[i] - start[i])), "faces": []})
        };
        json!({"feature_input_topologies": [{"id": "st", "input_of": "f",
            "edges": ["a", "b", "p", "q"],
            "edge_geometry": [line("a", [0.0; 3], [10.0, 0.0, 0.0]),
                line("b", [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]),
                line("p", [0.0, 20.0, 0.0], [5.0, 20.0, 0.0]),
                line("q", [5.0, 20.0, 0.0], [10.0, 20.0, 0.0])],
            "bodies": [], "faces": [], "vertices": []}]})
    }

    #[test]
    fn recover_historical_blend_geometry_only_when_unique() {
        // Synthetic CADIR snapshots: an unchanged body's earlier input edge.
        for evidence in ["identity", "ends", "faces"] {
            for ambiguous in [false, true] {
                let mut model = blend_edges();
                let mut before = model["feature_input_topologies"][0].clone();
                before["id"] = json!("before");
                before["input_of"] = json!("earlier");
                before["bodies"] = json!(["body"]);
                before["body_writers"] = json!([{"body":"body","writer":"base"}]);
                let mut sample = before["edge_geometry"][0].clone();
                sample["faces"] = json!(["left", "right"]);
                if evidence != "identity" {
                    sample["edge"] = json!("renamed");
                }
                before["edges"] = json!([sample["edge"].clone()]);
                before["edge_geometry"] = json!([sample.clone()]);
                if ambiguous {
                    let mut second = sample.clone();
                    second["edge"] = json!("other");
                    before["edges"].as_array_mut().unwrap().push(json!("other"));
                    before["edge_geometry"].as_array_mut().unwrap().push(second);
                }
                let state = &mut model["feature_input_topologies"][0];
                state["bodies"] = before["bodies"].clone();
                state["body_writers"] = before["body_writers"].clone();
                state["edge_geometry"] = match evidence {
                    "ends" => json!([{"edge":"a", "interior":{"x":5,"y":0,"z":0},
                        "start":sample["start"],"end":sample["end"],"faces":[]}]),
                    "faces" => json!([{"edge":"a", "interior":{"x":5,"y":0,"z":0},
                        "faces":["right","left"]}]),
                    _ => json!([]),
                };
                model["features"] = json!([{"id":"earlier","ordinal":1}]);
                model["feature_input_topologies"]
                    .as_array_mut()
                    .unwrap()
                    .push(before);
                let feature = json!({"id":"f","ordinal":2});
                let ctx = Context::testing(&model);
                let result = historical(&feature, &picks(&["a"]), &ctx);
                // With identity only, an unrelated edge is not a second match.
                assert_eq!(
                    result.is_ok(),
                    !ambiguous || evidence == "identity",
                    "{evidence}"
                );
                model["feature_input_topologies"][1]["body_writers"][0]["writer"] =
                    json!("changed");
                assert!(historical(&feature, &picks(&["a"]), &Context::testing(&model)).is_err());
            }
        }
    }

    #[test]
    fn recovered_samples_preserve_partial_evidence() {
        let mut model = blend_edges();
        let mut before = model["feature_input_topologies"][0].clone();
        before["id"] = json!("before");
        before["input_of"] = json!("earlier");
        before["bodies"] = json!(["body"]);
        before["body_writers"] = json!([{"body":"body","writer":"base"}]);
        let mut sample = before["edge_geometry"][0].clone();
        sample["faces"] = json!(["left", "right"]);
        sample["curve_kind"] = json!("line");
        before["edge_geometry"] = json!([sample.clone()]);
        let state = &mut model["feature_input_topologies"][0];
        state["bodies"] = before["bodies"].clone();
        state["body_writers"] = before["body_writers"].clone();
        model["features"] = json!([{"id":"earlier","ordinal":1}]);
        model["feature_input_topologies"]
            .as_array_mut()
            .unwrap()
            .push(before);
        let ctx = Context::testing(&model);
        let feature = json!({"id":"f","ordinal":2});
        let state = &model["feature_input_topologies"][0];
        let mut partial = sample.clone();
        partial.as_object_mut().unwrap().remove("tangent");
        assert!(recover_sample(&feature, state, &json!("a"), Some(&partial), &ctx).is_some());
        for (key, value) in [
            ("start", json!({"x":80,"y":90,"z":70})),
            ("end", json!({"x":80,"y":90,"z":70})),
            ("interior", json!({"x":80,"y":90,"z":70})),
            ("faces", json!(["other", "right"])),
            ("curve_kind", json!("circle")),
        ] {
            let mut contradictory = partial.clone();
            contradictory[key] = value;
            assert!(
                recover_sample(&feature, state, &json!("a"), Some(&contradictory), &ctx).is_none(),
                "{key}"
            );
        }
    }

    #[test]
    fn a_closed_angle_chamfer_keeps_short_edges_and_selection_order() {
        // Generic tabbed prism, built here rather than copied from a source design.
        // The two 2 mm shoulders are shorter than the 3 mm chamfer setback.
        let vertices = [
            [0.0, 0.0, 12.0],
            [2.0, 0.0, 12.0],
            [2.0, -10.0, 12.0],
            [18.0, -10.0, 12.0],
            [18.0, 0.0, 12.0],
            [20.0, 0.0, 12.0],
            [20.0, 40.0, 12.0],
            [0.0, 40.0, 12.0],
        ];
        let edges: Vec<_> = (0..8)
            .map(|i| line(vertices[i], vertices[(i + 1) % 8]))
            .collect();
        let ids: Vec<_> = (0..8).map(|i| format!("e{i}")).collect();
        let point = |p: [f64; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let geometry: Vec<_> = edges
            .iter()
            .zip(&ids)
            .map(|(edge, id)| {
                json!({"edge": id, "start": point(edge.start), "end": point(edge.end),
                    "interior": point(edge.mid),
                    "tangent": point(super::sub(edge.end, edge.start)), "faces": []})
            })
            .collect();
        let model = json!({"feature_input_topologies": [{"id": "st", "input_of": "f",
            "edges": ids, "edge_geometry": geometry, "bodies": [], "faces": [], "vertices": []}]});
        // Exercise the original order and its reverse, with unrelated replay enumeration.
        for reverse in [false, true] {
            let mut selection = ids.clone();
            if reverse {
                selection.reverse();
            }
            let feature = json!({"id": "f"});
            let group = json!({"edges": {"kind": "historical", "value": {
                "state": "st", "edges": selection}}, "spec": {"kind": "distance_angle",
                "distance": 3.0, "angle": std::f64::consts::FRAC_PI_4}});
            let mut ctx = Context::testing(&model);
            let (mapped, pending) = super::group(
                &feature,
                "chamfer",
                &group,
                &mut ctx,
                &mut dutchman_core::Report::default(),
                false,
            )
            .unwrap();
            assert_eq!(mapped["distance"], "3 mm");
            assert!(mapped.get("angle").is_none());
            assert!(mapped.get("distance2").is_none());
            assert!(mapped.get("flip").is_none());
            assert!(pending.angle_chamfer);
            assert!(pending.unequal.is_none());
            let mut expected: Vec<_> = edges.iter().map(|edge| edge.mid).collect();
            if reverse {
                expected.reverse();
            }
            assert_eq!(mapped["edges"], json!(expected));
            let mut rebuilt = edges.clone();
            // Vertical edges supply the third perpendicular direction at each vertex.
            rebuilt.extend(vertices.map(|p| line(p, [p[0], p[1], 0.0])));
            rebuilt.reverse();
            let bodies = vec![("Prism".to_owned(), rebuilt)];
            let proven = super::prove(&pending, &bodies, &[]).unwrap();
            assert_eq!(proven.len(), 1);
            assert_eq!(proven[0].points, expected);
        }
    }

    #[test]
    fn an_offset_face_chamfer_is_refused_where_its_faces_are_not_proven_square() {
        let mut pending = proof(vec![hole_top()]);
        pending.offset_chamfer = true;
        let bodies = vec![holed("A")];
        let error = super::prove(&pending, &bodies, &[]).unwrap_err();
        assert_eq!(error, super::OFFSET_SQUARE);
        assert!(super::prove(&pending, &bodies, &[hole_faces()]).is_ok());

        let mut straight = proof(vec![front_input()]);
        straight.offset_chamfer = true;
        let bare = vec![("unit cube".to_owned(), vec![front_edge()])];
        let error = super::prove(&straight, &bare, &[]).unwrap_err();
        assert_eq!(error, super::OFFSET_SQUARE);
    }

    #[test]
    fn only_offset_faces_are_read_from_a_chamfer_measure() {
        let groups = |measure: &str| {
            [json!({"edges": picks(&["e"]), "measure": measure,
                "spec": {"kind": "distance", "distance": 1.0}})]
        };
        let definition = json!({});
        assert!(super::refuse_unmodeled(&definition, "chamfer", &groups("offset_faces")).is_ok());
        assert!(super::refuse_unmodeled(&definition, "chamfer", &groups("chord")).is_err());
        assert!(super::refuse_unmodeled(&definition, "fillet", &groups("offset_faces")).is_err());
    }

    /// Offsetting two faces by one distance leaves that distance along them only where they
    /// meet square, on an edge picked by its witness carrier too.
    #[test]
    fn an_offset_face_chamfer_on_a_carried_edge_needs_square_faces() {
        let document = blend_edges();
        let edges = json!({"kind": "carrier_edge", "value": {"edges": [{"curve": {
            "kind": "line", "origin": {"x": 0.0, "y": 0.0, "z": 5.0},
            "direction": {"x": 1.0, "y": 0.0, "z": 0.0}}}]}});
        let chamfer = |spec: Value| {
            super::group(
                &json!({"id": "f"}),
                "chamfer",
                &json!({"edges": edges, "measure": "offset_faces", "spec": spec}),
                &mut Context::testing(&document),
                &mut dutchman_core::Report::default(),
                false,
            )
            .unwrap()
        };
        let (mapped, equal) = chamfer(json!({"kind": "distance", "distance": 1.0}));
        assert_eq!(mapped["distance"], "1 mm");
        // The angle opens from the face that takes the distance; which one that is waits for the
        // final body, as for every chamfer with two sizes.
        let (mapped, angled) = chamfer(json!({"kind": "distance_angle", "distance": 2.0,
            "angle": std::f64::consts::FRAC_PI_6}));
        assert_eq!(mapped["distance"], "2 mm");
        assert_eq!(mapped["angle"], "30 deg");
        assert!(angled.unequal.is_some());
        // The side faces run down from the edge, straight or leaning by `lean`.
        let prism = |lean: f64| {
            vec![(
                "Prism".to_owned(),
                vec![
                    line([0.0, 0.0, 5.0], [10.0, 0.0, 5.0]),
                    line([0.0, 0.0, 5.0], [0.0, 10.0, 5.0]),
                    line([10.0, 0.0, 5.0], [10.0, 10.0, 5.0]),
                    line([0.0, 0.0, 5.0], [0.0, lean, 0.0]),
                    line([10.0, 0.0, 5.0], [10.0, lean, 0.0]),
                ],
            )]
        };
        for pending in [equal, angled] {
            let square = super::prove(&pending, &prism(0.0), &[]).unwrap();
            assert_eq!(square[0].points, vec![[5.0, 0.0, 5.0]]);
            let slanted = super::prove(&pending, &prism(3.0), &[]).unwrap_err();
            assert_eq!(slanted, super::OFFSET_SQUARE);
        }
    }

    /// Where the faces meet square, an offset face leaves the distance along the other face, and
    /// the angle gives the second setback from it as for distances along the faces.
    #[test]
    fn an_offset_face_chamfer_keeps_its_angle_on_square_faces_only() {
        let document = blend_edges();
        let edges = json!({"kind": "carrier_edge", "value": {"edges": [{"curve": {
            "kind": "line", "origin": {"x": 0.0, "y": 0.0, "z": 5.0},
            "direction": {"x": 1.0, "y": 0.0, "z": 0.0}}}]}});
        let (mapped, pending) = super::group(
            &json!({"id": "f"}),
            "chamfer",
            &json!({"edges": edges, "measure": "offset_faces", "spec": {"kind": "distance_angle",
                "distance": 1.0, "angle": std::f64::consts::FRAC_PI_6}}),
            &mut Context::testing(&document),
            &mut dutchman_core::Report::default(),
            false,
        )
        .unwrap();
        assert_eq!(mapped["distance"], "1 mm");
        assert_eq!(mapped["angle"], "30 deg");
        assert!(pending.offset_chamfer);
        assert!(pending.unequal.is_some());
        let prism = |lean: f64| {
            vec![(
                "Prism".to_owned(),
                vec![
                    line([0.0, 0.0, 5.0], [10.0, 0.0, 5.0]),
                    line([0.0, 0.0, 5.0], [0.0, 10.0, 5.0]),
                    line([10.0, 0.0, 5.0], [10.0, 10.0, 5.0]),
                    line([0.0, 0.0, 5.0], [0.0, lean, 0.0]),
                    line([10.0, 0.0, 5.0], [10.0, lean, 0.0]),
                ],
            )]
        };
        let square = super::prove(&pending, &prism(0.0), &[]).unwrap();
        assert_eq!(square[0].points, vec![[5.0, 0.0, 5.0]]);
        let slanted = super::prove(&pending, &prism(3.0), &[]).unwrap_err();
        assert_eq!(slanted, super::OFFSET_SQUARE);
    }

    fn picks(edges: &[&str]) -> Value {
        json!({"kind": "historical", "value": {"state": "st", "edges": edges, "native": "n"}})
    }

    fn rounded(edges: &[&str], radius: f64) -> Value {
        json!({"edges": picks(edges), "radius": {"kind": "constant", "radius": radius}})
    }

    /// Fusion's retained set records: one set per entry of `sets`, each its tangent-chain and
    /// curvature-continuity flags where the source states them.
    fn set_records(key: &str, sets: &[(Option<bool>, Option<bool>)]) -> Value {
        let sets: Vec<Value> = sets
            .iter()
            .enumerate()
            .map(|(index, (chain, g2))| {
                let mut set = json!({"record_index": index, "group_record_index": index});
                if let Some(chain) = chain {
                    set["tangent_chain"] = json!(chain);
                }
                if let Some(g2) = g2 {
                    set["curvature_continuity"] = json!(g2);
                }
                set
            })
            .collect();
        json!({key: json!({"form": "current", "rolling_ball_corner": true, "sets": sets}).to_string()})
    }

    /// Blend `f` of `kind` with `groups` and `properties`, mapped against [`blend_edges`]: its
    /// main feature and the extra features before it, or the refusal, with nothing left pending.
    fn blend(
        kind: &str,
        groups: Value,
        properties: Value,
        target: Option<crate::SolidCraftVersion>,
    ) -> Result<(Value, Vec<Value>), String> {
        let model = blend_edges();
        let mut ctx = Context::testing(&model);
        if let Some(target) = target {
            ctx.target_version = target;
        }
        let feature = json!({"id": "f", "name": "Treatment", "definition": {"kind": "operation",
            "value": {"kind": kind, "value": {"groups": groups}}}, "dependencies": [],
            "source_properties": properties, "source_content": [], "outputs": [], "ordinal": 0});
        let mapped = super::map(
            &feature,
            super::super::operation(&feature),
            &mut ctx,
            &mut dutchman_core::Report::default(),
        );
        if mapped.is_err() {
            assert!(ctx.blends.is_empty() && ctx.extra.is_empty());
        }
        mapped.map(|main| (main, ctx.extra.clone()))
    }

    /// The loss code a refusal carries in the import report.
    fn code(reason: &str) -> Option<String> {
        let mut notes = dutchman_core::Report::default();
        super::super::refusal::report(&json!({"name": "Treatment"}), reason, &mut notes);
        notes.losses().first().and_then(|loss| loss.code.clone())
    }

    /// The top front edge of a cube, between its top (Z = 10) and front (Y = 0) faces.
    fn two_faced_model(front: Value) -> Value {
        let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
        json!({"feature_input_topologies": [{"id": "st", "input_of": "f",
            "edges": ["a"], "faces": ["top", "front"], "bodies": [], "vertices": [],
            "edge_geometry": [{"edge": "a", "faces": ["top", "front"],
                "start": p([0.0, 0.0, 10.0]), "end": p([10.0, 0.0, 10.0]),
                "interior": p([5.0, 0.0, 10.0]), "tangent": p([1.0, 0.0, 0.0])}],
            "face_geometry": [
                {"face": "top", "reversed": false,
                    "surface": {"kind": "plane", "origin": p([0.0, 0.0, 10.0]), "normal": p([0.0, 0.0, 1.0])}},
                {"face": "front", "reversed": true, "surface": front}]}]})
    }

    #[test]
    fn a_chamfer_reference_face_reads_shared_rows_as_whole_rows() {
        let front = json!({"kind": "plane", "origin": {"x": 0.0, "y": 0.0, "z": 0.0},
            "normal": {"x": 0.0, "y": 1.0, "z": 0.0}});
        let whole = two_faced_model(front);
        let mut shared = whole.clone();
        let mut entries = Vec::new();
        for key in ["edge_geometry", "face_geometry"] {
            let list = &mut shared["feature_input_topologies"][0][key];
            let held: Vec<usize> = list
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| {
                    entries.push(entry.clone());
                    entries.len() - 1
                })
                .collect();
            *list = json!({ "parts": held });
        }
        shared[dutchman_core::state_parts::ARENA] = Value::Array(entries);
        let feature = json!({"id": "f"});
        let selection = picks(&["a"]);
        let reference = json!({"kind": "historical", "value": {"state": "st", "faces": ["front"]}});
        let planes = |model: &Value| {
            let ctx = Context::testing(model);
            let (inputs, _) = super::historical(&feature, &selection, &ctx).unwrap();
            super::first_planes(&feature, &json!({}), &reference, &selection, &inputs, &ctx)
                .unwrap()
        };
        assert_eq!(planes(&shared), planes(&whole));
    }

    #[test]
    fn a_chamfer_reference_face_orders_the_planes_of_its_edge() {
        let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
        let front = json!({"kind": "plane", "origin": p([0.0; 3]), "normal": p([0.0, 1.0, 0.0])});
        let model = two_faced_model(front);
        let ctx = Context::testing(&model);
        let feature = json!({"id": "f"});
        let selection = picks(&["a"]);
        let (inputs, _) = super::historical(&feature, &selection, &ctx).unwrap();
        let planes = |faces: &[&str], flip: Value| {
            let reference = json!({"kind": "historical", "value": {"state": "st", "faces": faces}});
            let group = json!({"reference_flip": flip});
            super::first_planes(&feature, &group, &reference, &selection, &inputs, &ctx)
        };
        let (top, side) = ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        let at = [5.0, 0.0, 10.0];
        assert_eq!(
            planes(&["front"], json!(false)).unwrap(),
            vec![(at, side, top)]
        );
        assert_eq!(
            planes(&["front"], json!(true)).unwrap(),
            vec![(at, top, side)]
        );
        assert_eq!(
            planes(&["top"], json!(false)).unwrap(),
            vec![(at, top, side)]
        );
        assert_eq!(
            planes(&["top"], Value::Null).unwrap(),
            vec![(at, top, side)]
        );
        for (faces, flip, why) in [
            (
                vec!["elsewhere"],
                json!(false),
                "not a face of one of its edges",
            ),
            (
                vec!["top", "front"],
                json!(false),
                "both faces of one of its edges",
            ),
            (vec!["top"], json!("yes"), "not a stated yes or no"),
        ] {
            let error = planes(&faces, flip).unwrap_err();
            assert!(error.starts_with(super::REFERENCE), "{error}");
            assert!(error.contains(why), "{error}");
        }
        // Another state's faces, or a face that is not a plane, prove nothing.
        let other = json!({"kind": "historical", "value": {"state": "other", "faces": ["top"]}});
        let error = super::first_planes(&feature, &json!({}), &other, &selection, &inputs, &ctx);
        assert!(error.unwrap_err().contains("not in the input topology"));
        let cylinder = json!({"kind": "cylinder", "origin": p([0.0; 3]), "axis": p([0.0, 0.0, 1.0]), "radius": 4.0});
        let model = two_faced_model(cylinder);
        let ctx = Context::testing(&model);
        let reference = json!({"kind": "historical", "value": {"state": "st", "faces": ["top"]}});
        let error =
            super::first_planes(&feature, &json!({}), &reference, &selection, &inputs, &ctx);
        assert!(error.unwrap_err().contains("is not a plane"));
        // Two planes that never meet, or miss the edge, are not its faces.
        let apart =
            json!({"kind": "plane", "origin": p([0.0, 0.0, 3.0]), "normal": p([0.0, 0.0, 1.0])});
        let model = two_faced_model(apart);
        let ctx = Context::testing(&model);
        let error =
            super::first_planes(&feature, &json!({}), &reference, &selection, &inputs, &ctx);
        assert!(error.unwrap_err().contains("do not meet at an angle"));
        // Nor is a plane across the edge, though it passes through its midpoint.
        let across =
            json!({"kind": "plane", "origin": p([5.0, 0.0, 0.0]), "normal": p([1.0, 0.0, 0.0])});
        let model = two_faced_model(across);
        let ctx = Context::testing(&model);
        let error =
            super::first_planes(&feature, &json!({}), &reference, &selection, &inputs, &ctx);
        assert!(error.unwrap_err().contains("do not meet at an angle"));
    }

    #[test]
    fn segment_carriers_require_exact_straight_ends_and_one_match() {
        let model = blend_edges();
        let ctx = Context::testing(&model);
        let selection = json!({"kind":"carrier_edge","value":{"edges":[{"segment":{
            "start":{"x":0.0,"y":0.0,"z":0.0},"end":{"x":6.0,"y":0.0,"z":0.0}}}]}});
        let carriers = super::carrier_edges(&selection, &ctx).unwrap();
        let edge = crate::verify::ReplayedEdge {
            start: [0.0, 0.0, 0.0],
            end: [6.0, 0.0, 0.0],
            mid: [3.0, 0.0, 0.0],
            length: 6.0,
            name: String::new(),
            index: None,
            circle: None,
        };
        let prove = |edges| super::prove_carriers(&carriers, &vec![("Body".to_owned(), edges)]);
        assert!(prove(vec![edge.clone()]).is_ok());
        let mut reversed = edge.clone();
        std::mem::swap(&mut reversed.start, &mut reversed.end);
        assert!(prove(vec![reversed]).is_ok());
        let mut longer = edge.clone();
        longer.end = [12.0, 0.0, 0.0];
        longer.mid = [6.0, 0.0, 0.0];
        longer.length = 12.0;
        assert!(prove(vec![longer]).unwrap_err().contains("only part of"));
        let piece = |from: f64, to: f64| crate::verify::ReplayedEdge {
            start: [from, 0.0, 0.0],
            end: [to, 0.0, 0.0],
            mid: [(from + to) / 2.0, 0.0, 0.0],
            length: to - from,
            ..edge.clone()
        };
        let split = prove(vec![piece(0.0, 3.0), piece(3.0, 6.0)]).unwrap();
        assert_eq!(split[0].points, vec![[1.5, 0.0, 0.0], [4.5, 0.0, 0.0]]);
        assert!(prove(vec![piece(0.0, 2.0), piece(3.0, 6.0)])
            .unwrap_err()
            .contains("no rebuilt edge"));
        let mut curved = edge.clone();
        curved.mid = [3.0, 3.0, 0.0];
        curved.length = 9.0;
        assert!(prove(vec![curved]).unwrap_err().contains("no rebuilt edge"));
        assert!(prove(vec![edge.clone(), edge])
            .unwrap_err()
            .contains("more than one rebuilt edge"));
    }

    #[test]
    fn a_spline_witness_takes_the_whole_edge_between_its_ends() {
        // The parabola y = 2x - x^2 over [0, 2]: its middle is (1, 1) and its length is
        // sqrt(5) + asinh(2) / 2.
        let curve = json!({"kind":"nurbs","degree":2,"knots":[0.0,0.0,0.0,1.0,1.0,1.0],
            "poles":{"kind":"polynomial","points":[{"x":0.0,"y":0.0,"z":0.0},
                {"x":1.0,"y":2.0,"z":0.0},{"x":2.0,"y":0.0,"z":0.0}]},"periodic":false});
        let carrier = super::Carrier::spline(&curve).unwrap();
        let edge = crate::verify::ReplayedEdge {
            start: [2.0, 0.0, 0.0],
            end: [0.0, 0.0, 0.0],
            mid: [1.0, 1.0, 0.0],
            length: 5.0_f64.sqrt() + 2.0_f64.asinh() / 2.0,
            name: String::new(),
            index: None,
            circle: None,
        };
        assert!(carrier.holds(&edge));
        // The same ends on another curve, and a part of the spline.
        let mut other = edge.clone();
        other.mid = [1.0, -1.0, 0.0];
        assert!(!carrier.holds(&other));
        let mut part = edge;
        part.start = [1.0, 1.0, 0.0];
        part.mid = [0.5, 0.75, 0.0];
        part.length /= 2.0;
        assert!(!carrier.holds(&part));
    }

    #[test]
    fn witness_carriers_select_exactly_one_rebuilt_edge() {
        let model = blend_edges();
        let mut ctx = Context::testing(&model);
        let selection = json!({"kind": "carrier_edge", "value": {"edges": [{"curve": {
            "kind": "line", "origin": {"x": 0.0, "y": 0.0, "z": 5.0},
            "direction": {"x": 1.0, "y": 0.0, "z": 0.0}}}]}});
        let mut pending = proof(Vec::new());
        pending.carriers = super::carrier_edges(&selection, &ctx).unwrap();
        let edge = |start: f64, end: f64, z: f64| crate::verify::ReplayedEdge {
            start: [start, 0.0, z],
            end: [end, 0.0, z],
            mid: [(start + end) / 2.0, 0.0, z],
            length: end - start,
            name: String::new(),
            index: None,
            circle: None,
        };
        let prove = |edges| super::prove(&pending, &vec![("Body".to_owned(), edges)], &[]);
        let one = prove(vec![edge(0.0, 10.0, 5.0), edge(0.0, 10.0, 0.0)]).unwrap();
        assert_eq!(one[0].points, vec![[5.0, 0.0, 5.0]]);
        let two = prove(vec![edge(0.0, 4.0, 5.0), edge(6.0, 10.0, 5.0)]).unwrap_err();
        assert!(two.contains("more than one rebuilt edge"), "{two}");
        let none = prove(vec![edge(0.0, 10.0, 0.0)]).unwrap_err();
        assert!(none.contains("no rebuilt edge"), "{none}");

        let mut produced = selection.clone();
        produced["value"]["edges"][0]["feature"] = json!("unwritten");
        ctx.feature_ids.clear();
        let reason = super::carrier_edges(&produced, &ctx).unwrap_err();
        assert!(reason.contains("not replayed"), "{reason}");
    }

    /// Two arcs of one circle, as a slot across a round boss leaves them.
    #[test]
    fn an_arc_pick_takes_the_arc_with_its_ends_when_its_circle_holds_several() {
        let model = blend_edges();
        let ctx = Context::testing(&model);
        let half = std::f64::consts::FRAC_1_SQRT_2 * 2.0;
        let arc = |side: f64| crate::verify::ReplayedEdge {
            start: [side * half, -half, 0.0],
            end: [side * half, half, 0.0],
            mid: [side * 2.0, 0.0, 0.0],
            length: std::f64::consts::PI,
            name: String::new(),
            index: None,
            circle: None,
        };
        let point = |p: [f64; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let prove = |ends: Option<[[f64; 3]; 2]>, edges: Vec<crate::verify::ReplayedEdge>| {
            let mut row = json!({"curve": {"kind": "circle", "center": point([0.0; 3]),
                "axis": point([0.0, 0.0, 1.0]), "radius": 2.0}});
            if let Some([start, end]) = ends {
                row["ends"] = json!([point(start), point(end)]);
            }
            let selection = json!({"kind": "carrier_edge", "value": {"edges": [row]}});
            let carriers = super::carrier_edges(&selection, &ctx).unwrap();
            super::prove_carriers(&carriers, &vec![("Body".to_owned(), edges)])
        };
        let both = || vec![arc(-1.0), arc(1.0)];
        for (side, reversed) in [(1.0, false), (1.0, true), (-1.0, false)] {
            let mut ends = [[side * half, -half, 0.0], [side * half, half, 0.0]];
            if reversed {
                ends.reverse();
            }
            let picked = prove(Some(ends), both()).unwrap();
            assert_eq!(picked[0].points, vec![[side * 2.0, 0.0, 0.0]]);
        }
        // A circle alone, and ends that no arc has, do not choose between the two.
        for ends in [None, Some([[2.0, 0.0, 0.0], [0.0, 2.0, 0.0]])] {
            assert!(prove(ends, both())
                .unwrap_err()
                .contains("more than one rebuilt edge"));
        }
        // The only arc on the circle needs no ends to choose it.
        assert!(prove(Some([[2.0, 0.0, 0.0], [0.0, 2.0, 0.0]]), vec![arc(1.0)]).is_ok());
    }

    #[test]
    fn unequal_chamfers_take_edges_picked_by_a_carrier_but_two_offset_fillets_do_not() {
        let edges = json!({"kind": "carrier_edge", "value": {"edges": [{"curve": {
            "kind": "line", "origin": {"x": 0.0, "y": 0.0, "z": 5.0},
            "direction": {"x": 1.0, "y": 0.0, "z": 0.0}}}]}});
        let chamfer = |spec: Value| {
            blend(
                "chamfer",
                json!([{"edges": edges, "spec": spec}]),
                json!({}),
                None,
            )
        };
        let (two, _) =
            chamfer(json!({"kind": "two_distances", "first": 1.0, "second": 3.0})).unwrap();
        assert!(two.get("distance2").is_some(), "{two}");
        let angle = std::f64::consts::FRAC_PI_6;
        let (slant, _) =
            chamfer(json!({"kind": "distance_angle", "distance": 2.0, "angle": angle})).unwrap();
        assert_eq!(slant["angle"], json!("30 deg"));
        let reason = blend(
            "fillet",
            json!([{"edges": edges, "tangency_weight": 1.0,
                "radius": {"kind": "asymmetric", "offset_one": 1.0, "offset_two": 3.0}}]),
            json!({}),
            Some(crate::SolidCraftVersion::V0_68_0),
        )
        .unwrap_err();
        assert!(reason.contains("witness-carrier edge picks"), "{reason}");
    }

    /// A chamfer of the cube's top front edge, picked by its carrier.
    fn carried_top_front() -> super::Pending {
        let mut pending = proof(Vec::new());
        pending.carriers = vec![super::Carrier::Line {
            origin: [0.0, 0.0, 10.0],
            direction: [1.0, 0.0, 0.0],
        }];
        pending
    }

    #[test]
    fn an_unequal_chamfer_on_a_picked_edge_takes_its_order_from_the_final_face() {
        let bodies = vec![cube("A", 0.0)];
        let pending = carried_top_front();
        let selections = super::prove(&pending, &bodies, &[]).unwrap();
        let inputs = super::cut_inputs(&pending, &selections, &bodies).unwrap();
        for (face, on) in [
            (top_first(0.0), [5.0, 1.0, 10.0]),
            (front_first(0.0), [5.0, 0.0, 9.0]),
        ] {
            let unequal = unequal(super::Second::Distance(3.0), vec![face]);
            let cuts = super::cuts(&unequal, &inputs, &bodies, &[]).unwrap();
            assert!(cuts[0].points.iter().any(|&p| super::near(p, on)));
        }
        // 1 mm along the top and 30 degrees from it: tan 30 down the front.
        let down = 10.0 - std::f64::consts::FRAC_PI_6.tan();
        let angled = unequal(
            super::Second::Angle(std::f64::consts::FRAC_PI_6),
            vec![face([1.0, 10.0], [0.0, down], 0.0)],
        );
        assert!(super::cuts(&angled, &inputs, &bodies, &[]).is_ok());
        let unshown = unequal(super::Second::Distance(3.0), Vec::new());
        assert!(super::cuts(&unshown, &inputs, &bodies, &[])
            .unwrap_err()
            .contains("no chamfer face"));
    }

    #[test]
    fn a_45_degree_chamfer_on_a_picked_edge_still_needs_square_faces() {
        let mut pending = carried_top_front();
        pending.angle_chamfer = true;
        assert!(super::prove(&pending, &vec![cube("A", 0.0)], &[]).is_ok());
        let alone = vec![(
            "A".to_owned(),
            vec![line([0.0, 0.0, 10.0], [10.0, 0.0, 10.0])],
        )];
        assert!(super::prove(&pending, &alone, &[])
            .unwrap_err()
            .contains("non-perpendicular"));
    }

    #[test]
    fn an_unequal_chamfer_on_a_curved_picked_edge_is_refused() {
        let mut pending = proof(Vec::new());
        pending.named_edges = vec![super::NamedEdge {
            faces: ["F1:+z", "F2:blend(F1:-x|F1:-y)"].map(|name| super::NamedFace {
                name: name.to_owned(),
                family: false,
            }),
            ends: Vec::new(),
            indexed: false,
        }];
        let bodies = vec![("Body".to_owned(), vec![arc_edge()])];
        let selections = super::prove(&pending, &bodies, &[arc_faces()]).unwrap();
        assert!(super::cut_inputs(&pending, &selections, &bodies)
            .unwrap_err()
            .contains("curved edges picked"));
    }

    #[test]
    fn default_blend_options_preserve_mapping_and_other_values_name_the_key() {
        for (kind, key, default, alternatives) in [
            (
                "fillet",
                "rolling_ball_corner",
                json!(true),
                vec![json!(false), json!(1), json!("true")],
            ),
            (
                "chamfer",
                "corner_type",
                json!("chamfer"),
                vec![json!("miter"), json!("blend"), json!("unknown"), json!(1)],
            ),
        ] {
            let groups = if kind == "fillet" {
                json!([{"edges": picks(&["a"]), "radius": {"kind": "constant", "radius": 2.0}}])
            } else {
                json!([{"edges": picks(&["a"]), "spec": {"kind": "distance", "distance": 2.0}}])
            };
            let map = |definition: &Value| {
                let model = blend_edges();
                let mut ctx = Context::testing(&model);
                let feature = json!({"id": "f", "name": "Treatment", "definition": {"kind": "operation",
                    "value": {"kind": kind, "value": definition}}, "dependencies": [],
                    "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
                super::map(
                    &feature,
                    definition,
                    &mut ctx,
                    &mut dutchman_core::Report::default(),
                )
                .map(|main| (main, ctx.extra.clone()))
            };
            let plain = json!({"groups": groups});
            let expected = map(&plain).unwrap();
            let mut defaults = plain.clone();
            for arena in ["native_options", "source_settings"] {
                defaults[arena] = json!({key: default.clone()});
            }
            assert_eq!(map(&defaults).unwrap(), expected);
            for arena in ["native_options", "source_settings"] {
                for value in &alternatives {
                    let mut definition = plain.clone();
                    definition[arena] = json!({key: value});
                    let error = map(&definition).unwrap_err();
                    assert!(error.contains(key), "{error}");
                }
            }
        }
    }

    #[test]
    fn blends_with_unmodeled_options_stop_the_history_instead_of_dropping_them() {
        let plain = |radius: Value| json!([{"edges": picks(&["a"]), "radius": radius}]);
        let constant = json!({"kind": "constant", "radius": 2.0});
        assert!(blend("fillet", plain(constant.clone()), json!({}), None).is_ok());
        let mut extra_size = constant.clone();
        extra_size["end_radius"] = json!(4.0);
        let mut group_field = plain(constant.clone());
        group_field[0]["corner_type"] = json!("setback");
        for (kind, groups) in [
            ("fillet", plain(extra_size)),
            ("fillet", group_field),
            (
                "chamfer",
                json!([{"edges": picks(&["a"]),
                "spec": {"kind": "distance", "distance": 1.0, "second": 2.0}}]),
            ),
            (
                "chamfer",
                json!([{"edges": picks(&["a"]), "spec": {"kind": "distance",
                "distance": 1.0}, "setbacks": [{"vertex": "v"}]}]),
            ),
        ] {
            let error = blend(kind, groups, json!({}), None).unwrap_err();
            assert!(error.contains("not supported yet"), "{error}");
        }
        for arena in ["native_options", "source_settings"] {
            let model = blend_edges();
            let mut ctx = Context::testing(&model);
            let definition = json!({"groups": plain(constant.clone()),
                arena: {"cornerType": "rolling", "other": ""}});
            let feature = json!({"id": "f", "name": "Treatment", "definition": {"kind": "operation",
                "value": {"kind": "fillet", "value": definition.clone()}}, "dependencies": [],
                "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
            let error = super::map(
                &feature,
                &definition,
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap_err();
            assert!(error.contains("cornerType"), "{error}");
            assert!(ctx.blends.is_empty());
        }
    }

    #[test]
    fn a_variable_radius_fillet_stops_the_history_instead_of_taking_one_radius() {
        let variable = json!([{"edges": picks(&["a"]), "radius": {"kind": "variable",
            "points": [{"parameter": 0.0, "radius": 1.0}, {"parameter": 1.0, "radius": 3.0}]}}]);
        let error = blend("fillet", variable, json!({}), None).unwrap_err();
        assert!(
            error.starts_with("variable fillets need a proven chain direction"),
            "{error}"
        );
        assert_eq!(
            code(&error).as_deref(),
            Some("history/fillet-construction-unresolved")
        );
    }

    #[test]
    fn an_edge_pick_the_source_does_not_resolve_stops_the_history_instead_of_a_fallback() {
        for (selection, reason) in [
            (
                json!({"kind": "unresolved"}),
                "an unresolved edge reference",
            ),
            (
                json!({"kind": "native", "value": "n"}),
                "a native edge reference is not supported yet",
            ),
            (
                json!({"kind": "historical_partial", "value": {"state": "st", "edges": ["a"]}}),
                "some of its edges are not resolved in its input topology",
            ),
            (
                json!({"kind": "resolved", "value": {"edges": ["a"]}}),
                "its resolved edges are not proven members",
            ),
            (
                json!({"kind": "final_body", "value": {"edges": ["a"]}}),
                "blends require edges from their own feature input topology",
            ),
        ] {
            for (kind, group) in [
                (
                    "fillet",
                    json!({"edges": selection, "radius": {"kind": "constant", "radius": 2.0}}),
                ),
                (
                    "chamfer",
                    json!({"edges": selection, "spec": {"kind": "distance", "distance": 1.0}}),
                ),
            ] {
                let error = blend(kind, json!([group]), json!({}), None).unwrap_err();
                assert!(error.starts_with(reason), "{kind}: {error}");
            }
        }
        // An edge id outside its input topology is no pick either.
        let error = blend("fillet", json!([rounded(&["z"], 2.0)]), json!({}), None).unwrap_err();
        assert!(error.contains("not a unique member"), "{error}");
    }

    /// The two input faults a stored design state cannot spell, since its samples always carry a
    /// tangent and its input always belongs to the feature that reads it.
    #[test]
    fn an_input_edge_without_a_tangent_or_of_another_feature_is_refused() {
        let feature = json!({"id": "f", "ordinal": 2});
        let refused = |change: fn(&mut Value)| {
            let mut model = blend_edges();
            change(&mut model["feature_input_topologies"][0]);
            historical(&feature, &picks(&["a"]), &Context::testing(&model)).unwrap_err()
        };
        assert_eq!(
            refused(|state| {
                state["edge_geometry"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("tangent");
            }),
            "its input edge tangent is missing"
        );
        assert_eq!(
            refused(|state| state["input_of"] = json!("another")),
            "its input topology does not uniquely belong to this feature"
        );
    }

    #[test]
    fn an_input_edge_with_unproven_stored_geometry_is_refused() {
        type Change = fn(&mut Value);
        let cases: [(Change, &str); 4] = [
            (
                |sample| {
                    sample.as_object_mut().unwrap().remove("tangent");
                },
                "its input edge tangent is missing",
            ),
            // The midpoint is one of the edge's own ends.
            (
                |sample| sample["interior"] = sample["start"].clone(),
                super::INPUT_SOURCE,
            ),
            // A straight edge whose tangent runs another way.
            (
                |sample| sample["tangent"] = json!({"x": 0.0, "y": 1.0, "z": 0.0}),
                super::INPUT_SOURCE,
            ),
            // A curve that is neither a line nor a circular arc.
            (
                |sample| sample["interior"] = json!({"x": 4.0, "y": 1.0, "z": 1.0}),
                "blends on curved input edges other than circular arcs, ellipses and splines are not supported yet",
            ),
        ];
        let read = |model: &Value| {
            historical(
                &json!({"id": "f", "ordinal": 2}),
                &picks(&["a"]),
                &Context::testing(model),
            )
            .map(|(inputs, _)| inputs.len())
        };
        assert_eq!(read(&blend_edges()), Ok(1));
        for (change, reason) in cases {
            let mut model = blend_edges();
            change(&mut model["feature_input_topologies"][0]["edge_geometry"][0]);
            assert_eq!(read(&model), Err(reason.to_owned()));
        }
    }

    #[test]
    fn a_curvature_continuous_fusion_fillet_is_refused_rather_than_rounded_circular() {
        let mut weighted = rounded(&["a"], 2.0);
        weighted["tangency_weight"] = json!(1.0);
        let g2 = set_records("fillet:sets", &[(Some(true), Some(true))]);
        let error = blend(
            "fillet",
            json!([weighted.clone()]),
            g2,
            Some(crate::SolidCraftVersion::V0_44_1),
        )
        .unwrap_err();
        assert_eq!(error, super::CURVATURE);
        assert_eq!(
            code(&error).as_deref(),
            Some("history/fillet-construction-unresolved")
        );
        // One curvature-continuous set refuses the whole fillet.
        let mixed = set_records(
            "fillet:sets",
            &[(Some(true), Some(false)), (Some(true), Some(true))],
        );
        assert!(blend(
            "fillet",
            json!([rounded(&["a"], 2.0), rounded(&["b"], 1.0)]),
            mixed,
            Some(crate::SolidCraftVersion::V0_44_1)
        )
        .is_err());
        // A tangent-continuous one is the circular fillet it was.
        let g1 = set_records("fillet:sets", &[(Some(true), Some(false))]);
        let (main, _) = blend("fillet", json!([weighted]), g1, None).unwrap();
        assert_eq!(main["radius"], "2 mm");
        assert_eq!(main["style"], json!({"type": "constant"}));
        assert!(main.get("tangent_chain").is_none(), "{main}");
    }

    #[test]
    fn curvature_fillets_keep_their_named_refusal_until_solidcraft_builds_them() {
        // No SolidCraft release takes the source's fullness yet, so no target maps it.
        assert!(super::CURVATURE_BUILT_FROM.is_none());
        for version in ["0.54.1", "0.58.0", "0.59.0", "0.60.1"] {
            let error = blend(
                "fillet",
                json!([rounded(&["a"], 2.0)]),
                set_records("fillet:sets", &[(Some(false), Some(true))]),
                Some(version.parse().unwrap()),
            )
            .unwrap_err();
            assert_eq!(error, super::CURVATURE);
        }
    }

    #[test]
    fn curvature_geometry_requires_planar_sides_and_ends() {
        use crate::verify::{ReplayedEdge, ReplayedFace};
        let edge = |name: &str, start, end| ReplayedEdge {
            name: name.to_owned(),
            start,
            end,
            mid: super::scale(super::add(start, end), 0.5),
            length: super::distance(start, end),
            index: None,
            circle: None,
        };
        let picked = edge("a|b", [0.0; 3], [10.0, 0.0, 0.0]);
        let edges = vec![
            picked.clone(),
            edge("a|start", [0.0; 3], [0.0, 1.0, 0.0]),
            edge("a|end", [10.0, 0.0, 0.0], [10.0, 1.0, 0.0]),
        ];
        let mut faces: Vec<_> = ["a", "b", "start", "end"]
            .iter()
            .map(|name| ReplayedFace {
                name: (*name).to_owned(),
                area: 10.0,
                normal: Some([0.0, 0.0, 1.0]),
                point: [0.0; 3],
                cylinder: None,
            })
            .collect();
        assert!(super::curvature_geometry(&picked, &edges, &faces));
        for index in 0..faces.len() {
            faces[index].normal = None;
            assert!(!super::curvature_geometry(&picked, &edges, &faces));
            faces[index].normal = Some([0.0, 0.0, 1.0]);
        }
        let mut curved = picked.clone();
        curved.length += 1.0;
        assert!(!super::curvature_geometry(&curved, &edges, &faces));
        assert!(!super::curvature_geometry(&picked, &edges, &[]));
    }

    #[test]
    fn a_group_whose_source_turns_propagation_off_blends_only_its_listed_edges() {
        let group = |chain: Option<bool>| {
            let mut group =
                json!({"edges": picks(&["a"]), "spec": {"kind": "distance", "distance": 2.0}});
            if let Some(chain) = chain {
                group["tangent_chain"] = json!(chain);
            }
            json!([group])
        };
        for (stated, written) in [(Some(false), Some(false)), (Some(true), None), (None, None)] {
            let (main, extra) = blend("chamfer", group(stated), json!({}), None).unwrap();
            assert!(extra.is_empty(), "{extra:?}");
            assert_eq!(main["distance"], "2 mm");
            assert_eq!(
                main.get("tangent_chain").and_then(Value::as_bool),
                written,
                "{main}"
            );
        }
        // The source's own set record is the closer statement.
        let sets = set_records("chamfer:sets", &[(Some(true), None)]);
        let (main, _) = blend("chamfer", group(Some(false)), sets, None).unwrap();
        assert!(main.get("tangent_chain").is_none(), "{main}");
    }

    #[test]
    fn a_fusion_set_that_does_not_run_on_along_tangent_edges_blends_only_its_listed_edges() {
        let groups = json!([rounded(&["a"], 3.0), rounded(&["b"], 2.0)]);
        let sets = set_records("fillet:sets", &[(Some(false), None), (Some(true), None)]);
        let (main, extra) = blend("fillet", groups.clone(), sets.clone(), None).unwrap();
        let [first] = extra.as_slice() else {
            panic!("one earlier group: {extra:?}");
        };
        assert_eq!(
            (&first["radius"], &first["tangent_chain"]),
            (&json!("3 mm"), &json!(false))
        );
        assert_eq!(main["radius"], "2 mm");
        assert!(main.get("tangent_chain").is_none(), "{main}");
        assert!(main.get(super::LISTED).is_none() && first.get(super::LISTED).is_none());
        // A set that does not say, as a short constant one, keeps SolidCraft's tangent chain.
        let (main, extra) = blend(
            "fillet",
            groups.clone(),
            set_records("fillet:sets", &[(None, None), (None, None)]),
            None,
        )
        .unwrap();
        assert!(main.get("tangent_chain").is_none() && extra[0].get("tangent_chain").is_none());
        // Chamfer sets say the same for chamfers.
        let chamfer =
            json!([{"edges": picks(&["a"]), "spec": {"kind": "distance", "distance": 1.0}}]);
        let (main, _) = blend(
            "chamfer",
            chamfer,
            set_records("chamfer:sets", &[(Some(false), None)]),
            None,
        )
        .unwrap();
        assert_eq!(
            (&main["distance"], &main["tangent_chain"]),
            (&json!("1 mm"), &json!(false))
        );
        // Sets that agree bind every group even when the decoder could not pair them.
        let (main, extra) = blend(
            "fillet",
            groups.clone(),
            set_records("fillet:sets", &[(Some(false), None)]),
            None,
        )
        .unwrap();
        assert_eq!(main["tangent_chain"], false);
        assert_eq!(extra[0]["tangent_chain"], false);
        // Sets that disagree and do not pair with the groups cannot be bound.
        let unpaired = set_records(
            "fillet:sets",
            &[(Some(false), None), (Some(true), None), (Some(true), None)],
        );
        let error = blend("fillet", groups.clone(), unpaired, None).unwrap_err();
        assert_eq!(error, super::SETS_UNMATCHED);
        // Nor can records that do not read as sets.
        for broken in [json!("not json"), json!(7), json!("{\"sets\": []}")] {
            let error = blend(
                "fillet",
                groups.clone(),
                json!({"fillet:sets": broken}),
                None,
            )
            .unwrap_err();
            assert_eq!(error, super::SETS_UNREAD);
        }
        // Blending only the listed edges needs a target that can.
        let error = blend(
            "fillet",
            groups,
            sets,
            Some(crate::SolidCraftVersion::V0_30_0),
        )
        .unwrap_err();
        assert!(error.contains("0.40 or newer"), "{error}");
    }

    #[test]
    fn only_groups_that_agree_on_running_on_along_tangent_edges_fold_into_one_blend() {
        let groups = json!([rounded(&["p"], 1.0), rounded(&["q"], 1.0)]);
        let (main, extra) = blend("fillet", groups.clone(), json!({}), None).unwrap();
        assert_eq!(main["edges"].as_array().map(Vec::len), Some(2));
        assert!(extra.is_empty());
        let agree = set_records("fillet:sets", &[(Some(false), None), (Some(false), None)]);
        let (main, extra) = blend("fillet", groups.clone(), agree, None).unwrap();
        assert_eq!(main["edges"].as_array().map(Vec::len), Some(2));
        assert_eq!(main["tangent_chain"], false);
        assert!(extra.is_empty());
        let differ = set_records("fillet:sets", &[(Some(false), None), (Some(true), None)]);
        let (main, extra) = blend("fillet", groups, differ, None).unwrap();
        assert_eq!(main["edges"], json!([[7.5, 20.0, 0.0]]));
        assert!(main.get("tangent_chain").is_none(), "{main}");
        let [first] = extra.as_slice() else {
            panic!("one earlier group: {extra:?}");
        };
        assert_eq!(first["edges"], json!([[2.5, 20.0, 0.0]]));
        assert_eq!(first["tangent_chain"], false);
    }

    #[test]
    fn overlapping_fillet_groups_with_mixed_chains_are_refused_in_both_orders() {
        // p has a real tangent continuation q in blend_edges; a has no smooth continuation.
        // Include a partial overlap so dropping just the shared pick is also covered.
        for edges in [vec!["a"], vec!["p"], vec!["p", "q"]] {
            for chains in [[false, true], [true, false]] {
                let sets = set_records(
                    "fillet:sets",
                    &[(Some(chains[0]), None), (Some(chains[1]), None)],
                );
                let error = blend(
                    "fillet",
                    json!([rounded(&edges, 2.0), rounded(&[edges[0]], 2.0)]),
                    sets,
                    None,
                )
                .unwrap_err();
                assert_eq!(error, super::OVERLAPPING_CHAINS);
                assert_eq!(
                    code(&error).as_deref(),
                    Some("history/blend-overlap-unresolved")
                );
            }
        }
    }

    #[test]
    fn a_chamfer_with_a_tangency_weight_is_refused_rather_than_dropping_the_weight() {
        let group = json!({"edges": picks(&["a"]), "spec": {"kind": "distance", "distance": 1.0},
            "tangency_weight": 1.0});
        let error = blend("chamfer", json!([group]), json!({}), None).unwrap_err();
        assert_eq!(
            error,
            "chamfers with a tangency weight are not supported yet"
        );
    }

    /// An extrusion of sketch `s` (XY plane, raised 2 mm) 10 mm along `direction`, a corner
    /// point and the near side line in that sketch, and a native feature.
    fn model(direction: Value) -> Value {
        json!({
            "features": [
                {"id": "extrude", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {"kind": "sketch_regions", "value": {"sketch": "s"}}}, "direction": direction, "start": {"kind": "profile_plane"}, "extent": {"kind": "one_sided", "side": {"termination": {"kind": "blind", "length": 10.0}}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0},
                {"id": "native", "definition": {"kind": "operation", "value": {"kind": "native", "value": {"parameters": {}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0},
            ],
            "sketch_entities": [
                {"id": "corner", "sketch": "s", "geometry": {"kind": "point", "position": {"u": 10.0, "v": 15.0}}, "endpoint_refs": [], "construction": false},
                {"id": "side", "sketch": "s", "geometry": {"kind": "line",
                    "start": {"u": 10.0, "v": 15.0}, "end": {"u": -10.0, "v": 15.0}}, "endpoint_refs": [], "construction": false},
            ],
        })
    }

    fn select(model: &Value, edges: Value) -> Result<Vec<[f64; 3]>, String> {
        let mut ctx = Context::testing(model);
        ctx.sketches.insert(
            "s".to_owned(),
            Mapped {
                feature: 1,
                normal: [0.0, 0.0, 1.0],
                origin: [0.0, 0.0, 2.0],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
                point_displacement: 0.0,
                points: Vec::new(),
                shapes: BTreeMap::new(),
            },
        );
        generated(
            &json!({"kind": "generated", "value": {"edges": edges, "native": "n"}}),
            &ctx,
        )
        .map(|(_, points)| points)
    }

    fn edge(feature: &str, entity: &str, role: u32) -> Value {
        json!({"feature": feature,
            "local_id": format!("inventor:nmx:INV_NMX_SWEEPGENERATED_TAG:sketch-entity:{entity}:role:{role}")})
    }

    #[test]
    fn each_radius_group_becomes_its_own_blend_in_source_order() {
        let sample = |edge: &str, start: [f64; 3], end: [f64; 3]| {
            let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
            let mid = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0, 0.0];
            json!({"edge": edge, "start": p(start), "end": p(end), "interior": p(mid), "tangent": p([end[0] - start[0], end[1] - start[1], 0.0]), "faces": []})
        };
        let model = json!({"feature_input_topologies": [{"id": "st", "input_of": "f", "edges": ["a", "b"], "edge_geometry": [sample("a", [0.0; 3], [10.0, 0.0, 0.0]),
                sample("b", [10.0, 0.0, 0.0], [10.0, 10.0, 0.0])], "bodies": [], "faces": [], "vertices": []}]});
        let group = |edge: &str, radius: f64| {
            json!({"edges": {"kind": "historical", "value": {"state": "st", "edges": [edge], "native": "n"}},
                "radius": {"kind": "constant", "radius": radius}})
        };
        let definition =
            json!({"kind": "fillet", "value": {"groups": [group("a", 3.0), group("b", 2.0)]}});
        let mut ctx = Context::testing(&model);
        let feature = json!({"id": "f", "name": "Fillet", "definition": {"kind": "operation", "value": definition}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
        let main = super::map(
            &feature,
            super::super::operation(&feature),
            &mut ctx,
            &mut dutchman_core::Report::default(),
        )
        .unwrap();
        assert_eq!(main["radius"], "2 mm");
        assert_eq!(main["edges"], json!([[10.0, 5.0, 0.0]]));
        let [first] = ctx.extra.as_slice() else {
            panic!("one earlier group: {:?}", ctx.extra);
        };
        assert_eq!(first["radius"], "3 mm");
        assert_ne!(first["id"], main["id"]);
        let pending: Vec<_> = ctx.blends.iter().map(|p| (p.extra, p.trimmed)).collect();
        assert_eq!(pending, [(Some(0), false), (None, true)]);
    }

    #[test]
    fn only_a_creo_fillet_offers_its_parameters_name() {
        let model = json!({"feature_input_topologies": [{"id": "st", "input_of": "f",
            "edges": ["a"], "bodies": [], "faces": [], "vertices": [], "edge_geometry": [
                {"edge": "a", "start": {"x": 0.0, "y": 0.0, "z": 0.0},
                    "end": {"x": 10.0, "y": 0.0, "z": 0.0},
                    "interior": {"x": 5.0, "y": 0.0, "z": 0.0},
                    "tangent": {"x": 10.0, "y": 0.0, "z": 0.0}, "faces": []}]}]});
        let definition = json!({"kind": "fillet", "value": {"groups": [{
            "edges": {"kind": "historical",
                "value": {"state": "st", "edges": ["a"], "native": "n"}},
            "radius": {"kind": "constant", "radius": 2.0}}]}});
        let feature = json!({"id": "f", "name": "Fillet",
            "definition": {"kind": "operation", "value": definition}, "dependencies": [],
            "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
        let design = json!({
            "features": [{"id": "f", "definition": {"operation": {"kind": "fillet", "value":
                {"sets": [{"section": {"size": {"kind": "radius",
                    "value": {"kind": "parameter", "value": "p"}}}}]}}}}],
            "parameters": [{"id": "p", "value": {"kind": "number", "value": 2.0},
                "kind": {"kind": "quantity", "value": {"length": 1}}}]});
        // Fusion, SolidWorks, and Creo.
        for (format, offered) in [("f3d", None), ("sldprt", None), ("creo", Some("d5"))] {
            let source = crate::testing::from_format(format);
            let mut ctx = Context::testing(&model);
            ctx.source = Some(&source);
            ctx.design = &design;
            ctx.params = [("p".to_owned(), "d5".to_owned())].into();
            let row = super::map(
                &feature,
                super::super::operation(&feature),
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap();
            assert_eq!(row["radius"], "2 mm", "{format}");
            let name = row
                .get(super::super::live::NAMES)
                .and_then(|names| names["radius"].as_str());
            assert_eq!(name, offered, "{format}");
        }
    }

    #[test]
    fn a_group_of_the_same_size_drops_the_edges_an_earlier_one_took() {
        let sample = |edge: &str, start: [f64; 3], end: [f64; 3]| {
            let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
            let mid = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0, 0.0];
            json!({"edge": edge, "start": p(start), "end": p(end), "interior": p(mid), "tangent": p([end[0] - start[0], end[1] - start[1], 0.0]), "faces": []})
        };
        let model = json!({"feature_input_topologies": [{"id": "st", "input_of": "f", "edges": ["a", "b"], "edge_geometry": [sample("a", [0.0; 3], [10.0, 0.0, 0.0]),
                sample("b", [10.0, 0.0, 0.0], [10.0, 10.0, 0.0])], "bodies": [], "faces": [], "vertices": []}]});
        let group = |edges: &[&str], radius: f64| {
            json!({"edges": {"kind": "historical", "value": {"state": "st", "edges": edges, "native": "n"}},
                "radius": {"kind": "constant", "radius": radius}})
        };
        let map = |groups: Value| {
            let definition = json!({"kind": "fillet", "value": {"groups": groups}});
            let mut ctx = Context::testing(&model);
            let feature = json!({"id": "f", "name": "Fillet", "definition": {"kind": "operation", "value": definition}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
            let main = super::map(
                &feature,
                super::super::operation(&feature),
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap();
            (main, ctx.extra.clone(), ctx.blends.len())
        };
        // A face set that repeats the first group's edges adds nothing: one blend.
        let (main, extra, pending) = map(json!([group(&["a", "b"], 3.0), group(&["a", "b"], 3.0)]));
        assert_eq!(main["edges"], json!([[5.0, 0.0, 0.0], [10.0, 5.0, 0.0]]));
        assert!(extra.is_empty(), "{extra:?}");
        assert_eq!(pending, 1);
        // One repeated edge: the later group keeps only its own.
        let (main, extra, _) = map(json!([group(&["a"], 3.0), group(&["a", "b"], 3.0)]));
        assert_eq!(main["edges"], json!([[10.0, 5.0, 0.0]]));
        assert_eq!(extra.len(), 1);
        // A different size is another blend, even on the same edge.
        let (main, extra, _) = map(json!([group(&["a"], 3.0), group(&["a"], 2.0)]));
        assert_eq!(main["radius"], "2 mm");
        assert_eq!(main["edges"], json!([[5.0, 0.0, 0.0]]));
        assert_eq!(extra.len(), 1);
    }

    #[test]
    fn same_size_groups_that_run_on_smoothly_into_each_other_are_one_blend() {
        // The top edges of a box whose vertical corner edge at the origin was rounded at 2 mm:
        // the front edge, the corner round's top arc and the left edge run on smoothly into
        // each other; the right edge meets the front edge at a right angle.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let p = |c: [f64; 3]| json!({"x": c[0], "y": c[1], "z": c[2]});
        let line = |edge: &str, start: [f64; 3], end: [f64; 3]| {
            let mid = [0, 1, 2].map(|i| (start[i] + end[i]) / 2.0);
            json!({"edge": edge, "start": p(start), "end": p(end), "interior": p(mid), "tangent": p([0, 1, 2].map(|i| end[i] - start[i])), "faces": []})
        };
        let arc = json!({"edge": "arc", "start": p([2.0, 0.0, 10.0]), "end": p([0.0, 2.0, 10.0]),
            "interior": p([2.0 - 2.0 * h, 2.0 - 2.0 * h, 10.0]), "tangent": p([-h, h, 0.0]), "faces": []});
        let model = json!({"feature_input_topologies": [{"id": "st", "input_of": "f",
            "edges": ["front", "arc", "left", "right"],
            "edge_geometry": [line("front", [2.0, 0.0, 10.0], [10.0, 0.0, 10.0]), arc,
                line("left", [0.0, 2.0, 10.0], [0.0, 10.0, 10.0]),
                line("right", [10.0, 0.0, 10.0], [10.0, 10.0, 10.0])],
            "bodies": [], "faces": [], "vertices": []}]});
        let group = |edges: &[&str], radius: f64| {
            json!({"edges": {"kind": "historical", "value": {"state": "st", "edges": edges, "native": "n"}},
                "radius": {"kind": "constant", "radius": radius}})
        };
        let map = |groups: Value| {
            let definition = json!({"kind": "fillet", "value": {"groups": groups}});
            let mut ctx = Context::testing(&model);
            let feature = json!({"id": "f", "name": "Fillet", "definition": {"kind": "operation", "value": definition}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
            let main = super::map(
                &feature,
                super::super::operation(&feature),
                &mut ctx,
                &mut dutchman_core::Report::default(),
            )
            .unwrap();
            (main, ctx.extra.len(), ctx.blends.len())
        };
        let (main, extra, pending) = map(json!([
            group(&["front"], 1.0),
            group(&["arc", "left"], 1.0)
        ]));
        assert_eq!(
            main["edges"],
            json!([
                [6.0, 0.0, 10.0],
                [2.0 - 2.0 * h, 2.0 - 2.0 * h, 10.0],
                [0.0, 6.0, 10.0]
            ])
        );
        assert_eq!(main["radius"], "1 mm");
        assert!(main.get("tangent_chain").is_none(), "{main}");
        assert_eq!((extra, pending), (0, 1));
        // A chain told in three groups is still one blend.
        let (main, extra, _) = map(json!([
            group(&["left"], 1.0),
            group(&["arc"], 1.0),
            group(&["front"], 1.0)
        ]));
        assert_eq!(main["edges"].as_array().map(Vec::len), Some(3));
        assert_eq!(extra, 0);
        // Another size stays its own blend, as does an edge met at a corner.
        assert_eq!(
            map(json!([
                group(&["front"], 1.0),
                group(&["arc", "left"], 0.5)
            ]))
            .1,
            1
        );
        assert_eq!(
            map(json!([group(&["front"], 1.0), group(&["right"], 1.0)])).1,
            1
        );
        // An edge the later group repeats does not run on into itself: the corner stays two.
        assert_eq!(
            map(json!([
                group(&["front"], 1.0),
                group(&["front", "right"], 1.0)
            ]))
            .1,
            1
        );
        // Only the group just before is folded into: a group of another size between keeps
        // the source order.
        let (_, extra, pending) = map(json!([
            group(&["front"], 1.0),
            group(&["right"], 2.0),
            group(&["arc"], 1.0)
        ]));
        assert_eq!((extra, pending), (2, 3));

        // An arc's end runs along its circle's tangent there.
        let quarter = super::Input {
            point: [2.0 - 2.0 * h, 2.0 - 2.0 * h, 10.0],
            ends: ([2.0, 0.0, 10.0], [0.0, 2.0, 10.0]),
            tangent: [-h, h, 0.0],
            length: std::f64::consts::PI,
            straight: false,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let along = |end: [f64; 3], direction: [f64; 3]| {
            super::end_tangent(&quarter, end).is_some_and(|t| super::parallel(t, direction))
        };
        assert!(along(quarter.ends.0, [1.0, 0.0, 0.0]));
        assert!(along(quarter.ends.1, [0.0, 1.0, 0.0]));
        assert!(!along(quarter.ends.0, [0.0, 1.0, 0.0]));
    }

    #[test]
    fn generated_edges_are_found_from_their_sketch_entity_and_extrusion() {
        let normal = model(json!({"kind": "profile_normal"}));
        // A point's side edge runs the extrusion's depth from the sketch plane.
        assert_eq!(
            select(&normal, json!([edge("extrude", "corner", 18)])),
            Ok(vec![[10.0, 15.0, 7.0]])
        );
        // A line's edge where the extrusion ends (role 10) or starts (role 2).
        assert_eq!(
            select(
                &normal,
                json!([edge("extrude", "side", 10), edge("extrude", "side", 2)])
            ),
            Ok(vec![[0.0, 15.0, 12.0], [0.0, 15.0, 2.0]])
        );
        let down = model(json!({"kind": "explicit", "vector": {"x": 0.0, "y": 0.0, "z": -1.0}}));
        assert_eq!(
            select(&down, json!([edge("extrude", "corner", 18)])),
            Ok(vec![[10.0, 15.0, -3.0]])
        );
    }

    #[test]
    fn other_generated_edges_say_why_they_are_not_mapped() {
        let normal = model(json!({"kind": "profile_normal"}));
        for (edges, reason) in [
            (
                json!([edge("extrude", "side", 18)]),
                "this kind of generated edge is not mapped yet",
            ),
            (
                json!([edge("extrude", "corner", 10)]),
                "this kind of generated edge is not mapped yet",
            ),
            (
                json!([edge("native", "corner", 18)]),
                "other than an extrusion",
            ),
            (json!([edge("missing", "corner", 18)]), "is missing"),
            (
                json!([{"feature": "extrude", "local_id": "inventor:nmx:other"}]),
                "no resolved source geometry",
            ),
            (json!([{"feature": "extrude", "local_id": ""}]), "malformed"),
            (json!([{"feature": "extrude"}]), "malformed"),
            (json!([{"local_id": "3,8"}]), "malformed"),
            (json!([{"feature": " ", "local_id": "3,8"}]), "malformed"),
            (json!([{"feature": "extrude", "local_id": 8}]), "malformed"),
            (
                json!([{"feature": "extrude", "local_id": "n:sketch-entity:side"}]),
                "no resolved source geometry",
            ),
            (json!([]), "empty"),
        ] {
            let error = select(&normal, edges).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    fn base_flange_edges_run_its_thickness_on_its_side() {
        let flange = |side: &str| {
            let mut model = model(json!({"kind": "profile_normal"}));
            model["features"][0] = json!({"id": "plate", "definition": {"kind": "operation", "value": {"kind": "sheet_metal_base_flange", "value": {"profile": {"kind": "sketch_regions", "value": {"sketch": "s"}}, "thickness": 3.0, "side": side}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
            model
        };
        // A point's side edge runs the thickness from the sketch plane, on the flange's side.
        assert_eq!(
            select(&flange("forward"), json!([edge("plate", "corner", 18)])),
            Ok(vec![[10.0, 15.0, 3.5]])
        );
        assert_eq!(
            select(&flange("reverse"), json!([edge("plate", "corner", 18)])),
            Ok(vec![[10.0, 15.0, 0.5]])
        );
        // A line's edge on the far face sits at the thickness; on the sketch plane, at none.
        assert_eq!(
            select(
                &flange("forward"),
                json!([edge("plate", "side", 10), edge("plate", "side", 2)])
            ),
            Ok(vec![[0.0, 15.0, 5.0], [0.0, 15.0, 2.0]])
        );
        let error = select(&flange("symmetric"), json!([edge("plate", "corner", 18)])).unwrap_err();
        assert!(error.contains("both sides of its sketch"), "{error}");
    }

    /// The 12 edges of the cube from (`x0`, 0, 0) to (`x0` + 10, 10, 10), as body `name`.
    fn cube(name: &str, x0: f64) -> (String, Vec<crate::verify::ReplayedEdge>) {
        let corner = |i: usize| {
            [0, 1, 2].map(|axis| {
                let at = if (i >> axis) & 1 == 1 { 10.0 } else { 0.0 };
                if axis == 0 {
                    x0 + at
                } else {
                    at
                }
            })
        };
        let mut edges = Vec::new();
        for i in 0..8 {
            for axis in 0..3 {
                if (i >> axis) & 1 == 0 {
                    edges.push(line(corner(i), corner(i | (1 << axis))));
                }
            }
        }
        (name.to_owned(), edges)
    }

    fn line(start: [f64; 3], end: [f64; 3]) -> crate::verify::ReplayedEdge {
        crate::verify::ReplayedEdge {
            start,
            end,
            mid: [0, 1, 2].map(|k| (start[k] + end[k]) / 2.0),
            length: super::distance(start, end),
            name: String::new(),
            index: None,
            circle: None,
        }
    }

    /// The top front edge, from (`x0`, 0, 10) to (`x0` + 10, 0, 10), between the top (Z = 10) and
    /// the front face (Y = 0).
    fn top_front(x0: f64) -> super::Input {
        super::Input {
            point: [x0 + 5.0, 0.0, 10.0],
            ends: ([x0, 0.0, 10.0], [x0 + 10.0, 0.0, 10.0]),
            tangent: [1.0, 0.0, 0.0],
            length: 10.0,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        }
    }

    /// The planar face along X from `x0` to `x0` + 10 through the lines at (Y, Z) `a` and `b`.
    fn face(a: [f64; 2], b: [f64; 2], x0: f64) -> super::SourceFace {
        let (dy, dz) = (b[0] - a[0], b[1] - a[1]);
        let length = (dy * dy + dz * dz).sqrt();
        let normal = [0.0, dz / length, -dy / length];
        let along = |[y, z]: [f64; 2]| ([x0, y, z], [x0 + 10.0, y, z]);
        super::SourceFace {
            normal,
            offset: normal[1] * a[0] + normal[2] * a[1],
            lines: vec![along(a), along(b)],
        }
    }

    /// The chamfer faces of the top front edge: 1 mm on the top and 3 mm on the front face, or
    /// the other way round, from `x0`.
    fn top_first(x0: f64) -> super::SourceFace {
        face([1.0, 10.0], [0.0, 7.0], x0)
    }

    fn front_first(x0: f64) -> super::SourceFace {
        face([0.0, 9.0], [3.0, 10.0], x0)
    }

    fn unequal(second: super::Second, faces: Vec<super::SourceFace>) -> super::Unequal {
        super::Unequal {
            distance: 1.0,
            second,
            faces,
            circles: Vec::new(),
            firsts: Vec::new(),
            unnamed: false,
            fillet: false,
            evidence: "final faces",
            binding: None,
        }
    }

    /// `body` as SolidCraft rebuilds it after its top front edge is cut along these lines at
    /// (Y, Z), from `x0`.
    fn cut_along(
        mut body: (String, Vec<crate::verify::ReplayedEdge>),
        x0: f64,
        lines: &[[f64; 2]],
    ) -> (String, Vec<crate::verify::ReplayedEdge>) {
        for [y, z] in lines {
            body.1.push(line([x0, *y, *z], [x0 + 10.0, *y, *z]));
        }
        body
    }

    fn two_offsets(edges: &[&str], weight: Value) -> Value {
        json!([{"edges": picks(edges), "tangency_weight": weight,
            "radius": {"kind": "asymmetric", "offset_one": 1.0, "offset_two": 3.0}}])
    }

    #[test]
    fn two_offset_fillets_are_written_with_a_setback_on_each_face() {
        let (fillet, _) = blend(
            "fillet",
            two_offsets(&["a"], json!(1.0)),
            json!({}),
            Some(crate::SolidCraftVersion::V0_68_0),
        )
        .unwrap();
        assert_eq!(fillet["type"], "fillet");
        assert_eq!(fillet["style"]["type"], "two_distance");
        assert_ne!(fillet["radius"], fillet["style"]["distance2"]);
        for weight in [Value::Null, json!(0.5)] {
            let error = blend("fillet", two_offsets(&["a"], weight), json!({}), None).unwrap_err();
            assert!(error.contains("tangency weight"), "{error}");
        }
        for version in ["0.54.0", "0.58.0", "0.67.0"] {
            let older = Some(version.parse().unwrap());
            let error =
                blend("fillet", two_offsets(&["a"], json!(1.0)), json!({}), older).unwrap_err();
            assert!(error.contains("0.68 or newer"), "{error}");
        }
    }

    /// The support faces of the top front edge's fillet: `top` mm in from the edge on the top
    /// face and `front` mm down the front face.
    fn supports(top: f64, front: f64) -> [super::SourceFace; 2] {
        let line = |y: f64, z: f64| ([0.0, y, z], [10.0, y, z]);
        [
            super::SourceFace {
                normal: [0.0, 0.0, 1.0],
                offset: 10.0,
                lines: vec![line(top, 10.0)],
            },
            super::SourceFace {
                normal: [0.0, -1.0, 0.0],
                offset: 0.0,
                lines: vec![line(0.0, 10.0 - front)],
            },
        ]
    }

    fn two_offset_cuts(
        second: f64,
        faces: Vec<super::SourceFace>,
        inputs: &[super::Input],
    ) -> Result<Vec<super::Cut>, String> {
        let mut unequal = unequal(super::Second::Distance(second), faces);
        unequal.fillet = true;
        super::cuts(&unequal, inputs, &vec![cube("A", 0.0)], &[])
    }

    #[test]
    fn schema_order_needs_no_final_faces_but_refuses_a_contradiction() {
        let input = top_front(0.0);
        let mut unequal = unequal(super::Second::Distance(3.0), vec![]);
        unequal.fillet = true;
        unequal.binding = Some(Ok(vec![(input.point, [0.0, 1.0, 0.0])]));
        let bodies = vec![cube("A", 0.0)];
        let cuts = super::cuts(&unequal, std::slice::from_ref(&input), &bodies, &[]).unwrap();
        assert!(cuts[0]
            .points
            .iter()
            .any(|&p| super::near(p, [5.0, 1.0, 10.0])));
        unequal.faces = supports(1.0, 3.0).to_vec();
        assert!(super::cuts(&unequal, std::slice::from_ref(&input), &bodies, &[]).is_ok());
        unequal.faces = supports(3.0, 1.0).to_vec();
        assert!(
            super::cuts(&unequal, std::slice::from_ref(&input), &bodies, &[])
                .unwrap_err()
                .contains("contradicts")
        );
        unequal.binding = Some(Err(super::order::UNRESOLVED.to_owned()));
        assert!(super::cuts(&unequal, &[input], &bodies, &[])
            .unwrap_err()
            .contains("cadmpeg#3624"));
    }

    #[test]
    fn stored_fillet_supports_prove_offsets_after_final_faces_disappear() {
        let mut topology = json!({"faces": [], "surfaces": [], "loops": [],
            "coedges": [], "edges": [], "vertices": [], "points": [], "curves": []});
        for (i, face) in supports(1.0, 3.0).into_iter().enumerate() {
            let id = format!("{i}");
            let (a, b) = face.lines[0];
            topology["faces"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": id, "surface": id,
                "loops": {"outer": id}}));
            topology["surfaces"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": id,
                "geometry": {"value": {"kind": "plane",
                    "normal": {"x": face.normal[0], "y": face.normal[1], "z": face.normal[2]},
                    "origin": {"x": a[0], "y": a[1], "z": a[2]}}}}));
            topology["loops"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": id,
                "boundary": {"coedges": [id]}}));
            topology["coedges"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": id, "edge": id}));
            topology["edges"].as_array_mut().unwrap().push(json!({"id": id,
                "ends": {"start": format!("{i}a"), "end": format!("{i}b")}, "carrier": {"curve": id}}));
            topology["curves"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": id,
                "geometry": {"value": {"kind": "line"}}}));
            for (suffix, position) in [("a", a), ("b", b)] {
                let vertex = format!("{i}{suffix}");
                topology["vertices"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": vertex, "point": vertex}));
                topology["points"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": vertex,
                        "position": {"x": position[0], "y": position[1], "z": position[2]}}));
            }
        }
        let model =
            json!({"faces": [], "history_bodies": [{"produced_by": "f", "topology": topology}]});
        let ctx = Context::testing(&model);
        let (own, evidence) = super::result_context(&json!({"id": "f"}), &ctx, true).unwrap();
        assert_eq!(evidence, "own result state");
        let faces = super::source_faces(own.first().unwrap()).unwrap();
        assert_eq!(faces.len(), 2);
        assert!(two_offset_cuts(3.0, faces, &[top_front(0.0)]).is_ok());
        assert!(
            two_offset_cuts(3.0, super::source_faces(&ctx).unwrap(), &[top_front(0.0)]).is_err()
        );
    }

    #[test]
    fn fillet_face_evidence_prefers_its_own_result_and_never_a_later_one() {
        let model = json!({"faces": [{"id": "final"}], "history_bodies": [
            {"produced_by": "f", "topology": {"faces": [{"id": "own"}]}},
            {"produced_by": "later", "topology": {"faces": [{"id": "later"}]}}
        ]});
        let ctx = Context::testing(&model);
        let feature = json!({"id": "f"});
        let (own, evidence) = super::result_context(&feature, &ctx, true).unwrap();
        assert_eq!(evidence, "own result state");
        assert_eq!(own.first().unwrap().arena("faces"), &[json!({"id": "own"})]);
        let absent = json!({"id": "absent"});
        let (final_body, evidence) = super::result_context(&absent, &ctx, true).unwrap();
        assert_eq!(evidence, "final faces");
        assert_eq!(
            final_body.first().unwrap().arena("faces"),
            &[json!({"id": "final"})]
        );
        // An existing result with no support faces must not borrow later/final faces.
        let empty = json!({"history_bodies": [{"produced_by": "f", "topology": {}}],
            "faces": [{"id": "final"}]});
        let ctx = Context::testing(&empty);
        let (own, evidence) = super::result_context(&feature, &ctx, true).unwrap();
        assert_eq!(evidence, "own result state");
        assert!(super::source_faces(own.first().unwrap())
            .unwrap()
            .is_empty());
        assert!(two_offset_cuts(3.0, vec![], &[top_front(0.0)]).is_err());
    }

    #[test]
    fn two_offset_fillets_take_the_face_order_the_source_faces_show() {
        let inputs = [top_front(0.0)];
        for (top, front) in [(1.0, 3.0), (3.0, 1.0)] {
            let cuts = two_offset_cuts(3.0, supports(top, front).to_vec(), &inputs).unwrap();
            let [cut] = cuts.as_slice() else {
                panic!("one cut: {cuts:?}");
            };
            let on_top = [5.0, top, 10.0];
            assert!(
                cut.points.iter().any(|&point| super::near(point, on_top)),
                "{cut:?}"
            );
        }
        let [top, _] = supports(1.0, 3.0);
        let error = two_offset_cuts(3.0, vec![top], &inputs).unwrap_err();
        assert!(error.contains("either way round"), "{error}");
        let both = [supports(1.0, 3.0), supports(3.0, 1.0)].concat();
        let error = two_offset_cuts(3.0, both, &inputs).unwrap_err();
        assert!(error.contains("both ways round"), "{error}");
        // Equal offsets leave nothing to choose.
        assert!(two_offset_cuts(1.0, supports(1.0, 1.0).to_vec(), &inputs).is_ok());
    }

    #[test]
    fn two_offset_fillets_take_curved_edges_only_on_from_a_straight_one() {
        // A quarter circle that runs on tangentially from the end of the top front edge.
        let arc = |y: f64| {
            let turn = std::f64::consts::FRAC_PI_4;
            super::Input {
                point: [10.0 + 5.0 * turn.sin(), y + 5.0 - 5.0 * turn.cos(), 10.0],
                ends: ([10.0, y, 10.0], [15.0, y + 5.0, 10.0]),
                tangent: [turn.cos(), turn.sin(), 0.0],
                length: 5.0 * std::f64::consts::FRAC_PI_2,
                straight: false,
                circle: None,
                slack: 0.0,
                curve: None,
            }
        };
        assert!(super::runs_on_from_straight(&[arc(0.0), top_front(0.0)]));
        assert!(!super::runs_on_from_straight(&[arc(30.0), top_front(0.0)]));
        assert!(!super::runs_on_from_straight(&[arc(0.0)]));
        let faces = supports(1.0, 3.0).to_vec();
        let cuts = two_offset_cuts(3.0, faces, &[top_front(0.0), arc(0.0)]).unwrap();
        assert_eq!(cuts.len(), 1);
    }

    #[test]
    fn unequal_chamfers_take_the_face_order_the_source_body_shows() {
        let tan30 = std::f64::consts::FRAC_PI_6.tan();
        let input = top_front(0.0);
        let cuts = |unequal: &super::Unequal| {
            super::cuts(
                unequal,
                std::slice::from_ref(&input),
                &vec![cube("A", 0.0)],
                &[],
            )
        };
        let two = super::Second::Distance(3.0);
        let found = cuts(&unequal(two, vec![top_first(0.0)])).unwrap();
        let [cut] = found.as_slice() else {
            panic!("one cut: {found:?}");
        };
        assert!(super::near(cut.points[0], [5.0, 1.0, 10.0]), "{cut:?}");
        assert!(super::near(cut.points[1], [5.0, 0.0, 7.0]), "{cut:?}");
        let found = cuts(&unequal(two, vec![front_first(0.0)])).unwrap();
        let [cut] = found.as_slice() else {
            panic!("one cut: {found:?}");
        };
        assert!(super::near(cut.points[0], [5.0, 0.0, 9.0]), "{cut:?}");
        // 1 mm on the front face, 30 degrees from it: tan 30° on the top.
        let angle = super::Second::Angle(std::f64::consts::FRAC_PI_6);
        let tilted = face([0.0, 9.0], [tan30, 10.0], 0.0);
        let found = cuts(&unequal(angle, vec![tilted])).unwrap();
        let [cut] = found.as_slice() else {
            panic!("one cut: {found:?}");
        };
        assert!(super::near(cut.points[1], [5.0, tan30, 10.0]), "{cut:?}");
        // The cut is found on a body with edges along it, and not on the uncut cube.
        let cut_body = cut_along(cube("A", 0.0), 0.0, &[[0.0, 9.0], [tan30, 10.0]]);
        assert!(super::cut_as(found.as_slice(), "A", &vec![cut_body]));
        assert!(!super::cut_as(found.as_slice(), "A", &vec![cube("A", 0.0)]));
        let error = |faces| cuts(&unequal(two, faces)).unwrap_err();
        assert!(error(vec![]).contains("no chamfer face"));
        assert!(error(vec![top_first(0.0), front_first(0.0)]).contains("both ways round"));
        // Without the top face's edge at one end, the faces cannot be told apart there.
        let mut open = cube("A", 0.0);
        open.1.retain(|edge| {
            !(super::near(edge.start, [0.0, 0.0, 10.0]) && super::near(edge.end, [0.0, 10.0, 10.0]))
        });
        let error = super::cuts(
            &unequal(two, vec![top_first(0.0)]),
            std::slice::from_ref(&input),
            &vec![open],
            &[],
        );
        assert!(error.unwrap_err().contains("cannot be told apart"));
    }

    /// A final body that shows the chamfer both ways round leaves the order open; the source's
    /// reference face closes it, and a reference the body does not bear out stays refused.
    #[test]
    fn a_reference_face_settles_which_face_takes_the_first_distance() {
        let input = top_front(0.0);
        let at = input.point;
        let cuts = |unequal: &super::Unequal| {
            super::cuts(
                unequal,
                std::slice::from_ref(&input),
                &vec![cube("A", 0.0)],
                &[],
            )
        };
        let two = super::Second::Distance(3.0);
        let mut both = unequal(two, vec![top_first(0.0), front_first(0.0)]);
        assert!(cuts(&both).unwrap_err().contains("both ways round"));
        // The top face (normal up) first, then the front face (normal along Y).
        both.firsts = vec![(at, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0])];
        let found = cuts(&both).unwrap();
        assert!(
            super::near(found[0].points[0], [5.0, 1.0, 10.0]),
            "{found:?}"
        );
        assert!(
            super::near(found[0].points[1], [5.0, 0.0, 7.0]),
            "{found:?}"
        );
        both.firsts = vec![(at, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])];
        let found = cuts(&both).unwrap();
        assert!(
            super::near(found[0].points[0], [5.0, 0.0, 9.0]),
            "{found:?}"
        );
        // Planes that are neither of the edge's faces.
        both.firsts = vec![(at, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])];
        let error = cuts(&both).unwrap_err();
        assert!(error.contains("not the two faces"), "{error}");
        // The source's body shows the top face first only, so a reference putting the front
        // face first contradicts it.
        let mut shown = unequal(two, vec![top_first(0.0)]);
        shown.firsts = vec![(at, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])];
        let error = cuts(&shown).unwrap_err();
        assert!(error.starts_with(super::REFERENCE), "{error}");
        assert!(error.contains("on the other face"), "{error}");
        // A body that shows neither order bears out no reference.
        shown.faces = Vec::new();
        let error = cuts(&shown).unwrap_err();
        assert!(error.contains("no chamfer face where"), "{error}");
        shown.faces = vec![top_first(0.0)];
        // A reference for another edge leaves this one to the body alone.
        shown.firsts = vec![([50.0, 0.0, 10.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])];
        assert!(cuts(&shown).is_ok());
        // A reference that cannot be identified leaves the order to the body, and is named
        // where the body does not settle it.
        let mut unnamed = unequal(two, vec![top_first(0.0)]);
        unnamed.unnamed = true;
        assert!(cuts(&unnamed).is_ok());
        for (faces, why) in [
            (vec![top_first(0.0), front_first(0.0)], "both ways round"),
            (Vec::new(), "either face order"),
        ] {
            unnamed.faces = faces;
            let error = cuts(&unnamed).unwrap_err();
            assert!(error.starts_with(super::REFERENCE), "{error}");
            assert!(error.contains(why), "{error}");
        }
    }

    /// Two cubes whose top front edges lie on one line, chamfered the opposite way round: A with
    /// its distance on the top face, B on the front face. Each proof stays on its own body and
    /// its own stretch of that line.
    #[test]
    fn unequal_chamfers_on_collinear_edges_of_two_bodies_keep_apart() {
        let two = super::Second::Distance(3.0);
        let inputs = [top_front(0.0), top_front(20.0)];
        let before = vec![cube("A", 0.0), cube("B", 20.0)];
        // B's chamfer face lies on the plane A's would have the other way round.
        let faces = vec![top_first(0.0), front_first(20.0)];
        let cuts = super::cuts(&unequal(two, faces), &inputs, &before, &[]).unwrap();
        let [a, b] = cuts.as_slice() else {
            panic!("two cuts: {cuts:?}");
        };
        assert_eq!((a.body.as_str(), b.body.as_str()), ("A", "B"));
        assert!(super::near(a.points[0], [5.0, 1.0, 10.0]), "{a:?}");
        assert!(super::near(b.points[0], [25.0, 0.0, 9.0]), "{b:?}");
        let a_right = [[1.0, 10.0], [0.0, 7.0]];
        let a_wrong = [[0.0, 9.0], [3.0, 10.0]];
        // Both cut as the source has them.
        let right = vec![
            cut_along(cube("A", 0.0), 0.0, &a_right),
            cut_along(cube("B", 20.0), 20.0, &a_wrong),
        ];
        assert!(super::cut_as(&cuts, "A", &right));
        assert!(super::cut_as(&cuts, "B", &right));
        // Each the wrong way round: B's edges then lie on A's lines, which does not prove A.
        let wrong = vec![
            cut_along(cube("A", 0.0), 0.0, &a_wrong),
            cut_along(cube("B", 20.0), 20.0, &a_right),
        ];
        assert!(!super::cut_as(&cuts, "A", &wrong));
        assert!(!super::cut_as(&cuts, "B", &wrong));
        // An edge on A along its line but beyond its input edge does not prove it either.
        let mut beyond = cube("A", 0.0);
        for [y, z] in a_right {
            beyond.1.push(line([12.0, y, z], [14.0, y, z]));
        }
        assert!(!super::cut_as(&cuts, "A", &vec![beyond]));
    }

    const TAU: f64 = std::f64::consts::TAU;

    /// The top edge of a hole of radius 2.5 about (5, 5) down through the cube, starting at
    /// (7.5, 5, 10), with its midpoint opposite.
    fn hole_top() -> super::Input {
        let (start, point, tangent) = ([7.5, 5.0, 10.0], [2.5, 5.0, 10.0], [0.0, -1.0, 0.0]);
        let circle = super::CutCircle::closed(start, point, tangent).unwrap();
        super::Input {
            point,
            ends: (start, start),
            tangent,
            length: TAU * 2.5,
            straight: false,
            slack: 0.0,
            curve: None,
            circle: Some((
                super::Circle {
                    center: circle.centre,
                    normal: circle.axis,
                    radius: circle.radius,
                    x: [1.0, 0.0, 0.0],
                    y: [0.0, 1.0, 0.0],
                },
                Some("A".to_owned()),
            )),
        }
    }

    /// A closed rebuilt edge around the circle about (5, 5, `z`) square to Z of `radius`,
    /// starting at `seam` radians from +X, between the faces `name`.
    fn ring(z: f64, radius: f64, seam: f64, name: &str) -> crate::verify::ReplayedEdge {
        let at = |angle: f64| [5.0 + radius * angle.cos(), 5.0 + radius * angle.sin(), z];
        crate::verify::ReplayedEdge {
            start: at(seam),
            end: at(seam),
            mid: at(seam + std::f64::consts::PI),
            length: TAU * radius,
            name: name.to_owned(),
            index: None,
            circle: Some(crate::verify::ReplayedCircle {
                center: [5.0, 5.0, z],
                axis: [0.0, 0.0, 1.0],
                radius,
                length: TAU * radius,
                whole: true,
            }),
        }
    }

    /// The cube with the hole, its top edge seamed elsewhere than the source's.
    fn holed(name: &str) -> (String, Vec<crate::verify::ReplayedEdge>) {
        let mut body = cube(name, 0.0);
        body.1.push(ring(10.0, 2.5, 1.0, "wall|top"));
        body.1.push(ring(0.0, 2.5, 1.0, "wall|bottom"));
        body
    }

    /// SolidCraft's faces of the hole's top edge: the top outside the hole, the wall below it.
    fn hole_faces() -> Vec<crate::verify::ReplayedFace> {
        let face = |name: &str, normal, cylinder, point| crate::verify::ReplayedFace {
            name: name.to_owned(),
            area: 1.0,
            normal,
            cylinder,
            point,
        };
        vec![
            face("top", Some([0.0, 0.0, 1.0]), None, [5.0, 1.0, 10.0]),
            face(
                "wall",
                None,
                Some(crate::verify::ReplayedCylinder {
                    origin: [5.0, 5.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    radius: 2.5,
                }),
                [2.5, 5.0, 4.0],
            ),
            face("bottom", Some([0.0, 0.0, -1.0]), None, [5.0, 1.0, 0.0]),
        ]
    }

    fn circle(z: f64, radius: f64) -> super::CutCircle {
        super::CutCircle {
            centre: [5.0, 5.0, z],
            axis: [0.0, 0.0, 1.0],
            radius,
        }
    }

    #[test]
    fn a_closed_edge_is_a_full_circle_only_with_its_midpoint_opposite_and_tangent_across() {
        let input = hole_top();
        let circle = super::CutCircle::from(&input.circle.unwrap().0);
        assert!(super::near(circle.centre, [5.0, 5.0, 10.0]));
        assert!((circle.radius - 2.5).abs() < 1e-12);
        assert!(super::parallel(circle.axis, [0.0, 0.0, 1.0]));
        // A tangent along the diameter: not a circle through these points.
        let along = super::CutCircle::closed([7.5, 5.0, 10.0], [2.5, 5.0, 10.0], [1.0, 0.0, 0.0]);
        assert!(along.is_none());
        // The carrier is the one the input topology stores; nothing in the geometry arenas
        // carries the history edge id.
        let model = |tangent: [f64; 3]| {
            json!({"feature_input_topologies": [{"id": "st", "input_of": "f", "edges": ["e"],
            "edge_geometry": [{"edge": "e", "start": {"x": 7.5, "y": 5.0, "z": 10.0}, "end": {"x": 7.5, "y": 5.0, "z": 10.0},
                "interior": {"x": 2.5, "y": 5.0, "z": 10.0},
                "tangent": {"x": tangent[0], "y": tangent[1], "z": tangent[2]}, "faces": [],
                "carrier": {"range": [-std::f64::consts::PI, std::f64::consts::PI], "curve": {
                    "kind": "circle", "center": {"x": 5.0, "y": 5.0, "z": 10.0},
                    "axis": {"x": 0.0, "y": 0.0, "z": 1.0}, "radius": 2.5}}}],
            "bodies": [], "faces": [], "vertices": []}]})
        };
        let group = json!({"edges": {"kind": "historical", "value": {"state": "st", "edges": ["e"], "native": "n"}},
            "radius": {"kind": "constant", "radius": 1.0}});
        let feature = json!({"id": "f", "name": "Fillet", "definition": {"kind": "operation", "value": {"kind": "fillet", "value": {"groups": [group]}}}});
        let wrong = model([1.0, 0.0, 0.0]);
        let mut ctx = Context::testing(&wrong);
        ctx.target_version = crate::SolidCraftVersion::V0_44_1;
        let error = super::map(
            &feature,
            super::super::operation(&feature),
            &mut ctx,
            &mut dutchman_core::Report::default(),
        )
        .unwrap_err();
        assert!(error.contains("other than proven circles"), "{error}");
        // The consistent tangent maps the fillet from the input topology alone.
        let right = model([0.0, 1.0, 0.0]);
        let mut ctx = Context::testing(&right);
        ctx.target_version = crate::SolidCraftVersion::V0_44_1;
        let mapped = super::map(
            &feature,
            super::super::operation(&feature),
            &mut ctx,
            &mut dutchman_core::Report::default(),
        );
        assert!(mapped.is_ok(), "{mapped:?}");
        // Without a stored carrier the closed edge is refused.
        let mut bare = right.clone();
        bare["feature_input_topologies"][0]["edge_geometry"][0]
            .as_object_mut()
            .unwrap()
            .remove("carrier");
        let mut ctx = Context::testing(&bare);
        ctx.target_version = crate::SolidCraftVersion::V0_44_1;
        let error = super::map(
            &feature,
            super::super::operation(&feature),
            &mut ctx,
            &mut dutchman_core::Report::default(),
        )
        .unwrap_err();
        assert!(
            error.contains("no resolved historical curve carrier"),
            "{error}"
        );
    }

    #[test]
    fn a_full_circle_is_found_by_its_center_and_radius_wherever_its_seam_lies() {
        let pending = proof(vec![hole_top()]);
        let found = super::prove(&pending, &vec![holed("A")], &[]).unwrap();
        assert_eq!(found[0].body, "A");
        // The measured circular piece's midpoint is independent of the source seam.
        let quarter = 1.0 + std::f64::consts::PI;
        let [pick] = found[0].points.as_slice() else {
            panic!("{found:?}");
        };
        assert!(
            super::near(
                *pick,
                [5.0 + 2.5 * quarter.cos(), 5.0 + 2.5 * quarter.sin(), 10.0]
            ),
            "{pick:?}"
        );
        // The measured circular carrier stays distinct from a straight seam edge,
        // even when the source midpoint coincides with the rebuilt seam vertex.
        let mut seamed_there = cube("A", 0.0);
        seamed_there
            .1
            .push(ring(10.0, 2.5, std::f64::consts::PI, "wall|top"));
        seamed_there.1.push(line([2.5, 5.0, 0.0], [2.5, 5.0, 10.0]));
        let found = super::prove(&pending, &vec![seamed_there], &[]).unwrap();
        assert!(
            super::near(found[0].points[0], [7.5, 5.0, 10.0]),
            "{found:?}"
        );
        let reason = |edge: crate::verify::ReplayedEdge| {
            let mut body = cube("A", 0.0);
            body.1.push(edge);
            super::prove(&pending, &vec![body], &[]).unwrap_err()
        };
        // Another radius, or another plane through the same center.
        let wider = reason(ring(10.0, 3.0, 1.0, ""));
        assert!(wider.contains("closed input edge"), "{wider}");
        let mut tilted = ring(10.0, 2.5, 0.0, "");
        tilted.start = [5.0, 5.0, 12.5];
        tilted.end = tilted.start;
        tilted.mid = [5.0, 5.0, 7.5];
        assert!(reason(tilted).contains("closed input edge"));
        // SolidCraft's length of a closed edge falls short of the circumference (15.6826 for
        // this circle in 0.44.1), so it is not compared.
        let mut sampled = cube("A", 0.0);
        let mut seamed = ring(10.0, 2.5, 1.0, "");
        seamed.length = 15.682587880594888;
        sampled.1.push(seamed);
        assert!(super::prove(&pending, &vec![sampled], &[]).is_ok());
        // A curved edge through its midpoint that is not closed is not the circle.
        let mut open = ring(10.0, 2.5, 0.0, "");
        open.end = [5.0, 7.5, 10.0];
        open.mid = [2.5, 5.0, 10.0];
        assert!(reason(open).contains("closed input edge"));
    }

    #[test]
    fn a_45_degree_chamfer_on_a_full_circle_needs_a_plane_and_a_coaxial_cylinder() {
        let mut pending = proof(vec![hole_top()]);
        pending.angle_chamfer = true;
        let bodies = vec![holed("A")];
        let error = super::prove(&pending, &bodies, &[]).unwrap_err();
        assert!(error.contains("non-perpendicular"), "{error}");
        assert!(super::prove(&pending, &bodies, &[hole_faces()]).is_ok());
        // A cone in place of the cylinder, or a cylinder of another radius, is not square.
        let mut cone = hole_faces();
        cone[1].cylinder = None;
        assert!(super::prove(&pending, &bodies, &[cone]).is_err());
        let mut wider = hole_faces();
        if let Some(cylinder) = wider[1].cylinder.as_mut() {
            cylinder.radius = 3.0;
        }
        assert!(super::prove(&pending, &bodies, &[wider]).is_err());
    }

    #[test]
    fn unequal_chamfers_on_a_full_circle_take_the_order_the_source_circles_show() {
        let input = hole_top();
        let with = |second, circles| super::Unequal {
            distance: 1.0,
            second,
            faces: Vec::new(),
            circles,
            firsts: Vec::new(),
            unnamed: false,
            fillet: false,
            evidence: "final faces",
            binding: None,
        };
        let cuts = |unequal: &super::Unequal, faces: &[Vec<crate::verify::ReplayedFace>]| {
            super::cuts(
                unequal,
                std::slice::from_ref(&input),
                &vec![holed("A")],
                faces,
            )
        };
        let faces = [hole_faces()];
        let two = super::Second::Distance(2.0);
        // 1 mm out across the top, 2 mm down the wall.
        let top_first = vec![circle(10.0, 3.5), circle(8.0, 2.5)];
        let found = cuts(&with(two, top_first.clone()), &faces).unwrap();
        assert!(
            super::near(found[0].points[0], [1.5, 5.0, 10.0]),
            "{found:?}"
        );
        assert!(
            super::near(found[0].points[1], [2.5, 5.0, 8.0]),
            "{found:?}"
        );
        // 1 mm down the wall, 2 mm out across the top.
        let wall_first = vec![circle(10.0, 4.5), circle(9.0, 2.5)];
        let found = cuts(&with(two, wall_first.clone()), &faces).unwrap();
        assert!(
            super::near(found[0].points[0], [2.5, 5.0, 9.0]),
            "{found:?}"
        );
        // 1 mm down the wall at 30 degrees from it: tan 30° out across the top.
        let tan30 = std::f64::consts::FRAC_PI_6.tan();
        let angle = super::Second::Angle(std::f64::consts::FRAC_PI_6);
        let tilted = vec![circle(10.0, 2.5 + tan30), circle(9.0, 2.5)];
        let found = cuts(&with(angle, tilted), &faces).unwrap();
        assert!(super::near(found[0].points[1], [2.5 - tan30, 5.0, 10.0]));
        // SolidCraft's cut is proven by its own circles, seamed anywhere.
        let found = cuts(&with(two, top_first.clone()), &faces).unwrap();
        let mut after = holed("A");
        after.1.push(ring(10.0, 3.5, 2.0, ""));
        after.1.push(ring(8.0, 2.5, 3.0, ""));
        assert!(super::cut_as(&found, "A", &vec![after]));
        assert!(!super::cut_as(&found, "A", &vec![holed("A")]));
        let error = |circles, faces: &[Vec<_>]| cuts(&with(two, circles), faces).unwrap_err();
        assert!(error(vec![], &faces).contains("no chamfer face"));
        let both = [top_first.clone(), wall_first].concat();
        assert!(error(both, &faces).contains("both ways round"));
        assert!(error(top_first, &[]).contains("coaxial cylinder"));
    }

    /// The split-circle proof and the unequal chamfer's face order compose on the
    /// source owner even when a coincident rim exists on another body.
    #[test]
    fn unequal_chamfers_keep_measured_split_circle_paths_on_their_own_body() {
        let pieces = |z, radius, count| {
            (0..count)
                .map(|i| {
                    let turn = TAU / count as f64;
                    let start = 0.37 + i as f64 * turn;
                    let at =
                        |angle: f64| [5.0 + radius * angle.cos(), 5.0 + radius * angle.sin(), z];
                    let mut edge = ring(z, radius, start, "wall|top");
                    edge.mid = at(start + turn / 2.0);
                    edge.end = at(start + turn);
                    edge.length = radius * turn;
                    edge
                })
                .collect::<Vec<_>>()
        };
        let mut pending = proof(vec![hole_top()]);
        let unequal = super::Unequal {
            distance: 1.0,
            second: super::Second::Distance(2.0),
            faces: Vec::new(),
            circles: vec![circle(10.0, 3.5), circle(8.0, 2.5)],
            firsts: Vec::new(),
            unnamed: false,
            fillet: false,
            evidence: "final faces",
            binding: None,
        };
        pending.unequal = Some(unequal.clone());
        let before = vec![
            ("Other".to_owned(), pieces(10.0, 2.5, 2)),
            ("A".to_owned(), pieces(10.0, 2.5, 3)),
        ];
        let faces = [hole_faces(), hole_faces()];
        let selected = super::prove(&pending, &before, &faces).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].body, "A");
        assert_eq!(selected[0].points.len(), 3);
        let mut wrong_faces = before.clone();
        wrong_faces[1].1[1].name = "wall|absent".to_owned();
        assert!(super::prove(&pending, &wrong_faces, &faces)
            .unwrap_err()
            .contains("coaxial cylinder"));
        let cuts = super::cuts(&unequal, &pending.edges, &before, &faces).unwrap();
        assert_eq!(cuts[0].body, "A");
        let mut edges = pieces(10.0, 3.5, 2);
        edges.extend(pieces(8.0, 2.5, 3));
        let after = vec![("A".to_owned(), edges.clone())];
        assert!(super::cut_as(&cuts, "A", &after));
        // A duplicated piece must not pass the complete path proof.
        edges.push(edges[0].clone());
        assert!(!super::cut_as(&cuts, "A", &vec![("A".to_owned(), edges)]));
        assert!(!super::cut_as(
            &cuts,
            "A",
            &vec![("Other".to_owned(), after[0].1.clone())]
        ));
    }

    /// The quarter arc a 2 mm fillet leaves on the top of a 10 mm cube at its edge through the
    /// origin, as Fusion stores it and as SolidCraft rebuilds and names it.
    fn arc_input() -> super::Input {
        let h = std::f64::consts::FRAC_1_SQRT_2 * 2.0;
        super::Input {
            point: [2.0 - h, 2.0 - h, 10.0],
            ends: ([2.0, 0.0, 10.0], [0.0, 2.0, 10.0]),
            tangent: [
                -std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
            ],
            length: std::f64::consts::PI,
            straight: false,
            circle: None,
            slack: 0.0,
            curve: None,
        }
    }

    fn arc_edge() -> crate::verify::ReplayedEdge {
        crate::verify::ReplayedEdge {
            name: "F1:+z|F2:blend(F1:-x|F1:-y)".to_owned(),
            ..rebuilt(&arc_input())
        }
    }

    /// SolidCraft's faces beside that arc and the straight top edge after it: the top, the
    /// front and the rounded corner.
    fn arc_faces() -> Vec<crate::verify::ReplayedFace> {
        let face = |name: &str, normal, cylinder, point| crate::verify::ReplayedFace {
            name: name.to_owned(),
            area: 1.0,
            normal,
            cylinder,
            point,
        };
        vec![
            face("F1:+z", Some([0.0, 0.0, 1.0]), None, [5.0, 5.0, 10.0]),
            face("F1:-y", Some([0.0, -1.0, 0.0]), None, [6.0, 0.0, 5.0]),
            face(
                "F2:blend(F1:-x|F1:-y)",
                None,
                Some(crate::verify::ReplayedCylinder {
                    origin: [2.0, 2.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    radius: 2.0,
                }),
                [0.6, 0.6, 5.0],
            ),
        ]
    }

    #[test]
    fn generated_face_edges_keep_older_targets_as_geometry_with_a_reason() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.target_version = "0.18.2".parse().unwrap();
        let reason = super::named_edges(&json!({"value":{"edges":[]}}), &ctx).unwrap_err();
        assert!(
            reason.contains("need SolidCraft 0.60.0 or newer"),
            "{reason}"
        );
    }

    #[test]
    fn generated_face_queries_require_an_earlier_replayed_producer() {
        let model = model(json!({"kind":"profile_normal"}));
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert(
            "s".to_owned(),
            Mapped {
                feature: 1,
                normal: [0.0, 0.0, 1.0],
                origin: [0.0; 3],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
                point_displacement: 0.0,
                points: Vec::new(),
                shapes: BTreeMap::new(),
            },
        );
        let face = |role| {
            json!({"kind":"generated","value":{
            "kind":"face","feature":"extrude","role":{"kind":role}}})
        };
        assert!(super::named_face(&face("end"), &ctx)
            .unwrap_err()
            .contains("not generated by a replayed feature"));
        ctx.feature_ids.insert("extrude".to_owned(), 7);
        assert!(super::named_face(&face("end"), &ctx)
            .unwrap()
            .matches("F7:top"));
        assert!(super::named_face(&face("start"), &ctx)
            .unwrap()
            .matches("F7:bottom"));
        assert!(super::named_face(&face("side"), &ctx)
            .unwrap()
            .matches("F7:side:l1"));
        assert!(super::named_face(&face("seam"), &ctx).is_err());
        ctx.sketches.get_mut("s").unwrap().shapes.insert(
            "side".to_owned(),
            super::super::sketch::Shape::Curve(super::super::sketch::Curve {
                pieces: Vec::new(),
                index: 0,
                id: "l1".to_owned(),
                kind: "line",
                start: Some(0),
                end: Some(1),
                center: None,
            }),
        );
        let mut generated = face("side");
        generated["value"]["generator"] = json!({"kind":"sketch_entity","value":"side"});
        let query = super::named_face(&generated, &ctx).unwrap();
        assert!(query.matches("F7:side:l1"));
        assert!(!query.matches("F7:side:l2"));
        let mut indexed = face("side");
        indexed["value"]["index"] = json!(1);
        assert!(super::named_face(&indexed, &ctx)
            .unwrap_err()
            .contains("source generator or index"));
    }

    #[test]
    fn bounded_generated_faces_resolve_only_unique_input_adjacency() {
        let exact = |name: &str| super::NamedFace {
            name: name.to_owned(),
            family: false,
        };
        let row = super::NamedEdge {
            faces: [exact("F1:+z"), exact("F2:blend(F1:-x|F1:-y)")],
            ends: Vec::new(),
            indexed: false,
        };
        let bodies = vec![("Body".to_owned(), vec![arc_edge()])];
        let faces = vec![arc_faces()];
        let prove = |row| super::prove_named(&[row], &bodies, &faces);
        assert_eq!(prove(row.clone()).unwrap()[0].points, vec![arc_edge().mid]);
        let mut with_end = row.clone();
        with_end.ends.push(exact("F1:-y"));
        assert!(prove(with_end).unwrap_err().contains("no edge between"));
        let mut neighbor = arc_edge();
        neighbor.name = "F1:-y|F1:+z".to_owned();
        neighbor.end = super::add(neighbor.start, [4.0, 0.0, 0.0]);
        neighbor.mid = super::add(neighbor.start, [2.0, 0.0, 0.0]);
        neighbor.length = 4.0;
        neighbor.circle = None;
        let mut other = arc_edge();
        other.start = other.start.map(|v| v + 100.0);
        other.end = other.end.map(|v| v + 100.0);
        other.mid = other.mid.map(|v| v + 100.0);
        let split = vec![("Body".to_owned(), vec![arc_edge(), other, neighbor])];
        let mut constrained = row.clone();
        constrained.ends.push(exact("F1:-y"));
        assert!(super::prove_named(&[constrained], &split, &faces).is_ok());
        let mut indexed = row.clone();
        indexed.indexed = true;
        assert!(prove(indexed.clone()).is_ok());
        let mut first = arc_edge();
        first.name.push_str("#1");
        let mut second = arc_edge();
        second.name.push_str("#2");
        let duplicate = vec![("Body".to_owned(), vec![first, second])];
        for query in [row.clone(), indexed] {
            assert!(super::prove_named(&[query], &duplicate, &faces)
                .unwrap_err()
                .contains("ambiguous"));
        }
        let mut missing = row.clone();
        missing.faces[0] = exact("F99:top");
        assert!(prove(missing)
            .unwrap_err()
            .contains("missing from the replayed input body"));
        let empty = vec![("Body".to_owned(), Vec::new())];
        assert!(super::prove_named(&[row], &empty, &faces)
            .unwrap_err()
            .contains("no edge between"));
    }

    #[test]
    fn a_rebuilt_edge_names_its_two_faces_around_a_blend_face_name() {
        let faces = arc_faces();
        let [a, b] = super::edge_faces(&arc_edge(), &faces).unwrap();
        assert_eq!(a.name, "F1:+z");
        assert_eq!(b.name, "F2:blend(F1:-x|F1:-y)");
        for name in [
            "F1:+z",
            "F1:+z|F1:-y|F1:-x",
            "F1:+z|F2:blend(F1:-x|F1:-y",
            "F1:+z|F2:blend)F1:-x|F1:-y(",
            "F1:+z|F9:missing",
        ] {
            let edge = crate::verify::ReplayedEdge {
                name: name.to_owned(),
                ..arc_edge()
            };
            assert!(super::edge_faces(&edge, &faces).is_none(), "{name}");
        }
        // A name two faces share does not say which one the edge lies on.
        let mut twice = arc_faces();
        twice.push(twice[0].clone());
        assert!(super::edge_faces(&arc_edge(), &twice).is_none());
    }

    #[test]
    fn a_45_degree_chamfer_on_an_open_arc_needs_a_plane_and_a_coaxial_cylinder() {
        let input = arc_input();
        let edge = arc_edge();
        let edges = vec![edge.clone()];
        assert!(super::square(&input, &edge, &edges, &arc_faces()));
        assert!(!super::square(&input, &edge, &edges, &[]));
        let mut wider = arc_faces();
        if let Some(cylinder) = wider[2].cylinder.as_mut() {
            cylinder.radius = 3.0;
        }
        assert!(!super::square(&input, &edge, &edges, &wider));
        let mut shifted = arc_faces();
        if let Some(cylinder) = shifted[2].cylinder.as_mut() {
            cylinder.origin = [3.0, 2.0, 0.0];
        }
        assert!(!super::square(&input, &edge, &edges, &shifted));
        let mut tilted = arc_faces();
        tilted[0].normal = Some([0.0, 0.6, 0.8]);
        assert!(!super::square(&input, &edge, &edges, &tilted));
        // The proof of the whole selection: refused without SolidCraft's faces, kept with them.
        let mut pending = proof(vec![input]);
        pending.angle_chamfer = true;
        let bodies = vec![("unit cube".to_owned(), edges)];
        // A target before the support window never proves it from faces.
        assert!(!pending.needs_faces());
        let error = super::prove(&pending, &bodies, &[arc_faces()]).unwrap_err();
        assert!(error.contains("non-perpendicular"), "{error}");
        pending.square_faces = true;
        assert!(pending.needs_faces());
        let error = super::prove(&pending, &bodies, &[]).unwrap_err();
        assert!(error.contains("non-perpendicular"), "{error}");
        let selected = super::prove(&pending, &bodies, &[arc_faces()]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].body, "unit cube");
    }

    #[test]
    fn a_straight_edge_beside_an_arc_is_square_when_its_two_planes_are() {
        let input = super::Input {
            point: [6.0, 0.0, 10.0],
            ends: ([2.0, 0.0, 10.0], [10.0, 0.0, 10.0]),
            tangent: [1.0, 0.0, 0.0],
            length: 8.0,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        };
        let edge = crate::verify::ReplayedEdge {
            name: "F1:+z|F1:-y".to_owned(),
            ..rebuilt(&input)
        };
        // Its neighbor at one end is the arc, so the edges alone cannot show it square.
        let edges = vec![edge.clone(), arc_edge()];
        assert!(!super::right_angle(&edge, &edges));
        assert!(super::square(&input, &edge, &edges, &arc_faces()));
        assert!(!super::square(&input, &edge, &edges, &[]));
        let mut oblique = arc_faces();
        oblique[1].normal = Some([0.0, -0.8, 0.6]);
        assert!(!super::square(&input, &edge, &edges, &oblique));
        // A plane beside a cylinder is not two planes.
        let curved = crate::verify::ReplayedEdge {
            name: "F1:+z|F2:blend(F1:-x|F1:-y)".to_owned(),
            ..edge
        };
        assert!(!super::square(&input, &curved, &edges, &arc_faces()));
    }

    /// The straight top edge along the front of that cube, from the arc to the far corner.
    fn front_input() -> super::Input {
        super::Input {
            point: [6.0, 0.0, 10.0],
            ends: ([2.0, 0.0, 10.0], [10.0, 0.0, 10.0]),
            tangent: [1.0, 0.0, 0.0],
            length: 8.0,
            straight: true,
            circle: None,
            slack: 0.0,
            curve: None,
        }
    }

    fn front_edge() -> crate::verify::ReplayedEdge {
        crate::verify::ReplayedEdge {
            name: "F1:+z|F1:-y".to_owned(),
            ..rebuilt(&front_input())
        }
    }

    #[test]
    fn a_45_degree_chamfer_of_only_straight_edges_beside_an_arc_is_proven_from_faces() {
        let mut pending = proof(vec![front_input()]);
        pending.angle_chamfer = true;
        // Straight edges alone ask for SolidCraft's faces only on a target that proves them.
        assert!(!pending.needs_faces() && !pending.may_use_faces());
        let bodies = vec![("unit cube".to_owned(), vec![front_edge(), arc_edge()])];
        // An older target keeps the original geometry and names the release that maps it.
        let error = super::prove(&pending, &bodies, &[arc_faces()]).unwrap_err();
        assert!(error.contains("need SolidCraft 0.46.1 or newer"), "{error}");
        pending.square_faces = true;
        assert!(!pending.needs_faces() && pending.may_use_faces());
        let error = super::prove(&pending, &bodies, &[]).unwrap_err();
        assert!(error.contains("non-perpendicular"), "{error}");
        let selected = super::prove(&pending, &bodies, &[arc_faces()]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].body, "unit cube");
        // A straight edge with no curve beside it keeps the plain reason on an older target.
        let mut older = proof(vec![front_input()]);
        older.angle_chamfer = true;
        let bare = vec![("unit cube".to_owned(), vec![front_edge()])];
        let error = super::prove(&older, &bare, &[]).unwrap_err();
        assert!(error.contains("non-perpendicular"), "{error}");
    }

    #[test]
    fn a_45_degree_chamfer_needs_every_edge_its_tangent_chain_carries_it_to_square() {
        let edge = front_edge();
        let faces = arc_faces();
        let edges = vec![edge.clone(), arc_edge()];
        assert!(super::chain_square(&edge, &edges, &faces));
        // The arc it runs on to is not proven without its cylinder, or on a wider one.
        let flat: Vec<_> = faces.iter().take(2).cloned().collect();
        assert!(super::square_planes(&edge, &flat));
        assert!(!super::chain_square(&edge, &edges, &flat));
        let mut wider = arc_faces();
        if let Some(cylinder) = wider[2].cylinder.as_mut() {
            cylinder.radius = 3.0;
        }
        assert!(!super::chain_square(&edge, &edges, &wider));
        // An edge that leaves a vertex at an angle stops the chain, so it needs no proof: a
        // vertical side edge and a curve going down the far end, both without known faces.
        let side = crate::verify::ReplayedEdge {
            start: [10.0, 0.0, 10.0],
            end: [10.0, 0.0, 0.0],
            mid: [10.0, 0.0, 5.0],
            length: 10.0,
            name: "F1:-y|F1:+x".to_owned(),
            index: None,
            circle: None,
        };
        let h = std::f64::consts::FRAC_1_SQRT_2 * 2.0;
        let down = crate::verify::ReplayedEdge {
            start: [10.0, 0.0, 10.0],
            end: [10.0, -2.0, 8.0],
            mid: [10.0, -h, 8.0 + h],
            length: std::f64::consts::PI,
            name: "F9:a|F9:b".to_owned(),
            index: None,
            circle: None,
        };
        let around = vec![edge.clone(), arc_edge(), side, down];
        assert!(super::chain_square(&edge, &around, &faces));
        // A straight edge carried on past the arc must be two square planes too.
        let left = crate::verify::ReplayedEdge {
            start: [0.0, 2.0, 10.0],
            end: [0.0, 10.0, 10.0],
            mid: [0.0, 6.0, 10.0],
            length: 8.0,
            name: "F1:+z|F1:-x".to_owned(),
            index: None,
            circle: None,
        };
        let chained = vec![edge.clone(), arc_edge(), left];
        assert!(!super::chain_square(&edge, &chained, &faces));
        let mut sided = arc_faces();
        sided.push(crate::verify::ReplayedFace {
            name: "F1:-x".to_owned(),
            area: 1.0,
            normal: Some([-1.0, 0.0, 0.0]),
            cylinder: None,
            point: [0.0, 6.0, 5.0],
        });
        assert!(super::chain_square(&edge, &chained, &sided));
        // A neighbor only a few degrees off the edge's direction may still be carried on to, so
        // without its faces it stops the proof rather than being left out.
        let (c, s) = (5f64.to_radians().cos(), 5f64.to_radians().sin());
        let leaning = crate::verify::ReplayedEdge {
            start: [10.0, 0.0, 10.0],
            end: [10.0 + 8.0 * c, -8.0 * s, 10.0],
            mid: [10.0 + 4.0 * c, -4.0 * s, 10.0],
            length: 8.0,
            name: "F9:c|F9:d".to_owned(),
            index: None,
            circle: None,
        };
        let near_tangent = vec![edge.clone(), arc_edge(), leaning];
        assert!(!super::chain_square(&edge, &near_tangent, &faces));
        // A curve's direction comes from SolidCraft's measured carrier when the replay has one,
        // not from a display midpoint that sits off it.
        let mut measured = arc_edge();
        let true_mid = measured.mid;
        measured.mid = [true_mid[0] + 0.3, true_mid[1] + 0.3, true_mid[2]];
        let carrier = super::edge_circle(&arc_edge()).unwrap();
        measured.circle = Some(crate::verify::ReplayedCircle {
            center: carrier.centre,
            axis: carrier.axis,
            radius: carrier.radius,
            length: measured.length,
            whole: false,
        });
        let from_carrier = super::edge_circle(&measured).unwrap();
        assert_eq!(from_carrier, carrier);
    }
}
