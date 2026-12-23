# FreeCAD documents (`.FCStd`)

FreeCAD documents convert through cadmpeg's `fcstd` codec. Checked in SolidCraft, all 19
of the test documents (pads, pockets, revolves, holes, fillets, chamfers, shells, and a
three-part assembly) come out at FreeCAD's volume. Before 0.1.5 FreeCAD documents converted
in the nightly builds only: cadmpeg 0.6.3 stored some faces as replicas of curves, kept each
feature's intermediate shape as a body of its own and could turn revolved faces inwards.

Faces with internal or external edge uses retain those edges as shell wire geometry.
Their actual boundary edges still determine shell closure; native face associations that
cannot be carried are reported.

When a feature blocks SolidCraft history conversion, earlier editable features and resolved
sketches are kept live in the part's own timeline, followed by a **Remove** feature that takes away the bodies they make and one **Import** named "Rest of the design" that holds the source's final shape. The visible result is exactly the original shape, with one body per source body. Roll the timeline marker back before **Remove** to see and edit the body the converted features build; to keep modeling from them, delete or suppress the last two features. SolidCraft needs the CLI to name the bodies the features make; without it the kept features stay in a hidden **Editable history (partial)** component beside the visible Import, as before. The report names the blocker and counts retained source features;
`mode: partial_history` and verification `partial` distinguish this from full verified
history. The reason says whether retained features replayed or remain unverified. Later
sketches with unresolved planes or external geometry are reported and left out. A sketch
that fails replay is retried without constraints, with the loss reported. If there is
no body-building prefix, resolved sketches remain hidden beside the imported shape for
reference. A measured shape mismatch removes unconfirmed body-building features from the
written design. The imported final shape remains visible, and the report names
the failed check and its measured difference. Earlier source imports and independent
sketches remain available; a successfully replayed body cannot stay merely because
its features run without errors. SolidCraft's numerical eval includes hidden bodies
as well as the visible final shape.

## Incomplete inputs

A `.FCStd` document needs a readable ZIP container and a `Document.xml` member.
If either cannot be read, the message names it and asks you to open the original
in FreeCAD and save a new `.FCStd` copy.

## What converts

The pinned reader lists child occurrences on their product definitions. Dutchman
walks that structure for component catalogs and linked-part selection, including
shared definitions inserted more than once. The document root remains separate
from its placed parts. Hidden-body filtering checks each insertion: a shown
instance keeps shared geometry even when another instance is under a hidden
container.

- **Geometry**, written as a SolidCraft import and checked in SolidCraft like any other.
  Only the bodies FreeCAD shows convert: a body cadmpeg marks hidden (`visible: false`, as it
  marks the shape of each step inside a PartDesign Body) is left out, with the geometry only
  it uses, and the report says how many were (`Info`). A curve or surface the shown bodies use
  keeps its construction, such as the full ellipse a trimmed elliptical edge is cut from, even
  when that construction is stored with a hidden step. A document that hides every body
  converts all of them, as stored.
- **Components**, when cadmpeg says which bodies each owns, as for a Fusion design.
  External `App::Link` references to Bodies and Parts in other `.FCStd` documents convert
  as geometry in component occurrences at their stored placements, including assemblies with
  no geometry in the assembly document itself. Link arrays place each element once.
  Dutchman looks for the referenced file beside the assembly first, then uses the shared
  [project and search folders](inventor.md#finding-the-part-files) (`--project`, `--search`).
  A missing or unreadable linked file is left out and reported by name; the other components
  still convert. Cyclic links are left out and reported, with nesting limited to 32 levels.
  Links that name only a document identifier, or select subelements, are not supported yet.
  A PartDesign Body that an Assembly container links from its own document converts once, in
  the link's component at the link's placement, with its own history (sketches, pads, pockets,
  revolutions) mapped and checked like a standalone Body's. The document's original Body,
  which a visible, unsuppressed Assembly link places (also through a link to a link), is not
  placed again; a Body no such link places, or that a Part container places, stays placed as
  stored. The report says how many original Bodies were folded into their links. When a
  feature of a Body cannot be told from another Body's (a Boolean or a sketch used by two
  Bodies), the report names it as a warning and that Body stays as stored, without its
  history. Sketches and datums no feature uses are named in the report too.
