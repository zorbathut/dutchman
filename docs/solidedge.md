# Solid Edge: what converts today, and what stands in the way

Dutchman recognizes Solid Edge parts (`.par`), sheet-metal parts (`.psm`), and assemblies
(`.asm`) and reads their geometry through cadmpeg. The desktop app's Open and Add dialogs
and the SolidCraft plugin's File > Open offer all three extensions.

Parts and sheet-metal parts convert as geometry; feature history is not read yet. Assemblies
convert as placed parts and sub-assemblies, read from their own files; assembly relationships
are not supported yet, so no joints are written. See the
[formats table](formats.md#solid-edge) for the current reader behavior.

Drawings (`.dft`) are recognized, but their sheets are not read yet and the plugin does not
register them. See [Drawings](formats.md#drawings).

The remaining work is tracked under [#840](https://github.com/dutchman-cad/dutchman/issues/840).

## Parts with only sketches

When cadmpeg supplies only sketches and helper features, with no geometry SolidCraft can
import, Dutchman writes a SolidCraft design of those sketches. This also covers stored wire bodies and sheets that
cannot supply an imported body. The report is `ok` and says: "This part has only sketches; Dutchman wrote them as sketches."

See `note` in [JSON reports](json.md).

## What has to land first

The steps below track detection, geometry, and the remaining history and assembly work.

| Step | What it brings | Issue |
|---|---|---|
| Detect `.par`, `.psm`, and `.asm` | The files are recognized and handed to cadmpeg's codec, with a plain report when the codec can't read one. | [#841](https://github.com/dutchman-cad/dutchman/issues/841) |
| Part bodies | Parts convert as geometry, with a report that the history isn't read yet. | [#842](https://github.com/dutchman-cad/dutchman/issues/842) |
| Units and template settings | The part's units carried into SolidCraft. | [#843](https://github.com/dutchman-cad/dutchman/issues/843) |
| Synchronous-mode parts | A plain report for parts with no ordered history to replay. | [#844](https://github.com/dutchman-cad/dutchman/issues/844) |
| Sketches and profiles | Editable sketches. | [#845](https://github.com/dutchman-cad/dutchman/issues/845) |
| Extrudes and revolves | Protrusions and cutouts as editable features. | [#846](https://github.com/dutchman-cad/dutchman/issues/846) |
| Holes | Hole features. | [#847](https://github.com/dutchman-cad/dutchman/issues/847) |
| Rounds and chamfers | Rounds and chamfers, including setbacks. | [#848](https://github.com/dutchman-cad/dutchman/issues/848) |
| Patterns and mirrors | Pattern and mirror features. | [#849](https://github.com/dutchman-cad/dutchman/issues/849) |
| Sheet metal (`.psm`) | Sheet-metal parts to SolidCraft sheet metal. | [#850](https://github.com/dutchman-cad/dutchman/issues/850) |
| Assemblies (`.asm`) | Assemblies to SolidCraft assemblies. | [#851](https://github.com/dutchman-cad/dutchman/issues/851) |
| Desktop app and plugin | The formats listed in the desktop app and the SolidCraft plugin. | [#852](https://github.com/dutchman-cad/dutchman/issues/852) |
| Fixture Builder | Recipes for synthetic Solid Edge test files. | [#854](https://github.com/dutchman-cad/dutchman/issues/854) |

## Testing

Native Solid Edge fixtures are not included. Design-history tests build synthetic CADIR
documents in code; these prove shared mapping, not native decoding. Tests use synthetic files
only; native Solid Edge fixtures will come
from cadmpeg's encoders once the codec exists
([#854](https://github.com/dutchman-cad/dutchman/issues/854)). The `.dft` drawing tests build
their files in code.

## Design-layer extrusion and revolution limits

When cadmpeg supplies design-layer history, Dutchman projects stated extrusion and
revolution extents into the shared history mapper. Finite, symmetric, two-sided, and
through-all extrusion extents retain their source limits and Boolean (protrusion or
cutout). Equal two-sided revolutions rebuild as symmetric sweeps; two sides covering
one full turn rebuild as a full turn. Unequal partial revolutions retain a named
refusal. Through-all revolutions rebuild as one full turn. Through-next, to-first,
and to-last revolutions report that material-search termination is not supported yet. Missing profiles, axes, directions, or limits are never inferred
from the final geometry; Dutchman keeps the original geometry when replay is refused.
This does not add native Solid Edge decoding or establish STEP agreement for real parts.

An extrusion to a key point becomes a fixed distance when the file states the point's
position ahead of the start. The report says that the end no longer follows the point.

## Sketch history mapping

The shared CADIR design-history projection accepts a named whole-sketch profile at
its feature's input, including a sketch owned by that feature. It writes the stated
planar curves as an editable sketch and lets SolidCraft find regions when no profile
loops were supplied. Missing source curves now stop profile mapping with a specific
reason; Dutchman keeps the original body rather than inventing a profile. Missing
placement also prevents replay. Native profile picks and other evaluation states
remain unsupported, with a reason in the history report. This shared mapping does
not enable native Solid Edge decoding before the codec dependency lands.

## Reference planes

A reference plane keeps its stored position. When the file also names how the plane was made
(the construction method, the object that selects it, or up to three parent objects), the plane
is written as a fixed plane and the Info code `design-history/option-ignored` says that the link
to what it was made from is not kept. Any other source option on a plane is refused by name.

## Construction surfaces

Solid Edge lists construction surfaces between the solid features. An offset surface that no
later step uses is left out with an Info note, and the history goes on after it. So is a mirror
or pattern of offset surfaces only. A step that
uses the surface stops the history, and its reason names the surface. Other construction steps
still stop the history until cadmpeg states that they make a construction body only. See
[Feature history](history.md) for the full rule.

## Part copies

A part copy brings in the body of another part and keeps a link to that part's file. When later
features change the body, the part no longer stores it as it was copied, so Dutchman looks for
the linked file the way it looks for the parts of an assembly: beside the part first, then at the
stored path and in the search folders. The body found there becomes an Import named after the
copy, and the later features rebuild on it.

A mirrored copy is written as three steps: the Import of the linked body, a Mirror about the
plane the copy states, and a Remove of the unmirrored body, because a SolidCraft Mirror keeps the
body it mirrors. Two copies of one file with different placements are two bodies.

The body is used only when all of these hold:

- The linked file is a Solid Edge part or sheet-metal part with one design body, and that body is
  a solid, or the link names the body. Bodies the file marks as construction geometry do not
  count. Only that mark does: a body is not chosen because it is the only solid or the only one
  shown, and a hidden design body can still be the copied one.
- The part states where the copy goes, even when that is the place it has in the linked file.
  Without that, the body is never kept in place, because the copy could be mirrored. A mirrored
  copy that is also moved or turned is not supported yet.
- Every later feature converts.
- SolidCraft (0.40 or newer) confirms that the rebuilt part matches the one stored in the file.
  The linked body itself can differ from the stored one because later cuts and holes of the part
  change it. A mirrored copy needs SolidCraft 0.69 or newer.

A stated scale is applied before the placement or the mirror. A link that no longer updates is
not a reason to refuse. The Info code `history/linked-body` says that the first body came from
the linked file and that later edits of that file are not followed.

Otherwise the result stays as it is without the linked file, and the copy's reason in the history
report says why: for example, the file was not found, it holds several design bodies, or it
changed since the copy. The reason never gives the file's name. Each linked file is read once, and its
own links are not followed. It counts against the input size limit together with the part, and is
not read when there is not enough free memory.

## Resolved hole history

When cadmpeg supplies holes in shared model history, Dutchman uses the same hole
mapper as for other formats. Synthetic CADIR tests cover simple, drilled,
counterbore and countersink holes, including metric cosmetic thread labels. The
resolved bore and entry dimensions are kept; blind drill-point depths are measured
to the cylindrical shoulder in SolidCraft. Existing SolidCraft version gates still
apply, including those for entry-recess drill points and thread details.

An unresolved entry form, counterbore dimensions, or countersink dimensions leaves
the source geometry in place with a specific reason. A missing extent is refused
rather than guessed to mean through all, and the bore diameter must be positive.
A hole that drills to both sides of its sketch plane carries the option `solidedge:hole-side`
with the text `both`. Dutchman writes it as two holes; see
[Holes and open profiles](history.md#holes-and-open-profiles). Any other value of this option
is refused, and so is a fixed depth to both sides, because the file does not settle how the
depth divides.

Native hole tables are not interpreted by Dutchman. Design-only hole operations
still require projection into shared model history; these tests do not establish
native Solid Edge hole decoding or comparison against a STEP export.

## Design-layer rounds and chamfers

When CADIR supplies design-layer blend groups, Dutchman projects constant-radius rounds
and chamfer dimensions into the shared history mapper. Named edges selected at the feature's
input are bound only to that feature's unique historical input topology. The existing
SolidCraft replay must still prove the selected edges before a blend is kept editable;
final-body edges are never substituted for missing input geometry.

A Solid Edge file stores no body for each step, so an input topology never comes for it. Its
rounds and chamfers use the stored straight edge, circle, or arc of each picked edge instead,
found on the body SolidCraft rebuilds before the blend. If some picks can't be read, the round
is kept only when the finished part matches the original; see [History](history.md).

Vertex setbacks are not supported yet and receive a named refusal, keeping the stored
geometry. Variable rounds require a proven chain direction and are refused without it.
Missing input topology, parameter-bound dimensions, and native selections retain explicit
refusal reasons. This projection does not add a native Solid Edge decoder.

Solid Edge assemblies read referenced `.par`, `.psm`, and nested `.asm` files from disk.
Dutchman first matches the stored basename beside the assembly (including differences in
letter case), then searches the project and additional search folders with the usual search
limits. Directories saved on another machine are not used. Keep linked files beside the
assembly or provide their project/search folders. A missing or unreadable reference name
keeps an empty occurrence and reports the Solid Edge reference and folder searched.

For SolidCraft 0.60.0 or newer, resolved one-sided revolve history preserves literal
negative angles by reversing the proven sweep direction. Zero angles, turns beyond
a full revolution, and signed two-sided ends without a proven angular start retain
the stored geometry. Unordered Along stations remain unsupported. SolidCraft 0.63 and 0.64
provide `distance2`, `angle`, and `flip` for solid chamfers, but no reference-face
selector by identity or point: `flip` switches between the face facing most upward
and the other face. A chamfer's reference face maps when the stored input topology proves it:
both faces of each picked edge are planes through the edge, and the reference face is exactly
one of them. The first distance (or the distance of a distance-and-angle chamfer) then belongs
to the reference face, or to the other face when the chamfer is flipped, and SolidCraft's face
order is chosen to match. That order must also put the chamfer where the source's final body has
it, so a body that disagrees keeps the refusal. A reference face the file does not identify (an
unread or source-only record) leaves the order to the source's final body alone: the chamfer maps
only when that body shows exactly one order. A reference face that is identified but not proven,
a face that is not a plane, and edges of one chamfer that need different sides keep a named
refusal rather than being discarded.

Sheet walls, contour flanges, and edge flanges may carry unread native option maps,
including maps on referenced sheet rules. Dutchman reports that the options were not
read and requires the rebuilt geometry to match the original before showing it.
Opaque source settings on these constructions and their referenced rules use the
same check, with an Info note that counts unread keys without exposing values.
Typed thickness, bend radius, neutral factor, relief, and side operands still must
be supported and unambiguous. These gaps are read the most likely way instead, each with an Info
note and the same check:

- A rule's bend radius without a side is the inside radius.
- A bend relief is left out where the bend runs over a whole edge.
- A contour flange attached to edges unfolds by the rule of its sheet, not by a neutral factor of
  its own. Any other contour flange keeps its neutral factor.

A contour flange can name a whole open sketch, can run to both sides of it, and can be attached to
whole edges of the base tab. A flange can name its edge by the two stored end points. Hems, partial-width flanges, closed
corners, and unfold/refold steps are not supported yet.
Constructions without this check retain their named refusals;
cuts across bends and cuts normal to the flat remain unsupported.

An extrusion that ends at a vertex becomes a fixed length, measured from the
profile plane, or from a stated offset start, to the stored point, and the report
says so. It is not rebuilt when the point lies on that start or on the other side
of it, when the limit names more than one point, or when the limit has an offset
or a taper. An extrusion can run to the next face on one side or on both. A cut to the next face with no
stored body before it becomes a cut through everything when the stored result or the finished
body proves that both give the same shape, and the report says that the link to the face is
not kept. A join like that stops the history with a reason.

An extrusion that runs to both sides of its sketch and names one vertex reaches
that vertex on one side and goes equally far on the other. It becomes a fixed
length of twice the distance from the profile plane to the point, whichever side
the point is on, and the report says so.

Extrudes that start at an offset measure it along the stated direction, also when the design
reverses the sketch normal. Symmetric and two-sided spans keep that same start. An extrude whose
direction isn't stated, or is oblique, isn't supported yet; the original geometry is kept.

An extrude or a revolve over several whole sketches in one plane becomes one sweep for each
sketch. See [Profiles from several whole sketches](history.md#profiles-from-several-whole-sketches)
for the operations and ends that this covers. Sketches with open profiles are included.

An extrude that ends at a constructed reference plane uses the stored position of the plane,
and the report says that the link is not kept.

Two ends on the same side of the sketch, at planes, vertices, or lengths, become the slab
between their stored positions. See [history](history.md) for the other
pairs of ends.

A thin wall rebuilds as a shell when the file's open faces are found by their planes on the
rebuilt body. A plane must hold exactly as many faces of that body as the file picks on it: one
face for one pick, and two faces for two picks. If the file has an open face
that is not read, the step is not mapped.

An open profile with a stated material side rebuilds as described in
[Holes and open profiles](history.md#holes-and-open-profiles). Any other extrude or cutout whose
sketch closes no region isn't sent to SolidCraft, which would refuse it. This is the case for an
open profile without a stated side and for one that makes a new body, which aren't supported yet.
Dutchman checks the sketch's lines and arcs first.
When they provably close nothing, the original geometry is kept from that step on, and the report
says "its profile sketch is open", with the number of free curve ends. SolidCraft still decides
about a sketch with curves Dutchman can't judge (a spline or text, say), curves that might cross,
or curves less than a micrometer apart. The same check applies to the other formats.
