---
name: dutchman-converting
description: Use when someone wants a CAD file (Fusion, Inventor, SolidWorks, FreeCAD, CATIA, NX, Creo View, eDrawings, Alibre Design, Rhino, ACIS, STEP, OpenSCAD scripts or offline Onshape bundle) turned into a SolidCraft design (.sc) with Dutchman, through the dutchman-mcp tools or the dutchman command. Covers inspecting first, reader status and refusals (including IGES and Creo), converting one file or a folder, checking the result in SolidCraft, explaining losses in plain words, and making private minimum reproductions of failures.
---

Onshape history dependencies follow consumed operands in their stored order. Deterministic
body, face and edge selections need a unique earlier producer proved by rollback
transitions; unresolved or ambiguous producers retain `onshape/history.not-supported`.
A created-by query may name the proved creator of an entity that later features
modified; its dependency still follows the latest modification. Missing creation
proof, unrelated producers and IDs reused after disappearance remain refused.
Every present scope query list is validated, while an empty list keeps implicit scope.
Thread depth follows explicit `isTappedThrough` and `tappedDepth`, independently of bore depth.
A record the reader cannot convert becomes a named loss and the remaining records continue.
Unreadable or oversized members use `onshape/member.not-supported`; malformed features
remain Native with `onshape/history.not-supported`. Container admission and exhausted
caller resource budgets can still stop conversion. Inspect the reported losses before
relying on editable history.
Thin walls from Onshape are not supported yet; the original shape is kept.

# Converting CAD files with Dutchman

After a failed or incomplete Fusion `.f3d`/`.f3z` conversion, or lost timeline steps,
text-mode commands suggest `dutchman addin install fusion` once per batch. JSON and
quiet mode omit this hint. If the person has Fusion, the separate DutchmanExport
add-in often keeps more timeline steps. The desktop result card opens **Export
from inside Fusion**, also available through Settings' **How to use it**. This is
separate from CAD Lifeboat's bulk exporter. Follow [the seven steps](https://github.com/dutchman-cad/dutchman/blob/main/docs/fusion.md#export-from-inside-fusion).
The `.steps-to-report.json` file describes steps without names; ask the person to
review it before sharing, and never send it automatically.

Component catalogs follow assembly nesting, including repeated insertions.
Assembly files claim their referenced parts, so a project converts its roots
and then its unused parts. Nested placement, visibility, and suppression
overrides apply separately to each insertion.
Alternate representations and instance bodies are not supported yet;
the report names that limitation rather than treating the design as empty.
Onshape Derived inserts from captured, pinned Part Studios become linked Insert Design
components when targeting SolidCraft 0.44 or newer, with supported body booleans kept editable.
Select target 0.44 explicitly when the existing default is older.
Keep the generated `derived-<sha256>.sc` companion designs beside the main result;
edit a companion and use SolidCraft's Update Links to rebuild the host. If conversion
finds an edited companion, choose another output folder; that companion is kept even
when overwriting is enabled. Parallel conversions safely share identical companions.
Earlier targets
report `design/reference.frozen` and keep frozen derived bodies. Missing references,
part subsets, configurations or transformed inserts name the reason under
`onshape/history.not-supported`; fetch a new bundle for missing references.

Derived Boolean conversion requires an explicit stored `keepTools` boolean. Missing or
contradictory choices retain `onshape/history.not-supported`; later records still convert.
Captured studio responses are checked against their own manifest microversion, independently
of the root studio. Fetch a new bundle when the reported reference evidence is missing.

