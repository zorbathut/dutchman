# Formats

`dutchman formats` lists what this build reads and converts. **Reads** says whether a
format's geometry can be read today; **Level** is cadmpeg's published headline level on its
format-support ladder (`L0`–`L9`); each conversion's own report says what that file kept.
The desktop app's **Formats** list shows the same and explains the level codes.
The **Designs** input row shows only the plain reader status.

<!-- formats: generated from dutchman formats --markdown -->
| Format | Files | Reads | Level | Converts |
|---|---|---|---|---|
| Fusion archive | `.f3d` | Reads geometry | L5 | Geometry; feature history when every feature maps; components and mapped joints |
| Fusion multi-document archive | `.f3z` | Reads geometry | L5 | As a Fusion archive, with referenced designs merged in by cadmpeg |
| Inventor part | `.ipt` | Reads geometry | L3 | Geometry; feature history when every feature maps |
| Inventor assembly | `.iam` | Reads geometry | L3 | Placed parts and sub-assemblies, read from their files in the project |
| SolidWorks part | `.sldprt` | Reads geometry | L4 | Geometry; feature history editable up to the first feature that doesn't map yet |
| SolidWorks assembly | `.sldasm` | Reads geometry | L4 | Placed parts and sub-assemblies, read from their files in the project; mates that together fix a rigid, revolute, or slider joint |
| FreeCAD document | `.FCStd` | Reads geometry | L5 | Geometry and components; feature history and joints when they map |
| CATIA part | `.CATPart` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| Creo part | `.prt`, `.prt.N` | Reads geometry | L1 | Geometry; solids and surfaces SolidCraft can import |
| NX part | `.prt` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| Creo View | `.pvz` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| eDrawings part | `.eprt` | Reads geometry | L2 | Flat-faceted solids rebuilt from the display mesh; no exact curved surfaces, no feature history |
| eDrawings assembly | `.easm` | Reads geometry | L2 | Flat-faceted solids rebuilt from the display mesh, with part placements and names from the one file; no exact curved surfaces, no feature history |
| Alibre Design part | `.AD_PRT`, `.AD_SMP` | Reads geometry | L4 | Geometry; sketches and extrusions as editable history where they map |
| Alibre Design assembly | `.AD_ASM` | Reads geometry | L4 | Placed components with their grounding, constraints as joints, and configurations, read from the part files beside the assembly; the parts' sketches and extrusions as editable history where they map |
| Rhino | `.3dm` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| ACIS | `.sat`, `.sab`, `.smt`, `.smb` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| STEP | `.step`, `.stp` | Reads geometry | L8 | Geometry through STEP; solids and surfaces SolidCraft can import |
| Onshape bundle | `.onshape-bundle` | Reads geometry | L4 | A root Part Studio plus its captured Derived studios, downloaded with CAD Lifeboat and converted offline; geometry and editable history where features map; assembly instances at their saved positions; fastened, revolute, and slider mates as joints |
| IGES | `.igs`, `.iges` | Recognized, not converted | – | Import it in SolidCraft directly (File > Import) |
| OpenSCAD script | `.scad` | Reads geometry | – | Top-level variables as parameters and the solids as editable history: boxes, cylinders, cones, spheres, extrusions, revolves, patterns, and booleans, with true circles; constructs SolidCraft has no feature for are named in the report |
| Circuit board | `.PcbDoc`, `.PrjPcb`, `.kicad_pcb`, `.circuit.json`, `.tsx` | Reads geometry with the electronics module | – | Placed parts and flat board layers, through the bundled electronics module (`dutchman-electronics`, bundled with the app and command-line packages; Altium boards and projects, KiCad 9 and 10 boards, file version 20241229 or later; tscircuit boards, `.tsx` built with the tscircuit CLI (`tsci`) when no saved export is available; recognized Gerber fabrication ZIPs) |
| Unidentified part (Creo or NX) | `.prt` | Recognized, not read yet | – | Not yet |
| Inventor drawing | `.idw` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| SolidWorks drawing | `.slddrw` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| Fusion drawing | `.f2d` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| DWG drawing | `.dwg` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| DXF drawing | `.dxf` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| Solid Edge drawing | `.dft` | Recognized, but reading its sheets isn't supported yet. The report lists what was found. | – | A report of what was found; reading the sheets and views isn't supported yet, so no drawing is written |
| Solid Edge part | `.par` | Reads geometry | L2 | Geometry; the feature history isn't read yet, so no history is written |
| Solid Edge sheet-metal part | `.psm` | Reads geometry | L2 | Geometry; the feature history isn't read yet, so no history is written |
| Solid Edge assembly | `.asm` | Reads geometry | L2 | Placed parts and sub-assemblies, read from their files beside the assembly or in the project; assembly relationships aren't supported yet, so no joints are written |

