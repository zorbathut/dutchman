# Feature history

A feature whose source records that it changed no geometry is left out of the rebuilt
history as a no-op and does not stop it.

A step that makes construction geometry only, such as a surface offset from the faces of the
part, is left out too, and the history goes on after it. The report names the step at Info
level. Three conditions apply:

- The design states that the step makes a body of its own and changes no other body: a copied
  offset that is not combined with a body, a pattern or mirror of such steps only, or a step
  the reader marks as making a construction body only. An offset that becomes a solid where its
  faces close counts too when the design states that it makes a new body. A step whose effect
  isn't stated still stops the history.
- No later step uses the surface. An extent, a plane, a sketch or a selection that names it is
  where the history stops, and the reason names the construction step. The steps before it are
  kept. A construction step made from another one is left out with it.
- The rebuilt part matches the original. Until that check passes, the history stays hidden
  beside the original shape.

The curve where two sets of faces meet is construction geometry as well: it is a wire and
changes no body. A surface extruded into a body of its own is left out only when such a
construction step reads it and no other step does; a surface that nothing reads stays a
surface of the part.

A Solid Edge body that the file marks as construction geometry is kept hidden. When a full
rebuild lacks only such bodies because no step builds them, the history imports them as hidden
shape and is compared with the original again. Its steps are kept only if every body then
matches. A rebuild that lacks some of these bodies and builds others is not covered.

A sweep path picked as edges of such a curve needs neither the curve nor its surfaces, because
each pick states its own line or circular arc. The edges must be one unbranched chain, or one
full circle. They become a 3D sketch in front of the sweep, and the
rebuilt part is compared with the original as for any sweep. An arc runs counter-clockwise
about its circle's axis from its first stated end to its second. Other edge shapes, a branch,
a gap, and a guide rail picked this way keep the original geometry, with the reason.

A cut, join, intersection, or hole can name its target bodies by the steps that made them, with
no stored body between the steps. Dutchman follows those bodies through the timeline:

- When the list names every body before the step, the step is written without a list.
- When it names only some of them, an extrude or a sweep is written with the names of those
  bodies. This needs SolidCraft 0.69 or newer. Other steps with such a list stop the history,
  and so do open profile and outside cuts.
- A body that a later step joined to another one is followed to the joined body. Choosing the
  joined body beside a third one is not supported yet.
- When the stored shape before the step holds several bodies, each picked body is named by the one
  earlier step whose stored result lists it and that did not have it before. With no such step, or
  with more than one, the history stops.
- Copies that a pattern or mirror made of the only body count as that body, and the Info code
  `design-history/target-with-copies` says so.
- When the design does not state what an earlier step does to the bodies, the history stops at
  the step with the list, and the reason names the earlier step.

An offset surface is written as SolidCraft's Offset Surface when the source file stores exactly one
surface body that the step makes, with plane, cylinder, sphere, or torus faces. Each face of the
new body is picked on the face it copies, and the body is hidden when the source hides it.
SolidCraft keeps it a surface body, which no Join or Cut takes. An offset of several faces needs
SolidCraft 0.69 or newer. Every other construction step is left out: an offset of a swept, blended
or free-form face, or of another construction surface, is one of these. A design with an intersect
step builds no offset surface, since SolidCraft would refuse the intersect. An offset surface that
SolidCraft refuses is left out the same way, with an Info note, and the later steps stay.

One case is not a use. An extrusion that ends at a surface body is rebuilt when the body is the
offset of the faces that exactly one earlier step copies:

- A flat copy ends at the plane of the body. The report says that the end no longer follows the
  offset.