See [Onshape bundles](https://github.com/dutchman-cad/dutchman/blob/main/docs/onshape.md) for the supported reference forms.

For Onshape bundles, review constraint losses even when body verification succeeds.
Each dropped constraint names its source kind and reason; its solved geometry remains.
Origin coincidences and midpoint carriers preserve editable sketch relations.

Features whose source records that they changed no geometry are reported as `left_out`
with reason "changes no geometry in the source"; later features can keep editable history.
When Dutchman can't rebuild such a feature, the reason also says why.

If a reader supplies only CADIR v11 design history, the final geometry is kept and
the report says its ordered selections and evaluation states are not mapped yet.
See [docs/cadir-v11.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/cadir-v11.md) for the pinned reader contract.

Onshape `.onshape-bundle` inputs convert offline through the same inspect/convert
tools and commands. They must contain a root Part Studio, captured derived references when needed, its feature responses,
bodydetails at needed rollback indices, and its final STEP export. Do not request
credentials or upload a design. Explain `onshape/history.not-supported` as a named
history gap with final STEP geometry preserved, and
`onshape/sketch.constraint-not-supported` as a dropped relation with solved curves
kept. Compressed REST queries can resolve built-in plane frames and explicit sketch
region boundaries. Do not treat a deterministic region ID as a whole-sketch pick;
explain a refused boundary using its specific loss. The ordinary history/verification
report still applies. See [docs/onshape.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/onshape.md).
Custom FeatureScript features are not supported yet. The row is `blocked`: give its reason and
use the retained original shape; do not promise that fetching again will change that.
Suppressed custom features are left out.
Ellipses and elliptical arcs retain editable curves. Variables keep units and
expressions, and remain design parameters alongside the STEP fallback even when no
sketch maps. Thin walls from Onshape are not supported yet: the original shape is kept, with
`onshape/extrude.thin-not-supported`. Repeated ellipse trims use solved chord endpoints
and intersection records; outside-face witnesses recover complete closed loops.
Tied intersections remain named losses. Asymmetric chamfers need input reference-face
ordering. Keep final geometry and explain a named loss rather than guessing a side.
Unproven open dividers and exhausted cumulative region-recovery budgets produce
`onshape/history.not-supported` before writing, including with verification off.
Simplify the sketch or split the bundle when the recovery budget is exhausted;
the final STEP shape remains available. Native symmetric distances and parameter
fallback defaults stay unchanged.
Sketch-only Part Studios can omit STEP and convert to sketches alone; with SolidCraft they are
verified by replaying the sketches (no body expected). The reader also
accepts built-in-plane sketches, complete tangent edge chains, hole `locations`
with counterbore/countersink entries, construction-line revolve axes, midpoint relations,
assigned variables and symmetric blind extrudes. Face/cap attachments use stored
sketch frames from `sketches.json`, checked against their planar input faces.
Missing frames in older bundles retain `onshape/history.not-supported` and final
STEP geometry: ask the owner to fetch again with the current build. Fetching adds
one uncached sketch-information call per Part Studio within `max_calls`. Do not
infer attachment origins or x directions from support faces. Up-to-face ends keep
their selected face; up-to-next ends require the stored construction proofs.
A planar face at a slant to the sketch, for either a start or an end, needs
SolidCraft 0.44 or newer as the target. Older targets keep a named loss and the
final geometry. Symmetric non-blind bounds remain named losses.
Planar up-to-face ends bounded by circles or mixed lines/arcs need SolidCraft
0.52 or newer. Fusion also supports starts at those planar faces and resolved
analytic curved ends at that version. If `history/extent-face-inferred` appears,
review the inferred Fusion starting face in SolidCraft; a unique complete body
and surface comparison confirmed it.
Fillets and chamfers blend exactly the edges Onshape blended, which needs a SolidCraft 0.40 or newer target; an older target names
that version in the loss. Variable expressions use earlier
variables and bounded arithmetic with compatible units, and become SolidCraft parameters
that keep sketch dimensions, extrude depths and revolve angles driven; other values using
variables are written evaluated (`onshape/history.variable-evaluated`). Suppressed features
do not produce variable-loss reports. FeatureScript evaluation and opaque external origin
references still produce named losses.
If a bundle is marked `consistent: false`, explain that its snapshots differ and
ask the owner to fetch again or use a version link. Older v1 bundles without this
metadata are still supported; do not require a fetch solely because it is absent.

On Windows, the per-user MSI installs `dutchman`, `dutchman-mcp`, and `dutchman-gui` under
`%LOCALAPPDATA%\Programs\Dutchman` and adds that folder to the user PATH. Start a new
terminal or restart the MCP client after installation. MSI copies update from the app's
**Install (closes Dutchman)** button; Scoop copies keep **Update with Scoop**, and portable
ZIP copies offer **Update now**, then **Restart now** after verification and replacement. Uninstall keeps settings and diagnostic logs.

<!-- cli-options: root -->
The `dutchman` command also dispatches installed Dutchman CAD tools such as `pilot` and
`fixtures` through `dutchman-<tool>` beside the command or on `PATH`. `dutchman --help`
lists them. These external commands provide their own interfaces; the conversion MCP tools
and JSON reports described here retain their existing schemas.

<!-- cli-options: convert -->
The full CLI also accepts `dutchman part.f3d` (or `dutchman convert part.f3d`) and derives
the output beside the input from `--to`. An existing file is never replaced: the design is
written to the next free name (`part (2).sc`), and `--replace` (or `--force`) replaces it.
An output pointing to the input itself is refused, including through symlinks or different
case on a case-insensitive disk; choose another path with `-o PATH`.
`--force` conflicts with `--no-clobber`, which does nothing now. MCP output paths remain required.

For public Fusion (`a360.co` or `*.autodesk360.com`) and Google Drive file shares, use
`dutchman convert '<url>' -o design.sc`, or paste/drop the link into the desktop app and
choose Convert after the download. Omitted CLI output goes in the current folder.
Saved `.url`/`.webloc` shortcuts can be dropped; if a browser's raw link drop is not
delivered by the desktop toolkit, paste it instead.
Only public downloads needing no login work. Drive uses `uc?export=download` and handles
its virus-scan confirmation; Fusion needs a public download exposed by its share page.
Downloads are limited to 200 MB and two minutes, use only provider HTTPS hosts, and live
in temporary folders that are cleaned up, including on CLI cancellation or a closed
output pipe. The deadline includes DNS, connection, TLS and body streaming; connections
use screened public addresses and refuse local, private and cloud metadata destinations.
Private/expired links or unavailable Fusion
downloads ask for a manual download and file drop. Never ask for login credentials.
MCP tools still require local paths; download the file locally before calling them.
Reports describe temporary local inputs and never include the original share URL.

SolidWorks parts convert in their saved configuration when its body membership is known.
An Info note counts bodies left out from other configurations and names the saved configuration;
bodies with unknown membership stay.

<!-- cli-options: convert -->
Dutchman converts native CAD files into SolidCraft designs. Use the `dutchman-mcp` tools when
they are connected (`inspect`, `contents`, `convert`, `convert_all`, `formats`, `repro`); otherwise run the
`dutchman` command with `--json`. Both return the same reports, described in Dutchman's
[docs/json.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md).

A part that holds an imported solid becomes a base-body Import feature at its place in the
timeline. Later features keep editable history when they map. Stored geometry has no recipe
to lose: the report says, at Info level, “This part holds an imported solid; there is no
feature history to bring over”. A part made only of stored geometry is geometry without
history, with no flattened-history warning.

<!-- cli-options: convert -->
For `convert`, `convert-all`, `inspect`, and `watch`, progress goes to stderr: stage and
design updates plus a still-working heartbeat every five seconds with elapsed time.
`--json` makes these `dutchman.progress/1` JSON lines; parse stdout as the final report
(or the existing watch-event stream). `--quiet` suppresses progress. Desktop file cards
show the same information, with a determinate bar when the design total is known. Fusion
`.f3z` updates show stage and elapsed time without a percentage; diagnostic member decode
attempts can repeat and do not establish a unique design completion count. MCP and web conversions return only their final reports; no
progress stream is available.

Resolved assembly progress adds nullable `job` (design and weighted work counts) and
`assembly` (local name and part counts) objects to `dutchman.progress/1`. Keep names
private, like the existing running-part name. Unknown fields from older workers
remain absent or null; do not infer completion from designs read.
Desktop cards show separate job, current assembly, and current feature bars when
the plan is known. The label separates input files (the footer's unit) from planned
designs: "Job: file 1 of 1 · design 2 of 5", even with one input file.
Under the Part bar the step omits the repeated part name, e.g. "Building history: 0 s";
single-part cards and CLI steps keep their named wording. The job bar weights planned source features, falling back to one
unit per design; CLI text puts job and assembly counts before the running step.

Sketch point-to-line dimensions and parallel-line spacing retain their parameter expressions;
point-on-curve coincidences also carry across. For a size edit, check the editable body's
bbox or volume separately from the final imported shape. Cosmetic metric thread annotations
require resolved cylindrical face geometry; a historical face ID alone is reported as
having no resolved input surface geometry.

Offset faces targeting SolidCraft 0.45 or newer bind their historical face points to the
unique earlier named body in the part's history. Circular boundaries use points clear of
both outer trims and holes. An offset-face body blocker means ownership is not proven;
selecting among several input bodies is not supported yet. The original geometry is kept.
Older targets keep the previous point-only representation.

When a feature blocks SolidCraft history conversion, earlier editable features and
resolved sketches are kept live in the part's own timeline, followed by a **Remove** feature that takes away the bodies they make and one **Import** named "Rest of the design" that holds the source's final shape. The visible result is exactly the original shape, with one body per source body. Roll the timeline marker back before **Remove** to see and edit the body the converted features build; to keep modeling from them, delete or suppress the last two features. SolidCraft needs the CLI to name the bodies the features make; without it the kept features stay in a hidden **Editable history (partial)** component beside the visible Import, as before, with their body-building features suppressed so an export holds each part once. The report names the blocker and counts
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
feature budget covers region discovery (including `sketch.inspect`), mapping and all candidate
evaluations; late results keep the refusal.

For SolidCraft 0.44 and newer, extrude joins, cuts and intersections can keep a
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

The desktop Designs list shows one complete estimate sentence for a file, folder, or selection.
Folder and selection summaries use the highest per-file memory estimate and sum the displayed
time estimates; hover over the summary for each file’s sentence. Folder paths wrap and show
the full path on hover. The path and estimate share one paragraph that wraps as needed,
keeping the complete sentence visible at every window width. The compact header keeps the
default window’s controls in view. Estimate values in commands, tools and JSON reports are unchanged.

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

## Conversion choices and memory

<!-- cli-options: convert | convert-all | watch -->
Use `threads: 0` (default) for automatic assembly part concurrency, or
`threads: 1` for serial preparation; a positive number bounds workers. Part count and
available memory cap the actual count. The report records `threads: {requested, used}`.
The core slices components in parallel and reuses identical empty holder models. SolidCraft
parts prepare independently and enter the design in the original order, preserving the
design and loss order; worker failures retry serially. Native decoding remains serial.
Batch `jobs` limits simultaneous files, while `threads` limits part workers per file.
The CLI equivalent is `--threads N` on `convert`, `convert-all`, and `watch`.
`no_memory_check` does not remove the part-worker memory cap.

Use `preset: "standard"` by default. `fast` keeps geometry at the selected placements,
without history, reference sketches, or joints; `full` keeps everything that maps and
never drops history to fit memory. Standard drops history when its
estimate exceeds free memory and the history-free estimate fits, with one Info line
under `history` explaining the choice. `history: false` (also `import_only: true`),
`sketches: false`, and `joints: false` narrow any preset. Sketches needed by retained
history stay; with joints off, the selected placements stay. FreeCAD output honors history
only, not the sketch or joint choices.

Before a costly conversion, call `convert` with `dry_run: true`; omit `output` if desired.
This pre-reads metadata and bounded ZIP directory information without decoding or
writing. Read `estimate` (`peak_bytes`, integer `seconds`, fractional `seconds_exact`, legacy `band`, `memory_band`, nullable `time_band`, boolean `history_memory_uncertain`, or `null`), `choices`
(`preset`, `history`, `sketches`, `joints`), and `fits` (boolean or unknown `null`).
Estimates use measured read, conversion and checking costs where calibrated, with fixed process overhead separated from content growth.
Calibrated read, conversion and check costs add to the existing numeric totals; no JSON
split fields are added. When `history_memory_uncertain` is `true` (SolidWorks files with
history kept), warn that the conversion can need far more memory than `peak_bytes`. The desktop shows the read peak and extra conversion and checking
memory separately, with time for each and the same total in the file row. Whole-second
times round up only after adding the stages. Assembly parts
stored in separate files are not pre-read, and archive assembly structure is confirmed
only during normal decoding. A dry run does not promise that conversion will succeed.

The current phase fits use six public Fusion assemblies and five small Fusion, Inventor
and SolidWorks parts, measured on Linux with four requested workers and SolidCraft 0.30.1.
Total-peak RAM bands are ±45% for `.f3d` and ±30% for `.f3z`; Inventor/SolidWorks larger-part
growth remains a ±100% heuristic, and FreeCAD keeps ±50%. Component costs and their worst
misses are documented in [docs/presets.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/presets.md). These are empirical total-peak
envelopes, not guarantees for unseen designs or individual phases.

Time fits include the requested checking cost, including default geometry checking with
history off. `seconds_exact` adds fractional phase times and `seconds` is its ceiling.
`time_band` stays null: other platforms, worker counts and timeout settings have no fresh
timing calibration. The old multipart speedup fraction is not reused after the shared-index
performance change. Worker scheduling itself is unchanged. `band` remains the shared
compatibility field; use `memory_band` and nullable `time_band` for separate coverage.

`threads.used` is the largest bounded Dutchman part-worker limit selected across conversion
stages and embedded members. It excludes threads inside SolidCraft child processes and does
not measure simultaneously busy CPU cores. Failed worker tasks can retry serially.

<!-- cli-options: convert | convert-all | watch -->
Both converting tools refuse an over-budget run with a message naming the estimate,
free memory, and lighter preset. Prefer that lighter preset. Only use
`no_memory_check: true` when running despite the estimate is intended; it bypasses the
refusal and Standard's history budget, while input and batch worker limits remain.
The CLI equivalents are `--preset`, `--no-history`, `--no-sketches`, `--no-joints`, and
`--no-memory-check`. CLI scripts should use `--yes` to forbid interactive preset
switches; `--yes` and `--json` refuse over-budget runs with exit 2 rather than accepting
extra memory use. Normal JSON reports include `estimate` and effective `choices`.

<!-- cli-options: convert -->
Keep SolidCraft history checking on by default. The peak estimate includes checking;
geometry-only conversion also checks its converted shape, using a separate measured
allowance. The desktop's **Check in SolidCraft** control applies with history on or off.
Conversion-only preflight can allow a run whose check cannot fit. If memory after reading
will not fit the same extra check figure shown by the desktop estimate, verification
ends but the built file is still written. Explain `history_check_skipped` (`needed_bytes`,
`available_bytes`, `reason`) and its message `History check skipped: needs about N GB,
M GB free`. A transport deadline also ends only verification. The report names the
unfinished step and time or memory limit; completed checkpoint batches stay checked,
and remaining written features are `not_checked`, not refused or dropped. Read the
`saved_design_replay` entry in `verification_checks` for those per-feature results.
Geometry construction uses counted work before this report-only check, so the saved
archive does not depend on how far verification got.
Use `verify: false` / `--no-verify` when checking is unwanted. Only use
`no_memory_check: true` / `--no-memory-check` to force requested checks intentionally;
it does not enable a check the user turned off. Desktop Advanced offers **Convert and
check history even if memory is low**. Automatic assembly preparation uses at most two
workers, reduced for dense parts or a large retained preparation queue.

## Ground rules

- **The user's designs stay on the user's machine.** Never upload, paste, attach or send a
  design file, or its contents, anywhere: not to a web service, an issue tracker, a chat or
  another tool. Work with local paths only. If a bug report needs a file, say so and let the
  user decide what to share; suggest a small design they made themselves for the purpose.
- **Use absolute paths.** Paths are on the machine running the server; a relative one is read
  against the server's working directory.
- **Don't overwrite without asking.** `convert` replaces an existing output file and
  `convert_all` replaces same-named designs in `out_dir`. Write to a new file or folder
  (for example `converted/` next to the originals) unless the user said otherwise.
  Replacing a design is atomic: a failed conversion keeps the old design.
- **Say "convert", not "import".** The result is a SolidCraft design; the user's file is not
  changed.

## 1. Check the format

<!-- cli-options: convert -->
Call `formats` for the installed build's formats, status `words` and `converts`.
Its `level` adds cadmpeg's published headline (`L0`–`L9`), or `null` when none is
published; reader status still determines whether conversion can be attempted.
Fusion, Inventor, SolidWorks parts, FreeCAD, CATIA, NX, Creo View, eDrawings, Alibre Design, Rhino, ACIS, STEP, OpenSCAD scripts and offline Onshape bundles
can convert geometry. Creo and NX parts are identified by contents
(they share `.prt`); both convert their geometry, without feature history. SolidWorks
assemblies are recognized without a reader. `input.words` appears on
conversion successes and failures. Reader status describes capability; the actual
history and verification report says what the file kept. CLI `--quiet` hides the volunteer
invitation; JSON and MCP reports never include it.

OpenSCAD scripts (`.scad`) also convert: variables become design parameters and the solids
become editable features with true circles; a dimension, translation, polygon point or loop
count that depends on a variable is written as an expression over the parameters, so editing
the parameter rebuilds the feature (what SolidCraft cannot take keeps its value and is named
as `openscad/parameter-expression`). Constructs SolidCraft has no feature for (`hull`,
`minkowski`, `polyhedron`, `projection`, libraries that are not in the script's folder) come
back as losses with codes starting `openscad/`; read them from the report. `include` and `use`
read only files inside the script's folder. See [docs/openscad.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/openscad.md).

Batch output names are compared without case on every platform. If two inputs would
write `A.sc` and `a.sc` in the same output folder, the second gets `a-2.sc`;
the report explains the numbered name. Inputs in different output subfolders stay separate.

Directory conversion keeps the highest numbered `.prt.N` revision per part, reports older
saves as skipped, and uses the part's base output name without replacing an existing file.
After a refused conversion (except IGES and circuit boards) or a history that did not fully
map, the invitation links to test-file recipes at <https://dutchmancad.xyz/fixtures/> and offers private help:
send the file and its STEP export to Dutchy in Discord.

Every Dutchman download since 0.4.0 includes `dutchman-electronics` beside the program.
It reads Altium `.PcbDoc` / `.PrjPcb`, KiCad 4 to 10 `.kicad_pcb`, Eagle and Fusion
Electronics `.brd`, IPC-2581 `.xml` (revisions B to C), and ODB++ ZIPs.
Settings can update the module into the per-user modules folder.

What the installed build converts is what its `formats` says; check it rather than this
list when unsure.

For anything else, don't try workarounds such as renaming the file. Tell the user plainly:

<!-- cli-options: convert -->
- **STEP (`.step`, `.stp`)**: converts through the geometry path; SolidCraft also opens STEP directly.
- **IGES (`.igs`, `.iges`)**: recognized with `input.words: "open it in SolidCraft directly"`
  and refused before decoding: "Dutchman doesn't convert IGES yet: open it in SolidCraft
  directly (File > Import)." Use SolidCraft's own importer. Batch results retain the same
  refusal; do not invite the user to make IGES test files.
- **SolidWorks assemblies (`.sldasm`)** convert placed parts and sub-assemblies, and mates that
  together fix a rigid, revolute, or slider joint. The report names every other mate with its
  reason; don't guess a joint for it. Keep part
  files beside the assembly, or use `project` / `search` (`--project` / `--search`). Missing
  and unreadable occurrences are left out and reported. If none can be read, the stop message
  names up to three distinct part files to find, with `...` when more are missing.
  Resolved configuration body memberships
  select each occurrence’s geometry as separate components. Alternate states omit history with
  an explanatory note until configuration overrides are supported by the writer. Unavailable referenced configurations
  fall back to the saved active configuration with a Degraded loss per occurrence, naming
  the requested configuration and the saved configuration when its identity is known. Suppressed and mirrored
  components follow cadmpeg's loss notes.
- **Creo**: only the features cadmpeg resolves to a solid are read. When none do, the
  conversion fails with "no geometry could be read"; suggest exporting STEP from Creo and
  converting that.
- **Inventor assemblies (`.iam`)** convert, but need their part files next to the assembly
  (or at the paths it stores). If parts are missing, the report lists them as `Dropped`.

## 2. Inspect first

Call `inspect` with `input`. It writes nothing. Read:

- `conversion.possible` and `conversion.reason`: whether conversion can succeed and why it
  cannot. `ok: true` means inspection succeeded, even when conversion is impossible.
  Unreadable occurrence positions can instead return `ok: false` with partial
  verification and completeness counts after a successful read.
- `geometry.bodies`, `geometry.faces`: what was read.
- `mode`: `history` (editable feature history) or `import` (solid geometry only).
- `verification.reason`: why there is no history, when there is none.
- `history.features`: each feature's `status`; a `blocked` one has a `reason`.
- `losses`: everything that will not carry across intact.

For SolidCraft 0.44 and newer, a sweep can follow a connected chain of proven historical
input edges on one body. Closed chains made from open edges also remain refused until
their start and traversal can be proven. If exact curve measurements are unavailable,
earlier straight-edge blends remain editable. Body-edge proofs need SolidCraft replay
and cannot be proven with
verification off. A stored sketch wire can instead resolve to its own earlier sketch after
matching every entire curve by its source geometry.
Topological guide rails, unproven edges and older targets retain the original geometry
with a named blocker. Explain that reason without guessing an edge of the final body.

A history using these edge paths stays hidden beside the
original unless the full comparison succeeds. This also applies when checking is off
or the original cannot be measured soundly. The original position and shape remain
visible, and the report explains the unverified check. Other histories keep their
existing verification behavior.

Sweep histories support twist, end scale, supported orientations, and one guide rail, with
single-curve whole sketches accepted as paths or rails. A blocked sweep's reason names
unsupported corner transitions, section interpolation, tangent-path extension or
simplification. Explain that the converted design keeps its original geometry.

Holes keep chamfered entries and tapped holes (the bore plus an ISO metric thread label; a
thread's hand, class, and length are listed as losses). Taper, exit treatments, modeled
threads, and bounded entry recesses with drill points on older targets block history: explain the reported reason.
"SolidCraft holes take a drill point only on a plain drilled hole" means SolidCraft 0.21.0
ignores drill points on bounded counterbores and countersinks; conversion keeps the original geometry.
Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry.

Holes ending at a proven earlier planar cap can retain both an entry countersink and
a drill point. For Fusion Extents To, the cylindrical shoulder reaches the face and
the tip extends beyond it. An unproven target still blocks body-building history.

Cosmetic thread contradictions name both the designation's nominal size and secondary
numeric values. Metric labels tolerate decimal rounding and unit-conversion noise.
Matching UNC/UNF values are written as a Unified Thread only for SolidCraft 0.50 and newer
(earlier targets report "Unified threads need SolidCraft 0.50 or newer"); tapped-hole support does not
imply separate Thread support.

Separate modeled Thread features keep their helical shape in the imported final geometry
and stop editable history. When reached in the timeline, a Degraded `history/modeled-thread-retained` loss
preserves the designation when available and explains that an exact groove profile with tolerance allowances cannot be reproduced by
the target modeled thread. Resolved hand, class and diameters alone do not establish an exact mapping.
The designation remains in the report; no cosmetic face selection is guessed on the
threaded final body. See [thread history](https://github.com/dutchman-cad/dutchman/blob/main/docs/history.md).

Planar hole-entry faces can have rounded corners or existing circular holes. Their own
source boundary and SolidCraft replay must prove the face before drilling; placements must
stay inside the filled face and drill inward. A blocked boundary or replay reason means the
original geometry is retained. Straight-cap holes keep their existing conversion path.
This extension requires a target of SolidCraft 0.40.0 or newer; older targets retain the
original geometry with a named reason.

Tell the user what to expect in one or two sentences before converting, for example: "This
part has one body. Its history won't carry across (the fillet's input edges can't be proven),
so you'll get the solid shape without the feature history."

When someone asks what a file holds (its bodies, its features, its parameters) or which
features would carry across, call `contents` with `input`. It writes nothing, runs no
SolidCraft, and returns `dutchman.contents/1`. Verdicts target the newest SolidCraft
release known to the build, without looking for an installed CLI:

Assembly-owned features and parameters are included under their component paths,
with records already present in child parts counted once.

- `bodies.items`: each body's `kind`, `name` and `hidden`.
- `features.items`: the timeline in order, with `kind`, `name`, `suppressed`, and a `verdict`:
  `mapped`; `needs_solidcraft_check` (it maps, but converting keeps it only when SolidCraft
  confirms it; say that a SolidCraft CLI is needed for it); `not_needed`; `left_out`;
  `not_supported_yet` (explain `reason` plainly); or `after_blocker` (an earlier feature stops
  the history, so this one stays in the imported shape).
- `features.verdicts`: the count of each verdict, for a one-line summary.
- `parameters.items`: `name`, `value` with `unit` (`mm`, `deg`, or none), `expression` as the
  source wrote it, and the owning `feature`.

Like `inspect`, its reply holds the file's private names: keep it local.

Sheet-metal histories map base flanges and full-edge flanges on a straight edge of an unchanged
base sheet (one closed outline of lines and arcs) when their own input-edge midpoint, tangent,
and vertices prove the pick. Edges at inward corners, holes, and bends that would cut back a
corner that is not square remain unsupported. Fixed
outer-face heights, inside/outside placement, angles, and bend radii map. An attached rectangular
plate with its paired bend can map on an unchanged L-shaped or notched base: its entire straight
profile edge must be proven, with a square plate of matching thickness. Curved, open, crossing,
disconnected, or collinear base edges and base holes or partial regions remain unsupported
by this proof. Other dimensions
or unproven selections keep geometry and explain the blocked feature. CADIR's hem developed
length has no exact mapping to SolidCraft's outer-face length. Contour flanges map when cadmpeg supplies an open line/arc chain, one blind normal sweep
and material on one side. Their thickness, inside bend radius and supplied K-factor become a
sheet rule; unsupported contour forms keep geometry with the specific reason. Relief settings
use SolidCraft defaults. The pinned Inventor codec does not yet decode contour flanges; do not
promise Inventor contour history until that decoding reaches the pin.
A bend without its mapped attached plate remains blocked.

## 3. Convert

<!-- cli-options: convert | convert-all | watch -->
- One file: `convert` with `input` and `output` (ending in `.sc`; legacy `.solidcraft`
  and `.solvecraft` names also work). Default names use `.solidcraft` for targets before
  SolidCraft 0.25.1.
- Folder outputs keep paths relative to each input folder, so `in/ProjectA/part.f3d`
  writes `out/ProjectA/part.sc`. Same-named files in other subfolders stay separate;
  linked design companions and desktop reports stay beside the design. Repeating a run
  into an explicit output folder reuses the paths and replaces designs unless overwrite
  is disabled. Identical companions are reused; edited companions cause a conflict and
  are kept. Single-file output paths are unchanged.
- Many files or a folder: `convert_all` with `inputs` and `out_dir`. One failure does not stop
  the rest; the call is an error when any file failed, and each file has its own report in
  `results`.
  One batch accepts at most 10,000 files; excess files receive failure reports. Split
  larger batches into separate folders of at most 10,000 files and run each separately.
  Designs and the default log go inside `out_dir`; optional `journal`, `report_anon`, and
  `report_key` files go to their specified paths, which may be outside it.
- `solidcraft_version: "0.25.1"` (CLI `--solidcraft-version 0.25.1` on `convert`,
  `convert-all`, or `watch`) chooses the target release. It must be x.y.z and at least
  0.18.2. The default is the found CLI's version capped at the default, else the default
  (currently 0.69), even with CLI `--no-verify` or MCP `verify: false`.
  Dutchman targets the current SolidCraft with a rolling 14-day window (currently
  0.69–0.80); older targets get simplified features with a named reason.
- `preset: "fast"` when the user wants only the shape. `history: false` (also
  `import_only: true`) removes history while keeping the preset's reference sketches and
  joints. Leave `verify` at its default.

A failed conversion comes back with `ok: false` and `error.message`. The message already says
what to do next; pass it on in plain words. A failed file creates no design. A mixed batch
may still write successful designs, logs, and requested reports.

For unreadable archives, suggest downloading or copying again and checking the extension.

### Reporting a problem

<!-- cli-options: convert-all -->
When a file fails, loses something it should not, or looks wrong in SolidCraft, and the
original opens in its CAD program, point the user to Dutchman's
[**A file didn't convert**](https://github.com/dutchman-cad/dutchman/issues/new?template=file-did-not-convert.yml)
form (for a whole library, the **Library test report** form and
[docs/testing-your-library.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/testing-your-library.md)). It asks for the format, the versions, the operating system,
what was expected and what happened, and an anonymous report for that one file:
`convert_all` with only that file in `inputs` and a `report_anon` path (or `dutchman
convert-all --out-dir converted --report-anon report-anon.json /abs/part.f3d`). The user
reads that report before pasting it; ordinary JSON, logs, the journal, the key, and the salt
stay private. The issue goes on Dutchman even when the report says
`upstream: cadmpeg` or `upstream: solidcraft`. Draft the issue for the user to post; don't
post it yourself. Own design files never leave the user's machine in this flow; only a
synthetic reproduction rebuilt from scratch can be proposed for public sharing.

Desktop anonymous reports take `versions.solidcraft` and `run.verify` from the saved
conversion report, so changing the installed CLI or verification setting afterward does
not rewrite what checked that file. No schema fields change.

<!-- cli-options: root -->
Before drafting any issue, run `dutchman --version` and `solidcraft-cli --version` if
installed, using its full path or `SOLIDCRAFT_CLI` when needed. Record "none" only when no
SolidCraft was installed. Copy the anonymous report's `versions` block verbatim, keeping
nulls unchanged, and include the command outputs separately. State the source program and
version from metadata already reported by Dutchman; ask the user once if missing. If exact
builds are unknown, give the program, desktop or web, and the years the files are from,
for example "Fusion desktop, unknown builds, files from 2020 to 2025". Use this version
collection for reproduction and diagnostic issue drafts too. Doctor's `report.json` has
no versions block; add command outputs separately. An investigation's `summary.md` has a
version header instead; preserve it when quoting, without editing the generated summary.

After the report, show the four tiers of the
[contribution ladder](https://github.com/dutchman-cad/dutchman/blob/main/docs/testing-your-library.md#want-to-go-further) together (chase it
down with a synthetic reproduction, find the cause in cadmpeg, fix it in cadmpeg, finish it
with a Dutchman pull request) and ask once: "How far do you want me to go? (stop here / Tier 1 / Tier 2 / Tier 3 / all the way)". Then do every tier up to the answer without
asking again; stop early only if a tier fails or needs something from the person (a small
design rebuilt by hand, or their GitHub login for a pull request).
Only synthetic files, anonymous reports, and code may be shared after review and permission.

<!-- cli-options: convert | convert-all | watch -->
When conversion hangs or gets killed, enable a live diagnostic log **before** retrying:
MCP `convert`/`convert_all` accept `diagnostics: "/abs/run.jsonl"`, or
`diagnostics_default: true` for an automatically named log. CLI `convert`, `convert-all`,
and `watch` accept `--diagnostics PATH` or `--diagnostics-default`. Explicit files append;
default folders retain ten timestamp logs. They are Windows
`%LOCALAPPDATA%\Dutchman\diagnostics\`, macOS `~/Library/Logs/Dutchman/`, and Linux
`$XDG_STATE_HOME/dutchman/diagnostics/` (default `~/.local/state/dutchman/diagnostics/`).
The app has **Save a diagnostic log (no names or contents from your file)** and
**Open diagnostics folder** settings, **Show the log** after Stop/completion, and an
unfinished-run notice on next launch. Logs flush every record and sync at least every five
seconds and at stage changes. They hold stages, resource heartbeats, anonymous member
sizes and decoder events, and loss-code counts; no names, paths, contents, geometry, or
messages. Per-member records appear when the decoder reports them. For a slow `.f3z`
preparation, compare `member_classified` records by anonymous member id: `ms` is the total,
and `nested_scan_ms`, `layers_ms` and `metadata_ms` locate the stage taking time. These
records precede member decoding and are capped at 100,000 per conversion. Ask the user to review
and share this JSONL log with the Dutchman issue; keep ordinary logs private. A combined
`report_anon` shares its salt and file ids with diagnostics; keep the salt/key private.
See [docs/troubleshooting.md#diagnostic-logs-for-unfinished-runs](https://github.com/dutchman-cad/dutchman/blob/main/docs/troubleshooting.md#diagnostic-logs-for-unfinished-runs) and [docs/json.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md) for the schema.

## 4. Verify in SolidCraft

Never report success on the reply alone.

If macOS blocks SolidCraft, follow the report's first-run guidance: open SolidCraft once
from Applications, then click Open Anyway in System Settings > Privacy & Security, and
try again. Dutchman checks whether the quarantine attribute has the user-approved flag.
Never remove or change the quarantine attribute.

- `verification.status` `verified`: SolidCraft replayed the history and it matches the
  original in body position, box, area, and volume (area and volume alone when a box is
  unavailable). Position and box checks allow the larger of 0.01 mm and 0.02% of
  the larger box diagonal for the center distance and each minimum/maximum coordinate;
  area and volume retain their measuring mesh tolerances. `verification_tolerances` in the
  report states every number the check used; final history checks also compare available
  kernel counts and center of mass against the source.
  `unverified`: written
  without that check (the reason says why, usually no `solidcraft-cli` was found); mention
  that the history has not been checked. `partial`: an editable prefix and resolved
  sketches stay live, then a Remove of their bodies and one Import of the rest of the design; the reason says whether retained
  features replayed. `flattened`: no body-building prefix could be retained, so the design
  keeps the imported shape and any
  mapped sketches with resolved planes, hidden for reference with no features built on them.
  An Info `sketches` line counts sketches kept and, when applicable, left out.

<!-- cli-options: external:solidcraft-cli -->
- Mirrored assembly placements use shared mirrored component geometry, including nested
  reflections. Normal copies keep their original history; mirrored definitions use imported
  geometry only and report history left out. Explain Info `placements` notes as preserved
  reflections, and Dropped `placements` notes as non-finite, scaled, or sheared occurrences
  omitted by zero-based index and kind. Ask the user to check those source placements and
  convert again. Joints touching mirrored components are left out with their pose retained.
- Assemblies with multiple top-level designs group each design's features in uniquely named
  timeline folders, keeping feature order and leaving joints outside folders. Each folder
  added has an Info `timeline folders` note: `"Name": N features grouped`. Parts and
  assemblies with one top-level design get no folders.
- Open the design and look at it: `solidcraft-cli eval /abs/path/design.sc`, or with
  SolidCraft's MCP server, start it on the design (`solidcraft-cli mcp --in
  /abs/path/design.sc`) and call `measure`.
- For partial history, use SolidCraft's `document.inspect` to check each body's `visible`
  flag; numerical `eval` includes hidden editable bodies in its body count and totals.
  Compare the visible bodies with the source's final bodies.
- For full history or an import, check `body_count` against `geometry.bodies` from
  `inspect`, that no timeline entry has an `error` or meshing warning, and that area
  and volume are plausible for the part (ask
  the user for a known dimension if you have nothing to compare with).
- A face-count difference alone does not establish a defect: SolidCraft can merge faces on
  one surface. Geometry-only output has no independent source measurements; timeline
  errors, unmeshable faces, bodies inside out, solids without volume, and solids opened as
  open shells still matter. Sheets remain exempt from volume and closed-shell checks.
- If something is off, say exactly what ("SolidCraft could not mesh 3 faces"), and don't
  claim the conversion is fine.

For a source consisting of one solid body with disconnected lumps, verification can
compare the imported pieces together against one replayed body. Every source region
must remain present; their summed volume and area and combined bounds must agree.
Single-lump and multiple-source-body comparisons retain their existing checks. See
[How a history is checked](https://github.com/dutchman-cad/dutchman/blob/main/docs/history.md#how-a-history-is-checked).

When conversion reports `verification_checks`, explain the individual source comparisons:
volume, surface area, bounds, counts, closure, centroid and evaluated named parameters,
including their quantity kinds.
A `fail` includes the compared evidence; `not_checked` names the missing evidence and must
never be called a pass. Raw kernel face, edge and shell counts are informational: `info` when equal,
`differs` when unequal. These raw count differences never reject a history. Omitted or renamed
parameters are `not_checked`.
Do not claim manifoldness from closure: its check remains unavailable. Entries can describe
a rejected final history even when the delivered design retains the original geometry.

Final SolidCraft history verification also requires matching available merged face
counts per body (`merged_faces` in `verification_checks`). Merged edge counts
(`merged_edges`) are informational: mirror and full-turn revolve operations can split
edges differently across SolidCraft releases while preserving the faces and shape.
Face counts merge adjacent pieces of one surface and periodic seams. Bodies with
free-form or mesh surfaces skip merged totals, since equivalent pieces can have different
surface records. Available analytic surface-kind counts (`analytic_faces`) must still
match for planes, cylinders, cones and spheres. For sources with free-form faces,
explicit analytic counts are minimums, allowing source B-splines to replay as analytic
surfaces. Mesh bodies skip that check too. A mismatch
retains the imported final shape, even when volume and area pass. Raw kernel counts remain
informational.

## 5. Explain the loss report

<!-- cli-options: convert -->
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

The raw messages are technical. Group them by level and translate:

- **Info**: no effect on the shape. Usually say nothing, or "a few internal records that
  SolidCraft doesn't use were left out."
- **Degraded**: carried across in a weaker form. Name the thing affected:
  `f3d/material.not-transferred` says "Materials and appearances were not carried over."
  Ask the user to check the colors and set any missing materials in SolidCraft; the IR
  cannot rule out a default-only material. A sketch dimension "retaining native
  operands" means "the sketch is the right size, but that dimension may not drive it."
- **Dropped**: left out. Always mention these, with the part or feature named.
- History: say which feature stopped it, from `verification.reason` or the first `blocked`
  feature, and that the shape itself is complete.

Keep it short, lead with what the user got ("You have an editable design with 7 features"
or "You have the solid shape, without its feature history"), then what is missing. Don't
call the user's file corrupt or invalid; when Dutchman cannot read something, it is not
supported yet.

Offset datum planes need no building feature when their support resolves or all their
consumers carry independent resolved sketch placements. Otherwise the history reason
names the unresolved plane reference; resolved skipped planes count as `not_needed`.


Body moves require SolidCraft 0.45 or newer. This requirement applies only to designs
with a body move; it does not trigger a general history-loss notice for older targets.
Dutchman keeps resolved translations
and axis-angle rotations, including explicit pivots, when every selected body has
a proven earlier name. CADIR supplies millimeters and radians; the writer never
infers a transform from final geometry. Unresolved body selections, unresolved
point-to-point motion, and copied body result identities remain blockers. Bodies
available only as final geometry also require a captured pre-move body. Older
targets keep the original final geometry with a named version refusal.

Shells require removed faces from their own historical input topology, a resolved
thickness and inward or outward direction, and one earlier named body. A shell input-face
blocker means the source selection or historical boundary is not supported yet; final-body
faces cannot establish which face existed before shelling.

A through-all cut with no earlier named body is `blocked` before replay, with a reason
asking for its body-producing feature to resolve first. Source storage order does not
change replay order: the neutral ordinal controls it.

## Command line equivalents

<!-- cli-options: formats | inspect | contents | convert | convert-all: json; convert-all: out-dir -->
```sh
dutchman formats --json
dutchman inspect --json /abs/part.f3d
dutchman contents --json /abs/part.f3d
dutchman convert --json /abs/part.f3d /abs/converted/part.sc
dutchman convert-all --json --out-dir /abs/converted /abs/project
```

<!-- cli-options: convert-all -->
When explicitly named files share an output name, the first keeps that name and
later inputs get `-2`, `-3`, and so on before the extension. For example,
`first/part.f3d second/part.f3d` produces `part.sc` and `part-2.sc` in the output
folder. This also applies to `a.step` and `a.STEP`, and with `--replace`.
Each JSON `results` entry maps `input.path` to the actual `output.path`.
Existing files can require an additional free-name suffix.

Exit codes: 0 converted, 1 could not convert (report has `ok: false`), 2 usage error,
3 converted but some parts couldn't be placed (the design is written; `ok` is `false` and `reason` says why).
`convert-all` also exits 0 when no designs are found in an empty folder or a folder
with only unsupported files. Its text report points to `dutchman formats` for the
supported file extensions.

FreeCAD signed horizontal and vertical sketch distances convert to positive dimension
magnitudes at their solved positions. Their signed parameters and expressions remain
available; a dependent magnitude parameter drives each negative distance in SolidCraft.

When a sketch reports `constraints not carried`, translate the count and reason as lost
editability: the solved geometry remains exact. The bracketed `#N` labels (with a quoted
source name, such as `#4 "d3"`, when there is one) say which constraints to add again. Coordinate, intersection, coradial,
endpoint tangency, curvature, point symmetry, regular polygon, and repeated dimensions can
now carry across. Static patterns keep point and radius associations, but driving count
or span parameters still need a loss. Bounded parabolas and hyperbolas, elliptical arcs
up to one turn, rational quadratic Béziers, equal-weight rational splines, and clamped
polynomial splines map. Periodic and unclamped splines are clamped exactly by endpoint knot insertion.
Nonuniform spacing and repeated interior knots become chains of exact spline pieces with
shared endpoints, up to 200 pieces; already uniform splines stay one spline. Constraints
that cannot apply to a chain are left out with an Info message. Unequal spline weights
remain unsupported except for the rational quadratic Béziers above. FreeCAD compact periodic sketch knots currently
need normalization in cadmpeg before reaching the mapper. Selected multi-piece elliptical
arcs, unbounded conics, other weighted splines, and text without solved outlines still prevent the sketch's history from mapping.

Fusion consumed tools and removed bodies are omitted only when cadmpeg marks them hidden
and no component owns them, with an Info `bodies` note giving the count. User-hidden
component members stay available, marked hidden (SolidCraft 0.42 and newer open them hidden;
older releases show mixed shown/hidden parts whole), with an Info
note. See the Fusion format documentation.

FreeCAD numeric spreadsheet cells and supported formulas can remain editable parameters.
Qualified object properties bind through decoded parameter identities; renaming preserves
links. Text cells are omitted silently, and unused numeric cells get `Info` notes.
A value-only expression loss gives a specific cause: unsupported function or conditional,
unresolved or ambiguous reference, cycle, or unsupported syntax. A verified initial shape
does not certify edit behavior. The current decoder omits named sketch constraint bindings
such as `.Constraints.width`; their dimensions stay at their evaluated values. Object-label
references require decoded label identities. Check geometry after editing parameters; see
[FreeCAD expressions](https://github.com/dutchman-cad/dutchman/blob/main/docs/freecad.md#spreadsheet-parameters-and-expressions).

<!-- cli-options: convert -->
Closed circular input edges can become editable fillets and equal-setback chamfers when
targeting SolidCraft 0.44.1 or newer. Their source edge must reference an exact
stored circle with center, axis, radius and a full-turn parameter range. Its stored topology must identify one earlier named owning body;
only that body supplies replay candidates, even when another body has a coincident rim.
Missing carrier or ownership evidence, ellipses, and transformed source carriers remain
refused. The rebuilt rim may be split into an edge path or have a different seam. SolidCraft must also confirm the circular carrier's center, axis, radius,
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
Missing evidence keeps the original geometry with a specific history reason. Existing
history statuses, counts and report fields are unchanged.

Constant-radius fillets and equal-setback chamfers map when the feature's own input edge
geometry proves which edge each one acts on in SolidCraft's replay before the blend.
A Fusion chord-length fillet maps on the same terms, as SolidCraft's chord fillet.
Picks on several bodies become one independent blend per body with numbered source names;
the report still has one mapped feature outcome for the source feature.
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

<!-- cli-options: convert -->
FreeCAD can supply that geometry from an earlier base feature's stored shape, including
when its intermediate body is hidden. Unproven source membership or an ambiguous replay
pick stops body-building history before the blend, with the reason reported. Earlier editable
features and resolved sketches remain hidden beside the imported final shape when possible.
`--no-verify` cannot prove blends.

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
Shells and fixed-plane drafts keep editable history when their faces are faces of the
feature's own input topology. Faces known only on the final body, where the feature has
already removed or tilted them, are refused. Drafts need SolidCraft 0.46.1 or newer.
Replacing a source shape with its mirror is not supported yet: SolidCraft's mirror keeps
the original. Cosmetic threads lack a resolved standard and pitch in CADIR, so assigning
SolidCraft's ISO metric designation would invent thread data; these stop the editable prefix.

Constant-radius helical sweeps (FreeCAD AdditiveHelix and SubtractiveHelix) keep their
sketch profile, axis, pitch/height/turn law, handedness, reversed travel, and Boolean
operation as sketch-profile coils only for targets SolidCraft 0.25 patch 1 or newer. Older
targets block the feature with `needs SolidCraft 0.25 patch 1 or newer` and the target version,
preserving the original geometry. Feature parameter
bindings drive dimensions when available; otherwise their resolved values are kept.
Conical helices remain blocked because SolidCraft's coil has no cone-angle or
radial-growth option. Flat spirals map to equation-curve sweeps for targets 0.69 or newer;
one that needs more than a spline's 500 points stays blocked. Check replay verification as for other mapped history.

When cadmpeg's model fails its checks, Dutchman retries after removing history, sketches,
parameters and associated design records, including parameter links on joints. A successful
retry retains geometry and assembly structure, validates them, and reports a `Degraded`
`history` loss explaining that parameters were left out and naming the original check failure.
Duplicate parameter names cannot block this geometry-only validation.

FreeCAD assemblies may hold only external `App::Link` references. Keep their sibling
`.FCStd` parts beside the assembly, or supply `project` and `search` folders. Missing links
are named losses in `completeness.left_out`; the remaining components still convert.
Link arrays place each element once. Grounding fixes the part, and unsupported assembly
joints are reported while stored placements are retained.

### FreeCAD output (experimental)

<!-- cli-options: convert -->
When FreeCAD is the requested destination, pass `to: "freecad"` to `convert` or
`convert_all`; use an output path ending in `.FCMacro` for a single conversion. The CLI
form is `dutchman convert INPUT --to freecad -o OUTPUT.FCMacro`. This does not require the
FreeCAD input feature. Tell the user to run the result in FreeCAD with **Macro > Macros… >
Execute**, or `freecadcmd OUTPUT.FCMacro`, then save the document as `.FCStd` if needed.
The macro embeds original STEP geometry; parts whose features cannot be rebuilt remain
imported geometry, with the mapped prefix and mapped sketches hidden in **Rebuilt history
(partial)** when available. Explain `rebuilt N of M features; kept as reference`,
`history.features` and their reasons, and that the history is unverified until the macro
runs. The original remains available for comparison; a runtime
failure restores it and warns in FreeCAD. Parameter values are kept; source expressions
remain inert text. See [docs/freecad.md#freecad-output-experimental](https://github.com/dutchman-cad/dutchman/blob/main/docs/freecad.md#freecad-output-experimental) for the supported cases and limits.
Assembly macros also write supported joints (through sub-assemblies too) with frames,
limits, and grounding. Explain `joints` losses: unsupported operands/options retain stored
placements, and an ungrounded joint chain gets an inferred grounded part (`Info`). A failed
Assembly solve removes the joints, restores stored placements, and warns in FreeCAD.
`import_only` leaves joints out.

<!-- cli-options: convert -->
For CLI conversions, `--to fcstd -o OUTPUT.FCStd` runs FreeCAD headlessly, saves the native
document and verifies every part against embedded STEP. `--to freecad --verify` checks a
macro without saving a native document. Set `FREECAD_CMD` to one headless executable path (or the Flatpak form)
when discovery cannot find it; `--freecad-timeout SECONDS` defaults to 300 and kills a slow
process. Explain `differs` using the named part and reason; a runtime fallback restores
STEP and adds a specific loss. A macro may be written with `not checked: FreeCAD not found`;
native output requires working FreeCAD. These extra flags are CLI-only and experimental.

For browser conversions, consult [Dutchman Web](https://github.com/dutchman-cad/dutchman/blob/main/docs/web.md) for upload and storage
limits and HTTPS setup. A 403 means the browser origin was refused; a 503 means capacity is
unavailable. Retry after saved jobs expire or adjust the documented server settings.

## Watch an inbox with the CLI

<!-- cli-options: watch -->
For a local, self-hosted inbox use `dutchman watch INBOX --out-dir OUTPUT --json`.
Polling defaults to 5 seconds and settling to 10 seconds (`--interval`, `--settle`).
`--once` handles one scan for cron, and uses the usual bounded batch child workers and
conversion flags. The inbox is only read. Results and `dutchman.convert/1` report sidecars
(`.report.json` or `.failed.json`) go under OUTPUT with relative folders preserved.
Existing unrelated outputs are skipped. SHA-256 state in `.dutchman-watch.json` prevents
retries of recorded content, including failures, after restart. `--json` is an NDJSON stream
of `dutchman.watch-event/1`, not a batch report. Ctrl-C/SIGTERM allows running work a
30-second grace period and saves state. This command has no MCP counterpart.

<!-- cli-options: convert -->
FreeCAD TechDraw drawing output is available from the CLI:
`dutchman convert part.FCStd --to dxf [--page NAME]`. It writes one
`part-PageName.dxf` per page; `-o` accepts an existing directory or a file base
(an exact file path with `--page`). An existing page file is never replaced:
the page takes the next free name (`part-Page (2).dxf`) unless `--replace` is set. Page names are FreeCAD
object names. Pages keep neutral view curves, dimensions, annotations, template frames, and
resolved title-block text in millimeter page space. Unsupported content is reported
in per-page JSON `pages` results. No page is an error. See [FreeCAD coverage](https://github.com/dutchman-cad/dutchman/blob/main/docs/freecad.md#techdraw-to-dxf).
DXF conversion is not supported yet by convert-all, the MCP convert tool, desktop,
or web. The MCP formats report includes the additive `drawings` capability list.

The desktop app also offers Fast, Standard (default), and Full presets, with Advanced
checkboxes that leave history, sketches, or joints out. Estimates below 0.1 GB show
**under 0.1 GB**, and times below 60 seconds show **under a minute**, using the CLI’s text
formatter. Its memory warning offers the same choices with live costs and a total matching
the file row. Checking is counted only with a usable CLI and checking on. **Convert with
these choices** checks queued files again when the conversion fits; if it still will not
fit, proceeding bypasses memory checks for that run only. Choices and the checking preference
return to the main window and are remembered. Numeric MCP estimates stay unchanged. History
Info messages, including history left out by Standard, appear on its result cards.

SolidCraft conversion reports include `solidcraft.target` and `solidcraft.found` (null
when no CLI version is available), even with verification disabled. Standard decides
whether history fits before decoding, for both parts and assemblies; an accepted
history-free budget cannot turn into a memory refusal after decode. Default diagnostic
log filenames use UTC. Heartbeats record process memory and CPU time on Linux, Windows and
macOS.

With an explicit target and verification off, Dutchman uses only cached CLI versions for
`solidcraft.found`; null can mean not checked. Version probes run at most once per resolved
CLI path per process, with a three-second limit. Successful versions also use a disk cache
keyed by the CLI path, size, and modification time; see [docs/guide.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/guide.md) for its location.

SolidCraft reports also include `solidcraft.known_newest` (a version string) and
`solidcraft.status`: `newer`, `too_old`, `older_loses_history`, `current`, or
`none_found`. History notices follow the selected target’s writer gates. These
fields require no network check. See [JSON reports](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md).

SolidCraft names and report targets use minors: `solidcraft.target` and
`solidcraft.known_newest` are `x.y` strings such as `"0.50"`. `solidcraft.found`
retains the full installed version. All patches of the newest minor count as current;
writer gates still use full versions internally. Explicit target inputs remain `x.y.z`.

Diagnostic end records include anonymous failure stage, category, check-code counts, and
available referenced curve kinds. Timed phase records distinguish container preparation
from member decoding and model validation. Geometry-only recovery reuses the decoded model
and runs only for failures involving history, sketches, or parameters; a geometry failure
says the retry was not needed. Do not suggest repeating a long decode to bypass those checks.

## Make a minimum reproduction

Use this when a conversion fails and the original file must stay private.

<!-- cli-options: repro -->
1. Run `dutchman repro FILE --out FRESH_FOLDER`, or MCP `repro` with `input` and `out`.
   A kit with `status: no_failure_to_reproduce` means this conversion succeeded; stop
   and explain that there is no failure to reproduce in this run.
2. Read `kit/anonymous.json` and `kit/next-steps.md`. Use `kit/local-key.json` only in
   a client keeping those names local. A remote chat assistant must ask the user to
   look up the anonymous ordinal themselves, without pasting the key or names into chat.
   MCP omits key content by default; `include_local_key: true` explicitly requests a
   local-only response. Keep the response envelope's local paths out of the issue too.
   Do not read, upload or paste the original design, geometry, ordinary logs or journals.
3. Explain the stage, finding-code set, counts and narrowing limits. Coach one CAD step
   at a time using `next-steps.md`: start a new design, build a simple body, save it,
   and rerun `repro` into another fresh folder. Let the user do the native CAD operations
   unless they have asked for local CAD automation. Do not claim a feature caused a
   geometry check merely because it references the final body.
4. Compare each candidate with the original anonymous report. Keep the same failure
   stage and complete finding-code set; counts may decrease, such as 88 to 1. If no
   structured codes are available, explain that a matching category is only a candidate
   and cannot prove the same failure. Respect the reported limits instead of inventing
   an isolated unit. Continue local reduction or follow the generic body-copy recipe.
   A copied body is for local investigation; rebuild with simple, freely shareable
   dimensions before proposing a shareable file.
5. Once the small rebuilt design reproduces, draft an issue for the user to review and
   post on Dutchman's issues. Collect the versions as described in Reporting a problem:
   run the version commands, copy anonymous.json's versions block verbatim, and state the
   source program/version, asking once if missing. Use only anonymous.json for the other
   technical facts: format, stage, category, finding codes/counts, kinds and anonymous
   narrowing path. Remove source names, paths, entity ids and geometry/parameter values.
   If rebuilding has not reproduced, draft an issue containing only the report facts and state that limit.
6. List anonymous.json and the synthetic rebuilt file with its STEP export and a public
   license such as CC0 as proposed attachments. Include the design only if it reproduces
   and the user is free to share it. Never attach the original file or local-key.json.
   Do not post, attach or upload anything yourself.
7. End by showing the remaining tiers of the
   [contribution ladder](https://github.com/dutchman-cad/dutchman/blob/main/docs/testing-your-library.md#want-to-go-further) and asking once:
   "How far do you want me to go? (stop here / Tier 2 / Tier 3 / all the way)". Then do every tier up to the answer without asking again; stop early only if a tier
   fails or needs something from the person.

The [minimum-reproduction guide](https://github.com/dutchman-cad/dutchman/blob/main/docs/minimum-reproduction.md) has a worked
synthetic example and a prompt usable with any chat assistant or MCP client.

## Project inputs

<!-- cli-options: convert-all -->
`convert_all` accepts ZIP projects in `inputs`, using private bounded extraction (10,000
entries, 4 GiB). It reads Inventor and SolidWorks assembly references, converts assemblies
no other assembly references with their project parts, then converts unused parts. Adjacent same-name
STEP exports are fallbacks when native conversion fails. Read the batch `plan` and the
fallback result's `native_failure` when explaining outcomes. On the command line,
`dutchman convert project.zip` or a folder works directly and defaults to a new
`Project (SolidCraft)` folder beside the input; `convert-all --out-dir` is optional.

Project planning ignores `~$` lock files for every format; they produce no conversion,
failure or skipped-file count.

ZIP directory data and ZIP64 extensible records are limited to 16 MiB each before
the ZIP directory is allocated; entry budgets count every declared entry.

### Anonymous narrowing and rebuilds

Use MCP `diagnose_narrow(input, out)` to rank, isolate and bisect with checkpoints. Results
include a numbered recipe for Fusion, Inventor, SolidWorks and FreeCAD and any exact shipped
known-failure advice. Prefer a workaround when one is reported. For individual trials use
`convert_part(input, part, neighbors?)` and `stop_at_feature(input, part, feature,
neighbors?)`; output geometry is discarded. Trial feature 0 keeps stored shape only.
`diagnose(input, out)` ranks without narrowing. These tools accept `time_limit` and
`memory_limit_mb`; their responses exclude names, paths and geometry.

Ask the user to rebuild the candidate recipe with simple round sizes. Run
`same_failure(input=<small file>, out=<original results>)`, explain any differences, and
only then `make_report(input=<checked small file>, out=<original results>)`. The ZIP is
local at `out/diagnose/dutchman-report.zip` and contains geometry. Do not read the design,
local-key.json or the ZIP into model context. Have the user review it locally and choose
what to share. No diagnostic tool sends anything. Use `doctor` for folder checks, as described below.

## Folder doctor and matching STEP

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

<!-- cli-options: doctor -->
For a folder or ZIP, use MCP `doctor` (`input`, `out`, optional `jobs`, total `memory_mb`,
per-part `time_limit`, `step_path`, `part`) or `dutchman doctor FOLDER --out CHECKED
--jobs 2 --memory-mb 8192 --json`. Repeat the same command to resume. Only top-level
`report.json` is anonymous; checkpoints, the local key and converted designs stay private.
Findings group signatures locally with counts; broad categories are candidates only.

<!-- cli-options: diagnose -->
MCP `diagnose` accepts `input`, `out`, optional `narrow`, `step_path`, `part`,
`time_limit`, `memory_mb` (or `memory_limit_mb`, never both). Durations accept positive seconds, including fractions, or strings such as `30s`,
`1.5m`, or `2h`, with case-insensitive units and optional surrounding spaces. `narrow: true` retains the recipe and known-problem
results of `diagnose_narrow`; ordinary diagnosis returns an anonymous `report` wrapper.
`compare_step` accepts the same measurement arguments without
`out` or `narrow`. CLI: `dutchman diagnose FILE --step EXPORT.step --out CHECKED`.
Unambiguous same-name adjacent STEP exports are discovered automatically. Tool output
contains anonymous numbers only. STEP body numbers differ from assembly diagnose part
numbers; never use a comparison body number as `convert --part` without resolving it
locally. `--part` on doctor/diagnose records a target and does not limit comparison.
Thresholds: 1% volume/area; 0.1% diagonal clamped to 0.1–0.5 mm for bbox and placement.
Face counts alone never flag differences. `incomplete`/`unavailable` is not a pass.
Checks are advisory; confirm findings before reporting them. The observed body-row
false-positive rate on the two placement-golden assemblies is 0/329 (0%); incomplete
rows are not full geometry passes. Placement sanity follows the selected joint pose.
`geometry_untrimmed_torus` means a toroidal face with no trims shares a shell with
other faces. Review the boundary; a whole torus in its own shell is allowed.
Nothing is sent; the STEP itself can be shared only through the private-send flow after the user chooses it.
Doctor's `geometry_checks` compare converted bodies with stored source geometry,
using the conversion's joint setting and assembly pose, except
partial-history outputs with intentionally extra hidden bodies. Private whole-design
snapshot pairs may accompany flags when SolidCraft supports them; never attach these
to an anonymous public report. A file check's Target part buttons save a local target.

<!-- cli-options: report -->
For a converted result with missing features, wrong placement or missing colors, use a
fresh report folder with `report_preview`, the diagnostic file id, source format and
`signature: "converted-with-problem"`. Review its `metadata`; submit only summary after
explicit consent. CLI users can preview with `dutchman report --folder FOLDER --report-id ID
--source-format f3d --signature converted-with-problem` and send after review with
`dutchman report --folder FOLDER --send-summary --yes`. No free-text description is
supported in the anonymous envelope. Describe the problem privately or in the GitHub
form without private names or paths. The desktop offers these actions in its always-open
**Is there a problem? Is something missing?** panel, pinned below output controls in wide
windows. In narrow windows, **Report a problem…** (or **Report this design…** with a result
selected) stays above **Convert** and scrolls to the full numbered cards in the page.
Discord comes first; **File a GitHub issue ↗** is a backup button. **Review and send report**
sits beside it; **More** has AI help and diagnosis. **Report this file…** selects the file
in the same panel.
Partial history says **Partly converted**; geometry-only or flattened results say
**Converted, no history**, in amber. Full history keeps **Converted** in green unless
degraded content needs review.
Failure narrowing is for failed files.

For report sending, call `report_preview` first and show the user the choices, part
roles and sizes. Never show or transmit bundle contents through an assistant. Call
`report_submit` with `explicit_yes: true` only after the user's explicit yes to that
report, its bundle/summary choice and separate public-test permission. The public-test
box defaults false. Whole-file sending uses the private Discord steps. On delivery failure
keep the local report; retry later only when the user asks. **Review and send report** opens
the review for a direct cloud-inbox upload; opening it sends nothing. **File a GitHub issue ↗**
opens the public issue form under the user’s GitHub name. Share only the report contents
there, never a geometry bundle. The desktop app selects summary when no bundle is available;
Send becomes Retry only after delivery fails. Optional Discord claims are copied locally and pasted by the user.

Report summaries identify the authoring app from the native format, such as Fusion or
Inventor. Exchange formats and unclassified `.prt` use `unknown` because their authoring
app cannot be inferred. The build version is included alongside this information.

When no proven bundle exists choose summary or the private Discord steps.

<!-- cli-options: diagnose -->
For a check failure, `dutchman diagnose INPUT --bundle --out OUT` or MCP `extract_repro`
cuts and proves a private local fragment without narrowing. MCP `verify_repro` rechecks
the saved report folder. Review `report_preview`: it shows only the manifest, roles and
sizes. Bundles contain numeric geometry and default to the bundle choice when available.
Obtain explicit consent for sending. The complete multipart request must fit 25 MiB, including metadata and overhead;
bundles reserve 64 KiB below that cap. Check `bundle_sendable` in the preview and
use the private Discord steps or summary when it is false. Decode refusals have no bundle yet; never substitute the original as a bundle.

Treat refused cuts as a normal no-bundle outcome, including large assembly closures
that exceed the fragment byte limit. Offer summary or the private Discord steps.

### Finding a run's diagnostic log

<!-- cli-options: convert -->
Automatic diagnostic filenames include UTC date and time, Dutchman version and result.
They start as `running` and become `converted`, `incomplete`, `failed`, or `stopped` once writers close.
A written but incomplete design uses `_incomplete.jsonl`; its final anonymous record takes
allowlisted kind, code, and stage from the report's `reason`, never its message or file names.
A run with any failure without output uses `_failed.jsonl`. Older `_failed.jsonl` logs remain
available in the app's log review and copy controls.
A crash or rename failure leaves `running`. Retention keeps 50 logs, including legacy
time-only names. Explicit `--diagnostics PATH` files keep their exact path. A version notice
when reusing an older log is advisory; conversion proceeds. Desktop result cards offer
**Show this run's log** and **Copy log to…** for the shared batch log, while retries keep
other cards linked to their original run. Report review and the copied Discord DM identify
that run's log. The log contains no names or contents from the design. Send uploads only
the summary or bundle reviewed in the consent screen; the log stays local.

## Start from an existing desktop result

<!-- cli-options: investigate -->
When the person wants to know what went wrong, start with `dutchman investigate ORIGINAL`
and follow the procedure in the installed `AGENTS.md`: read the `summary.md` it writes
(at most 16 KiB, starting with the failure and next step),
explain it, collect versions for any issue draft, ask whether to send it, then run it again
with `--yes` or `--no-send`. Then show the four tiers in Reporting a problem and ask once how far to go.
The rest of this section is for when they agree.

The desktop **Ask your AI about this file** button copies a short prompt naming the original
file, the converted design, the saved `<stem>.report.json` (`<stem>.failed.json` when the
file did not convert, with no design; an incomplete written design keeps `.report.json`) and the log of that run, plus this app's `AGENTS.md`.
Open the report directly from disk: it is plain `dutchman.convert/1` JSON. Explain the saved
losses grouped by code and stage, feature outcomes (including history parts), placements and
verification, and say what the report proves and what stays unverified. The log is JSON
lines with the stage reached, timings and loss counts; it has no names or contents from the
design. Do not convert the whole file again, and no server installation or connection is
needed.

<!-- cli-options: inspect | diagnose | convert | repro: json; diagnose: out,time-limit; convert: part,stop-at-feature,no-clobber; repro: out,from-diagnose -->
Use the `dutchman` executable beside the app, by its full path (`Contents/Helpers/dutchman`
inside a macOS app bundle), for focused follow-up only when a loss needs more evidence, and
with `--json`, redirecting each result to a file in a fresh scratch folder next to the
design (if it exists, pick an unused numbered suffix). `inspect INPUT --json` reads without
converting. `diagnose INPUT --out SCRATCH/diagnosis --time-limit 30s --json` reads the
original and tries parts separately. For a known part use `convert INPUT -o
SCRATCH/trial.sc --part P --stop-at-feature N --no-clobber --json`; P is the part number
diagnosis found, N counts active timeline features and 0 means stored shape only; always
keep `--part` on a trial. Only after diagnosis has identified a failing part, use `repro
INPUT --out SCRATCH/repro --from-diagnose SCRATCH/diagnosis --json` to reuse it. Keep every
new output in the scratch folder and never overwrite the original, the converted design,
the saved report or the log. The paths, the report and any reproduction geometry are private:
do not upload files or file an issue without the person's permission, and ask before
sending anything anywhere.

If a local MCP client is already connected, optional `read_report(input)` reads the same
saved report without decoding; `.sc` resolves to the adjacent `.report.json`, falling back
to an older `.failed.json` when absent. Explicit `.failed.json` works too. It returns every original field plus `loss_groups` entries with
`code`, `stage`, `count`, and original `losses`. Unlike anonymous diagnostic tools, this
local tool returns private paths, names and messages, like `convert` and `inspect`.
Keep the report and reply local; do not put them in an issue or remote assistant.

### Assembly placements

<!-- cli-options: convert -->
Part positions defaults to Smart. Use CLI `--part-positions smart|last-shown|first-placed`,
MCP `part_positions`, or desktop Advanced → Part positions: Smart / As Fusion last showed
them / As first placed. The desktop remembers the choice. First-placed restores the old
placement choice; `--stored-placements` and MCP `stored_placements: true` remain aliases.
Smart admits current poses only when touching joints close, geometry fits inside
first-placement assembly bounds grown by 10%, and repeated inserted designs move together.
Missing or unsupported checks keep first placements. Last-shown uses available current
poses without those checks; these can be stale. Joints work from the selected placements.
Smart and last-shown prefer decoder-bound saved-scene displayed poses without current-pose
guards. Ambiguous and unbound rows are skipped; an absent arena supplies none. An unbound
scene matrix is not evidence for a named occurrence's placement. Explain the Info
summary and JSON `part_positions` rule counts and fallback reasons. Requested selection is
`choices.part_positions`; compatibility `choices.stored_placements` is true only for
first-placed.

Missing assembly holder poses are inferred bottom-up from displayed children only when
their world-pose estimates agree within 0.001 mm and 1e-6 rotation entries and reproduce
every displayed child. A conflicted holder keeps its first placement, even inside a holder
that moves, and is reported. Smart uses displayed positions however far they are from the first
placement; its checks are for the other current poses. JSON `part_positions` adds `derived_holders`
and `holder_conflicts`; `bound_displayed` and `derived_holders` partition `displayed`, preserving the displayed/current/first-placement total.

CLI and desktop progress includes the running part or stage and its elapsed time, and while
a history is built, the feature it is on ("Feature 29 of 37 · Extrude 1"; `running.feature`
in `dutchman.progress/1`), noting when SolidCraft checks a feature by measurement, which takes
longer. “Still …”
means the usual duration has passed, not a deadline. A check-limit notice states the actual
retention or stop policy in a full sentence. Durations use a single format such as `1 min 1 s`
or `2 min`. Desktop folder runs keep the longest-running file, stage and step visible below
the completed count, with the number of other active files. Names in progress are private local text; do not copy them into
anonymous diagnostic reports. See [docs/command-line.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/command-line.md) for per-step limits.

A Fusion mesh body (an imported STL, OBJ or 3MF, or a scan) is kept as a SolidCraft mesh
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

## Onshape fetch

<!-- cli-options: onshape fetch -->
For the user's own Onshape document, `onshape_fetch` or
`dutchman onshape fetch URL --out FILE --max-calls 50 --json` saves raw API responses
in a private `.onshape-bundle`; it does not convert CAD. Inputs are `document_url`,
optional `out`, `version` (immutable version ID), `bearer_token_file` (local path), `max_calls`, and `min_interval`. Read
`dutchman.onshape-fetch/1`: `ok`, `calls`, `output`, `microversion`, `cache_hits`,
and failure `error.code`/`message`. The tool has input and output schemas.
Keys must already be in the local environment (`ONSHAPE_ACCESS_KEY` and
`ONSHAPE_SECRET_KEY`) or the mode-600 `~/.config/dutchman/onshape.json`; never ask
for them in chat or pass them as tool arguments. For OAuth, the user can provide a private
UTF-8 token file (mode 600 on Unix, at most 16 KiB) through CLI `--bearer-token-file PATH`
or MCP `bearer_token_file`, or set `DUTCHMAN_ONSHAPE_BEARER_TOKEN` in the CLI/server/app
environment. The file takes precedence. Never ask for a token in chat or put its value in
argv or tool arguments. Tokens cannot be mixed with API keys: remove both key environment
variables and run `dutchman onshape logout` first. HTTP 401/403 means the token expired or
lacks access; ask the user to obtain a fresh token with read access and replace their local
file or environment variable. Reports and logs never echo tokens. The desktop supports
**Use bearer token file** in Connect Onshape and the same environment variable.
Selecting a token file alongside API-key environment variables reports the authentication
conflict before reading the file on every platform.
Unix token files must belong to the current user; ownership, permissions, type, and size
are checked on the opened handle, and symlinks and special files are refused. Windows
token files are not supported yet because privacy cannot be checked: clear the file
selection or omit the file option and use the process environment variable instead.
Fetch only the user's own documents.
Requests go directly to Onshape; nothing is sent to Dutchman. Keep bundles and caches
private. Version cache hits cost no calls; cached workspace URLs require two head checks.
Use `min_interval` (CLI `--min-interval`) from 0 to 31536000 seconds to pace calls; 0 is the default.
402 means the yearly allowance is exhausted; 429 honors Retry-After with bounded
retries. Budget failures stop before the next request and retain cached responses.
Part Studios include their raw features, input topology, optional variables/configuration,
and final STEP; assemblies include same-document Part Studios. Version URLs use version
paths. Workspace URLs pin supported reads to a microversion, fetch STEP/variables through
workspace paths, and check the head at the end. One change triggers a refetch; a second
returns `onshape/changed`: “the document changed while fetching; try again, or use a
version link”. Do not retry indefinitely or raise the budget automatically. Both attempts,
export polling/downloads, and head checks share `max_calls`. Successful manifests contain
`consistent: true` and `file_sources` with a path kind and microversion for each file.
See [docs/onshape.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/onshape.md) for the exact consistency, cache, and reference behavior.

In the desktop app, paste copied files or paths with no text field focused to queue
them like dropped files. Onshape links continue through Connect Onshape when needed;
Save continues a waiting link, or focuses the account dialog’s document link field.
**Onshape connected ✓** reopens that dialog. Direct HTTPS CAD file links (including GitHub blob
links) ask before downloading, with a 2 GB cap. See [docs/desktop.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/desktop.md) and [docs/onshape.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/onshape.md).

Desktop Onshape jobs retain the `.onshape-bundle` beside the `.sc` with the same base
name. **Show bundle** reveals it; **Send to Dutchman** opens the existing private report
review with the archive attached and still requires a Send click.
To share a document with us, send the .onshape-bundle; never send your keys.

For offline Onshape bundles, review `onshape/history.not-supported` for unresolved
variable rebinding, quantities without explicit units, malformed Booleans, face/cap
attachments without stored frames, up-to-next extents without exact stored-target
coverage, ambiguous directed regions and incomplete hole facts. Thin walls from Onshape are not
supported yet and report `onshape/extrude.thin-not-supported`. The original shape is kept. Do not infer an omitted drill angle,
depth reference, thread hand or presentation; see [docs/onshape-open-items.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/onshape-open-items.md).

Meeting 3D curve endpoints do not create relations without a decoded source relation.

Decoded 3D sketches retain supported neutral joins, dimensions, axis directions
and endpoint tangencies on SolidCraft 0.44 and newer; dimensions keep their
parameters. Other relations are reported as not carried. A selected planar line
loop can supply an extrude through a separate planar profile sketch only after
the source body check confirms it. A message saying its planar 3D sketch profile
has not been confirmed means the original shape is retained. Earlier targets
keep their existing output. See [Fusion conversion](https://github.com/dutchman-cad/dutchman/blob/main/docs/fusion.md) for the
remaining spatial constraints and profile limits.

A planar 3D sketch profile copy carries at most 400,000 constraints, including
repeated line occurrences across all relations. If it exceeds that copy limit,
reduce repeated relations and convert again; the original shape is retained.

A new-body extrude, revolve, sweep or loft can still be reported as `mapped`
when its required profile or path is absent from the source and its stored result
is written as a named Import so later features can continue. This fallback runs only
after ordinary mapping and measured inference fail. An unresolved selection in an
existing sketch, an unsupported option or an unconfirmed measurement keeps its
usual refusal. The Degraded loss `history/body-fallback-imported` explains the
absent input. Recover the original external design to recover the editable recipe.
Cuts and joins cannot use this fallback.

A new-body extrude that ends on a curved face Dutchman cannot rebuild for the target (a
surface kind other than a cylinder, cone, sphere or torus, a target older than SolidCraft
0.52, or a face it cannot pin down) is also written as its stored result: the source's
history body for that feature, or its final body when no later feature changes it. The
Degraded loss `history/curved-end-imported` keeps the refusal reason, and later features
continue. Joins, cuts and extrudes with no stored result still stop there.

A loft section reported as a native profile with no resolved boundary or point
cannot supply an editable section. Keep the reported loss; do not infer a face or
point from the final body or interpret its native identifier. Resolved terminal
points and historical planar face boundaries have exact sketch representations.

Each history row in `dutchman.convert/1` and `dutchman.inspect/1` now includes
`output_ids` and `output_match`, linking it to features in the saved design. A split
can have several ids; dropped or merged rows have none. Inspection returns empty ids
with `not_written`. These fields are additive; schemas and existing fields are unchanged.
See [the JSON report reference](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md) for the matching values.

## Counts-only anonymous reports

<!-- cli-options: convert | convert-all -->
Use `--report-counts --report-anon FILE` with `convert` or `convert-all` to write
`dutchman.report-counts/1`. For MCP `convert_all`, set `report_counts: true` and
`report_anon` to the destination. This opt-in profile holds counts and fixed categories;
it has no messages, file IDs, names, paths, dimensions or geometry. It cannot use
`report_salt` or `report_key`. Source version bands remain `unknown` when unavailable.
Review the exact file before sharing. This option writes locally and does not authorize
sending; retain the existing user confirmation before sharing a report.
See the counts-only schema in [JSON reports](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md).

<!-- cli-options: preflight -->
For bounded evidence before conversion, run `dutchman preflight <file> --json`.
The planned tier decodes geometry and history and forecasts the default target
without writing output. Read `tier`, `stop_reason`, retained feature counts and
the first blocking kind and reason. Unknown is not a conversion promise. Other
targets have no planning-only forecast yet. No MCP tool or browser binding is
provided. See [docs/preflight.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/preflight.md) and [docs/json.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/json.md) for bounds and fields.

A `format_not_supported` reason follows the existing suffix policy before any
payload is read. Shared part suffixes require bounded content evidence.

Library planning outcomes used by preflight keep empty output ids with
`not_written`; preflight saves no design.

### Y-up orientation

<!-- cli-options: convert | convert-all -->
A design is stood up by default when its source states Y-up, or when a SolidWorks
part or assembly has no recorded axis and uses its Y-up convention; `--keep-axes` never
rotates. Use `--stand-up` with `convert` or `convert-all` to always rotate a design +90°
about +X, so its +Y axis becomes SolidCraft's +Z axis. For MCP `convert` and
`convert_all`, use `stand_up: true` or `no_stand_up: true`; the two options
cannot be combined. This changes the saved design's orientation, while history
checks use the source coordinates.

<!-- cli-options: convert -->
Parallel directed hole placements on one entry plane can supply complete locations
without a source sketch. For SolidCraft 0.44.1 or newer, Dutchman writes an editable
location sketch and a multi-point hole. The hole's form and termination must also
be supported. Each placement still passes the single-hole entry-face checks. Different drilling directions, different entry planes, and
multiple unsigned axes remain not supported yet; the original geometry is retained.
Older targets report `multiple spatial hole locations need SolidCraft 0.44 patch 1 or newer`.
Choose that patch explicitly with `--solidcraft-version 0.44.1`.

Generated blend-edge identities are opaque CADIR references. An identity without
resolved sketch-entity geometry reports `its generated edge identity has no resolved
source geometry, which is not supported yet`. A numeric feature-local path alone
does not prove which rebuilt edge to select. The editable prefix and original final
geometry are retained; a generated reference with missing or blank fields is still refused.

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

A variable-radius fillet whose source states its chain start vertex becomes a SolidCraft
variable fillet (0.60 or newer) along one open tangent chain. Without a stated start it reports
`variable fillets need a proven chain direction: their radius stations are not bound to a
source start vertex, which is not supported yet`: carrier sample order alone does not supply a
direction. Other unmet conditions report their own reason starting with `variable fillets`
(closed, branched, separate, or partial chains, stations outside the chain, or an older
target). The editable prefix and original final geometry are retained on a refusal.

The SolidCraft plugin checks estimated memory, time and Fusion archive fuel before native decoding.
Its manifest requests 100,000,000,000 fuel, SolidCraft's default **Max plugin fuel**, so no
setting needs changing (raising it does not give the plugin more). When it
says the design is too large to open inside SolidCraft, use the
[Dutchman desktop app](https://github.com/dutchman-cad/dutchman/releases/latest) to save a
`.sc` and open that in SolidCraft. Its Import report uses the app's result wording and
"Is there a problem? Is something missing?" help, with Discord and Dutchy before GitHub.
See [the plugin guide](https://github.com/dutchman-cad/dutchman/blob/main/docs/plugin.md).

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

<!-- cli-options: convert-all -->
For a whole-folder summary, run `dutchman batch-report <output-folder>` on saved
`<stem>.report.json` / `<stem>.failed.json` files, or add `--batch-report` to
`convert-all` for a fresh run. The desktop app offers **Batch report** after a
folder run finishes, in the bottom bar beside the result counts. After writing,
the status says `<converted> converted, <failed> failed · Report saved to <output folder name>/`.
Both write `dutchman-batch-report.md` and `dutchman-batch-report.csv` in that
folder, with relative input path, output path, outcome, and first reason per
file. Markdown totals beneath the heading keep all four outcome categories,
including zeros; CSV contains only the header and one row per file. These local
summaries contain names and paths; review before sharing.

<!-- cli-options: convert -->
For circuit boards, `--board-bodies standard|file|none` (MCP `board_bodies`) selects board models (`file`, default), filling only missing models with stand-ins per part, or Dutchman packages (`standard`). The app offers Part bodies under Advanced › Circuit boards. Check the report for a fallback note with older modules.

<!-- cli-options: convert -->
Circuit board mask and variants: `--board-mask conformal|flat` (MCP `board_mask`) selects a solder mask that follows copper (default), or a flat sheet. Advanced › Circuit boards offers Solder mask when the module advertises it. Older modules use their default if the option is rejected.

<!-- cli-options: convert -->
After conversion, available variants appear on the result card. Choose Convert a variant… to convert one, or pass `--board-variant NAME` (MCP `board_variant`). The module must advertise variant support or list the selected name in its manifest. Reports add optional `board_mask` and `board_variant` strings naming the modes used, and `board_variants`, an array of available names.

Circuit board results say **Converted** in green and describe the layers and part count listed by the electronics module. They do not offer **Add matching STEP** or a feature-history warning.
### SolidWorks orientation behavior change

<!-- cli-options: convert -->
SolidWorks parts and assemblies with no recorded up axis now use the format's Y-up
convention: SolidCraft output rotates +90 degrees about +X, taking +Y to +Z.
A recorded source axis takes precedence when available from cadmpeg. Use
`--keep-axes` (alias `--no-stand-up`), or MCP `no_stand_up: true`, to preserve
source coordinates; `--stand-up` / MCP `stand_up: true` forces rotation.
The report uses `up_axis.found: "y"` and `up_axis.origin: "format_convention"`
for this fallback. This adds an origin value within the existing JSON schema;
`mode` and `applied` retain their existing meanings. Inventor defaults are unchanged:
the available fixtures do not establish an up direction.

<!-- cli-options: convert -->
For circuit boards, pass `--models-dir DIR` to choose the KiCad model library, or set `DUTCHMAN_MODELS_DIR`. The desktop remembers Advanced > Circuit boards > 3D models folder. New module reports show model sources and missing references; older modules keep their existing cards.

<!-- cli-options: convert -->
Circuit board bodies now default to `file`: preserve the board’s own models and use stand-ins only where models cannot be found. Restore the previous behavior with **Part bodies: Standard** or `--board-bodies standard` (MCP: `board_bodies: "standard"`). Cards lead with the total number of parts that have 3D models and their nonzero sources; stand-ins and missing parts are counted separately. Cards list stand-ins separately from parts left out because their models were not found, with their reference, footprint and expected model path. Each list shows up to five parts and the number remaining; the report retains the full lists. The library-copy hint and folder chooser appear only when no part used KiCad install models and at least one part is missing.

For project-local models, place a `3dmodels` folder beside the `.kicad_pcb`, containing KiCad’s `.3dshapes` folders with their usual layout. The project root is the folder holding the `.kicad_pro`; model paths using `${KIPRJMOD}` resolve to that project root, as in KiCad.

### Onshape STEP exports

<!-- cli-options: onshape fetch -->
For an Onshape assembly, fetch accepts opt-in `--assembly-step` (MCP:
`assembly_step: true`). Explain the 2-to-22-call range before enabling it.
The resulting STEP is not converted; the bundle remains the conversion input.
An `assembly_step_note` is a non-fatal optional export/save note.

On desktop result cards, **Save STEP** saves the captured attachment without API
calls and confirms replacement in the save dialog. The desktop also keeps a
matching STEP beside fetched bundles, preserving any existing STEP file.

Review final SolidCraft opening losses even when every timeline feature succeeds.
Warnings that imported geometry was omitted or a solid became surfaces appear as geometry
losses at the `solidcraft` stage. A partial history can also import STEP that cadmpeg already
reported as incomplete: a clean native decode does not establish a lossless STEP write.

Alibre `.AD_PRT` and `.AD_SMP` conversion keeps embedded STEP geometry and
reports `alibre/history.not-supported` for feature history, sketches and parameters.
If no usable geometry can be read, export STEP from Alibre Design and convert that
file instead. See [docs/alibre.md](https://github.com/dutchman-cad/dutchman/blob/main/docs/alibre.md).

<!-- cli-options: external:electronics-module -->
For circuit boards, we also offer `none` (app: **None (placed parts only)**) for part bodies when the installed electronics module advertises `bodies.values` containing `none` in `info --json`. This places components without 3D bodies or missing-model notes. We keep `file` as the default. Older modules receive no `--bodies none` flag; the report explains an unsupported selection. Saved settings and worker commands retain the selected mode.

<!-- cli-options: layers: json; convert: layer -->
For board artwork, use `dutchman layers BOARD` to list source names, types, default
drawing roles, and sides in a table with a mapping example. Gerber sets show
role sources instead of types. Use `dutchman layers BOARD --json` for the full
pretty-printed module JSON in scripts. Then
repeat `--layer "SOURCE=ROLE"` on conversion. MCP accepts `layers` as an array
of `{"source":"Mechanical 10","role":"silkscreen-top"}` objects. Sources may
also name a purpose, for example `purpose:CourtyardTop`. We retain mappings in
link records for sync. The desktop offers **Layers…** under **Advanced ›
Circuit boards**. Older electronics modules require an update; Gerber and
tscircuit do not support this mapping yet.

Fetch report `notes` list non-fatal capture gaps, including the number of references to other documents (such as standard content) whose geometry was not fetched. Versioned external Part Studios that assembly instances use are captured with their configuration, up to 100 entries; fetched entries do not count in this note.

When an MCP path refusal names an allowed root, choose input and output paths inside
that folder. `DUTCHMAN_MCP_ROOT` is an optional server environment setting; relative
paths resolve from the server working directory, and escaping symbolic links are refused.

To stop an MCP `convert` call, send `notifications/cancelled` with the matching
`params.requestId`. A canceled conversion returns a tool error with
`error.kind: "canceled"`; the server remains available for the next request.
Cancellation does not undo an already completed conversion.

Onshape API-key JSON config diagnostics name the file, line, and key and describe
what value is expected, without printing credential values. Unknown keys produce a
warning and are ignored; existing API-key settings continue to work.

<!-- cli-options: convert-all -->
When running the CLI as a process, exit code `3` means **converted with missing linked
parts, unplaced parts, or missing geometry**. Keep the output and report the names,
counts, and reasons in `missing_linked_components`, `completeness.left_out`,
`completeness.unplaced`, and `missing_geometry`. Missing linked parts alone keep
the existing JSON values, including `ok: true`, despite exit code `3`.
For CLI `convert-all`, these written designs count under `incomplete`, separately from
`converted` and `failed`, including archive and project ZIP members. Their lines name the
missing parts and their count. Exit `3` means at least one incomplete file and no failed
files; a failed file keeps the usual failure exit code. Per-file JSON stays unchanged.
With `--journal`, an unchanged incomplete result is reused and stays incomplete. A missing
part appearing in the search folders, a changed or removed linked file, or changed search
options converts only the affected assemblies again. Unrelated files do not affect reuse.
If we cannot check a dependency, we convert the assembly again. Unchanged ZIP members
are reused too.
Codes `0` and `3` both produce a design; see the
[exit-code table](https://github.com/dutchman-cad/dutchman/blob/main/docs/command-line.md#calling-dutchman-from-another-application).

<!-- cli-options: diagnose -->
Explicit diagnostic memory limits must fit in 64-bit bytes. Limits above installed
RAM are accepted unchanged: they are ceilings, not allocations. CLI `--memory-limit`
uses decimal GB, accepts fractions, and truncates fractional bytes; values below
one byte, zero, negatives, and nonfinite values are refused. MCP `memory_limit_mb`
requires a whole number of at least 1 MiB; `memory_mb` requires at least 256 MiB.
Neither alias wins: supplying both non-null values is refused with
"Choose memory_mb or memory_limit_mb, not both", even if they agree.
Errors name the option so you can choose a smaller or supported value.


<!-- cli-options: preflight -->
Preflight budget stops report observed usage, the ceiling, and the option to
raise it. Use `--byte-limit <bytes>` (default 67108864) for cumulative source
reads and the per-decode resource ceiling, `--time-limit <milliseconds>`
(default 750), and `--feature-limit <count>` (default 10000).
Observed bytes and features can be lower bounds when decoding stops early;
they are not estimates of the work needed to finish. Decoder resource stops
also retain the decoder's diagnostic. Fixed entity and nesting limits cannot
be raised with these options.