- **Grounded joints** hold their part fixed to the design where it is stored, as a rigid
  joint to the design; the assembly's revolute and slider joints keep their motion.
  Grounding recorded on an occurrence's CADIR v11 design state uses that same mapping.
  Assembly-workbench joints use the same mapping as Fusion joints when cadmpeg resolves
  their operands and frames. Joints that cannot be carried are reported; the parts keep
  their stored placements.
- **Feature history**, when every feature maps: sketches, pads, simple, counterbored and
  countersunk holes, constant-radius fillets, equal-distance chamfers, and revolutions,
  replayed and checked in SolidCraft like a Fusion history. One-sided partial solid
  revolutions keep their sweep side, including `Reversed`, which cadmpeg folds into the
  axis direction, when the selected profile bounds prove one side of the axis (see
  [revolve coverage](guide.md)). Through-all holes omit their inactive drill point on every
  supported target. Blind and to-face entry recesses keep their point on SolidCraft 0.22.1
  and newer. Bounded entry recesses with drill points on older targets and unproven
  revolution sweep sides stop the history; the original geometry stays visible, and the
  report names the first blocker.
  A Thickness in Skin mode with the Intersection join and Intersection off becomes a shell.
  The Pipe and RectoVerso modes, the Arc join, and Intersection on stop the history.
  `AllowMultiFace` on a pipe changes nothing when its profile is one face; with a profile
  that is not proved to be one face, the pipe stops the history.

Hidden container visibility takes precedence over a child's own shown flag, including
nested Parts, groups, and PartDesign Bodies. A body hidden only by its source container can still supply a separately shown occurrence.

Unused binders and datum helpers do not block feature history. They are reported as
`not_needed`, with an Info note: `helper not converted: nothing uses it`. Suppressed later
features do not count as consumers. A used datum point or coordinate system needs no
separate feature when the dependent sketch carries its resolved plane or a pattern carries
resolved axes. Resolved datum constructions can carry earlier helpers in the same way.
Other uses keep the history flattened with a specific placement reason.
A binder over a datum plane can likewise be carried in its attached sketches: a
`ShapeBinder` with Trace Support off, or a `SubShapeBinder` that is synchronized (or does not
say) with Relative on, Fuse off, no offset, copy on change disabled, and no placement of its
own. Other binders used by a later feature remain blockers, including a binder of a solid's
face and a binder used as a profile; the report says
`a binder used by a later feature is not mapped yet`.

A second Body keeps its editable history when it is not moved and holds only sketches, such
binders, and one Pad or other extrusion that starts it. Any other second Body keeps its original
geometry, and the history of the first Body is kept as a partial history.

A Body that starts with a copy of another object's shape (a base feature, as made from another
Body, a part's stored solid, or a pattern) keeps its later steps. The copy comes over as an
imported solid: the shape the document stores for that step, with its placement, not a live
link to the source, and the report names the source. Copies of copies and several copies of
one object each take their own stored shape. When later steps follow and the document keeps no
single solid for the copy as it was before them, the step is refused and the original geometry
stays. A copy does not lift the limit on separate Body timelines of one
part: beyond the first, only a second Body as described above has its history rebuilt.

MultiTransforms containing resolved mirrors require a target of SolidCraft 0.25 patch 1 or newer
when a stage patterns or mirrors an earlier stage. Older targets report
`needs SolidCraft 0.25 patch 1 or newer` and keep the original geometry. Single-stage mirrors
and patterns still map on every supported target. These MultiTransforms keep their stage
order as a chain of SolidCraft
mirror and pattern features. Each stage repeats the complete instance set from the previous
stage. Full-turn polar patterns with a repeated seed endpoint keep every distinct location
once. Replay checks body count, volume, and area against the stored original; a chain that
cannot reproduce it falls back to geometry with the replay reason. Unresolved mirror planes,
body-seeded composite mirrors, and progressively scaled stages remain unsupported.
An attempted replay that cannot finish also keeps the original geometry for these chains;
with verification off or no usable CLI, history remains unverified.

Some polar patterns referring to the document's Z axis currently receive another axis or
an incorrect endpoint from the decoder. These do not have verified editable history yet.
Replay differences and unfinished replay checks of repeated full-turn endpoints fall back
to geometry, as reported. With verification off or no usable CLI, history remains unverified.
The endpoint mapping does not repair a misdecoded axis or instance set.

Whole-sketch hole placements exclude construction geometry, including reference origin
points. Explicit entity selections can still use construction points or circle centers.