- A copy of one cylindrical, spherical, or toroidal face ends at that face with the offset
  distance (SolidCraft's To Object with an offset), so the end follows the face. This needs
  SolidCraft 0.69 or newer. SolidCraft carries the offset surface on past the edges of the face,
  and refuses only a profile the surface never crosses.

An end at a surface body that no earlier offset makes, or at an offset copy of several different
flat faces, ends at the plane of one face of the body when the profile lies over that face only:

- Every face of the body is flat and bounded by one loop of straight edges.
- The whole profile sketch is closed lines, arcs, and circles. Its convex hull reaches over exactly
  one face, lies wholly within that face, and that face is convex. A face that the hull only
  touches does not count. A face behind the extrusion does count.
- That face lies wholly ahead of the other end, in the direction of the extrusion. The other end
  is the sketch plane or a plane parallel to it.
- The extrusion starts on the sketch plane and has no draft, thin wall, or outside cut.

Both kinds of end read the surface body as the file stores it right before the extrusion. Without
such a state, they use the finished body, and only when no later step may have moved or changed it.
An offset from the surface body whose side the file does not state, an end at only a part of the
body, and a body of a component that stands at another place are refused.

The report says that the end no longer follows the surface. Every other end at a surface body is
refused, and the reason names the condition that failed. SolidCraft ends an extrude on one face,
not on a surface body, and Dutchman writes no end that splits the result by a surface.

## What maps

A part that holds an imported solid becomes a base-body Import feature at its place in the
timeline. Later features keep editable history when they map. Stored geometry has no recipe
to lose: the report says, at Info level, “This part holds an imported solid; there is no
feature history to bring over”. A part made only of stored geometry is geometry without
history, with no flattened-history warning.

A Fusion Base Feature is imported as its body stood right after it, when a later step moved
faces of the body. Such a step keeps the identities of the faces, so their surfaces are compared.
When no stored state shows the body before a step that moves it or its faces, the Base Feature
is refused by name instead of importing the finished body. A pasted copy and a stored solid
follow the same rule.

A Fusion Base Feature holding several bodies becomes one Import at its timeline
position when every body has a distinct, proven stored state, and later features
can select each body. When the source stores no state of any of them, the bodies
are imported as the design ends, under the same rules as one body. States of only
some of them, conflicting topology ids, a body that would import open or without
some faces, and bodies without one imported shape each are refused by name; no
subset is imported.

A solid with cavities is imported as one solid. Its outer shell is written first, wherever
the source stores it: a shell is taken as a cavity only when another shell of the solid
provably reaches farther and its own faces look into it. A second piece in the bend of an
angled part is therefore not taken for a cavity. When the shapes don't settle which shell is
the outer one, the stored order is kept. A sheet body in the same Base Feature stays a surface, and is not
expected to have a volume.

- When every feature in a design's history maps onto SolidCraft, the SolidCraft design keeps
  that history, editable, with the original geometry kept beside it. If `solidcraft-cli` is
  installed, Dutchman replays the history in it and compares each body's position, box, area,
  and volume with the original before keeping it. Available merged face counts
  must also match on analytic bodies, so small missing holes cannot hide inside mesh tolerances.
  Bodies with free-form faces compare analytic surface-kind counts instead of total topology. Raw kernel counts may differ at periodic seams; SolidCraft
  merges adjacent pieces on the same surface before this check. Merged edge counts remain
  informational because mirror and full-turn revolve operations can split edges differently.
  An open-shell warning alone does not fail that comparison. What maps, most of it from Fusion:
  - sketches: lines, arcs, circles, conics, splines, and many constraints and dimensions;
    3D sketches of lines, arcs, circles, splines, and points;
  - extrudes and revolves, with their end forms;
  - holes: counterbores, countersinks, chamfered entries, and thread labels on tapped holes;
    a hole placed at several sketch points, drilled at each when its placements are exactly
    those points and all drill the same way;
    drill points on plain drilled holes, and on counterbores and countersinks for SolidCraft
    0.22.1 and newer; a hole whose entry face the source merged into a larger coplanar face,
    when that face contains the hole's boundary and placements;
    a hole that names only some of the bodies, on SolidCraft 0.69 or newer (an older target
    keeps the final shape from that step on, and the report names the release); and a hole the
    source drills through every body of the part;
  - sweeps, lofts, and coils; a coil of hollow round section that makes a new body becomes two
    features, the outer coil and a cut along its center line, on SolidCraft 0.60 or newer;
  - linear, circular, and path patterns of features or bodies, patterns at picked sketch
    points, body mirrors, and body booleans;
  - sheet-metal base flanges, edge flanges, and square attached plates with their bends;
  - delete face, for faces cadmpeg resolves in the feature's own input topology: planar faces,
    cylindrical faces, and cones and pieces of a sphere whose surface the input topology states
    and whose boundary leaves only one possible face on it, each written as a point inside the
    face, with the heal setting kept. A torus, and a sphere inside one circle, are refused. A
    delete-face selection cadmpeg leaves native is reported as such and stops the history there;
  - body translations and axis-angle rotations on SolidCraft 0.45 or newer, including
    explicit pivots, when selected bodies have proven earlier names. A move that makes one
    copy of one body keeps the original and names the copy, so later features can use it.
    Several copies and unresolved body selections or motion retain the original final
    geometry;
  - move face, as SolidCraft's offset face: planar faces cadmpeg resolves in the feature's own
    input topology and moves along their normal, each written as a point inside the face with
    the signed distance. For SolidCraft 0.45 or newer, the selection also names the unique
    earlier body in the part’s history. When the input state holds several bodies, the body that
    owns every selected face is the one moved. It is named by the one earlier step that made it,
    or as the only body left when every other one is named; faces of two bodies, or faces with no
    recorded owner, are refused. When neither names that body, it is the one body on SolidCraft's
    replay that has every selected face with exactly its stored boundary; a face that two bodies
    share names neither, and the history stops there. Circular trims
    use interior candidates with clearance from both outer boundaries and holes, accounting
    for the exact curves beyond their sampled chords. Older targets keep the previous
    point-only representation. SolidCraft 0.69 or newer also offsets whole
    cylindrical faces, when the replayed input body has exactly those cylinders; this needs
    `solidcraft-cli`, and a partial cylinder or any other curved face stays refused. Which way the
    distance runs shows only in the result, so a history that stops at a later step, or whose result
    differs, keeps such an offset only where a state the source stores confirms it, and otherwise
    stops before it.
    SolidCraft 0.52 or newer also supports translation and rotation
    of one planar or whole cylindrical face as Transform Face, when cadmpeg resolves the direction and distance
    or the axis, pivot, and angle. Its complete boundary must match exactly one face on the
    replayed input body. This needs `solidcraft-cli`. Older targets keep the existing motion
    refusal. Other curved faces, partial cylinders, multiple transformed faces, and native selections
    retain their original motion refusal and stop the history there;
  - constant-radius fillets and equal-setback chamfers, on edges proven on SolidCraft's own
    replay of the history before them (so they need `solidcraft-cli`); a Fusion fillet with a
    tangency weight of exactly 1 maps as a circular fillet, and a chord-length fillet maps as
    SolidCraft's chord fillet. A two-offset (asymmetric) fillet on square faces maps as SolidCraft's
    two-distance fillet on SolidCraft 0.68 or newer.

  The sections below have the detail, and what stops a history.
- A blocker keeps the editable prefix and resolved sketches live in the part's timeline, then
  a Remove of the bodies they make and one Import of the rest of the design. Without a body-building prefix, the design keeps imported geometry and
  hidden reference sketches.
- Assemblies keep their components and placements. Fusion and FreeCAD assemblies keep their
  joints too (revolute, slider, and rigid), with their grounded parts held where they are.
  Fusion components keep their current poses, including child placements used to resolve an
  inserted design's pose. A joint that conflicts with the placements
  is kept suppressed, so no part moves when SolidCraft opens the design. Inventor assemblies
  place their parts, without joints. Sketches in the assembly's own file are kept, hidden, for
  reference.
- A step that works on a body its part does not name, such as a chamfer on a body the source
  gives no name, would act on another part's body inside an assembly. Dutchman names the part's
  body where it is certain which one is meant. Where it is not, that part's history stops before
  the step and is kept hidden beside the original.
- A rebuilt body never takes a name another body of the assembly has: it takes the part's name
  too.
  When SolidCraft is available, the final check also reads the names it holds before each step,
  and leaves out a step that would act on another part's body.
- A step that mirrors components becomes SolidCraft's own mirrored occurrences (0.69 or newer),
  which follow their sources and the plane, when each copy shows the same part as its source and
  SolidCraft would put it where the file does: the part reversed along one of its axes, through
  the middle of its box. Otherwise the copies stay placed components, and the report says
  `mirrors components; they stay placed` with the reason. An opposite-hand copy stays placed.
  The step changes no body and stops no later step.
- FreeCAD output is experimental: `--to freecad` writes a self-contained rebuild macro,
  `--to fcstd` runs FreeCAD headlessly to save a native `.FCStd` document and checks its
  solids against the original, and `--to freecad --verify` runs the same check on a macro.
- Every conversion lists what it could not carry across, as Info, Degraded, or Dropped.

When the rebuilt final shape differs, Dutchman retains the longest prefix accepted by the partial-history proof within its replay bound and uses the stored shape as the finished body; without a proven prefix, it keeps imported geometry.
When no step can be named as the cause, a kept prefix must match every measure the source records at
its end: the body centers, and the box size, volume, and face count where the file gives them. If
SolidCraft can't replay the shorter history, its edits are not kept. A source that records only
centers can't show an error that leaves the center in place.

## How a history is checked

A converted history is checked by replaying it in `solidcraft-cli` and comparing the bodies
and each body's position, box, area, and volume with the original. Position and box checks
allow the larger of 0.01 mm and 0.02% of the larger box diagonal, for the center distance and
each minimum/maximum coordinate. The size term is four times the measuring mesh chord
allowance, with margin above the measured 0.0022 mm difference on a 38 mm curved body.
Volume and area keep their measuring mesh tolerances ([every number](#verification-tolerances)). Bodies are paired by nearest box
center, with volume breaking ties. When the evaluator gives no box for a pair, the position and box checks are unavailable. The result is in the
`history:` line of the report and in `verification.status` in `--json`:

| Status | Meaning |
|---|---|
| `verified` | The history replays in SolidCraft and matches the original. |
| `unverified` | The history was written without the check: no `solidcraft-cli` was found, it ran out of time, or `--no-verify`. The reason is given. |
| `partial` | An editable prefix and resolved sketches stay live in the part's timeline, then a Remove feature takes away the bodies they make and one Import named "Rest of the design" holds the imported final shape. The reason names the blocker, counts kept features, and says whether retained features replayed; this does not verify the full history. |
| `flattened` | The source has a feature history and no body-building prefix of it could be retained, including a history cadmpeg keeps entirely in native form or holds only in its design layer. The reason says why. The design keeps the imported geometry and mapped sketches with resolved planes, hidden for reference. |
| `not_applicable` | The source has no feature history to write (none, or only stored base bodies), or `--import-only`. A source with a history never reports this: when nothing of it is rebuilt, the status is `flattened`. |

Bodies can match while the check could not confirm them, because time ran out, SolidCraft listed no
faces, or a surface may lie in a free-form face. The history is then `unverified`, and its steps stay.
A step that needs the check to confirm it counts as not checked then. A sweep along a 3D path, a
join onto a pattern copy, and an extrude that runs back from a face are left out. A pattern whose set
of instances the check has to confirm falls back as when the replay differs. A resized thread, a
sheet-metal step, or a loft that needs the check stays hidden beside the original.

The check of the finished design has a time limit. To open the design, Dutchman first asks
SolidCraft for its measurements alone, and opens it a second time only when that gave no usable
answer. Both starts share one limit, and the design isn't opened again once the time has run out.
The report then says "SolidCraft ran out of time after N s; on a faster or less busy computer it
may convert". What wasn't checked stays `not_checked`: it isn't called verified, different, or not
supported. The design is still written as built.

When the source is one solid body with several disconnected regions, STEP imports
those regions as separate solids. If history retains them in one body, verification
requires every source region to import with positive volume, area, and complete bounds,
then compares their summed volume and area and combined bounding box with the replayed
body. Available centroids are combined by volume; closure requires every region to
be closed. Merged face and edge counts and surface-kind counts are summed when
all regions report the corresponding measurement. Missing or overflowing counts
remain unavailable. The combined face evidence still rejects a small missing hole
even when volume and area fall within their allowances. Missing regions still fail. If replay also splits the regions, the usual
per-piece checks apply. Single-region bodies and designs with multiple source bodies
keep their existing one-to-one comparisons.

When the source rolls its history back to an earlier feature, Dutchman writes that position as
SolidCraft's timeline marker. The features after the rollback bar are written unsuppressed past
the marker, so they stay editable, and the replay is compared with the body at the marker. A
suppressed feature is still left out and reported, separate from the rolled-back features. The
marker is written when the history is `verified` or the whole design; a `partial`, `flattened`
or `unverified` result writes none.

An assembly's design has one timeline for all its parts, so a marker can't end a single part. There
the steps after a part's rollback bar are written suppressed, and the part is checked in that form.
They count as `not_needed`: they are in the design, but not part of the finished shape. Dutchman's
own Onshape reader marks these steps too, so a part it reads ends in the same place.

### Verification tolerances

Every number below is a constant in `crates/dutchman-solidcraft/src/tolerances.rs`, and the
conversion report states them in `verification_tolerances` (see [json.md](json.md)). Millimeters
are mm; a "share" is a fraction of the size it applies to.

**Replay against the original** (both evaluated in the same SolidCraft, so kernel differences
cancel):

| Compared | Allowed difference |
|---|---|
| Bodies | The same comparison count after the single-body disconnected-region normalization described above. Otherwise, bodies are paired by nearest box center, volume breaking ties. |
| Volume | The larger of 1e-4 (0.01%) of the larger volume and the mesh allowance: each body's area times the mesh chord, `max(5e-5 of the box diagonal, 1e-4 mm)`, summed for both bodies. With no area or box from SolidCraft, only 1e-4. Where SolidCraft measures both bodies from their exact surfaces (`measured_by` is `smlib`), 1e-5 of the larger volume, with no mesh allowance. |
| Area | 1e-3 (0.1%) of the larger area, when SolidCraft gives both; 1e-5 where both bodies are measured exactly, except in the history of a SolidWorks part with a twisted sweep, whose surface SolidWorks stores as a fitted one: there 1e-4. This widens the check for one named case, decided by the maintainers, because SolidWorks' fitted surface has an area up to 3.3e-5 off, while the volume, the center of mass, and the box agree. The area must not vouch for the angle alone, so 1e-4 holds only where both bodies have an exact center of mass, the volume, the center of mass, and the box agree as in any other history, the end faces of the sweep lie where the original has them (centers and corners, at the limits of the center of mass), and one turn more or less changes the area by at least ten times as much (0.1%). A smaller turn takes the place of a whole one where it puts the end faces back in their places, such as a quarter turn of a square about the path. The change is calculated for each curve of the section, and where a later step took away a part of a curve's face, for the part that changes least; what can't be calculated is built with the other turns. The far end, where the path leads away from the sketch of the section and the twist is complete, always has to have a face of its own. The start may be merged into the body, because the sketch places it and it has not turned yet, but only where the section and the path are sketches as the file has them. Otherwise 1e-5 stays. The report's `surface_area` row says when 1e-4 was used, why, and which ends were compared. A twist from a SolidWorks part also has to turn the right way: Dutchman builds the history again with the opposite twist, and keeps the sweep only when that one fails the comparison. A history that is kept only in part never keeps such a twist. |
| Position (box center) and box corners | The larger of 0.01 mm and 2e-4 (0.02%, four mesh chords) of the larger box diagonal; the center distance and each minimum and maximum coordinate. Skipped when SolidCraft gives no box. |
| Kernel face, edge, and shell counts | Informational only: `info` when equal, `differs` when unequal. Equivalent split or merged faces may differ; counts never reject a final history. Earlier inference retains its geometry comparison policy. |
| Merged face counts | Final history comparisons require equal available top-level counts per paired body. SolidCraft merges adjacent pieces of one surface and periodic seams. A mismatch retains the imported final shape and reports the differing count. Free-form and mesh surface totals are not comparable and are not checked. Missing counts are not checked. |
| Merged edge counts | Informational only: `info` when equal, `differs` when unequal. Edge splitting after mirrors and full-turn revolves can differ across SolidCraft releases without changing the faces or shape. |
| Analytic surface-kind counts | Available merged counts of planes, cylinders, cones, and spheres must match. For sources with free-form faces, explicit analytic counts are minimums because replay may recognize B-splines as analytic surfaces. Mesh bodies are not checked. |
| Center of mass | Final history comparisons use the position allowance above on actual centroids, when both are available. Where both bodies are measured exactly, the centers may differ by the larger of 0.001 mm and 1e-5 of the larger box diagonal. A box center is never substituted. |
| Surfaces | Only for a finished history, and only for body pairs that pass the rows above. On every plane (direction and position), cylinder (axis and radius), cone (axis, half angle, and place of its side), sphere (center and radius), and torus (center, axis, and both radii) of either body, within 0.01 mm, both must have the same area within 0.1% (at least 0.01 mm²), counting all their faces there, so split faces and seams do not matter. SolidCraft gives these from the surface also for a body it measures from a mesh, where only the area is the mesh's and may differ by 2%. Free-form faces are not compared by place, so one that only moved is caught by the center of mass alone, and may not be seen. A body may lack area only where it has that much more free-form area (give or take what 0.01 mm makes at the radius of the surface, at most 1.3%), and the history is then reported as not confirmed, naming the surface. A history with a body whose surfaces could not be compared (no name, a name used twice, more than 5,000 faces, faces SolidCraft did not list, or no time left of the check's limit) is reported as not confirmed, with the body and the reason. |
| Small features | A body SolidCraft measures from a mesh keeps the mesh allowance, so each step of a finished history is sized by how much it changes such a body's volume, measured before and after it. Sketches and construction planes, axes, and points are not measured. A history with a feature smaller than the allowance is reported as not confirmed, naming it, rather than verified. Where the sizes can't be measured, the report says so once. |
| Closed shell | Final history comparisons require source and replay closure to agree; a source sheet may be open. |
| Named parameters | Replayed numeric values must match source values within 5e-12 times max(1, absolute source value), allowing measured reply serialization roundoff. Omitted or renamed parameters are not checked. |
| Manifoldness | Not checked: the evaluator exposes no explicit manifold result. |

Final comparisons record each check as `pass`, `fail`, or `not_checked` in
`verification_checks`, including numbers or a reason. Kernel counts instead use informational
`info` or `differs` statuses when available. A missing check never strengthens
verification. Entries describe the attempted history even if it is rejected and original
geometry is retained. See [source comparison evidence](json.md#source-comparison-evidence).

**Bodies the source stores at a point in a partial history** (a retained prefix against the
source's own body at that step): the source's body count must not exceed the replay's, and each
stored body needs a replayed body whose box center is within the larger of 0.5 mm and 1% of the
replayed box diagonal when the stored box is the solid's own, or 1 mm and 2% when it is a box
over sampled points. More replayed bodies than the source lists is not a difference.

**A retained prefix against the source's final shape:** when only cuts, holes, fillets, and
chamfers follow, the final shape may not reach past the prefix by more than the larger of 0.5 mm
and 1% of its box diagonal, nor, when none of them is a fillet or chamfer, hold over 5% more
material. When a later feature may add material, the history stops only if no
retained body's box shares any volume with the final shape; a touch of up to 1% of the thinner
box and 0.01 mm counts as none. That cannot confirm a retained feature, and a body that is
only partly out of place is not detected. Neither check runs when a later feature may move,
split, combine, or delete a body, or when it was not read and its name in the source file does
not say that it leaves earlier bodies in place, as `Sweep` does and a custom feature does not.

**States a Fusion design stores after its steps** (a partial history against each of them):

| Measure | Allowed difference |
|---|---|
| Both corners of each body's box | 0.5 mm, or 1% of the replayed box diagonal if larger. A source box known only between two bounds allows anything between them. |
| Volume of each solid | 1e-4 of the volume, or the replayed area times SolidCraft's mesh chord if larger. The error stated for the source's volume is added. |
| Center of mass of each solid | 0.01 mm, or 2e-4 of the replayed box diagonal if larger, plus what the allowed difference in volume can shift it. The error stated for the source's center is added. |
| Face count, with adjacent pieces of one surface counted once | A different count alone is no difference, because two kernels can cut one shape into faces in their own ways. The step then isn't confirmed. Not compared when either body has a face that isn't a plane, cylinder, cone, or sphere. |

A step is confirmed when the list of stored bodies is known to be complete, every one of them has
a replayed one that agrees in its box and face count (where both are known), and the replay has no
other body. Volumes then have to agree within 1e-4 and centers of mass within 0.01 mm, or 2e-4 of
the box diagonal if larger: on a thin part, the wider allowances of the table could hide a hole in
the wrong place. An extra body in the replay is no difference, because the source's list can leave
one out. A stored body of several separate pieces can't show a difference: STEP brings each piece
in as a body of its own.

A stored body can have an area and no volume, because nothing in the file confirms which side of
a face's edges the face lies on. Such a step stays in the history, without counting as confirmed,
when its box agrees, the area agrees within 1e-6 whatever error is stated for it, and the face
count agrees too, here with tori counted. Where one of them doesn't agree, the state says nothing.
That includes a curved body whose area SolidCraft takes from its mesh.

Not every step can be compared. A state is unknown, neither a match nor a difference, where the
file stores none, where cadmpeg reports that it inferred the state, or where a body can't be
measured. None is used where cadmpeg could not read part of the stored history or tell where the
timeline marker stands. Bodies cadmpeg placed in a state on an assumption are left out, and then
the number of bodies isn't compared either. After a step whose own state could not be read, only
bodies the finished design still has are compared. A Base Feature's step is compared once a state
holds every body it brought in. A body the history holds from the start as the design ends with
it is compared from its last change on. In a very large design, the later steps are measured first,
and some may be left out.

A component's bodies are measured in the component itself, so moving, joining, or copying
components later in the timeline doesn't matter. A body that may have been moved into the
component later is compared only when one of the component's own features built it.

A step that differs stops the history after the last step that was compared and didn't conflict. A
later step that agrees doesn't excuse it: a wrong depth can be trimmed away and still be wrong.
Fusion can store a pattern, a mirror, or an import of several bodies without its last changes, so
a difference there counts only if the next step compared differs too. Otherwise the step stays,
marked `body_unchecked`, and the reason states the measured difference. A stored volume whose own
error is above 1e-4 can show a difference but can't confirm a shape. When only the whole replay
differs, the history stops after the last confirmed step. If that is the last step of all, it is
given up, and the history stops after the confirmed one before it.

A join, cut, intersection, or hole can be given the wrong body and change nothing, by less than the
table can show. So the states on both sides of such a step are compared with each other too. When
the step leaves every rebuilt body as it was (volumes within 1e-7, boxes within 1e-6 mm) and the
source's states show a body's volume changed by more than 1e-6 of it plus the errors stated for
both volumes, the history stops at that step, and the reason gives the two volumes. The replay must
also hold that body as it was before the step. A step that changes nothing in the source either
stays. Nothing is said where either state is missing or the body's volume isn't known in both.

The stored states of a design are measured once, the first time a partial history or an
unresolved profile needs them. A history that maps and matches without them doesn't measure them.

**Geometry written as an import:** a solid body with a volume below 1e-6 mm³ counts as having
none. For a single solid body with multiple regions, every imported region must have
volume. There is no independent source measurement to compare with; SolidCraft's warnings
also apply.

**A part against the mesh its file keeps for the screen:** the part is incomplete when a side of
the mesh's box is longer than the part's by more than 1% of the mesh's diagonal (at least
0.01 mm), or when the mesh has over 2% more area. Only a smaller part counts. The mesh must go
through most corners of the bodies that were read, within 0.01 mm, or it isn't compared. It isn't compared either when the
mesh of a flat face is over 0.01 mm off that face: the mesh is then older than the part. See
[Missing geometry](json.md#missing-geometry).

**Proofs against the source before a feature maps** (a failed proof leaves the feature out or
refuses the choice rather than failing the replay):

| Proof | Allowed difference |
|---|---|
| Fillet and chamfer input edge | Exactly one rebuilt edge passes through the edge midpoint within 1e-6 mm, with ends and length within 1e-6 (of the larger, at least 1 mm), and direction within 1e-6 of parallel. Where the two midpoints agree, each end may also miss by the linear tolerance the source states, at most 1e-5 mm; not on a sweep path. An ellipse or spline edge instead needs a rebuilt midpoint within 1e-6 mm of its curve's middle-parameter or halfway point, a length of at least 99% of the curve's, and no other edge's midpoint within 0.01 mm of the curve. A refusal says the nearest rebuilt edge is farther than 0.01 mm when the rebuilt body, not the tolerance, differs. |
| Inferred fillet and chamfer edges | When the midpoint proof finds no edge, each nearby straight rebuilt edge is a candidate and is picked at its own midpoint; a pick that also lies on another straight rebuilt edge is dropped, so two close parallel edges are never picked between. |
| Profile face the source names | Positions within 1e-5 mm; directions within 1e-5 of parallel; the face's plane within 1e-4 mm of the sketch plane; area within 1e-4 (2e-2 when an edge is curved, as SolidCraft measures those from a mesh) of the face's, at least 1 mm². Its edges are covered within 1e-4 of a straight edge's length, within 1e-3 of the radius (at least 1 mm) from the circle, and within 2e-3 rad of a curved edge's turn. |
| Extrude end cap | The swept profile's area within the larger of 1 mm² and 3% of the cap's area; a face's plane within 1e-4 mm of the end plane. |

The advisory body comparison behind `dutchman diagnose` uses its own, looser numbers (1% for
volume and area, 0.1 mm to 0.5 mm for position) and does not decide whether a history verifies.

Assembly visibility reports count source-hidden placements separately from retained
editable history. An Info `visibility` note, `N editable-history component placements
are placed hidden`, counts the latter across repeated and nested placements. Both use
the same bounded hidden-occurrence paths; a Degraded note reports paths left shown
past the 4096-path limit.

For a flattened design, one Info line reports `sketches: kept N sketches for reference`,
with `; M left out` when any sketches did not map or their planes did not resolve.
`--import-only` leaves out history while retaining reference sketches when the preset
keeps sketches. Use `--no-sketches` as well, or `--preset fast`, for geometry alone.

A part with a live history starts with its source-hidden sketches hidden. A sketch the source
states hidden, or that no kept feature is built on, is hidden; for SolidWorks, Inventor, Solid
Edge, FreeCAD, Alibre, and Creo, which hide a sketch a feature absorbs, so is a sketch a kept
feature is built on. A sketch the source states visible stays visible, and Fusion and Onshape
take only what the file states.

When the history stops at a feature SolidCraft cannot rebuild yet, the sketches no kept feature
is built on belong to features the imported shape holds. They go into one timeline folder named
`Source sketches` right after the import (SolidCraft shows the count beside it), hidden, and one Info line
reports the count. Folders keep no description or open state in the design, so the line carries
the explanation. The folder is worked out on each conversion, so a sketch leaves it once its
feature converts.
A sketch whose points a kept hole drills at, or whose curves a kept pattern follows, is in use and stays before that step.

An assembly keeps the sketches of its own file the same way, hidden, in the design itself
(SolidCraft's root component), with the parameters their dimensions use; one Info line
reports `sketches: kept N sketches in the design itself, for reference`. cadmpeg does not say
which component a sketch belongs to, so a component's sketch stays where it was drawn and
does not move with the component.

Assemblies with multiple top-level designs put each design's features in a uniquely named
timeline folder, including the root's own features when present. Feature order stays the
same, and joints stay outside folders. Each folder added produces an Info note with subject
`timeline folders`: `"Name": N features grouped`. Parts and assemblies with one top-level
design get no folders.
Root-owned bodies and adjacent root reference sketches share a folder. If another design's
features separate them, they use numbered folders so timeline order stays unchanged.

When the design is written as geometry, the same `solidcraft-cli` opens it too. Faces it
cannot mesh, bodies inside out, solids without volume, and timeline errors still produce a
`Degraded: geometry: …` loss, such as
`Degraded: geometry: solid 'unit cube': 3 faces could not be meshed and are not shown`.
Look over those bodies in SolidCraft before relying on them. SolidCraft can merge faces that
share a surface, so a face-count difference alone produces no loss. The history comparison
uses position, box, area, and volume, so an open-shell warning there produces no loss when
those measurements agree.
Geometry-only output has no source measurements to compare against, so a solid it opens as
an open shell is still reported. Sheets remain exempt from volume and closed-shell checks.
`--no-verify` skips these checks too.

### A step that changes another component's body

A step can be held by one component and change a body of another, such as an extrude in the top
component that cuts a plate, or a fillet made from the assembly. Such a step goes into the part
whose body it changes, at its place in the timeline, when all of this holds:

- The stored states show what the step changes on its own, and that is only bodies of that one
  part.
- The step, the part's own steps, and their order are in one timeline.
- Everything the step reads is in the part, apart from its sketch, which is copied in and moved
  into the part's coordinates. The component that holds the sketch keeps its own.
- Where the two components sit differently, the step is an extrude, fillet, or chamfer that
  states no point or direction of its own.
- The part's history with the step matches the bodies the source stores. If it doesn't, the part
  is written as it would be without the step.

A part placed several times keeps one history. A step with a sketch goes into it only when
exactly one placement puts the sketch on the part.

Steps that change bodies of several parts are not carried over. Neither are steps whose sketch
sits in a component placed more than once, or other kinds of step between components that sit
differently. The report names a step that is left out this way. This applies to SolidCraft
designs; other outputs don't take these steps.

## Feature by feature

A join, cut, intersection, or hole can name each target body by the feature that made it. When the
source's stored states show which one body each of those features made, that body is the target.
When they cannot (for example, no state is stored between two extrusions that each make a body), the
feature still maps if every name is a different earlier feature, the names can be matched one to one
to the bodies each of those features can have made, and together they account for every body the
feature has to work on. It is then written without a target list. Otherwise the history stops at the
feature and the report says why. An operation that needs one particular body is not mapped from such
a match, because which body belongs to which feature stays unknown. A feature
that only changed a body and made none does not name that body: the report says that it made no new
body.

A join, cut, or intersection can leave its target list unread. When the state stored before the step
holds exactly one body, that body is the target. While the rebuilt design holds only that one body,
the step is written without a target list, which changes the same body. When the design holds more
bodies at that step, the step lists the one body instead, so the others keep their shape. That
follows the rules of a named list: it needs SolidCraft 0.69 or newer, or 0.60 for a sweep. If
nothing shows which of the rebuilt bodies is the stored one, the history stops at the step and the
report says so. A step is never written to change every body in that case. Bodies that get no name,
such as a contour flange or some imported solids, count too. This applies to
extrusions, revolutions, sweeps, lofts, coils, and solid primitives, and to helical sweeps that join.

When no state is stored before such an extrusion, coil, or joining helical sweep, its target is still the one body
there, if every earlier step of the part is read, those steps make exactly one body, and the finished
part is one solid. An earlier cut can part that body without the source saying so, so SolidCraft also
replays the steps before it and counts the bodies. If there isn't exactly one, or they can't be
counted (with `--no-verify`, for example), the history stops before the step and the report says why.

An extrusion or revolution whose target names a feature that made several bodies takes the bodies that the
source's stored states show it changed, when they are as many as its targets and each target names
the feature of a different one. A body that appears or vanishes across the step, or a missing
stored state, stops the history there. When the step changed only some of the bodies, it is written
with a target list (SolidCraft 0.69 or newer).

The reader can say that it only assumed a body in the stored states: it holds the body as the final
geometry does where no history gives it, or it keeps a body whose removal it cannot place. A
comparison of the states on both sides of a step that rests on such a body proves nothing: not the
targets or tools only the source reads, the faces a joining loft added, the edges a fillet or
chamfer replaced, or that a step changed only bodies that are gone later. A body that both sides
state in a shape of its own still counts.

Sketch entity distances carry line lengths, point pairs, point-to-line distances, and
spacing between parallel lines (a parallel relation plus a point-to-line dimension).
Point-on-curve coincidences carry across alongside point coincidences. Resolved construction
and projected entities use the same mapping as drawn entities; unresolved external entities
cannot supply operands. Dimensions link to named parameters, whose expressions (for example
`Length` or `Head_Diameter / 2`) remain live. The stored numeric value initializes the solved
sketch; the parameter supplies the driving value on recompute. Driven dimensions remain
reference dimensions. Nonparallel line spacing and curve-only coincidences without identified
point loci remain reported losses. A point beyond a finite line's end uses an endpoint
point-pair dimension when the source value matches that distance instead of the perpendicular
distance to the line. A value matching neither measurement is reported, without reshaping
the sketch to force it. Disjoint parallel segments can likewise retain a uniquely nearest
endpoint pair when their source value identifies it. Infinite reference axes never gain
artificial endpoint dimensions.

Solid Edge states a driving sketch dimension as a number on the sketch. It becomes a
SolidCraft dimension at the value the sketch has. One that the sketch does not measure, or
that the other constraints already fix, is left out, as is one in a sketch with constraints
Dutchman cannot check; one line per sketch says how many. The stored geometry does not move.
A Solid Edge named variable keeps its name (made usable for SolidCraft where it must be), and
a fillet radius, chamfer setback, shell thickness, hole size, or counterbore size bound to it
is written as that name where SolidCraft rebuilds the same bodies with it.

A feature keeps the parameter that sets it: a blind extrude distance and a partial revolve
angle take the parameter the source feature owns for that value (as `abs()` of it when the
source signs it) when exactly one matches. A sketch lying parallel to an origin plane at the
height of a point of an earlier sketch, which that sketch's dimensions place, is written as
that origin plane offset by those dimensions, so a cut on the end of a screw follows its
length; the sketch's axes are turned back when the source drew them turned by a half or
quarter turn, and a sketch with other curves than points, lines, circles, and arcs keeps a fixed
plane. When a selection holds loops that lie inside one another, each inner loop is a hole of the loop around it (an annulus is its outer and inner circle). A sketch
with a parameter and at most four loose points (nothing in the source fixes them) keeps each
where it was drawn, tied to the origin when it sits there and otherwise at its drawn distance
from it, so one edit cannot move it across the profile.

Cosmetic thread features use the designation's nominal ISO metric size, with a blind length
or the whole cylindrical face. Secondary diameter and pitch numbers may be rounded to their
stated decimal precision; floating-point unit-conversion noise does not create a conflict.
Integer numbers must agree apart from arithmetic roundoff. A designation without a pitch
uses the ISO coarse series, so a conflicting explicit pitch is reported. A missing standard
or designation does not block a known metric size: `3 mm` and `0.5 mm` become `M3x0.5`
without rounding. A genuine contradiction names the designation's dimensions and the
secondary numbers and asks you to check the source thread table.

UNC/UNF/UNEF designations are checked in millimeters (25.4 mm per inch), with pitch expressed as
millimeters or threads per inch. An explicit `UNEF` standard is accepted alongside
`UNC` and `UNF`; the designation keeps its class and the resolved extent keeps its length. When those numbers agree, a UNC, UNF, or UNEF thread is written as a Thread feature in
SolidCraft's Unified form (`#2-56 UNC`, `1/4-20 UNC`), keeping a class the source names
(`-2A` external, `-2B` internal), on SolidCraft 0.50 and newer. Earlier targets report "Unified threads need SolidCraft 0.50 or newer"
rather than mislabeling the thread as ISO metric. Tapped-hole support is separate: a UNC/UNF tapped hole
is still not written as a Thread.

The face must resolve to a complete cylindrical band between two circular rims. Historical
face IDs without input surface geometry remain unresolved; Dutchman does not infer faces
from opaque ID text. Modeled threads, unsupported designation controls, other standards,
and unresolved extents or face geometry remain reported losses. When the source does not
resolve whether the thread is modeled, the annotation is kept with a Degraded note; helical
geometry is not reconstructed. Cosmetic annotations do not change the body's geometry.

Fusion may store a cosmetic thread's face at the thread class's diameter (Ø9.85 for an M10 thread) while the sketch that made the cylinder keeps the nominal size (Ø10). A SolidCraft cosmetic thread cannot make that change, so the history writes it as an offset-face feature that sets the cylinder to the stored size, followed by the cosmetic thread; the sketch and its extrude or revolve keep their history and the rebuilt body is checked against the stored one. Only a face within 3 % of the nominal radius counts, along the axis of a sketch circle of the nominal size (an extruded cylinder) or of a sketch line parallel to the axis at the nominal radius, in a sketch that holds the axis (a revolved one).

Fusion also narrows a hole to the thread's minor diameter, by up to about 20 % for a coarse thread.
Whether the thread is in a hole comes from the thread's own record, or else from the side its face
states. The history stops before the thread, with the reason, when the two disagree, or when neither
says it and the thread's major and minor diameters differ.

A hole narrowed by more than 3 % is written only with SolidCraft 0.69 or newer, and only when the file
proves it. The state stored right before
the thread has to hold the hole's whole wall between two full circular rims, and the state stored right
after has to hold a wall of the minor diameter (within 0.0001 mm in radius) over that whole stretch and
none of the old size there. This works even when later steps cut the wall away, and a shaft of about
the same size on the hole's axis is not taken for the wall. The size step then
stays only when a comparison with the original confirmed the bodies. Without that proof, the history
stops before the thread with "the thread changed the size of its hole, and resizing a threaded hole this
far is not supported yet". No step is written when the cylinder already has its size.

Modeled threads retain their original helical geometry and stop the editable history.
The Degraded loss `history/modeled-thread-retained` keeps the source designation when
available and names the missing construction data. SolidCraft 0.45 can cut a modeled
thread, but its documented design profiles use flat crests and roots and omit tolerance
allowances. Even when CADIR supplies hand, standard/class, major/minor/pitch diameters
and pitch, those values do not establish an exact mapping to that nominal profile.
Equal volumes also cannot distinguish right- and left-hand grooves. A helix and sweep
would need the exact profile and placement too. No editable modeled thread is claimed.

Replacing the thread with a cosmetic feature on the earlier body would lose the groove.
Attaching a cosmetic feature to the imported final body also needs a proven cylindrical
band between circular rims; a helical face does not meet that condition. Dutchman keeps
the designation in the loss report rather than guessing a face for an annotation. Later
features remain blocked, and they stay in the imported final shape.

FreeCAD signed horizontal and vertical sketch distances convert to positive dimension
magnitudes at their solved positions. Their signed parameters and expressions remain
available; a dependent magnitude parameter drives each negative distance in SolidCraft.

When a round is wider than the face beside its edge, SolidCraft can run it on past that face
(`overflow: "roll_past"`) or end it on the face's far edge (`overflow: "keep_edges"`). Every
fillet written for SolidCraft 0.69 or newer, of any style and from any format, says `roll_past`,
which is how SolidCraft built a fillet without the field until now. SolidCraft plans to read such
a fillet as `keep_edges` from 2027-01-10, which would change the shape of a design that leaves
the field out. Older targets get no field, as before.

Constant-radius fillets and equal-setback chamfers keep editable history when their own
feature input topology supplies edge midpoints, tangents, and endpoints, and each midpoint
can be proven to pick exactly one edge of the pre-feature body, whatever history builds it.
SolidCraft itself rebuilds that body: Dutchman replays the mapped history in `solidcraft-cli`
in a batch (two base runs and an optional circular-carrier pass within the check's time limit), up to the last feature a blend
starts after, and reads the edges each blend starts from. If the picks span several
bodies, each body gets its own blend with the same parameters, in the order its edges
first appear. Names share the source name with numbered suffixes, as for radius groups;
the report still records one mapped source feature. A chord-length fillet (Fusion's chord
length) is written as SolidCraft's chord fillet, whose width between the two contact lines is
the source's chord, whatever angle the faces meet at. Later feature patterns and mirrors
select every emitted part of the blend. Later blends replay the expanded
history before their edges are proven. Without `solidcraft-cli`, or when the replay fails or runs out
of time, blends are refused, saying why. SolidCraft reports each edge's ends, midpoint and
length but no tangent. For an open line or circular arc, its midpoint must
lie on exactly one rebuilt edge across every body, and that edge must have the same ends (in
either order) and length; a straight one must lie along the input tangent. SolidCraft measures
a curved edge along the polyline it draws, so a rebuilt arc's length must lie between its chord
and the input arc's length. Arcs SolidCraft
splits into pieces and curves other than ellipses and splines are refused. An open ellipse
arc or spline edge (not a straight line or a circular arc) maps when its stored curve can be
evaluated over the edge's parameter range and passes through the edge's ends and midpoint.
Exactly one rebuilt edge must have those ends and a midpoint at the curve's middle parameter or
halfway along it, with a length above the chord, at least 99% of the curve's and no more than
it; no other rebuilt edge may reach the pick or have its midpoint within 0.01 mm of the curve.
The pick is the curve's point at its middle parameter. An edge SolidCraft splits, a variable
radius, a 45-degree or offset-face chamfer and a sweep path are refused on these curves, and
they are never inferred from the final shape. Closed input circles map for
targets of SolidCraft 0.44.1 or newer. The selected source edge must reference a
stored circle with exact center, axis, radius, and full-turn parameter range; historical
samples cannot establish circularity. Stored topology must identify one earlier named owning
body, and only that body supplies replay candidates. Missing carrier or ownership evidence,
closed ellipses, and transformed source carriers are refused. Each rebuilt piece must lie on its
plane and radius, with mesh length between the sample chords and the circular arc. An extra
`inspect.measure` pass confirms the circular carrier's center, axis, radius, and analytic
length; it cannot certify a circle from its two seam samples alone. Sorted
angular intervals must cover exactly one turn without gaps or overlaps on exactly one body.
An overlapping candidate without carrier metadata on the selected body also blocks the proof.
Picks use the proven pieces' midpoints, independently of the source seam. Other closed
curves retain a named refusal; older targets keep the original geometry. A refusal says which part of the
proof failed: no rebuilt edge through the midpoint (with how far the nearest rebuilt edge is, which
tells a rebuilt body that differs from the source from a rounding gap), more than one, or one with
other ends, another length, another kind of curve or another direction. Equal two-distance chamfers also map; distance-and-angle chamfers map at
45 degrees on perpendicular faces: at a full circle, or an open circular arc on SolidCraft 0.46.1 or
newer, a plane square to its axis and a coaxial cylinder of its radius; at a straight edge of a
chamfer that also runs along a curve, or of one beside a curve,
on 0.46.1 or newer, two square planes, with every edge SolidCraft's tangent chain carries the chamfer on to square too (older targets name the release); as SolidCraft's replay reports them. Unequal distances and other angles
map on straight edges when the source's final body still has the chamfer's face: the face order
that puts it there, between that face's own boundary edges along the input edge, is taken. Where the
final body shows neither order, a later step may have changed it: the state a Fusion design stores
just after the chamfer is looked at instead, unless the reader inferred it, it rests on a stale state,
another state claims the same position, or a body in it is placed by a transform of its own. The
final body decides wherever it shows an order. On a
full circle between such a plane and cylinder, the order is taken that puts both of the
chamfer's edges on circles of the source's final body. A selection on several
bodies becomes one chamfer per body, and each is flipped on its own when SolidCraft's first
face (the one facing up most) would put the cut elsewhere on that body. A chamfer face that neither the final body nor such a state has, or has both ways round, an edge whose faces SolidCraft
cannot tell apart (or, at a full circle, are not such a plane and cylinder), and SolidCraft
cutting it elsewhere either way round are refused, saying which. A chamfer whose distances
offset the faces (Onshape's offset distance) cuts differently from SolidCraft's, which run along
the faces, unless the faces meet at a right angle. It maps with equal or unequal distances, or a
distance and an angle, where the right angle is proven as for a 45-degree chamfer above, and is
refused otherwise. Any other stated measure is refused.
Inventor and Solid Edge chamfers
that state a reference face map when both faces of each picked edge are planes the stored input
topology proves and the reference face is exactly one of them: the first distance goes on the
reference face (on the other face when the chamfer is flipped), and the order must still match the
source's final body. A reference face the file does not identify (an unread or source-only
record) leaves the order to the source's final body alone: the chamfer maps only when that body
shows exactly one order. Edges of one chamfer that need different sides, or a reference face that
is identified but not proven, keep the refusal.
Edge sets of one Fusion chamfer that state
different directions map when the sets whose cut depends on direction (unequal distances, or an
angle other than 45 degrees) share no edge with one of another direction, and a corner only where
straight edges between flat faces meet; each becomes
a chamfer of its own, ordered from the source's final body. A set with one distance, two equal
ones or 45 degrees, at the values its parameters hold now, never counts as differing.
Sets of different directions where one of them states a reference face are refused. Variable fillets need a stated
chain start (below); carrier sample order alone does not establish a direction. A two-offset (asymmetric) fillet, with its
own setback on each of the two faces and a tangency weight of 1, is written as SolidCraft's
two-distance fillet (`type: two_distance`, SolidCraft 0.68 or newer), which has the same elliptical
cross-section where the faces are square. CADIR's side convention decides the order:
for an edge set, `offsets.first` lies on the adjacent face whose loop traverses the seed
in the edge's own direction; for a face set it lies on the first face set. Seeds must
resolve in the feature's input evaluation. A bare or unresolved seed stops with a
message naming cadmpeg#3624. SolidCraft's own cut is checked and flipped when needed.
The fillet's stored result (or final faces when no stored result exists) is only a
cross-check: opposite-only evidence refuses the convention, while missing evidence
no longer stops the fillet. Straight seeds and their tangential open continuations
are supported; curved seed-side binding is not supported yet. Other tangency weights
and faces that are not square still stop the history. A fillet with several radius
groups becomes one SolidCraft blend per group,
in the source's order; a later group's straight edge may be shorter than the source edge where
an earlier group rounded its end, and where an earlier group cut it in pieces, every piece is
blended. Final-body edge selections never stand in for input geometry. A fillet whose decoder
loss says it picked one of its edges as the likeliest of several possible edges
(`history.fillet-edge-ambiguous`, named with that fillet's id) is refused before mapping with the
Degraded loss `history/fillet-edge-ambiguous`: a mirror-image edge rounds to the same volume, area
and bounds, so the final comparison cannot always catch a wrong pick. An edge inferred from its only
candidate still maps and is proven as usual.

A Fusion fillet or chamfer whose selection takes entities that its listed picks do not state one
by one is refused when Dutchman's reader could not state them, also in a linked component. A fillet
whose tangency weight reached none of its edge sets is refused too, unless every weight it holds is
1. Rebuilding either from what was read could leave an edge sharp or give a set the wrong
cross-section.

A source that stores no body for each step can still give the straight edge, circle, or arc of
each edge it picks. Dutchman then looks for it on SolidCraft's rebuilt body before the blend: it
must match exactly one edge. A straight edge given by its ends must have both of them; where an
arc's circle holds several edges, the arc's ends choose among them: the edge with those
ends, or else the one edge that reaches both, when no other edge on the circle reaches either. A blend after such a one is proven on a new replay that has the earlier blend's
edges. When some of the picks have no geometry that can be read, the blend stays editable only
if the history runs to its end and the rebuilt part matches the original's final shape, with
surfaces within the usual allowance and the same number of faces. Otherwise the history stops
there, and the reason says how many of its edges could not be read.

Fusion keeps each fillet and chamfer set's own flags beside its CADIR groups (`fillet:sets`,
`chamfer:sets`). Other sources state the same in CADIR, as a selection rule with propagation off. A
set whose tangent chain is off becomes a blend of only its listed edges
(`tangent_chain: false`, SolidCraft 0.40 or newer), since SolidCraft would otherwise run the blend on
along tangent edges the source leaves sharp; only groups that agree on it fold into one blend. A
curvature-continuous fillet set stops the history there instead of becoming a circular fillet, as do
set records that cannot be read or that disagree and do not pair with the groups. Variable-radius,
curvature-continuous and weighted fillets that stop the history carry the Degraded loss
`history/fillet-construction-unresolved`. A chamfer group with a tangency weight is refused.

Solid Edge stores every edge a round or chamfer takes. When SolidCraft refuses such a blend
because its tangent chains reach past those edges, the blend is tried again with only its listed
edges (`tangent_chain: false`, SolidCraft 0.69 or newer) and reported with the Degraded loss
`history/blend-listed-edges`. This needs more than one edge, and does not apply to a
variable-radius fillet. The other blends of the same source step, one for each further body,
take their listed edges only too. The replays that prove an earlier step, such as an outside cut
or a cut to the next face, make the same retry. If the replay still differs after the retry and
nothing names the step that differs, the history stops at the refused blend and keeps the steps
before it.

For targets 0.44 and newer, a sweep path can name connected topological edges from its
own input state. Resolved edges are preserved only from one hidden earlier dependency
result before that geometry is removed. A wire owned by an earlier mapped sketch resolves
to that sketch only when every edge matches one entire emitted curve by its endpoints,
midpoint, tangent, and length. Other paths use the blend edge proof, check connectivity in
source order, and bind the whole path to one rebuilt body. Closed chains assembled from
open edges remain refused until their start and traversal direction can be proven.
Exact curve measurements are requested only for consumers that need them; a measurement
limit or failure preserves earlier straight-edge blends.
Later edge consumers replay after this binding. Topological guide rails remain unsupported;
SolidCraft's rail representation requires sketch curves. Paths without proven earlier
input geometry and older targets keep specific refusals.

A history using these edge paths stays hidden beside the
original unless the full comparison succeeds. This also applies when checking is off
or the original cannot be measured soundly. The original position and shape remain
visible, and the report explains the unverified check. Other histories keep their
existing verification behavior.

Unused FreeCAD binders and datum helpers are `not_needed`, with the Info note
`helper not converted: nothing uses it`. Used datum points and coordinate systems can be
carried by resolved sketch placements, pattern axes, or another resolved datum. A used helper without the required
resolved placement or binder source geometry remains a blocker, with its reason in the report.
These Info notes remain when another feature or a replay mismatch flattens the history.
A body inside a hidden container is hidden even when its own flag says it is shown.

Fusion Split Body keeps editable history when its tool is one whole construction or origin
plane, of the same component as the Split. "Extend Splitting Tool" is ignored there: a plane has
no end, so Fusion splits alike with it on and off. The piece that keeps the body's name in the
source keeps it in SolidCraft too. Input faces whose boundaries prove they lie on one plane split
too: their plane extends through the target body. With "Extend Splitting Tool"
off, SolidCraft has to confirm the history unless two stored pieces with flat sides show that
the faces reach across the body. A target body that the source names only by a surface of one of
its faces is that face's body. With the setting on, a Split Body by flat
faces on one plane splits by that whole plane, as Fusion's extended faces do, however many pieces
it leaves. With the setting on, a curved face, faces on several planes, a surface body, or a sketch
as the tool stops the Split with a named reason, and the final shape is kept. A split by a surface
body or a sketch, a trim, or a split whose kept pieces the source doesn't state is not supported
yet. Curved or noncoplanar tools, incomplete input selections, and
final-body face selections receive specific refusal reasons; conversion keeps the original
geometry.
A body kept only earlier in the timeline is imported from the source's history body before
the Split. When a Base Feature already imported that same body, the Split reuses it.
The new Split history body imports and input-face tools need SolidCraft 0.40 or newer.
Existing Base Feature imports retain their version support.
Older targets keep the original geometry with a named version reason; existing datum-plane splits remain available. Targeting an installed 0.25–0.39 release also shows the usual older-version notice.

A Split that states a setting with an unknown meaning stops with a reason that names the setting.

FreeCAD fillets and chamfers can supply input edges from their base feature's stored shape.
Those edges must belong to one hidden result of an earlier dependency, and still pass the
same replay proof. A resolved selection without that proven earlier result is refused.

Hole history includes chamfered entries and tapped holes: the hole keeps its bore and an ISO
metric thread label such as `M6x1`. For SolidCraft 0.40 and newer a left-hand thread keeps
its hand, and a blind hole without an entry recess keeps its thread length; SolidCraft 0.43
and newer also keep an ISO tolerance class such as `6H`. What doesn't carry across (a thread
length in a through or recessed hole, or any of these on an older target) is listed in the
report as Degraded. Taper, exit treatments, and modeled threads are not supported yet,
and the report names the option.

A file can give a tapped hole two sizes a few thousandths of a millimeter apart: the drill size typed
in the hole's dialog, and the minor diameter of its cosmetic thread, which is the size of the wall.
Dutchman writes the minor diameter only when the file proves it: the finished part, or the state
stored right after the hole, has a hole's wall of that size on the hole's axis (within 0.000001 mm in
radius), and neither has a wall of the drill size along the hole. A hole at several points needs
this at one of them, and none may show the drill size. The bore is then a plain value that no longer
follows the drill size's parameter, and the report says so. Without that proof, the hole keeps its
drill size.
A Solid Edge hole keeps its drill size too, because Dutchman reads no statement there of whether the
thread is modeled.

Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry. The
bounded-hole refusal remains "SolidCraft holes take a drill point only on a plain drilled
hole".

Holes ending at a proven earlier planar extrusion or box cap retain their drill point
and supported entry recess. Fusion Extents To measures to the cylindrical shoulder,
with the point extending beyond the face. Dutchman resolves the distance along the
drilling direction after proving the target cap. A tip-measured CADIR bottom subtracts
the conical height. Unresolved or unproven targets remain specific history blockers.

A hole placed on a face of the model as it stood before the hole maps when that face is a plane
the source's own extrusion just before the hole proves (its cap), or a whole cylinder drilled
with an explicit entry point and inward drilling direction, including oblique directions:
the hole starts where the source places it on the cylinder. An unsigned axis still needs a
radial intersection whose nearer end uniquely identifies the entry. A hole on part of a cylinder, or on any other surface, is not mapped
yet, and the report says which.


3D sketches (Fusion spatial sketches) become SolidCraft sketches with 3D Sketch on, written at
their solved positions: lines, exact arcs, full circles (as two half arcs), NURBS splines and
points. Fusion curves and points projected, intersected, or included from model geometry, such
as a model edge included in the sketch, are kept where the source last solved them and no longer
follow the model; the report says how many. A curve projected onto a curved face comes in as a
drawn curve, with no link to the model and no such note. A Fusion constraint that cannot be read is reported and does
not drop the sketch. A spline is written as a dense curve through the source curve with fit points along
it, so it keeps its shape but a moved fit point redraws it as a SolidCraft spline. Constraints,
links to model edges and vertices, construction styling, surfaces, and source-native geometry
are not carried; each is reported with the sketch, and a curve that cannot be written leaves
out only that curve. A sweep path or guide rail picked from the sketch's curves resolves to
its wires; one given by native selection records is reported and keeps the original geometry.

Sweeps accept ordered sketch curves (planar, or curves picked in a 3D sketch), or a whole
sketch containing a single non-construction curve, for their path and optional guide rail. A solid sweep's path
may join curves picked in several planar sketches when their ends meet as one open chain; this needs SolidCraft 0.69
or newer. Guide rails, surface sweeps, and 3D sketches across several sketches keep the original geometry.
Taper, explicit right or round corners,
changing sections, tangent-path extension, and post-sweep simplification keep the original
geometry and report the unsupported option. Twist, end scale, and the supported orientations
remain editable; a guide rail requires the default orientation without twist or scale.
A sweep whose section keeps its angle to the path tangent is written with the default
orientation when the path is drawn in one plane sketch; on any other path it is not mapped
yet.
Sweeps from Onshape are not supported yet; the original shape is kept.

Loft settings that state the plain loft keep the loft editable: trimming at the end sections,
a position-only or default section condition, and smoothing that is off. A surface style,
rebuild, reversed section start, chosen section start, condition that shapes the surface at a section,
point end, or guide rail, chosen section coupling, and spine are not mapped yet; each is
named in the report.

Revolves keep one-sided partial solid sweeps about the oriented source axis when the selected
profile curves can be bounded on one side of it: lines, arcs, and circles and ellipses that lie
on that side whole. Reversing the source axis reverses the sweep.
They also keep symmetric angles, equal angles on two sides, and full turns, including unequal
sides that add up to a full turn. An axis that is a line of the profile's sketch stays that
line; an edge or datum axis becomes a fixed line in the sketch plane. Surface revolves keep
their symmetric history short of a full turn, from closed profiles or from picked sketch curves
that form open chains (a single line, say); a pick mixing open chains and closed loops stops
the history. Unproven one-sided sweep sides, one-sided
partial surface sweeps, unequal partial two-sided angles, ends at a face, vertex, or body,
full-turn surface revolves, and faces built other than
the way FreeCAD's default (bullseye) face maker builds them stop the history, and the report
names which. [Open profiles](#holes-and-open-profiles) describes revolves of open profiles.

A piece of a sphere or torus, which SolidCraft's own sphere and torus cannot make, becomes a
sketch of its section and a revolve of that sketch about the piece's axis, by the angle the
piece turns. The sketch takes the feature's name followed by "profile", and the revolve keeps
the feature's join, cut, or intersect. A sphere's piece ends in flat faces across its axis, and
a torus's in faces that run to the center of its tube. Angles that make no solid stop the
history, and so does a torus piece that crosses its own axis. A sphere or torus whose source
states angles that leave it whole stays a sphere or torus.

Whole-sketch hole placements exclude construction entities; explicit entity selections
can still use construction points or circle centers.

When every feature using a sketch selects regions (whole loops or trimmed) or a list of its
profile loops, curves that bound none of the selected regions or loops are written as
construction, so they do not divide them; the report counts them. That covers open segments and
lines laid across a region, and also closed loops no feature takes: a tab along part of a
selected region's edge, or a ring around a hole the region keeps. A feature that takes the whole
sketch takes every region its curves bound, which the profile table may not list in full, so it
keeps every curve. A trimmed region counts only when its boundary closes into one shape;
otherwise nothing is inferred. A piece of a line in a trimmed boundary is read as cadmpeg gives
it: the fraction of the way from the line's start to its end. A curve a feature names, and any
sketch another kind of feature uses, keep their curves as real geometry.

Selected loops that share part of an edge with another solid line (a tab taken together with
the plate it sits on) are named by a point inside each region, since SolidCraft splits the
shared edge and the loop's own curves no longer bound one of its profiles. So is a region two of
whose loops cross (a nut pocket drawn over a bolt hole, both holes of the region): its hole is
their union, and the point lies outside both.

Two selected straight-sided loops whose areas partly overlap (two rectangles taken whole, one
over a corner of the other) cover their union. Every region the lines divide them into is
selected once, and SolidCraft makes the regions that share edges one body. When those regions
cannot be told apart, as for loops that also run along one line, the step is refused: its
selected profile loops overlap each other, and the area they cover together cannot be picked
yet. Loops with arcs or circles are not tested for this.

A feature that takes a whole sketch, or a list of its profile loops, treats loops inside loops
as holes (even-odd nesting), as Fusion does: two concentric circles are a ring, not a disc. The
selection is written as whole boundaries (outer loop and its holes). Loops that touch or cross
keep the previous selection. Loops of lines, circles, and arcs count as touching only within
their own sampling error, so a ring a few millimeters wide on a large disc is still a ring. When a selection names a loop together with loops inside it, as
well as that whole loop on its own, the whole loop is not a region of the sketch (the loops
inside divide it), so it is written as the ring around them plus the disc of each: the same
material, in regions SolidCraft knows.

Some readers state the curves of a sketch and no profile loops. Where those curves are closed
rings of lines, arcs, and circles, and one ring lies inside another, Dutchman states the rings, so
the rules above apply.

A whole-sketch selection needs a curve that can bound a profile. When a sketch holds only
points and helper curves, the history stops and says so. An outline is not closed with a side
the source does not state.

An extrude, revolve, sweep, coil, or base flange that takes a whole sketch must not fill a hole.
Where the sketch states no loops, or not all of them, Dutchman follows its own solid curves: when
they close into loops that do not touch or cross, each hole is written as a hole, and an island
inside a hole as material again. Loops that touch beside each other (two rectangles with a common
side, two circles touching from outside) enclose no hole and stay as they are. Where the curves
can enclose a hole that they don't settle (a loop touching the one around it from inside, curves
that cross or end partway along another), the step is kept only when the source's bodies prove the
result: the final shape of a complete history, or the state stored right after the step, with the
same number of bodies, the same volumes and the same face counts, all of them known. Otherwise it
is refused with `its sketch doesn't say which of its loops are holes, and nothing stored proves
the result`. A sketch whose curves bound one region has no hole to fill.

The same proof is needed where a step takes several whole loops that share area. Loops with
straight sides are split where they cross, and every part is taken once. Where one has an arc, a
circle or another curve, or their sides run along each other, the parts can't be split yet, so the
step is kept only when the source's bodies prove it, and otherwise refused with `its selected
profile loops overlap each other, and it isn't known that every area they cover together is taken,
and nothing stored proves the result`. When loops that cross are listed together with one inside
them, the list doesn't say if the inner one is a hole, so that step needs the proof too. A loft,
an emboss or a surface that takes such loops is refused.

Selected faces of two bodies that meet along an edge each of them lists on its own (two half
rings around one hole) are refused: neither face's loops show the hole they surround together.

A cut or intersection that comes before any feature builds a body has nothing to cut, so it is
not mapped: the report says so ("it cuts or intersects a body, and no earlier feature in the
history builds one") instead of SolidCraft refusing the history when it replays it.

A through-all cut can also follow joins, cuts, holes, fillets, chamfers, and patterns
or mirrors of joins, cuts, holes, fillets, or chamfers, as long as the history has one original
solid body. In a Solid Edge part that ends as one body it can also follow a pattern or mirror of
the first protrusion, because the copies are all part of that body. It is not rebuilt after a
second new body, a pattern of whole bodies, or a step that Dutchman cannot follow.
An open profile cut of such a part that states no target takes from every one of those
copies its region meets.

In an assembly, a step that a pattern or mirror repeats gets a number after its name, such as
`Cutout 1 (2)`, where a step of another part has the same name. SolidCraft looks the name up in the
whole design, so each pattern or mirror then repeats the step of its own part.

An open profile cut that states no target, with several bodies before it, is otherwise written
only when its sweep can reach exactly one of them. A body is out of reach when its box lies
wholly before or past the sweep (a blind, symmetric, or one-sided through-all sweep without
draft), wholly beside the single straight line of the profile, or, seen along the sweep, wholly
outside a removed region whose outline is all straight lines. A two-sided or to-object sweep and
a curved outline give no such proof. If more than one body can be met, or none, the step is
refused and the report names the bodies the region may meet.

Some open profile cuts are written as several SolidCraft cuts, one for each side or each open
profile. The source's cut takes from one body. When it states no target, every one of these cuts
must therefore meet the same body; otherwise the step is refused and the report names the bodies.
A piece that an earlier one of these cuts divided from the body counts as the same body.

An extrude that needs two SolidCraft features, one for each side, is patterned or mirrored
with both. A pattern of such an extrude that makes a new body is not supported yet.

A selection that takes several separate regions of a sketch can arrive as one loop that crosses
itself (four openings around two crossing ribs given as one loop that follows both diagonals).
That is not mapped yet, and the report says its profile is several selected regions merged into
one self-crossing loop, to tell it from a profile whose loop is crossed by other curves of the
sketch ("a profile crossed by its own sketch's curves is not mapped yet"). The self-crossing
test covers lines, arcs, and circles; a loop with other curve types gets the second message.

A convex profile with straight cuts retraced inside its outline keeps those cuts when the
selected outline is matched to its source loop. The cuts still divide the editable sketch
into atomic regions. Retraces outside the outline do not qualify for this match.

A selection cadmpeg keeps native (it names no profile Dutchman can read) maps only when the
region is certain. In a sketch with one profile loop that is the whole sketch, unless other solid
curves of the sketch divide that loop into several regions: the source picked one of them, and
cutting or adding the whole sketch would take them all. That case stops the history there ("a
profile cadmpeg does not resolve, in a sketch whose curves divide its one profile into several
regions, is not mapped yet").

Patterns can repeat earlier features or named bodies in one or two linear directions,
around an axis, or at fixed spacing along curves of an earlier planar sketch. A body seed
may also be a body cadmpeg names by the feature that made it, or the one body of the
pattern's own input state; a seed in an input state that holds several bodies stops the
history there. Explicit
linear offsets and circular angles map when their intervals are equal; two linear composite
stages map to a rectangular grid. Composite feature patterns containing resolved mirrors
map to an ordered chain: each stage repeats the preceding stage's entire instance set.
Chained stages require a target of SolidCraft 0.25 patch 1 or newer; older targets report
`needs SolidCraft 0.25 patch 1 or newer` and keep the original geometry. Single-stage mirrors
and patterns still map on every supported target.
A mirror of a pattern feature repeats the copies of that pattern and not its seed, as
SolidCraft's mirror of a pattern does. Copies that a linear or circular pattern skips stay
skipped in SolidCraft's pattern, counted from the original along each direction. This needs a
target of SolidCraft 0.69 or newer and a replay that can finish; a skip in a centered
direction is not supported yet. Circular angles that run against their axis are the same
angles about the turned axis.
Full-turn circular angles that repeat the seed endpoint keep only the distinct locations.
Composite mirror chains allow up to 32 stages; patterns are limited to 2,500 instances,
including the product of the counts in a chain. For mirror chains and repeated full-turn
endpoints, an attempted replay that cannot finish keeps the original geometry and reports
why; turning verification off, or having no usable CLI, still writes unverified history. Nonuniform
spacing, progressive scaling, face seeds, and unresolved body or path references
stop editable body-building history with a specific reason. This CADIR version has no solid-pattern symmetry
or extent fields, so Dutchman cannot recover those settings independently of the decoded
spacing and locations.
A pattern with the same count and spacing in two opposite directions is written as one centered
direction: its two directions name most places many times, and each place is built once.

SolidCraft drops the spaces before and after an imported body's name. Dutchman writes body names
without them, adds a number such as `Rib (2)` when another body has that name, and uses the
final name for the body's look, its visibility, and the steps that use it. Feature and sketch
names keep their spaces, and the report states them as the source does.

A pattern that puts one instance on each picked sketch point becomes one two-instance
SolidCraft pattern per point, because SolidCraft has no pattern over points. Each follows a
construction line that Dutchman adds to the points' own sketch, from the seed's reference point
to the picked point, for as long as a driven dimension measures the line. Moving a point in
that sketch moves its instance. Every instance keeps the seed's orientation, and a point where
the seed already is adds none. When the reference point is not in the sketch's plane, the
instances keep fixed distances instead and do not follow the sketch. These patterns need
SolidCraft 0.69 or newer and take up to 256 points. A reference point without a stated position
(the seed's centroid, for example), a pick that is not a point of its sketch, points of several
sketches, and skipped instances stop the history there with a reason that names them.

A Fusion pattern can leave out instances that cadmpeg cannot name yet, for example in a symmetric
circular pattern. The history stops at such a pattern with that reason, because it would
otherwise add a copy where the design has none.

Sketches retain bounded parabolas and hyperbolas, elliptical arcs up to one turn,
and rational quadratic Béziers as editable conics. A loop with one of them counts like any other
when a step takes the whole sketch: Dutchman sees what lies inside it and keeps that as a hole. Equal-weight rational splines become
polynomial control splines. Unclamped non-periodic and periodic (closed) polynomial B-splines keep their exact shape
through endpoint knot insertion, becoming clamped control splines with a shared seam point for periodic curves.
Weighted periodic splines with unequal weights are not supported yet because SolidCraft
control splines have no weights. Clamped splines with nonuniform spacing or repeated interior knots become chains of exact
Bézier spline pieces, up to 200 pieces, sharing their endpoints. Uniform splines stay one
spline. Profiles and sweep paths select the entire chain; constraints that cannot apply to
a chain are left out with an Info message. A loft whose section or guide rail uses such a
chain is not mapped yet: more edges in a section would make a different lofted surface.
A ruled solid loft through more than two sections is written as one two-section loft for each
pair of neighboring sections, named "... segment N" but for the last, which keeps the feature's
name. A later mirror or pattern of the loft repeats all of them. A FreeCAD solid loft section
stored as one edge of a sketch is read as that sketch's one closed outline.
A loft section that takes several loops of one sketch (the whole sketch, or a list of its
profiles) is not mapped yet either: the source can loft the filled outer loop where the loops
read as a ring, so whether an inner loop is a hole is not known.
A loft section that is an open curve chain (a surface loft through arcs, for example) is not
supported yet: SolidCraft lofts take closed profiles only.
A loft's free section or guide condition, sharp point end, unflipped section, and untrimmed
support ask for nothing more than the section itself, so they are accepted. Merging tangent
faces changes no shape and is left to SolidCraft. Other controls are not supported yet, and the
reason names the control and the kind of value it states: tangent, curvature, direction,
normal-to-profile, default (except Onshape's) and unread source conditions; tangent point
ends; seams, flipped sections, support trimming, and spine points; guide tangency and
influence; section coupling; style, rebuild, smoothing, and section law; extension past the
end sections; spines; a second direction of sections; and source settings.
An Inventor loft from a regular polygon to a circle centered on it (two sections, no rails) can
differ slightly in volume in SolidCraft, which matches points around a circle differently; see the
[Inventor page](inventor.md).
A loft of a thin wall between two open sections, such as a Solid Edge lofted flange, rebuilds as a
loft between two closed section sketches that Dutchman writes just before it. Each sketch is the
outline of the wall: the section's lines, their copies one thickness to the stated side, and rounded
corners with the inside radius on the inner face and that radius plus the thickness on the outer
face. The stated side is relative to the direction of the first line the section lists; the other
lines may be stored in either direction. The wall joins the part's only body where the source
doesn't say which body it joins; with more bodies it stays as final geometry. The thickness and the
inside radius are dimensions in each of the two sketches, so change both sketches to edit the wall;
they don't follow later edits of the source's own sketches. Sections can have any number of corners
up to 50 lines, but both need the same number, lie in parallel planes, and run in the same
directions line by line. Other thin lofts keep the original geometry with the reason. The thickness
is laid out in the section planes, so the rebuilt body must match the original; without that check
the original stays visible. This needs SolidCraft 0.69 or newer. Where the two outlines differ (one
leg is longer, for example), SolidCraft stores a bend that both share as a free-form face, not as a
cylinder, so a check against an original with cylindrical bends can refuse the rebuild.
Selected multi-piece elliptical arcs, unbounded conics, and other weighted splines still
prevent history replay.
Sketch text stays editable: SolidCraft sets the letters from the content, font, height,
position, and angle the source states. A text that states no content, font, height, or position
is left out of its sketch with a Degraded note that names the missing field, and a step that
takes its letters is refused for the same reason. A step can take the letters when they are all
its sketch draws. It is refused when it takes letters together with other curves, because the
check against the original could miss missing letters, and when the letters would differ, as with
width scaling or a medium weight. An extrude of a region picked beside a text uses a copy of the
sketch without the text; other steps with such a pick are not supported yet. When the source
draws the letters as curves, those curves are used in place of the text.
Additional coordinate, intersection, tangency, curvature, symmetry, and repeated-dimension
relations carry across. Static sketch patterns retain point and radius associations;
driving count or span parameters are not supported yet. Constraints that cannot carry
across are counted in a `Degraded` sketch loss with a specific reason; they never by
themselves flatten a sketch whose solved geometry maps.

FreeCAD numeric spreadsheet cells and supported formulas become parameters, with aliases
or names such as `Sheet_A1`. Qualified object properties bind to their resolved parameters;
renaming keeps those links. Text cells are omitted silently, and unused numeric cells get
an `Info` note. Unsupported functions, conditionals, ambiguous references, and cycles retain
available scalar values with a specific reason. See [FreeCAD expressions](freecad.md#spreadsheet-parameters-and-expressions)
for decoder limitations, including named sketch constraint bindings. Verification checks
the initial geometry; check geometry again after changing a parameter.

When a typed thin extrusion disagrees with its model-history projection, its refusal
names the field (for example, profile/curves, direction, span/extent, boolean, or
options). The final geometry is kept when that disagreement prevents editable history.

### Emboss and engrave

A Fusion Emboss is written as SolidCraft's Emboss on SolidCraft 0.69 and newer: the sketch
profile, the depth (a positive depth raises it, a negative one sinks it), and a point on the
one face it is on. The face is a plane, a whole cylinder wall, or a cylinder patch between two
arcs and two straight edges, and the sketch plane must touch a cylinder it wraps onto. The
body is the one that owns the face before the step.

SolidCraft builds such an emboss only with its own name for the face, so the point is picked
once more on SolidCraft's replay of the history up to the step, and the name it captures is
written with the emboss. Without a SolidCraft command line to replay with, the emboss is refused.

Which way the source measures its horizontal and vertical distances and its rotation is not
established. The distances are written along the sketch's x and y only when the source states
the bodies after the step, so the replay can compare them. A half turn is written; any other
turn is refused.

Also refused by name: a depth, profile, or face the source doesn't resolve, several faces,
another kind of surface, a cylinder face with a window or a notch, an imprint, a projected
profile, a stated projection direction, and any other stored setting. As with every step, an
emboss that the replay did not compare with the source's bodies is reported as unchecked.

## Sheet metal

You don't need to mark sheet-metal parts: Dutchman reads from the Inventor file whether a part is sheet metal, and converts it the same way as any other part.

Sheet-metal history includes base flanges (not of symmetric thickness) and full-edge flanges
on a base sheet whose outline is one closed ring of lines and arcs, on a straight edge of it.
Several flange steps can follow each other: each can use a free side
of the sheet, or the free end of an earlier right-angle flange. A corner break becomes a fillet or
an equal-distance chamfer of the sheet's corner. An edge flange needs its own CADIR input topology
with edge midpoint, tangent, and end vertices, or a straight edge whose two end points the
source stores with the pick, as Solid Edge does. Each edge must be exactly one whole edge
of the rebuilt sheet, and a flange found by stored end points must also rebuild the original
shape. Fixed heights, angles between zero and 180 degrees, material-inside bend placement, material-outside
bend placement, and positive bend radii map. Material outside means that the wall's inner face
is at the selected edge. It needs SolidCraft 0.69 or newer; older targets keep the geometry and
report the reason, because their other placements put the wall somewhere else. SolidCraft
measures a flange height from where the outer faces meet, so a height measured from the inner
faces is written as the equal outer height, without a link to its parameter. A stated K-factor
must be the base sheet's. A flange that stops a stated distance short of the ends of one edge of
the base sheet maps too, on SolidCraft 0.69.0 or newer; the reliefs beside those ends are the ones
SolidCraft cuts by the sheet's rule. An Onshape flange like that is not supported yet: Onshape
also trims the rest of the edge back to the bend. After such a flange, a flange on a side that shares a corner with its side
keeps the geometry. Other partial widths and tangent bend placement (except the FreeCAD walls
below), object-ended heights, adjacent bend placement,
flanges flipped to the other side of the sheet, and flanges after a cut or another shape change keep the
geometry and report the reason. Final-body edges alone never select a flange.
On a base that is not one plain rectangle, the whole outline must stay on the sheet's side of
the flange's edge, so an edge that ends at an inward corner keeps the geometry. A bend that cuts
the sheet back (material inside or outside, not one that starts at the edge) also needs a square
corner with a straight edge at both ends, and a sheet at least that deep behind the whole edge.
Two flanges on neighboring edges need a square corner between them. For an Onshape flange step
on such edges, the sheet's minimal clearance becomes the gap of its SolidCraft rule (times the
square root of 2, because SolidCraft measures across the corner's diagonal), and a round or
rectangular corner relief keeps its size. This needs SolidCraft 0.69.0 or newer, right-angle walls
with one face on the sheet's edges, the automatic miter, and sizes stated without variables. A
round relief too small to reach the corner of the sheet is left out, as Onshape does. Any other
corner keeps the flange as geometry and says why. Outlines with holes, other
curves, or two edges end to end in one straight line aren't supported yet.
A flange's height, angle, and radius can be read from a file whose edge for it was not. Dutchman
then builds the flange along each edge of the base sheet's two faces. It tries every bend
position the target SolidCraft can write if the position was not read either, and uses the whole edge if the width was not. It keeps a
flange only when the source's final solid matches exactly one of them, so no later step may
change the body, the body must be a single solid, and every candidate must be measured. The
height, angle, radius, and the faces the height is measured from must have been read. The report
says
`history/flange-edge-inferred`. A narrower flange, two flanges made in one step, or a base with
an edge that can't take the flange keeps the geometry and reports the reason.

A flange whose edge was read can still leave out where its height is measured from. Dutchman then builds it from the outer and from the
inner faces, and keeps it only when the source's final solid matches exactly one of the two, so
no later step may change the body. The report says `history/flange-datum-inferred`.

An attached plate with its paired bend maps to one SolidCraft edge flange (the bend is reported
as mapped with its plate) when the plate is one rectangle that spans the whole proven input edge,
stands square to the sheet at 90 degrees, is flush with the edge's end face, has the sheet's
thickness and starts where the bend ends or, as Inventor stores a flange measured from where
the outer faces meet, at the sheet's outer face; the flange height is the plate's far end measured
from the sheet's outer face. The unchanged base can be a single simple polygon, including an
L-shaped or notched sheet: attachment uses the actual profile edge, including a concave edge,
rather than the edge of a bounding rectangle. Curved, open, crossing, disconnected, or
collinear base edges and base profiles with holes or partial regions are not supported yet
by this attachment proof. A plate attached along several edges is the same flange on every edge when each further
edge is as long as the first, parallel to it and on the same face of the sheet; the flange lists
all of them. Any other plate, or a bend without its plate, keeps the geometry
and reports the unsupported shape. Hems keep geometry: CADIR specifies developed length while SolidCraft requires length to the
outer face, and rolled, teardrop, and unresolved hem forms are not supported yet. A sheet-metal
corner that cadmpeg proves leaves its body unchanged (a single flange's corner, with nothing to
relieve) needs no SolidCraft feature and is counted as not needed. Contour flanges map when
cadmpeg supplies one open chain of sketch lines and arcs (listed as curves, or as one whole
sketch), blind distances along the sketch normal, and material on the left or right. For a whole
sketch that side is relative to the first curve the sketch lists. Thickness,
inside bend radius, and any supplied K-factor become a separate sheet rule. A flange that states its
own bend radius keeps it in place of its rule's. An edge flange whose rule states a K-factor maps
only onto a sheet with the same one, because SolidCraft's edge flange has none of its own. Flanges
with a sharp bend (radius 0) are not supported yet; a flat sheet under a rule of sharp bends maps,
with SolidCraft's own bend radius in its rule.

A wall FreeCAD's sheet metal add-on made stands on an ordinary pad. When cadmpeg states such a
wall as a flange and the target is SolidCraft 0.69 or newer, the pad is written as a base flange
with the same profile and thickness, and the wall as an edge flange on it. This happens only when
the pad is the one body so far, a plain rectangle with a one-way fixed or parameter-driven depth,
and the wall's edge is proven to lie between its cap and its side. A pad depth driven by a
parameter keeps it. The rebuilt shape must match the original. A wall that stops short of its
edge's ends keeps both gaps and its rectangular relief; round reliefs that are cut, gaps narrower
than the relief, and gaps on several edges are not supported yet. Walls mitered at a corner map at
90 degrees inside the sheet's edges. The K-factor, a cut relief, and the miter gap become fixed
numbers in the sheet's rule, and the report says so.

A symmetric
width is one sweep to both sides of the profile, on SolidCraft 0.69.0 or newer. A width that differs
to each side is one sweep from a copy of the profile at the far side; editing the original profile
sketch doesn't change the copy, and such a flange stays editable only when it rebuilds the
original shape. When the file states no thickness side, or no side of the profile for it, the
flange keeps the geometry and reports why; a source side code alone is not read.
Before SolidCraft 0.69, a flange whose edge and bend position are both unread is not tried with its
material outside the edge, and the refusal says so.
A through-all cut can follow a contour flange when that flange made the only body so far.

A contour flange attached to edges of a base sheet becomes one SolidCraft edge flange for each bend
of its profile, on SolidCraft 0.69.0 or newer: the first on the picked edges, each next one on the end of
the flange before it. The profile must be straight lines that start at an end of the first edge,
square to it, and the flange must run along the whole of each edge, all on one face of the sheet. It bends
with its own inside radius and unfolds by the rule of the sheet. The rebuilt shape must match the
original. A profile with an arc, one that only extends the sheet, and one attached to the end of
another flange aren't supported yet.

Where a Solid Edge contour flange's edges meet, the base sheet's rule gets the gap that gives the
stored corner, unless the source states a gap. Two upright walls outside their edges stop one bend
radius before the corner: the gap is that radius times the square root of 2, a fixed number. A ring
of walls, and walls in other positions, close the corner with 0.01 mm, the smallest gap SolidCraft
takes. An open chain of three or more upright walls outside its edges is refused, because only its
first and last walls stop short. SolidCraft doesn't miter the bends at a closed corner as Solid Edge
does; the comparison with the original decides whether that matters. A flange on one edge, or on
edges that don't meet, leaves the rule as it is, and so do other sources.

A Solid Edge closed corner is written on SolidCraft 0.69.0 or newer, when its stored edge is one
edge across the thickness at a corner of the base sheet and exactly two flanges meet there, both
at 90 degrees. SolidCraft has no step for it. The gap becomes the gap of the sheet's rule, which
SolidCraft measures across the corner's diagonal (the source's gap times the square root of 2),
and the later flange takes the corner relief. A round relief is SolidCraft's round relief of the
same diameter, and a square centered on the point where the bend centerlines meet is its
rectangular relief. No relief, the intersect treatment, and a square with no offset cut nothing,
and are written as a tear. These are fixed numbers, and the corner step can't be suppressed on its
own. The rebuilt shape must match the original. A square with another offset, a U, V, or mitered
relief, overlapping walls, a second gap on one sheet and a second relief on one flange are refused
with the reason. A corner seam from another program isn't written.

A contour flange with its thickness centered
on the profile, or a drafted, object-ended, oblique, or closed-profile one, keeps
the source geometry and reports the reason. A sheet rule that doesn't say which bend radius it
gives is read as giving the inside radius, and a bend relief is left out where the bend runs over a
whole edge. The report notes each such reading, and the rebuilt shape must match the original. Unfold/refold history and other corner relief that
changes geometry are not supported yet; sheet rules keep SolidCraft's defaults for relief
settings. The report names the first feature that stops the history; the original geometry
is still converted.

SolidCraft keeps most cuts across a bend in the sheet. It refuses some: at a slant, on a roll,
across a bend, or where the cut reaches a bend or a seam. When the history is otherwise whole,
Dutchman then builds that cut another way and keeps the result only if the whole rebuilt part
matches the original:

- When no later step needs the sheet and the source states no flat pattern, the cut goes to a
  plain solid. A box far larger than the part is intersected with the body just before the cut,
  so every earlier step stays editable. The body is no sheet from this step on, which the report
  says (`history/sheet-cut-solid`). The box has a fixed size of 20 m.
- Otherwise, or if that does not match, the sheet is unfolded before the cut and folded back
  after it (`history/sheet-cut-flat`).

If neither matches, the history stops before the cut as for any other refused step.

## A step kept as a frozen shape

A part with one body can carry on past one step that can't be rebuilt, when the source stores
that step's result (Fusion designs do for some steps). The step appears in the timeline under
its own name as an Import of the body stored right after it, and the body built before it is
removed. The report lists the step with status `frozen` and a Degraded `history/frozen-step`
loss that says why. Parameters used before the step no longer change the shape after it.

All of these must hold, and otherwise the history stops at the step as described below:

- The part has exactly one body, the history before the step builds at most that body, and
  SolidCraft is 0.40 or newer.
- The source stores exactly one current state right after that step, holding exactly one body,
  that the step made or changed. A state of another step, or one that repeats the final
  geometry does not count.
- Every later step maps, and its edges, faces, and profiles are proven against that body.
- SolidCraft replays the whole history and it matches the original.

Only one step per part is frozen. The part counts as partly converted: the frozen step is not
counted as rebuilt.

Custom Onshape features are not supported yet. The history stops at one and the original shape
is kept. See [Onshape](onshape.md).

## Partial history

Roll the timeline marker back before **Remove** to see and edit the body the converted features build.

When a feature blocks SolidCraft history conversion, earlier editable features and
resolved sketches are kept live in the part's own timeline, followed by a **Remove** feature that takes away the bodies they make and one **Import** named "Rest of the design" that holds the source's final shape. The visible result is exactly the original shape, with one body per source body. Roll the timeline marker back before **Remove** to see and edit the body the converted features build; to keep modeling from them, delete or suppress the last two features. SolidCraft needs the CLI to name the bodies the features make; without it the kept features stay in a hidden **Editable history (partial)** component beside the visible Import, as before, with their body-building features suppressed so an export holds each part once. The report names the blocker and counts
retained source features; `mode: partial_history` and verification `partial` distinguish
this from full verified history. The reason says whether retained features replayed or
remain unverified. Later sketches with unresolved planes or external geometry are
reported and left out. A sketch that fails replay is retried without constraints, with
the loss reported. If there is no body-building prefix, resolved sketches remain hidden
beside the imported shape for reference. Such sketches are checked only for replaying without an
error: they build no body, so nothing about them is compared with the source's final shape, and the
report does not call them verified. A measured shape mismatch removes unconfirmed body-building features from the
written design. The imported final shape remains visible, and the report names
the failed check and its measured difference. Earlier source imports and independent
sketches remain available; a successfully replayed body cannot stay merely because
its features run without errors. SolidCraft's numerical eval includes hidden bodies
as well as the visible final shape.

A replay that makes fewer bodies than the original keeps every step when each body it makes is
one of the original's, no two the same one, and no step took a body away without the source
saying so. A missing body means that some step is wrong, so none of the steps counts as
confirmed. The part then shows the imported final shape, and the report says how many bodies
only that shape holds. An original that opens as an open shell proves nothing against a replay:
the steps stay as not checked, and the part shows the imported shape.

Each kept step comes after what it uses. A sketch that a kept step uses for its profile, path,
guide rail, loft section, hole points, or pattern path stays before that step; when it would come
later, Dutchman moves it to right before the first step that uses it. Steps keep their names, and
the report keeps the order of the source. When a step uses a later step that cannot move, such as
a pattern of a later extrude, the history stops there and the reason names both steps.

### Steps before an assumed one

An extrude whose starting face the decoder may have assumed stays only when the finished shape
or the stored state right after that step confirms its result, with the comparisons above.
Matching a start to an input face's geometry alone does not confirm the choice. Another step
picking the face named in the loss does not excuse a start that no longer records its face
number. A start that explicitly picks a different face keeps its mapping when the loss can be
attributed to another step.

Some steps rest on an assumption: a whole sketch with several profiles, or a region or starting face
inferred by measurement. When the finished shape differs from the original and the file stores no
body states, the history can stop before the first such step. The error can also lie before it, so
an earlier step stays only when its result was compared:

- Dutchman replays the earlier steps and finds the bodies each one changes. Every body that no
  left-out step changes must match a finished body of the original, each its own: in place, box,
  volume, area, face count, and center of mass. One that differs keeps no step.
- A body that the assumed step or a later one changes can't be compared. The steps on it are left
  out, and so are steps on other bodies that share a step with it.
- A step that no finished body shows is left out: one that changes nothing measurable, or one whose
  body is later deleted or cut away.
- The remaining steps are replayed alone, and every body they leave must match again.

When nothing can be confirmed, no edit is kept, and the report says why: for example, the part has
one body and the assumed step changes it. The same applies when more than 32 steps come before
the assumed one, or when SolidCraft can't measure and name the bodies. A file that stores body
states is checked against those instead.

### Stored bodies and SolidCraft versions

When a partial history is checked against the source's stored bodies, each kept body must
sit where the source has it: within the larger of 1 mm and 2% of its box diagonal when the
source's position is approximate, or 0.5 mm and 1% when it is exact.

Dutchman targets SolidCraft 0.69 by default with the writer capabilities available for that target and
keeps design format 23, as for earlier targets. SolidCraft 0.50 opens every earlier
design format. Saving in SolidCraft 0.50 upgrades a design to format 69 (drawing format 8);
SolidCraft 0.49 warns about a design saved in 0.50, opens what it can read and keeps the rest.
Dutchman does not write format 69 itself; a drawing is written by SolidCraft's own drawing commands,
so it takes the drawing format of the SolidCraft that saves it. Explicit older targets keep their existing output.
SolidCraft 0.50 saves its zip container by default, the container Dutchman already writes and reads.

Converted assemblies embed their parts and STEP blobs in the design container; they do
not link back to the source part files. SolidCraft's requirement (since 0.45) to use Update Links
for changed files outside the design's folder therefore does not affect converted assemblies.

For targets of SolidCraft 0.30 or newer, partial and unverified editable-history copies
use **Hide its History**: their features stay in the Browser and keep rebuilding, but
are left out of the History bar. Use **Show its History** on the component to restore
them. Older targets keep these features in History. A kept history of base features
alone has nothing to edit, so in an assembly no hidden component is written for it.

A writer that can never run the check (the SolidCraft importer plugin, which runs Dutchman
in a sandbox with no `solidcraft-cli`) keeps a whole unchecked history the same way, in a
hidden **Editable history (unverified)** component beside the visible original, with
`mode: partial_history` and verification `unverified`. In an assembly each part with a mapped
history is written that way, inside the part's own component.

Fusion profile picks on different line or circle carriers can share one complete stretch.
When both ends and the path between them agree, reconstruction keeps one boundary edge,
including a shared whole circle; separate hole boundaries remain separate. A hole picked as
two coinciding circles is one circle and runs against its outline. Picked lines or arcs on one
line or circle that overlap only partly are divided where each other ends, and each stretch is
used once when the result is one closed outline. A gap or more than one outline is refused by
name, as are such picks on different carriers that state
opposite directions; a direction stated by only one of them is kept. Complementary arcs of one
circle stay two edges. Identical whole ellipses give one edge, but ellipses that coincide where
intersections are needed are refused. The existing native selection
proof still applies; no tolerance or budget changes.

An extrude or cut that names only its sketch, when that sketch has several separate profiles, is
first written with all of them. When SolidCraft's check rejects that, Dutchman rebuilds the step
with each profile alone (with its holes) and with all but one, in at most 32 trials. It compares
each with the exact bodies the source stores right after the step, or with the final shape when no
later step changes the geometry. Exactly one matching solid keeps the step editable, and the note
`history/sketch-profiles-measured` names the sketch and how many profiles were taken. No match,
several, an unmeasured trial, or nothing to compare with keeps the refusal. All such steps of one
design, or of one part in an assembly, share two minutes from the first one measured; nothing new
is started after that, and a step still unmeasured keeps the refusal.

A trimmed profile region, including a revolve's, is selected by a point inside its boundary. A
region whose boundary is pinched where a hole touches it from inside, such as a circle tangent to a
side of the square it lies in, is selected the same way when the target is SolidCraft 0.54 or
newer; older targets pick the hole too, so they keep the refusal. When the target is SolidCraft 0.69 or
newer, so is a region whose boundary several holes touch at one point each, one with holes that touch each
other, and one whose boundary runs along a line both ways because the line ends inside the region or
joins a hole to its edge; pieces whose ends miss each other by at most 0.001 mm are then joined at the
point between them. Everything else is refused,
and the reason ends with the case: a gap, pieces that run along each other, pieces that cross where
they aren't divided, loops that touch in more than one point, separate areas that touch in a point,
or no point clear of the border. When a
native profile selection can't be resolved, Dutchman tries the selected curves and then the whole
sketch, and keeps the feature only when SolidCraft's body check confirms it; the loss
`history/profile-region-inferred` says so. Otherwise the feature stays blocked with its reason.
When neither confirms, Dutchman measures every region of the sketch the selection can name (up to
24) in SolidCraft against the source, and keeps the feature only when exactly one region matches;
the loss `history/profile-region-measured` says so. A last fillet or chamfer whose edges can't be
proven is measured the same way, choosing among the rebuilt edges within 2 mm of each source edge.
Such features are marked `inferred` in the JSON report, never exact. A tie, or no match, keeps
the feature blocked.

New measured inference requires finite volume, area, complete bounds, and derived placement
for every source and replayed body, plus both face counts and the surface result. The earlier
two-reading comparison is unchanged. Centroid-only region discovery is refused: centroids do
not prove selections for nonconvex regions or distinguish a concentric annulus and disc. Region
discovery, mapping, and measurements share one 120 s feature deadline; late results are refused.

## Stored body fallback

When a new-body extrude, revolve, sweep, or loft cannot map, Dutchman can keep its
stored result as an Import named after the feature and continue the later history.
It uses the history body produced by that feature first. A final-model body is used
only when no later active feature changes it. Joins, cuts, and intersections never use
this fallback: replacing them would discard earlier body history. No geometry is
reconstructed from an unavailable sketch. The feature is `mapped`, written as an Import, and
`history/body-fallback-imported` reports the lost recipe as Degraded. Later features
and verification use the imported body as usual.

A new-body extrude that ends on a curved face Dutchman cannot rebuild for the target (a
surface kind other than a cylinder, cone, sphere, or torus, a target older than SolidCraft
0.52, or a face it cannot pin down) is also written as its stored result: the source's
history body for that feature, or its final body when no later feature changes it. The
Degraded loss `history/curved-end-imported` keeps the refusal reason, and later features
continue. Joins, cuts, and extrudes with no stored result still stop there.

A part copy whose body the file stores comes over as that solid. Its link to the other file is
severed, and the report says so on the step.

A Solid Edge contour flange that states miters at the ends of its walls stops the history.
SolidCraft would get walls with uncut ends.

A Solid Edge part copy whose own body the part does not store can start from the body in the
linked file instead, with the placement or mirror the copy states. A copy whose placement is not
stated stops the history, and so does a linked file with several design bodies; its construction
bodies do not count. See [Part copies](solidedge.md#part-copies).

A sketch whose plane or 3D curves the source does not state, or a Fusion Sketch item with no
plane or curves that could be read, is left out with the Degraded loss `history/sketch-unresolved` instead
of stopping the history. Where only the plane or 3D curves are not stated, later features that
name the sketch's curves directly still map with them; one that needs curves the source does not
give stops with its own reason. A Fusion Sketch item with nothing readable leaves later features
no curves of its own.

When no final source shape is available, conversion keeps the editable history before the
failed feature, leaves out its dependent suffix, and checks the remaining design again.
The report names the omitted features and the rebuild reason. Conversion stops only if
no usable history remains or the remaining design cannot be made to open.

SolidCraft numbers the bodies a design leaves unnamed through the whole design. A part whose
source does not name a body can still hold a round, a chamfer, or another step on it, proven
on a replay of the part alone. Before such a part joins an assembly, Dutchman replays the part
up to the feature that makes the body, writes the name on that feature (`Body 1`, `Body 2`,
...), and makes every later step use it. So one part's steps never depend on the parts before
it, and the cleanup of a part whose history stops removes only that part's bodies. When a
replay does not show which feature makes the body, the history stays as it was, and the final
opening check decides.

When SolidCraft reports a feature that fails to rebuild, conversion removes that feature and
its dependent body history and keeps the final source shape with the editable prefix before the
failure. The report names the feature and SolidCraft's reason, even when the source shape could
not be measured. Before omission, refused STEP imports with excess shared edge uses get identical edge
copies for uses beyond the first two and are rechecked. Faces, curves, vertices, names, and
placements are retained; `geometry/sheet-edges-split` records the repair. A final opening
check also covers geometry-only output, hidden history, and
assemblies. If SolidCraft also refuses the available final source shape, omission is the last
resort: `geometry/import-failed` says the body geometry is **MISSING** and names the feature
and reason. A combined import may leave out the whole part. Review these losses before using
the result. If a named failure cannot be removed, conversion stops without writing it. An
evaluator error or nonzero exit without named failed features means verification is
unavailable: the design is still written, marked unverified, with the reason. Verification
turned off remains unchecked.

SolidCraft 0.51 compatibility: 0.51.0 saves design format 72 and drawing format 11;
0.51.2 saves design format 74 and drawing format 11. Both open earlier designs, so
Dutchman keeps writing format 23. The zip default and new app ID
(`io.tangencylabs.solidcraft`) need no writer change. The 0.51.2 release restores
coil sections across or beside the axis that 0.51.1 refused; Dutchman keeps its
existing profile-plane move (#1121) and all writer checks. No refusal is removed.

SolidCraft 0.52.0 saves design format 75 and drawing format 12. It opens earlier
designs; Dutchman keeps its format 23 representation and existing writer checks.

Symmetric and two-sided extrude drafts require SolidCraft 0.52 or newer.
Symmetric distance is total thickness; two-sided drafts remain independent.
Two non-blind ends, or through all against the sketch normal, use two one-sided
extrudes with independent drafts and one source report outcome. Joins and cuts
apply both sweeps; a new body joins the second sweep to the first. Intersections
are not supported yet because successive intersections would discard both halves.
Older targets keep the original geometry and report that draft on a symmetric
or two-sided extrude is not supported yet. Same-side drafted extents and inner
wires tapering like the outer wire remain unsupported.

Selected loops containing splines support even-odd nesting, including multiple holes,
spline outer boundaries, mixed curves, and islands. Dutchman uses nesting-only Bézier
subdivision with a control-hull chord-error bound. Boundaries closer than the combined
error bounds remain ambiguous; the exact editable sketch geometry is preserved.

A `to_shape` extrude end that resolves to one face uses the same SolidCraft To Object
pick and replay checks as a `to_face` end. A historical body or face set can also be
reduced to one planar target face: the selected profile's sampled vertices and edge points
must all first meet that same bounded face along the sweep direction, at a consistent
distance. Samples use their resolved source sketch frame, including its origin and
rotation. This reuses the existing profile sampler and face-position/direction tolerances.
The input face must be found on replay, and the resulting body must positively match the
source feature checkpoint or final body before the reduction is kept. Missing evidence or
an inconclusive replay keeps the original geometry.

Some sources run an extrude end on past the target face's bounds, to its whole surface
(Onshape Up to face, NX until extended). Where the target face is resolved and that surface is a plane parallel to the sketch, Dutchman writes a
blind distance from the start to the plane, plus the source's offset along the end's travel. It
is the distance to the plane wherever the profile lies, so the face's trim does not matter; a
later edit that moves the face does not move the end. Any other target
(a curved face, a plane at a slant to the sketch) is read as a `to_face` end at the bounded face,
with the same replay checks, and keeps a named stop where that end is not supported. An Onshape target that cadmpeg states only as a native pick, without a resolved
face or its surface, also still stops.

Stepped targets whose profile rays end on multiple faces keep a named stop: SolidCraft has no extent for this yet (tangency-labs/solidcraft#24404).
The one-sided reduction currently requires resolved historical planar target boundaries, a sampled
planar sketch profile, no draft, and a profile-plane start (optionally offset). Native or
unresolved selections remain named stops. CADIR's current shape termination has no offset
or flip fields; face offsets continue to use `to_face`, and sweep reversal follows the
source's explicit extrude direction.

An extrude's end can be moved by an offset from its end face. Both kinds of offset are positive
farther along that side's own travel, whichever way the face looks, so a negative one ends short
of the face. They differ in what the length is measured along:

| Offset | Flat end face | Curved end face |
| --- | --- | --- |
| `distance`: along the face's normals (Fusion) | Written as stated. At a slant, with `cos` between the face's normal and the travel, the end moves `offset / cos` along the travel. | Refused by name unless the source's body proves the result. |
| `translated`: along the extrude direction (Onshape and FreeCAD) | Written as `offset * cos`, so that the end moves by `offset` along the travel. A face perpendicular to it keeps the number. | Refused by name unless the source's body proves the result. |
| any other, such as an angle | Refused by name. | Refused by name. |

SolidCraft's To Object offset runs along the face's own normal, which is why only `translated`
is scaled. A curved end is kept when SolidCraft's result matches the source's stored or finished
body; without SolidCraft or such a body it stops. A flat end is compared like every rebuilt
feature: a result that differs is not kept as a complete history, and without a body or
SolidCraft the report says that the rebuilt history was not checked. An offset from a pinned
face moves a plane that is parallel to the sketch, where both kinds give the same length.

On SolidCraft 0.52 or newer, planar extrude start and end face selections can use
circular boundaries or mixed line and circular boundaries. Dutchman evaluates the
trim to choose an interior SolidCraft face pick and retains the source checkpoint
comparison during replay.
Analytic cylindrical, conical, spherical, and toroidal terminating faces can also
use a resolved interior trim pick on SolidCraft 0.52 or newer. Exact circular
bands on cones, spheres, and tori are covered by synthetic carrier and trim checks.
The selected curved face must belong to exactly one earlier named body; shared
placed faces need an unambiguous body selection before they can be mapped. Curved starting
faces, unresolved trims, planar faces with holes and other surface kinds retain
a named unsupported reason. SolidCraft 0.52 starts at a level on a curved starting
face rather than following its surface. Straight polygon selections retain their
existing picks.
An extrusion parallel to its terminal cylinder axis has no unique surface-intersection
depth. A one-sided, undrafted historical to-face end with no terminal offset can instead
use a blind distance when the feature's own stored body has exactly one fresh planar cap
matching the selected profile area and one of the cylinder's two rim planes. Either rim
can supply the distance; Dutchman does not assume the near or far rim. The report notes
the reduction. The complete cylinder boundary must still match uniquely in the replay
before the extrude, and the reduced feature must pass a source-result replay check.
Input-state ownership alone does not establish that the face existed before the feature.
A missing, later, ambiguous, or unmatched cap keeps `history/terminal-cylinder-axis`
and the original geometry.
Older targets preserve the original geometry with a named version reason.

A planar face profile is matched to a rebuilt face by its outline, not by how its
edges are split: consecutive collinear straight pieces are joined on both sides
before comparing, so a source edge split where another feature once touched it
matches the same edge rebuilt whole. A real turn, a gap, or an overlap still fails.
A straight rebuilt edge that a later feature renamed still counts as a side of the face when
it lies wholly inside a joined straight run of the source outline; straight edges elsewhere
on the plane are ignored.

For a final new-body blind extrude starting from a circular planar face, a decoded
start reference can disagree with the source checkpoint. Dutchman then measures
at most eight parallel faces of the same earlier body. A replacement is accepted
only when exactly one candidate matches the complete source result: every body's
finite volume, area, bounds, and placement, plus a direct surface comparison and
both face counts. All discovery, mapping, and measurements share a 120 s deadline.
Unknown candidates, ties, and missing measurements retain a named refusal.
`history/extent-face-inferred` reports a recovered start as Degraded and names the
feature; it is an inference from the source result rather than an exact reading
of the saved face reference. The final replay check still runs.

When a complete replay differs from the source, Dutchman walks the stored feature
checkpoints before discarding body-building history. It retains the earlier
checkpoint-confirmed prefix and reports the failing feature. At a stored base import
checkpoint, a named source body that SolidCraft cannot measure is reported as unchecked,
with its name and reason, without blocking the feature. Measured bodies still have to
match; a measurement error on a rebuilt body still stops the checkpoint. A decoded face
reference that contradicts its checkpoint remains stopped there when no uniquely
proved replacement is available. Dutchman does not compensate by guessing another
face or changing the recorded distance.

SolidCraft 0.53.0 saves design format 76 and drawing format 13. Dutchman keeps
writing format 23 for every target, with all existing writer checks. Linked
subassemblies and the new surface and sheet-metal tools do not change this output.

SolidCraft 0.54 (tested with the 0.54.1 patch) saves design format 77 and drawing
format 14. Dutchman still writes design format 23; drawings are created through
SolidCraft's drawing commands, so SolidCraft writes its own drawing format.
0.54.1 fixes 0.54.0's failure to reopen Custom threads from 0.53. The new
Certify Geometry setting defaults off, including for older designs; STEP export
and explicit validation prove unchecked faces on demand.

SolidCraft 0.55.0 saves design format 78 and drawing format 15. Dutchman still
writes design format 23; drawings are created through SolidCraft's drawing
commands, so SolidCraft writes its own drawing format. None of Dutchman's written
features change shape in this release. Its STEP import merges a revolved face
split into thirds back into one face and names rational B-spline cones as cones,
so face counts in Dutchman's reports can be lower on 0.55 for the same design.

SolidCraft 0.56.0 saves design format 79 and drawing format 16. Older SolidCraft
versions warn on a design saved in 0.56.0 and open what they can. Dutchman
still writes design format 23; drawings are created through SolidCraft's drawing
commands, so SolidCraft writes its own drawing format.

SolidCraft 0.57.0 saves design format 80 and drawing format 17. Dutchman
still writes design format 23; drawings are created through SolidCraft's drawing
commands, so SolidCraft writes its own drawing format.
The app ID is now `io.tangencylabs.solidcraft`; Dutchman already recognizes both
app IDs. SolidCraft 0.57 removes `solvecraft-cli` and the `SOLVECRAFT_*` variables;
use `solidcraft-cli` and `SOLIDCRAFT_*` instead. Older `.solvecraft` files still open.

SolidCraft 0.58.0 saves design format 81 and drawing format 18. Dutchman
still writes design format 23; drawings are created through SolidCraft's drawing
commands, so SolidCraft writes its own drawing format.
The release notes announce new Fillet and Loft continuity choices and New
Component operations, without announcing changed defaults. Dutchman's writer
settings stay unchanged. Sweep and Split Body now keep spline and
ellipse profiles whole, which can change replay face counts.

SolidCraft 0.60.0 saves design format 85 and drawing format 22 (0.59.0 is
supported as well). Dutchman still writes design format 23; drawings are created
through SolidCraft's drawing commands, so SolidCraft writes its own drawing
format. The release notes announce
Joints capturing position on their own, STEP import fixes, and Thin Extrude
following a picked area's outline, without changing the commands Dutchman calls,
so writer settings stay unchanged. Designs saved by 0.59 rebuild
their fillets, booleans, shells, lofts, splits, and imports once on first open in
0.60, which can make that first open slower.

SolidCraft 0.61.0 saves design format 88; drawings stay at format 23. Dutchman
still writes design format 23, and SolidCraft writes drawings through its own
drawing commands. No command or CLI
changes affect what Dutchman writes, so writer settings and version gates stay
unchanged. Designs saved by 0.60 rebuild features whose kernel results changed
once on first open in 0.61, which can make that first open slower.

Design sketch-region projection keeps outer and hole loops separate, including their
boundary direction. Retained sketches without a feature that references them do not
become sketches owned by an unrelated primitive. Native sketch-selection candidates
with a stated sketch carrier still require the existing region and source-body checks.

SolidCraft 0.62.0 saves design format 89 and drawings format 24. Dutchman
still writes design format 23; SolidCraft writes drawings through its own drawing
commands. Joint origins use explicit coordinate
frames, so the new refusal of ambiguous plane names does not affect Dutchman.
Existing writer settings and version gates stay unchanged. Designs saved by 0.61
rebuild features whose kernel results changed once on first open in 0.62.

Typed CADIR sheet-metal walls and full-edge flanges can use named sheet-metal rules.
Unresolved rules and unsupported relief or bend allowances keep the original geometry
with a specific reason.

The internal Corner Join mapper accepts only fully known, unassumed seam controls.
Native Inventor corner seams remain unsupported until cadmpeg supplies those controls; the
report says "Inventor corner seams aren't supported yet".

When projecting design history, trimmed selected region boundaries retain their curve
parameter ranges on each consuming feature. They are not treated as loops of whole
sketch curves: several regions may share those curves without making a self-crossing
whole profile.

SolidCraft 0.63.0 lists no design-format change. Dutchman still writes design
format 23 and preserves all existing writer
settings and version gates.

A nested unordered group containing modeling features stops editable history at
that group. Features before the group retain their history; the group and the
remaining modeling features use the original geometry because the source states
no safe modeling order within the group.

When neutral validation identifies a particular feature or a pick declared within
it, Dutchman refuses that feature's recipe and checks the document again. If the
remaining document passes, editable history before the refused feature is kept;
the refused feature and the remaining modeling history are blocked with the
validation reason. Findings that cannot be assigned to a feature, or failures
that remain after refusing its recipe, still use the geometry-only fallback.
A missing-anchor finding may identify the selected face or edge rather than its
consumer. Dutchman follows that pick back to the owning feature. If the finding
provides no usable identity, Dutchman locates topological selections whose anchor
states are absent. This inference applies only to missing-anchor findings, and
the resulting document must still pass neutral validation.

Several validation issues on one feature share a single refusal recipe. Its
reason retains each distinct issue text. Diagnostics and recovery consume the
same attribution results, so the reported owning features are the ones refused.

SolidCraft 0.64.0 lists no design-format change. Dutchman keeps design format 23
and all existing writer settings and version gates.
STEP import now places Onshape assembly parts where the file puts them and keeps
part names; the release also fixes fillet, chamfer, shell, and Boolean kernel
operations. These fixes do not relax Dutchman's existing history refusals.

An extrude or a directed hole can start on part of a split planar face when the
source explicitly supplies that face’s plane in the feature’s own input topology.
The start uses the plane and preserves the stated offset. A nonplanar face or a
face without a stated plane still receives a named refusal; the original shape
is retained. Existing complete-face history mappings keep their current behavior.

SolidCraft 0.65.0 folds the design format at the release bump (#32844) and saves
`solidcraft/92`, confirmed with the 0.65.0 release CLI. The CLI also reopens an
empty format 23 design. Dutchman keeps writing `solidcraft/23` for its existing
representation, preserves the 0.18.2 floor, and
keeps all existing writer gates and history refusals. The release's STEP shell
and face-operation fixes do not require a writer command change.

SolidCraft 0.66.0 saves `solidcraft/93` and still opens our format 23 designs.
We keep the 0.18.2 floor and every writer gate.
No command we write changed.

A variable-radius fillet set whose source states its chain start becomes a SolidCraft variable
fillet (0.60 or newer). A set that picks one edge and places its stations along that edge starts
where the edge itself starts. An Onshape variable fillet stops the history: Onshape rounds each
cross-section with the radius it has there, and SolidCraft rolls a ball whose radius changes, so
the shapes differ. One edge of the chain is
written, with `radius` at the stated start, `radius2` at the other end, `start` at the start
vertex, and `mid` for the stations between, at positions from 0 to 1 along the whole chain. A
smooth radius law sets `smooth`; a linear law leaves it out. One end radius may be 0, where the
round closes to the corner. The selected edges are ordered from the start by their ends and tangents, whatever
their stored directions, and SolidCraft's replay must show no other edge running on from them.

We keep the original geometry and name the reason when:

- no start is stated, or it does not resolve to a vertex of the input edges;
- the start is not an end of the chain;
- the edges are not one open tangent chain (they are closed, branched, separate, or turn a
  corner), or take only part of a tangent chain;
- a station is outside the chain, is not placed as a fraction of the whole chain, is out of
  order, or the ends have no station;
- a radius is zero anywhere but one end;
- the interpolation is not stated or is neither linear nor smooth;
- the target is older than SolidCraft 0.60.

A station's fraction of the whole chain is read as a fraction of the chain's length. Stations
along one edge of a set with several edges, or at constructed points, are not converted. Each
radius set stays its own SolidCraft fillet.

SolidCraft 0.67.0 saves `solidcraft/95` and still opens our format 23 designs.
We keep the 0.18.2 floor and every writer gate.
No command we write changed.

SolidCraft 0.68.0 still opens our format 23 designs.
We keep the 0.18.2 floor and every writer gate.
No command we write changed.

SolidCraft 0.69.0 folds its design format and still opens earlier designs, including our
format 23 designs. We keep the 0.18.2 floor and every writer gate. No command we
write changed.

SolidCraft 0.70.0 still opens our format 23 designs. We keep the 0.18.2 floor and every
writer gate. No command we write changed. SolidCraft lists very large designs saved by
earlier versions, with large sketches, as not opening in 0.70.0
([tangency-labs/solidcraft#36938](https://github.com/tangency-labs/solidcraft/issues/36938)).
They open again in 0.71.0.

SolidCraft 0.71 and 0.72 still open our format 23 designs. We keep the 0.18.2 floor and
every writer gate. No command we write changed.

For SolidCraft 0.73 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. The release adds optional feature-based targets for holes and
primitives, and solid tools for Split Body; we keep our existing body selections and
plane splits. It fixes deep inward extrude tapers and patterns or mirrors of cuts on
moved bodies. These fixes need no change to the commands we write.

For SolidCraft 0.74 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. The release fixes extrudes whose hole crosses the plate's edge,
holes that end on a slanted far face, chamfers with two distances or an angle beside a
round face, and copies of a fillet or chamfer in a pattern or mirror. These fixes need
no change to the commands we write. SolidCraft still lists cases where Delete Face,
Offset Face, Chamfer, Fillet, or Combine can give a wrong shape without a message, so
keep the history check on.

For SolidCraft 0.75 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. The release notes name no new design format. Fixes to Shell,
Chamfer, Fillet, Offset Face, Delete Face, Extrude, Hole, Loft, Combine, and sheet
metal need no change to our written commands. Stitch now refuses overlapping solids;
we do not write Stitch. Our revolves use explicit lines or sketch lines, so the fix
for world X, Y, and Z axes inside placed components does not change their axes.
Sheet flanges use proven edge points, without a sheet name. The multi-sheet
selection fix improves how those picks are applied; no new field is needed.

SolidCraft 0.75 still lists silent shape errors in Shell, Fillet at a boss's foot,
Offset Face, Delete Face, Chamfer of two pins, Combine, and STEP imports whose
solids share a wall. Keep the history check on. It can detect differences in the
available source measurements beyond the stated tolerances, but cannot guarantee
that a local wall is right or detect material lost in both the reference import
and the rebuilt history. Check a suspect wall in a section view.

For SolidCraft 0.76 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. SolidCraft 0.76 saves its own designs in a newer format and still
opens ours. A new Split Body now gives the body's name to its largest piece; designs
without that record, such as ours, keep the piece they named before. Offset Face,
Transform Face, and Replace Face now refuse to move a face beside a fillet that rests on
an edge, and Circular Pattern refuses an angle that puts every copy on the original.
When SolidCraft refuses a step we wrote, the history check names it and keeps the
original geometry. SolidCraft still lists cases where Shell, Fillet, Chamfer, Offset
Face, or Combine can give a wrong shape without a message, so keep the history check on.

Since SolidCraft 0.75, a contour flange runs from the end of its profile that was drawn
first, whichever curve was picked first, and its sheet lies on a side of that run. We pick
the profile from that end, so the sheet lies on the same side in older and newer versions.

For SolidCraft 0.77 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. SolidCraft 0.77 saves its own designs in a newer format and still
opens ours. A line, circle, or arc that is tangent to a spline, conic, or ellipse now
really touches it, so a sketch with such a tangent can move when the design opens;
SolidCraft then names the sketch and the distance. We therefore keep such a tangent only
where the two touch in the source to within 0.001 mm or share an end point, for every
target, and name the ones left out. An Extrude cut that misses one of its target bodies
now says so.

For SolidCraft 0.78 to 0.80 targets, we keep design format 23, the 0.18.2 floor, and every
existing writer gate. SolidCraft 0.78 can refuse a Fillet or Chamfer that earlier versions
built at the wrong size, and 0.79 also an Offset Face that would cut the crest off a spline
wall, so a step like that can stop there. The history check then names the step.
SolidCraft 0.80 bends a small arc drawn in a contour flange's profile at the sheet rule's
radius. Where all bends of the profile are drawn at one radius, we state that radius, so the
flange keeps its shape in every version. Where they differ, a 0.80 target keeps the original
geometry with that reason.

The default target moved from SolidCraft 0.60 to 0.69 when 0.60 left the 14-day window.
No existing threshold moved. The found version is capped at the default, so an installed
SolidCraft 0.61 or newer is now written for its own version, up to 0.69, instead of 0.60. Some
features differ between those targets: extrusions ending at an offset of a curved face stay
editable from 0.65, fillets with a different size on each face from 0.68, and the history steps
added since 0.60 left the window from 0.69.

A blind hole that starts on a datum is written to end at its stated position, on SolidCraft 0.60
and newer when its bottom is flat and on 0.69 and newer when it has a drill point. An older target
keeps the original geometry and the report names the release.

Through-next profile bounds can use stored spline control points when the knot domain is resolved and every rational weight is positive. Projected curves and text without resolved bounded geometry remain unsupported. Existing profile enclosures and next-face proofs are preserved.

The faces before an up-to-next extrude can include plain round walls: whole cylinders, and parts
of one between two arcs and two straight edges, as on bores and rounded corners. A wall along
the extrude never stops it. SolidCraft's check must find every stored face in the rebuilt body.
Other curved faces stop the step, and the reason names the kind of face when the source states it.

An extrusion along the axis of its selected terminal cylinder can retain an exact
length when a unique body captured immediately after the step proves one new cap
plane perpendicular to travel. That plane must also agree with a stored input
plane or a stated distance. The length is measured from the extrusion's start,
including a sketch-plane offset. Cylinder rim heights alone never establish an
end. Missing, stale, or failed captures, multiple cap heights, and unclassified
new curved or slanted faces remain unsupported.

An extrusion that ends at a vertex becomes a fixed length, measured from the
profile plane, or from a stated offset start, to the stored point, and the report
says so. It is not rebuilt when the point lies on that start or on the other side
of it, when the limit names more than one point, or when the limit has an offset
or a taper. An extrusion can run to the next face on one side or on both.

An extrusion that ends at a plane made from other geometry or placement steps uses the
plane's stored position. The report then carries the Info code
`design-history/plane-limit-fixed`: the link to what the plane was made from is not kept.
When the source stores no position but names one earlier plane, or one flat face of the shape
before the step, Dutchman takes the position from there. An Onshape end can also name a vertex:
the plane then runs through it, parallel to the sketch. A positive Onshape offset lies farther
along the extrusion's travel, whichever way the plane or face looks. An extrusion can start at
such a plane too, without an offset. A plane whose position depends on the configuration still
stops the history, and so does a plane that nothing places.

The two ends of an extrusion can be planes parallel to the sketch, vertices, or lengths, in
any pair. When both are on the same side of the sketch, the extrusion becomes the slab between
their stored positions. When one lies there and the other end runs to a face or through the
whole part, the extrusion starts at that position. An end on the sketch plane leaves a
one-sided extrusion. An extrusion to both sides that ends at a plane becomes a fixed length of
twice the distance to the plane. The report says that these ends no longer follow the plane or
vertex. A stored position fixes these pairs only for a plane parallel to the sketch. Two ends
that give no length are not supported.

A plane at a slant to the sketch stays a plane. An extrusion to one such plane becomes To Object
on a construction plane, and an extrusion between two planes, one or both at a slant, becomes
From Object and To Object. The two planes can meet at the edge of the profile.
These are not
rebuilt: a cut or join of an open profile that ends at such a plane, planes that cross over the
profile, a plane that runs almost along the extrusion, a taper, a start away from the sketch, a
cut of everything outside its profile, and thin, surface, or face-profile extrusions. SolidCraft
0.69 or newer is needed.

### Cuts to the next face

A cut to the next face often has no stored body before it, so nothing states which face comes
first. Dutchman then writes the cut as through all on that side and keeps it only when the
result matches the bodies the source stores after the step, or the finished body once every
later step is rebuilt. The two cuts are the same when the sweep leaves the material once and
meets nothing behind it. The Info code `history/next-end-as-all` says that the link to the next
face is not kept: material added behind the cut later is cut too.

When no measured body is stored after the cut, and the comparison with the finished body fails or
a later step stops the history, the body rebuilt before the step can still prove the end.
Dutchman replays the step a second time as SolidCraft's To Next. To Next refuses a profile that
the next face covers only in part. It removes a part of what through all removes, so equal
volumes are equal bodies. The cut is then written as To Next and keeps its link to the next face.
This applies to a cut on one side only, over one sketch or several.

SolidCraft refuses To Next for a sketch that starts outside the bodies, where the source's cut
goes on to the first stretch of material ahead. For such a cut over one sketch, Dutchman finds
the face by replaying the cut through all from farther and farther along its direction, then
replays it from just past that face as through all and as To Next. Equal volumes show that
nothing lies behind the first stretch, and the cut stays written as through all. A first face
that is slanted or curved, or not reached by the whole profile at once, proves nothing.

Where material does lie behind the first face, the body before the step can still give the end.
Dutchman takes the one plane that faces along the cut and loses face area to the replayed To Next:
the flat face the whole profile leaves through. It writes the cut To Object at that face and keeps
it only when both leave the same bodies, with the same volume, center, box, and number of faces.
For a sketch outside the bodies the two are compared from just past the first face. The Info code
`history/next-end-as-object` says that material added in front of that face later is cut up to
it. A profile that leaves through two planes or a curved face, or that does not enter through one
flat face square to the cut, stays refused with that condition, and so do the cuts of one step
over several sketches.

A cut that removes what lies outside its profile can also end where the source's stored faces
before it show. When one flat face comes first across the whole region and more of the body lies
behind it, through all would cut too much. The cut then gets the distance to that face, and
SolidCraft's check must find every stored face before the cut. The profile must be separate
closed loops of lines, arcs, and circles.

The history stops at the cut, with the reason, when nothing proves it: other material lies behind
the first face and no face gives the end, To Next can't be built there, or nothing can be compared. A join to the next face without a stored body before it is never written
as through all, because it would add material past that face. Targets older than
SolidCraft 0.69 keep the original geometry at such a cut.

### Profiles from several whole sketches

An extrude or a revolve can take two or more whole sketches as its profile. Dutchman writes
one sweep for each sketch. They share the depth parameters, and the report counts them as the
one source feature that they come from. Their areas are added together, also where one sketch
lies inside another, and the report says so. The last sweep keeps the source name. A new body
becomes one new body that the later sweeps join. A pattern or a mirror of the source feature
repeats all of its sweeps, except when the feature makes a new body: that is not supported
yet.

The sketches must lie in one plane with the same normal, and an extrude needs a blind,
symmetric, or through-all end. A cut can also end at the next face on one side or on both. Each
sketch and each side can then meet a face at a depth of its own. Dutchman writes these cuts as
through all, as in [Cuts to the next face](#cuts-to-the-next-face), and proves them as one step:
it compares the result once, after the last cut. Before that, it replays each cut alone. The
step stops the history when a cut meets no material, when two cuts remove the same material
(one could then open the wall where the other ends), or when it writes more than 32 cuts.

The history also stops there, with the reason, for:

- an intersection, a thin or sheet result, a taper, a join to the next face, or an end at an
  object;
- whole sketches picked together with regions or curves;
- a cut of everything outside a profile, because one cut for each sketch would also remove the
  inside of the others;
- a new body beside earlier bodies when the source does not name it, and any such revolve;
- a later step, other than a pattern or a mirror, that names the whole feature.

A cut or a join can mix sketches with open and closed profiles. The source states one material
side for the whole feature. Dutchman uses it for each open sketch, sweeps a closed sketch inside
its loops, and takes all areas together, also where they overlap or touch; the report says so.
Each open cut gets its own helper region, which must hold the body as it is just before that cut
and is rebuilt when it is too small. If one region fails, the whole feature is refused. The
stored result of the feature, when the file has one, is compared after the last sweep only.
Without one, the cuts must leave a body. Open joins then wait for a later comparison when the
last sweep is a join, and are refused otherwise.

### Holes and open profiles

A hole that ends at the first face it meets gets a fixed depth when the stored cylindrical
walls of the finished body prove it. At every place of the hole, one wall must have the hole's
radius and axis, start at the entry face, and have two complete circular rims. Below a
counterbore or a countersink, the wall must start at the floor of that recess, and the recess
depth is added. The wall can also end on a flat face at a slant to the hole, where its far rim
is one complete ellipse. The depth then reaches the farthest point of that ellipse and a tenth
of the radius past it, where nothing lies. This applies only when no later step changes the
body, because a later cut can make such a face. When the places end at different depths, Dutchman writes one hole for each depth:
the hole of the first place keeps the name, and the others add `(depth 2)`, `(depth 3)`, and so
on. A pattern or a mirror repeats all of them. A place without such a wall, or with a wall that
a later step may have removed or cut, keeps the original geometry, with the reason. So does a
drill point, because the file does not settle whether it reaches past the face. The report says
that the link to the face is not kept, and the replay must match the stored result. When later
steps can change the body, the report also says that the depth assumes none of them shortened
that wall. The sketch that holds a hole's places stays before the hole when the history stops
at a later step.

A hole that drills to both sides of its sketch plane becomes two holes at the same points, one
for each side, for SolidCraft 0.69 and newer. The side that the source states keeps the
counterbore, countersink, or thread; the other side is a plain bore. A pattern or a mirror of
the hole repeats both. SolidCraft picks the side of a hole at sketch points itself, so
Dutchman replays the two holes and turns one when it drilled the wrong side. A counterbore or
countersink that still does not start at the sketch plane stops the history with a reason, and
so does a counterbore, countersink, or thread when no replay shows the side it drills. Both
sides can run through all, or to the next face when the stored cylindrical walls prove where
each side ends; a side without a wall gets no hole. A plain hole of a fixed depth whose
positions the file states at one end is one hole from there. Any other fixed depth to both
sides, an end at a chosen face, and older targets keep the original geometry, with a reason.

A Solid Edge hole that starts away from its sketch starts at the point the file states, for
SolidCraft 0.69 and newer: Dutchman writes one hole for each point and measures its depth from
there. Where a point already lies on a face, the replay shows it and the hole is written as a
plain hole there. Without a replay the history stops at the hole. A hole that ends on a plane
square to its axis gets the depth to that plane, which then no longer follows the plane; a
slanted plane keeps the original geometry. When such a hole also starts on a datum plane, the
depth counts from where its axis meets that datum, also when its stated position lies off it.

A hole at sketch points starts on its sketch plane, also inside the material, and SolidCraft
drills it against the sketch normal there. Where a Solid Edge hole drills along the normal and
no earlier step proves the material side, the replay shows the side and Dutchman flips the hole
where needed; without a replay the history stops at the hole. A Solid Edge hole of fixed depth
to both sides without a counterbore or countersink is one hole from the start the reader states,
with the whole length. A thread on it keeps no stated thread length.

A hole at sketch points that ends at a stated point, on one side or both, reaches that point on
one side only, and SolidCraft refuses it on the other ("the hole's To object is not ahead of the
hole"). Dutchman turns such a hole on the replay and keeps the turn only where SolidCraft then
accepts it. A hole that SolidCraft refuses both ways stops the history with that reason. Without
a replay the hole stays as written.

Planar solid cuts with a stated left or right open profile material side use extensions
and helper boundary lines to close one chain of lines, arcs, and splines. A
profile with separate lines or chains becomes one cut for each of them: every chain cuts
along its own extensions on the stated side, also where the extensions cross, and the cuts
are taken together. An elliptical arc counts as a curve of a chain, under
the proofs of a spline. The stated side belongs to the first listed curve
of a chain, and the curves may be stored in any direction and order. A spline must be clamped and nonperiodic
with equal weights, and its control points must prove that it stays clear of itself, of
every other curve, and of the helper rectangle; an unproven spline is refused. Extension
and boundary lines are helper lines, and the source curves are written unchanged.
Points in the profile sketch, such as hole centers, are ignored.
A line or a spline at a free end runs on straight, along its tangent. An arc runs on along
its circle until it is clear of the box of the body, and straight from there. For a profile
of one arc whose two ends meet on the circle before that, the outline is the whole circle;
when the file stores no result for the step, a part of that circle must lie outside the box
of the measured body. A chain of several curves whose end arc does not get clear of the body
is refused. The body before the cut is always measured on the replay for a profile with an arc
at a free end; an estimate of its size decides nothing. The report cannot compare a wall that follows a circle with a second part of the
body, and says so.

The helper region is rebuilt when the input body grows, with the same containment
check as an outside cut. A cut that runs to both sides checks each half on its own region
and its own input body. An open profile cut, or a cut outside a profile, that ends at the next
face is always written as through all and needs the comparison in
[Cuts to the next face](#cuts-to-the-next-face): a stored body before the
cut proves the first face only over the drawn profile. Where the file stores no result for the step, a cut that names no
target body is refused when several bodies exist before it. Ambiguous chains retain the
original geometry with a reason.

An extension can leave the body and meet a second part of it, such as the other leg of a U.
The file does not say whether the cut stops at the first exit. Dutchman compares the edges of
the replayed bodies before and after the cut: a wall of the cut that begins beyond the first
exit belongs to a second part. Without one, both readings give the same solid, and the report
says nothing. With one, the stored result of the step decides, or the final body when no later
step builds geometry: the cut takes both parts, or ends at the first exit, whichever matches.
When neither exists, or both readings match it, the cut takes both parts and the report names that
assumption. The comparison of the final body still runs. The report also says when the edges
could not be compared, for example for a cut with draft.

When the two straight extensions of one open chain meet, their meeting point can
close the cut. The stated material side selects the enclosed region or its
complement. The rebuilt cut must agree with the stored result of the step. When the
file stores no result there, the meeting point must lie outside the measured body
before the cut. Otherwise the original geometry stays, with a reason.

An open profile join uses no helper rectangle. It closes on the material that earlier rebuilt
extrudes, cuts, flat base sheets, and base contour flanges left. A flat base sheet counts when
it states the side of its sketch that it lies on. The copies that a pattern or mirror made of
these steps count too: a linear pattern that is not symmetric, a full-turn circular pattern, and
a mirror, with no skipped position and at most 64 places. Sheets and copies need SolidCraft 0.69
or newer. Extrudes and cuts have closed profiles of lines,
arcs, and circles, and have no draft and no thin wall. An extrude has a straight fixed depth,
and a cut has a fixed depth or runs through everything. A contour flange's section is its chain
of lines, with the stated thickness on the stated side and a bend at each corner, over the width
of the flange; a flange attached to edges or with arcs in its section is not read, and the
reason says so. A step runs along the join or square to it. Of a step square to the join,
material counts where it fills the join's whole depth, and a cut counts where it reaches any of
that depth. The material is taken in the order of the history at every height of the join, so
the closing edge can lie on walls of several steps, including walls that a later cut made.
When that material does not close the profile, the join
closes inside one of those extrudes as it was made, which must hold the join's whole depth. The
open ends run on along their own direction until they are inside the material, and the closing
edge is straight or on a line parallel to the chord of the profile. The whole closing edge must
be in the material or on its surface, holes excluded. The closed region must lie on the stated
side, except between two parallel lines. When another step can have removed material, the
report says so. A join always needs a comparison with the source, because the region it adds
can also fill a hole or a gap that the profile spans. When the file stores no result for the
step, the step is kept for a later comparison: with the bodies stored after the first later
step that has them, or else with the final body. Joins that share a comparison stay or go
together. When the history stops before both, the replayed bodies before and after the join are
compared with the original body face by face. Every face the join makes or changes must be a
face of the original, on the same plane or cylinder with the same area and edges, and no face
the join removes may remain. A join whose faces a later step changed stays unproven. An open
profile that makes a new body retains the original geometry.

A solid revolve of an open profile with a stated material side cuts or joins the same way,
in the half plane of the axis that holds the profile. The axis bounds the region: an
extension stops there, a profile that ends on the axis closes along it, and a profile that
reaches both sides of the axis is refused. A cut closes against a helper rectangle that holds
the body measured around the axis (its largest radius and axial range), and the replay proves
that size. A region that is too small is rebuilt around the axis from the measured body. An arc
at a free end runs on along its circle until it leaves the measured body or meets the axis, and
a circle that never leaves the body is refused. When the circle stays inside the corners of the
body's box and leaves only a round body, the source's own result has to agree. Extensions that cross each other are refused. A join closes
inside one earlier rebuilt body of revolution about the same axis: a full revolve, or an
extrusion along the axis of circles centered on it. Full and partial turns keep their angle.
A revolve of selected open curves is not supported.

For an open join of an older Solid Edge part, the file can state the box of the body after the
step. With a stored box, a closing counts only when the whole region that the join sweeps lies
in it, and two different closings on single earlier steps that both fit are refused. After the replay, the box around the rebuilt bodies after the step
must be the stored one. A box that matches proves no join: other shapes can fill the same box.
Without these values the rules above are unchanged.

An extrusion that runs to both sides of its sketch and names one vertex reaches
that vertex on one side and goes equally far on the other. It becomes a fixed
length of twice the distance from the profile plane to the point, whichever side
the point is on, and the report says so.

A face pick that states only its plane takes a face of the rebuilt body on that plane. Picks
that match the same faces take one each when there are as many picks as faces; any other count
keeps the original geometry.

A design that stores no state of the body before a step, as a Solid Edge thin wall does, states
each picked planar face by its plane, its outward side and its outline. Dutchman takes the rebuilt
face on that plane that faces that way and has that outline, holes included, so several open faces
on one plane are told apart. Only lines and circles of the outline are compared; a spline or another
curve is left out, and the rest must still leave one face for each pick. A pick that fits more faces
than there are picks like it stops the history with a reason that says so.

Shell face overrides equal to the default thickness use the uniform wall only
after proving every selected face in the feature's input topology. SolidCraft's
shell takes one thickness, so a face with another thickness is written as the
shell at the default thickness followed by an Offset Face of that wall's inner
face by the difference. This maps only where it is the same solid: every face of
the input body is planar with straight edges, the face with its own thickness is
on the outside of the body, the faces beside it are square to it, and the shell
grows to one side. The default thickness is then written as a number, not as a
parameter name, because editing it would also move the walls with their own
thickness. Any other such shell stops the history with a reason, and
`dutchman.history/1` has no description for one. Face and full-round fillet sets receive a named refusal before
edge operands are read; their support faces cannot be inferred from final geometry.

A tapered extrusion of one selected region that states no hole, or of one whole
sketch loop, can map when the source leaves its inner-loop taper policy unstated:
there is no inner loop to taper. Several regions or loops, a region with holes,
and whole-sketch or native picks still need a stated policy. The neutral plane and
travel span must remain supported.

An Inventor extrude can start or end on a stored work plane, or on the plane the
file stores for a face's surface. The stored frame is the geometry and the native
name of its one input is provenance only; an end on a face's surface may instead
pick one proven input face. Method options, post steps, configured values, further
constraints, nonparallel planes, and work point planes still stop the history with
a reason. Replay and geometry verification still apply.

A fixed constraint on a 3D sketch with stored solved geometry is reported
as not supported yet and left out; its solved curve is retained. A fixed operand
without stored solved geometry still stops that sketch. Replay and geometry
verification continue to apply.

A first solid sweep, loft, or revolve recorded as a join with unread input targets
creates a new body only when the shared extrusion timeline proof rules out every
earlier possible body producer and every stored input body. Earlier shape,
unread, or imported steps, stored bodies, cuts, intersects, and stated picks keep
their existing handling. Section and path support and replay verification still apply.

Cylindrical sketch-profile coils accept an explicitly stated zero taper angle,
including a parameter resolved to zero. The report records the parameter binding;
later changes to that taper parameter do not carry over. Non-zero taper, unread
angles and growth taper remain unsupported.

Flat spirals that state pitch and turns map to an editable equation-curve sweep on
SolidCraft 0.69 and newer. Pitch and turns retain their feature parameter bindings. The
section must lie in a plane through the axis and be drawn with lines, arcs, and circles.
Refused: touching turns, sections that reach the axis, a spiral that shrinks toward its
axis, and one that needs more than the 500 points a SolidCraft spline takes to stay within
0.01 mm. The point count is fixed when the file is written, so a large later increase of
turns or pitch loosens the curve. The sweep keeps its section normal to the path rather than
radial. Geometry verification uses the existing tolerances; without source geometry, the
estimated wall thickness error must fit the existing length tolerance.

Inventor's flat start and end options must be off and its flat and transition angles zero;
options of other namespaces stay unread. A join with unread input targets joins the one body
that a stored input state holds, and lists it when the design holds more bodies. It can make a
new body only when its scope has no earlier possible body-producing step and no stored input
state holds a body. Earlier unread steps or imported bodies keep the refusal, as do cut and
intersect with unread targets. Replay and geometry verification still apply.

An unread hole target in a multibody input can map when the hole's own stored input
and output states prove exactly one changed body and preserve every body identity.
The hole names only that earlier body on targets supporting scoped bodies (SolidCraft
0.44 or newer). Missing, duplicated, or non-current states, unchanged bodies, several changed bodies, and bodies
appearing or vanishing retain the original geometry with a named reason. Stored
evaluation bases are storage dependencies, not the hole's input state.

Inventor feature-scoped sketch-generated blend picks use the same producer,
sketch-entity, and role proof as the released generated-edge representation.
Projection retains that representation for replay; a native name alone without
that resolved form does not establish an edge.

Native picks from any design reader first pass through the shared input-state
resolver. Every resolved edge, face, or body must belong to the consuming
feature's own input state. Witnesses must match unique input geometry; a body
witness also needs a unique recorded owner. When a pick states both, the witness
must describe the resolved member: an edge by its ends, interior point, and curve,
a plane by its position and direction from any origin and side. A resolved name
from another state counts for nothing, and the witness alone must then match one
input member. The pick is refused as a conflict only when both were compared and
differ. If the input state lacks the geometry to compare them, or the pick names
something else, such as a sketch point, it stays as it was for its reader. Unresolved resolutions, qualified
picks, missing members, and ambiguous matches retain their refusal. Missing input
topology retains operation types and dimensions for the history mapper to report.

A fillet or chamfer with no stored input state is found by its edge witnesses on
the rebuilt body. A spline witness takes a rebuilt edge only when the edge has
the spline's two ends, its halfway point and its length. On SolidCraft 0.69 and newer the
halfway point and the length may differ by 0.001 mm, because a source stores the edge where
two curved faces meet as a spline near it; the ends may not, and two edges that fit are
refused. A closed spline witness is not supported yet. A straight witness that the rebuilt body holds in several
edges takes all of them only when they cover it exactly on one body, with no gap,
overlap or run past its ends.

Extrude and revolve joins, cuts, and intersections can name a strict subset of their
input bodies on SolidCraft 0.69 and newer. Each selected body must resolve through the
shared input-state proof to an earlier named replay body. A state that holds bodies by
the ids earlier features output them under is matched by id. Missing or ambiguous input
states and unresolved body names stop the history with a reason; older targets keep
the original geometry. Selecting the complete input set keeps the previous mapping.

Inventor splits by one earlier coincident datum plane retain stated kept pieces.
All keeps both pieces; a literal side flag keeps the normal side when false and
its opposite when true (CADIR's oriented-side convention). The known Inventor
Boolean must complement a stated side; either Boolean is accepted for all pieces.
Contradicting controls, unread tools, and unproven body targets stop history.
Replay and geometry verification still decide whether the rebuilt history stays.
A stated all-pieces form must request separate bodies; grouped regions and face
forms remain not supported yet.

Inventor attached-plate and attached-bend native options are accepted only when
they exactly repeat their typed operands. Attachment-edge comparisons include
selection order, native provenance, and witnesses, as the source states them. A
bend's attachment label must match its single native attachment label; its
paired-plate, relief dimensions, and transition radius must match their
corresponding typed fields. Missing typed counterparts and differing options
stop history with the option's name. This check does not establish edge identity
or bend equivalence: all existing input edge, construction, target-version,
replay, and geometry checks still apply. A native attachment pick is taken only
when its identity and witness agree with one edge of the feature's input state.
Native `inventor:SheetMetalCorner` operations remain unsupported.

## Loft sections that name only their sketch

A loft section that names a sketch through an opaque native pick can use the same complete
geometry proof as an extrude profile when exactly one closed region is possible. The pick
stays a sketch section even when a body face shares its plane, unless the source itself
states the selected face. Multiple possible regions,
open or unread curves, text, and regions with holes remain unsupported for these picks;
the refusal explains the missing proof. Loft holes and Boolean targets keep their existing
restrictions.

Where the sketch alone leaves several regions, two things can still settle which one is meant. The
pick can state the lines and circles around its region: Dutchman takes the one closed region whose
whole boundary, holes included, runs along them within 0.0001 mm and uses each of them. Or the
stored model right after the loft shows its flat end face in the sketch's plane (see
[fusion.md](fusion.md)). When several regions fit, or none does, the section is refused and the
report gives the number of regions where it can be counted.
