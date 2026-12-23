# Design history readers

The design-layer projection reads extrusions, revolutions, holes, patterns,
body transforms, splits, lofts, and helical sweeps through the current projection
modules. Evaluated input states supply topology rather than final-body guesses.
Unsupported operands retain their existing refusal and final-geometry fallback.

The geometry in stored states is resolved only when a feature reads it; the
design's JSON rows carry only what each state evaluates. An input
inventory past 10,000 states is refused by the features that search it, with
their own reasons. Features that do not search it still convert.

The core's `design_history::hidden::snapshot` and
`design_history::retention::snapshot` helpers read visibility and dependency
closure for one scope from an already decoded document. These helpers are not
called by conversion and do not change default output. They return a complete
scope or decline with a reason; they never return a successful prefix or use
legacy model history as a fallback. Geometry is serialized only for these explicit
snapshot calls, not for ordinary history reads.

Visibility declines configured scopes and native FreeCAD container visibility.
Retention declines configured scopes, missing roots, missing seeds, ambiguous identities,
and over-budget dependencies. Both retain the bounds and refusal checks from the
original design-reader adapters.

Design sketch selections that identify carrier fragments by index and count still
need resolution into ordered boundaries with parameter ranges and traversal
directions. The current projection does not resolve those references; affected
history may stop at a crossed-profile refusal. Whole-carrier loops cannot safely
substitute for trimmed region boundaries.

Parameter ordinals in the model-history JSON view restart for each owner.
Two sketches can each own a dimension at ordinal zero; dimensions of the same
owner retain their relative order.

Region projection regressions build synthetic typed design sketches and selections
in code. Whole-region picks reference directed loops in the projected sketch;
tests resolve those loop references to check selected edges, holes, and shared-edge
traversal. Compressed native query decoding remains in cadmpeg.

The design reader retains source members as embedded assets. Equivalent geometry
and history can therefore have different retained source bytes, for example when
a bundle uses another accepted schema spelling or adds optional sketch information.
Regression comparisons verify those expected source differences explicitly and
require all remaining document fields to agree.

Parameter-binding regressions build typed design parameters with resolved quantity
caches and explicit expression-reference tokens. They check the consumer's projected
extent, parameter ownership, retained expression and dependency identities, and
`bound_parameter` source property. Source expression evaluation belongs to cadmpeg.

Onshape regression bundles distinguish final geometry exports from historical
body-detail snapshots. A snapshot used as a feature-input witness does not replace
the bundle's final STEP export. Typed historical edge picks use qualified geometry
identities in both the selection and the input-state membership list.

A negative revolution angle keeps its signed parameter value and an explicit
negative-angle refusal. A refused consumer does not acquire bound-parameter
metadata. An earlier refused assignment does not prevent an independently
resolved typed parameter from driving a later consumer.

Fragment reconstruction supports ellipse intersections with straight sketch lines
by transforming the line into the ellipse's unit-circle coordinates. It retains
rotated axes, bounded-arc intervals, and intervals crossing the ellipse seam.
Disjoint concentric nested ellipses and circles do not add cuts; other ellipse
and conic pairs remain unsupported until their intersections can be proved.

A spline is cut into Bézier spans, and the other curve is written as such spans too. Spans whose
control polygons are apart can't meet. The others are halved down to 0.00001 mm, and each place
that is left must be an end of one curve on the other, or one clean crossing, which is then
solved on both parameters. Everything else is refused as not decided, and the work is limited.
A piece across the seam of a closed spline becomes two boundary parts.

A stated boundary can hold several separate closed loops. When every curve end meets exactly
one other end, the exact lines, arcs, and ellipses decide what the loops mean. One loop around
all the others is an outline with holes. Loops side by side are several regions, for extrudes,
revolves, and sweeps; a loft section, a coil section, and a sheet-metal wall take one region and
name that in their refusal. Loops that touch, cross, or nest more than one deep, and curves whose
separation is not proved, are refused with that reason. Outlines run counterclockwise and holes
clockwise.

