# Onshape links and bundles

Part Studio bundles are decoded by cadmpeg and their editable history follows the shared
design-layer projection. If the codec refuses a dialect or capability, Dutchman tries its
legacy Part Studio reader and reports `onshape/in-tree-reader` with the codec’s reason.
The legacy reader also reads a Part Studio bundle whose history states an option that the codec
leaves out of a step that changes its shape: a flat-pattern extrude, smooth fillet corners, or a revolve end
that isn’t blind. The codec’s typed source history remains available for diagnosis and inspection
while the legacy history drives conversion.
A Part Studio bundle with incomplete rollback evidence or unsupported history operands keeps the
codec's history.
A feature with a named missing-evidence diagnostic stops editable replay at that feature;
earlier features remain editable. An unscoped diagnostic alone does not stop history.
Malformed containers and resource limits do not trigger the legacy reader.
An **Assembly** bundle keeps its subassemblies, whatever rollback evidence it states. The legacy
reader reads an assembly only when the codec refuses the bundle; it places every part at its
position in the whole assembly, without subassemblies.
The report names each Part Studio of an assembly by its own name.
In an assembly, a step with such an option is not dropped to the legacy reader: history stops at
that step, and the report names the Part Studio, the step and the option
(`onshape/history.option-not-supported`).
Unsupported individual features remain named native operations. The legacy reader keeps blind
start offsets, also on reversed extrudes; a variable that drives the distance is kept as its value
and reported. Any other start bound, and any enabled option it does not know, stops that step with
a reason that names it.

