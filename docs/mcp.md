# The MCP server

Component catalogs follow assembly nesting, including repeated insertions.
Assembly files claim their referenced parts, so a project converts its roots
and then its unused parts. Nested placement, visibility, and suppression
overrides apply separately to each insertion.
Alternate representations and instance bodies are not supported yet;
the report names that limitation rather than treating the design as empty.

The desktop Designs list shows one complete estimate sentence for a file, folder, or selection.
Folder and selection summaries use the highest per-file memory estimate and sum the displayed
time estimates; hover over the summary for each file’s sentence. Folder paths wrap and show
the full path on hover. The path and estimate share one paragraph that wraps as needed,
keeping the complete sentence visible at every window width. The compact header keeps the
default window’s controls in view. Estimate values in commands, tools, and JSON reports are unchanged.

Onshape Derived inserts from captured, pinned Part Studios become linked Insert Design
components when targeting SolidCraft 0.44 or newer, with supported body booleans kept editable.
Select target 0.44 explicitly when the existing default is older.
Keep the generated `derived-<sha256>.sc` companion designs beside the main result;
edit a companion and use SolidCraft's Update Links to rebuild the host. If conversion
finds an edited companion, choose another output folder; that companion is kept even
when overwriting is enabled. Parallel conversions safely share identical companions.
Earlier targets
report `design/reference.frozen` and keep frozen derived bodies. Missing references,
part subsets, configurations, or transformed inserts name the reason under
`onshape/history.not-supported`; fetch a new bundle for missing references.

Derived Boolean conversion requires an explicit stored `keepTools` boolean. Missing or
contradictory choices retain `onshape/history.not-supported`; later records still convert.
Captured studio responses are checked against their own manifest microversion, independently
of the root studio. Fetch a new bundle when the reported reference evidence is missing.

See [Onshape bundles](onshape.md) for the supported reference forms.

Onshape history dependencies follow consumed operands in their stored order. Deterministic
body, face, and edge selections need a unique earlier producer proved by rollback
transitions; unresolved or ambiguous producers retain `onshape/history.not-supported`.
A created-by query may name the proved creator of an entity that later features
modified; its dependency still follows the latest modification. Missing creation
proof, unrelated producers, and IDs reused after disappearance remain refused.
Every present scope query list is validated, while an empty list keeps implicit scope.
Thread depth follows explicit `isTappedThrough` and `tappedDepth`, independently of bore depth.
A record the reader cannot convert becomes a named loss and the remaining records continue.
Unreadable or oversized members use `onshape/member.not-supported`; malformed features
remain Native with `onshape/history.not-supported`. Container admission and exhausted
caller resource budgets can still stop conversion. Inspect the reported losses before
relying on editable history.
Thin walls from Onshape are not supported yet; the original shape is kept.

Onshape sketch constraint losses name the source constraint kind and why it could not
be mapped. The solved sketch geometry remains; inspect these losses even when body
verification succeeds. Origin coincidences and midpoint construction carriers retain
editable relations. See [Onshape bundles](onshape.md).