A trimmed region (one with pieces of curves) can also state loops that touch in single points as
one boundary: a circle tangent to a side of the plate it is cut from is part of the plate's outer
boundary, which then passes the touch point twice. Such a boundary comes apart into simple loops
in only one way, in whatever order it is stated, when it is in one part and no two loops share a
second point. The exact lines, arcs, and circles must then prove that the loops meet nowhere else
and that one lies around all the others. That one is the outline and the others are its holes,
beside the holes stated separately. A stated hole that is several such loops side by side is
several holes. Areas joined only in a point, loops that touch twice, a contact where the boundary
is not divided, and stated directions that put the region on both sides of a loop stay refused.
Where the curves leave this unproved, as with an ellipse or a spline, a boundary that states its
directions and closes as one walk is kept as that walk.

Unsupported thin features remain represented in the design layer. Regression
coverage checks their native fallback after a typed document round-trip, preserves
geometry and design records, and retains named refusal and source-fidelity checks.
An empty design arena is no longer the expected state for these features.

Translated ellipses with equal axes and radii use a shared unit-circle transform
to prove their intersections. Enclosing major-radius circles and enclosed
minor-radius disks can also prove strict separation or nesting without adding
profile cuts. The disk-separation proof declines tangencies and other inconclusive pairs.

Malformed-feature isolation coverage starts with the codec's retained unsupported
operation at the typed design boundary and an explicit rollback state. It requires
a single refusal naming that feature while independent sketch and extrusion
history and final geometry remain available. Neutral validation is retained.

Midpoint resource regressions distinguish logical curves from explicit design
endpoint records. Three midpoint carriers plus the source line and midpoint
project as four lines and nine points, including eight line endpoints. Coverage
keeps the admission-limit matrix and nine constraints, and checks the endpoint
geometry after a typed design round-trip.

Planar coincidence relations with two explicit entity operands retain both
identities as neutral coincidence loci. Other operand forms retain the native
fallback rather than guessing a local entity or dropping a constraint.

Fractional quantity regression coverage checks the retained quantity adapter
against a conflicting numeric default, then projects the resolved millimeter
value through an owned typed design parameter. It preserves the source expression,
consumer binding and expected extrusion length; native codec evaluation remains
a separate decoding responsibility.

Dimensional-quantity regressions retain the source unit/expression admission
matrix and project its result through typed parameters. Accepted length and
angle caches drive the expected extrusion or revolution; unread quantities
have no cache and require a named consumer refusal with an unresolved parameter.

Boolean-control regressions preserve direct admission checks for malformed and
repeated controls, then check typed direction and symmetry projection. Unread
controls retain a native feature with a named refusal; unread suppression does
not invent a suppression state. Source draft and second-side admission remain
the codec's responsibility.

Hole-location regression coverage decodes a compressed sketch-entity query and
uses that decoded identity as an explicit typed point selection. It checks that
only the chosen point enters the hole profile while the unused point remains
in the sketch, together with the sketch dependency and bore diameter.

Explicit hole targets use the same complete-input-body proof as extrusion
Booleans. A target list can be omitted from the projected row only when it names
exactly every body in a unique input state for that feature. Subsets, repeated
identities and missing, ambiguous, or unrelated input states remain refused.
Empty/default hole target operands retain their previous behavior.

When a file does not state a hole's target body, Dutchman settles it from these facts, in
this order:

1. A complete stored state before the hole that holds one body. Bodies of saved free edges
   don't count, because a hole cannot drill them.
2. The stored states before and after the hole. With complete states, exactly one body has to
   change. When a state leaves bodies out, the new faces of that body also have to be cylinders
   and cones of the hole's size on its axis, or flat floors square to it, and the final shape of
   every body left out must not have such a wall.
3. The timeline, when the states can't be compared and the steps before the hole prove that
   exactly one body exists.

Otherwise the history stops at the hole, and the message names the missing fact. A tapered
hole, a hole placed by a whole sketch, and a body moved from where its faces are stated are not
compared with a state that leaves bodies out.

Variable-warning regressions use typed parameters and literal fillet dimensions
with an evaluated input state. They retain source suppression-adapter checks and
exercise the active-consumer warning adapter directly, requiring one named loss
for an unbound variable use and no such loss for a suppressed consumer.

