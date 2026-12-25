# Test fixtures

Every file here is a synthetic test input from cadmpeg (<https://github.com/cadmpeg/cadmpeg>,
Apache-2.0; its donated FreeCAD corpus is CC0-1.0), a CC0 CAD Fixture Recipes model, or a CC0
model made for these tests, as its row says.
None is a real design.

The CLI test `oversized_input_reports_size_cap_and_next_step` creates a sparse,
zero-filled file one byte over `MAX_INPUT_BYTES` at runtime using `File::set_len`.
It contains no CAD design or third-party data.

The CLI test `convert_synthetic_igs_directs_to_solidcraft_without_writing_files`
authors an empty IGES envelope in code with start and terminate records and no
geometry. It uses no external design or fixture file.

| File | What it is | Where it came from |
|---|---|---|
| `generated_unit_cube.f3d` | A generated Fusion archive holding one solid 10 mm cube (one body, six faces). | Copied unchanged from cadmpeg `main` at `f816fb00fb54` (cadmpeg PR #257), `crates/cadmpeg-codec-f3d/tests/golden/fixtures/`. |
| `container_metadata_only.f3d` | A Fusion archive with container metadata and no geometry. | Copied unchanged from cadmpeg `main` at `5f01055eb1fd`, same folder. |
| `design_sketch_constraints.f3d` | A Fusion design whose history is one sketch on XY: an arc, points, dimensions and two parameters. | Copied unchanged from cadmpeg `main` at `5d345a29ccd6`, same folder. |
| `design_copy_paste.f3d` | A Fusion design placing one component twice (a copy and paste), whose component does not list its bodies. | Copied unchanged from cadmpeg `main` at `5d345a29ccd6`, same folder as the other Fusion files. |
| `fusion_split_body_plane.f3d` | A Fusion design of a 40 x 30 x 10 mm box split into two bodies (4500 and 7500 mm³) by a construction plane 15 mm from YZ, with "Extend Splitting Tool" on. | Built from a new empty design through the Fusion API in Fusion 2706.1.17 for the cadmpeg project's Fusion control suite (cadmpeg issue #4149), as `splitbody_plane_on.f3d`, and dedicated CC0-1.0 (SHA-256 `9d6da1a8…958de025`). |
| `fusion_split_face_plane.f3d` | The same box with its top face split by the same plane: one body of 12000 mm³ and seven faces. | Built from a new empty design through the Fusion API in Fusion 2706.1.17 for the cadmpeg project's Fusion control suite (cadmpeg issue #4149), as `splitface_plane_on.f3d`, and dedicated CC0-1.0 (SHA-256 `483f3379…5e454825`). |
| `fusion_split_body_origin.f3d` | A Fusion design of two boxes, one of them split by the YZ origin plane: three bodies of 8000 mm³. | Built from a new empty design through the Fusion API in Fusion 2706.1.17 for the cadmpeg project's Fusion control suite (cadmpeg issue #4149), as `splitbody_origin.f3d`, and dedicated CC0-1.0 (SHA-256 `5e2672f4…5d9190e4`). |
| `fusion_split_extended_reaches.f3d` | A Fusion design of a 40 x 30 x 10 mm box split at 15 mm from YZ by the flat face of a second box that reaches past it, with "Extend Splitting Tool" on: pieces of 4500 and 7500 mm³ beside the tool box. | Built from a new empty design through the Fusion API in Fusion 2707.1.38 for these tests, and dedicated CC0-1.0 (SHA-256 `a523a9f6…ed414d09`). |
| `fusion_split_extended_short.f3d` | The same with a tool face that covers only 20 of the box's 30 mm, with "Extend Splitting Tool" on: the same two pieces. Fusion refuses this split with the setting off. | Built from a new empty design through the Fusion API in Fusion 2707.1.38 for these tests, and dedicated CC0-1.0 (SHA-256 `6d0c63e2…401896bc`). |
| `fusion_split_extended_two_posts.f3d` | A Fusion design of a plate with two posts, split by a flat face that covers one post only, with "Extend Splitting Tool" on: both posts are cut off, pieces of 1000, 1000, and 14000 mm³ beside the tool box. | Built from a new empty design through the Fusion API in Fusion 2707.1.38 for these tests, and dedicated CC0-1.0 (SHA-256 `8c0947c9…2520ba91`). |
| `fusion_sketch_3d_fixed.f3d` | A Fusion design of a 3D sketch of two lines, 30 mm up Z and then 20 mm along X, the first one fixed, and a 2 mm circle swept along them. | Built from a new empty design through the Fusion API in Fusion 2707.1.38 for these tests, and dedicated CC0-1.0 (SHA-256 `b7f5d728…fdecb5c6`). |
| `fusion_sketch_on_cylinder.f3d` | A Fusion design of a 40 mm cylinder 30 mm long with a line projected along Y onto its wall as two arcs, a pipe along one of them, and a 5 mm box. | Built from a new empty design through the Fusion API in Fusion 2707.1.38 for these tests, and dedicated CC0-1.0 (SHA-256 `4507eb35…4e6842d2`). |
| `extrude_two_sided_signs.f3d` | A Fusion design (CC0-1.0, by tommrazek) of seven two-sided extrudes, each with a stored state. | Copied unchanged from cadmpeg's corpus, `corpus/f3d/` at `main` `8763b86798` (SHA-256 `0678d40f…d49f25`). |
| `joint_revolute_limits.f3d` | A Fusion design (CC0-1.0, by tommrazek) of two components with one extruded body each, joined by a revolute joint. | As above (SHA-256 `b8b10e17…7eb7a`). |
| `joint_revolute_angle_offset_limits.f3d` | A Fusion design (CC0-1.0) of a 40 x 30 x 10 mm box and a 10 mm cube, joined by a revolute joint about Z with the angle offset 20 degrees and the limits -30 to 60 degrees, driven to 25 degrees. Its joint frames are aligned. | Copied unchanged from cadmpeg's corpus, `corpus/f3d/` in cadmpeg PR #5006 (SHA-256 `fa671e24…4e32d63`). |
| `fusion_joint_flipped_offset5_angle30.f3d` | A Fusion design of a 40 x 30 x 10 mm box A at the origin and a 10 mm cube B, with a rigid joint from the middle of B's bottom face to the middle of A's top face: flipped, offset 5 mm, angle 30 degrees. Its joint frames are opposed. Fusion reads B at (18.169873, 8.169873, 15) mm, turned 30 degrees about Z. | Made by script through the Fusion API in a new empty design in Fusion 2706.1.17, exported unchanged, and dedicated CC0-1.0, as `joint_rigid_all.f3d` (SHA-256 `b0c81a12…a48ca926`). |
| `fusion_joint_offset_minus5.f3d` | The same with the joint not flipped, offset -5 mm, angle 0. Its joint frames are aligned. Fusion reads B at (15, 20, 5) mm, upside down. | Made by script through the Fusion API in a new empty design in Fusion 2706.1.17, exported unchanged, and dedicated CC0-1.0, as `joint_rigid_offset_m5.f3d` (SHA-256 `05105979…9b60626a`). |
| `fusion_joint_angle_minus30.f3d` | The same with the joint not flipped, offset 0, angle -30 degrees. Its joint frames are aligned. Fusion reads B at (18.169873, 21.830127, 10) mm, upside down and turned. | Made by script through the Fusion API in a new empty design in Fusion 2706.1.17, exported unchanged, and dedicated CC0-1.0, as `joint_rigid_angle_m30.f3d` (SHA-256 `7df45cd1…a0d2cc82`). |
| `synthetic_cube.ipt` | An Inventor part envelope holding one solid 10 mm cube (one body, six faces) as its ASM kernel stream. | Generated (see below). |
| `synthetic_cube.eprt` | A synthetic eDrawings part holding one solid 10 mm cube (one body, six faces) as a display mesh. | Copied unchanged from cadmpeg, `crates/cadmpeg-codec-edrawings/tests/golden/fixtures/`, written by that crate's synthetic test writer (`UPDATE_GOLDEN_FIXTURES=1`). |
| `synthetic_assembly.easm` | A synthetic eDrawings assembly holding two bodies, three leaf instances, a group nested in a group, a turned shell instance and a display state hiding one instance, all in the one file. | Same folder and writer as `synthetic_cube.eprt`. |
| `synthetic_sw_assembly.easm` | A synthetic eDrawings assembly in the dialect SolidWorks writes directly (stream version 18.00): three bodies, a part two groups deep, a two-body part, a second part re-using that body set, a shell instance taken from another body, a hidden group and a hidden part (default display state), a part hidden by default and a part with a colour override. | Same folder and writer as `synthetic_cube.eprt`, from cadmpeg's eDrawings test builder. |
| `solidworks_cube.sldprt` | A SolidWorks part holding one solid 10 mm cube (one body, six faces) as a Parasolid partition in an authored native envelope, with no feature history. | Generated at cadmpeg `f4f0e51c299a556c3359be91e9e325100c25b0eb` (see below). |
| `body_history.sldprt` | A SolidWorks part with a one-triangle body and an encoder-generated Keywords history summary, deliberately ignored by cadmpeg#2608 because SolidWorks does not store native history there. | Copied unchanged from cadmpeg `892efade6b496a0af7ac409568d4b165644b88d4`, `crates/cadmpeg-codec-sldprt/tests/golden/fixtures/authored_complete_history.sldprt` (introduced in PR #286, commit `3134762abc`). |
| `container_metadata.sldprt` | An authored SolidWorks native envelope with a synthetic metadata token and no geometry. | Generated with cadmpeg's test helpers at the same commit (see below). |
| `core_design_product.FCStd` | A FreeCAD document: exact geometry (five bodies, 22 faces), persistent names, sketch constraints, design properties, a product link and a spreadsheet. | Copied unchanged from cadmpeg's corpus, `corpus/freecad_fcstd/fixtures/` at `main` `377eb82352dd`: authored in FreeCAD 1.1.1 by the cadmpeg project and dedicated CC0-1.0 (`corpus/manifest.toml`, SHA-256 `69c6aa00…989ba`). |
| `design_history.FCStd` | A FreeCAD PartDesign Body with constrained sketches, an additive Pad, a subtractive Pocket and an edge Fillet. | As above (SHA-256 `c71da85e…ea0d7`). |
| `spreadsheet_dimension.FCStd` | A FreeCAD 0.21.2 PartDesign Body with a sketch and a Pad, whose sketch width reads a cell of a spreadsheet that comes last in the document. | Copied unchanged from cadmpeg's corpus, `corpus/freecad_fcstd/fixtures/named_constraint_0.21.2_N11a.FCStd`, dedicated CC0-1.0 (`corpus/manifest.toml`, SHA-256 `73cd885c…7de61`). |
| `product_assembly.FCStd` | A FreeCAD Assembly with groups, nested, array and external occurrences, grounding, and a limited revolute joint. | As above (SHA-256 `b8e0e92c…d8340`). |
| `freecad_preexisting_error.FCStd` | A FreeCAD 1.1.4 PartDesign Body with a sketch, a Pad and a Fillet whose 500 mm radius fails to recompute: FreeCAD saved that Fillet (labelled "Edge rounding") as `Invalid="1"` with an `Error` message. | Authored for this project in FreeCAD 1.1.4 with a short script (a rectangle sketch, a 5 mm Pad, a 500 mm Fillet on two edges) and dedicated CC0-1.0 (SHA-256 `639895849738afbaf930972323b3c73151b6a9f265c1ecb4e29f9616d134a1b4`). |
| `inventor_parameter_expressions.ipt` | An Inventor 2016 part: a 40 x 25 x 30 mm block with two through holes (6 and 12 mm; 25758.85 mm³, one body, eight faces), whose user parameters (`Width` = 40 mm, `Height` = Width / 2, `Hole` = 6 mm) and model parameters `d0` to `d6` carry expressions that read each other. | Purpose-made in Inventor Professional 2016 for CC0 CAD fixtures, with the author fields neutral and the file cleaned of builder names, and dedicated CC0-1.0 (SHA-256 `15c8e413…c53fe`). |

`alibre-cc0/` contains an unchanged CC0-1.0 Alibre Design part from cadmpeg's corpus
(`corpus/alibre/` at `main` `4246c96b3535`, listed in its `corpus/manifest.toml`), authored in
Alibre Design Expert 28.1.1 by the cadmpeg project with the repository GUID and local times
scrubbed in place:

| File | What it is | SHA-256 |
|---|---|---|
| `P01a.AD_PRT` | P01a: a 20 x 30 mm rectangle sketch extruded 10 mm. | `c29e5781a594201b8ed4eec4768f6a99489d66891d4c02eb6428476c020f6f73` |

`freecad-1.1.4-A01/` contains unchanged CC0-1.0 CAD Fixture Recipes booklet 1.30 files,
authored in FreeCAD 1.1.4 (`generated/freecad-1.1.4/manifest.json`):

| File | Recipe and purpose | SHA-256 |
|---|---|---|
| `A01a.FCStd` | A01a: Assembly workbench links to two sibling part documents, with P01a grounded and P02a translated 70 mm along X. | `2538b7c90010aafaecb78df2f948b9994871f76d6f6d21e457ae5527e473b153` |
| `P01a.FCStd` | P01a: box, 6000 mm³; bounds (-10, -15, 0) to (10, 15, 10) mm. | `a306278dd58bb7abb306463887db3df3c032278109358718c5ad3c8b5c103f64` |
| `P02a.FCStd` | P02a: turned part, 62831.8530718 mm³; bounds after A01a placement (40, -30, 0) to (100, 30, 40) mm. | `1a3fbd0781d5468290fcbbba4509c0cd7009286e40b0c257f06d935e0ca0bd82` |

`freecad-1.1.4-N04/` contains unchanged CC0-1.0 CAD Fixture Recipes booklet 1.30
files from the public release
[freecad-1.1.4-recipes-v1.30](https://github.com/dutchman-cad/fixtures/releases/tag/freecad-1.1.4-recipes-v1.30),
asset `freecad-1.1.4-recipes-v1.30.zip`, authored in FreeCAD 1.1.4. The files were copied
from a locally cached copy of that release asset.

| File | Recipe and purpose | SHA-256 |
|---|---|---|
| `N04a.FCStd` | N04a: uniform quadratic periodic sketch B-spline with equal weights and a pad. | `c55205033fe8d9931abcfacf4a827a4feb94b68db1815ff0047fb410d43befdd` |
| `N04b.FCStd` | N04b: a second uniform quadratic periodic sketch B-spline case with equal weights and a pad. | `ff9e07c4aa712b1dbb7686b3d4ee1af7a77942d70ea2de7c63ad12f0a785e12a` |

At the pinned cadmpeg revision, both stop in native sketch decoding because the compact
periodic knot vector is not expanded to CADIR's full vector and corresponding poles.
They record that end-to-end reader gap; periodic mapping tests use synthetic full CADIR.

The three cubes hold `cadmpeg_ir::examples::unit_cube()`, the 10 mm example cube, as fixed in
cadmpeg PR #257 (`main` `f816fb00fb54`): before it, the example's face loops ran clockwise
about their outward normals, so the cube read back inside out (cadmpeg/cadmpeg#255). Each reads
in SolidCraft as a 1000 mm³ solid with six faces, which CI's round-trip job checks.

cadmpeg publishes no Inventor part with geometry, so `synthetic_cube.ipt` was generated from
cadmpeg's own synthetic sources, at cadmpeg `main` `f816fb00fb54`:

1. The `FusionAssetName[Active]/Breps.BlobParts/BREP.generated.smbh` entry of
   `generated_unit_cube.f3d` above: the cube as an `ASM BinaryFile8` kernel stream, written by
   cadmpeg's f3d encoder.
2. That stream wrapped in an Inventor part envelope by cadmpeg-codec-inventor's test fixture
   builder, `primary_envelope_fixture_with_kernel(EnvelopeDeclarations::default(), &stream)`
   (`src/test_support/test_fixtures.rs`).

cadmpeg #589 corrected the SolidWorks coedge layout, so the earlier cube (written at
`892efade6b`) read inside out on later revisions; this one is written with the corrected encoder.

The original SolidWorks cube was regenerated at `f816fb00fb54` in Dutchman PR #42
(`e73c5f0`). cadmpeg PR #286 replaced the old synthetic envelopes with conforming authored
fixtures. The SolidWorks cube is now generated with cadmpeg's own encoder and test helpers
at `f4f0e51c299a556c3359be91e9e325100c25b0eb`:

1. `cadmpeg_ir::examples::unit_cube()` (the 10 mm example cube), prepared as
   cadmpeg-codec-sldprt's test builder `source_less_cube()` does
   (`src/test_support/ir.rs`): body and face names cleared, edge parameter ranges cleared.
2. Planned with `test_support::plan_fixture_with_native_envelope(EncodeInput::new(&ir, None),
   TargetRequest::Inherit)` and written with `write_to`. This helper supplies the authored
   native envelope now required by `SldprtCodec.plan`. The output is deterministic.

`container_metadata.sldprt` uses `test_support::container::outer_header()`, followed by
`make_block(0, "FixtureEnvelopeTokenSource", b"authored envelope fixture")`, wrapped with
`native_envelope_fixture`. These are the same helpers and metadata token used by the
encoder's fixture envelope context. It exercises a readable envelope without geometry,
rather than a malformed directory.

All three SolidWorks fixtures use cadmpeg's public synthetic sources under Apache-2.0.

Format detection tests also construct short byte signatures in Rust: ZIP/OLE markers,
Creo `#UGC:1`/`#UGC:2`, NX `SPLMSSTR`, CATIA `V5_CFV2`, Rhino's archive header,
ACIS text/binary markers, STEP Part 21 and an IGES start record. They contain no design
data and are generated only in temporary test folders. Creo and NX signatures are passed
to cadmpeg's detector; all other suffixes identify the format without reading the contents.
IGES refusal tests use synthetic text and missing files to check that no decoding occurs.
They also generate an empty input, a partial Global section, and Directory records pointing
to an absent Parameter record in Rust. Both path and byte readers retain the same refusal;
section and line diagnostics require IGES decoder support in cadmpeg.

The STEP and Rhino conversion tests generate inputs in temporary folders with the
pinned cadmpeg encoders from `cadmpeg_ir::examples::unit_cube()`. Face names are cleared,
as in cadmpeg's Rhino measured-geometry tests, because that writer does not carry face
names. No generated interchange files are stored here.

`dutchman/tests/all/mcp.rs::inspect_matches_cli_json_for_a_generated_step` also builds
`cadmpeg_ir::examples::unit_cube()` with the pinned cadmpeg STEP encoder in a temporary
folder. It compares the complete CLI inspection report with both MCP report representations;
no external design or stored STEP fixture is used.

The Rhino incomplete-input regression in `tests/all/decode.rs` uses that same encoder-generated
synthetic cube, truncates it at several lengths in memory, and overwrites its header in
memory. It stores no damaged files and copies no external design data.

The circular extrude-extent tests in `dutchman-solidcraft/tests/all/history.rs` build
CADIR in Rust on cadmpeg's example cube, adding generic circle/arc/line trims and
rigid placements. Their engine replay cases construct disc and half-disc sketches.
Dimensions and placements are synthetic and chosen in the test helpers.

### FreeCAD TechDraw pages

`techdraw.FCStd` (4.9 KB) and `techdraw-pages.FCStd` (2.8 KB) were made by running FreeCAD
1.1.4 as an external program on `techdraw.py`, which uses only FreeCAD's public Python
scripting API. They contain only authored synthetic objects: a 30 × 20 × 10 mm box, front
(scale 2) and top views, a length dimension, a two-line annotation, and an authored SVG
template; the second file has two pages with text and templates and no model body. No
installed template or third-party CAD file was copied. The script writes the template itself
and checks the dimension's 30 mm value and the template's title field before saving.

Regenerate with `DUTCHMAN_FIXTURE_OUT=/path/to/output flatpak run
--command=FreeCADCmd org.freecad.FreeCAD techdraw.py`.

### Neutral TechDraw content fixtures

`techdraw.FCStd`, `techdraw-pages.FCStd`,
`cadmpeg-techdraw-views.FCStd`, `cadmpeg-techdraw-dimensions.FCStd`, and
`cadmpeg-techdraw-variants.FCStd` are copied unchanged from cadmpeg
`f63ba7ea67b6cbcf185534d874a0cd7f4ba1f6d6`,
`corpus/freecad_fcstd/fixtures/techdraw*.FCStd` (excluding `techdraw_annotations`).
They are CC0 fixtures authored by `corpus/freecad_fcstd/author_techdraw_fixture.py`
using FreeCAD 1.1.4 through its public scripting interface (version and CC0
dedication recorded in cadmpeg’s `corpus/manifest.toml`). The first two are byte-identical
to the retained draft fixtures; no duplicate copies are stored. They exercise neutral template primitives,
resolved editable text, projected curves, dimensions, and text height.

### Diagnostic log archive tests

`crates/dutchman/tests/all/diagnostics.rs` builds temporary `.f3z` archives from the repository's
`generated_unit_cube.f3d`, with a synthetic `Manifest.json` naming its root and an empty
`DesignDescription.json` graph, following cadmpeg's public `test_support::assembly_test`
recipe at `43fbc10c4910f2c549d7ca79001acb11429aea3f`. These temporary files exercise
anonymous member lists and decode events; no third-party models are used or retained.

Minimum-reproduction checks in `crates/dutchman/src/repro/tests.rs` combine independent
copies of `generated_unit_cube.f3d` in memory, rename their identities, and add a periodic
NURBS use-curve whose range crosses its carrier's stored parameter domain. The 88-finding
case groups several cube regions into one body. These models use cadmpeg's public CADIR
types and the existing synthetic cube only; no additional native design file is stored.
The member-session check wraps two unchanged copies of that cube in a temporary F3Z using
cadmpeg's public synthetic manifest recipe.

The parallel archive reading tests in `crates/dutchman-core/src/decode.rs` build `.f3z`
archives in memory with the same recipe: three unchanged copies of `generated_unit_cube.f3d`,
one member holding a short line of plain text in place of a design, a synthetic
`Manifest.json` naming the root and an empty `DesignDescription.json`, stored and deflated.
For archives whose root places other designs, a copy of the cube gains a synthetic
`RedirectionsStream.dat` with authored `XREF` rows to two unchanged leaf cubes, following
cadmpeg `8460f16`'s public `test_support/assembly_fixture.rs` recipe; the names, identifiers
and lineage strings are placeholders. No archive is written to disk or added to the
repository. The archive link placement regression reuses this synthetic archive to
check that resolved member occurrences remain placed when their original link records
do not repeat a pose; separate placement tests retain explicit decoder refusals.

The on-demand measurement in `crates/dutchman-core/tests/all/archive_parallel.rs` builds larger
archives the same way: a root copy of `generated_unit_cube.f3d` whose synthetic
`RedirectionsStream.dat` places 16 to 255 unchanged leaf copies of the cube, with a
synthetic `Manifest.json` and an empty `DesignDescription.json`, deflated. It writes them
to the system temporary folder only while it runs and deletes them afterwards.

`placed_cubes.sldasm` is generated by `create_solidworks_assembly.py`, using cadmpeg
`6118386f19e0`'s public synthetic block and native envelope helpers
(`cadmpeg-codec-sldprt/src/test_support/container.rs`) and an authored component tree.
It references the synthetic `solidworks_cube.sldprt` twice through an absolute Windows
path, with one rotated and translated placement. Two more references are suppressed and
mirrored, respectively, to exercise cadmpeg's losses. No real assembly supplied its
names, geometry, structure or placements. Regenerate with `python3
crates/dutchman-core/tests/fixtures/create_solidworks_assembly.py`.

`nested_cubes.sldasm` uses the same generator and envelope as `placed_cubes.sldasm`,
with authored references to that synthetic assembly instead of the cube part. It tests
project root selection and recursive resolution; no third-party design supplied its data.

`local_cubes.sldasm` uses that generator with an authored local sub-assembly holder
and an embedded cube reference. It covers matching a local holder's neutral source name
to a saved sub-assembly file when choosing project roots.

## Onshape bundles

`onshape-plate-fillet.onshape-bundle`, `onshape-revolve.onshape-bundle`,
`onshape-hole.onshape-bundle`, `onshape-hole-forms.onshape-bundle` (invented counterbored,
countersunk and tapped blind holes in a 30 × 10 × 10 mm plate, its STEP from SolidCraft CLI
0.44.0), and `onshape-unsupported.onshape-bundle` are synthetic.
`onshape.py` constructs their REST response objects from Onshape's public OpenAPI
schemas (`BTFeatureListResponse-2457`, `BTMSketch-151`, `BTMFeature-134`, and
`BTExportModelBodiesResponse-734`) and the Dutchman bundle v1 specification. It
creates elementary shapes from scratch with SolidCraft CLI 0.40.1 and exports
their exact STEP reference bodies. No Onshape account, real document data, vendor
sample, or third-party design was used. Run `python3 onshape.py` to regenerate, or
`python3 onshape.py --only onshape-hole-forms` for that bundle alone.
The plate is 20 × 10 × 2 mm with one 1 mm vertical-edge fillet; the ring is a full
turn of a 5–10 mm radial rectangle; the hole has a 2 mm bore through a plate below
XY. The unsupported custom feature is a synthetic no-op after the plate.

`onshape-default-plane-regions.onshape-bundle` is generated from scratch by
`onshape-regions.py` with SolidCraft CLI 0.43.0: an invented 20 × 10 mm rectangle
on Top, a construction point, and a 5 mm extrude. Its JSON uses the REST generic
`BTMIndividualQuery-138`, `deterministicIds`, `queryStatement`, and `queryString`
fields, with literal and zlib `qCompressed` records. The query encoder authors
its own dictionary references and topology disambiguation to named sketch curves;
all identifiers and geometry are invented. It includes default features and empty
rollback bodydetails, rather than fabricated sketch faces in bodydetails. No
private query, identifier or geometry is copied. Regenerate with
`python3 onshape-regions.py --cli /path/to/solidcraft-cli`.

The Onshape tests in `src/onshape/tests.rs` and `tests/onshape.rs` also build
synthetic variants in memory: zlib cap queries with booleans, shared-vertex tangent
chains, diameter `length` dimensions, hole `locations` and entry forms, construction
line axes, origin and midpoint relations, assigned-variable symmetric extrudes, and
up-to-next bounds on axis-aligned and slanted synthetic boxes. The slanted box is
built by raising the top vertices linearly along X; no document geometry is used.
All identifiers, dimensions and geometry in those variants were invented for tests.
Custom-feature variants also assign a synthetic namespace to built-in feature types,
omit a custom feature's name, or suppress it. The SolidCraft Onshape tests insert a
synthetic custom feature before a fillet and move its existing rollback selection
response to the fillet's new index. These in-memory bundles test the named frozen-shape
refusal and preservation of the final STEP; they add no captured document data.
`dutchman/tests/onshape.rs` uses a synthetic response client to capture and convert
a sketch-only Part Studio without any STEP request or network connection.
The plugin tests in `crates/dutchman-plugin/src/tests.rs` open
`onshape-plate-fillet.onshape-bundle` and `onshape-unsupported.onshape-bundle`
unchanged through File > Open; they add no new fixture.

### Onshape Derived two-studio bundle

`onshape-derived.onshape-bundle` is generated only by `onshape-derived.py`, using
`onshape.py`'s synthetic OpenAPI-shaped sketch/feature helpers and SolidCraft 0.44.1
for elementary STEP references. It contains a 20 × 10 × 2 mm plate, a second studio's
10 × 5 × 4 mm tool, a whole-studio Derived insert and a cut (300 mm³ remaining).
The Derived reference stores document/version/element IDs directly on its Part Studio
parameter, matching the cadmpeg 0.7.8 reader. The cut stores its explicit
`keepTools: false` choice. Repeated-digit
document/version/element identifiers are invented. No account,
network request, owner design, private dimensions or third-party CAD file is used.
Regenerate only this fixture with `python3 onshape-derived.py --cli /path/to/solidcraft-cli`.

The repeated-carrier tests in `src/onshape/tests.rs` rebuild the default-plane
bundle in memory with a generic ellipse and two solved chords. They encode
intersection-order witnesses independently, including ambiguous endpoints and an
outside region with an unlisted hole. Thin-wall tests in `tests/all/onshape.rs` rebuild
the synthetic plate bundle in memory. No private bundle geometry or identifiers enter
these tests.

The thin-wall writer tests in `dutchman-solidcraft/tests/all/onshape.rs` take only the
STEP member of that synthetic plate bundle, as the final geometry. Their design records
are written in code: a 20 by 10 mm rectangle or a circle of radius 5 mm, a 2 mm
extrusion, and one-sided, symmetric, or unequal wall thicknesses. The circle replay
compares the kernel volume with the analytic annulus volume.

The `onshape_regions.rs` test helper builds a synthetic 20 mm square frame,
circular hole and optional divider meeting the interiors of opposite frame edges.
Reader and writer tests mutate the generated default-plane bundle in memory;
repeated circles and consumers exercise cumulative recovery limits. Arc/ellipse
endpoint and tangent tests construct neutral geometry in code. No private design
geometry or identifiers are used.
Long invented source identifiers also exercise the serialized boundary byte limit.
The isolated-arc and attached-arc cases use invented circular arcs in that same
frame. Disjoint arcs on one carrier and nested carriers exercise separation
certificates; translated contacts use generic large coordinates in code. These
are mathematical constructions, with no private dimensions or geometry copied.

The Onshape P1 admission regressions in `src/onshape/review.rs` and
`src/onshape/tests.rs` edit these code-built bundles in memory. They port generic
cases from cadmpeg commit `6a922b771e`, `crates/cadmpeg-codec-onshape/src/integration_tests/{review,projection}.rs`.
The hole-forms bundle now explicitly states its 118 degree tip angle, shoulder depth
reference, right thread hand and cosmetic presentation, as generated by `onshape.py`;
its synthetic STEP member is unchanged. Missing facts are tested by removing them.
No private design identifiers or geometry are used.

Stored-frame and analytic-proof controls are authored directly in the Rust tests:
translated/rotated planar frames, circle/ellipse lenses, a rounded stadium with
explicit tangent relations, a concave polygon, straight-sided boxes and an
annulus. Missing and contradictory controls are removed or changed in memory.
The very long tangent-line control uses invented coordinates to test numerical
conditioning. These constructions copy no private model geometry or identifiers.

The re-review regressions in `src/onshape/rereview.rs` build bundle ZIPs and JSON
records directly in Rust from the public response shapes. Generic line sketches,
points, a straight edge and a planar face exercise dependency transitions, operand
order, scopes, thread termination, midpoint admission and permissive recovery.
Created-body scope regressions use those same code-built records to distinguish
creation from later modification, unrelated producers, ambiguous creation intervals
and deterministic IDs reused after disappearance.
Additional thin tests extend the generated default-plane bundle in memory with a
synthetic producer and rollback states. No new binary fixture or private design
identifier is used.

The older revolve bundle's deterministic axis has no earlier body-producing feature.
It now intentionally retains a named Native history record; the new code-built tests
supply a separate producer to prove the supported historical-axis case.

The curved hole-entry tests in `dutchman-solidcraft/tests/all/history.rs` build neutral CADIR
in code from `cadmpeg_ir::examples::unit_cube`: a 10 mm box with a 2 mm vertical-edge
fillet and a top-face hole, and a 10 mm plate with two separate 2 mm through holes. Their
feature input samples are authored from those lines, quarter-circle arcs, and circles.
No native design file or external model is used or stored for these tests.

The `spatial_044_*` history tests in `dutchman-solidcraft/tests/all/history.rs` build
neutral CADIR in code on cadmpeg's public synthetic unit cube. They use a square,
a skew quadrilateral, independent spatial lines, points and an arc; no native
CAD file or third-party geometry was added for them.

Closed-circle blend regressions in `dutchman-solidcraft/tests/all/history.rs` use authored
CADIR only, including a hidden synthetic historical wire with exact circular or elliptical
carrier geometry. Writer unit tests cover coincident rims on two bodies and an ellipse
whose source samples coincide with a circle while its replay seam moves independently.

### Stand up fillet regression

`freecad-1.1.4-P04/P04a.FCStd` is the unchanged CC0-1.0 CAD Fixture Recipes P04a
model from the public fixtures project at commit `200abefef33bd206a362e5166f61e07e326e633a`,
`generated/freecad-1.1.4/P04a.FCStd` (booklet 1.30, FreeCAD 1.1.4).
SHA-256: `86a50bb953ba0e6b5e963657dac5173ba297e2f813faca82057a1fca71ede876`.
It is an authored 20 × 30 × 10 mm pad with one R2 vertical-edge fillet: volume
5991.41592654 mm³, bounds (-10, -15, 0) to (10, 15, 10) mm, from that set's
`manifest.json`. The component harness maps and replays its fillet with Stand up.

Linked-component completeness tests in `dutchman-core/src/lib.rs` use synthetic
CADIR product definitions and occurrences on `generated_unit_cube.f3d`. They cover
unresolved links and embedded component geometry without additional native files.

The `unproven_positions_in_a_flattened_design_override_verified_replay` unit test
builds three synthetic component definitions around copies of the generated unit
cube's body, with overlapping stored frames and no expanded occurrences. Reader
findings are constructed in code; no archive from a user is used. The
`unproven_positions_account_for_bodies_without_occurrences` unit test adds one
synthetic body and an uninstantiated definition to the authored Inventor cube.
These tests add no fixture files.

## Fusion tool library

| File | What it is | Where it came from |
|---|---|---|
| `fusion_tool_library_cc0.json`, `fusion_tool_library_cc0.tools` | One Fusion tool library of 11 tools (mills, drill, tap, thread mill, and four turning tools, millimetres and inches), as a `.json` export and as a `.tools` archive. | Made from scratch in Autodesk Fusion for Dutchman's tests, 2026-11-22; no tool copied from Autodesk's sample libraries; CC0 1.0. |

`electronics-smoke.kicad_pcb` is a synthetic rectangular board written for the release packaging smoke check, with generic dimensions and no third-party design data. It declares the KiCad 9 format version supported by the bundled electronics module.

Send to App tests (`crates/dutchman/tests/all/from_solidcraft.rs` and
`crates/dutchman-gui/tests/all/send_to_app.rs`) build their own generic source bytes,
minimal design ZIP, provenance mark and link records in temporary folders. Window
screenshots use synthetic English and German bracket names. No external CAD files
or private design dimensions are used.

Progress hierarchy tests compose copies of `synthetic_cube.ipt` in memory into a
nested assembly. The desktop progress screenshot test similarly composes the
existing `design_history.FCStd` model and captures an actual mapping event; no
additional native fixture is stored. English and German names are synthetic.

The board model-source report fixture at `crates/dutchman-gui/tests/fixtures/board-models.json`
is synthetic metadata written for presentation tests, with invented counts and generic labels.
It contains no native CAD bytes or third-party geometry.

`electronics-0.1.4.json` is the trimmed package manifest supplied by the owner from electronics PR #200 for `user-like.kicad_pcb`, a synthetic KiCad 10 board with stock footprints. Only model entries, part names/model sources and package model-source metadata are retained; no geometry or native board bytes are copied.

`electronics-0.1.4-missing.json` is the same synthetic sample read by the supplied module in this lane with `--bodies file`, without a KiCad model library installed and without reproducible-run options. It retains only the same metadata fields; it exercises explicit null fallbacks (normalized to absent in reports), three stand-ins and four missing models. No geometry or native board bytes are copied.

The GUI's Onshape STEP-save tests build temporary ZIP bundles in Rust
(`crates/dutchman-gui/src/onshape.rs` and `src/app.rs`): a synthetic manifest and
opaque synthetic STEP attachment bytes, with and without the attachment. No CAD
file from another source is used or stored for these tests.

The through-next extrusion regressions in `dutchman-solidcraft/tests/all/history.rs`
use generic box input faces built in code. A refusal regression uses
`generated_unit_cube.f3d` as its stored final geometry; its generation is recorded
above. No member geometry or member file bytes are used.

The Fusion mesh placement writer cases in `dutchman-solidcraft/tests/all/assembly.rs`
build synthetic CADIR triangles in code alongside the existing synthetic Inventor
cube. Their generic translations and rotations model the decoded document-coordinate
contract; they contain no native Fusion file or third-party geometry. Native Fusion
Move/Align decoding is not exercised by these cases.

`fusion_tool_mapping_contract.json` was hand-authored for issue #960 using generic
flat end mills and a radius mill; it contains no copied library or design data.
The paired metric/inch tools express identical dimensions and feeds. Their holders
explicitly use millimeters. The unsupported tool and populated ramp/coolant fields
exercise named conversion losses. This is a regression contract, not schema evidence.

`openscad/` holds OpenSCAD scripts written for these tests, each dedicated to the public
domain (CC0-1.0) in its first line. None uses a library or another file; their expected volumes
are worked out by hand in `crates/dutchman-solidcraft/tests/all/openscad.rs`.

| File | What it is |
|---|---|
| `cube_with_hole.scad` | A 20 x 30 x 10 block with a round hole (radius 4) cut through it by a `difference`; four top-level variables. |
| `parameterized_cylinder.scad` | A cylinder whose radius and length are variables. |
| `extruded_polygon.scad` | A concave L-shaped `polygon` run through `linear_extrude`, its height a variable. |
| `polygon_with_hole.scad` | A square `polygon` with a square hole, given by two `paths`, run through `linear_extrude`. |
| `revolved_square.scad` | A `square` moved off the axis and run through `rotate_extrude`: a ring. |
| `circular_pattern.scad` | A disc with six holes cut by a `for` loop that rotates by 60 degrees. |
| `transform_stack.scad` | A cube turned 45 degrees about Z and a cube turned 90 degrees about Y, each under a `translate`. |
| `hull_of_parts.scad` | A `hull` of a cube and a sphere: a construct the reader does not evaluate. |
| `intersection_of_cube_and_sphere.scad` | A cube cut down by a sphere with `intersection`. |
| `nested_difference.scad` | A `difference` whose tool is itself a `difference`. |
| `linear_pattern.scad` | Four cubes made by a `for` loop that translates by 8 mm. |
| `cones.scad` | Two cones, one pointed at the top and one at the base. |

`fusion_tool_mapping_contract.json` was hand-authored for issue #960 using generic
flat end mills and a radius mill; it contains no copied library or design data.
The paired metric/inch tools express identical dimensions and feeds. Their holders
explicitly use millimeters. The unsupported tool and populated ramp/coolant fields
exercise named conversion losses. This is a regression contract, not schema evidence.

`openscad/` holds OpenSCAD scripts written for these tests, each dedicated to the public
domain (CC0-1.0) in its first line. None uses a library or another file; their expected volumes
are worked out by hand in `crates/dutchman-solidcraft/tests/all/openscad.rs`.

| File | What it is |
|---|---|
| `cube_with_hole.scad` | A 20 x 30 x 10 block with a round hole (radius 4) cut through it by a `difference`; four top-level variables. |
| `parameterized_cylinder.scad` | A cylinder whose radius and length are variables. |
| `extruded_polygon.scad` | A concave L-shaped `polygon` run through `linear_extrude`, its height a variable. |
| `polygon_with_hole.scad` | A square `polygon` with a square hole, given by two `paths`, run through `linear_extrude`. |
| `revolved_square.scad` | A `square` moved off the axis and run through `rotate_extrude`: a ring. |
| `circular_pattern.scad` | A disc with six holes cut by a `for` loop that rotates by 60 degrees. |
| `transform_stack.scad` | A cube turned 45 degrees about Z and a cube turned 90 degrees about Y, each under a `translate`. |
| `hull_of_parts.scad` | A `hull` of a cube and a sphere: a construct the reader does not evaluate. |
| `intersection_of_cube_and_sphere.scad` | A cube cut down by a sphere with `intersection`. |
| `nested_difference.scad` | A `difference` whose tool is itself a `difference`. |
| `linear_pattern.scad` | Four cubes made by a `for` loop that translates by 8 mm. |
| `cones.scad` | Two cones, one pointed at the top and one at the base. |

`fusion_tool_mapping_contract.json` was hand-authored for issue #960 using generic
flat end mills and a radius mill; it contains no copied library or design data.
The paired metric/inch tools express identical dimensions and feeds. Their holders
explicitly use millimeters. The unsupported tool and populated ramp/coolant fields
exercise named conversion losses. This is a regression contract, not schema evidence.

`openscad/` holds OpenSCAD scripts written for these tests, each dedicated to the public
domain (CC0-1.0) in its first line. None uses a library or another file; their expected volumes
are worked out by hand in `crates/dutchman-solidcraft/tests/all/openscad.rs`.

| File | What it is |
|---|---|
| `cube_with_hole.scad` | A 20 x 30 x 10 block with a round hole (radius 4) cut through it by a `difference`; four top-level variables. |
| `parameterized_cylinder.scad` | A cylinder whose radius and length are variables. |
| `extruded_polygon.scad` | A concave L-shaped `polygon` run through `linear_extrude`, its height a variable. |
| `polygon_with_hole.scad` | A square `polygon` with a square hole, given by two `paths`, run through `linear_extrude`. |
| `revolved_square.scad` | A `square` moved off the axis and run through `rotate_extrude`: a ring. |
| `circular_pattern.scad` | A disc with six holes cut by a `for` loop that rotates by 60 degrees. |
| `transform_stack.scad` | A cube turned 45 degrees about Z and a cube turned 90 degrees about Y, each under a `translate`. |
| `hull_of_parts.scad` | A `hull` of a cube and a sphere: a construct the reader does not evaluate. |
| `intersection_of_cube_and_sphere.scad` | A cube cut down by a sphere with `intersection`. |
| `nested_difference.scad` | A `difference` whose tool is itself a `difference`. |
| `linear_pattern.scad` | Four cubes made by a `for` loop that translates by 8 mm. |
| `cones.scad` | Two cones, one pointed at the top and one at the base. |

`tests/alibre.rs` authors a synthetic CFB envelope with only an unrelated `STEP`
stream, without the required `SAB_DATA` ACIS body and `STEP_DATA` feature model.
It checks refusal guidance, not geometry decoding. The decode unit tests check
Dutchman's history-loss note directly. No Alibre design or private geometry is copied.

The issue #858 regression in `src/assembly.rs` builds a neutral Fusion occurrence graph
in code around the existing synthetic cube (`nested` helper). Its holder and two repeated
children have generic translations and right-angle rotations; expected world transforms
are calculated independently. No geometry, names or dimensions from the issue attachment
are included. This tests assembly projection, not native Fusion decoding or STEP agreement.

The checkpoint batching regression in `dutchman-solidcraft/src/checkpoint_tests.rs` reads
`generated_unit_cube.f3d` above and overlays generic synthetic feature IDs and checkpoint
measurements. It compares batched rollback answers with isolated prefix answers, including
missing measurements and evaluator failures. No member-file geometry or names are used.

`fusion_tool_mapping_contract.json` was hand-authored for issue #960 using generic
flat end mills and a radius mill; it contains no copied library or design data.
The paired metric/inch tools express identical dimensions and feeds. Their holders
explicitly use millimeters. The unsupported tool and populated ramp/coolant fields
exercise named conversion losses. This is a regression contract, not schema evidence.

`openscad/` holds OpenSCAD scripts written for these tests, each dedicated to the public
domain (CC0-1.0) in its first line. None uses a library or another file; their expected volumes
are worked out by hand in `crates/dutchman-solidcraft/tests/all/openscad.rs`.

| File | What it is |
|---|---|
| `cube_with_hole.scad` | A 20 x 30 x 10 block with a round hole (radius 4) cut through it by a `difference`; four top-level variables. |
| `parameterized_cylinder.scad` | A cylinder whose radius and length are variables. |
| `extruded_polygon.scad` | A concave L-shaped `polygon` run through `linear_extrude`, its height a variable. |
| `polygon_with_hole.scad` | A square `polygon` with a square hole, given by two `paths`, run through `linear_extrude`. |
| `revolved_square.scad` | A `square` moved off the axis and run through `rotate_extrude`: a ring. |
| `circular_pattern.scad` | A disc with six holes cut by a `for` loop that rotates by 60 degrees. |
| `transform_stack.scad` | A cube turned 45 degrees about Z and a cube turned 90 degrees about Y, each under a `translate`. |
| `hull_of_parts.scad` | A `hull` of a cube and a sphere: a construct the reader does not evaluate. |
| `intersection_of_cube_and_sphere.scad` | A cube cut down by a sphere with `intersection`. |
| `nested_difference.scad` | A `difference` whose tool is itself a `difference`. |
| `linear_pattern.scad` | Four cubes made by a `for` loop that translates by 8 mm. |
| `cones.scad` | Two cones, one pointed at the top and one at the base. |

The CLI fixture `crates/dutchman/tests/fixtures/mech-layer-kinds.layers.json` is the
electronics module's layer report (after 0.3.0, with its 3D body counts) for our CC0 `mech-layer-kinds.PcbDoc`
Altium test board, supplied with the layer-table task. Its neighboring `.txt`
file records the expected terminal table; no native board bytes are included.
`vias-blind-buried.layers.json` beside it is the module's report (with its via counts, after
0.3.0) for our CC0 `vias-blind-buried.PcbDoc` Altium test board.

The move-face design-port tests build scope, selection, and evaluation records in code.
The cross-crate parity test uses `cadmpeg_ir::examples::unit_cube()` for synthetic topology
and adds generic offset, translation, and rotation motions. No external CAD files are used.
The Fusion `design_sketch_constraints.f3d` CLI regression contains a synthetic sheet that
cannot be restated as an importable body; it is not a Solid Edge sketch-only part.
The design dress-up reader tests construct their input evaluation geometry with
`cadmpeg_ir::examples::unit_cube` at the workspace pin. Draft and shell selections,
parameters, timelines and evaluations are synthetic and built in the tests.
The assembly variants in `tests/onshape.rs` are ZIP bundles built in memory from the
public synthetic `onshape-plate-fillet.onshape-bundle` above. They duplicate that
studio under two invented element IDs and add invented instances, a quarter-turn,
and optional missing references. No private document contributes geometry, names,
identifiers or dimensions.

Alibre assembly fixtures in `alibre-asm-cc0/` are copied from cadmpeg’s public
`corpus/alibre`; dimensions, authorship, and SHA-256 hashes are recorded in that
directory’s README, carried by Dutchman commit 631d9775 (PR #1569).

The unused coordinate-frame regression in `dutchman-solidcraft/tests/helpers.rs`
builds typed design records in code over `cadmpeg_ir::examples::unit_cube()` at the
workspace pin: a 10 mm square pad and an independent resolved frame. The FreeCAD
prefix regressions in `dutchman-freecad/src/tests.rs` give copied reference sketches
their own design identities, owners and entities; their topology is the same generated
example cube. These inputs contain no third-party design data.

The code-built bundles in `src/onshape/rereview.rs` reuse only the STEP export
from `onshape-default-plane-regions.onshape-bundle` as synthetic final geometry.
Their feature responses and historical body-detail snapshots are built independently
in code. The STEP member has the same synthetic origin documented above.

The point-to-coordinate-frame helper regression also uses the in-code 10 mm pad
above. Its resolved frame explicitly picks the synthetic datum point through a
design-layer datum reference; it does not depend on a legacy FreeCAD reader's
object links. The long-note CLI regression supplies a typed synthetic `Report`
to the public note renderer; no CAD diagnostic fixture is needed for that check.

The CLI partial-history advice and low-memory history regressions build their
inputs in code from the synthetic `onshape-unsupported.onshape-bundle` above.
They preserve the sketch/extrude records and exact STEP reference; the low-memory
variant removes only the unsupported suffix from the synthetic feature response.
The tests assert that cadmpeg supplies typed sketch/extrude design records before
checking advice or retained-history visibility. No private geometry is used.

The missing-source subshape-binder regression in `dutchman-solidcraft/tests/helpers.rs`
uses the same synthetic typed pad, with a source-native binder record and an explicit
sketch-plane datum pick. It supplies no resolved binder source geometry, so the
original helper refusal is checked independently of FreeCAD object decoding.

The historical-face assembly metadata regression authors its rectangular region
with an independent synthetic typed design consumer in `assembly.rs`. This makes
the profile index explicit without relying on the removed legacy model profile
table. Its dimensions, entities and placements are constructed entirely in code.

The Onshape spline-domain regression builds its four-pole polynomial curve in
code. It checks source-domain admission on the retained geometry adapter, then
constructs typed design records to check projection of the complete knot domain
and native fallback for a rejected trimmed source curve.

The FreeCAD MCP/CLI contents parity regression uses the existing public CC0
`freecad-1.1.4-A01/P01a.FCStd` recipe above. It is copied unchanged to the test's
project folder; no native object summaries are manufactured or edited. Its
feature-count/verdict, CLI parity and no-output/no-evaluator assertions remain.

The attachment-frame regression in `onshape/tests.rs` authors its plane, support
and rectangular sketch in code. It tests the retained source frame adapter and
then typed design projection, preserving translated placement and native fallback
for absent, contradictory and off-plane source frames.

The baseline plane-and-selected-region regression in `onshape/tests.rs` now
constructs its sketch and extrusion through typed design records. Each rectangular
side is selected as a full-span fragment so the check retains a four-edge trimmed
boundary, the resolved XY plane and a synthetic 5 mm extrusion depth.

The unresolved-variable dimension regression authors its typed timeline and native
constraint in code. Source quantity admission checks the unresolved latest binding;
projection checks that the refused dimension has no fabricated parameter, while
an inactive depth leaves a through-all extrusion unchanged. Source codec variable
resolution is separate from these core admission and projection checks.

The next-face coverage regression projects a synthetic typed rectangular sketch
before calling the retained complete-profile admission checker. Its target planes
retain the original missing-boundary-evidence cases; a closed profile and supported
ADD operation are checked first so refusal exercises target coverage. A typed
native operation separately verifies fallback and neutral validity.

Region resolver unit fixtures in `design_history/sketch.rs` and
`design_history/loft/tests.rs` supply synthetic circles and lines deserialized as
cadmpeg typed planar sketch entities. Whole-loop, hole and consumer selections
therefore have real carriers; the resolved-interval unit case checks that its
partial carriers remain trimmed rather than becoming whole sketch profiles.

The repeated-sketch assembly recipe preserves historical-face selections as typed
native text picks containing the complete synthetic operand (state, face IDs and
fallback names). An empty native placeholder cannot exercise historical-face
metadata recovery. The regression checks the projected operand before slicing and
retains all original sketch-ownership and face-fallback assertions.

Cross-stream blend state fixtures name their producing feature as a typed
feature-result target, retaining the same resolved historical edge. Native
selection locators have a separate schema and are not interchangeable with
arbitrary codec/text objects. Validation assertions remain strict and put their
diagnostic rules before the large entity census in CI failure output.


The `solidworks_outside_datum_model` helper in
`dutchman-solidcraft/tests/history.rs` builds synthetic CADIR in code: a 30 × 20 × 10 mm
block, a centered 10 × 6 mm outside cut 4 mm deep, and, separately, a 4 mm bore
started on a datum 3 mm above the top face. No native CAD file is used.

The `shell_box` helper in `dutchman-solidcraft/tests/history.rs` constructs synthetic
CADIR for a 30 × 20 × 10 mm box with an open top, using the unit-cube history
helper and resized sketch and historical face coordinates. It tests inward,
outward, both-sided, and unstated shell directions; no native file is copied.

Outside-cut bounds regressions also construct selected-loop profiles and two-sided stock
in code using the same generic block fixture; no CAD files are added.


The CLI test `convert_all_reports_case_insensitive_output_collisions_on_every_platform`
generates two OpenSCAD cuboids in code with generic dimensions, in separate input folders.
It adds no fixture files.

The incomplete STEP tests in `tests/all/decode.rs` generate
`cadmpeg_ir::examples::unit_cube()` through cadmpeg's STEP AP214 encoder entirely
in memory. They cut the resulting text halfway through DATA or immediately
before `END-ISO-10303-21;` and check that main's permissive reader retains
recoverable faces. Reader refusals and their recovery advice are covered separately
by the cause-and-line unit test. No fixture file or external design is used.

The Solid Edge incomplete-input tests in `../decode.rs` author their bytes entirely
in memory: prefixes of the compound-file signature and a 512-byte version-3
compound-file header with independently damaged signature, byte order, or sector
size. They contain no native design and use no external fixture.

The SolidWorks incomplete-file tests in `tests/all/decode.rs` cut
`solidworks_cube.sldprt` at several byte counts. Storage-header damage tests use
an authored 512-byte compound header with damaged signature, byte order, or sector
size; the cube now uses a native envelope rather than compound storage. No native
files are added.

The Onshape bundle recovery tests in `src/onshape/tests.rs` build ZIP containers in
memory with an empty JSON manifest or a text attachment, then cut off the archive
or omit the manifest. They use no downloaded documents or CAD geometry.

The incomplete Inventor input regressions in `tests/all/decode.rs` cut
`synthetic_cube.ipt` at several lengths and damage its compound-file byte-order
marker in memory. They use only the generated synthetic fixture listed above;
no additional native files are stored.

### FreeCAD input error containers

`tests/freecad_input_errors.rs` builds ZIP containers and minimal two-object
`Document.xml` content in code. Its present shape is `Box.Shape.brp` from the
CC0 `core_design_product.FCStd` fixture documented above; the second shape is
intentionally absent. The non-ZIP and missing-document inputs are built entirely
in code. No additional CAD files are stored.

The CLI test `empty_and_truncated_inputs_give_recovery_advice` creates zero-byte
files, authored STEP and ZIP header prefixes, an authored OLE signature for `.par`,
and 32-byte prefixes of `solidworks_cube.sldprt` and `synthetic_cube.ipt` above.
These are generated in the test directory; no private designs are used.

The CLI watch inbox lifecycle tests build small OpenSCAD scripts (`cube([2, 3, 4]);`)
and unreadable archive placeholders in temporary directories. These synthetic inputs
exercise settling, renames, deletion, output-name collisions, and Unicode paths.

The `from_solidcraft` tests in `dutchman-gui/src/send_to_app.rs` generate minimal
SolidCraft ZIPs with `container.json` and an empty `document.json`, including a
synthetic future container format, plain text named `.sc`, and Unicode paths.
The desktop interaction tests also generate these minimal containers in code.

The repro JSON golden in `crates/dutchman/tests/golden/repro-anonymous.json` is generated
by `repro::tests::repro_anonymous_json_golden` from `seam_model(1)`: copies of the
synthetic `generated_unit_cube.f3d` with an in-memory periodic NURBS use-curve range
crossing its carrier domain. No private design is used. Version strings alone are
normalized. Refresh with `DUTCHMAN_UPDATE_GOLDEN=1` when running that test.

The contents JSON golden in `crates/dutchman/tests/golden/contents.json` is produced
entirely in code by `contents_json_matches_golden`, using cadmpeg's public
`examples::unit_cube()` with a synthetic body name, parameter, and mapping verdict.
No native design file is used.
Project ZIP path safety tests in `crates/dutchman-web/src/upload.rs` build their ZIPs
in code with `zip::ZipWriter`, using arbitrary entry names and short text payloads.
They contain no CAD designs.

The `convert_all_keeps_flattened_duplicate_names_and_reports_each_output` CLI test
copies `generated_unit_cube.f3d` above unchanged into two temporary subfolders
to exercise colliding output names. No additional CAD fixture is stored.
The convert-all selection examples in `docs/guide.md` are tested in
`crates/dutchman/src/batch.rs` with temporary folders and empty files created
in code. These synthetic path-only inputs are never decoded as CAD files.

`tests/alibre.rs` also truncates in-memory copies of `alibre-cc0/P01a.AD_PRT`
and replaces its header signature with zeros to check incomplete-file messages.
No modified native files are stored.
The `assembly::solidworks` missing-part regression builds minimal synthetic CADIR references
in code and uses empty placeholder paths with a test decoder returning `solidworks_cube.sldprt`.
It adds no native assembly fixture or third-party design.
CATPart recovery tests cut the synthetic `V5_CFV2` signature above at every byte and
replace each header byte with zero in memory. They contain no design data and add no
native files. A complete public CATPart fixture is not present in this worktree.
The incomplete-bundle regression in `tests/onshape.rs` rebuilds the synthetic
`onshape-derived.onshape-bundle` and `onshape-plate-fillet.onshape-bundle` archives
in memory, removing reference members or truncating the root features response.
It uses no external CAD data.
The SolidCraft `end_to_end::step_input_units_keep_their_size_in_mm`
test generates STEP from `cadmpeg_ir::examples::unit_cube()` at runtime. It changes
only synthetic unit declarations to exercise millimeters, meters, conversion-based
inches (25.4 mm), and an unspecified length unit. No external design is used.
The test reads the embedded STEP payload back through cadmpeg and checks its extent
in millimeters, using the example cube's current 10 mm side length. Unit reporting is not asserted until the STEP reader exposes the
declared unit and any default assumption.

The STEP no-shapes conversion regression authors a product and a point
in code and uses a recording writer. It adds no external design or fixture.
STEP length-unit regressions in `dutchman-solidcraft/src/step.rs` build a unit cube
with `cadmpeg_ir::examples::unit_cube()` and cadmpeg's AP214 encoder entirely in
memory. They replace its millimeter declaration with meters or a conversion-based
inch declaration, adding a synthetic millimeter conversion measure. The unmapped
unit case uses an authored context-dependent unit named `workshop_length`.
No external STEP file or design is used.


`../freecad_omissions.rs` builds minimal FreeCAD ZIP documents in memory from
Document.xml strings authored for issue #919. They cover sketch references,
spreadsheet aliases, expressions, and Assembly3/Assembly4 markers. No external
CAD file supplies their contents.

`tests/onshape_design.rs` builds assembly bundles in memory by duplicating the
synthetic Part Studio members above and adding invented instances, references and
occurrence transforms. These regressions originate in #1711; no captured CAD
design or network response is used.

The truncated-script tests in `src/openscad.rs` build synthetic OpenSCAD text inline:
an unclosed module body, an unterminated string, and a call ending after an argument's
equals sign. No external designs or files are used.

The written reproduction-kit privacy test in `crates/dutchman/src/repro/tests.rs` uses
`seam_model`, built from `generated_unit_cube.f3d` with synthetic repeated bodies,
private-name sentinels, and a generated periodic NURBS use-curve. All names, paths,
and dimensions are invented in code; no additional native file is stored.

The unread split option tests in `dutchman-solidcraft/tests/all/history.rs` build 10 mm boxes
from `cadmpeg_ir::examples::unit_cube()`, halved in height by body transforms, with synthetic
design operations and recorded states. No external CAD files are used or stored.

Imported-base face-extrude checkpoint tests construct a generic cube and timeline in
`crates/dutchman-solidcraft/tests/all/history.rs`, with a later extrude and an optional
design evaluation after the earlier face extrude. Recorded evaluator responses are
synthetic. Core after-state tests build empty topology records in code; no native
files or private design data are used.

The crossing-outline test in `tests/onshape_design.rs` redraws the sketch of the code-built
plate bundle above as two overlapping rectangles, and as a bow tie, with invented sizes. Its
sketch-region query has the spelling Onshape stores for a whole sketch.