Native edge picks saved by FreeCAD 1.1.4 can use their resolved design edge when a
single stored dependency evaluation contains that exact edge. Dutchman still checks
the sampled geometry against the rebuilt body; missing or ambiguous matches keep
the final imported shape and explain which binding could not be established.

Dutchman 0.5.0 to 0.6.0 keep only the shape of FreeCAD fillets and chamfers. They aren't
editable there. The report names each one.

Fillets and chamfers need resolved named edges of their base feature's stored shape,
before the blend. FreeCAD 1.1.4 native picks without a stored name or witness also
bind when their resolved edge identifies exactly one stored input edge.
Dutchman preserves those edges when it removes the hidden intermediate shapes. It accepts
straight edges and open circular arcs only when their midpoint identifies exactly one edge
on SolidCraft's replay at that step, with matching ends and length. An ambiguous pick, a
missing base shape or another unsupported curve stops the editable prefix, with the
reason reported. A picked face stands for its boundary edges, and `UseAllEdges` for every
edge of the base shape. A seam, and an edge where planes or cylinders run on tangentially,
is passed over, as there is nothing to blend. Each remaining edge needs the same proof. A
face or base shape with an edge whose geometry isn't stored is refused, and so is
`UseAllEdges` when the input holds several solid bodies or the base isn't the step just
before. When targeting SolidCraft 0.44.1 or newer, a closed circular rim
also maps if its seam, opposite midpoint, and tangent describe a circle, and rebuilt arc
pieces cover that circle exactly once on one body. The proof compares plane, radius, and
angular coverage rather than seam endpoints, then picks each rebuilt piece. An additional
SolidCraft edge measurement must confirm its circular carrier and plane, with an analytic
length; the seam and opposite midpoint cannot determine that plane alone. Closed splines
that do not satisfy this circular proof remain unsupported. Older targets retain the
original geometry with the reason that closed input circles need SolidCraft 0.44 patch 1
or newer. This requires a SolidCraft CLI to replay the history; `--no-verify` cannot
prove blend edges. Final-body edge numbers are never substituted for base-feature edges.

Sweep paths selected as connected open chains of topological edges map for SolidCraft 0.44 and newer
when every edge belongs to one earlier stored dependency result. A wire owned by an
earlier sketch resolves to that sketch only when every selected edge matches an entire
mapped curve, including an arc's midpoint, tangent, and length. Other paths must match
the input geometry on replay, in source order on one rebuilt body. Topological
guide rails, closed paths without a proven start and traversal direction, paths without
an earlier stored result, and unsupported curves remain named
blockers. Older targets keep the original geometry with a version reason.

A history using these edge paths stays hidden beside the
original unless the full comparison succeeds. This also applies when checking is off
or the original cannot be measured soundly. The original position and shape remain
visible, and the report explains the unverified check. Other histories keep their
existing verification behavior.

FreeCAD signed horizontal and vertical sketch distances convert to positive dimension
magnitudes at their solved positions. Their signed parameters and expressions remain
available; a dependent magnitude parameter drives each negative distance in SolidCraft.
Unnamed positional sketch parameters keep stable one-based `ConstraintN` labels, so
expressions and signed-distance bindings remain editable.

## Spreadsheet parameters and expressions

Numeric spreadsheet cells become editable SolidCraft parameters. Aliases keep their names;
unaliased cells include their sheet name, with punctuation replaced by underscores
(`Sheet.A1` becomes `Sheet_A1`). Formula cells can remain live without a saved evaluated
value. Text and empty cells are omitted silently. An unused numeric cell is retained with
an `Info` note; the spreadsheet grid and formatting are not reproduced.

Expressions such as `Parameters.plate_w / 2` bind to the parameter owned by the named
object, including cell addresses and aliases. Renamed parameters remain linked through
formulas. Length units such as `mm` and `in`, angles in `deg`, arithmetic, `pi`, and supported
functions such as `min`, `max`, `abs`, `sqrt`, and degree-based trigonometry remain live.
Unsupported functions, conditionals (`? :`), unresolved or ambiguous references, and cycles
use the saved scalar value when available, with a specific reason. A formula with neither
a supported expression nor a scalar value is dropped with that reason.

Only bindings supplied by the decoder can be restored. Named sketch constraint bindings
saved as `.Constraints.width` are not projected by the current decoder; their dimensions
retain their evaluated values. Non-sketch feature dimensions such as pad depth are fixed
scalars in the current neutral model, without parameter links to their geometry inputs;
a live formula in the parameter table alone cannot drive those dimensions. Object-label
references also need an unambiguous decoded label identity. A verified initial volume checks the saved shape; it does not prove that
all source dependencies remain editable. Check the resulting geometry after editing a
parameter. A flattened design retains only parameters needed by its reference sketches.