Optional sketch-information admission regressions check microversion and row-limit
refusals directly. Rejected metadata stays unavailable to history while source
bytes, independent feature responses, and the final STEP export remain available.
The STEP geometry must still decode and survive a typed round-trip and neutral
validation. Native Onshape codec diagnostics are a separate integration boundary.

A datum that cannot be projected still retains its references to other feature
records. Its picked helpers remain dependencies of the refused feature; they
must not be reported as unused merely because its placement is unresolved.

Resolved planar sketches retain their source-plane construction references as
helper dependencies. A solved frame alone does not imply that a binder is unused;
its source geometry must still satisfy the writer's existing helper checks.

When an Onshape Derived insert arrives only as a native operation, the projection
cannot supply a referenced design or publish its companion. Its refusal names that
missing reference and keeps the final geometry. Exporting the referenced Part Studio
as STEP and converting it separately is a workaround; it does not make the insert
editable.

A linked plane datum uses its resolved plane or an earlier resolved source datum.
A captured plane witness is used only with a current preceding evaluation. Its link
remains a dependency; links we can't follow and unresolved placements still stop history.

Synthetic ownership fixtures use complete codec/namespace identities and the
neutral expression grammar (`1[mm]`), with explicit unit declarations and resolved
caches. Current body selections use typed feature-result picks plus resolved
body identities so target-set checks reach the intended historical input state.

Whole design-region boundaries name their curve carriers without direction flags.
For lines and conics, projection follows the unique chain of matching endpoints
so adjacent regions can traverse a shared edge in opposite directions. A whole
circle or ellipse used as a hole runs opposite to its outer-boundary direction.
These remain whole sketch loops; recovering direction does not trim their curves
or include unselected sketch geometry.

A text whose outline the reader states as sketch curves is kept as those curves, and the
text itself gets no second row. A step that takes the whole sketch takes the letters'
loops with the sketch's other closed curves: a loop inside an odd number of others is a
hole, so the inside of an "o" is not part of the profile. The loops must close, and they
must not touch or cross; this is proved from the exact lines, arcs, and splines. When a
loop does not close, a segment is missing, or two loops cross, the step is refused and the
reason names the text. A step that picks regions takes only those.

Assembly completeness counts a component refused for missing placement once.
Bodies covered by that refusal do not add duplicate missing-occurrence entries;
independent decoded bodies with no written occurrence still count as omissions.

Tapped-hole history retains the named thread standard beside its designation.
An explicitly stated thread standard takes precedence over the hole's standard;
when the thread has none, both the name and size use the hole standard.

An input edge whose producer is not stated can still name one resolved edge of a
captured input state. It must pass the same input-membership and writer replay
proofs as a generated pick; a producer identity is not invented for it.
One-sided extrusion taper is projected when the source explicitly places its
neutral plane at the origin, tapers holes with the region, and states the forward
blind span and end angle. Other taper constructions keep a named refusal.

An appearance target without a written body name is called unwritable only when
an individual bounded STEP restatement proves that it yields no importable solid
or surface. This also covers siblings omitted before import naming is performed;
other restatement failures do not establish that classification.

Sketches whose owners are outside the timeline remain reference geometry. They
retain their entities without gaining an editable timeline feature. Synthetic
snapshot-only inputs use an unordered group rather than inventing a recipe.
When a synthetic producer explicitly clears its outputs, its previous tool and
after-feature checkpoints must also be removed; unrelated checkpoints remain.

Sketch dimensions become editable parameter references only when the design holds
one matching parameter with a finite numeric value. A missing or unresolved value
keeps the dimension as a native relation instead of inventing a usable dimension.

The FreeCAD preflight regression uses the public CC0 P01a sketch-and-pad fixture.
It requires full editable history both from the direct writer planner and through
preflight. A failure prints the forecast's planner detail, or the direct planner's
decode and planning reports, to distinguish missing reader data from planning loss.

Origin-neutral extrusion tapers retain signed end angles through the typed draft
operand for positive-distance, one-sided spans starting at the profile origin.
Symmetric, two-sided, unbounded, and independently drafted start spans remain
not supported yet; the original geometry is kept. The writer still applies its
release window, same-side-span, and unsupported-setting checks.