FreeCAD TechDraw pages are written into the converted SolidCraft design as a drawing (sheets and views), and also convert to DXF (`--to dxf`): page curves, dimension labels, annotations, and templates, with unsupported content reported as Dropped.

Fusion tool libraries (`.tools`, `.json`) also convert to CamCraft's `.camtools` (`dutchman library.tools`): tool geometry, holder, and cutting data, with every tool and field CamCraft has no place for named in the report. See docs/camcraft-tools.md.

Output is a SolidCraft design (`.sc`), or, experimental, a FreeCAD rebuild macro (`.FCMacro`, `--to freecad`).
<!-- /formats -->

Resolved Inventor origin datums retain their literal origin-folder and visibility flags
as provenance; these display flags do not change their resolved construction geometry.

Resolved Creo datum planes can be projected into feature history. The provenance-only
`creo:row_classes`, `creo:parents`, `creo:parent_feature_ids` and `creo:schema_class` native options are retained as an Info note naming
the keys. Datum links and other native options stop projection with a named reason;
unresolved datum geometry is not supported yet.

An extrude of a whole Creo sketch is rebuilt when the sketch's solved lines and arcs form a
closed outline. Helper entities, such as the ends of reference axes, don't count as part of
the outline. An outline with unsolved curves, or one drawn together with text, stops
that feature.

## How formats are recognized

- Formats with geometry readers convert through STEP; Fusion, Inventor, and FreeCAD also
  keep feature history where it maps (see [Feature history](history.md)).
- Creo and NX share `.prt` and are told apart by their contents; numbered saves (`.prt.N`)
  are recognized too. A folder conversion keeps only the highest `.prt.N` of each part and
  reports the older ones as skipped; `bracket.prt.7` writes `bracket.sc`, and an existing
  output for a numbered save is kept unless you choose another path (or `--force` for one
  file).
- Inputs without a geometry reader are refused with exit 1. IGES (`.igs`, `.iges`) is
  refused before decoding, in single files and folders alike: "Dutchman doesn't convert
  IGES yet: open it in SolidCraft directly (File > Import)."
- OpenSCAD scripts (`.scad`) are evaluated by a built-in reader and written as SolidCraft
  parameters and features, not through STEP. See [OpenSCAD](openscad.md).