Constant-radius AdditiveHelix and SubtractiveHelix features keep their sketch profile,
axis, pitch/height/turn law, handedness, reversed direction, and join/cut operation as
sketch-profile coils when the target is SolidCraft 0.25 patch 1 or newer. Choose a target with
`--solidcraft-version x.y.z` on `convert`, `convert-all`, or `watch` (at least 0.18.2).
The default is the found CLI's version, even with `--no-verify`, else the default (currently 0.69). The rolling 14-day window is currently
0.61–0.70. Targets before 0.25 patch 1 block the helix with
`needs SolidCraft 0.25 patch 1 or newer` and the target version, preserving the original
geometry. Resolved feature parameter
bindings drive the coil dimensions; dimensions without bindings keep their values.
Spreadsheet parameters follow the usual expression/value fallback. Conical helices are not
supported yet: SolidCraft's sketch-profile coil has no cone angle or radial growth. Flat
spirals map to sweeps on SolidCraft 0.69 or newer; see [history.md](history.md). Replay verification still applies, including fallback when a profile or
Boolean operation cannot rebuild.

## Periodic sketch B-splines

Uniform periodic (closed) sketch B-splines map exactly when CADIR supplies the full knot
vector and its corresponding poles. Dutchman inserts endpoint knots to clamp the active
parameter interval without changing the curve, and shares the seam point in SolidCraft.
Equal-weight rational splines map the same way. Clamped splines with nonuniform spacing
or repeated interior knots become chains of exact spline pieces, up to 200 pieces, with
shared endpoints. Uniform splines stay one spline. Unequal weights remain unsupported
because SolidCraft control splines have no weights.

The CC0 FreeCAD 1.1.4 recipe fixtures N04a and N04b currently stop before this mapping:
cadmpeg's sketch reader passes FreeCAD's compact periodic knots and poles directly to CADIR,
which requires a full knot vector. Native periodic sketch decoding needs normalization in
cadmpeg; Dutchman does not decode or repair native spline data. Synthetic CADIR tests cover
the mapping and a closed-profile extrusion in SolidCraft independently of that reader gap.

## Building with FreeCAD

FreeCAD support is the `freecad` cargo feature of `dutchman` and `dutchman-gui`, on by
default. Converting a `.FCStd` input in a build without it exits with code 1 and says:

> FreeCAD documents need a build with FreeCAD support (the `freecad` feature);
> Dutchman's release builds convert them: https://dutchmancad.xyz/download

This message appears on stderr, or in `error.message` with `--json`. Download a release
build from that link to convert FreeCAD documents. To build without FreeCAD support:

```sh
cargo build --release -p dutchman -p dutchman-gui --no-default-features
```

## Testing without FreeCAD

The FreeCAD fixtures in `crates/dutchman-core/tests/fixtures/` are cadmpeg's corpus
documents, authored in FreeCAD 1.1.1 by the cadmpeg project and dedicated to the public domain
(CC0-1.0). See that folder's README for where each came from.

## Writing rebuild macros