Loft curve-list sections use ordered sketch-entity picks, while selected regions
retain region picks. Projection keeps that distinction and the writer refuses a
curve-list section containing several loops. Native sections retain the diagnostic
that no resolved boundary or point was supplied.

A historical output binding needs a producing feature and stored geometry proving
the body. Final-body shorthand in synthetic fixtures must not survive removal of
that body as if it were independently captured history. A sketch's cached placement
also retains its construction prerequisites, so used datum helpers remain visible
in history reports. Typed native Inventor class labels of the form
`inventor:class_<eight hexadecimal digits>` retain the class-specific refusal;
the feature's display name is not used to infer its construction.

Point roles in the typed sketch retain curve endpoint identities for coincidence,
signed distance and endpoint tangency. Coincident coordinates alone do not establish
a tangent contact. A same-sketch projected or included curve retains its copy
relation when its solved geometry exactly matches the source curve.

A spatial extrusion can select an ordered chain of spatial sketch entities with
an explicitly stated plane. Projection keeps that frame; it does not infer a plane
from the curves or include unselected curves. The writer still checks that the
selected boundary is planar and closed, that its sketch is available earlier, and
that replay confirms the result against the source body.

The typed draft convention narrows material for a positive angle. Projection
converts that sign to the writer's outward taper convention on each travel side.
Inner loops stated to taper with the outer loop remain a named unsupported case.
Unsupported sweep interpolation and path options, flange widths, and height limits,
and placed holes constrained to sketch picks also retain their specific refusals.

Synthetic cached sketch placements carry prerequisite feature picks in construction
inputs. Construction post-processing steps are not feature dependencies.

Historical sweep edges may carry distinct native text names as provenance. Those
names do not prove geometry: every resolved edge must belong to exactly one
captured input state for the consuming feature. Missing or ambiguous states and
foreign edges retain their named refusals.

The projection reads the timeline and the operations without the geometry of the stored
states. A step's stored input and result are read from the decoded document instead.

Attached sheet-metal bends read the design schema's separate `transition_form`
and `transition_radius` fields and retain both in the projected transition.
Repeated resolved body picks keep a plain-language refusal even when typed
selection validation rejects the repeated identities first.