- Circuit boards are read by `dutchman-electronics`, included beside the program in every
  Dutchman download since 0.4.0. It reads Altium boards (`.PcbDoc`) and projects (`.PrjPcb`),
  and KiCad 9 and 10 boards (`.kicad_pcb`, file version 20241229 or later). For older KiCad
  boards, open them in KiCad 9 or 10 and save. Settings can update the module into your
  per-user modules folder. See [Modules](modules.md#how-dutchman-finds-and-runs-a-module).
- tscircuit boards are circuit boards too: a `.circuit.json` (or the `circuit.json` that
  `tsci build` saves under `dist/`) or a `.tsx` board file. A plain `.json` file is a board only
  when the module says so from its contents; every other `.json` is left alone. A `.tsx` file
  uses its project's saved build, or runs the tscircuit CLI (`tsci`) to export one, which needs
  the CLI installed and may take up to five minutes. Without the CLI, export a `.circuit.json`
  yourself. See [Modules](modules.md#tscircuit-boards).
- A recognized format whose geometry has no solids or surfaces SolidCraft can import says so.

## Drawings

Drawing files are accepted everywhere models are: the desktop app (picker and drop),
`convert`, `convert-all`, watch mode, and the batch lists. Each one gets a result and a
report with a `drawing` section ([JSON reports](json.md#drawings-additive-to-dutchmanconvert1)),
and none is skipped without one. The format is checked against the file's contents, not
only its suffix.

| Drawing | Files | Level today |
|---|---|---|
| FreeCAD TechDraw | pages inside `.FCStd` | Sheets (paper size) and views (direction, scale, place) are written as a SolidCraft drawing inside the converted `.sc`, drawn from that model. Projection groups are written as projected views of their front view, with the drawing's first- or third-angle projection. Free text annotations are written as notes on their sheet. Dimensions, rich text annotations, balloons, section, and detail views are reported as not written. |
| Inventor | `.idw` | Accepted and identified; sheets and views are not decoded yet (`drawing.format.not_decoded`). |
| SolidWorks | `.slddrw` | Accepted and identified; not decoded yet. |
| Fusion | `.f2d`, and drawings inside `.f3z` | Accepted and identified; not decoded yet. |
| Solid Edge | `.dft` | Accepted and identified (compound file with the draft stream); not decoded yet. |
| AutoCAD, Inventor | `.dwg` | Accepted; the version is named from the file's magic; not decoded yet. |
| Onshape drawing export | `.dwg`, `.dxf` | Accepted as DWG or DXF; not decoded yet. A PDF export carries no geometry Dutchman can use and is not accepted. |

A drawing that cannot be read yet is reported as a failed conversion with the section's
`status: "not_decoded"`; the report says what was identified and that reading it isn't supported
yet. The plugin converts models only and does not list drawings.

## Solid Edge

Construction surfaces are kept hidden, with a note saying how many; show them in SolidCraft to use them.

The desktop app’s Open and Add dialogs and the SolidCraft plugin’s File > Open offer
`.par`, `.psm`, and `.asm`. Drawings (`.dft`) are separate and are not offered by the plugin.

`.par` (part), `.psm` (sheet-metal part) and `.asm` (assembly) are Solid Edge compound
documents. Dutchman reads them through cadmpeg's Solid Edge codec, which checks the file's
contents and not only its suffix; a Solid Edge document under another program's suffix, or
the reverse, is refused with a message saying so. The bodies the document stores arrive as
geometry and convert the way any other format's bodies do. Solid Edge feature history is not
read yet, so no sketches, features, or parameters are written, and the report says so. An
assembly holds its parts in their own files: keep them beside the assembly or in a project or
search folder, and each part is placed where the assembly places it. A part whose file is
missing keeps an empty component, named in the report. Assembly relationships are not
supported yet, so no joints are written.

## Onshape bundles

`.onshape-bundle` converts one offline Part Studio, with editable sketches, extrudes,
revolves, constant fillets, equal chamfers, and simple holes where their selections
resolve. ZIP magic and the format 1 manifest are checked. Unsupported history uses
the shared STEP fallback, with a named loss. See [Onshape reader](onshape.md) for
the mapping and bundle requirements.

## When a file doesn't convert

After the results, a refused conversion (except IGES and circuit boards) or a history that
didn't fully map prints one invitation to make [test files](https://dutchmancad.xyz/fixtures/) or type
`/volunteer` in [Discord](https://discord.gg/yTcseBEdeu); `--quiet` hides it, and with
`--json` stdout holds only the report. The desktop app shows the same under its results.
Got a file that converts wrong? Please send it to Dutchy in a Discord DM; a STEP export of the exact same design helps too, if you have one. For Onshape, download one of your own designs that converts badly with the Dutchman app and send that file: Onshape test files are no longer made from recipes.

## Per program

What converts today, and what still stands in the way upstream:
[Fusion](fusion.md), [Inventor](inventor.md), [SolidWorks](sldprt.md),
[Solid Edge](solidedge.md), [FreeCAD](freecad.md), [eDrawings](edrawings.md), and [Alibre Design](alibre.md). [cadmpeg](https://github.com/cadmpeg/cadmpeg) reads the native files,
so a format improves in Dutchman when it improves there.

Resolved Solid Edge holes in shared CADIR model history use the common hole mapper:
simple, drilled, counterbore, and countersink forms and supported cosmetic metric
threads. Missing source dimensions or extents retain geometry with a reason; native
hole-table decoding and design-only hole projection remain upstream/mapping gaps.
See [Solid Edge](solidedge.md#resolved-hole-history).

### Design-layer extrusion and revolution limits

When cadmpeg supplies design-layer history, Dutchman projects stated extrusion and
revolution extents into the shared history mapper. Finite, symmetric, two-sided, and
through-all extrusion extents retain their source limits and Boolean (protrusion or
cutout). Equal two-sided revolutions rebuild as symmetric sweeps; two sides covering
one full turn rebuild as a full turn. Unequal partial revolutions retain a named
refusal. Through-all revolutions rebuild as one full turn. Through-next, to-first,
and to-last revolutions report that material-search termination is not supported yet. Missing profiles, axes, directions, or limits are never inferred
from the final geometry; Dutchman keeps the original geometry when replay is refused.
This does not add native Solid Edge decoding or establish STEP agreement for real parts.