`--to freecad` writes a `.FCMacro` independently of `.FCStd` input support.
`--to fcstd` runs FreeCAD to save and verify a native document; `--to freecad --verify`
checks a macro without saving a native document. See
[FreeCAD output](#freecad-output-experimental) for coverage, fallback, and execution.

The writer is Rust and emits calls to FreeCAD as an outside Python program. It does not
link or vendor FreeCAD. Its interface references are the public
[Sketcher scripting](https://wiki.freecad.org/Sketcher_scripting),
[Part scripting](https://wiki.freecad.org/Part_scripting),
[Pad](https://wiki.freecad.org/PartDesign_Pad),
[Revolution](https://wiki.freecad.org/PartDesign_Revolution),
[Additive helix](https://wiki.freecad.org/PartDesign_AdditiveHelix),
[Linear pattern](https://wiki.freecad.org/PartDesign_LinearPattern),
[Group](https://wiki.freecad.org/Std_Group) documentation, and the
[public API reference](https://freecad.github.io/API/). No FreeCAD implementation source is
needed to generate or test the macro text.

Partial rebuilds retain the longest mapped prefix and every mapped sketch in a hidden
**Rebuilt history (partial)** group. When that prefix differs from the final body, the
embedded STEP is the visible result and the report says `rebuilt N of M features; kept
as reference`. Only the final shape participates in verification; reference features do
not add bodies or volumes. This output remains experimental; it is verified only when FreeCAD runs it headlessly
(`--to fcstd` or `--verify`).

The synthetic macro regression tests can also run in a prebuilt FreeCAD command-line
binary when `FREECAD_CMD` names that executable, including a final-volume check beside a
hidden partial rebuild.

Assembly output also follows the public [Assembly workbench](https://wiki.freecad.org/Assembly_Workbench),
[joint properties](https://wiki.freecad.org/Assembly_CreateJointFixed), and
[grounding properties](https://wiki.freecad.org/Assembly_ToggleGrounded) documentation.
The Assembly object, the `JointObject.Joint`, and `JointObject.GroundedJoint` constructors, and
`solve()` were exercised through the installed FreeCAD 1.1.4 runtime on synthetic parts.
Only runtime calls, properties, and signatures were inspected; no FreeCAD source was read.
The unit tests include joint data assertions and a hinge golden. Set `FREECAD_CMD` to a
FreeCAD command-line executable (or a wrapper accepting `-c CODE`) to run the synthetic
macro checks for every mapped joint family, including hinge and slider motion about their
own axes, a sub-assembly solved inside its assembly, grounding, limit clamping, and volume
preservation. Joint coverage and specific fallback cases are listed in the guide.

Headless measurement and saving use the public [topological data scripting](https://wiki.freecad.org/Topological_data_scripting)
and [FreeCAD scripting basics](https://wiki.freecad.org/FreeCAD_Scripting_Basics) APIs:
`Shape.Solids`, `Volume`, `BoundBox`, document `recompute()` and `saveAs()`.

## TechDraw pages in the SolidCraft design

Converting a document with TechDraw pages to `.sc` also writes its pages into the design as a
SolidCraft drawing (SolidCraft 0.47 or newer): each page becomes a sheet with its paper size,
and each view is drawn from the converted model with its direction, scale, and place. A view
that is not in a projection group keeps its rotation on the page: it is written turned by the
same angle.

A projection group's views keep their links. The group's front view becomes a base view and
every other view of the group is projected from it, on the side the page shows it, with the
drawing set to the group's first- or third-angle projection. A projected view takes its parent's
scale unless it has one of its own, which is set on it. A view lined up with the front view stays
lined up; one placed elsewhere keeps its place. Moving or rescaling the front view in SolidCraft
then carries its projected views with it.

A group view is written as a base view of its own, keeping its direction, place, and scale,
with an Info note `drawing.view.written_as_base` saying why, when:

- it does not look at the model from the left, right, top, or bottom of the front view, or is
  turned on the paper from the way the front view projects it,
- it is not on the side of the front view that the projection angle puts it, or neither the
  page nor the views' places say which angle the group uses,
- the page has groups in both angles, and this group uses the one not set on the drawing (a
  SolidCraft drawing takes one angle),
- its front view was not written, or SolidCraft would not project it.

A rotated group view is projected without its rotation, with `drawing.view.rotation_dropped`.

A view drawn in perspective (`Perspective` on) is written orthographic from the same direction,
with `drawing.view.perspective_dropped`: SolidCraft drawing views have no perspective.

A free text annotation (`DrawViewAnnotation`) is written as a note on its sheet, centered on
its place on the page, one line per line of its `Text`. Its text size becomes the note's
capital letter height (0.7 of the text size, kept between 0.5 and 100 millimeters); its font,
color, line spacing, and style are not carried, and SolidCraft's drawing font is used, which
one Info `drawing.note.style_not_carried` says. A rotated note is written level, with
`drawing.note.rotation_dropped`. A note whose text or place was not read, that has no text,
or that is longer than 10000 characters is left out with `drawing.note.not_written`, and a
note SolidCraft refuses is left out with `drawing.write.refused`; the other notes are still
written.

Dimensions and the other annotations are still omitted from SolidCraft drawings. Each omitted
object has its own loss entry: dimensions distinguish missing semantic records, missing
model references, ambiguous records, and references whose mapping to saved SolidCraft geometry
names is not supported yet. A measurement or paper anchor alone is insufficient for an
associative dimension. Rich text annotations, balloons, manufacturing symbols, images and
leaders identify the unsupported content separately with `drawing.annotation.unsupported`.

## TechDraw to DXF

```
dutchman convert part.FCStd --to dxf
dutchman convert part.FCStd --to dxf --page Page -o front.dxf --json
dutchman convert part.FCStd --to dxf -o existing-directory
```

One ASCII DXF R2000 (`AC1015`) is written per page with `$INSUNITS=4` (mm) and
metric measurement. Names are `part-<object name>.dxf`, in source page order;
`--page` uses the source object name, not its displayed label. Names are limited
to 100 ASCII letters, digits, underscores, and hyphens; other characters become
underscores and collisions get numeric suffixes, also on case-insensitive systems.
A selected page with an explicit file path uses that exact path. An unselected
file path supplies a base: `-o drawing.dxf` writes `drawing-Page.dxf`, etc.
An output directory must already exist. An existing page file is never replaced:
the page takes the next free name (`part-Page (2).dxf`) unless `--replace` is set. All pages are encoded and
existing outputs checked before publication; an I/O failure while publishing
multiple files can leave earlier pages written. A document without a TechDraw
page returns a clear error. Pages without a 3D body can be exported.

| Source IR | DXF and report |
|---|---|
| Page sheet | Millimeter page limits; page coordinates are written at 1:1. |
| Page, projection group, and clip listings, and template links | Determine page membership and place each view and annotation through the listings it sits in. |
| View curves | Exact lines, circles, and arcs, scaled and rotated about the view origin; polylines are written as polylines, ellipses as sampled polylines, and non-periodic NURBS curves as splines. Each view has a layer; hidden curves use a HIDDEN line type, and center lines use CENTER. Cosmetic curves have separate layers. |
| Dimension measurement, kind, replacement text, tolerances, and reference anchors | Labels on DIMENSIONS, with verified measurements in mm or degrees. Linear and radial anchor pairs generate conventional lines and open arrows; these are not the saved source layout. Angular dimensions and missing anchors keep text only, with a loss; dimensions are not associative DXF DIMENSION entities. |
| Template primitives and resolved text | FRAME geometry and TITLE_BLOCK text, directly in page coordinates. Unpositioned editable fields are reported. |
| Annotation text, position, and text style | One TEXT or MTEXT entity per nonempty line on ANNOTATIONS; blank line spacing is preserved. Neutral physical height is kept, with 2.5 mm as fallback and line spacing at 1.4 times height. Font family, alignment, and rich styling are reported as losses. |
| Drawing visibility, with agreed `ViewPresentation.visible` as fallback | Hidden objects are left out with Info notes; conflicting flags are Degraded; page UI visibility does not filter selected pages. Curve display visibility is separate from its hidden-line class. |
| Unsupported objects, resources, parameters, and relationships | Specific losses; unassigned drawing objects are reported at conversion level when exporting every page. |

The encoder supports LINE, ARC, CIRCLE, LWPOLYLINE, exact polynomial/rational
SPLINE (degree 1–10 with explicit knots/control points/weights), and TEXT/MTEXT.
Unicode text is ASCII escaped. No model projection or native/SVG parsing is done
in Dutchman. View edges absent from the neutral model, unsupported text styling,
and dimension decoration that cannot be carried are reported explicitly.
Layer entity counts and losses appear in `pages` in the JSON report; decode
losses remain at conversion level. Declared layers can be empty.

The CC0 fixtures include the original synthetic pages made with
`crates/dutchman-core/tests/fixtures/techdraw.py` and cadmpeg's documented
TechDraw corpus. Tests read committed files and require neither FreeCAD nor a
Python DXF reader. No CAD implementation source is used for drawing mapping.

## FreeCAD output (experimental)

**Experimental.** The macro, its options and what it rebuilds may change between releases,
including the headless verification result. Keep the original design for comparison.

Write a self-contained FreeCAD rebuild macro instead of a SolidCraft design:

```sh
dutchman convert in.f3d --to freecad -o out.FCMacro
```

The positional output path still works. `convert-all --to freecad --out-dir DIR` writes
`.FCMacro` files; the desktop app's **Output format** choice offers **FreeCAD macro** too.
This output works independently of the `freecad` feature used to read `.FCStd` inputs.

The macro makes a Body for each placed part, preserving nested assembly placements. It
uses Dutchman's existing history mapping and timeline order to rebuild planar sketches
(lines, circles, arcs, ellipses, and supported B-splines), constraints, pads, and pockets,
revolves, unguided lofts, sweeps along a planar sketch, helices, simple holes, linear and
circular feature patterns, spheres, tori, and coils. Numeric feature values are retained; a dimension
driven by a parameter is built with that parameter's solved value. A parameter object keeps
evaluated scalar values and source expressions as text; source expressions are never executed. Coils are rebuilt with Part geometry and stored as a feature, with
numeric properties; editing those properties does not recompute the coil.

A helix along a sketched profile becomes FreeCAD's own additive or subtractive helix, with the
history's pitch, turns, handedness, and axis; a stated height is turned into turns or pitch.
The sketch gives the radius and the start angle, because the profile starts where it is drawn.
A tapered or spiral helix, or one whose pitch, turns, handedness, or axis isn't resolved, is
left out and named in the report.

When a later feature cannot be rebuilt, the macro keeps the longest mapped prefix and
all mapped sketches in a hidden group named **Rebuilt history (partial)**. The embedded
STEP remains the visible final shape when the prefix differs; reference features are not
included in the final shape's measurements. The report says `rebuilt N of M features;
kept as reference` (sketches count as features; suppressed and organizational features do
not). Later body-building features are blocked, with their reasons; later mapped sketches
remain hidden references. Partial histories are still experimental and unverified.

A one-sided partial revolve keeps the side SolidCraft turns it to: FreeCAD follows the
right-hand rule about the axis, so the macro's axis points whichever way makes a positive angle
start toward the sketch normal.

A part that ends as several bodies is rebuilt as one Body per body: a new-body feature opens a
Body, a pattern goes to the body holding its features, a cut or hole to every body it removes
material from, and any other feature to the first body it joins without leaving a separate solid.
A feature that makes several bodies at once, or that fits no body, keeps the part as STEP.

A part whose history cannot be rebuilt is kept as an embedded STEP solid or surface in a
Body. Examples include:

- Source selections that aren't resolved, profiles picked by a point inside them, and sketches
  with text, conic curves, or a constraint the macro doesn't draw.
- Intersect operations, and combines across bodies.
- Extrudes with a thin wall, tapered pockets, extrudes from or to a point or face that the
  source does not resolve, and counterbored, countersunk, or face-ended holes.
- Sweeps along body edges or a 3D sketch; fixed-orientation, guided, twisted, scaled, or
  binormal sweeps and lofts; lofts ending at a point; coils about an axis other than Z; and
  hollow coils beside other bodies.
- Patterns of bodies, along a path, in two directions, or centered on their original.

A hole's thread label and the curves of a 3D sketch are left out of a part that is otherwise
rebuilt, with a note. The report gives one result per source feature, including the reason
each feature was not rebuilt. `--import-only` keeps every part as STEP and leaves out joints.
Assemblies retain placements and rebuild supported joints as described below.
A tapered pad keeps its profile at the drawn size on the sketch plane, so it rebuilds
with its taper angle where the target SolidCraft release can write it.
Pattern counts are limited to 10,000. Solid lines drawn corner to
corner across a profile taken whole (a center rectangle's diagonals, when the source does
not mark them construction) are left out of the padded profile, which is the same region.
Geometry whose STEP uses replicated trimming curves (`CURVE_REPLICA`) is refused, because
FreeCAD 1.1's STEP reader crashes on it.

Assembly workbench joints are experimental and exercised with FreeCAD 1.1.4. The fixed,
revolute, and slider joints the SolidCraft output writes are written to FreeCAD too, with the
same resolved parts, connector frames, frame sense, angles, and limits, through
sub-assemblies as well. Between parts placed directly in the assembly, cylindrical, ball,
distance, parallel, perpendicular, and angle joints are also written; axis coincidence uses
a cylindrical joint, and an insert uses a revolute joint with its plane offset. Joint lookup
between directly placed parts follows the file definition's child order and prototype storage in CADIR,
independently of the occurrence arena's record order. Their
attachment offsets are kept, angular limits use degrees and linear limits millimeters, and
either bound may be enabled alone. FreeCAD's static solve preserves free coordinates; limit
properties are kept for the workbench rather than used to drive a pose during conversion.
For a single revolute joint with one of its parts grounded, the macro also provides
`drive_joint_angle(assembly, joint, degrees)`, which clamps the requested angle to the
stored bounds and solves the other part's new pose. Use the workbench's simulation tools
for chains and loops.

A sub-assembly whose parts are joined gets its own Assembly, solved before the one that
holds it; FreeCAD moves a sub-assembly as one body in its parent, so a moving joint from a
part outside it to a part inside it turns the whole sub-assembly, with a note. Explicit
grounding is retained. In each assembly, a joint chain nothing grounds gets one inferred
grounded part (the second side of its first joint, as in the SolidCraft output), named in
the report. Suppressed joints remain suppressed. External CADIR operands, subelement
operands, joints between a sub-assembly and a part inside it, suppressed grounding, limits
on fixed joints, driving parameter expressions, rack/pinion, screw, gear, and belt
couplings, plane coincidence, point-on-axis, tangent, and native joint families get
specific report notes. Their stored placements are kept.

The macro checks the solver result and every part's stored pose. If the Assembly API is
unavailable, solving fails, or a part moves during reconstruction, it removes the new
joints and puts each part back where it was placed, as the macro does without joints.
FreeCAD's report view gives the reason. Conversion reports remain unverified until the
macro runs.

Open the macro in FreeCAD with **Macro > Macros… > Execute**, or run:

```sh
freecadcmd out.FCMacro
```

The macro creates a new document. Save it as `.FCStd` from FreeCAD, or have Dutchman
run FreeCAD headlessly and write the document directly:

```sh
dutchman convert in.f3d --to fcstd -o out.FCStd
dutchman convert in.f3d --to freecad --verify -o out.FCMacro
```

`--to fcstd` always checks the result. `--to freecad --verify` checks the macro without
saving a native document; the macro remains self-contained. Both compare each part's
resulting solids with its embedded source STEP: solid count, volume (relative tolerance
0.01%, the same as SolidCraft), and bounding-box coordinates (0.01% of the part's span,
with a 1 mm minimum scale). Assemblies are compared in each part's local coordinates.
The report says `verified` when every part matches, or `differs` and identifies the part.
A runtime rebuild failure restores embedded STEP and reports the specific reason as a
loss and a `differs` result, even when the restored solid matches. Sheets, wires, and other
parts without solids are reported as not checked rather than verified.

Without running FreeCAD, the macro's report still says what became of the history.
- A macro that rebuilds the whole history is `unverified` until it is run.
- One that keeps an editable prefix before a feature it can't rebuild is
  `mode: partial_history` and `partial`, and the reason names that feature. Running FreeCAD
  leaves this result as it is, since the full history was not rebuilt.
- One that keeps no body-building feature of a source history is `flattened`, with the reason.
- `not_applicable` is only for a source with no history, or `--import-only`.

Discovery uses `FREECAD_CMD` (one executable path, or the Flatpak form
`flatpak run --command=FreeCADCmd org.freecad.FreeCAD`; no shell is involved),
then `freecadcmd` or `FreeCADCmd` on `PATH`, the standard `/Applications/FreeCAD.app` or
`~/Applications/FreeCAD.app` bundle's `Contents/Resources/bin`, then an installed
`org.freecad.FreeCAD` Flatpak. Flatpak receives access only to the temporary execution
folder in addition to its existing permissions. `--freecad-timeout SECONDS` defaults to
300; the process is killed on timeout. Native output fails when FreeCAD cannot run or
produce measurements. A macro still writes successfully with verification `unverified`
and reason `not checked: FreeCAD not found` when discovery finds no installation.
`convert-all` forwards these options to each conversion worker.

No FreeCAD installation is needed to generate a macro without `--verify`. Original STEP
geometry remains in the document, hidden after a successful rebuild. The macro compares
rebuilt geometry with STEP; a rebuild failure or difference restores the original and
prints a warning in FreeCAD's report view. Temporary execution and STEP files are removed.


A clean cadmpeg native decode does not guarantee a lossless STEP restatement. Check the
`step/` losses as well as the history blocker. SolidCraft import warnings about omitted
geometry or solids imported as surfaces are also reported by the final opening check,
even when its timeline reports success.

## What's left out

- Associative sketch references from external geometry and carbon copies are not supported yet; the report names the sketch. Stored geometry can still convert.
- Spreadsheet grids, formatting, and text cells are left out. Numeric cells and aliases follow the parameter rules above.
- Source expression bindings that the decoder cannot resolve, including named sketch constraints, are left out; saved dimension values can still convert.
- Assembly3 and Assembly4 solver and attachment behavior is not supported yet. Stored App::Link placements can still convert; workbench properties are reported by object name.