A sheet-metal bend along a line (a fold) is written as a SolidCraft sheet fold (0.69 or newer) when
the source states one sketch line, the angle, the radius (or a governing rule's) and the side it is
measured on, where the bend lies against the line, which face holds the line, and which side stays.
The base sheet must be otherwise unchanged and the line must lie on one of its two faces. A fold
along an edge or stated by its flat length is not supported yet. A refusal of an incomplete fold
names what the source leaves out.

Some sources keep only the final body and store no evaluation for a design. Their picked edge
ids belong to that final body, so a fillet or chamfer finds each edge on the body SolidCraft
rebuilds just before the blend, by the line or circle the pick's witness states. Exactly one
rebuilt edge must lie on it, and a stated producing feature must be written earlier in the
history. Otherwise the blend is refused with the reason: no rebuilt edge or more than one lies on
the carrier, or the carrier is another kind of curve. A straight edge stated by its two ends and
their direction is found by those ends; a witness point stated beside them must lie between them.
A rule that lists its edges and states no result is read as that list, with the same limits on
tangent propagation as elsewhere. A pick with no witness carrier, and a design
scope that has evaluations but none holding the pick, still report that the historical input
topology is missing. A distance-and-angle or two-distance chamfer works with these picks, and with
edges named by their two generated faces: a 45-degree one needs faces that meet square, and an
unequal one needs a straight edge and takes the face for its first distance from the source's final
body. A chamfer whose distances offset the faces needs them to meet square on the rebuilt body,
on these picks and on every edge a tangent chain carries. Curvature-continuous and two-offset fillets are not supported with either kind of pick yet.

## Assigned variables

An Onshape assigned variable is a parameter, not a shape, so its row in the tree builds nothing.
Its parameter is found by the feature that owns it, by the feature's own id for a variable of the
whole Part Studio, or else by its history position.

## Full turns

A revolve end stated as through all is a full turn, however the source states the angle
otherwise. CADIR states a full turn from the profile plane this way.

## Steps with an unread pick

A step can state its type and sizes while one of its edges, faces, bodies, or profiles is not
resolved. The history stops at that step with the reason, and nothing is built from it. Its kind
and stated values are kept beside the feature rows (`Projected::stated`), never on a row, so a
reader that looks for the sketches or faces a row uses does not find those of an incomplete step.
The report shows them as `history.features[].stated`.

The kept kind also answers what the step does to the bodies before it, only where the kind alone
settles it: a sketch or a datum builds nothing, a fillet or a chamfer only rounds edges, and a hole
re-applies to a body that already holds it. An extrude, revolve, sweep, or loft can add or remove
material, so its effect stays unknown.

## Imported solids

A design feature that stores geometry records where the geometry came from. An imported or
copied solid is brought over as an imported solid, and a part that holds nothing else is
reported as having no feature history. A base feature keeps its place in the timeline.

## Parameters without a unit

A source can state a length or an angle without declaring a unit. Its value is read in
millimeters or degrees, and the history carries on.

## Tapered extrudes

A taper on one side, on both sides of a symmetric span, or a different taper on each side of a
two-sided span is carried. The taper must be measured from the profile. A taper where inner
loops follow the outer loop is refused by name.

## Bodies named without geometry

A feature result can name a body without its shape. Later features can still target that body.
Profile picks naming one feature result retain that producer identity when they also carry
native names or geometry witnesses. Picks with context, domain restrictions, or resolved
targets still require their own proof.

Source STEP pcurve warnings remain visible when a finite endpoint/locus witness
cannot establish global model-space curve equivalence and direction. Core maps
cadmpeg warnings to Degraded; it does not upgrade such a witness to a global proof
or silently discard the warning when STEP geometry accompanies native history.

Onshape's reader doesn't replay the stored geometry of a sheet-metal step and says so. That
diagnostic refuses no step here: the step's controls are read, and its rebuilt body is checked.

An Onshape sheet-metal rule that states only the shape of its bend relief keeps the sheet; the
report names the shape as not read. A relief width or depth stops the step. An Onshape edge pick
that names no input edge is matched by its ends, midpoint, and direction, and must match exactly
one. A flange whose source states no height datum, or that turns away from the side of its picked
edge, stays a named unsupported step. An Onshape flange that states no width spans its whole edge:
its reader states a width for a partial one. A width set back from the two ends of one edge of the
base sheet is written as `start_setback` and `end_setback` of SolidCraft's edge flange (0.69.0 or
newer). SolidCraft's start is the end met first walking along the edge with the sheet on the left,
seen from the side the sheet grows to from its sketch face; the first setback goes to the start or
the end by the point it is measured from. The reliefs beside those ends are SolidCraft's, which the
report names as assumed.

A corner break is projected as a fillet, or as a chamfer with equal legs, of the edge across the
sheet's thickness. Each corner must name one input edge, by its stored name or its geometry, and
that edge must be straight and as long as the thickness of a sheet made before it. A pick that names
a face, a vertex, an edge along the sheet, nothing, or more than one entity stops the step with that
reason.

Flange selection first checks whether every selected edge belongs to the historical
input body, then checks whether that input carries edge geometry. A foreign edge
therefore keeps its specific refusal even when the input geometry is incomplete.

A sweep whose selected region fails boundary reconstruction remains unprojected
with that boundary's specific refusal reason. Recording an unresolved region does
not establish a successfully projected editable sweep.
Synthetic generated-edge fixtures replace native-only identity annotations when
they state a sketch producer; resolved input identities and replay checks remain.
Corner Join needs SolidCraft 0.60.0 or newer, with separate refusal checks for older
targets. Typed sheet metal has no release gate, as before.

The STEP reader's `step/topology.pcurve-global-fidelity-unproved` warning stays
Degraded: finite endpoint and locus witnesses do not prove global model-space
point-set equality or direction. It originates in STEP decoding, before writer
projection; retaining a recipe cannot discharge that proof. Tests of a separate
recipe may allow this exact diagnostic while preserving their geometry, history
and other loss checks. A missing fillet row still fails its recipe assertion.

