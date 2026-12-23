# Inventor: what converts today, and what stands in the way

Dutchman reads Inventor through cadmpeg's Inventor codec (cadmpeg-registry's
`inventor` feature). Improvements to Inventor decoding land in cadmpeg and reach Dutchman
when the pin is bumped. This page says what Dutchman makes of what that codec gives, and which
upstream gaps keep Inventor history from replaying. It drives what is asked of cadmpeg next.

State at the cadmpeg commit pinned in `Cargo.toml` (`dff3e1bcd7`, cadmpeg 0.7.8 with fixes from our fork).
Fixed-spacing rectangular body patterns and more face operands now decode, and resolved
split targets retain their earlier body producer for history mapping. Body patterns still
need earlier mapped body names; feature-local body selections remain unsupported.

## Parts (`.ipt`)

| What the codec gives | What Dutchman does |
|---|---|
| The part B-rep, from one typed ACIS/ASM kernel carrier (verified for ACIS majors 217 and 218). | Converts it: restated as STEP, written as SolidCraft's import container, like Fusion. |
| No geometry (empty or unreadable carrier: blocking `geometry_not_transferred`). | Stops: "no geometry could be read". |
| Parameters (closed scalar graphs, including ones whose stored unit type cadmpeg doesn't recognize), with their expression text (`Width / 2 + 5 mm`) and the parameters each one reads. | Mapped to SolidCraft parameters that keep the expression, so editing `Width` in SolidCraft drives every parameter that reads it. User parameters (`Width`) and the `d0`, `d1`, ... parameters Inventor makes for dimensions are both written, the second kind as model parameters. A sketch dimension and a blind extrude distance (one side, or each side of a two-sided extrude) stay driven by their parameter. Unitless numbers in an expression (`ul`) are written plain; an expression with a unit SolidCraft has no name for (`grad`), or with a function SolidCraft lacks, keeps the parameter's value and the report names why. A parameter with no stored expression text (its unit type is only read by record layout) keeps its value. |
| Planar sketches: points, lines, circles, ellipses, polygons, with typed and native constraints. | Mapped, ellipses as whole ellipses; typed constraints mapped. Of the native ones, a circle center alignment is kept when the circle or arc is built on the point it names (a hole center), and an angle dimension between two lines is kept, driven by its parameter, when that parameter's value matches exactly one of the angles the lines make. A distance dimension measured to an axis line, whose parameter is twice the distance, is kept between a point and a line or between two parallel lines when the parameter's value is exactly twice the distance the sketch shows: it is driven by a model parameter that holds half of the source one (`d7_half` = `(d7) / 2`). The rest are reported as not carried. A right angle (where the angle and its supplement both match) and an angle with no parameter value are reported, because which angle Inventor shows is kept in native flags Dutchman does not read. The report names each constraint it drops by its position in the sketch and, for a dimension, its parameter (`#4 "d3"`). |
| Periodic (closed) sketch B-splines, with a full knot vector and polynomial or equal-weight poles. | Mapped exactly by endpoint knot insertion into a clamped SolidCraft control spline. Nonuniform spacing and repeated interior knots become chains of exact spline pieces with shared endpoints, up to 200 pieces; uniform splines stay one spline. Unequal weights remain unsupported because SolidCraft control splines have no weights. |
| Extrude, hole, constant-radius fillet, equal-distance chamfer, when every property, dimension, and selection resolves. | Extrude: mapped when cadmpeg resolves its profile to sketch profiles or regions, blind, through all, or to a resolved plane parallel to the sketch (including a placed work plane; after earlier features, as a blind distance on SolidCraft 0.46 or newer); resolved parallel planar faces on earlier named bodies also map. Native face selections, tilted terminating planes, vertex selections, and to-next-face ends are not mapped yet. Holes map where their placement resolves, drilled the way the hole points; constant-radius fillets and equal-setback chamfers map with proven feature input edge geometry (see guide.md). |
| Sheet-metal Cut with a resolved profile, direction, and extent (through all or a depth). | Mapped as a cut extrude, like any other cut, and later supported features keep their history. Its options "Cut Across Bend" and "Cut Normal" are not supported yet: the cut goes straight along its direction, and the report names each option that is on. A Cut with anything unresolved keeps the reason that names it. |
| Sheet-metal Corner Seam. | Not mapped yet: reported as "Inventor corner seams aren't supported yet". Features before it keep their history. |
| A through-all cut after a body named by its unique captured feature result, even when that body has no final-model output ID. | Mapped on SolidCraft 0.45 or newer. Missing or ambiguous captured result identities keep the existing refusal. |
| Resolved revolve with a sketch profile, axis, and fixed angle. | Maps full turns and one-sided partial solid sweeps when selected profile bounds prove the sweep side about the oriented axis; see [revolve coverage](guide.md). |
| Resolved cylindrical coil section picks. | A single sketch-region or closed sketch-entity pick maps when the shared profile resolver proves it selects exactly every loop of one earlier mapped sketch. Partial, trimmed, ambiguous, and unresolved picks stay refused; other target kinds are named in the reason. Replay and geometry verification still decide whether the rebuild is kept. |
| Mirror of features about a work plane. | Mapped as a SolidCraft mirror pattern of those features about that plane. |
| Rectangular pattern of features with fixed spacing, in one or two directions. | Mapped as a SolidCraft rectangular pattern of those features. |
| Rectangular pattern with suppressed instances. | Not mapped yet: SolidCraft's rectangular pattern fills the whole grid. The report names the pattern and how many positions it skips, and the part keeps its exact geometry. |
| Combine of bodies (cut, join, or intersect), with its target and tool bodies as native references. | Not mapped yet: reported as "its bodies are not resolved" until Dutchman can name the bodies earlier features made. |
| Move, Move Body, and Rotate of whole bodies (`move_body`). | Not mapped yet, and reported. |
| Split of a solid by a work plane or a surface (`split_body`). | A split of one body by a placed work plane maps to a SolidCraft split. The piece that keeps the body's name in the source keeps it, and the other piece gets its own; when the names don't tell the pieces apart, the piece on the side the plane's normal points to keeps it. When the source's two result bodies can be told apart by side, later features select the right piece; when they cannot, a later feature selecting one is refused. A split by a surface is reported as not supported yet. |
| Work planes in the browser, including the origin planes. | Read as datum planes; sketches on them keep their placement. |
| Stored bodies: a base feature, derived part, or composite the codec emits as stored geometry (`stored_geometry`) with the bodies it outputs, solids, and sheets. | Written as a SolidCraft Import of exactly those bodies at its place in the timeline; later features that map keep their history. One with no output bodies is reported, not guessed. Where the codec cannot name the bodies it keeps the feature native, which stays unmapped. |
| Features the codec keeps in native form (`native`). | Not mapped; a part whose every feature is native has no history Dutchman can write, and is reported `flattened` with that reason. |
| Suppression and dependency state: unresolved (`suppressed` absent). | Features are treated as active; verification catches a replay that differs and keeps a replayable editable prefix hidden beside the imported final shape when possible. |
| Product name: none for the root product definition. | cadmpeg's STEP writer then names the product by its id (`inventor:document:product#root`), which SolidCraft shows as the body name. |

Resolved `to_plane` extrude ends map before any body-building feature when the terminating
plane is parallel to the sketch. The plane origin becomes a fixed SolidCraft To Object point;
a construction plane or body face need not exist there. After earlier geometry, a `to_plane`
end maps when the plane is a face's surface (its `source` is `face_surface`): a SolidCraft
pick of that face ends at the same plane. Other plane ends after earlier geometry (a work
plane or point) map as a blind distance from the extrude's start to the plane, so the extrude
keeps its history without picking a face that may not exist then. They need SolidCraft 0.46
or newer, on either side of a two-sided extrude whose other side is blind; older targets
keep the stored geometry and name the release. Changing the work plane later does not move
that end. A `from_plane` start parallel to the
sketch maps as a start offset along the sketch normal. Tilted plane ends and native,
generated, or historical vertex selections are not supported yet. Symmetric To Object ends
and non-blind ends against the sketch normal on two-sided extrudes remain unsupported.

Contour-flange history still needs upstream decoding: the pinned Inventor codec does not
emit CADIR contour-flange operations. Dutchman can map that neutral operation when a codec
supplies an open line/arc chain and a blind normal sweep; see [sheet metal](history.md#sheet-metal).

On SolidCraft 0.44 and newer, the shared writer can confirm extrude body scope
at the final body-building feature from resolved modified-body outputs and a
matching replay against the final source geometry. Intermediate body centers
cannot confirm scope. A consumed Combine tool without a final body row keeps
its name only when the source retains exactly one history body whose
`produced_by` matches its single-output producer, or a complete replay matches
the final source geometry. Failed or unavailable checks keep the previous mapping.
Output IDs alone do not prove identity; without proof, later selections keep the
existing unnamed-body blocker.
The pinned Inventor reader
still leaves native body references unresolved; those remain blockers. Dutchman
does not interpret the native references to infer participants.

Sheet-metal attached plates with their paired bends map to SolidCraft `sheet.flange` using
a proven point on the base sheet's actual profile edge. On SolidCraft 0.44.1, this includes
unchanged L-shaped and notched bases with a single simple straight-sided perimeter, including
attachments at concave edges. The plate must still be rectangular, square to the sheet, span
its entire selected edge, share its thickness, and start at the bend end or the outer face.
Height is measured from the outer face; bend radius comes from the paired bend. The writer
uses the existing `sheet_flange` feature with `edges`, `height`, `angle: "90 deg"`, `radius`,
and `position: "inside"`; a plate attached along several equal, parallel edges on one face lists
all of them in `edges`; no new version gate or command inputs are needed.

The attachment proof refuses curved, open, crossing, disconnected, or collinear base edges,
base profiles with holes or partial regions, and bases changed by earlier solid features.
The report names the base-profile or selection limitation, and conversion keeps the geometry.
Historical midpoint, tangent, and both endpoints must match the rebuilt edge; final-body
edges and a bounding rectangle cannot establish that match. See [sheet metal](history.md#sheet-metal)
for the remaining plate and bend limits. Synthetic CADIR tests build polygonal bases in code
and replay L-shaped and notched examples with the released SolidCraft CLI.

Perimeter flanges (one flange around several edges of the base), flanges attached to the tips of
earlier flanges, and unchanged sheet-metal corners map too. A corner whose relief is a tear or an
open relief is proved by its bend attachment, on single-edge and perimeter flanges alike, so the
history continues past it. The corner relief is written as a notch; it is written as a tear only
for a corner whose stored relief form is proved to be a tear, since the style default Inventor
stores for an untouched corner is not a decoded tear.

Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry.

## Export from inside Inventor

A separate add-in, [Dutchman's Inventor exporter](https://github.com/dutchman-cad/dutchman-export-inventor)
(preview), reads the features of the part or assembly you have open in Inventor and saves it as a
SolidCraft design with its feature history. Dutchman Convert reads the saved `.ipt` or `.iam` file
instead. Try the add-in when a converted file keeps the shape but loses features you want to edit.

You need Inventor and SolidCraft 0.61 or newer on the same computer, with Windows 10 or newer. The add-in is
an early test: it needs more testing with more Inventor versions. It should install on Inventor 2016 to 2024;
if it can't, it says why and changes nothing.
Inventor 2025 and newer aren't supported yet.

1. Close Inventor.
2. In Dutchman, open **Settings** and, under **Export from inside Fusion and Inventor**, choose
   **Install Inventor add-in**. Dutchman downloads the add-in's newest release, checks it against
   the release's checksums, and runs its installer for you.
3. Start Inventor. If the add-in isn't loaded, open **Tools > Add-Ins**, select
   **Dutchman Export to SolidCraft**, and check **Loaded**.
4. Open a part or assembly and choose **Export to SolidCraft** on the **Tools** tab.
5. Open the saved `.sc` file in SolidCraft.

From a script: `dutchman addin install inventor` (`dutchman addin status` shows what is installed).

A feature the add-in can't export exactly is refused by name, with the reason. The release page
lists what exports and what doesn't yet.

### Without Dutchman

1. Close Inventor.
2. Download the zip from the
   [release page](https://github.com/dutchman-cad/dutchman-export-inventor/releases/tag/v0.1.0-preview.2)
   and unzip it.
3. Open PowerShell in the unzipped folder and run
   `powershell -ExecutionPolicy Bypass -File install.ps1`.

## Upstream gaps, in the order they block history

1. **Native features.** Most Inventor features still come from the codec in native form, so
   most part histories stop at their first such feature.
2. **Unresolved sketches and profiles.** Some sketches are not bound to their stored geometry
   ("the sketch it binds is not resolved"), and some extrude profiles do not resolve to the
   sketch's loops (profiles built from parts of sketch curves, among them).
3. **Edge and face selections are native.** Fillet, chamfer, and hole carry `Native` edge or
   face selections, and an extrude to a face names its face natively. SolidCraft finds edges
   by points on them and faces by points or persistent names, so these need typed historical
   or generated references (cadmpeg's `Historical`/`Generated` selections) before Dutchman can
   place them. The same gap holds for Fusion.
4. **Unresolved revolve controls.** The codec projects its admitted fixed-angle direction
   with a resolved axis. Other direction controls or unresolved profile/axis operands remain
   native. Dutchman maps a partial solid sweep only when the selected profile curves can be
   bounded on one side of that oriented axis; it reports an unproven sweep side otherwise.
5. **Suppression and dependencies unresolved.** Suppressed Inventor features currently look
   active.
6. **STEP product name.** cadmpeg's STEP writer names a product with no name by its
   product-definition id.

## Assemblies (`.iam`)

Assemblies convert as placed parts, each with its own feature history when that history
maps (see the parts table above for what blocks Inventor history today):

- cadmpeg gives each occurrence its stored part path (often absolute on the machine that
  saved it), its rigid placement in millimeters, and its name. Dutchman finds each part as
  [below](#finding-the-part-files), reads each part file once, and writes one SolidCraft
  component per part, holding the part's geometry as an import, with one occurrence per
  placement.
- Sub-assemblies are read from their own `.iam` files the same way, recursively (up to 32
  deep; an assembly that places itself, directly or not, is refused). Each becomes a component
  whose parts are components beneath it, placed by occurrences inside it, so SolidCraft keeps
  the assembly's structure. The occurrences a parent file records inside its sub-assemblies
  are taken from the sub-assembly files instead.
- Left out and reported as Dropped: parts or sub-assemblies that cannot be found or read,
  scaled placements, and occurrences whose part is not a separate file.
- Suppressed occurrences are placed hidden at their position, not dropped; an Info
  `suppressed components` note names them.
- Occurrences the source hides are placed hidden at their position too.
- Upstream: cadmpeg leaves local prototypes untransferred. CADIR version 7 (cadmpeg 0.6.3) can
  carry assembly joints, but the Inventor codec does not read them yet.

### Finding the part files

An assembly stores where its parts were on the machine that saved it. Dutchman finds each one
as Inventor does, so a project can be converted where it lies:

1. **The stored path.** A relative path is taken from the assembly's folder. An absolute one
   is tried as it is, then with its drive or root (`C:\`, `\\server\share\`, `/Users/…/`)
   moved onto this machine: the longest end of the path found under a folder above the
   assembly, nearest first. Folder and file names may differ in case.
2. **The project folder.** Otherwise the file is searched for by name under the project
   folder, with all its subfolders. Of several files with that name, Dutchman takes the one in
   the most of the stored path's folders (`Parts\Brackets\pin.ipt` matches
   `…/Parts/Brackets/pin.ipt` before `…/Assemblies/pin.ipt`), then the one nearest the
   assembly; the report says which it used. Current files are preferred over `OldVersions` backups. If no current copy exists,
   Dutchman also searches `OldVersions` folders and numbered copies such as `Name.0003.ipt`,
   matching their original name (`Name.ipt`). The report marks backup use as Info. Stored
   relative folders break ties before proximity and name alone. Hidden folders and symbolic
   links are not searched, and the search stops after 200,000 files and folders.

If the file is not under the project folder, the folders its Inventor project file names are
searched the same way, in order: the workspace, workgroup, and library folders in the `.ipj`,
then its imported-components folder in each workspace. The project file is the nearest `.ipj`
in or above the project folder, else above the assembly, so a project folder given inside a
larger project still reaches the rest of it. Its paths are taken from its own folder; a path
from another machine is found by its longest tail below that folder, and one that is not on
this machine is skipped. After those come the folders given with `--search DIR` (the MCP tools'
`search`), in order: a shared library of standard parts, say. The report says which folders
were searched (`parts search`).

A folder below the project folder that holds a project file of its own, such as a Pack and Go
copy, is another project, and its copies of the files are not searched.

The project folder is, first found:

- the folder given: `--project DIR` (the MCP tools' `project`); `convert-all` uses each folder
  it is given;
- the nearest folder above the assembly holding an Inventor project file (`.ipj`);
- two folders above the assembly's, but never your home folder or a whole drive.

A part found nowhere is left out and reported, `Dropped`, naming the project folder searched
and how many other folders were.
In the desktop app, the file's card names the parts not found: **Search a folder…** or **Find a
file…** (whose folder is then searched) converts it again with that folder searched too. The
app's **Inventor project** row under **Advanced** sets `--project` for a whole run.

Every file found is named as its folder lists it, whatever case the assembly stored it in.

## Testing without real Inventor files

cadmpeg publishes no Inventor part with geometry or history, and Dutchman never uses customer
files. `crates/dutchman-core/tests/fixtures/inventor_parameter_expressions.ipt` is a CC0 block
made on purpose in Inventor 2016 with user parameters, model parameters, and expressions that read
each other; `an_inventor_part_keeps_its_parameter_expressions` converts it. `crates/dutchman-core/tests/fixtures/synthetic_cube.ipt` is generated from cadmpeg's own
synthetic sources (its README has the recipe). History behavior is tested on CADIR built in
the tests in the shape the Inventor codec emits, until cadmpeg publishes generated Inventor
goldens with a design segment (sketch and extrude).


Parallel directed hole placements on one entry plane can supply complete locations
without a source sketch. For SolidCraft 0.44.1 or newer, Dutchman writes an editable
location sketch and a multi-point hole. The hole's form and termination must also
be supported. Each placement still passes the single-hole entry-face checks. Different drilling directions, different entry planes, and
multiple unsigned axes remain not supported yet; the original geometry is retained.
Older targets report `multiple spatial hole locations need SolidCraft 0.44 patch 1 or newer`.

A hole placed at sketch points drills the way the source states. SolidCraft drills such a
hole into the material on its side of the sketch plane, so when the sketch lies on or beyond
a cap of the only earlier body (a box or a one-sided blind extrude) and the hole points away
from that body, Dutchman writes the hole flipped to the open side. SolidCraft then keeps it and removes nothing, as Inventor does. When the material side
is not proven, the hole is written as before.

A single solid body may contain disconnected lumps. The STEP encoder writes one
solid per connected region, which SolidCraft displays separately even when editable
history retains one body. A `MANIFOLD_SOLID_BREP` has one outer shell;
`BREP_WITH_VOIDS` adds cavity shells, not disconnected outer regions. SolidCraft can
keep an all-closed `SHELL_BASED_SURFACE_MODEL` together; a model mixing open and closed
shells splits its solids from its sheets. Dutchman retains the encoder's solid-per-region
STEP representation and reconciles the body grouping during verification. It compares
the lumps' combined volume, surface area, and bounds, and still rejects missing lumps; see
[How a history is checked](history.md#how-a-history-is-checked).

When no placement survives, the error includes counts for the leading lookup, read, or
transform reasons. Supply the project folder with `--search DIR` and check these reasons.

Decoded CADIR joint drives are reported individually as not supported yet, by joint
and drive position and by name or id when supplied. Static joints still convert where
their connectors resolve. A retained revolute or slider joint does not preserve a
motion law; set its positions in SolidCraft. Drives the codec does not expose cannot
yet be named in this report.

When no placement survives, the error includes counts for the leading lookup, read, or
transform reasons. Supply the project folder with `--search DIR` and check these reasons.

For loft volume differences, see the [synthetic loft settings audit](loft-volume-audit.md).
It checks section order and two-section interpolation and provides exportable
SolidCraft controls; it does not establish native end continuity or reproduce
the reported Inventor volume discrepancy.

**Lofts from a polygon to a circle.** Inventor matches a fraction of each polygon side to the
same fraction of the circle's angle. SolidCraft has no setting for this and matches a true circle
differently, so its loft between the same two sections has a slightly different volume: smaller
for a square, for example.

- The loft keeps the circle, and a note says its volume can differ slightly, while the check against
  the original passes or cannot run.
- When that check finds a different volume, so that the loft would come in as imported geometry,
  Dutchman tries the circle section as a periodic spline, in its own sketch, through at least 32
  equally spaced points with one at every corner's angle. It is kept only when the check then
  passes. The circle sketch stays, but the loft no longer follows its diameter dimension; change
  the spline sketch too. This retry needs a SolidCraft 0.69 or newer target; an older one keeps
  the imported geometry and the reason says so.

This applies to a solid loft with two sections and no rails, from a regular polygon to a circle
centered on it in a parallel plane. Other polygons, such as a rectangle that is not a square,
and circles off the center keep the circle without a note: which circle points Inventor matches
their corners to is not established. Targets older than SolidCraft 0.69 keep the circle.

The second try runs only when the whole history is rebuilt. A design with a later step that is
not supported keeps the circle. A design's lofts of this kind are changed together.

When no placement survives, the error includes counts for the leading lookup, read, or
transform reasons. Supply the project folder with `--search DIR` and check these reasons.

When an unmapped feature carries a retained `InventorClass:` record, its history
reason includes the eight-digit record class. Include that class and the feature
ID from the report when reporting a history stop. This identifies the retained
record, not a decoded cut or corner: a feature name alone does not establish its
construction. The original geometry remains the fallback.

When no placement survives, the error includes counts for the leading lookup, read, or
transform reasons. Supply the project folder with `--search DIR` and check these reasons.

Resolved `along` extrusion directions can be projected when their normalized vectors
are parallel or antiparallel to the selected sketch's resolved normal, allowing a
dot-product error of at most `1e-12`. An antiparallel vector reverses the extrusion;
negative and symmetric spans retain their stated side semantics. Oblique vectors
and unresolved directions remain unsupported.

When an extrusion direction cannot be projected, the report distinguishes an
oblique `along` vector (with its angle in degrees from the oriented sketch normal)
from another direction kind. For another kind, it lists the kind and the direction
and payload field names, without operand values. Keep the original geometry when
that direction is not supported yet.

Through-all bore holes with placed positions and an unread target can use the
one rebuilt input face containing every resolved position and facing against the
stated drilling direction. A single hole that points out of the material
(SolidCraft 0.54 or newer, see below) can use a face that faces along it. Planar
faces are considered first; a cylindrical face needs unique matching positions
and two complete measured rims. Missing or ambiguous matches stop the feature.
Parameter-bound placements use their stated resolved positions. A successful
inference adds an informational report note: "its target face is not stated in
the file; Dutchman used the one face at the hole positions".

If the hole's body target is unread and its stored input state has one body,
Dutchman uses that body only after replay confirms exactly one body still exists
before the hole. Zero or several bodies stop the feature. The informational note
is "its target body is not stated in the file; Dutchman used the only body at this point".

Sheet faces with named input sketch regions use the same boundary proof as extrusions:
selected loops remain selected, and unresolved boundaries retain a named refusal.
Extrusion modes whose SolidCraft equivalence is not established remain unsupported;
the refusal names the stated mode rather than silently treating it as a solid extrusion.
Sheet-metal thicknesses, distances, angles, and rule dimensions bound to a parameter
use its stated resolved value. Missing resolved values keep a refusal naming the
parameter. Edge-flange height, angle, and radius retain an unambiguous bound
parameter as an expression; numeric sheet-rule values retain the resolved value
and the source binding in the report.

An extrude, revolve, or loft section whose native pick names only its sketch maps when that
sketch holds one spline and no other curve, and the spline is proven to bound one region: its
ends meet and its control polygon is convex and turns once. A spline that is open, that is not
proven free of self-crossings, or whose pick also states a point remains refused, as does a
spline beside other curves.

Loft sections that name one earlier sketch and native profile names use the same
profile selection proof as extrusions. The selected profile must still pass replay
and geometry verification. Native selection records without a mapped profile
meaning, unread picks, selection rules, contexts, and ambiguous sketch picks remain
not supported yet, with separate reasons. Face sections still require their input
topology proof; a face, face loop, or point is not inferred to be a sketch profile.

Sweep Boolean targets preserve explicit, unqualified body picks at the feature input.
“All bodies” keeps its existing conversion behavior. Pinned, current, and native
states, unread members, selection rules, native selection records, qualified picks,
and picks other than explicit bodies remain refused with separate reasons, except that a
pick with a resolved body is accepted when the sweep's own stored input state holds that body. Cached
rule results do not prove which bodies a replay should select. A target body must
have a unique name from an earlier mapped feature. Surface targets remain unsupported;
explicit solid targets require SolidCraft 0.69 or newer. Replay and verification
checks continue to apply.

Shell projection keeps resolved uniform wall thickness and its stated side. Face
thickness overrides equal to the default wall are accepted only when their face
selections belong to the feature's input topology. Unequal face thicknesses remain
not supported yet. Face and full-round fillets remain not supported yet and are
reported by form; they are never treated as edge-radius fillets. Native picks
still require the shared input-state resolver. Replay verification remains required.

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

Hole location sketches stay before the holes that use them, including in a partial
history. A fixed constraint on a 3D sketch with stored solved geometry is reported
as not supported yet and left out; its solved curve is retained. A fixed operand
without stored solved geometry still stops that sketch. Replay and geometry
verification continue to apply.

An extrusion that joins or cuts, and a hole, can name the target body by the feature that made it. The
stored state after that feature must hold exactly one new body, and the input of the later feature
must still hold it. A feature with several new bodies, a body that an earlier feature consumed,
and a feature that comes later are refused with separate reasons. When the input holds other
bodies as well, an extrusion or a hole on only some of them stays refused. A sweep, a helical
sweep, a coil, and a solid primitive keep the list on SolidCraft 0.69 and newer. A Boolean or hole
features whose bodies cannot be told apart still maps when the names account for every input body
(docs/history.md).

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
that a stored input state holds. It can make a new body only when its scope has no earlier
possible body-producing step and no stored input state holds a body. Earlier unread steps or
imported bodies keep the refusal, as do cut and intersect with unread targets. Replay and
geometry verification still apply.

Feature-scoped Inventor sketch-generated edge names retain the released blend
mapping for extrusion and base-flange edges. The generating sketch entity and
edge role must resolve, and exactly one edge must pass the existing proof on the
replayed input body. Opaque names, unsupported roles, and qualified picks remain
unsupported; geometry verification still applies.

An inferred single placed entry can point out of the material. SolidCraft 0.54 or
newer keeps that side with a one-point helper sketch when the only earlier body
operation, a box or a blind extrusion, proves where the material lies. Such a hole
removes nothing and the report says so. Other entries, and older targets, keep the
signed-entry path. When the outward hole is the last feature that changes a body,
it must also reproduce the stored source result. If it does not, that hole is
refused and the prior editable history is retained. An outward hole that a later
body operation follows is not compared.


A split by an earlier coincident work plane can retain all pieces or one stated
side. The known Inventor side Boolean must agree with the typed kept choice;
other options stay unsupported. An unread body target requires a one-body timeline
proof; a resolved producer target must identify an earlier body. One-side retention
requires SolidCraft 0.40 or newer. Replay and geometry verification remain enabled.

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