Use a **Part Studio** tab link to capture editable construction history, or open an
existing `.onshape-bundle` to convert it offline. Bundles fetched from **Assembly** links
convert with their subassemblies and each instance at its saved position; see
[mates](#assembly-mates).

In the desktop app, choose **Connect Onshape** (or **Onshape connected ✓**), then
paste the tab's browser address. The panel first offers **Export without an API key
(recommended)** through [CAD Lifeboat](#without-an-api-key-cad-lifeboat). For the API
route, use **Or use your own API keys** and the **Open** button after connecting.
The API route spends calls from your Onshape allowance; offline conversion spends none.

## Convert a local bundle

Assembly bundles also convert offline. Cadmpeg supplies the product identities and saved
occurrence transforms; Dutchman reads each captured Part Studio as it reads that studio alone,
with its own history, and reuses its parts for repeated instances. A diagnostic of one studio's
history does not stop another studio's.
Rotations and translations are retained (cadmpeg normalizes meters to millimeters).
Subassembly placements compose through their parents. Instances keep their stored positions,
and mates become joints there; see [mates](#assembly-mates). Missing studios, unavailable external documents,
and parts that cannot be matched are reported as losses while the remaining instances
convert. Conversion stops when no part at all can be placed, and names the reasons. Captured external parts use cadmpeg's decoded geometry and supported history.
Single-Part-Studio bundles retain their existing conversion behavior.

### Assembly mates

| Mate | In SolidCraft |
| --- | --- |
| Fastened | A rigid joint |
| Revolute | A revolute joint, with its smallest and largest angle |
| Slider | A slider joint, with its smallest and largest travel |
| Cylindrical, planar, pin slot, ball | Not converted yet; the parts keep their saved positions |

Limits count from the mate's own zero, where its two connectors line up, and are read from the
first connector to the second. The joint stands at the angle or distance the parts are saved at,
so opening the design moves nothing. An angle is taken in the turn its limits hold it in.

The current reader states no limit or offset values yet. A revolute or slider mate that has
them enabled is written without limits, and the report says they can't be read.

The joint is written without limits, and the report says why, when only one side is limited, the
saved position lies outside them, they span a full turn or more and fit the angle in several
turns, or the mate also has a value that can't be read yet. A mate whose parts aren't saved where
it would hold them is left out. A mate may join parts in different subassemblies. Parts and
subassemblies that the root assembly fixes are held to the design. A part that is fixed inside a
subassembly is not, because the subassembly may move; the report counts those, and any fixed
instance that was left out of the assembly.

### Local bundle contents

Dutchman reads a local `.onshape-bundle` containing a root Part Studio at one pinned
microversion, plus any captured Derived studios at their own pinned versions. Conversion is offline. No account, API keys, network connection, or
Onshape installation is used by this reader.

```sh
dutchman convert bracket.onshape-bundle bracket.sc
```

The [SolidCraft plugin](solidcraft-plugin.md) opens the same bundle with **File > Open**, with
the same reader and the same report. It stays offline too: the plugin asks for no network
access, and making a bundle (`dutchman onshape fetch` or the app) still happens outside
SolidCraft.

If a bundle download is cut off, Dutchman names the missing or incomplete ZIP header
or directory and keeps the bundle reader's diagnostic. A bundle without its manifest reports `manifest.json is missing`.
Download the bundle again with `dutchman onshape fetch` using the same Part Studio
link, then convert the new bundle.

The ZIP follows `dutchman.onshape-bundle/1`: `manifest.json`,
`partstudios/<eid>/features.json`, `bodydetails/index.json`, and the required
`bodydetails/<i>.json` responses, plus `export.step` when the Part Studio has bodies.
Sketch-only bundles omit STEP and convert to a design with sketches. Older fetchers also wrote `sketches.json`, the raw
Part Studio sketch-information response. New fetches use the shared FeatureScript
snapshot described below. Features and bodydetails remain raw REST responses.
The reader accepts stored and deflated members, without
extracting them to disk. A manifest with several Part Studio elements and no assembly must
name its root with `root_element`; conversion starts with that studio.

On the cadmpeg route, an assembly bundle places each occurrence whose Part Studio
is in the file. An occurrence whose Part Studio or document is not in the file is
left out and listed with its reason; the other occurrences are placed as before.
Each placed part keeps the STEP export of the Part Studio it comes from, and a part
of another document keeps that document's embedded export. A part taken from a Part
Studio with several parts keeps none, because that export holds the other parts too.

A Part Studio with several parts converts as one design holding every part as a
body, with one shared history, as in Onshape. Its STEP export lists each part as a
product of its own; when every part sits once in the Part Studio's own frame, those
products are not written as an assembly: the design's root product holds every part's bodies. An export that lists the parts as products without placing them is one design too, so a
split, shell, cut, or pattern stays in the one history. Each part keeps its name and color when
the bundle proves which feature made it: exactly one named part appears across that
feature, and exactly one body in the STEP export has that name. Otherwise SolidCraft
names the part, its color is left out, and the conversion says how many parts were
not matched. Bundles fetched before this check lack the states it needs; fetch them
again.

Amended v1 manifests may record each file's request path kind (`m`, `v`, or `w`)
and microversion, with a bundle-level `consistent` flag. A bundle marked
`consistent: false` is refused: fetch it again, or use an immutable version link.
Older v1 bundles without these fields still convert; response microversion checks
continue to apply. A present consistency flag must be a JSON boolean.

`features.json` states each sketch curve as it was last drawn. Where a variable or a
configuration drives a dimension, that size is out of date and can even be zero. Dutchman's
own Onshape reader, which reads assemblies and the Part Studios cadmpeg refuses, takes the
solved sizes; a Part Studio decoded by cadmpeg keeps what cadmpeg states. When the
bundle also has the solved sketch in `sketches.json`, lines, circles, arcs, and points take
their solved geometry from it, matched by entity id. A sketch whose solved form differs from
the drawn one and cannot be read completely (a moved spline or ellipse, for example) stops
with the entity's name. Without `sketches.json` the drawn sizes are all the bundle states.
A construction circle with no radius is left out with a loss that names it, and a constraint
on its center moves to the point where it sits; constraints on the circle itself are dropped,
counted, and named. A profile circle with no radius, or one whose own radius or diameter
dimension states a size, still stops the sketch.

Face-attached sketches use their stored `sketches.json` record, matched by
`featureId`. Onshape's sixteen-value, row-major `sketchMatrix` supplies the sketch's
origin (meters), x direction, and normal as a sketch-to-world transform. The reader
checks finite, rigid axes and agreement with the selected planar rollback face;
it never substitutes that face's origin or chooses an in-plane direction. An
absent member in an older bundle, missing sketch entry, or contradictory frame
keeps `onshape/history.not-supported` and the final STEP geometry. Fetch the bundle
again to capture the missing placement. Legacy explicit feature planes and built-in
plane behavior remain supported.

`features.json` states each sketch as it was at its last manual edit. When a variable or
an earlier feature changes afterwards, Onshape solves the sketch again and states the
result only in `sketches.json`. When Dutchman's own Onshape reader reads the history, it
takes points, lines, circles, and arcs from that solved sketch, and the report names every
entity whose solved geometry is missing with `onshape/sketch.solution-unread`. A bundle
without solved sketch entities keeps the geometry of the feature list.

## Editable history

Design-layer history follows the timeline even when final parts cannot be matched to
producing features. `design-history/parts-unbound` names the missing bindings: rows
remain, but part identities and colors cannot be attached to those rows. Resolved
body bindings are retained. Unsupported operations still carry their own named refusal.

A linear pattern, circular pattern, or mirror becomes an editable step when the design reader
states its seeds, layout, and every control. The reader's `onshape/history.not-supported` note
about replaying stored geometry does not stop such a step. A linear pattern can have a second
direction. A run or axis with **Opposite direction** goes against what is picked for it. A
default plane has a fixed direction: Right along +X, Front along -Y, and Top along +Z. The
direction of an edge or face comes from the shape stored before the step, and when that shape
doesn't hold the pick, the step stops with that reason. Copies spread over a whole turn need no
direction.

Onshape history dependencies follow consumed operands in their stored order. Deterministic
body, face, and edge selections need a unique earlier producer proved by rollback
transitions; unresolved or ambiguous producers retain `onshape/history.not-supported`.
A created-by query may name the proved creator of an entity that later features
modified; its dependency still follows the latest modification. Missing creation
proof, unrelated producers, and IDs reused after disappearance remain refused.
Every present scope query list is validated, while an empty list keeps implicit scope.
Thread depth follows explicit `isTappedThrough` and `tappedDepth`, independently of bore depth.
An explicitly full thread length remains a hole-depth thread in the projected history;
an unstated thread length remains unstated.
A record the reader cannot convert becomes a named loss and the remaining records continue.
Unreadable or oversized members use `onshape/member.not-supported`; malformed features
remain Native with `onshape/history.not-supported`. Container admission and exhausted
caller resource budgets can still stop conversion. Inspect the reported losses before
relying on editable history.

Thin design features require one product scope owning the stored bodies, an ordered
container with one membership per feature, and a current state at its last member.
Explicit wall flags and stored line directions or closed-carrier senses determine
left/right sides for open walls and inside/outside for closed walls. Equal offsets
become their summed symmetric thickness. Other model timeline operations remain
native design members (`onshape/design.operation-native`); their decoded construction
remains in model history. Missing proof data keeps the named thin-feature loss.
Sketch midpoint admission reserves one carrier and three relations per midpoint
before construction, including when several midpoints share a sketch.



| Source construction | Reader mapping | Limits and named losses |
|---|---|---|
| Planar sketch | CADIR sketch and solved curves | Built-in Top, Front, and Right planes supply complete frames. Face and cap attachments map a stored complete attachment frame on a resolved planar input face; a face plane alone is insufficient. |
| Lines, circular arcs, circles, ellipses, elliptical arcs, points | Exact sketch entities | Elliptical arcs retain their parameter interval and direction; the writer represents them as exact conics. Text, images, projected references without solved curves, and other curves are not supported yet. |
| Simple spline | Polynomial planar CADIR NURBS | Non-periodic, non-rational curves with complete knots and control points, stored whole or as a segment over the whole knot range; the writer retains its own knot and degree limits. A trimmed spline segment is not supported yet. |
| Constraints | Horizontal, vertical, fixed, parallel, perpendicular, tangent, equal, concentric, coincident loci, coincidence with the Origin point, midpoint, offsets, and circular and linear sketch patterns | See [Sketch relations](#sketch-relations). A dropped relation gets `onshape/sketch.constraint-not-supported`, keeps the solved geometry, and names its source kind and reason. |
| Dimensions | Length, distance between loci, radius, diameter, angle, and CADIR parameters | Complete dimensioned expressions, numeric quantities with explicit supported units and bounded arithmetic using earlier Part Studio variables are accepted. Diameter dimensions use `length`. Driven dimensions and expressions needing FeatureScript evaluation are reported. |
| Solid extrude | Blind, through all, up to a planar face (at a slant to the sketch from SolidCraft 0.44; the flat face of a round body as a plane at its stored place), from or up to an earlier construction plane parallel to the sketch; NEW/ADD/REMOVE/INTERSECT | Whole resolved sketch or explicit sketch-region boundaries, positive or reversed normal, symmetric blind distance split equally about the sketch plane (Onshape's depth is the total). Up to next needs exact stored-target coverage and first intersection. Thin walls need stored controls and a proved body scope, as below. A draft angle is written for a profile proven to have no inner loops; Onshape states nothing about how holes taper, so a drafted profile with holes is not supported yet. Symmetric with another bound, Boolean scopes with a body that has no single earlier step that made it, second direction, non-blind offset starts, a chosen extrude direction, flat-pattern extrudes, surface bodies, and other bounds are not supported yet: such an extrude keeps its original shape and the report says why. The legacy reader does not read drafts. |
| Solid revolve | Full or one-direction angle about a resolved straight input edge, or about a construction line of the profile's sketch, which stays the revolve's axis in SolidCraft | Other bounds, a second end, and other body types are not supported yet by the legacy reader. One-direction geometry still passes the writer's side proof. |
| Split (parts) | One part cut by a plane, by a flat face, or by a surface extruded from an open sketch line or chain of lines and arcs; both sides or one side kept | Becomes a SolidCraft Split, followed by a Remove for a side Onshape discards or a surface it uses up. Needs a SolidCraft 0.69.0 or newer target. Keeping one side needs a flat cut. The part can come from an earlier step that made several parts, such as a split or a pattern, as long as the stored states show which step made it. A surface the stored states leave out is read from the surface extrude the file names for it, when that extrude sweeps one curve. Several parts or tools at once, other curved surfaces, a splitting surface changed after its sketch was swept, and extending past an arc are not supported yet. When the stored result lies on the other side than the one the step keeps, the history stops there instead of choosing. |
| Split (faces) | Faces of one part cut by a plane, or by a flat face that extends; all pieces kept | Becomes a SolidCraft Split Face, so the part stays one body. When the picked faces or the splitting tool can't be matched, or the split projects a curve, only this step is left out and later steps continue on the unsplit faces. Keeping one side of split faces is not supported yet. |
| Loft | Solid or surface loft through profile sections that ends at its first and last section, with the default end conditions | Closed lofts, derivative end conditions, connections, and added section controls are not supported yet. Guide rails follow the writer's rail limits. |
| Fillet | Circular, constant radius, explicit input edges and resolvable tangent chains (Onshape's default) | Variable, partial, asymmetric, conic, curvature, width-controlled, and smooth-corner forms, and fillets told to keep edges (**Allow edge overflow** off), are not supported yet by the legacy reader. A variable fillet whose record states a radius at the ends of its edges becomes a SolidCraft variable fillet (0.60 or newer) with one radius at each end; **Smooth transition** off is read as a linear change and on as a smooth one, which an `onshape/history.fillet-interpolation-assumed` loss names. Partial, asymmetric, and tangent-propagating variable fillets, a radius at a point along an edge, a vertex radius given by a formula, and a variable fillet with no vertex radius still stop with the reason. Tangent propagation needs complete shared vertex IDs and endpoint tangents; the chain is resolved from the feature's own rollback `bodydetails`. The written fillet blends exactly the listed edges (SolidCraft's tangent chain off), so it needs a SolidCraft 0.40 or newer target. The writer must prove every edge on replay. A fillet that picks a face rounds every edge of that face on the shape before the step where the face meets a neighbor at an angle, beside any edges it picks itself; seams and edges the two faces run across smoothly are left out. It stops, with the reason, where that shape does not hold the face and its whole boundary, or does not show whether an edge is smooth (a free-form neighbor, for example). |
| Chamfer | Equal offsets, two offsets, distance, and angle in CADIR, with explicit input edges and resolvable tangent chains | The writer maps equal setbacks (including two equal offsets and a 45° distance-and-angle chamfer on perpendicular input faces). Onshape's offset distances offset the faces, while SolidCraft's run along them, so such a chamfer, with one distance, two, or a distance and an angle, maps only where the faces are proven to meet at a right angle. Asymmetric chamfers report missing input reference-face ordering; neither face nor direction is guessed. Chamfers measured from the original corner are not supported yet by the legacy reader. Tangent propagation has the same completeness requirement as fillets, and the chamfer likewise blends exactly the listed edges on SolidCraft 0.40 or newer. Replay proof still applies. |
| Hole | Explicit sketch point `locations`; simple, counterbore, and countersink entries; through or blind with a unique explicit drill-point angle and an explicit depth reference for an angled bottom, or an explicit flat 180° bottom; tapped holes from the hole table's thread standard, drilled at the tap-drill diameter | A standard must state its hand and modeled/cosmetic facts. A supported tapped hole keeps its ISO metric thread label, with its thread length in a blind hole (SolidCraft 0.40 and newer); otherwise the thread length is reported, and other thread standards keep the bore only. Reversed drilling, other hole tables, and standard types, mate connectors, and other ends are not supported yet. A setting the reader keeps without reading it stops the hole only where it can change its shape, and the reason names it. The dialog rows `showTappedDepth` and `showThreadClass` and the layout mark `isV2` do not. A start at the sketch plane (`startFromSketch` true, `startStyle` SKETCH) is what is written: from the sketch plane, one way. A start at the part (`startFromSketch` false, `startStyle` PART) is written the same way, which assumes that the sketch lies where the hole enters the part; this is not checked. |
| Assigned variables | SolidCraft parameters retaining units, with the same names and expressions (`#len / 2` becomes `len / 2`) | Earlier variables, literal units, parentheses, and `+`, `-`, `*`, `/` with compatible units; measured variables, reassignment, forward references, and FeatureScript functions are not supported yet. A length written without a unit takes the value the bundle stores; without one it is left out, with the reason. A refused replacement blocks each later consumer of that name; earlier parameters remain historical records. Sketch dimensions, blind and symmetric extrude depths and one-direction revolve angles that use variables stay driven by them, so editing the parameter in SolidCraft rebuilds the part. Other values that use variables (fillet and chamfer sizes, hole sizes) are written as their evaluated values with an `onshape/history.variable-evaluated` loss naming each one. Suppressed features, including parent-suppressed features, do not produce these losses. |
| Derived / Part Studio insert | A linked SolidCraft Insert Design of the captured studio, followed by resolved body booleans | Whole default-configuration studios at a pinned document/version/element reference, with unique body names and unchanged placement. SolidCraft 0.44 or newer keeps the link; earlier targets keep frozen derived bodies with `design/reference.frozen`. Part subsets, transformed inserts, configuration changes, and unresolved references stop history with a named reason. |
| Body Boolean after a Derived insert | Join, cut or intersect with one target, disjoint tools, and an explicit keep-tools choice | Every deterministic body identity must exist at the Boolean's own rollback index and resolve uniquely to an earlier captured feature result. |
| Custom FeatureScript | One fixed body, as the bundle stores it right after the feature, with later steps editable on it; the named `onshape/history.not-supported` loss stays | Needs the complete body in the rollback `bodydetails` right after the feature. Otherwise the history stops here with the reason, with the final STEP shape visible and the editable prefix retained where possible. |
| Other features | Named `onshape/history.not-supported` loss | The shared partial-history path keeps the final STEP shape visible and retains the editable prefix where possible. |

### Sketch relations

Every relation below is written only where the solved sketch already shows it, so it never moves
a curve. Which of them Dutchman receives depends on what the Onshape reader states.

| Relation | Written as | Kept as a named loss |
|---|---|---|
| Offset | Lines: parallel and line distance. Concentric circles or arcs: concentric and the gap between them (SolidCraft 0.69.0 or newer). The distance keeps its parameter | Pairs that do not show the stated distance, other curve kinds |
| Circular sketch pattern | Point and radius associations about the center or the Origin | An open angle, a count held by a parameter, a copy that is not the turned seed |
| Linear sketch pattern | Point associations measured along the pattern line, so copies follow it | A second direction, a count or pitch held by a parameter |
| Distance across a centerline, or between two parallel lines | Half the parameter, as a line distance | A value that is not twice the solved distance |
| Point to circle, or circle to circle | Distance to the circle's edge (SolidCraft 0.69.0 or newer) | A value that is not the solved gap, a point on the center, crossing circles |
| Concentric with the Origin; horizontal or vertical with the Origin | The center or point tied to the Origin point | A point that is not solved there |
| End of an elliptical arc | The end point of its conic | |
| Symmetric | Points, lines, circles (with equal radii), and arcs mirrored about a sketch line, a sketch axis, or a default plane seen edge-on (a fixed construction line). A pair a pattern or coincidence already holds is not constrained again | A pair that does not mirror in the solved sketch, a mirror about a point, or other curve kinds |
| Any other relation to a construction plane, another sketch, model geometry, or a default plane | Not written: SolidCraft has no link to it from the sketch | Always, as `<relation> to <what>` |

A construction line with no length (both ends at one point, as in a sketch chamfer's helper lines) or a construction arc with no sweep is left out with a loss that names it, and a constraint on one of its ends moves to the point where it sits; a profile line with no length is still refused.

Custom features from a Feature Studio are identified by their non-empty `namespace`,
even when their feature type has the same name as a built-in feature. The bundle does not say
how such a feature builds its shape, so the feature itself is never editable: an
`onshape/history.not-supported` loss names it. Suppressed custom features are left out without
this loss.

The history carries on past a custom feature when the bundle stores the body right after it.
That is the rollback `bodydetails` captured before the next feature. The body is written as one
Import with the custom feature's name, its `history` row has status `frozen`, and later sketches,
extrudes, and other steps stay editable on it.

- The stored body must be complete: every face with its whole boundary, every surface and curve
  one that can be read, and the faces closing to one solid. Planes, cylinders, cones, tori, lines,
  and circles can be read today; a body with other shapes is not supported yet.
- The state must hold one body, or exactly one new body beside unchanged ones.
- A custom feature that comes last has no state after it in the bundle. The final STEP shape is
  never used in its place.
- When the custom feature follows steps that built bodies, the fixed body replaces those bodies.
  The earlier steps stay editable, but no longer change the shape after the custom feature. A
  `history/cut-off-by-custom-feature` loss names each of them.

If the state is missing or incomplete, the history stops at the custom feature and its reason
says which. Later body-building features then remain blocked, and the final STEP shape is kept.

Assigned variables remain design parameters even if no sketch can be mapped and
conversion falls back to the STEP body. Sketch dimensions and blind extrude depths
that use `#name` retain the parameter dependency, including symmetric extrudes.
The reader evaluates lengths in millimeters while keeping literal units in the
written expression and a compatible display unit on design parameters. Neutral
design-level parameters remain available when no sketch maps when the source
explicitly states that retention capability. Declared length
units (millimeters, centimeters, meters, inches, or feet) are retained for display
while evaluated lengths remain in millimeters. Feature properties identify
symmetric parameters measured over the total span.

Thin extrusions map explicit sketch-curve selections from `wallShape` in the stored
`MODEL` domain. `midplane`, `flipWall`, `oppositeDirection`, and the active thickness
values must be present and consistent. Symmetric walls use `thickness`; equal
`thickness1` and `thickness2` offsets use their summed symmetric thickness. Stored
line directions and closed-carrier senses determine the side. Modifying operations
must select the sole body at that feature's rollback through `booleanScope`; NEW
has no Boolean targets. Missing or contradictory data retains
`onshape/extrude.thin-not-supported` and final STEP geometry. No area or sampled
point chooses a side or a body.

Open, one-sided walls retain directed left/right construction in the reader.
Writing those directional sides to SolidCraft is not supported yet; inspect the
conversion's history reason and retain its final STEP geometry.

Quantity expressions are evaluated with their dimensions over the complete expression,
including fractions and arithmetic. A numeric fallback requires an explicit supported
unit string; a missing or malformed unit keeps the construction Native with
`onshape/history.not-supported`. Boolean operands and suppression fields must be
Boolean when present, and parameter keys must be unique.

Face and edge queries use `deterministicIds`, looked up only in bodydetails at
the feature's rollback index (before that feature). The reader rejects missing or
duplicate IDs, a mismatched microversion, and unsupported analytic geometry.
An explicit Boolean scope must select the sole input body at that rollback index.
Face loops supply their boundary edges; historical selections belong to exactly
one CADIR feature. Final STEP faces never stand in for historical input faces.
Queries containing only arbitrary FeatureScript query strings cannot be evaluated
offline. The built-in plane query forms are recognized explicitly, including literal
`qCompressed` creation records naming `Top.planeOp`, `Front.planeOp`, or
`Right.planeOp`. These planes supply their fixed origin, normal, and in-plane axis.
Zlib literals and their boolean query fields are decoded within the same bounds.
Face-plane and cap attachments map when `sketches.json` stores a valid rigid
`sketchMatrix`, or the sketch feature stores a complete legacy `plane`
(`origin`, `normal`, `x`), and its deterministic face resolves in that feature's
rollback topology. A validated matrix supplies an absolute placement without
requiring an earlier feature to produce the support face. The stored frame must
be orthogonal and coplanar with the referenced planar face. Translation and rotation come from the stored sketch
frame; a face origin, face normal, or inherited extrusion frame alone does not
establish them. Missing or contradictory frames retain
`onshape/history.not-supported`. Built-in plane frames remain supported.

`UP_TO_NEXT` maps when exact ray/plane intersections with stored per-feature input
geometry prove one first positive termination over the complete closed profile.
Straight closed face loops establish coverage, including holes. Analytic line,
arc and ellipse bounds prove coverage and compare intersection distances over the
whole profile; all potential earlier input faces participate. Finite samples,
response bounding boxes, face areas, and final-body faces provide no proof.
Missing carriers, open or contradictory loops, unsupported target surfaces and
unproved coverage retain `onshape/history.not-supported` with the precise reason.
Explicit up-to-face selections retain their existing writer version gates.

A compressed sketch-region query carries topology disambiguation naming its source
sketch curves through `derivedFrom`, `sketchEntityId`, and the sketch's `wireOp` and
`imprint` operations. The reader resolves each selected region to directed source
boundaries, including separate regions and holes. It does not infer region order
from `deterministicIds` or expand a subset to the whole sketch. When a query names exactly one curve that no stored file holds, the reader takes the region that borders all its other curves on the stated sides, if exactly one fits, and reports `onshape/sketch.region-missing-entity-assumed`. A plain region query whose text is exactly `qSketchRegion(id + "<its own sketch>", <inner loops>)` names the whole sketch even when Onshape stores the resolved region ids beside it, so it maps as the whole sketch; any other query with ids is still refused as a subset. A whole sketch whose outlines cross each other, such as two overlapping rectangles, keeps every region between the crossings when the outlines are proved to fill one shared outline. A single outline that crosses itself, outlines that only touch or run along each other, an outline inside another beside such a crossing, and crossing outlines around a gap are not supported yet. The same ellipse can supply several boundary pieces: nested `INTERSECT`/`ORDER`
records identify their endpoints on solved chords in the source angular chart.
The chords retain their own start/end parameters; neither input order nor nearest
intersections supply an interval. An outside-face query using those intersections may list only witnesses,
so the reader recovers its enclosing closed source loop and enclosed holes from
the solved sketch. Open chains are refused before writing unless their straight
segments lie wholly inside an excluded convex circular or elliptical hole, or an
individual non-closing curve is proved disjoint from every other source curve.
Isolation uses conservative projection intervals and bounds on conic equations,
then closed-form line/line, line/conic, and conic/conic intersections where those
bounds overlap. Conic intersections reduce to quadratic or quartic equations.
Stored tangent constraints can establish the unique line/conic or circle/circle
contact when the rounded carrier coefficients alone leave its multiplicity
uncertain. The carriers must agree with that relation within the existing
arithmetic roundoff bound; missing or contradictory facts remain a named loss.
Closed source boundaries and nonintersection establish hole containment; areas do
not order or select holes. The reader does not sample curves or guess intersections. Uncertain contacts are refused.
A divider
meeting the interior of a frame edge must never expand the selected face, even
with verification off. Curved ray crossings use the same endpoint-height rule as
lines; tangencies do not count as crossings.

Recovery caches source-loop topology per sketch and shares checked ceilings of
1,000,000 work units, 20,000 emitted boundary uses and 8 MiB of serialized boundary bytes across the bundle. Source
row scans, endpoint matching, containment, and isolation comparisons and every emitted boundary
use consume that budget, including repeated consumers of cached loops. Exhaustion
retains the final STEP shape and reports `onshape/history.not-supported`, asking
you to simplify the sketch or split the bundle. Missing source
curves, repeated intervals without disambiguation, tied boundary connections,
and unsupported query encodings produce specific `onshape/history.not-supported`
losses. Lines, circles, circular arcs, ellipses, and elliptical arcs have resolved boundary
parameter ranges; other
carriers still need their source trimming chart. Directed endpoints must connect
and close within floating-point roundoff. Analytic predicates prove boundary
nonintersection, hole containment, and separation, including recovered exterior
boundaries. Ambiguous or nested selections retain `onshape/history.not-supported`.
The writer independently checks interior selection and replay against original STEP geometry.

The reader emits CADIR v11: final STEP topology and solved carriers belong to
`geometry`, while sketches, feature definitions, and rollback selections remain in
`model`. Parameter ordinals start at zero within each owning feature. The wire
schema changes do not change the reader's selections, units, or history limits.

Lengths from REST geometry are converted from meters to millimeters; angles use
radians. The source axes, origin, and scale are preserved. Unsupported constructions
stop body-building history rather than guessing a selection.

A helix curve changes no body, so it does not stop the history. It is kept as a
reference step: SolidCraft holds a helix only as part of a coil or on a cylindrical or
conical face. A sweep along the helix becomes one editable coil, whether the helix states
pitch with turns, height with turns, or height with pitch; the hand can be left or right. The helix
start comes from a stated point, or from a radius with a start angle. It must lie in the
profile's plane, and the profile must be at that start: on the same side of the axis,
within half a pitch along it, and nearer to the start than to the end. Otherwise the
sweep keeps a named refusal, as do a start that is only a circle or states no angle, a
spiral that states a start and a missing hand.

The coil takes its whole section sketch. A section picked as a region is read only when the
region's curves are every curve of the sketch, apart from construction curves, points, and
second copies of a line or circle. Otherwise the reason names the curves left over. A sweep
along a helix also needs a section of one circle.

A helix on a cylindrical face takes its height from the face. The reader assumes where
its zero angle lies, so the profile has to be at that start here too. The reader does not
state a helix from a circle, or a start angle other than zero, yet; the history stops
there with the reader's reason.

## Derived Part Studios

A Derived feature can bring the whole of another Part Studio into the root studio.
The fetcher captures structured `documentId`, `versionId`, and `elementId` references,
including references to another document, under
`references/<document>/<version>/<element>/`. Each reference has its own manifest,
raw responses, rollback states, and final STEP, pinned to that version's microversion.
Referenced studios also include their final parts snapshot, even after a modifying feature.
The root manifest adds `root_element`. Existing bundles with only one studio still
convert without this field. Fetch an older bundle again if a reference is missing.
Repeated references share captured files; cycles and chains over eight levels are refused.
The reader also caps the combined serialized neutral reference payloads at 256 MiB,
so repeated inserts cannot expand their captured designs without a bound.
Assembly references to other documents retain the existing `external` behavior.

Select a SolidCraft 0.44 target (for example, CLI `--solidcraft-version 0.44.0`)
to retain the link. The existing default target stays unchanged; a target
below 0.44 reports `design/reference.frozen`. On 0.44 targets, file conversion writes `derived-<sha256>.sc` companion
designs beside the result. The result uses the same Import, component placement and
`links` representation as SolidCraft's **Insert Design**, with cached bodies for
opening offline. Keep the companion files beside the main design when moving it.
Edit a companion design in SolidCraft and use **Update Links** in the main design;
the following mapped booleans rebuild against its updated bodies. The link follows the
converted local design. A conversion reuses an
identical companion but refuses to overwrite one you edited. Companion copies are also
retained inside the main container under `companions/` for recovery.

The supported structured reference selects the entire studio. The reader proves each
newly introduced body by its unique name in the before/after rollback states and in
the referenced STEP. If STEP omits its sole solid's name, a sole part in the referenced
studio's final rollback snapshot supplies the unambiguous name. Intermediate identities
stay in CADIR feature-result topology.
Each Boolean depends directly on the features that produced its selected bodies.
Explicit part queries are accepted when their resolved IDs select every solid body in
the referenced final snapshot; a partial or opaque query remains a named loss.
It never borrows the final host shape for an insert or Boolean operand. Unknown query
encodings, body names that cannot be paired, part subsets, configurations, and placements
are reported through `onshape/history.not-supported`, preserving the final host STEP.
The reference design carries its own mapped history where available. Geometry and
history checks still compare the host result with the original host STEP coordinates.

Unresolved format conventions are recorded in [Onshape open items](onshape-open-items.md).

Derived Boolean conversion requires an explicit stored `keepTools` boolean. Missing or
contradictory choices retain `onshape/history.not-supported`; later records still convert.
Captured studio responses are checked against their own manifest microversion, independently
of the root studio. Fetch a new bundle when the reported reference evidence is missing.

## Checking the result

Check the conversion report before relying on editability. Supported sketches and
features become history; unsupported construction can leave a retained editable
prefix with the final STEP shape visible. An imported final body alone does not
mean that its source features are editable. Target version and replay checks can
also keep geometry as an import.

These common loss names appear in the report; [JSON reports](json.md) describes
their stages and subjects:

| Loss | What to check or do next |
|---|---|
| `onshape/history.not-supported` | Read the feature's reason. Unsupported features, selections, or missing placement evidence can stop history; inspect the final shape and retained prefix. |
| `onshape/sketch.constraint-not-supported` | A relation was dropped; solved sketch curves remain. Review the named constraint before editing. |
| `onshape/sketch.solution-unread` | The solved sketch does not state the named entities in a usable form, so they keep their size and position from the last manual edit. Compare them with the sketch in Onshape. |
| `onshape/history.part-not-matched` | Some part names and colors could not be paired with source features. Older bundles may need fetching again. |
| `onshape/history.variable-evaluated` | The named value was written as its evaluated number; it no longer follows edits to the source variable. |
| `onshape/extrude.thin-not-supported` | Thin-wall controls or body scope could not be proved. Keep the final STEP geometry and read the specific reason. |
| `design/reference.frozen` | The target is below SolidCraft 0.44; Derived bodies remain frozen. Use a supported newer target to retain the link. |
| `onshape/member.not-supported` | A member or record could not be read within the reader's limits. Inspect the subject and remaining conversion losses. |


For a Part Studio with bodies, the STEP export supplies the exact final source
bodies and the fallback shape. It does not supply construction history or historical
selections. Sketch-only conversion writes editable sketches without an imported
body or a STEP comparison. With a SolidCraft CLI, the sketches are replayed instead:
`verified` means every sketch rebuilt without an error and, like the source, no body
was built; `differs` names the sketch that failed or says a body appeared. The same
SolidCraft writer and [history checks](history.md#how-a-history-is-checked) used
for the other formats replay the CADIR history, pair bodies by position and box,
and compare boxes, area, and volume against `export.step`. Existing tolerances and
SolidCraft version gates apply unchanged. Fillets and chamfers need a usable
SolidCraft CLI (or host evaluator) for their input-edge proof. An absent evaluator,
failed proof or differing replay is reported and preserves the final geometry.

Synthetic offline coverage includes the generic deterministic plane and region
query shapes returned by the REST API. Feature-library parameter drift and rollback
semantics still require validation on owner-created data. An external constraint
reference counts as the Origin only when it names the Origin point (by query or by its
default deterministic ID) and the source solve holds the constrained point where the
Origin projects onto the sketch plane; any other external ID is reported as an unresolved
reference, never guessed to be the origin. Midpoint relations retain their source point
loci, line ends or arc ends, through a construction carrier.

The reader has defensive limits: 4,096 ZIP members, 16 MiB directory/ZIP64
metadata, 32 MiB per JSON member, 256 MiB total expanded data, and 10,000 rows per
input collection or topology arena. JSON tree storage and depth are admitted before parsing and each response tree is cached. Rollback topology counts are charged before part matching; history rows are charged and reserved before projection. Embedded STEP decoding shares the caller resource session. These are admission limits, not memory/time estimates. Compressed query literals additionally have a 1 MiB expanded limit,
4 MiB reference-allocation budget, 10,000 parsed nodes and 64 nesting levels.
Variable expressions have a 65,536-byte input limit, 10,000 operands and
64 parser levels. Bodydetails indices may be a JSON array of rollback integers (or
`"i.json"` names), or an object with that array under `indices`.

## Fetching a document

`dutchman onshape fetch <document-url> [--out FILE] [--version VERSION_ID] [--bearer-token-file FILE]
[--max-calls N] [--min-interval SECONDS] [--yes] [--json] [--assembly-step]`
uses the Onshape API keys you saved (see below) to fetch an offline `.onshape-bundle`. The MCP
`onshape_fetch` tool takes `document_url`, optional `out`, `version`, `max_calls`,
`min_interval`, `bearer_token_file`, and `assembly_step`.
This fetcher saves raw API responses; it does not decode or convert CAD geometry.

Use a URL of the form `https://cad.onshape.com/documents/<document>/w/<workspace>/e/<element>`
or `/v/<version>` instead of `/w/<workspace>`. IDs have 24 hexadecimal characters.
`--version` takes an immutable Onshape version ID and overrides the URL's workspace
or version. Query parameters and fragments are accepted but do not select a
configuration; one default configuration is fetched. The default output is `<document name> - <tab name>.onshape-bundle`
in the current folder, from the names the fetch already reads (no extra API call), or
`<element-id>.onshape-bundle` when no name is known (`<host>-<element-id>.onshape-bundle` on an
Enterprise host). A bundle of the same document and tab
already there is replaced; when another file has the name, the new bundle gets ` (2)`, ` (3)`
and so on. An explicit `--out` is used exactly as given, and an existing
output is replaced only after a successful fetch.

For example, this synthetic tab address illustrates the two separate CLI steps:

```sh
dutchman onshape login
dutchman onshape fetch 'https://cad.onshape.com/documents/111111111111111111111111/w/222222222222222222222222/e/333333333333333333333333' --out bracket.onshape-bundle --max-calls 50
dutchman convert bracket.onshape-bundle bracket.sc
```

Replace the synthetic address with your own Part Studio tab link. `fetch` saves the
bundle; `convert` reads the saved file. `dutchman convert` takes local bundles, not
Onshape document links. Omit `bracket.sc` to write beside the bundle. Existing
conversion outputs get the next free name unless you explicitly use `--replace`.
For an Assembly link, add `--assembly-step` to `fetch`, then convert the captured
`.step` beside the bundle for geometry only.

### Before you fetch

In the app's Onshape panel, set **Minimum seconds between API calls (queued links too)**
from 0 to 600 (default 0). The setting is saved and applies across queued links using
the same pacing as the CLI. Before fetching multiple queued links, the app asks you
to confirm their approximate total call count once for the batch and shows the pacing
time; network, processing, retries, and polling can add time. Listing documents to
estimate them uses up to three calls per link. After a batch finishes or you stop
it, the next batch of more than one link asks again; a single link asks only above the usual call threshold. The CLI and MCP's `onshape_fetch` (`min_interval`, in seconds)
accept up to 31536000, with the same default.

- **You need Onshape API keys.** Fetching reads the document through the Onshape API with your
  own keys. Converting a `.onshape-bundle` you already have needs no keys. Make them in Onshape
  under My account > Developer > API keys
  ([Onshape help: My Account - Developer](https://cad.onshape.com/help/Content/Plans/my_account_developer.htm));
  [Connect your Onshape account](#connect-your-onshape-account) lists the two permissions to tick.
- **Not every account can make keys.** Onshape caps individual accounts at two API keys, and
  company, classroom, and enterprise accounts have no cap (same help page). A newly created Free
  account was seen without the option to create keys, while another user's account could
  create them. If you don't see **Create new API key**, someone who can make keys and open the
  document can fetch it and send you the `.onshape-bundle`.
- **A fetch spends your yearly API calls.** Onshape allows 2,500 API calls a year per user on
  EDU Student, Free, and Standard, 5,000 per user on Professional and 10,000 per full user on
  Enterprise ([Onshape API limits](https://onshape-public.github.io/docs/auth/limits/)). Onshape
  counts only calls that succeed. My account > Developer shows how many you have used.
- **A small solid Part Studio costs about six calls.** Its feature reply supplies the
  pinned microversion, followed by the document name, one FeatureScript snapshot,
  and STEP translation, poll, and download. Consumed selections, workspace consistency
  checks and extra export polls add calls. The tab list is fetched only when the
  element is not a Part Studio or another element's type is needed.
  Fetching the same version again usually costs no calls.
- **Cap a fetch with `--max-calls N`** (`max_calls` in the MCP tool). The fetch stops before
  call N+1, and `--max-calls 0` reads only the cache. A stopped fetch picks up later with only
  the calls it is missing ([Continue a stopped fetch](#continue-a-stopped-fetch)).
- **Slow a fetch down with `--min-interval SECONDS`** (`min_interval` in the MCP tool) to stay
  under Onshape's short-term rate limit ("too many requests"). Dutchman leaves at least that
  long between one API call and the next, and between one fetch and the next when it fetches
  several in a row, such as an estimate followed by its fetch or a series in one MCP session.
  The value is a number from 0 to 31536000 and the default is 0, which adds no wait. It does not
  change how a 429 is handled: Dutchman still waits for `Retry-After`, retries up to three
  times, and stops when Onshape asks for more than ten minutes. A paced fetch takes longer, by
  about the interval times its call count.

### Connect your Onshape account

In the Dutchman app, choose **Connect Onshape**, then **Or use your own API keys**.
The **Open the API keys page** link opens the key portal. Create API keys in Onshape under
My account > Developer > API keys > Create new API key. Name it `dutchman` (any name works) and tick exactly two permissions:
**Application can read your profile information** (the connection test reads your profile)
and **Application can read your documents**. Leave write, delete, purchase, and share unticked.
Paste the access key and the secret key (the secret is masked), and choose
**Test connection**, then **Save**. Save switches the dialog to
**Paste your Onshape document link (Part Studio or assembly)** and focuses its link field. Paste your link and choose
**Open** to fetch and convert it. If the clipboard already contains an Onshape link,
Dutchman fills it in for you; otherwise the field is empty with a faint URL hint.
An output folder already selected for local files is reused; otherwise Dutchman asks
you to choose a folder before fetching. Fetching and conversion appear in the main job list.
The fetched `.onshape-bundle` stays beside the converted `.sc`, in the same folder
with the same base name, including after the app closes. The result card offers
**Show bundle** to reveal it and **Send to Dutchman** to review it through the existing
private report flow. Nothing is uploaded until you choose **Send**.

To share a document with us, send the .onshape-bundle; never send your keys.

The main button now reads **Onshape connected ✓**. Its initial state comes from a flag in
the app's settings file (`onshape_keys_saved`), written when you save keys in the app and
cleared when you disconnect. It holds no secret, and starting the app does not open the
credential store, so macOS does not ask for Keychain access at launch. Dutchman reads the
keys only when you act on Onshape: Connect Onshape, pasting an Onshape link, or a fetch.
The window then says why: "Dutchman reads your Onshape keys from the Keychain to fetch from
Onshape." If the keys turn out to be gone, the button goes back to **Connect Onshape**. Keys
saved with `dutchman onshape login` or set in the environment show as connected once you
open Onshape. No network connection test runs. Open it to see
**Connected to Onshape as <name>**, **Change keys**, and **Disconnect**. The key fields
appear only when connecting or choosing **Change keys**. **Disconnect** forgets the
saved keys and changes the main button back to **Connect Onshape**.

With no text field focused, paste an Onshape link anywhere in the main window
(⌘V on macOS, Ctrl+V on Windows/Linux) to start the same flow. When no keys are saved, Dutchman keeps the pasted link while you connect
and continues after **Save**. You can also paste copied files and folders, local paths,
and direct HTTPS links to supported CAD files; see [pasting files and links](desktop.md#paste-files-and-links).

From the command line:

```sh
dutchman onshape login     # asks for both keys (the secret is not shown), tests them, saves them
dutchman onshape status    # connected as <your name>, or not connected; never shows keys
dutchman onshape logout    # forgets the saved keys
```

Keys are kept in your system's credential store: Windows Credential Manager, the macOS
Keychain, or the Linux Secret Service (GNOME Keyring, KWallet). Where there is none, such as a
headless Linux machine, Dutchman keeps them in a private file it creates itself
(`~/.config/dutchman/onshape.json`, readable only by you). You never create or protect
that file. `fetch` and the MCP `onshape_fetch` tool use whatever you saved. Without saved
keys they say to run `dutchman onshape login` or use Connect Onshape.

For scripts and CI, set both `ONSHAPE_ACCESS_KEY` and `ONSHAPE_SECRET_KEY`. They take
precedence over saved keys; setting only one is an error. The lookup order is environment
variables, then the credential store, then the private file.

Do not paste keys into chat, URLs, command arguments, shell history, logs, or issue
reports. Dutchman signs API-key requests with Onshape's HMAC-SHA256 scheme and never
prints, logs, caches, or bundles credentials.

### Onshape Enterprise

Links on `<company>.onshape.com` use API keys created on that same domain
under My account > Developer. Connect with
`dutchman onshape login --host <company>.onshape.com` (an HTTPS address also works),
or fill in **Company Onshape address (Enterprise only)** in the app's API keys area.
For scripts, set `DUTCHMAN_ONSHAPE_HOST=<company>.onshape.com` beside
`ONSHAPE_ACCESS_KEY` and `ONSHAPE_SECRET_KEY`. Leaving the host unset uses
`cad.onshape.com`. Keys for a different host stop a fetch before any API calls.

### OAuth bearer tokens

API keys remain the default. To fetch with an OAuth token instead, supply a local file:

```sh
dutchman onshape fetch <document-url> --bearer-token-file /private/path/token --json
```

The file contains only the token, optionally followed by a newline. Keep it readable only
by you (`chmod 600 /private/path/token` on Unix); it must be a regular UTF-8 file of at most
16 KiB. Alternatively, provide `DUTCHMAN_ONSHAPE_BEARER_TOKEN` through your environment or
secret manager. Never put the token value in command arguments, URLs, chat, or logs. There
is no command option accepting a token value. A token file takes precedence over the token
environment variable.

On Unix, Dutchman opens the token file once without following a final symbolic link or
waiting for a FIFO writer. It checks that the opened handle is a regular file owned by
the current user, mode 600, and within the size limit, then reads at most 16 KiB through
that handle. Replacing the pathname cannot substitute unchecked contents. Parent
directories may resolve through symbolic links; these checks apply to the final opened
file regardless of directory changes. On Windows, token-file authentication is not
supported yet because file privacy cannot be checked. Clear the file selection (or omit
`--bearer-token-file` / `bearer_token_file`) and use `DUTCHMAN_ONSHAPE_BEARER_TOKEN`.

Dutchman sends `Authorization: Bearer <token>` directly to Onshape. A token cannot be mixed
with API keys: remove both `ONSHAPE_ACCESS_KEY` and `ONSHAPE_SECRET_KEY`, and run
`dutchman onshape logout` to forget saved keys before using a token. Mixing them returns
`onshape/auth` before any request. To return to API-key authentication, remove the token
file option and token environment variable. Login, status, and logout still manage API keys;
bearer tokens are never saved there.

MCP's `onshape_fetch` accepts `bearer_token_file` (a local path) and reads the same token
environment variable from the server process. In the desktop app, choose **Connect Onshape**
then **Use bearer token file**, or launch the app with the token environment variable set.
The selected file applies to desktop fetches and is read again for each fetch; **Clear token
file** removes the selection. It is not saved across app restarts.
Switching from API-key editing to a bearer token clears abandoned key inputs and
restores the document-link controls.

HTTP 401 and 403 return `onshape/auth`: for 401 the token expired; for 403 its account has no access to the document. Obtain
a fresh token with read access, replace the file or environment variable, and retry. Token
values are hidden in diagnostics and reports, including `--json` and MCP. Responses that
echo a token are refused before their content is saved; response headers and error bodies
are never included in reports or bundles. Bearer caches are separated from API-key caches
using a hash, and redirects never forward credentials.

### What is retained

The ZIP contains `manifest.json` and raw response bytes without rewriting the JSON:

- A Part Studio has `partstudios/<element>/features.json`, including sketches,
  parameters, expressions, and queries; `partstudios/<element>/featurescript.json`, the
  shared FeatureScript snapshot described below; `bodydetails/<index>.json` at each feature
  index whose selections the snapshot cannot resolve; and `bodydetails/index.json`, an array
  of those indices (empty when none are needed). Suppressed features and
  sketch-region-only queries do not request bodydetails. When the snapshot is
  unavailable, the fetch also writes `sketches.json`, plus `configuration.json` and
  `variables.json` when Onshape returns them; otherwise it writes none of them.
  A Part Studio containing only sketches
  and assigned variables skips the export request and has no `export.step`. For
  other Part Studios, final `export.step` is fetched through
  an asynchronous AP242 STEP export, grouped into one file, in meters with the
  source orientation. The export does not store a blob in the source document,
  email anyone, or trigger a browser download.
- An assembly has `assemblies/<element>/definition.json` and `features.json`, with
  instances, occurrences, transforms, mates, and connectors as returned by Onshape.
  Referenced elements in the same document are fetched too, including Part Studios.
  References to other documents appear in manifest `external` entries with
  `documentId` and `elementId`, plus `microversionId` and `versionId` when known;
  configuration is copied byte for byte from assembly instances and parts records.
  Versioned external Part Studios that assembly instances use (including standard
  content) are fetched, up to 100 entries, and an automatic call budget grows by 10 calls
  for each. The estimate made before a fetch does not count them, because the assembly
  definition names them only during the fetch. A fetched entry carries `fetched:
  "external/<n>"`, where `<n>` counts all entries in manifest order. The manifest adds
  `external_format: 1` when any entry is fetched, keeping the schema ID unchanged. Each
  prefix contains `features.json`, `bodydetails.json`, `export.step`, and `sketches.json`
  (the solved sketches), fetched at `/v/{versionId}` with the entry configuration; no
  rollback details are included. The sketches take one call for each linked part and
  configuration, after the geometry of every entry. When that call is refused or the call
  budget is used up, the entry stays fetched without `sketches.json`, the manifest lists the
  member and the reason under `errors`, and the fetch report has a note. Bundles without the
  file convert as before.
  Missing access, non-Part Studios, missing versions, failed STEP exports, and
  entries beyond the cap or
  the call budget remain listed without `fetched`. Derived references are captured
  under `references/` as before.
  References without a microversion are recorded
  without `microversionId`. Fetch report `notes` give the number of references to
  other documents, such as standard content, whose geometry the bundle lacks.

No separate Parasolid, mass-property, FeatureScript, translation-status, or
account metadata files are included. Dutchman follows assembly references within the document
and refuses assembly references to a different microversion of that document. Derived
references are captured separately at their immutable versions, including other documents. It fetches at
most 1,000 distinct elements and 10,000 files; an element that many instances or subassemblies use counts once. Responses are limited to 64 MiB; the complete
bundle's uncompressed payload has a 512 MiB cap.

### Consistency

A version URL uses `/v/<version>` for every API endpoint with a workspace/version/
microversion parameter. Dutchman also resolves and records the version's microversion.
Versions are immutable, so no final head check is needed.

For a workspace Part Studio URL, Dutchman reads features first and pins subsequent
requests to the reply’s `sourceMicroversion`. Endpoints
that support microversions use `/m/<microversion>`; STEP export uses
`/w/<workspace>`, as required by Onshape's API. After fetching everything, Dutchman
reads the workspace microversion again. If it changed, it deletes that microversion's
workspace-only responses and refetches once from the newly observed microversion.
If the second attempt also changes, it stops without replacing the output:

> the document changed while fetching; try again, or use a version link

The call budget covers both attempts and every consistency check. A fetch that
cannot afford its final check writes no bundle.

### Continue a stopped fetch

Every reply is saved to the cache as it arrives. A fetch that stops before it finishes,
at the call limit, on a network failure, or when the app or computer restarts, keeps
what it fetched. Run the same link again, the same day or later, and Dutchman sends only
the calls it is missing: a fetch stopped one call short finishes with one call. Stop in
the app ends a running fetch before its next call and keeps what it fetched; Continue
fetching then sends only the missing calls.

A stopped workspace fetch continues at the microversion it started from, so it does not
read the current microversion again. Its final check proves that the workspace has not
changed since that start, and only then are its saved workspace replies used. If the
workspace changed in the meantime, the check finds the new microversion, the saved
workspace replies are deleted, and the fetch starts over from the new state, as above.

Successful manifests contain `consistent: true` and `file_sources`, a map from
archive file path to `{ "path_kind": "m|v|w", "microversion": "..." }`. Every
entry reflects the same document microversion. Generated indices and the manifest
inherit the pinned content path kind. A STEP file records the path kind of the
export request that created it.

Onshape's document-name metadata endpoint has no version parameter. Only the name
is retained; account and owner metadata are discarded. Translation polling and file
download endpoints use opaque job/file IDs rather than `/w/`, `/v/`, or `/m/`;
their exported file inherits the consistency of the initiating export request.
All endpoints use API v17.

### Calls and cache

Onshape's Free and Standard plans allow 2,500 API calls a year, so Dutchman tells you
what a fetch will cost before it spends it. First it lists the document, which costs at
most three calls (microversion, name, tab list) and is cached. From that listing it
estimates the whole fetch: 30 calls for each Part Studio or assembly it will read (an
assembly may use every Part Studio of the document; a Part Studio is read alone), plus the
listing calls already made. Replies already in the cache cost no call and are not counted,
in the estimate or in any limit.

- **Up to 50 estimated calls:** it prints the estimate and fetches. The desktop app shows
  "This download uses about N of your Onshape API calls." as the fetch starts.
- **Above 50:** it asks first. On a terminal the command line prints the estimate and asks
  `y/N`. Off a terminal (a script, a pipe, `--json`) it stops before fetching and says to
  pass `--yes`; nothing beyond the listing is spent. `--yes` allows the fetch.
- **`--max-calls N`** is a hard ceiling that nothing goes past, and it is also your go: with
  it the fetch runs without an estimate or a question and stops before call N+1.
  `--max-calls 0` permits cache reads only.
- **Without `--max-calls`** (after the go) the limit starts at the larger of 50 and the
  estimate you were shown, and grows as Dutchman finds work: 30 more for each Part Studio or
  assembly and one more for each body-detail request, up to an automatic ceiling of 2000
  calls that no document can raise. `--yes`, the MCP tool, and the app all estimate first, so
  a document that needs 51 calls is not stopped at 50.
- **A stop at the limit** says how many calls were spent and about how many the document
  needs. On the command line: "Onshape call budget reached after 50 API calls; this document
  needs about 51. Rerun with --max-calls 51 to finish"; the replies already fetched cost
  nothing on the rerun. With `--json` the report has `estimated_calls` beside `calls`.

Calls count every HTTP attempt, including metadata, consistency checks, export creation,
polling, download, retries, and a refetch; the calls that listed the document count against
the same limit. Dutchman stops **before** the attempt over the limit and prints the count on
success or failure. This conservative local limit differs from Onshape's yearly billing,
which may exclude unsuccessful requests. The MCP tool never prompts: above 50 estimated
calls it returns error `onshape/approval` with `estimated_calls`, and the calling agent asks
its user and calls again with an explicit `max_calls`. In the desktop app, a fetch above 50
estimated calls asks "This document needs about N of your yearly Onshape API calls (2,500 on
Free plans). Continue?" with Continue and Cancel before it fetches anything. If a fetch
stops at the call limit, the Results card is titled Stopped, says how many
calls were made, about how many more are needed and how many the document needs in all, and offers only Continue fetching (which confirms the larger estimate); the
footer reads "0 converted, 1 stopped". Continue fetching asks the same way with that number
(or says it may use up to 2,000 more calls when it is unknown) and carries on over the
cached replies (which cost nothing). While it fetches, the Results card counts the calls sent and, once the root Part Studio's feature list is read, the estimated total: one per body-detail state, the FeatureScript snapshot, the STEP export (request, one poll, download) and, for a workspace, the final microversion check. Slow export polls and retries can take it past the estimate. `--json`
returns the same `dutchman.onshape-fetch/1` report as MCP.

Responses are cached privately under `${XDG_CACHE_HOME:-~/.cache}/dutchman/onshape`,
scoped by a digest of the access key, document ID, microversion, and complete request
path/query. Export cache keys also include the export options. No key is written
there. Re-fetching an immutable version can cost zero calls. A fully cached
workspace fetch costs two head checks, even when its microversion has not changed.
Workspace-only responses are deleted when a check finds the workspace changed;
immutable responses remain cached. Optional 404s become absence markers for that
microversion. An export job interrupted after it started resumes polling instead of
starting again.
Keep the cache private; removing it spends calls again.

STEP exports are polled at increasing intervals (one second, doubling to at most
30 seconds), with at most 20 polls per capture. HTTP 402 reports an exhausted yearly
allowance. HTTP 429 waits according to `Retry-After` (seconds or an HTTP date) with
at most three retries. A requested wait over ten minutes returns an actionable
error without retrying early. Interrupted GET downloads retry up to twice, waiting one
second between attempts and keeping the minimum call interval. A download counts as
interrupted when no data arrives for two minutes, when the connection closes early, or after
15 minutes in all. If the download still cannot finish, the error names the reason. It also
states how many bytes had arrived. Check the connection, then retry using the cache.
Every retry consumes the budget; reaching the limit reports how many calls were made
and names `--max-calls` to raise it. Redirects are refused
and never forward API keys to another host. Authentication, transport, export, size,
privacy, consistency, and write failures have typed `onshape/*` report codes and
include no server error bodies.

### Privacy

Fetch only documents you own. This command does not search, scrape, or enumerate
public documents. Its requests go directly to the link’s Onshape host; nothing is sent to
Dutchman or uploaded to us. Keys are used in memory for signing and are never
printed, logged, or added to a bundle. Known credential/account fields and responses
echoing either key are refused. Raw document metadata containing owners or account
information is not cached or bundled. Bundles and caches contain private design
names, identifiers, and geometry; review them before sharing.

### Save the captured STEP

On a desktop result card, choose **Save STEP** beside **Show bundle** to save the
selected Part Studio's captured final shape. The save dialog starts beside the bundle
with the same name and a `.step` extension, and asks before replacing an existing file.
Saving is atomic and uses no API calls. For a sketch-only Part Studio the button is
disabled with a plain explanation: sketch-only Part Studios have no solid shape;
assemblies need the optional STEP fetch.
By default an assembly bundle has no single captured assembly STEP attachment.

In **Connect Onshape**, enable **Also fetch an assembly STEP for assembly links (uses 2 to 22
more API calls, depending on how long Onshape takes)** to capture an assembly’s placed parts in
a single STEP. The checkbox starts off and is remembered in GUI settings. **Open** starts
fetching immediately; the option only applies when the fetched document is an assembly.

Submission, polling, and download consume the yearly allowance; slow translations need
additional polls. The STEP is kept beside the bundle, remains available through
**Save STEP**, and is not converted. An optional STEP failure does not prevent bundle
conversion. CLI uses `--assembly-step`; MCP uses `assembly_step: true`.

With assembly STEP enabled, the bundle also holds the opaque `assembly.step`
attachment; it is not passed to the converter as a separate input.

The desktop retains fetched bundles beside converted output and also keeps their
captured Part Studio or assembly STEP. Existing STEP files are preserved; use
**Save STEP** to choose another path or confirm replacement. CLI/MCP have no
keep-source option; their Part Studio fetch behavior is unchanged (the STEP remains
in the bundle unless saved by the desktop).

A fresh assembly STEP export adds 2–22 API calls: one submission, zero to 20
status polls, and one download. The final workspace consistency check also runs
without this option, so it is not an additional call. Cached exports need fewer
calls; HTTP retries can spend additional calls within the configured budget.

When a bundle carries a captured STEP, the desktop uses it automatically for
local matching-STEP checks. The result card hides **Add matching STEP** and the
report panel omits the request for a STEP export. Sketch-only bundles keep those
prompts. This uses the existing attachment without contacting Onshape.

## Release check: opt-in live fetch

Normal CI makes no live Onshape requests. The ignored integration test requires
an explicit Part Studio URL with feature history and the existing API key setup:
`ONSHAPE_ACCESS_KEY` and `ONSHAPE_SECRET_KEY`, or keys saved by `dutchman onshape login`.
For Enterprise, configure `DUTCHMAN_ONSHAPE_HOST` as described above.

```sh
DUTCHMAN_ONSHAPE_LIVE_URL='<Part Studio URL>' \
  cargo test -p dutchman --test all onshape_live:: -- --ignored --nocapture
```

Run this deliberately before a release with a small Part Studio you may access.
It uses the normal gated fetch path with a cold private cache, converts the bundle,
and requires a successful fetch (including no privacy/refusal error), nonempty
history rows, and at most 50 API calls, including retries and downloads. The test
prints the call count; a failed fetch prints only its error category and count.
An inaccessible document or missing configuration fails the check rather than
silently skipping it. Captures and conversion outputs are temporary files in Cargo's
target folder and are removed when the test completes. Do not publish captured bundles,
URLs, credentials, or conversion diagnostics from private documents.

## Without an API key: CAD Lifeboat

This is the first choice in Dutchman's Onshape panel, because it uses no Onshape API calls
and needs no keys. Install and open the CAD Lifeboat app on the same computer. In the panel,
paste a document link and choose **Open with CAD Lifeboat (no API key)**; pressing Enter in the
link field does the same. Company Onshape
links work too. Sign in inside CAD Lifeboat. Dutchman saves the export in its output folder,
as an API fetch does, in a folder named after the document; when no output folder is
set yet, it asks for one. Dutchman sends the request through local files and does not
contact Onshape for this path. You can send a request before CAD Lifeboat is open: Dutchman
says so and offers **Open CAD Lifeboat**, or a download link when CAD Lifeboat is not installed.

Dutchman shows progress and offers **Stop**. If Onshape asks CAD Lifeboat to slow down,
Dutchman shows the time on this computer when it carries on by itself. When finished,
Dutchman opens the saved bundle that matches the tab in your link, or the first saved
bundle. Any other saved bundles get their own **Open** buttons. Saved files stay on your
computer even when you stop an export. The panel lists the API-key route second, under **Or
use your own API keys**, whether or not keys are saved.

Fetch now captures `partstudios/<eid>/featurescript.json` with one pinned
FeatureScript evaluation, replacing the separate configuration, variables and
sketch-information requests and part-creation rollback snapshots. It retains the
raw typed REST result (snapshot schema 1): final entity IDs and geometry,
`featureCreations` entity IDs for each feature, variable values, and sketch planes. The checked-in
source is `crates/dutchman/src/onshape/snapshot.fs`. Only selections whose IDs
are absent from the final state, or query forms that cannot be proven there,
request rollback bodydetails. If the snapshot is unavailable, the fetch records a note
and the bundle carries the variables, sketches, and configuration replies and the
rollback captures instead, within the call budget. Older bundles retain their existing member layout.
The Part Studio content takes five calls with one STEP poll; initial document
title adds one call; the feature reply also resolves the microversion. Workspace consistency
checks, consumed selections, and extra STEP polls add calls. Offline support for
the new member requires the corresponding cadmpeg reader update.

Fetch call estimates include the initial Part Studio feature probe and any assembly
fallback. Progress and resumed fetches count only missing rollback requests and the
remaining STEP job requests. A direct Part Studio fetch uses the document title;
it does not spend a tab-list request solely to obtain the tab name.

Offline conversion uses sketch planes from the stored FeatureScript snapshot when present,
with legacy `sketches.json` attachment information as a fallback for older bundles.

In the desktop app, open the Part Studio tab in Onshape and copy the browser address, including `/w/<workspace>/e/<element>` or `/v/<version>/e/<element>`; query strings and fragments are accepted. Paste it anywhere or use **From a link**: Dutchman opens the Onshape panel with the link filled in, where you choose to export it without an API key or with your own API keys. A document-only link shows which address to copy.

Unexpected response errors (`onshape/response`) read "Onshape returned an unexpected response (<call> call, <detail>); <hint>." The call is a name such as features or elements. The detail is the HTTP status (`HTTP 404`), `body not JSON`, or a description of the problem, followed by `HTML reply`, `text reply`, `reply of another type` or `reply without a content type` when the reply was not JSON. No document identifiers appear. For HTTP 400, the hint says to check that the linked tab exists in that workspace or version, update Dutchman, and retry. HTTP 404 reads "Onshape couldn't find this document (<call> call, HTTP 404)." and then names the three causes that Onshape does not tell apart: the link is wrong, the document or tab was deleted, or the document is not shared with the signed-in account. It says to open the link in a browser to check. In the desktop app, the message also names the connected account. Because no document was fetched, the result card for a 404 or 403 is titled "Onshape link" and offers no STEP match or problem report. For server errors (5xx), the hint says to retry later. When the reply is HTML, text, of another type, or has no content type, something between the computer and Onshape answered (a VPN or an antivirus or company proxy that scans HTTPS); the hint says to turn it off or try another network.

Onshape API-key JSON config diagnostics name the file, line, and key and describe
what value is expected, without printing credential values. Unknown keys produce a
warning and are ignored; existing API-key settings continue to work.

The fallback REST reader uses the STEP member for final geometry only. Its snapshot
design does not replace the Part Studio timeline, sketches, or parameters. When
REST history is retained in the Onshape namespace, that history takes precedence
over STEP snapshot rows in the document view.

When a decoded producer has both a captured state-transition output and a
separate captured tool body, history keeps both as result evidence. Repeated
body identities keep the state-transition witness once. A captured tool does
not replace the proof required for a later Boolean selection.

A decoded blend that explicitly supplies its complete edge list retains that
provenance through design projection. SolidCraft must blend only those edges;
targets older than 0.40 keep the source geometry with a named refusal. Unresolved
propagation settings do not establish a complete edge list.

Captured derived Part Studios retain their linked companion designs when read through
cadmpeg's typed design history. Reusing a captured studio preserves its design for
each insert. A reference that was not captured keeps a named message and the final
geometry; fetch a new bundle with its referenced studio to include the companion.

We can rebuild a plain through-all hole without a stored input evaluation when its
native body pick names the sole earlier extrusion and its sketch point and plane
prove a bounded rectangular cap. Ambiguous bodies, points outside the cap, and
planes that do not establish an inward drilling direction remain unsupported.

Fetch troubleshooting:

- **401 (`onshape/auth`)**: Onshape refused authentication.
  Check that the API keys are complete and current. For a bearer token, obtain a fresh
  token with read access and replace its file or environment variable; for a saved
  sign-in, run `dutchman onshape login` and retry.
- **403 (`onshape/auth`)**: The signed-in account has no access to the document. Ask the
  document's owner to share it with that account, or connect an account that can open it.
- **404 (`onshape/response`)**: Onshape gives the same answer for a wrong link, a deleted
  document or tab, and a document that is not shared with the signed-in account. Open the
  link in a browser while signed in as that account to see which one applies. An initial Part Studio probe
  returning 404 can be normal for an Assembly link: Dutchman resolves the tab type
  and fetches the assembly instead.
- **409 (`onshape/response`)**: Onshape reported a conflict. Stop editing and retry,
  or copy an immutable version link (`/v/`) instead of a workspace link (`/w/`).
- **429 (`onshape/throttle`)**: Dutchman honors `Retry-After` (seconds or HTTP date)
  for up to three retries. If throttling persists, retry later with the same cache.
  A wait longer than ten minutes is reported immediately and is never shortened.
- **5xx (`onshape/response`)**: Onshape reported a server error; retry later.
- **Connection failure or timeout (`onshape/transport`)**: Check the connection and
  retry the same link to reuse cached replies.
- **Malformed link (`onshape/url`)**: Open the Part Studio or Assembly tab and copy
  its HTTPS browser address, including `/e/<element>`. Both workspace (`/w/`) and
  version (`/v/`) links work; workspace fetches check that the document did not
  change while being fetched. A document-only address does not select a tab.

Design-layer fillets with an unstated section profile use the ordinary circular
profile, including when the optional profile is serialized as null. Explicit
unsupported profiles still retain the original geometry with a named reason.

Typed thin extrusion writer fixtures retain the complete design timeline and sketch
producer. When ordinary solid-profile projection refuses a thin feature, the writer
checks its typed wall operands and reports unsupported profile or curve picks by name.
Other projection refusals still preserve the final geometry.

Native edge picks require a proved producing feature even when an input evaluation
names the edge. Resolving native picks in an input state preserves their stated
producer as a history dependency.

History projection preserves codec refusals for contradictory topology producers
and for a feature id that two records state with different content. A hole with a setting that was not read and can change its
shape remains a native feature, and so does one whose unread setting the reader cannot
name. A hole with a value the reader assumed, such as its drill point angle or a thread control,
is written with that value. The report names the assumption
(`onshape/history.hole-default-assumed`). A resolved revolve axis gains a producer dependency only when one input
line and a recorded creation transition prove it.

Stored historical topology is resolved with cadmpeg's state resolver, including inherited
records and removals. This also applies to the edges that a fillet or chamfer picks in the state
stored after an earlier feature.

### Incomplete bundles

If a derived Part Studio is missing or a Part Studio response is truncated,
Dutchman names the missing or unreadable data in the conversion report. Parts
available in the final STEP export still convert; unavailable history is reported
as a loss. Download the bundle again with CAD Lifeboat to recover the missing data.

Derived Boolean operations resolve bodies from the recorded input evaluation.
Projected history omits input topology for refused opaque operations and blends, preserving
the decoded evaluation records for inspection.

A point-only hole sketch needs no circle-center filter. When its target is unread,
a sole earlier new-body extrusion can supply the target only after the writer
proves a bounded cap and an inward drilling direction. Isolated sketch points
do not contribute to the extrusion boundary.

Captured design retention follows sketch entity and constraint membership even
when a sketch has no explicit loop list, so linked companions keep editable profiles.
Successive holes retain the original extrusion entry proof because they only remove
material from that body.

Older targets can reuse a proved alias of a globally unique existing body name
for a Derived Boolean. Unnamed or ambiguous results still need the existing
scoped-body support and identity checks.

Variable assignment steps with decoded design parameters retain their expressions without
changing geometry. Position-scoped reassignment of the same variable name is not supported yet.
Feature dimensions without stored numbers can use neutral CADIR expressions evaluated by
cadmpeg's evaluator. The history report names evaluated parameters; stored numbers and editable
parameter bindings are retained. Source-language expressions still require a stored value.

Linked source histories stay in their referenced companion design rather than
running again in the host timeline. Boolean replay still requires captured result
evidence; a final STEP export alone does not establish that evidence. Sketch
dimensions retain a unique parameter binding when its numeric cache is absent.
A stated cache must still be a finite number.