Native-operation refusals name the feature through the enclosing diagnostic;
they need not repeat the raw codec kind. A failed sketch replay with no editable
history that can open refuses output, rather than reporting a successful design
with differing geometry. Blends named by generated faces need SolidCraft 0.60.0.
Typed design combines retain their existing body and pinned-producer selection
paths, including tool naming, retention, and target-version checks. A previously
refused native pick can additionally resolve through its explicit neutral body
identity when exactly one earlier stored feature result holds that identity.
Missing, ambiguous, and forward identities remain refused; native expressions
are not interpreted. This fallback preserves join, cut, intersection, and tool retention.

FreeCAD construction binders retain their helper role when the typed operation
uses its `fcstd:` qualified source kind. Only the two known ShapeBinder and
SubShapeBinder classes receive that role. A used binder still needs proved
source geometry; unrelated codec names do not gain a helper exemption.

Symmetric span projection accepts an explicitly stated whole amount as the total
span, and a half amount as the distance on each side. The retained total/per_side
spellings keep the same interpretation. Missing or unknown measures, nonpositive
amounts and totals that overflow still decline; projection never guesses a measure.

An extrude that ends at a point is written as a fixed distance when the source states where
the point is: on a single picked vertex, or as the position it resolved to, with or without
that pick. The distance runs along the sketch normal from the start (the sketch plane or a
stated offset from it) to the point, and a symmetric extrude from the sketch plane gets that
distance on each side. The report says that the end no longer follows the point
(`history/point-end-fixed`). A point with no stated position, a point on or behind the start,
a taper, a start from a face or plane, and a symmetric extrude from an offset start remain
unsupported.

Stored input edges can be sampled from trimmed ellipses and polynomial or rational
B-splines, as well as lines and circles. Curved samples require a rigid body
placement (none stated means not moved), a finite trim range, a defined unit tangent
at an interior point, and evaluated endpoints within 0.001 mm of the edge's own
vertices. The stricter proof against SolidCraft's rebuilt edge still follows.
Missing vertices, unsupported placements, and unproven curve data retain the
existing refusal. Sampling does not enable curved flange attachments or relax
shell, draft, pattern, or blend replay checks.

SolidCraft conversion keeps design-layer loft source-option diagnostics in its report,
including when verification is turned off and the rebuilt history stays hidden beside
its original geometry.

A hole start pick may retain its native name beside a typed face target. Dutchman
uses that target only when it belongs to the hole's unique stored input topology;
it does not interpret the native name. Native-only targets, trimmed, or split
picks, witnesses, and missing or ambiguous input topology still stop the history
and preserve the original geometry.

Datum history accepts a driving feature as provenance only when the datum's own
construction has a complete resolved value. A feature's resolved result placement
is applied once after its operation; the placement construction's stored steps are
already included in its resolved frame. Unread operands, assembly participants,
configured placements, and placements without a complete finite rigid frame are
not supported yet. Existing datum construction steps remain part of the datum's
resolved value and are not replayed on that value.

Input profile picks with a surface witness use the stored topology immediately before
that step. A witness must identify exactly one face; the writer still proves its
complete boundary and matches it against the replayed input body. Mixed face and
sketch picks are refused as a complete selection. A feature reference used as a
sketch must carry exactly one sketch. Existing feature-result sweep operands retain
their producer identity and the writer's existing proof.

## The first body

A join with no body before it has nothing to join, so it makes the first body. This holds for
extrudes, revolves, lofts, and sweeps. Where the design does not state which bodies a join
takes, we read it this way only when no earlier feature can have made a body and the design
states that the result is a solid.

## Sketches a loft owns

A loft section or guide may be a sketch that belongs to the loft itself and that no timeline
feature carries. We write it just before the loft. A sketch owned by a later feature, or
carried by a feature that does not come before the loft, is refused.

Linked design source scopes stay in their companion document. Their features do
not replay in the host before the insert, where their body names would collide
with the inserted bodies. This does not establish captured Boolean results:
those still require evidence from the decoded history.
