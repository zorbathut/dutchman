# Alibre Design

Dutchman recognizes `.AD_PRT` parts and `.AD_SMP` sheet-metal parts, regardless of
extension case. Native decoding is handled by cadmpeg's Alibre reader. The compound
file must contain both `SAB_DATA` and `STEP_DATA` streams. Geometry comes from the
part's ACIS binary body in `SAB_DATA` and is written as geometry in the output design.

`STEP_DATA` holds the Alibre feature model as STEP text, rather than the body
geometry. cadmpeg attempts to read and project that model into its design layer;
it reports a history-stream loss when the model cannot be read or projected.
Where cadmpeg projects it, Dutchman writes the features it can map as editable history:
the origin point, axes, and principal planes, extrusions, and revolves, including an extrusion
whose depth is driven by a parameter (the parameter's name is kept on the feature as a source
property). The history stops at the first feature it can't map, and the rest of the part comes
across as geometry, with a loss for each feature that stopped it. When no history rows are
written because the model can't be read at all, the report names this output loss as
`alibre/history.not-supported`; it is not reported when rows are written. Keep the original Alibre file for history edits; the
converted geometry can be edited in SolidCraft.

If the file cannot be read or has no usable ACIS body, export STEP from Alibre
Design and convert that export instead.

## Assemblies

Dutchman converts `.AD_ASM` assemblies. cadmpeg reads the assembly and the component
files it places, so keep the part files (`.AD_PRT`, and sub-assemblies `.AD_ASM`) in the
same folder as the assembly, with the names Alibre saved them under. A file name that
differs only in letter case is found, unless two files in the folder differ from it that way:
then neither is read, and the report says so. The converted design holds each component placed
where the assembly places it, the grounded component, the assembly's constraints as joints,
and its configurations as design configurations.

A component file that is not beside the assembly is not read. The component stays placed
as an empty reference, and the report names it with
`alibre/assembly.member-unavailable` and the reason. The parts' own feature history follows the
same rules as a part's: Dutchman writes the features it can map. When no feature model can be
read at all, the report names it with `alibre/history.not-supported`.
A diagnostic bundle for an assembly includes the component files beside it.

Whole, hole-free profile boundaries use the existing sketch profile nesting proof,
including boundaries made of lines and arcs. Trimmed boundaries retain their region proof.
An extrusion with a stated join and unread targets can use a uniquely recorded single
input body. Multiple possible targets with unread members still stop with a named refusal.
When the source explicitly states targets as `all`, joins, cuts, and sweeps use
every body present before that feature in its part, including parts with several
bodies. We use the equivalent unscoped SolidCraft operation; explicit sweep body
lists still require SolidCraft 0.60 or newer. Other unsupported target forms keep
their named refusal. Variable fillets still require a proven chain start and
direction and retain their existing refusal.

For a revolve, the axis can be an edge of its closed half-profile. Removing that
edge would open the region and change what is revolved. A separate construction
centerline stays outside the selected boundary. The design projection checks the
named boundary through `Sketches::resolve_region` and `fragments::whole_ring` /
`fragments::ring`; the writer still checks nesting and the revolve sweep side.

Sketch point entities do not become profile edges, including isolated reference
and center points. Both extrudes and revolves omit them from the boundary curve
set; the remaining curves must still prove a closed boundary. Isolated-point
counts in the diagnostic probe are informational and do not refuse a profile.

A whole-sketch profile with point annotations is projected as its proven
closed curve loop. Revolve axis references are independent of that profile:
resolved datum and origin axes use their stated line, while named sketch-curve
axes can retain a sketch-line reference. Projection refusals distinguish missing
whole-sketch identities, region owners, entity identities, and unresolved entity
ownership; axis sketch-reference failures are labeled separately.

If the file looks incomplete, open the original in Alibre Design, save it again,
and convert the new copy. Dutchman keeps cadmpeg's reader details in the message
so the underlying read failure can be diagnosed.