The desktop app also accepts pasted files, paths, Onshape links, and confirmed HTTPS
downloads; see [pasting files and links](desktop.md#paste-files-and-links).
**Onshape connected ✓** opens the account dialog with the document link field.
This adds no CLI flags, MCP tools, or report fields.

Desktop Onshape jobs keep the `.onshape-bundle` beside the `.sc`; **Show bundle**
reveals it and **Send to Dutchman** opens private report review with it attached.
To share a document with us, send the .onshape-bundle; never send your keys.

Features whose source records that they changed no geometry are reported as `left_out`
with reason "changes no geometry in the source"; later features can keep editable history.
When Dutchman can't rebuild such a feature, the reason also says why.

If a reader supplies only CADIR v11 design history, the final geometry is kept and
the report says its ordered selections and evaluation states are not mapped yet.
See [the port audit](cadir-v11.md) for the pinned reader contract.

One stored sketch loop does not prove a native profile selection when other solid
curves remain, including curves needed by a later trimmed cut. Dutchman requires
source-confirmed inference in that case; otherwise it preserves the final shape
and reference sketches instead of rebuilding extra regions. A later fillet may
therefore be reported behind the earlier unresolved profile.

An extrude or cut that names only its sketch, when that sketch has several separate profiles, is
first written with all of them. When SolidCraft's check rejects that, Dutchman rebuilds the step
with each profile alone (with its holes) and with all but one, in at most 32 trials. It compares
each with the exact bodies the source stores right after the step, or with the final shape when no
later step changes the geometry. Exactly one matching solid keeps the step editable, and the note
`history/sketch-profiles-measured` names the sketch and how many profiles were taken. No match,
several, an unmeasured trial, or nothing to compare with keeps the refusal.

A trimmed profile region, including a revolve's, is selected by a point inside its boundary. A
region whose boundary is pinched where a hole touches it from inside, such as a circle tangent to a
side of the square it lies in, is selected the same way when the target is SolidCraft 0.54 or
newer; older targets pick the hole too, so they keep the refusal. When a
native profile selection can't be resolved, Dutchman tries the selected curves and then the whole
sketch, and keeps the feature when SolidCraft's body check confirms it. For a solid,
blind, undrafted new-body extrude, a unique straight boundary matching its own stored outward
end cap can also confirm the region without replay. This requires a sole body builder or a
final body that every later operation provably leaves untouched; identity or equal area alone
cannot confirm it. The loss
`history/profile-region-inferred` records either confirmation. Otherwise the feature stays
blocked with its reason.
When neither confirms, Dutchman measures every region of the sketch the selection can name (up to
24) in SolidCraft against the source, and keeps the feature only when exactly one region matches;
the loss `history/profile-region-measured` says so. A last fillet or chamfer whose edges can't be
proven is measured the same way, choosing among the rebuilt edges within 2 mm of each source edge.
Such features are marked `inferred` in the JSON report, never exact. A tie, or no match, keeps
the feature blocked. New inferences against the final shape also require a measured surface
distance; an unavailable comparison or a part with multiple final bodies keeps the refusal.
New measured regions are tried only at the last body-building feature, against the original
solid with both face counts. Every source and replayed body must have finite volume, area,
complete bounds and derived placement; missing measurements keep the refusal. Regions reported
only by centroids are refused because a centroid may lie outside its own region. One 120 s
feature budget covers region discovery (including `sketch.inspect`), mapping, and all candidate
evaluations; late results keep the refusal.

## Complete MCP parameter inventory

This table lists every accepted input parameter, including optional parameters and
aliases. It is checked against the server's `tools/list` registration. Omission
from this table means a parameter is not accepted. `layers[].source` and
`layers[].role` name fields inside each layer mapping, rather than top-level arguments.
See the descriptions and examples below for required inputs, defaults, and safety rules.

<!-- mcp-parameters:start -->
| Tool | Accepted parameters |
| --- | --- |
| `compare_step` | `input`, `memory_limit_mb`, `memory_mb`, `part`, `step_path`, `time_limit` |
| `contents` | `input`, `project`, `search` |
| `convert` | `board_bodies`, `board_mask`, `board_variant`, `copper`, `diagnostics`, `diagnostics_default`, `dry_run`, `history`, `import_only`, `input`, `joints`, `layers`, `layers[].role`, `layers[].source`, `link_record`, `no_memory_check`, `no_stand_up`, `output`, `overwrite`, `part_positions`, `preset`, `project`, `search`, `sketches`, `solidcraft`, `solidcraft_version`, `stand_up`, `stored_placements`, `threads`, `to`, `verify`, `verify_timeout` |
| `convert_all` | `board_bodies`, `board_mask`, `board_variant`, `copper`, `diagnostics`, `diagnostics_default`, `history`, `import_only`, `inputs`, `jobs`, `joints`, `journal`, `layers`, `layers[].role`, `layers[].source`, `link_record`, `max_memory_mb`, `no_memory_check`, `no_stand_up`, `out_dir`, `overwrite`, `part_positions`, `preset`, `project`, `report_anon`, `report_counts`, `report_key`, `report_salt`, `search`, `sketches`, `solidcraft`, `solidcraft_version`, `stand_up`, `stored_placements`, `threads`, `timeout`, `to`, `verify`, `verify_timeout` |
| `convert_part` | `input`, `memory_limit_mb`, `neighbors`, `neighbours`, `part`, `time_limit` |
| `diagnose` | `input`, `memory_limit_mb`, `memory_mb`, `narrow`, `out`, `part`, `step_path`, `time_limit` |
| `diagnose_narrow` | `input`, `memory_limit_mb`, `memory_mb`, `out`, `part`, `step_path`, `time_limit` |
| `doctor` | `input`, `jobs`, `memory_mb`, `out`, `part`, `step_path`, `time_limit` |
| `extract_repro` | `input`, `memory_limit_mb`, `out`, `time_limit` |
| `formats` | none |
| `inspect` | `input`, `project`, `search` |
| `make_report` | `input`, `out` |
| `onshape_fetch` | `assembly_step`, `bearer_token_file`, `document_url`, `max_calls`, `min_interval`, `out`, `version` |
| `read_report` | `input` |
| `report_preview` | `folder`, `report_id`, `signature`, `source_format` |
| `report_submit` | `choice`, `explicit_yes`, `folder`, `public_test` |
| `repro` | `include_local_key`, `input`, `out` |
| `same_failure` | `input`, `memory_limit_mb`, `out`, `time_limit` |
| `stop_at_feature` | `feature`, `input`, `memory_limit_mb`, `neighbors`, `neighbours`, `part`, `time_limit` |
| `verify_repro` | `folder` |
<!-- mcp-parameters:end -->

## OpenSCAD scripts

`inspect`, `convert`, and `convert_all` accept `.scad` files. A script's variables become
design parameters and its solids become editable features; the report names every construct
that did not convert with a code starting `openscad/`. `include` and `use` read only files
inside the script's own folder. See [OpenSCAD](openscad.md).

## Offline Onshape inputs

`inspect`, `convert`, and `convert_all` accept `.onshape-bundle` files in builds with
the `onshape` input feature (included in release builds). Use the ordinary local
input/output paths; these tools do not fetch documents or need credentials. One
Part Studio converts with CADIR history and the existing writer/verification.
Missing or unsupported feature selections produce named losses and preserve the
bundle's STEP geometry. Fillets and chamfers (tangent chains included) need a SolidCraft
0.40 or newer target. See [Onshape](onshape.md) for the supported subset.
Ellipses and elliptical arcs map through the shared sketch writer. Variables retain
units, expressions, and sketch/extrude dependencies, also alongside a STEP fallback.
Thin walls from Onshape are not supported yet: the original shape is kept, with
`onshape/extrude.thin-not-supported`. Repeated ellipse trims use intersection
records and solved chord endpoints; outside-face witnesses recover complete closed
source loops;
asymmetric chamfers report missing input reference-face ordering.
Unproven open dividers and exhausted cumulative region-recovery budgets produce
`onshape/history.not-supported` before writing, including with verification off.
Simplify the sketch or split the bundle when the recovery budget is exhausted;
the final STEP shape remains available. Native symmetric distances and parameter
fallback defaults stay unchanged.

Onshape quantities need a dimensioned expression or explicit supported units.
Malformed or repeated Boolean operands, unresolved latest variable bindings,
face/cap sketch attachments without a stored complete frame, up-to-next extents without
exact stored-target coverage, ambiguous directed region boundaries
and missing required hole facts retain `onshape/history.not-supported` with a specific
reason. A dropped sketch dimension instead uses
`onshape/sketch.constraint-not-supported`, preserving the solved geometry.
Blind holes need an explicit unique tip angle; angled bottoms also need Boolean
`depthToTip`. Hole standards need explicit hand and modeled/cosmetic facts.
Inspect these losses before relying on editable history; the final STEP shape remains.

An explicitly inconsistent bundle is refused with a request to fetch it again or
use a version link. Legacy v1 bundles without consistency metadata remain readable.
Default-plane frames and explicit sketch-region boundaries can be resolved from
compressed REST query records; deterministic IDs alone are insufficient. The same
history counts and source-geometry checks apply.
Custom FeatureScript features report `onshape/history.not-supported`, naming the feature.
They are not supported yet: the row is `blocked` and the original shape is retained.

Local CLI and desktop progress can name the current timeline feature, such as
“Feature 29 of 37 · Extrude 1”, and explain when measurement takes longer.
These updates use `dutchman.progress/1`; MCP final conversion reports stay unchanged.
Feature names are private local text and are excluded from anonymous diagnostics.

For SolidCraft 0.44 and newer, extrude joins, cuts, and intersections can keep a
selected body scope at the final body-building feature when the reader names
modified bodies and replay matches the final source geometry. The Info note `history/body-scope-confirmed`
records this confirmation. Intermediate body centers cannot confirm body scope,
so intermediate features keep the previous mapping. Without confirmation the
previous mapping applies; older targets keep their existing output.

On SolidCraft 0.44 and newer, a consumed boolean tool with no final body row
keeps a name only when its identity is proved: the source retains exactly one
history body with `produced_by` matching its single-output producer, or the
complete replay matches the final source geometry. Replay candidates keep
their names only after that check passes; intermediate body centers cannot
confirm them. An output ID alone is not proof. Without proof, selecting the
tool stops editable history with "it selects a body that an earlier feature
has not named". Older targets keep the previous mapping.

## Public share links in the app and CLI

The desktop app's **Add link**, paste, and shortcut/URI drop flows and `dutchman convert <url>` accept
public Fusion and Google Drive file links. Downloads are bounded to 200 MB and two minutes,
follow only provider HTTPS hosts resolving to public addresses, and use temporary files
that are cleaned up, including on CLI cancellation or a closed output pipe. The total
deadline includes DNS, connection, TLS, and body streaming. Drive's
virus-scan confirmation is handled; Fusion needs a download exposed without login.
Private, expired, or login-only shares ask for a manual download. See
[Public share links](guide.md#public-share-links).

MCP tools continue to take local paths. Download the public file locally before calling
`inspect` or `convert`; do not pass URLs to an MCP path argument. Reports keep their
existing schemas and contain local input paths, never the original share link.

## Read an existing result

`read_report` takes `input`, the absolute path of a `.sc` design or its adjacent
`<stem>.report.json`. Legacy `.solidcraft`/`.solvecraft` design paths and explicit
`.failed.json` reports also work, including older incomplete reports. A design's
`.report.json` is preferred, with `.failed.json` as a fallback when it is absent. It reads only the saved JSON; neither the original nor
the design needs to exist, and nothing is decoded, converted, verified again, or written.
Desktop conversions and watch mode save these per-file reports. A missing sidecar is
reported as an error; the tool never falls back to converting.

```json
{"name":"read_report","arguments":{"input":"/models/converted/part.report.json"}}
```

The reply preserves the `dutchman.convert/1` report, including `losses`, feature outcomes
under `history` (including per-part history), placements under `completeness`, and
`verification` when recorded. It adds `loss_groups`, grouped by `(code, stage)` with
`count` and every original loss in `losses`; absent codes/stages are `null`. Fields absent
from the saved report remain absent. A saved failure retains `ok: false` and is returned
as an MCP tool error with its original error details. Reports over 64 MiB, unreadable JSON,
and other schemas are refused.

This is a **local report tool**, like `convert`, `inspect`, and `contents`: its full reply includes
private paths, file/feature names, and messages. Use it only with a client keeping that
content local; do not paste the reply into an issue or send it to a remote assistant.
The anonymous diagnostic tools below continue to exclude these details. `read_report`
sends nothing, but an MCP client controls where it forwards a tool reply.

The desktop **Ask your AI about this file** prompt needs no MCP connection: it opens the
installed instructions and conversion skill first (with GitHub URL fallbacks when absent),
then the same JSON directly, and uses the bundled command line only for focused follow-up work.

SolidWorks parts convert in their saved configuration when its body membership is known.
Conversion reports include an Info note when bodies from other configurations are left out.

## Project inputs

Files whose names start with `~$` are lock files. They are ignored in project planning
and excluded from job, failure, and skipped-file counts.

ZIP directory data and ZIP64 extensible records are limited to 16 MiB each before
the ZIP directory is allocated; entry budgets count every declared entry.

The `convert_all` tool accepts project ZIPs in `inputs` as well as files and folders;
`out_dir` remains required for the tool. ZIPs unpack privately within 10,000 entries and
4 GiB of extracted data, with traversal paths refused and symbolic links skipped.
Planning reads Inventor and SolidWorks assembly references, selects assemblies no other
assembly references, and converts them with their project parts, then unused parts. Adjacent same-name STEP exports
are used only when native conversion fails, and not when the native result kept feature history and lacks only some geometry. The batch report adds `plan`; a fallback's
conversion result adds `native_failure` with the original native report.

The `dutchman` command also dispatches installed Dutchman CAD tools such as `pilot` and
`fixtures` through `dutchman-<tool>` beside the command or on `PATH`. `dutchman --help`
lists them. These external commands provide their own interfaces; the conversion MCP tools
and JSON reports described here retain their existing schemas.

The full CLI also accepts `dutchman part.f3d` (or `dutchman convert part.f3d`) and derives
the output beside the input from `--to`. An existing file is never replaced: the design is
written to the next free name (`part (2).sc`), and `--replace` (or `--force`) replaces it.
`--force` conflicts with `--no-clobber`, which does nothing now. MCP output paths remain required except for `convert` with `dry_run: true`.

`dutchman-mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server. It lets
an AI assistant convert CAD files with Dutchman on your machine: it provides conversion and diagnosis
tools. Conversion tools return the same JSON report as the matching `dutchman … --json` command
([json.md](json.md)).

It comes in every release archive, the Windows per-user MSI, and with `cargo install`
(see the [guide](install.md)). After installing the MSI, restart your MCP client to pick up
the user PATH entry for `%LOCALAPPDATA%\Programs\Dutchman`. Release packages also keep the
conversion skill in `skills/` and this Markdown guide in `docs/`, beside an installed
`AGENTS.md` explaining full-path commands and saved reports.
It speaks JSON-RPC over stdio, one message per line, and takes no arguments: the client starts
it and talks to it.

A part that holds an imported solid becomes a base-body Import feature at its place in the
timeline. Later features keep editable history when they map. Stored geometry has no recipe
to lose: the report says, at Info level, “This part holds an imported solid; there is no
feature history to bring over”. A part made only of stored geometry is geometry without
history, with no flattened-history warning.

Fusion consumed tools and removed bodies are omitted only when cadmpeg marks them hidden
and no component owns them, with an Info `bodies` note giving the count. User-hidden
component members stay available, marked hidden (SolidCraft 0.42 and newer open them hidden;
older releases show mixed shown/hidden parts whole), with an Info
note. See [Fusion visibility](fusion.md#parts-and-history).

Sheet-metal history follows the same mapping limits in [Feature history](history.md#sheet-metal) as the CLI:
base flanges and full-edge flanges on rectangular base sheets, one step after another, map when their own
input-edge geometry proves each pick. An attached rectangular plate and its paired bend also
map on an unchanged simple polygonal base, including L-shaped and notched sheets, by picking
the actual straight profile edge. Curved, open, crossing, disconnected, or collinear base edges
and base profiles with holes or partial regions remain blocked for attachments.
Unsupported flange dimensions or selections, and hems,
appear as the first blocked feature's reason; the conversion keeps the geometry. Contour
flanges map from an open chain of sketch lines and arcs with one blind normal sweep and
material on either side; their thickness, bend radius, and supplied K-factor form a rule.
Other contour forms report their specific reason. Relief settings use the target defaults.

FreeCAD signed horizontal and vertical sketch distances convert to positive dimension
magnitudes at their solved positions. Their signed parameters and expressions remain
available; a dependent magnitude parameter drives each negative distance in SolidCraft.

CLI progress is separate from tool results: `convert --json`, `convert-all --json`,
`inspect --json`, and `watch --json` emit `dutchman.progress/1` JSON lines on stderr
while keeping the final report or watch-event stream on stdout (`--quiet` hides
progress). The MCP server has no progress notification mechanism and continues to return
only the final report. The web app also has no streaming conversion progress mechanism.
Desktop file cards show stage, elapsed time, and five-second heartbeats, with design
counts and a determinate bar when the total is known. Fusion `.f3z` member counts are
not available yet.

Sketch point-to-line dimensions and parallel-line spacing retain their parameter expressions;
point-on-curve coincidences also carry across. For a size edit, check the editable body's
bbox or volume separately from the final imported shape. Cosmetic metric thread annotations
require resolved cylindrical face geometry; a historical face ID alone is reported as
having no resolved input surface geometry.


Body moves require SolidCraft 0.45 or newer. This requirement applies only to designs
with a body move; it does not trigger a general history-loss notice for older targets.
Dutchman keeps resolved translations
and axis-angle rotations, including explicit pivots, when every selected body has
a proven earlier name. CADIR supplies millimeters and radians; the writer never
infers a transform from final geometry. Unresolved body selections, unresolved
point-to-point motion, and copied body result identities remain blockers. Bodies
available only as final geometry also require a captured pre-move body. Older
targets keep the original final geometry with a named version refusal.

When a feature blocks SolidCraft history conversion, earlier editable features and
resolved sketches are kept live in the part's own timeline, followed by a **Remove** feature that takes away the bodies they make and one **Import** named "Rest of the design" that holds the source's final shape. The visible result is exactly the original shape, with one body per source body. Roll the timeline marker back before **Remove** to see and edit the body the converted features build; to keep modeling from them, delete or suppress the last two features. SolidCraft needs the CLI to name the bodies the features make; without it the kept features stay in a hidden **Editable history (partial)** component beside the visible Import, as before. The report names the blocker and counts
retained source features; `mode: partial_history` and verification `partial` distinguish
this from full verified history. The reason says whether retained features replayed or
remain unverified. Later sketches with unresolved planes or external geometry are
reported and left out. A sketch that fails replay is retried without constraints, with
the loss reported. If there is no body-building prefix, resolved sketches remain hidden
beside the imported shape for reference. A measured shape mismatch removes
unconfirmed body-building features from the written design. The imported final shape remains visible, and the report names
the failed check and its measured difference. Earlier source imports and independent
sketches remain available; a successfully replayed body cannot stay merely because
its features run without errors. SolidCraft's numerical eval includes hidden bodies
as well as the visible final shape.

Face extrusions on imported bases require a matching source result after the input
face is proved. Earlier extrusions are checked against the stored result after that
feature, with the same body measurements and surface tolerance as the final check.
Without a stored result, a run of face extrusions on one imported base is judged by the
last one's result, when that is the last feature that builds; otherwise Dutchman keeps the
final imported shape and reports `the source states no result after this feature`. Where
the source records the face at the opposite end of an identical profile, the extrusion
starts from the end that the next feature's face or the final shape confirms. Unavailable
checks and measured mismatches also keep the final imported shape. Surface checks cover up
to eight bodies; larger states remain refused.

Assembly visibility reports count source-hidden placements separately from retained
editable history. An Info `visibility` note, `N editable-history component placements
are placed hidden`, counts the latter across repeated and nested placements. Both use
the same bounded hidden-occurrence paths; a Degraded note reports paths left shown
past the 4096-path limit.

Both `convert` and `convert_all` accept `threads`, a whole number at least zero.
`0` (default) selects at most two workers for assembly parts; `1`
uses the serial path. Positive requests are clamped to available CPU cores (one if
core availability cannot be determined). Part count and available memory further cap
the actual worker count. Non-integers, strings, negative values, and integers beyond
the platform’s unsigned pointer-sized integer range are refused.
Component slices prepare independently and identical empty holders share a model.
SolidCraft parts also prepare independently, including checks in separate temporary folders,
and enter the design in their original order. Designs and ordered reports are identical
apart from `threads: {requested, used}`. Failed preparations retry serially. Native
decoding remains serial; other writers use shared component slicing only. Batch `jobs` limits
files, while `threads` limits part workers per file. `no_memory_check` leaves this
worker cap enabled.

## Choosing what to keep and estimating cost

Both `convert` and `convert_all` accept `preset` (`fast`, `standard`, or `full`, default
`standard`), `history`, `sketches`, `joints`, and `no_memory_check`. The three retention
booleans default to true and only narrow the preset: true cannot enable history in
`fast`. `history: false` is also available as the existing `import_only: true`.
Fast keeps shape only and skips the memory guard. Standard keeps history, sketches,
and joints, leaving history out when its estimate exceeds free memory and
the history-free estimate fits. Full never drops history for memory. Reference sketches
are controlled by `sketches`; sketches needed by retained history stay. Disabling
joints retains the selected placements and adds an Info report line. FreeCAD output honors
history only; sketch and joint choices do not control that writer.

An estimate above free memory doesn't stop a conversion; a dry run's `fits` reports it. `convert`
runs in a child process, and if memory really runs low it stops with the same message as the CLI:
`stopped before this computer ran out of memory: ...`. Set a lighter `preset` and try again, or set
`no_memory_check: true` to turn that stop off. Existing input and batch worker limits still apply.
Standard's decision to leave history out is reported as one Info line under `history`, as
described in the [guide](presets.md).

Requested SolidCraft checking is included in `estimate.peak_bytes`. Conversion-only
preflight can allow a run whose check will not fit. After reading, checking compares the
same extra check figure used by the desktop estimate with current free memory and
rechecks before geometry replay. It does not multiply the memory already held by the
decoded design.
Geometry-only conversion also checks the converted shape by default, using a separately
calibrated check allowance; `verify: false` keeps either kind of checking off.
A report whose history check ran also carries `verification_tolerances`: the numbers that
check used, the same as the CLI's `--json` ([json.md](json.md)).
If it cannot fit, the built file is still written and checking ends with incomplete
verification and `History check skipped: needs about N GB, M GB free`. A transport timeout
also ends only checking, with its step and time-limit reason. Written feature IDs and
geometry stay unchanged; features after the checking cut are `not_checked`, not refused.
This applies to `convert` and each `convert_all` result, as in the CLI, desktop, and web.
See the `saved_design_replay` entry in `verification_checks` for completed checkpoint
batches and remaining features. `verify: false` always keeps checking
off; `no_memory_check: true` forces requested checks. Automatic part work uses at most two
workers and budgets each detailed part's temporary peak and the retained preparation queue.

For a source consisting of one solid body with disconnected lumps, verification can
compare the imported pieces together against one replayed body. Every source region
must remain present; their summed volume and area and combined bounds must agree.
Single-lump and multiple-source-body comparisons retain their existing checks. See
[How a history is checked](history.md#how-a-history-is-checked).

Conversion results share the CLI's additive `verification_checks` array. It records final
history comparisons per part and body, including measurement evidence and replayed named
parameter values and quantity kinds compared with the source. Geometric, closure and
parameter checks say `pass`, `fail`, or `not_checked` with reasons. Raw kernel face, edge, and shell counts use informational `info` or `differs`
statuses and never reject a history by themselves. Omitted or renamed parameters are `not_checked`.
Missing evidence is never a pass; closure alone does not prove manifoldness.
See [source comparison evidence](json.md#source-comparison-evidence) for the field contract.

Final SolidCraft history verification also requires matching available merged face
counts per body (`merged_faces` in `verification_checks`). Merged edge counts
(`merged_edges`) are informational: mirror and full-turn revolve operations can split
edges differently across SolidCraft releases while preserving the faces and shape.
Face counts merge adjacent pieces of one surface and periodic seams. Bodies with
free-form or mesh surfaces skip merged totals, since equivalent pieces can have different
surface records. Available analytic surface-kind counts (`analytic_faces`) must still
match for planes, cylinders, cones, and spheres. For sources with free-form faces,
explicit analytic counts are minimums, allowing source B-splines to replay as analytic
surfaces. Mesh bodies skip that check too. A mismatch
retains the imported final shape, even when volume and area pass. Raw kernel counts remain
informational.

Use `convert` with `dry_run: true` for a quick estimate without decoding or writing;
`output` is optional:

```json
{"name":"convert","arguments":{"input":"/models/assembly.f3z","preset":"standard","dry_run":true}}
```

The result contains `ok: true`, `estimate: {peak_bytes, seconds, seconds_exact, band, memory_band, time_band, history_memory_uncertain}`,
`choices: {preset, history, sketches, joints}`, and `fits` (boolean, or `null` when
memory or the estimate is unknown). `estimate` itself can be `null`. ZIP directory
reads are bounded and no design is decoded. Memory includes fixed process overhead and independent measured read, conversion, and checking costs where calibrated. A pre-read cannot confirm archive assembly structure,
so Standard's budgeted choices are provisional until normal decoding. An over-budget
dry run returns `fits: false`; it writes nothing and does not attempt conversion.
Normal convert reports, including batch results, carry the same `estimate` and
`choices` fields ([json.md](json.md)).

The current phase fits use six public Fusion assemblies and five small Fusion, Inventor
and SolidWorks parts, measured on Linux with four requested workers and SolidCraft 0.30.1.
Total-peak RAM bands are ±45% for `.f3d` and ±30% for `.f3z`; Inventor/SolidWorks larger-part
growth remains a ±100% heuristic, and FreeCAD keeps ±50%. Component costs and their worst
misses are documented in [Choosing what to keep](presets.md). These are empirical total-peak
envelopes, not guarantees for unseen designs or individual phases.

Time fits include the requested checking cost, including default geometry checking with
history off. `seconds_exact` adds fractional phase times and `seconds` is its ceiling.
`time_band` stays null: other platforms, worker counts, and timeout settings have no fresh
timing calibration. The old multipart speedup fraction is not reused after the shared-index
performance change. Worker scheduling itself is unchanged. `band` remains the shared
compatibility field; use `memory_band` and nullable `time_band` for separate coverage.

`threads.used` is the largest bounded Dutchman part-worker limit selected across conversion
stages and embedded members. It excludes threads inside SolidCraft child processes and does
not measure simultaneously busy CPU cores. Failed worker tasks can retry serially.

## Set up a client

### Claude Code

```sh
claude mcp add dutchman -- dutchman-mcp
```

`dutchman-mcp --version` prints the version and `dutchman-mcp --help` prints a short usage
note; both exit at once without starting the server.

On macOS, a blocked SolidCraft check explains how to open SolidCraft once and allow it
with **Open Anyway** in **System Settings > Privacy & Security**, then try again.
Dutchman checks the quarantine attribute for the user-approved flag without changing it.

Optional: if Dutchman cannot find `solidcraft-cli` on `PATH` or inside an installed SolidCraft
app, pass its path. Replace `/path/to/solidcraft-cli` with the installed executable's absolute
path before running this command:

```sh
claude mcp add dutchman --env SOLIDCRAFT_CLI=/path/to/solidcraft-cli -- dutchman-mcp
```

`claude mcp list` shows whether it connected.

### Codex

In `~/.codex/config.toml`:

```toml
[mcp_servers.dutchman]
command = "dutchman-mcp"
```

Optional, inside that same table, add the following line only after replacing the placeholder
with the installed executable's absolute path:

```toml
env = { SOLIDCRAFT_CLI = "/path/to/solidcraft-cli" }
```

### Other clients

Most clients (Claude Desktop, Cursor, Windsurf, and others) take an `mcpServers` entry:

```json
{
  "mcpServers": {
    "dutchman": {
      "command": "dutchman-mcp"
    }
  }
}
```

If needed, add an optional `"env": {"SOLIDCRAFT_CLI": "/path/to/solidcraft-cli"}` member beside
`command`, with a comma between them. Replace the placeholder with the installed executable's
absolute path; on Windows, use `.exe` and escape backslashes as `\\` in JSON.

If the client cannot find `dutchman-mcp`, give its full path as `command` (on Windows,
including `.exe`). `SOLIDCRAFT_CLI` is optional: without it, Dutchman looks on the server's
`PATH` and inside an installed SolidCraft app, and reports the history unverified if neither
provides a usable CLI.

## Tools

Repeated stderr notes of the same kind are grouped with a count. `--verbose`, `--log`,
and JSON retain each individual loss. Fusion’s material warning can also appear for a
default material: the decoded model does not establish that no source appearance was lost.

Appearance or attribute bindings for one placed instance or an evaluation state are
left out with a specific loss: Dutchman has no per-occurrence override for them.
Definition-level appearance bindings still color every placement of that definition.

A Dropped definition-level appearance binding names its body or face target.
“Its target is absent from the decoded model” means no decoded geometry can receive it; “its target exists in the decoded
model but has no placed component geometry” means the target was decoded but is not placed.
Bindings to consumed or removed Fusion geometry have a separate explanation. “Its body has
no geometry the STEP writer can write” means the decoded target exists, but its shape cannot
be carried through STEP. Compare the named part with the source design when reviewing these losses.

`formats` lists all recognized formats, their status `words`,
and what Dutchman converts. Inputs without geometry support or a codec in this build
return a failure describing the reader's current capability. Creo and NX `.prt` inputs
are distinguished by contents. CATIA, Creo, NX, Creo View, eDrawings, Alibre Design, Rhino, ACIS, and STEP use the geometry
path. Each conversion report's `input` also carries `words`, `program`, and `extension`.
Status words are `reads geometry`, `opens, no geometry yet`, `recognized, not read yet`,
or `open it in SolidCraft directly` for IGES (`.igs`, `.iges`). IGES is recognized and
refused before decoding by `inspect`, `convert`, and `convert_all`, with `error.message`:
`Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import).`
Batch results retain that refusal; IGES does not trigger the CLI or GUI fixtures invitation.
Numbered `.prt.N` saves are identified by contents too; a directory conversion keeps only
the highest revision per part and returns older saves in `skipped_revisions` (`path`, `newer`).
Numbered saves use the part's base output name and keep existing output files.
The CLI and desktop volunteer invitation links to <https://dutchmancad.xyz/fixtures/>
and is absent from MCP and `--json` output.

For `inspect`, `ok: true` means the file was read. Check `conversion.possible` and
`conversion.reason` before converting: inspection can succeed even when conversion cannot.
Unreadable occurrence positions return `ok: false` with partial verification and
completeness counts even when the file was read successfully.

`contents` lists a file's bodies (kind, name, hidden), its feature timeline (kind, name,
suppressed) and its parameters (name, value, unit, expression, owning feature), and gives each
feature a verdict: `mapped`, `needs_solidcraft_check` (it maps, but converting keeps it only
when SolidCraft confirms it, such as a fillet whose input edges are found on SolidCraft's
replay), `not_needed`, `left_out`, `not_supported_yet` (with the reason), or `after_blocker`.
It writes nothing and runs no SolidCraft. Verdicts target the newest SolidCraft release
known to this build, without looking for an installed CLI. Reading large assemblies can
still take time. See
[`dutchman.contents/1`](json.md#dutchmancontents1).

Assembly-owned features and parameters are included under their component paths,
with records already present in child parts counted once.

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
the faces reach across the body. A history that stops later in the timeline, or whose every step
maps but whose original opens in SolidCraft only as open shells and so cannot be compared, stops
at the Split instead when a straight edge of the body crosses that plane where the faces do not
reach and no body stored after the Split can show the result: SolidCraft would cut more than the
source did.
With the setting on, a Split Body by flat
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

SolidCraft assembly conversions retain reflections through shared mirrored component
geometry, including nested placements. Mirrored copies use imported geometry only;
`losses` explains any history or affected joints left out. Info `placements` notes count
reflections; Dropped notes name each non-finite, scaled, or sheared occurrence left out by
index and kind. Tiny numeric drift is corrected.

SolidWorks `.sldasm` uses the same `project` and `search` arguments as Inventor assemblies.
External parts and sub-assemblies resolve recursively; unreadable occurrences and unavailable
referenced configurations appear in the shared conversion report.
If no referenced part can be read, the stop message names up to three distinct part files
to find, with `...` when there are more.

FreeCAD external Body and Part links are resolved beside the assembly first, then through
`project` and `search`. A missing linked `.FCStd` file is left out and named in losses and
`completeness.left_out`; available components still convert. Link arrays place each element
once. Grounding and supported Assembly-workbench joints map like other assembly joints.

Closed circular input edges can become editable fillets and equal-setback chamfers when
targeting SolidCraft 0.44.1 or newer. Their source edge must reference an exact
circle that the feature's input topology stores beside the edge, with center, axis, radius, and a
full-turn parameter range. Its input topology must hold a single body that is one earlier named
body; only that body supplies replay candidates, even when another body has a coincident rim.
A missing carrier or owner, and ellipses, remain refused. The rebuilt rim may be split into an edge path or have a different seam. SolidCraft must also confirm the circular carrier's center, axis, radius,
and analytic length through `inspect.measure`; seam samples alone cannot establish its plane.
Gaps, overlaps, ambiguous bodies, and other closed curves remain blockers.
A missing source carrier reports `its closed input edge has no resolved historical curve carrier, which is not supported yet`.
This means the source geometry needed for selection is unavailable; it does not establish
that the curve is noncircular. The editable prefix and original final shape are retained.
Use `--solidcraft-version 0.44.1` to select this patch release. The exact target stays in
effect through input preparation and geometry-only fallbacks; JSON displays its minor, `0.44`.
Older targets report `blends on closed input circles need SolidCraft 0.44 patch 1 or newer`
and keep the original geometry. The existing history status and reason fields report refusals.

Chamfers with unequal distances or a distance and an angle other than 45 degrees keep
editable history when the source's final body proves which face takes the distance.
Straight edges need a retained planar chamfer face; closed circles need a plane and a
coaxial cylinder in the replay and both resulting circles in the source. Each body's
chamfer is replayed in both face orders when needed and kept only where its cut matches.
Where the final body shows neither order, the state a Fusion design stores just after the
chamfer is looked at, when the file states it (see history.md).
Missing evidence keeps the original geometry with a specific history reason. Existing
history statuses, counts, and report fields are unchanged.

Constant-radius fillets and equal-setback chamfers whose proven input edges span several
bodies become one SolidCraft blend per body, with numbered names from the same source
feature. The report keeps one `mapped` feature outcome for that source feature.

For SolidCraft 0.44 and newer, sweep paths may select a connected open chain of proven input
edges on one earlier body. Missing source geometry, ambiguous matches, topological guide rails, and older
targets keep the original geometry and report a specific history blocker. Closed sweep
paths, including loops assembled from open edges, still require a proven start and traversal
direction and remain refused. An unavailable exact curve measurement blocks only the feature
that needs it; earlier straight-edge blends remain editable. These proofs
require a SolidCraft replay for body-edge selections; `--no-verify` cannot establish those
edges. A stored sketch wire instead resolves to its owning earlier sketch when every edge
matches one entire mapped curve, including the midpoint and length of an arc.

A history using these edge paths stays hidden beside the
original unless the full comparison succeeds. This also applies when checking is off
or the original cannot be measured soundly. The original position and shape remain
visible, and the report explains the unverified check. Other histories keep their
existing verification behavior.

FreeCAD fillets and chamfers use their base feature's stored edges only when the earlier
result and each pick on SolidCraft's replay are proven. Otherwise `history.features[].reason`
says why the edge selection is refused, and conversion keeps the original geometry.

For sweeps, `history.features[].reason` identifies unsupported corner transitions, section
interpolation, tangent-path extension, or simplification. Paths and guide rails may select
ordered sketch curves or a whole sketch with one non-construction curve. A blocked sweep
keeps the original geometry when converted.

Constant-radius helical sweeps, including FreeCAD AdditiveHelix and SubtractiveHelix,
map to sketch-profile coils when targeting SolidCraft 0.25 patch 1 or newer. Older targets block
the helix with `needs SolidCraft 0.25 patch 1 or newer` and the target version, preserving the
original geometry. The CLI equivalent is `--solidcraft-version x.y.z` on `convert`,
`convert-all`, and `watch` (default: found CLI version, even with `--no-verify`, else
the default, currently 0.69). The rolling 14-day window
is currently 0.69–0.80; older targets down to 0.18.2 get simplified features.
Pitch/height/turn laws, handedness, axis, reversed travel, and Boolean operation carry across. Feature parameter
bindings are retained when available, otherwise dimensions use resolved values. Conical
sweeps report the missing SolidCraft cone-angle/radial-growth option. Flat spirals map to
equation-curve sweeps on SolidCraft 0.69 or newer.

Hole history keeps chamfered entries and tapped holes (the bore and an ISO metric thread
label); thread details it can't keep are `Degraded` losses. Unsupported hole forms,
placements, and ends appear in `history.features[].reason`, and conversion keeps the
geometry when the history can't map.
Planar historical hole-entry faces may have circular arcs or circles in their boundaries.
The source boundary establishes the plane, and SolidCraft replay must confirm the complete
face before drilling, including existing holes. Unproven faces, placements outside the
filled face, and outward drilling use the existing blocked feature reason; the original
geometry remains available.
This extension requires a target of SolidCraft 0.40.0 or newer; older targets retain the
original geometry with a named reason.
Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry. Older
targets report "SolidCraft holes take a drill point only on a plain drilled hole" for bounded
entry recesses.

Holes ending at a proven earlier planar cap can retain both an entry countersink and
a drill point. For Fusion Extents To, the cylindrical shoulder reaches the face and
the tip extends beyond it. An unproven target still blocks body-building history.

Cosmetic thread conflicts name the designation's nominal diameter and pitch alongside the
secondary numeric values. ISO metric table designations tolerate decimal rounding and
floating-point unit-conversion noise. UNC/UNF values in millimeters or TPI are checked, and a Unified thread is written for
SolidCraft 0.50 and newer; earlier targets report it. See
[cosmetic threads](history.md) for details.

Separate modeled Thread features keep their helical shape in the imported final geometry
and stop editable history. When reached in the timeline, a Degraded `history/modeled-thread-retained` loss
preserves the designation when available and explains that an exact groove profile with tolerance allowances cannot be reproduced by
the target modeled thread. Resolved hand, class and diameters alone do not establish an exact mapping.
The designation remains in the report; no cosmetic face selection is guessed on the
threaded final body. See [thread history](history.md).

Offset datum planes need no building feature when their support resolves or all their
consumers carry independent resolved sketch placements. Otherwise the history reason
names the unresolved plane reference; resolved skipped planes count as `not_needed`.

Offset faces targeting SolidCraft 0.45 or newer bind their historical face points to the
unique earlier named body in the part's history. Circular boundaries use points clear of
both outer trims and holes. An offset-face body blocker means ownership is not proven;
when the input holds several bodies, the owner of the faces is named by the one earlier step
that made it, or as the only body left when every other one is named. Two possible bodies are
refused. The original geometry is kept.
Older targets keep the previous point-only representation.

Shells require removed faces from their own historical input topology, a resolved
thickness and inward or outward direction, and one earlier named body. A shell input-face
blocker means the source selection or historical boundary is not supported yet; final-body
faces cannot establish which face existed before shelling.

A through-all cut with no earlier named body is `blocked` before replay, with a reason
asking for its body-producing feature to resolve first. Source storage order does not
change replay order: the neutral ordinal controls it.

| Tool | Arguments | Returns | Writes |
|---|---|---|---|
| `inspect` | `input`, `project`, `search` | `dutchman.inspect/1` | nothing |
| `contents` | `input`, `project`, `search` | `dutchman.contents/1` | nothing |
| `convert` | `board_bodies`, `board_mask`, `board_variant`, `copper`, `diagnostics`, `diagnostics_default`, `dry_run`, `history`, `import_only`, `input`, `joints`, `layers`, `layers[].role`, `layers[].source`, `link_record`, `no_memory_check`, `no_stand_up`, `output`, `overwrite`, `part_positions`, `preset`, `project`, `search`, `sketches`, `solidcraft`, `solidcraft_version`, `stand_up`, `stored_placements`, `threads`, `to`, `verify`, `verify_timeout` | `dutchman.convert/1` | the `output` file and required linked-design companions |
| `convert_all` | `board_bodies`, `board_mask`, `board_variant`, `copper`, `diagnostics`, `diagnostics_default`, `history`, `import_only`, `inputs`, `jobs`, `joints`, `journal`, `layers`, `layers[].role`, `layers[].source`, `link_record`, `max_memory_mb`, `no_memory_check`, `no_stand_up`, `out_dir`, `overwrite`, `part_positions`, `preset`, `project`, `report_anon`, `report_counts`, `report_key`, `report_salt`, `search`, `sketches`, `solidcraft`, `solidcraft_version`, `stand_up`, `stored_placements`, `threads`, `timeout`, `to`, `verify`, `verify_timeout` | `dutchman.convert-all/1` | designs and the default log inside `out_dir`, plus `journal`, `report_anon`, and `report_key` at their specified paths |
| `formats` | none | `dutchman.formats/1` | nothing |
| `read_report` | `input` | `dutchman.convert/1` plus `loss_groups`, with private local names and paths | nothing |

The formats report includes each reader's status and cadmpeg's published headline
`level` (`L0`–`L9`, or `null` when none is published). The level supplements the status.

| Argument | Type | Meaning |
|---|---|---|
| `input` | string | Absolute path of a native CAD file: `.f3d`, `.f3z`, `.ipt`, `.iam`, or `.sldprt` or `.FCStd`, or an OpenSCAD `.scad` script. |
| `output` | string | Absolute path of the `.sc` file to write (`.solidcraft` and `.solvecraft` also work). An existing file is replaced, unless `overwrite` is false. |
| `inputs` | array of strings, at least one | Absolute paths of files, and of folders to search (with their subfolders) for files Dutchman knows. |
| `out_dir` | string | Absolute path of the folder for the designs, keeping paths relative to each input folder. Linked design companions stay beside each design. Created if missing; repeated runs reuse the same paths. |
| `jobs` | integer, at least 1 | How many files to convert at once. Default: the machine's cores, at most 8. |
| `timeout` | integer, at least 1 | Seconds one file may take before it is stopped and reported as failed. Default 1800. |
| `max_memory_mb` | integer | Megabytes one file may hold before it is stopped and reported as failed. Default 0, no limit; a file also stops if the computer really runs low on memory. |
| `journal` | path | A file recording each file's result as it finishes; files it already records, unchanged since, are not converted again. |
| `report_anon` | path | Also write the anonymous report ([`dutchman.report-anon/1`](report-anon.md)) there. The result then carries `report_anon: {"path", "salt"}`; the salt stays private. |
| `report_salt` | 32 hex digits | The salt for the anonymous report's file ids, to get the same ids as an earlier run. |
| `report_key` | path | Write the key from each anonymous id to its file's path there. Keep it private. |
| `preset` | string | `fast`, `standard` (default), or `full`; see [Choosing what to keep](#choosing-what-to-keep-and-estimating-cost). |
| `history`, `sketches`, `joints` | boolean | Narrow the preset; each defaults to true. |
| `no_memory_check` | boolean | Bypass the estimate refusal, Standard's history budget, and automatic history-check skipping; default false. |
| `dry_run` | boolean | `convert` only: return estimate, choices, and fits without decoding or writing; default false. `output` is optional when true. |
| `import_only` | boolean | Leave feature history out; keep geometry and the preset's reference sketches. |
| `verify` | boolean | Check a converted history in SolidCraft. Default `true`; skipped, and the history marked unverified, when no `solidcraft-cli` is found. |
| `solidcraft` | string | Path of `solidcraft-cli` for the check. Default: `$SOLIDCRAFT_CLI`, else `solidcraft-cli` on `PATH`, else the one inside an installed SolidCraft app (macOS `SolidCraft*.app`, newest first; Windows `Program Files\SolidCraft`). |
| `solidcraft_version` | string | Target release as x.y.z, at least 0.18.2. Default: the found CLI's version capped at the default, else the default (currently 0.69), including when `verify` is false. |
| `verify_timeout` | integer, at least 1 | Seconds the check of the saved design may take before it is reported as not confirmed. Default 120. The checks made while the design is built have no time limit, so that every computer writes the same design. |
| `stand_up` | boolean | Always rotate so +Y becomes SolidCraft's +Z axis (+90° about +X). By default a design is stood up only when its source states that it is Y-up. |
| `no_stand_up` | boolean | Keep the file's axes and never rotate (the CLI's `--keep-axes`). |
| `overwrite` | boolean | Replace an existing `.sc` file (default true). When false, an existing file is left alone and that file's conversion fails with "already exists". |
| `project` | string | Absolute path of the project folder an assembly's part files are searched in when they are not at their stored paths. Default: the nearest folder above the assembly holding an Inventor `.ipj`, else two folders up; for `convert_all`, each folder given. See [Finding the part files](inventor.md#finding-the-part-files). |
| `search` | array of strings | Absolute paths of more folders to search, with their subfolders, for part files the project folder does not hold. |

The orientation options `stand_up` and `no_stand_up` are optional booleans on
`convert` and `convert_all`. Both default to false, preserving the source axes.
Set only one to true; combining them returns an error asking you to choose one orientation.

An unknown argument is refused (`unknown argument bogus`), as is a missing required one
(`output is required`).

Paths are on the machine running the server. Give absolute ones: a relative path is read
against the server's working directory, which the client chooses.

### Diagnostic logs during conversion

Both `convert` and `convert_all` accept optional `diagnostics` (an absolute file path), or
`diagnostics_default: true` for a unique timestamp file in the platform's default diagnostics
folder. They cannot be combined. Explicit files are appended without retention; the default
folder keeps the newest 50 timestamp logs, including older time-only names. Automatic
names include the Dutchman version and result: `running` changes to `converted`, `failed`
or `stopped` after writers close; a crash or rename failure leaves `running`. Explicit
paths stay exactly as supplied. Reusing another version's log gives an advisory notice. [The guide](troubleshooting.md#diagnostic-logs-for-unfinished-runs)
lists each OS folder and how to review and send a log.

Batch output defaults to `.sc`; targets before SolidCraft 0.25.1 use `.solidcraft`.
Explicit output names are preserved.

For example, call `convert` with `{"input":"/abs/part.f3d","output":"/abs/part.sc",
"diagnostics":"/abs/run.jsonl"}`. `dry_run` writes no diagnostic log.
The log is [`dutchman.diagnostics/1`](json.md#dutchmandiagnostics1): records are flushed as
conversion proceeds, with disk syncs at least every five seconds and at stage changes,
and resource heartbeats every 30 seconds. It survives an interrupted process and contains
no names, paths, design contents, geometry, or messages. Per-member records appear when the
decoder reports them. `convert_all` with `report_anon` shares its salt and ids with diagnostics;
keep the salt and any `report_key` private. These extra files do not change conversion report
schemas or the output format.

## Example calls and replies

Each reply carries the report twice: as `structuredContent`, and as the same JSON in a text
`content` item for clients that read only text. The replies below show `structuredContent`,
with `content` shortened to `…`.

Inspect a file:

The `inspect` report matches `dutchman inspect --json` for the same input and search
options. MCP adds the JSON-RPC reply and tool-result envelope: `structuredContent`
holds the report, `content` holds the same report as JSON text, and `isError` is
true when the report's `ok` is false.

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"inspect","arguments":{"input":"/home/me/designs/solidworks_cube.sldprt"}}}
```

```json
{"jsonrpc":"2.0","id":2,"result":{"isError":false,"content":"…","structuredContent":{
  "schema":"dutchman.inspect/1","ok":true,
  "input":{"format":"solidworks_part","format_name":"SolidWorks part (.sldprt)","path":"/home/me/designs/solidworks_cube.sldprt"},
  "geometry":{"bodies":1,"faces":6},
  "conversion":{"possible":true,"reason":null},
  "mode":"import",
  "verification":{"status":"not_applicable","reason":"the design carries no feature history"},
  "history":{"features":[],"mapped":0,"total":0},
  "losses":[
    {"level":"Degraded","stage":"project","upstream":"cadmpeg","code":"sldprt/source.dialect-unverified","subject":"sldprt/source.dialect-unverified","message":"the document carries no swSolidWorks swVersion declaration, …"},
    {"level":"Degraded","stage":"project","upstream":"cadmpeg","code":"sldprt/config.inferred-without-native","subject":"sldprt/config.inferred-without-native","message":"1 configuration state is inferred from geometry partitions without native configuration definitions."}]}}}
```

List what a file holds (shortened):

```json
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"contents","arguments":{"input":"/home/me/designs/design_sketch_constraints.f3d"}}}
```

```json
{"jsonrpc":"2.0","id":7,"result":{"isError":false,"content":"…","structuredContent":{
  "schema":"dutchman.contents/1","ok":true,
  "input":{"format":"fusion_archive","format_name":"Fusion archive (.f3d)","path":"/home/me/designs/design_sketch_constraints.f3d", …},
  "solidcraft_version":"0.43.0",
  "parts":[{"name":null,"bodies":1,"features":1,"parameters":2,"history_reason":"no feature in the history builds geometry"}],
  "bodies":{"count":1,"items":[{"part":null,"name":null,"kind":"sheet","hidden":false}]},
  "features":{"count":1,"verdicts":{"after_blocker":0,"left_out":0,"mapped":1,"needs_solidcraft_check":0,"not_needed":0,"not_supported_yet":0},
    "items":[{"part":null,"ordinal":0,"kind":"sketch","name":"Sketch 1","variant":null,"suppressed":false,"verdict":"mapped","reason":null}]},
  "parameters":{"count":2,"items":[
    {"part":null,"name":"d1","value":10.0,"unit":"mm","expression":"10 mm","feature":"Sketch 1"},
    {"part":null,"name":"d2","value":10.0,"unit":"mm","expression":"10 mm","feature":"Sketch 1"}]},
  "losses":[…]}}}
```

Convert one file:

```json
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"convert","arguments":{"input":"/home/me/designs/synthetic_cube.ipt","output":"/home/me/designs/cube.sc"}}}
```

```json
{"jsonrpc":"2.0","id":3,"result":{"isError":false,"content":"…","structuredContent":{
  "schema":"dutchman.convert/1","ok":true,
  "input":{"format":"inventor_part","format_name":"Inventor part (.ipt)","path":"/home/me/designs/synthetic_cube.ipt"},
  "output":{"format":"solidcraft/23","path":"/home/me/designs/cube.sc"},
  "mode":"import",
  "verification":{"status":"not_applicable","reason":"the design carries no feature history"},
  "history":{"features":[],"mapped":0,"total":0},
  "losses":[
    {"level":"Degraded","code":"inventor/rse.segment-pair-untyped","subject":"inventor/rse.segment-pair-untyped","message":"Retained 1 structurally paired RSe segment without record semantics."},
    {"level":"Info","code":"step/attribute.source-record-not-written","subject":"step/attribute.source-record-not-written","message":"7 source attribute records were not written to STEP"},
    {"level":"Info","code":"step/native.source-record-omitted","subject":"step/native.source-record-omitted","message":"67 source-native records were not represented in STEP"},
    {"level":"Info","code":null,"subject":"history","message":"flattened: the design carries no feature history"}]}}}
```

## Convert result fields

The following paths describe the single-file `convert` report in `structuredContent`
(and its identical text JSON). `[]` means each array entry. Fields may be absent when
not applicable; null means unknown or unavailable. A dry run returns only `ok`,
`estimate`, `choices`, and `fits`. The examples above are shortened, not exhaustive.
Format-specific and optional verification details follow [JSON reports](json.md).

| Field path | Meaning |
| --- | --- |
| `schema` | Report schema (`dutchman.convert/1`). |
| `ok` | Whether conversion succeeded. |
| `version` | Dutchman version. |
| `commit` | Build commit, or `unknown`. |
| `os` | Host operating system. |
| `arch` | Host architecture. |
| `solidcraft_target` | Selected SolidCraft release, or null. |
| `input` | Source metadata. |
| `input.path` | Local source path. |
| `input.format` | Source format identifier. |
| `input.format_name` | Readable source format. |
| `input.program` | Source CAD program family. |
| `input.extension` | Source extension. |
| `input.words` | Readable source kind. |
| `output` | Written design metadata. |
| `output.path` | Local output path. |
| `output.format` | Output format identifier. |
| `mode` | `history`, `partial_history`, or `import`. |
| `verification` | History check outcome. |
| `verification.status` | Check status. |
| `verification.reason` | Explanation, or null. |
| `history` | Feature history outcome. |
| `history.mapped` | Mapped or unnecessary feature count. |
| `history.total` | Feature count excluding left-out features. |
| `history.rebuilt` | Rebuilt feature count. |
| `history.needing` | Features needing mapping. |
| `history.reapplied` | Reapplied feature count. |
| `history.unchecked` | Rebuilt features whose body was not confirmed against the original. |
| `history.rest_imported_from` | Optional first feature retained as imported geometry. |
| `history.features` | Source feature outcomes. |
| `history.features[].selected_face_ids` | Optional selected source face identifiers. |
| `history.features[].profile_unverified` | Whether the selected profile lacks independent verification. |
| `history.features[].body_unchecked` | Whether the body this feature leaves was not confirmed against the original. |
| `history.features[].reapplied` | Whether this feature was reapplied. |
| `history.features[].final_body` | Whether this feature represents the final body. |
| `history.features[].source` | Project that refused the feature. |
| `history.features[].category` | Refusal category. |
| `history.features[].upstream` | Project responsible for the refusal. |
| `history.features[].reason_raw` | Original refusal explanation. |
| `history.features[].stated` | What the source states about a blocked feature with an operand that was not read. |
| `history.features[].stated.kind` | Operation, such as fillet or extrude. |
| `history.features[].stated.values` | Stated values by their place in the operation, in millimeters and radians; `unread` marks an operand that was not read. |
| `history.features[].stated.truncated` | Whether some values were left out. |
| `part_positions` | Assembly placement outcome; present when part positions were read. |
| `part_positions.mode` | Placement mode used: `smart`, `last-shown`, or `first-placed`. |
| `part_positions.total` | Occurrences considered, each counted once. |
| `part_positions.displayed` | Occurrences placed from a displayed pose. |
| `part_positions.current` | Occurrences placed from a native current pose. |
| `part_positions.first_placed` | Occurrences placed from a stored first placement. |
| `part_positions.derived_holders` | Displayed holders whose pose came from agreeing displayed children. |
| `part_positions.holder_conflicts` | Holders whose displayed children disagree on a pose. |
| `part_positions.bound_displayed` | Displayed occurrences with a directly bound pose. |
| `part_positions.fallbacks` | Counts of why placement fell back to a first placement. |
| `part_positions.fallbacks.no_current_pose` | No current pose was available. |
| `part_positions.fallbacks.ambiguous` | A carrier did not identify one occurrence. |
| `part_positions.fallbacks.unsupported` | A pose was not rigid or its frame could not be established. |
| `part_positions.fallbacks.joints` | A touching joint did not close or could not be checked. |
| `part_positions.fallbacks.bounds` | Geometry bounds could not be established or were exceeded. |
| `part_positions.fallbacks.instances` | Copies of an inserted design did not keep their relative placement. |
| `part_positions.assumed` | Parts placed on an assumption. |
| `part_positions.assumed[].part` | Part name. |
| `part_positions.assumed[].reason` | `identity`, `later_pose_unused`, or `only_stored_pose`. |
| `up_axis` | Source orientation and the policy applied; present when the orientation is worth stating. |
| `up_axis.mode` | Requested orientation policy. |
| `up_axis.found` | Source up axis, or `unknown`. |
| `up_axis.applied` | `stood_up` or `kept_axes`. |
| `up_axis.origin` | Where the axis evidence came from. |
| `up_axis.reason` | Why the axis is unknown, when known. |
| `up_axis.disagreement` | How assembly parts disagree on the axis, when they do. |
| `up_axis.summary` | Plain explanation of the orientation. |
| `losses` | Conversion losses and informational notes. |
| `note` | Result explanation that is neither an error nor a loss; present when the writer supplies one. |
| `losses[].level` | `Info`, `Degraded`, or `Dropped`. |
| `losses[].code` | Stable loss code, or null. |
| `losses[].subject` | Affected subject. |
| `losses[].message` | Detailed explanation. |
| `losses[].stage` | Pipeline stage. |
| `losses[].upstream` | Responsible project. |
| `losses[].summary` | Short readable summary. |
| `losses[].shown_by_default` | Whether the ordinary report shows this loss. |
| `names` | Retained source names. |
| `source_version` | Optional source application version. |
| `threads` | Worker counts. |
| `threads.requested` | Requested thread count. |
| `threads.used` | Effective thread count. |
| `estimate` | Pre-read resource estimate, or null. |
| `estimate.peak_bytes` | Estimated peak memory. |
| `estimate.seconds` | Rounded duration estimate. |
| `estimate.seconds_exact` | Unrounded duration estimate. |
| `estimate.band` | Overall estimate band. |
| `estimate.memory_band` | Memory estimate band. |
| `estimate.time_band` | Duration estimate band. |
| `estimate.history_memory_uncertain` | Whether the kept history can need far more memory than `peak_bytes`. |
| `choices` | Effective conversion choices. |
| `choices.preset` | Selected preset. |
| `choices.history` | Whether history is retained. |
| `choices.sketches` | Whether sketches are retained. |
| `choices.joints` | Whether joints are retained. |
| `choices.part_positions` | Effective placement mode. |
| `choices.stored_placements` | Whether first-placed positions are used. |
| `verify` | Whether verification was requested. |
| `fits` | Dry-run memory fit, or null when unknown. |
| `solidcraft` | Target and detected release. |
| `solidcraft.target` | Selected target release. |
| `solidcraft.found` | Detected release, or null. |
| `solidcraft.known_newest` | Newest known release. |
| `solidcraft.status` | Release compatibility status. |
| `solidcraft.target_reason` | Why the target was selected. |
| `link_record` | Written local link-record path. |
| `link_record_error` | Why the link record could not be written. |
| `fusion_exporter` | Advice when a Fusion archive fails, is incomplete, or loses history steps. |
| `fusion_exporter.install_command` | Command that installs the Fusion add-in. |
| `fusion_exporter.releases` | Where the exporter's releases are. |
| `error` | Failure details. |
| `error.kind` | Finer step that failed, as `kind` in `dutchman.convert/1` errors; `canceled` when the client canceled the conversion. |
| `error.message` | What failed and what to do next. |
| `error.stage` | Failure stage. |
| `error.upstream` | Responsible project. |
| `history.features[].name` | Source feature name. |
| `history.features[].kind` | Feature kind. |
| `history.features[].status` | Mapping outcome. |
| `history.features[].reason` | Explanation, or null. |
| `history.features[].ordinal` | Source feature ordinal, or null. |
| `history.features[].variant` | Source feature variant, or null. |
| `history.features[].output_ids` | Written feature identifiers. |
| `history.features[].output_match` | How output identifiers were matched. |
| `history.features[].source_id` | Optional source identifier. |

SolidCraft history checks compare each body's position, box, area, and volume. Position
and box checks allow the larger of 0.01 mm and 0.02% of the larger box diagonal
for the center distance and each minimum/maximum coordinate. Volume and area retain their
measuring mesh tolerances. A pair without boxes is compared by area and volume alone.
Face-count differences alone produce no geometry loss, nor do open-shell warnings when the
compared measurements agree. Evaluation errors, unmeshable faces, bodies inside out, solids
without volume, and solids that geometry-only output opens as open shells are still reported;
sheets remain exempt from volume and closed-shell checks. Geometry-only output has no
independent source measurements. These use the existing report fields described in
[JSON reports](json.md).

If cadmpeg's model fails its checks, the reader retries after removing history, sketches,
parameters and associated design records, including parameter links on joints. Geometry and
assembly structure still undergo validation. A successful retry reports a `Degraded` loss
with subject `history`, saying parameters were left out and giving the original failure.

A conversion that fails is a tool error (`isError: true`) carrying its failure report:

```json
{"jsonrpc":"2.0","id":4,"result":{"isError":true,"content":"…","structuredContent":{
  "schema":"dutchman.convert/1","ok":false,
  "input":{"format":"unclassified_part","format_name":"Creo or NX part (.prt)","path":"/home/me/designs/a.prt"},
  "error":{"message":"Creo or NX part (.prt): reading geometry is not supported yet. Export a STEP file for SolidCraft to open."}}}}
```

Arguments a tool cannot take (a missing `output`, an unknown argument, a mistyped value) fail
the same way: a tool error carrying a failure report of the tool's schema, whose `error.message`
says what is wrong. `input` is described when the call names one, else `null`:

```json
{"jsonrpc":"2.0","id":6,"result":{"isError":true,"content":"…","structuredContent":{
  "schema":"dutchman.convert/1","ok":false,
  "input":{"format":"fusion_archive","format_name":"Fusion archive (.f3d)","path":"/home/me/designs/part.f3d"},
  "error":{"message":"output is required"}}}}
```

Error messages are in plain words: they say what happened and, where Dutchman can tell, what to
do next. A system error such as a missing file or a denied permission is described in words, not
by its error number. A report that `read_report` reads successfully is returned as it was saved.

So a client checks `isError`, and finds the reason in `structuredContent.error.message` (or the
same report as text in `content`) whichever way the call failed.

Batch output names are compared without case on every platform. If two inputs would
write `A.sc` and `a.sc` in the same output folder, the second gets `a-2.sc`;
the report explains the numbered name. Inputs in different output subfolders stay separate.

Explicit file inputs with colliding output names receive distinct names such as
`part.sc` and `part-2.sc`, including when `overwrite` is enabled. Each result
records its source in `input.path` and its saved design in `output.path`.

Convert a folder. When any file fails, the whole call is a tool error, but the other files are
still converted and each has its own report (shortened here):

```json
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"convert_all","arguments":{"inputs":["/home/me/designs/project"],"out_dir":"/home/me/designs/converted","jobs":2}}}
```

```json
{"jsonrpc":"2.0","id":5,"result":{"isError":true,"content":"…","structuredContent":{
  "schema":"dutchman.convert-all/1","ok":false,"converted":3,"failed":1,
  "results":[
    {"ok":true,"input":{"path":"/home/me/designs/project/generated_unit_cube.f3d", …},"output":{"path":"/home/me/designs/converted/generated_unit_cube.sc", …},"mode":"import", …},
    {"ok":false,"input":{"path":"/home/me/designs/project/sub/container_metadata_only.f3d", …},"error":{"message":"cannot read this design: no geometry could be read from this Fusion archive (.f3d) file"}},
    {"ok":true,"input":{"path":"/home/me/designs/project/sub/solidworks_cube.sldprt", …},"output":{"path":"/home/me/designs/converted/sub/solidworks_cube.sc", …},"mode":"import", …},
    {"ok":true,"input":{"path":"/home/me/designs/project/sub/synthetic_cube.ipt", …},"output":{"path":"/home/me/designs/converted/sub/synthetic_cube.sc", …},"mode":"import", …}]}}}
```

FreeCAD conversions retain numeric spreadsheet cells and supported formulas as parameters,
resolving qualified object properties to parameter names. Text cells are omitted silently;
unused numeric cells produce `Info` notes. Expression fallback losses name the cause,
such as an unsupported function or an unresolved reference. The CLI and MCP use the same
losses and verification fields. Verification compares the initial geometry; it cannot
certify source dependencies that the decoder did not expose. See
[FreeCAD expressions](freecad.md#spreadsheet-parameters-and-expressions) before relying on
parameter edits, particularly named sketch constraint expressions and object-label references.

## Safety

- **Everything stays on your machine.** The server reads and writes local files only and
  sends nothing over the network. It runs `solidcraft-cli` locally for the history check.
- **What it writes.** `inspect`, `contents`, and `formats` write nothing. `convert` writes only its
  `output` file, matching the selected format. `convert_all` writes converted designs and
  its ordinary log inside `out_dir`. If supplied, `diagnostics`, `journal`, `report_anon`,
  and `report_key` are also written at their specified paths. `diagnostics_default` writes
  in the platform diagnostics folder and retains its newest 50 timestamp logs. A failed file creates no design; a mixed batch
  can still write successful designs, logs, and requested reports. A design is written only
  once it is complete. By default, the server can read and write wherever the account running it can.
  Set `DUTCHMAN_MCP_ROOT` in the server environment to an existing folder to restrict
  explicit file and folder arguments to that root. Relative paths still resolve from the
  server working directory. Parent traversal, absolute paths elsewhere, and symbolic links
  escaping the root are refused before the tool runs, including new output files.
  Refusals name the allowed root. This checks supplied paths; it is not an OS sandbox:
  automatically discovered assembly references, companion files, temporary files, and
  concurrent filesystem changes still require an appropriately restricted server account. Point `output` and `out_dir` at a folder for converted
  designs, and check what your assistant asks for before you approve it.
- **Existing files.** `convert` and `convert_all` preserve existing designs by default, choosing a
  free numbered output name. Set `overwrite: true` only when replacement is intended.
  Replacing a design is atomic: a failed conversion keeps the old design.
- **Caps.** Input files over 1 GiB are refused before they are read. The error names the size
  and cap and asks you to split the design into smaller files in the source CAD program. One `convert_all`
  converts at most 10,000 files and searches folders at most 32 levels deep. An assembly
  brings in at most 1,000 part files and 100,000 placements, nested at most 32 deep. Each
  SolidCraft check stops after `verify_timeout` seconds. A message over 1 MiB is answered
  with an error and skipped.

  Files beyond the 10,000-file cap receive failure reports. Split larger batches into
  separate folders of at most 10,000 files and run each folder separately.
- **Hostile files.** A damaged or unexpected file comes back as an error report, never as a
  crash of the server.

For an unreadable archive, the error keeps cadmpeg's cause and adds advice
to download or copy it again, check its extension, and report it on the
[A file didn't convert](https://github.com/dutchman-cad/dutchman/issues/new?template=file-did-not-convert.yml)
form with the file's anonymous report if the original opens in its CAD program.
For failure reports, request `report_anon`, review that file before sharing, and keep normal
JSON, logs, the journal, the key, and the salt private. Do not attach design files publicly.

Sketch history uses the same conic and constraint mappings as the CLI. Bounded parabolas,
hyperbolas, elliptical arcs up to one turn, and rational quadratic Béziers retain editable
geometry. Periodic and unclamped sketch B-splines retain their exact shape through endpoint knot insertion.
Clamped uniform splines stay one spline; other spacing and repeated interior knots become
chains of exact spline pieces with shared endpoints (up to 200 pieces). Unequal weights
remain unsupported except for the rational quadratic Béziers above. Constraints that cannot
apply to a chain are left out with an Info message; the geometry remains exact.
An unsupported relation appears in `losses` as a counted `Degraded` sketch
message with its reason, while the solved sketch remains mapped. Static sketch patterns
retain point and radius associations; driving count and span parameters still produce a
constraint loss. A relation to geometry outside its sketch is named in the loss with what it
reaches.

Whole-sketch hole placements exclude construction entities; explicit entity selections
can still use construction points or circle centers.

For mirror-containing composite patterns and repeated full-turn endpoints, an attempted
replay that cannot finish keeps the original geometry and reports why. Turning verification
off, or having no usable CLI, still writes unverified history.

Composite feature patterns containing resolved mirrors can map to several ordered timeline
features while retaining one result per source feature in the history report. Each stage
repeats the previous instance set. Chained stages require a target of SolidCraft 0.25 patch 1
or newer; older targets report `needs SolidCraft 0.25 patch 1 or newer` and keep the original
geometry. Single-stage mirrors and patterns still map on every supported target.
A full-turn circular pattern with a repeated seed endpoint
keeps each distinct location once. Replay differences still flatten the history and report
why; body-seeded composite mirrors and unresolved planes remain unsupported.

Body mirror patterns and join/cut/intersect body combines (optionally keeping the tool
bodies) can keep editable history; their bodies must be named by earlier mapped features.
Shells and drafts are refused, since their faces are known only on the final body, where
the feature has already removed or tilted them; they wait on input face geometry.
Replacing a source shape with its mirror is not supported yet: SolidCraft's mirror keeps
the original. Cosmetic threads lack a resolved standard and pitch in CADIR, so assigning
SolidCraft's ISO metric designation would invent thread data; these stop the editable prefix.

A flattened conversion keeps mapped sketches with resolved planes hidden after the imported
geometry for reference, with no features built on them. Its losses include one Info line,
`sketches: kept N sketches for reference`, with `; M left out` if any were omitted. Body
verification is unchanged. `import_only` leaves out history and retains reference sketches when the preset keeps
sketches. Use `sketches: false` as well, or `preset: "fast"`, for geometry alone.

SolidCraft assemblies with multiple top-level designs group each design's features in a
uniquely named timeline folder, keeping feature order and leaving joints outside folders.
Each folder added is listed in an Info loss with subject `timeline folders` and message
`"Name": N features grouped`. Parts and assemblies with one top-level design get no folders.

### FreeCAD output (experimental)

`convert` and `convert_all` accept `to: "freecad"` (default: `"solidcraft"`). For example:

```json
{"input":"/designs/part.f3d","output":"/designs/part.FCMacro","to":"freecad"}
```

Use a `.FCMacro` output path for `convert`; `convert_all` chooses that extension for its
jobs. The GUI uses the same output setting. The result uses `output.format:
"freecad-macro/1"` and the existing history and loss fields. Each macro embeds original STEP
geometry and rebuilds supported features through FreeCAD's public scripting API; parts
whose histories cannot be fully rebuilt retain their mapped prefix and mapped sketches
in a hidden **Rebuilt history (partial)** group, with STEP as the visible final shape when
the prefix differs. The report says `rebuilt N of M features; kept as reference`.
FreeCAD output is unverified and does not invoke SolidCraft or FreeCAD. `import_only` writes STEP geometry alone. See
[FreeCAD output](freecad.md#freecad-output-experimental) for feature coverage and running the macro.

Experimental Assembly output keeps supported joints, through sub-assemblies too, with
resolved connector frames, limits, and grounding. Unsupported operands or joint options
produce specific `joints` losses. An inferred grounded part is reported as `Info`. The macro
checks that solving preserves stored placements; failure removes the joints, restores those
placements, and warns in FreeCAD. `import_only` leaves joints out.

The CLI additionally supports experimental `--to fcstd` to run FreeCAD headlessly, save
and verify a native document, and `--to freecad --verify` to check a macro without saving
a document. These options are currently CLI-only; the MCP FreeCAD macro output above
remains unverified. `FREECAD_CMD` selects the headless executable and
`--freecad-timeout SECONDS` sets its 300-second default limit. See [FreeCAD output](freecad.md#freecad-output-experimental) for discovery,
measurement tolerances, fallback reporting, and the `differs` verification status.

For self-hosted browser conversions, [Dutchman Web](web.md#settings) documents the shared
zip budget, concurrent upload, and saved-data limits, private data folder, and allowed browser
origins. Uploads may be refused with 403 (origin check) or 503 (capacity); the CLI and MCP
reports are unchanged.

FreeCAD TechDraw drawing output is available from the CLI:
`dutchman convert part.FCStd --to dxf [--page NAME]`. It writes one
`part-PageName.dxf` per page; `-o` accepts an existing directory or a file base
(an exact file path with `--page`). An existing page file is never replaced:
the page takes the next free name (`part-Page (2).dxf`) unless `--replace` is set. Page names are FreeCAD
object names. Pages keep neutral view curves, dimensions, annotations, template frames, and
resolved title-block text in millimeter page space. Unsupported content is reported
in per-page JSON `pages` results. No page is an error. See [FreeCAD coverage](freecad.md#techdraw-to-dxf).
DXF conversion is not supported yet by convert-all, the MCP convert tool, desktop,
or web. The MCP formats report includes the additive `drawings` capability list.

The desktop app also offers Fast, Standard (default), and Full presets, with Advanced
checkboxes that leave history, sketches, or joints out. Estimates below 0.1 GB show
**under 0.1 GB**, and times below 60 seconds show **under a minute**, using the CLI’s text
formatter. The file row shows a live total, counting checking only with a usable CLI and checking on. Choices and the checking preference are remembered. Calibrated formats split reading, extra
conversion work after decoding and extra checking in the desktop. MCP keeps the existing
numeric estimate fields; the split is desktop presentation. History
Info messages, including history left out by Standard, appear on its result cards.

SolidCraft conversion results include `solidcraft: {target, found, known_newest, status}`: the selected
target release, discovered CLI release (or null), newest known release, and installed-version
status, even when verification is disabled.
Standard fixes its history budget before decoding for parts and assemblies; if only the
history-free estimate fits, conversion proceeds with one Info explanation. Memory refusals
happen before decoding. See [JSON reports](json.md) for diagnostic platform limits and UTC
log filenames.

With an explicit `solidcraft_version` and `verify: false`, version discovery uses only
cached results; `solidcraft.found` is null when not checked. Otherwise the CLI version
probe has a three-second limit and runs at most once per resolved CLI path per process.
Successful versions are cached across runs until the CLI's size or modification time
changes; see [SolidCraft versions](command-line.md#solidcraft-versions) for cache locations.

SolidCraft reports also include `solidcraft.known_newest` (a version string) and
`solidcraft.status`: `newer`, `too_old`, `older_loses_history`, `current`, or
`none_found`. History notices follow the selected target’s writer gates. These
fields require no network check. See [JSON reports](json.md).

SolidCraft version presentation uses minors: `solidcraft.target` and
`solidcraft.known_newest` now contain `x.y` strings (for example, `"0.50"`), changing their
previous `x.y.z` representation. `solidcraft.found` keeps the full CLI release (for example,
`"0.44.0"`). Status comparisons use minors, so all 0.80 patches are current; 0.81 is newer
and 0.17 is too old. Patch-sensitive writer gates and the internal 0.18.2 verification
floor remain unchanged. Explicit `solidcraft_version` inputs still accept `x.y.z` for
precise gate control.

Anonymous diagnostic logs include timed decoder preparation phases and, on failure, the
failure stage and error category. Model check failures add check-code counts and available
referenced curve-kind counts. A geometry-only recovery rechecks the decoded model in memory
only when failing checks involve history, sketches, or parameters; geometry failures stop
without repeating the decode. Fusion archives also record anonymous `member_classified`
timings for nested scanning, layer classification, and reference metadata extraction before
the first member decode starts. See [diagnostic fields](json.md#dutchmandiagnostics1).

## `repro`: make a minimum reproduction

```json
{"name":"repro","arguments":{"input":"/models/part.f3d","out":"/results/reproduction"}}
```

Runs the default SolidCraft conversion with local diagnostics, then tests independent
archive members and retained CADIR subsets where structured findings permit it. `input`
and `out` are paths on the server; use a fresh output folder. Returns
[`dutchman.repro/1`](json.md#dutchmanrepro1): summary, kit paths, and `anonymous.json`
content. `ok: true` means the kit was written; inspect `anonymous.status` to distinguish
failure from `no_failure_to_reproduce`. Errors without structured finding codes cannot
establish equivalent failures; the kit records narrowing limits.

Only `kit/anonymous.json` is safe to share. `kit/local-key.json` maps ordinals to source
names and stays with the user. Its content is omitted from the response by default.
`include_local_key: true` explicitly returns it **for a client keeping the response local**.
Do not enable that flag for a remote assistant, paste its response into an issue, or
upload the key. The response envelope contains local output paths even without that flag.
A chat assistant can coach from anonymous content while the user looks up names locally.
Follow `kit/next-steps.md` to rebuild a small design and rerun `repro` in a fresh folder.
Send anonymous.json and the rebuilt file only if it reproduces and the user is free to
share it. Never send the original design or local-key.json. The tool uploads nothing.

## Anonymous diagnostic tools

These tools reuse the CLI diagnosis engine. Their results contain part numbers, counts,
fixed error categories and signatures; they exclude source paths, design names, and geometry.
Argument or I/O failures return a fixed anonymous error; inspect the local folder or use the
CLI locally for detailed errors. Paths supplied as arguments stay on the local machine.

| Tool | Required arguments | Behavior |
|---|---|---|
| `extract_repro` | `input`, `out` | Cut, prove, and shrink a private bundle locally without narrowing; send nothing. |
| `verify_repro` | `folder` | Replay a saved bundle locally; return sizes, manifest, and reproduction status only. |
| `diagnose` | `input`, `out` | Rank parts; return the anonymous report. |
| `diagnose_narrow` | `input`, `out` | Rank, isolate, and bisect; resume from checkpoints; return signature, known-problem advice, and recipe. |
| `convert_part` | `input`, `part` | Try a numbered part and discard output geometry. |
| `stop_at_feature` | `input`, `part`, `feature` | Try history through that feature; 0 tries stored shape only. |
| `same_failure` | `input`, `out` | Check a small rebuild against the original signature in out. |
| `make_report` | `input`, `out` | Write the checked small file and anonymous facts to a local ZIP; send nothing. |

All except `make_report` and `verify_repro` accept `time_limit` (positive seconds, including fractions, or strings such as `30s`, `1.5m`, or `2h`; units are case-insensitive, and surrounding spaces are allowed) and a positive
`memory_limit_mb`. The two part-trial tools also accept `neighbors: true`; the older spelling `neighbours` is still accepted. They return
`dutchman.part-trial/1`: `converted` records the trial outcome; `ok` says the tool ran.
The other tools use the existing diagnose, narrow, same-failure, and made-report schemas,
with local `paths` omitted. No tool submits a report. The local report ZIP has the fixed
name `diagnose/dutchman-report.zip` under `out`; ask the user to review it before sharing.
Use `doctor` for folder checks, as described below.

See the [paste-in prompt](troubleshooting.md#diagnose-with-an-assistant).

### Local folder and STEP checks

Assembly completeness separates `placed` (geometry or child holders) from
`placed_empty` (leaf parts with no bodies) and `unplaced` (part names mapped to counts
whose archive positions could not be read). All are included in `placements`;
`unplaced` is excluded from `placed`. Unreadable local and xref positions, including assumed
identity positions and their dependent children, mark the result incomplete and
`verification.status` partial and JSON `ok: false`, even when output was written.
This includes single designs whose local components stay flattened because their
occurrence poses could not be read. Decoded bodies absent from all written component
occurrences are counted in `completeness.left_out` with their cause.
The summary and desktop and web cards show empty placements separately and mark the
assembly incomplete. Empty leaves add Degraded losses naming their anonymous part
numbers; child holders do not. Solid regions reduced to open sheets add a counted
Degraded geometry line; intended sheets do not. Doctor includes anonymous placement
counts and findings for empty placements and solids reduced to sheets.

`doctor` takes `input` (folder or ZIP), `out`, optional `jobs`, `memory_mb` (total
converter memory), `time_limit` (seconds per part), `step_path`, and `part` (report
target). It returns `dutchman.doctor/1` with anonymous file numbers and findings grouped
by signature. Checkpoints, converted designs, and the local key stay in `out`.

`diagnose` also accepts `step_path`, `part`, `memory_mb`, and `narrow`. Its anonymous
`report` includes the STEP comparison; `narrow: true` returns the same recipe and
known-problem results as `diagnose_narrow`. Both ranking tools and `compare_step` accept
`memory_mb` (at least 256) as an alternative to `memory_limit_mb`; supply only one.
`compare_step` takes `input`, optional `step_path`, `part`, `time_limit`, and either
memory limit, and returns `dutchman.compare-step/1`. Without `step_path`, an unambiguous
same-name adjacent STEP is used. Comparisons return anonymous evaluated body numbers
and measurements, worst first. Body numbers are not assembly diagnose part numbers.
`unavailable` or `incomplete` is not a passing geometry check. Findings are advisory;
ask for confirmation before treating a visual difference as a defect. Neither tool
sends a file or opens a report. STEP files may be shared only through private sending.
Doctor's `geometry_checks` use the same anonymous measurement structure for stored source
versus converted bodies, with the conversion's joint setting and assembly pose.
Bounds and placement allowances have a 0.1 mm floor and
a 0.5 mm ceiling; volume and area allow 1%. Structural findings also include
`geometry_untrimmed_torus` for a toroidal face with no trim loops sharing a shell
with other faces. A whole torus in its own shell is allowed. Placement sanity also
uses the conversion's joint setting. See [calibration results](doctor-calibration.md)
for the observed false-positive rate and coverage. Optional local snapshot
pairs never enter the tool result.

<a id="report-preview-and-sending"></a>
Converted files are reportable too. For lost features, wrong placement, or missing colors,
call `report_preview` with a fresh `folder`, the file's diagnostic `report_id`, its
`source_format` (for example `f3d`) and `signature: "converted-with-problem"`. This prepares
an anonymous summary without opening or sending the design. Review the returned `metadata`
with the user, then call `report_submit` with `choice: "summary"` only after consent.
There is no description field in the supported anonymous envelope; use the private DM
or GitHub form for a description without private names or paths.
The CLI equivalents are `dutchman report --folder FOLDER --report-id ID --source-format f3d
--signature converted-with-problem`, followed after review by
`dutchman report --folder FOLDER --send-summary --yes`.

`report_preview` takes `folder` and, for a new report, `report_id`, `source_format`
and `signature`. Reuse the diagnostic file id. The result shows parts and sizes,
never bundle contents or claim secrets. `metadata` shows the exact summary envelope with
default consent. Use the folder saved by `extract_repro` to
preview a proven bundle; a new report without a bundle offers summary. Nothing is sent.
`report_submit` takes `folder`, `choice` (`bundle` or `summary`), `public_test`
(default false) and `explicit_yes`. Ask the user for explicit consent to this exact
preview and choice before passing true. A failure does not authorize a later resend.
No tool accepts whole files for anonymous upload. Use the private Discord steps instead.

Report summaries identify the authoring app from the native format, such as Fusion or
Inventor. Exchange formats and unclassified `.prt` use `unknown` because their authoring
app cannot be inferred. The build version is included alongside this information.

Desktop anonymous reports take `versions.solidcraft` and `run.verify` from the saved
conversion report, so changing the installed CLI or verification setting afterward does
not rewrite what checked that file. No schema fields change.

The desktop report review selects the anonymous summary when no bundle is available.
Its **Send** button becomes **Retry** after a delivery failure.

`extract_repro` takes absolute `input` and `out` paths, with optional `time_limit` and
`memory_limit_mb` as for diagnose. It cuts, proves, and shrinks a local reproduction bundle
without narrowing. `verify_repro` takes the absolute `folder` containing the saved
`bundle.json.gz` and `prepared.json` and rechecks its signature. Both return anonymous
results: availability or reproduction status, sizes, signature hash, and the manifest;
never paths, checker messages, entity identities, or geometry. Neither sends anything.
`report_preview` can use that same folder to review the saved bundle. Bundles are the
default when available. The entire multipart request must fit 25 MiB; a 64 KiB
reserve keeps bundles below the cap. Preview checks metadata and framing overhead
before marking a bundle sendable. Use the private Discord steps or summary when it will not fit.
Decode refusals have no bundle yet.

A cut refused by the fragment limits returns a normal unavailable-bundle result,
with a plain explanation and summary or private-send options; it is not a tool error.

## Assembly placements

Conversion tools accept `copper`: `"outer"` (default) reads a circuit board's top and bottom copper;
`"all"` also reads each inner copper layer, when the installed electronics module supports it (else the outer layers
are read and the report says so).

Conversion tools accept `part_positions`: `"smart"` (default), `"last-shown"`, or
`"first-placed"`. Smart accepts current poses only when touching joints close (or there are
none), geometry fits in first-placement assembly bounds grown by 10%, and repeated inserted
designs move together. It keeps first placements when a check fails or cannot be established.
Last-shown uses available current poses without those checks; first-placed ignores later
moves throughout. Joints work from the selected placements.

Smart and last-shown prefer decoder-bound saved-scene displayed poses, without current-pose
guards. Only bound rows are used; ambiguous and unbound rows are skipped, and an absent
arena supplies none. Fallback current poses may be stale. To restore the old
placement choice, pass `part_positions: "first-placed"`. The boolean `stored_placements: true`
remains an alias; conflicting choices are rejected. Reports and dry runs include
`choices.part_positions`; successful reads add an Info summary and `part_positions` rule
counts and fallback reasons. `choices.stored_placements` remains a compatibility boolean,
true only for first-placed.

Missing assembly holder poses are inferred bottom-up from displayed children only when
their world-pose estimates agree within 0.001 mm and 1e-6 rotation entries. Conflicts keep
the existing placement source and are reported. JSON `part_positions` adds `derived_holders`
and `holder_conflicts`; `bound_displayed` and `derived_holders` partition `displayed`, preserving the displayed/current/first-placement total.

Local CLI and desktop progress names the running part or stage and its elapsed time,
including “Still …” notices and full-sentence check-limit consequences. Durations use one
format, such as `1 min 1 s` or `2 min`. Desktop folder runs keep the longest-running file,
its stage and step visible below the completed count, with the number of other active files. See
[progress during conversion](command-line.md#progress-during-conversion). MCP final reports
are unchanged; running names are excluded from anonymous diagnostic logs.

A Fusion mesh body (an imported STL, OBJ, or 3MF, or a scan) is kept as a SolidCraft mesh
body. Dutchman writes the triangles cadmpeg decodes as one Mesh feature, in millimeters with the
design's placement already applied, in a component of its own that is stood up like the solids
(Fusion designs are Y-up), and the report says
"mesh kept as a mesh body (N triangles)". Equal vertices are welded so a closed mesh stays
closed, degenerate triangles are dropped, and a mesh body's name and color carry over. Shading
normals the source stores per corner are kept for SolidCraft 0.40 and newer. SolidCraft's file has
no hidden state for a mesh body, so one hidden in Fusion is shown and the report says so.
A design that has only mesh bodies converts to a design of those meshes; there is no history to
replay, so the check reads "not applicable". A design with both solids and meshes converts its solids
as before and adds the meshes after they are checked, so the meshes never affect the history check.
Meshes of parts an assembly places are not written yet. FreeCAD and SolidWorks output cannot keep a mesh
body: for a design of meshes alone they still say "it has mesh bodies (N), which Dutchman
doesn't convert yet, and no solid bodies could be read" and ask you to convert the meshes to
solids in Fusion, then save a new copy. The count comes from typed mesh selections and from
decoded meshes, also those of a design without a mesh-import feature, such as a mesh-workspace
design; a mesh counts once.
An undecoded mesh container or an unresolved source alone cannot supply a count, so the existing read
error remains. Designs with both B-rep and mesh bodies report reader losses for meshes it could not
decode.

The desktop report panel stays visible below output controls in wide windows. Narrow
windows pin **Report a problem…** (or **Report this design…** with a result selected) above
**Convert**; it scrolls to the full numbered cards in the page. Discord comes first, with
a **File a GitHub issue ↗** backup button (a public issue under the user's GitHub name).
**Review and send report**, beside it, opens review before direct cloud upload.
Partial history says **Partly converted**; geometry-only or flattened results say
**Converted, no history**, in amber. Full history keeps **Converted** in green unless
degraded content needs review. Report fields
and CLI/MCP behavior are unchanged.
Onshape up-to-next extents use exact intersections with stored input faces to prove
coverage and first termination over closed profile boundaries. Face/cap attachments
need stored complete frames. Thin walls from Onshape are not supported yet;
the original shape is kept. Missing or contradictory data retains the
existing named loss and final STEP geometry; region holes use closed-boundary
containment and closed-form line/conic intersections, never area or finite samples.

## Fetch an Onshape snapshot

`onshape_fetch` accepts `document_url` (required), `out` (optional file path),
`version` (optional immutable Onshape version ID), `bearer_token_file` (optional private
local OAuth token file path), `min_interval` (optional least seconds between Onshape API calls, and before the next fetch starts, from 0 to 31536000; default 0 adds no wait and a 429 still waits for `Retry-After`), and `max_calls` (optional hard ceiling on real HTTP calls, which also allows the fetch; cached replies cost none). The tool never prompts. Omit `max_calls` and it first lists the document and estimates the calls the fetch needs; at 50 or fewer it fetches (the limit grows with the document up to 2000), and above 50 it stops before fetching with error `onshape/approval` and `estimated_calls` in the result. Onshape's Free plan allows 2,500 calls a year, so the calling agent should ask its user, then call again with `max_calls` set. It advertises input and output JSON schemas and returns
`dutchman.onshape-fetch/1` in text and structured content, with `isError` on failure.
API keys remain the default and come from the server's local environment or saved
connection. Alternatively, use `bearer_token_file` or the server process environment's
`DUTCHMAN_ONSHAPE_BEARER_TOKEN`; the file takes precedence. The token file contains only
the token and must be private (mode 600 on Unix), regular, UTF-8, and at most 16 KiB.
Unix checks ownership and permissions on the same open handle used to read the token,
refusing symlinks and special files. On Windows, token files are refused because privacy
cannot be checked yet; omit `bearer_token_file` and use the server environment variable.
Never include credential values in tool arguments or chat. Remove API-key environment
variables and saved keys (`dutchman onshape logout`) before using a token; mixed
credentials return `onshape/auth` with zero calls. HTTP 401/403 explains that the token
expired or lacks access: obtain a fresh token with read access, replace it, and retry.
Tokens and remote error bodies stay out of both text and structured reports.
Selecting a token file alongside API-key environment variables reports the authentication
conflict before reading the file on every platform. This tool uses Onshape's network API and your own
allowance and writes a private bundle/cache. Nothing is sent to Dutchman.

Part Studios include features, stored sketch placements, input topology, optional
variables/configuration, and final STEP; same-document assembly references are
fetched too. Version URLs use version paths. Workspace URLs use microversion paths where supported and
workspace paths for STEP/variables, followed by a final head check. One change
triggers a refetch; a second returns `onshape/changed`. Successful bundle manifests
record `consistent: true` and per-file path kinds/microversions. All attempts share
the tool's call budget. See [Onshape](onshape.md#fetching-a-document) for cache and privacy details.
Capturing `sketches.json` costs one additional uncached call per Part Studio. Its
stored frames let face-attached sketches map; older bundles without those frames
retain `onshape/history.not-supported` and final geometry. Fetch them again to
capture the placement.

Offline Onshape bundles can contain sketches alone without a STEP export. Resolved
extrusion-cap sketches, tangent chains, counterbore/countersink hole locations, sketch
construction-line revolve axes, midpoint relations, assigned variables, and symmetric
blind extrudes use the shared converter. Variables become SolidCraft parameters that keep
sketch dimensions, extrude depths, and revolve angles driven; other values using them are
written evaluated with `onshape/history.variable-evaluated`. Suppressed features do not
produce variable-loss reports. Up-to-next ends resolve to the single planar
input face reached by the whole profile; up-to-face ends retain their selected face.
Extruding to or from a planar face at a slant to the sketch needs SolidCraft 0.44 or
newer as the target; older targets retain a named loss and the final geometry.
Planar up-to-face ends bounded by circles or mixed lines/arcs need SolidCraft
0.52 or newer. Fusion also supports starts at those planar faces and resolved
analytic curved ends at that version. `history/extent-face-inferred` reports a
uniquely confirmed Fusion circular start; review that inferred face in SolidCraft.
Unsupported expressions and unresolved external origin references retain named losses;
see [Onshape](onshape.md).

The desktop secondary buttons are **Review and send report** (review before direct cloud upload)
and **File a GitHub issue ↗** (a public issue under the user’s GitHub name).

Meeting 3D curve endpoints do not create relations without a decoded source relation.

Decoded 3D sketches retain supported neutral joins, dimensions, axis directions
and endpoint tangencies on SolidCraft 0.44 and newer; dimensions keep their
parameters. Other relations are reported as not carried. A selected planar line
loop can supply an extrude through a separate planar profile sketch only after
the source body check confirms it. A message saying its planar 3D sketch profile
has not been confirmed means the original shape is retained. Earlier targets
keep their existing output. See [Fusion conversion](fusion.md) for the
remaining spatial constraints and profile limits.

A planar 3D sketch profile copy carries at most 400,000 constraints, including
repeated line occurrences across all relations. If it exceeds that copy limit,
reduce repeated relations and convert again; the original shape is retained.

The [SolidCraft plugin component](plugin.md) is a separate streaming importer front end.
It does not add or change MCP tools. Its evaluator uses the host's existing
command surface through the `evaluate` import, subject to host permissions.

The plugin aborts on host input failures before writing output. Its bounded loss report
prioritizes dropped and degraded losses and includes an explicit truncation notice and
`details.truncation` counts when shortened; see [the plugin contract](plugin.md).

A new-body extrude, revolve, sweep, or loft can still be reported as `mapped`
when its required profile or path is absent from the source and its stored result
is written as a named Import so later features can continue. This fallback runs only
after ordinary mapping and measured inference fail. An unresolved selection in an
existing sketch, an unsupported option, or an unconfirmed measurement keeps its
usual refusal. The Degraded loss `history/body-fallback-imported` explains the
absent input. Recover the original external design to recover the editable recipe.
Cuts and joins cannot use this fallback.

A new-body extrude that ends on a curved face Dutchman cannot rebuild for the target (a
surface kind other than a cylinder, cone, sphere, or torus, a target older than SolidCraft
0.52, or a face it cannot pin down) is also written as its stored result: the source's
history body for that feature, or its final body when no later feature changes it. The
Degraded loss `history/curved-end-imported` keeps the refusal reason, and later features
continue. Joins, cuts, and extrudes with no stored result still stop there.

A sketch whose plane or 3D curves the source does not state, or a Fusion Sketch item with no
plane or curves that could be read, is left out with the Degraded loss `history/sketch-unresolved` instead
of stopping the history. Where only the plane or 3D curves are not stated, later features that
name the sketch's curves directly still map with them; one that needs curves the source does not
give stops with its own reason. A Fusion Sketch item with nothing readable leaves later features
no curves of its own.

Each history row in `dutchman.convert/1` and `dutchman.inspect/1` now includes
`output_ids` and `output_match`, linking it to features in the saved design. A split
can have several ids; dropped or merged rows have none. Inspection returns empty ids
with `not_written`. These fields are additive; schemas and existing fields are unchanged.
See [the JSON report reference](json.md) for the matching values.

## Counts-only anonymous reports

Use `--report-counts --report-anon FILE` with `convert` or `convert-all` to write
`dutchman.report-counts/1`. For MCP `convert_all`, set `report_counts: true` and
`report_anon` to the destination. This opt-in profile holds counts and fixed categories;
it has no messages, file IDs, names, paths, dimensions, or geometry. It cannot use
`report_salt` or `report_key`. Source version bands remain `unknown` when unavailable.
Review the exact file before sharing. This option writes locally and does not authorize
sending; retain the existing user confirmation before sharing a report.
See the counts-only schema in [JSON reports](json.md).

Parallel directed hole placements on one entry plane can supply complete locations
without a source sketch. For SolidCraft 0.44.1 or newer, Dutchman writes an editable
location sketch and a multi-point hole. The hole's form and termination must also
be supported. Each placement still passes the single-hole entry-face checks. Different drilling directions, different entry planes, and
multiple unsigned axes remain not supported yet; the original geometry is retained.
Older targets report `multiple spatial hole locations need SolidCraft 0.44 patch 1 or newer`.
Select SolidCraft 0.44.1 explicitly as the target.

Generated blend-edge identities are opaque CADIR references. An identity without
resolved sketch-entity geometry reports `its generated edge identity has no resolved
source geometry, which is not supported yet`. A numeric feature-local path alone
does not prove which rebuilt edge to select. The editable prefix and original final
geometry are retained; a generated reference with missing or blank fields is still refused.

A variable-radius fillet whose source states its chain start vertex becomes a SolidCraft
variable fillet (0.60 or newer) along one open tangent chain. Without a stated start it reports
`variable fillets need a proven chain direction: their radius stations are not bound to a
source start vertex, which is not supported yet`: carrier sample order alone does not supply a
direction. Other unmet conditions report their own reason starting with `variable fillets`
(closed, branched, separate, or partial chains, stations outside the chain, or an older
target). The editable prefix and original final geometry are retained on a refusal.

The CLI also provides `dutchman preflight <file> --json` for budgeted reading and
history planning without writing a design. The default target gets a forecast;
other targets and exhausted budgets return unknown. This is not an MCP tool.
See [preflight](preflight.md) for tiers, counts, and limits.

Library planning outcomes used by preflight keep empty output ids with
`not_written`; preflight saves no design.

When no final source shape is available, conversion keeps the editable history before the
failed feature, leaves out its dependent suffix, and checks the remaining design again.
The report names the omitted features and the rebuild reason. Conversion stops only if
no usable history remains or the remaining design cannot be made to open.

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

The final opening check also reports SolidCraft warnings that say an imported solid was
not imported, had faces left out, or was imported as surfaces, even when every timeline
feature reports success. These geometry losses name the import feature and preserve
SolidCraft's warning. Compare the result with a matching STEP export before using it.
Ordinary healing notices and open-sheet warnings alone do not establish geometry loss.

The SolidCraft plugin checks estimated memory and time before native decoding. When it
says the design is too large to open inside SolidCraft, use the
[Dutchman desktop app](https://github.com/dutchman-cad/dutchman/releases/latest) to save a
`.sc` and open that in SolidCraft. Its Import report uses the app's result wording and
"Is there a problem? Is something missing?" help, with Discord and Dutchy before GitHub.
See [the plugin guide](plugin.md).

For a local summary of an entire completed folder run, use the CLI
`dutchman batch-report <output-folder>`, or `convert-all --batch-report` during
conversion. After a folder run finishes, the desktop app's **Batch report**
button appears in the bottom bar beside the result counts. It writes the same
Markdown and CSV files, then says `<converted> converted, <failed> failed · Report saved to <output folder name>/`.
The command reads saved per-file reports, not CAD inputs, and writes `dutchman-batch-report.md` and `dutchman-batch-report.csv` locally.
Markdown includes totals for all four outcomes, including zero counts, beneath
its heading. CSV keeps a header and one row per file, without totals.
Columns contain relative input path, output path, outcome, and first reason.
These summaries contain names and paths. Existing MCP tool reports are unchanged.

The [public fixture score workflow](fixture-score.md) runs the CLI on public
fixtures and collects scoreboard evidence. It does not require an MCP server.

Extrudes and resolved revolves accept a profile that explicitly names an earlier active
planar sketch feature with a resolved sketch binding. This selects the whole bound sketch
and keeps the existing source geometry checks. Otherwise the report says "its feature
profile has no earlier active resolved planar sketch mapping; this is not supported yet".
Resolve the producer's sketch binding or provide an explicit neutral profile selection;
a nearby sketch or the final body's contours do not prove that selection.

Profiles from sketch features require SolidCraft 0.45 or newer. Older targets retain
the original geometry and report "profiles from sketch features require SolidCraft 0.45
or newer; choose a newer target to keep this feature editable".

A resolved sketch frame alone does not prove profile geometry. A feature reference whose
sketch contains only points or reference axes is refused with "its sketch feature has no
resolved non-construction profile curves; this is not supported yet". The decoder must
supply the actual profile curves. An empty profile table can still use the complete bound
sketch when its non-construction curves are decoded; no loop or contour is guessed.

### SolidWorks orientation behavior change

SolidWorks parts and assemblies with no recorded up axis now use the format's Y-up
convention: SolidCraft output rotates +90 degrees about +X, taking +Y to +Z.
A recorded source axis takes precedence when available from cadmpeg. Use
`--keep-axes` (alias `--no-stand-up`), or MCP `no_stand_up: true`, to preserve
source coordinates; `--stand-up` / MCP `stand_up: true` forces rotation.
The report uses `up_axis.found: "y"` and `up_axis.origin: "format_convention"`
for this fallback. This adds an origin value within the existing JSON schema;
`mode` and `applied` retain their existing meanings. Inventor defaults are unchanged:
the available fixtures do not establish an up direction.
Conversion tools accept `board_bodies`: `"file"` (default) keeps the board models and fills only missing models with stand-in bodies per part; `"standard"` selects Dutchman packages.

Circuit board mask and variants: `--board-mask conformal|flat` (MCP `board_mask`) selects a solder mask that follows copper (default), or a flat sheet. Advanced › Circuit boards offers Solder mask when the module advertises it. Older modules use their default if the option is rejected.

After conversion, available variants appear on the result card. Choose Convert a variant… to convert one, or pass `--board-variant NAME` (MCP `board_variant`). The module must advertise variant support or list the selected name in its manifest. Reports add optional `board_mask` and `board_variant` strings naming the modes used, and `board_variants`, an array of available names.

Circuit board results say **Converted** in green and describe the layers and part count listed by the electronics module. They do not offer **Add matching STEP** or a feature-history warning.

Circuit board bodies now default to `file`: preserve the board’s own models and use stand-ins only where models cannot be found. Restore the previous behavior with **Part bodies: Standard** or `--board-bodies standard` (MCP: `board_bodies: "standard"`). Cards list stand-ins with their reference, footprint, and expected model path.

For project-local models, place a `3dmodels` folder beside the `.kicad_pcb`, containing KiCad’s `.3dshapes` folders with their usual layout. The project root is the folder holding the `.kicad_pro`; model paths using `${KIPRJMOD}` resolve to that project root, as in KiCad.

`onshape_fetch` accepts optional `assembly_step: true` (default false). For assembly
links this also captures a placed assembly STEP, costing 2 to 22 more API calls including
polls. `assembly_step_note` in the fetch report explains an optional export/save failure;
the bundle still converts. The STEP is an attachment, not a conversion input.

On SolidCraft 0.52 and newer, a through-all cut can also follow a single earlier
new-body extrude or sheet-metal base flange without a decoded body name, provided only
sketches intervene.
Multiple unnamed producers, intervening body operations, and stored result bodies
that do not resolve to one body retain the named
`history/through-all-body-unresolved` loss. A face-profile extrude starting from
the same historical input face with zero offset uses its proven profile plane;
the existing boundary and outward-normal replay checks still apply. On
SolidCraft 0.69 and newer a face profile can also start at another face and end
at a face or a parallel work plane. Older targets keep the original geometry
and report `history/face-extrude-object`. So does an object end after a starting
face with an offset.

Alibre `.AD_PRT` and `.AD_SMP` conversion keeps embedded STEP geometry and
writes datums, parameters, and mapped features as history; it reports
`alibre/history.not-supported` only when no history rows can be written.
If no usable geometry can be read, export STEP from Alibre Design and convert that
file instead. See [Alibre Design](alibre.md).

For circuit boards, we accept `board_bodies: "none"` to place parts without 3D bodies or missing-model notes. We send it only when the installed module advertises that value in `info --json`; older modules keep their behavior and the report explains the unsupported selection.

Board conversion accepts `layers`, an array of objects with `source` and `role`
strings, for example
`[{"source":"purpose:CourtyardTop","role":"silkscreen-top"}]`.
The roles and precedence match the CLI's repeatable `--layer SOURCE=ROLE`.
An electronics module that does not advertise layer mapping returns an error.

Fetch reports include `notes` for non-fatal capture gaps, including unpinned external references.

A client can stop an in-progress `convert` call with a `notifications/cancelled`
notification whose `params.requestId` matches the call's ID (including its string or
number type). Dutchman stops the conversion worker and returns a tool error with
`error.kind: "canceled"`. A stopped writer leaves no partial design at the final
output name; an existing output is preserved. The server continues serving requests.
Cancellation arriving after a conversion completes does not undo its output.

When running the CLI as a process, exit code `3` means **converted with unplaced
parts**. Keep the output and report the part names and counts in
`completeness.unplaced`. Codes `0` and `3` both produce a design; see the
[exit-code table](command-line.md#calling-dutchman-from-another-application).

Explicit diagnostic memory limits must fit in 64-bit bytes. Limits above installed
RAM are accepted unchanged: they are ceilings, not allocations. CLI `--memory-limit`
uses decimal GB, accepts fractions, and truncates fractional bytes; values below
one byte, zero, negatives, and nonfinite values are refused. MCP `memory_limit_mb`
requires a whole number of at least 1 MiB; `memory_mb` requires at least 256 MiB.
Neither alias wins: supplying both non-null values is refused with
"Choose memory_mb or memory_limit_mb, not both", even if they agree.
Errors name the option so you can choose a smaller or supported value.

Conversion reports may include the optional `fusion_exporter` object when a Fusion archive
fails, is incomplete, or loses history steps. It supplies an install command and a releases
URL as advice; it installs nothing. See [the JSON field](json.md) and
[Export from inside Fusion](fusion.md#export-from-inside-fusion).
