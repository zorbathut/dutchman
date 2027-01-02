# Machine-readable reports

Blend history can retain an input edge named by two generated extrusion faces.
The SolidCraft writer checks adjacency on the replayed input body. Missing
producer faces, no shared edge, and ambiguous shared edges have distinct
refusal reasons. This selection form requires SolidCraft 0.46.0 or newer; older
targets retain the original geometry with a named reason. Source face generators, including split curves, and source indexes without a proven
replay correspondence remain unsupported; native selection annotations do not
block an otherwise resolved selection. Report schemas are unchanged.

Embedded STEP PRODUCT ids use neutral identifiers, and partial-history imports
are labeled "Rest of the design". These output labels do not change `source.name`
or source hashes in `dutchman.json`, parameter names, or the report schema.

Component catalogs follow assembly nesting, including repeated insertions.
Assembly files claim their referenced parts, so a project converts its roots
and then its unused parts. Nested placement, visibility, and suppression
overrides apply separately to each insertion.
Alternate representations and instance bodies are not supported yet;
the report names that limitation rather than treating the design as empty.

Folder conversions retain paths relative to each input folder in the existing
`results[].output.path` field: `in/ProjectA/part.f3d` writes
`out/ProjectA/part.sc`. Same-named files in other subfolders have distinct paths.
Linked design companions and desktop `.report.json` files stay beside each design.
Reruns into an explicit output folder reuse these paths. Report schemas are unchanged.

The desktop Designs list shows one complete estimate sentence for a file, folder, or selection.
Folder and selection summaries use the highest per-file memory estimate and sum the displayed
time estimates; hover over the summary for each file’s sentence. Folder paths wrap and show
the full path on hover. The path and estimate share one paragraph that wraps as needed,
keeping the complete sentence visible at every window width. The compact header keeps the
default window’s controls in view. Estimate values in commands, tools, and JSON reports are unchanged.

When Onshape history falls back to the established reader, the report keeps
`onshape/history.rollback-unread` where the file states no rollback position. Every other
finding comes from the reader that was used. Report schemas are unchanged.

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
Open, one-sided thin walls retain directed left/right data in the reader; writing
those sides is not supported yet, so the final STEP geometry remains.

The desktop app also accepts pasted files, paths, Onshape links, and confirmed HTTPS
downloads; see [pasting files and links](desktop.md#paste-files-and-links).
**Onshape connected ✓** opens the account dialog with the document link field.
This adds no CLI flags, MCP tools, or report fields.

Onshape assembly conversion uses the existing `completeness` and per-part `history`
reports. Decoder losses retain cadmpeg's `onshape/assembly.*` and `onshape/external.*`
codes. Adapter losses use `onshape/assembly.part-not-supported` at stage `map` when a
studio, part binding, or stored placement cannot be used; other instances continue.
`onshape/assembly.mates-not-supported` counts the mates that become no joint; their parts
keep their saved positions. The `joints` losses name each one, and each limit left out.
In an assembly, `onshape/history.option-not-supported` names a Part Studio step whose option the
codec's history leaves out; that studio's history stops at the step.
`onshape/history.step-not-supported` names a step of the codec's history that Dutchman does not
convert from Onshape, with the reason; the history stops at that step.
`onshape/sketch.region-missing-entity-assumed` is the codec's note that it read a sketch region past
a curve no stored file holds. Dutchman does not take that reading: its own reader reads the Part
Studio instead and leaves the region unresolved. No report fields or schema versions change.

Onshape bundles add the format identifier `onshape_bundle` and extension
`onshape-bundle` to the existing format fields and listings. Existing report
schemas and fields are unchanged. Reader losses use
`onshape/history.not-supported` for a feature retained as Native and
`onshape/sketch.constraint-not-supported` for a dropped relation whose solved
curves remain, and `onshape/history.part-not-matched` (subject `part names`) when a
Part Studio's parts cannot all be matched to the features that made them. Constraint
loss messages include the source constraint kind, including when its operands cannot be
resolved. All are Degraded losses at stage `map`. The existing `history`
rows and `verification` describe CADIR mapping and comparison with the bundle's
STEP export; see [Onshape](onshape.md). Compressed default-plane and sketch-region
queries use these existing rows and codes too. Unresolved source boundaries report
a specific reason under `onshape/history.not-supported`; no report field changes.
A source boundary that the bundle states only in part reports
`onshape/history.evaluation-boundary-partial`; the features that depend on it keep their
refusals, and later records still convert.
Derived inserts add the history kind `design_reference`. A target below SolidCraft
0.44 reports the Degraded map-stage loss `design/reference.frozen`: its derived bodies
remain as a frozen import and following supported booleans stay editable. Unresolved or
unsupported Derived references use `onshape/history.not-supported`. Report schemas and
fields are unchanged. Companion conflicts use the existing `encode` error code and ask
for another output folder; edited companions are kept. Concurrent conversions reuse
identical companions without changing report fields.
Losses from converting a linked companion are prefixed with its Derived feature's name.

Derived Boolean conversion requires an explicit stored `keepTools` boolean. Missing or
contradictory choices retain `onshape/history.not-supported`; later records still convert.
Captured studio responses are checked against their own manifest microversion, independently
of the root studio. Fetch a new bundle when the reported reference evidence is missing.

An active custom FeatureScript feature uses that same Degraded loss code, with a message
naming the feature. Custom features are not supported yet: its `history` row is `blocked`,
later body-building rows are blocked too, and the original shape is preserved. Suppressed
custom features are left out without this loss. No report schema or field changes.
`onshape/extrude.thin-not-supported` is a Degraded loss at stage `map` for
thin construction with missing or contradictory domain, input-body scope, thickness,
side or direction values. Proven controls emit a typed design feature.
The final STEP geometry remains available. Repeated ellipse trims and incomplete
outside-face witness lists use the existing history rows; unresolved intersections
and tied connections retain `onshape/history.not-supported`. Two-offset and distance-and-angle chamfers retain their dimensions in
CADIR; asymmetric forms report missing input reference-face ordering in the existing
history feature reason. Ellipses and variable expressions add no report fields.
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
reason. `onshape/history.hole-default-assumed` means the hole's record leaves out a value, such
as its drill point angle or threaded depth, and Onshape's default was read instead; the hole
stays editable with that value, and like every step it is kept only where its rebuilt shape fits the
stored one. `onshape/record.malformed`
means a stored record is unreadable, contradicts another record, or repeats an earlier feature; the
loss names the record. When two records give one feature id different content, that feature stays
native in the projected history. A repeat with the same content changes nothing. When the reader
leaves out a feature that has no id, its place is unknown, so the history stops at its first
feature. A dropped sketch dimension instead uses
`onshape/sketch.constraint-not-supported`, preserving the solved geometry.
Codec admission findings survive later reconstruction of history views as a typed
`dutchman:projection_refusal` text entry in the operation's `source_settings`.
The operation and its decoded values remain available for inspection. Holes with
`unstated` controls also remain native in the projected history; assumed values
are not presented as explicit settings. Report schemas and fields are unchanged.
Blind holes need an explicit unique tip angle; angled bottoms also need Boolean
`depthToTip`. Hole standards need explicit hand and modeled/cosmetic facts.
Inspect these losses before relying on editable history; the final STEP shape remains.

Explicit `--solidcraft-version` and MCP `solidcraft_version` options keep their
full `x.y.z` value during writer preparation; the report's minor-only target is
display metadata and is not parsed back into the option.
Parameters retained alongside a STEP fallback are no longer counted as parameters
carried only as a non-parametric body, even when no sketch maps.
The optional bundle manifest field `consistent` is input metadata, not a new
report field. `false` produces an ordinary decode failure explaining how to fetch
a consistent snapshot; older v1 bundles lacking the field remain accepted.

## Share link inputs

`dutchman convert <url>` and the desktop app resolve public Fusion and Google Drive file
links before ordinary local conversion. Successful conversion reports have the existing
schemas and describe the downloaded file's temporary local path. Project ZIP downloads
use `dutchman.convert-all/1`. The temporary source is removed after the CLI finishes, or
when the app no longer needs the queued file or result; output paths remain usable.

A CLI download failure with `--json` returns `dutchman.convert/1`, `ok: false`,
`error.stage: "input"`, and `input.path: "Shared file"`. Its message explains the download
limit, private/expired link, disallowed host or resolved network address, or need for a
manual download.
DNS, connection, TLS, and body streaming share the total deadline. CLI cancellation and
intentional exits also remove the temporary input; converted output paths remain usable. No report
field is added for the original URL, file ID, or query tokens, and the provider's response body is never copied into reports.
MCP input arguments remain local paths. There are no schema or field changes.

## Saved desktop and watch reports

The desktop app saves each converted file's full `dutchman.convert/1` report as
`<stem>.report.json` beside its design. Failed files save `<stem>.failed.json` in the
output folder. Watch mode uses the same names and schema. These are the same per-file
reports as CLI `convert --json`, including local paths, names, and detailed losses; keep
them local. They are not anonymous reports.

Desktop anonymous reports take `versions.solidcraft` and `run.verify` from the saved
conversion report, so changing the installed CLI or verification setting afterward does
not rewrite what checked that file. No schema fields change.

MCP `read_report` reads a saved report without opening or decoding its source or design.
It preserves every saved field and adds optional `loss_groups` to `dutchman.convert/1`:

| Field | Meaning |
|---|---|
| `loss_groups` | Array grouped by the pair `(code, stage)`, ordered by code then stage, with missing values first. |
| `loss_groups[].code`, `.stage` | Original loss code and stage, or `null` when not recorded. |
| `loss_groups[].count` | Number of original losses in this group. |
| `loss_groups[].losses` | Full original loss entries, in their saved order within this group. |

The original `losses`, `history` (including features and parts), `completeness`, and
`verification` fields retain their saved values. No result is recomputed or inferred.
This local tool returns names and paths; anonymous diagnostic tools keep their anonymous
schemas. See [MCP privacy and usage](mcp.md#read-an-existing-result).

The Windows per-user installer includes `dutchman` and `dutchman-mcp` on the user PATH.
Their JSON schemas are the same as those from the portable ZIP; installer updates and logs
are described in [the desktop guide](desktop.md#updates). Release packages include this
Markdown schema guide and an `AGENTS.md` explaining how to read saved `<stem>.report.json`
files, including `ok`, `losses`, `history`, and `verification`.

## Project inputs

Files whose names start with `~$` are lock files. They are ignored in project planning
and excluded from job, failure, and skipped-file counts.

ZIP directory data and ZIP64 extensible records are limited to 16 MiB each before
the ZIP directory is allocated; entry budgets count every declared entry.

The `dutchman.convert-all/1` report adds `plan`, a sentence describing assembly, part and
STEP counts and the strategy of converting assemblies with their parts. Project ZIPs use the
same schema as folder inputs. Counts describe the project inventory before referenced parts are grouped into assemblies.
Those parts do not get separate results. Paired STEP exports are included in the STEP
count and identified as fallbacks.

When native conversion fails and a same-name adjacent STEP export is tried, its
`dutchman.convert/1` result adds `native_failure`, containing the full original native
conversion report. The result's `input` describes the STEP export and its `output` uses
the native job's planned destination. A successful native conversion never converts the
paired STEP export separately. A `project/step-fallback` loss explains the fallback
in desktop, web, and text reports. Neither field changes the meaning of existing fields.

The `dutchman` command also dispatches installed Dutchman CAD tools such as `pilot` and
`fixtures` through `dutchman-<tool>` beside the command or on `PATH`. `dutchman --help`
lists them. These external commands provide their own interfaces; the conversion MCP tools
and JSON reports described here retain their existing schemas.

The full CLI also accepts `dutchman part.f3d` (or `dutchman convert part.f3d`) and derives
the output beside the input from `--to`. An existing file is never replaced: the design is
written to the next free name (`part (2).sc`), and `--replace` (or `--force`) replaces it.
`--force` conflicts with `--no-clobber`, which does nothing now. MCP output paths remain required except for `convert` with `dry_run: true`.

`dutchman convert --json`, `dutchman inspect --json`, and `dutchman contents --json` print one JSON object on stdout. During reading and conversion, progress JSON lines are written to
stderr unless `--quiet` is set. The `dutchman-mcp` server's tools return the same objects, as structured
content and as text, with `isError` set when `ok` is false. The schema is named in `schema`. Within a schema version, fields are only
added: none is renamed, retyped, or removed. A change that would break a reader gets a new
version (`dutchman.convert/2`).

Sketch losses describe unresolved distance operands and ambiguous curve-only coincidences
specifically, including dimension values that match neither the line nor its finite endpoint. Cosmetic thread blockers distinguish missing diameter/pitch from historical
faces without input surface geometry. Unspecified modeled construction, when an annotation
can be placed, adds a Degraded loss explaining that only the cosmetic annotation is kept.
Cosmetic thread contradictions name the designation’s nominal dimensions and secondary numeric
values. Decimal rounding and floating-point conversion noise are accepted for metric labels.
A matching UNC/UNF designation is written as a Unified Thread for SolidCraft 0.50 and newer,
and earlier targets report that missing support. These use the existing loss fields; no report schema or field changes.
When reached in the timeline, a `cosmetic_thread` feature with `modeled: true` adds a
Degraded loss with code `history/modeled-thread-retained`.
Its `detail` includes the source designation when available and explains that an exact groove profile
with tolerance allowances cannot be reproduced by the target modeled thread. The feature remains
`blocked`; it is not counted as rebuilt or replaced with a cosmetic thread. The imported
final geometry retains the helical shape. Existing loss fields and schema remain unchanged.


When bodies belonging only to inactive configurations are left out, `losses` includes an
Info entry with code `dutchman/configuration.inactive-bodies-left-out`, subject
`configurations`, and stage `map`. Its message counts the bodies left out and names the
saved configuration. Bodies with unknown membership are kept. No schema fields change.

## `dutchman.progress/1`

`convert --json`, `convert-all --json`, `inspect --json`, `contents --json`, and `watch --json` write progress
as one JSON object per line on stderr.
Stdout remains the existing final report (or watch-event stream), with no progress objects
embedded or appended.
`--quiet` suppresses progress. Stage changes, running-step changes, and design completions emit events immediately;
a running read or conversion also emits a heartbeat every five seconds. Events are ordered per file;
files in a batch may interleave. No completion event is promised after a process is stopped.

```json
{"schema":"dutchman.progress/1","input":{"path":"part.f3d","format":"fusion_archive"},"stage":"decode","elapsed_ms":5000,"designs_read":0,"designs_total":1,"heartbeat":true}
```

`input` uses the same input object as the final report. `stage` is the current stage id:
`input`, `decode`, `project`, `map`, `write`, or `solidcraft`. The current conversion pipeline
includes output building and verification in `map`; inspection planning also uses `map`.
`elapsed_ms` is an integer duration since this file's conversion began. `designs_read` counts
successfully read unique documents, including assembly documents, rather than placements or
entities. `designs_total` is an integer when known, otherwise `null`. `heartbeat` is true for
timer updates and false for stage or count changes. A geometry-only retry does not count the
same document twice. Counts describe reading only, not the percentage of total conversion time.

Progress events additionally carry nullable `job` and `assembly` objects. `job` has
`done` and `total` design counts and `work_done` and `work_total` planned work units.
Work uses source feature counts when available, otherwise one unit per design.
`assembly` has a private local `name` and `done` and `total` part-definition counts
for the current assembly. Placements of the same definition do not add work.
Older workers can omit both fields; readers treat them as unknown.

Batch path plans have no decoded feature estimates, so each planned root design
contributes one unit (reported in millionths for fractional assembly work).
For `convert-all`, the batch total also includes skipped files and planning failures,
which count as completed when discovery finishes. The final `job.done` and `job.total`
therefore equal the sum of the report's `converted`, `failed`, and `skipped` counts.
Partial conversions count once, under the same outcome as in the final report.

`running` is an additive, nullable object. Older workers may omit it; consumers should
fall back to `stage`. It describes the longest-running current step across part workers.
A nested check replaces preparation on that worker until it finishes. Its fields are:

| Field | Meaning |
|---|---|
| `kind` | `opening`, `reading`, `projecting` (checking the decoded model), `preparing`, `checking` (target application), `checking_original`, `checking_history`, `checking_blends`, `checking_prefix`, `checking_geometry`, or `writing`. Independent of the coarse `stage`. |
| `name` | Local part, design, or output name, or `null` for a whole stage. Display names are bounded to 240 characters, with control characters replaced by spaces. Treat as private text, like `input.path`. |
| `elapsed_ms` | Unsigned milliseconds since this step began; resets when the running step changes. |
| `usual_ms` | Existing estimate for a whole stage when available, otherwise the documented threshold for this unit of work; a longer duration displays “Still …”. |
| `limit_ms` | Unsigned milliseconds for this step's enforced limit, or `null` when none applies. A whole-file timeout is separate. |
| `consequence` | Plain local explanation of what happens past the limit, or `null` when none applies. |
| `feature` | The timeline feature that step's worker is on while a design's history is built, or `null` outside one. Older workers omit it. |

`feature` is an object with these fields:

| Field | Meaning |
|---|---|
| `index` | The feature's place in the source timeline, counting from 1. |
| `total` | Features in the source timeline, suppressed ones included. |
| `name` | The feature's name in the source, or `null` when it has none. Bounded and cleaned like `running.name`; treat it as private text. |
| `measured` | `true` while SolidCraft checks this feature by measurement against the original, which takes longer than building it. |

Feature changes alone emit at most four events a second; a change not emitted at once
follows on a rate-limited timer update while a conversion runs, so a fast timeline does not print
a line per feature. For example, `"feature":{"index":29,"total":37,"name":"Extrude 1","measured":false}`.

For example, `"running":{"kind":"checking","name":"Bracket","elapsed_ms":12000,
"usual_ms":60000,"limit_ms":120000,"consequence":"the check stopped, and the history is kept unverified"}`.
Local text progress and desktop cards format the same fields using a single duration
(`45 s`, `1 min 1 s`, `2 min`, `1 h 5 min`, or `1 h`); numeric milliseconds are unchanged.
Names and consequence text are excluded from anonymous reports and diagnostic logs. Passing a limit emits a final step
snapshot before the guard ends, even when it happens between five-second heartbeats.
See [progress during conversion](command-line.md#progress-during-conversion) for thresholds
and the outcomes of each limit. None of these fields changes the final conversion report.

The current cadmpeg API owns the Fusion `.f3z` member loop: its counts remain zero and `null`
respectively, even when the archive finishes reading. Separate assembly files report their
completed documents with an unknown total. A heartbeat says the worker is running, without
claiming that the decoder completed more work. Final report schemas remain unchanged.
MCP and the web app return their final reports without a progress stream.

Sketch ownership is read from the design layer; the current CADIR product definition
does not carry a legacy `sketches` field.

A CADIR v11 history stated only in the design layer is projected into model history
before the history is written: sketches and extrudes and revolves of whole sketches
become history features, each marked with the source property `projected_from=design`.
The reader adds loss codes, all at stage `map` and subject `design history` or the
feature's name: `design-history/projected` (Info) says the history was read from the design
layer; `design-history/feature-not-projected` (Degraded) names a feature, or an operand of
one, that is not projected yet, and the history stops there. An operand's refusal names the
kind of step and, when it is safe to share, the setting: `this combine states mode (mutual),
which is not projected yet`. Only `true`, `false`, and the design layer's own keywords are
shown; a name, ID, number, or list is left out and only the operand is named.
`design-history/not-projected`
(Degraded) says the whole history is not projected yet (several scopes, a configuration, or
a root that is not one timeline), so conversion keeps the final geometry.
`design-history/parts-unbound` (Degraded) says how many final bodies have no
producer binding; timeline rows remain, but part identities and colors are unbound.
`design-history/rolled-back` (Degraded) says the source rolled its history back and the
rolled-back features are written as active features.
`design-history/face-from-producer` (Info, subject the shell's name) says the file stores no
model before that shell, so its removed face was found on the earlier extrude by the surface
the file states for the face.
`history/foreign-sketch-fixed` (Info, subject `components`) names a part and a sketch it takes
over from another component with fixed curves, because the sketch's dimensions depend on other
geometry of that component.
`design-history/text-left-out` (Degraded, subject the sketch's name) says a sketch was converted
without the letters of one of its texts, and names what the source doesn't state. Its other curves
are kept, and a step that takes those letters is not converted.
`design-history/profile-region-from-body` (Info, subject the extrude's name) says the file
doesn't state which part of the sketch the extrude uses, and Dutchman found the one choice of
regions that matches the body stored right after it.
`design-history/construction-unstated` (Info, subject the sketch's name) says the source did
not state which entities of that sketch are construction geometry and they were read as
profile geometry; the sketch's history row carries `source_properties.construction_stated=false`.
`design-history/text-as-outline` (Degraded, subject the sketch's name) names the sketch texts
that are kept as the lines and splines of their letters, so their words and font are not
editable. This adds no report fields or schema
version. See [the port audit](cadir-v11.md).

OpenSCAD scripts add the format identifier `openscad` and extension `scad` to the existing
format fields and listings. Their losses are at stage `map` with subject `openscad` (or `includes`
for a file that was not read) and a stable code starting `openscad/`; docs/openscad.md lists
every code and its level. The reader's own notes about constructs it does not evaluate use
`openscad/` and the construct's name in lower case. The reports add no fields and no schema
version.

## Exit codes

A geometry-only retry removes history, sketches, parameters, and associated design records
before validation, including parameter links on joints. When it succeeds, `losses` includes
the existing `Degraded` loss with subject `history` and stage `project`, stating that parameters
were left out and giving the original check failure. Geometry and assembly checks still apply;
report schemas and field names are unchanged.

| Code | Meaning |
|---|---|
| 0 | The design was converted with no unplaced parts and no missing geometry (`convert`) or read (`inspect`, `contents`). Other losses do not change this. `diagnose --narrow`, `--same-failure`, and `--make-report` say what their codes mean in their own schemas below. |
| 1 | It could not be: unsupported or unreadable input, no geometry, or an output that could not be written. Partial outputs use code 3. With `--json`, the report has `"ok": false`. |
| 3 | Partial conversion with unplaced parts or missing geometry; an output was produced and `verification.status` is `partial`. |
| 2 | A usage error (unknown option, missing argument), or a memory-budget refusal. Usage errors print clap text on stderr. Memory refusals with `--json` return a failure report with `estimate` and `choices`. |

A design with no geometry gives exit code 1, and no design is written. With `--json`,
`error.message` states the reason. A design that holds only surfaces and no solid body is
not refused for that: the surfaces it reads as bodies are written as surfaces.

Disk-full failures while saving a design return code 1. A log write failure
prints a warning on stderr and keeps the conversion's exit code, including
code 0 for a successful conversion. The message names the output path and asks
you to free disk space. A failed write
never publishes a partial file or replaces an existing file. A design already
saved before a log failure remains available. No report fields change.

## MCP conversion pre-read

`convert` with `dry_run: true` returns `ok: true`, `estimate`, `choices` (as below),
and `fits`, without decoding or writing. `output` is optional. `fits` is a boolean
when both the estimate and available memory are known, otherwise `null`. A dry run
returns `fits: false` for an over-budget estimate instead of attempting conversion.
Standard's pre-read budgets any input without history when only its history-free
estimate fits. The decision is fixed before decoding. The dry run does
not promise that decoding or conversion will succeed. `no_memory_check` permits a run
without changing the physical-memory comparison in `fits`.

Memory refusals from `convert` or `convert_all` carry the matching schema, `ok: false`,
the offending `input`, `error`, `estimate`, and `choices`. A batch refuses before writing
its designs when a pre-read exceeds the budget; it also includes that file's refusal in
`results` with `converted: 0` and `failed: 1`.

## `dutchman.convert/1`

Repeated stderr notes of the same kind are grouped with a count. `--verbose`, `--log`,
and JSON retain each individual loss. Fusion’s material warning can also appear for a
default material: the decoded model does not establish that no source appearance was lost.

```json
{
  "schema": "dutchman.convert/1",
  "ok": true,
  "input": {"path": "part.f3d", "format": "fusion_archive", "format_name": "Fusion archive (.f3d)"},
  "output": {"path": "part.sc", "format": "solidcraft/23"},
  "estimate": {"peak_bytes": 1200000000, "seconds": 90, "seconds_exact": 89.5, "band": 0.5, "memory_band": 0.5, "time_band": null, "history_memory_uncertain": false},
  "choices": {"preset": "standard", "history": true, "sketches": true, "joints": true, "part_positions": "smart", "stored_placements": false},
  "verify": true,
  "mode": "history",
  "verification": {"status": "verified", "reason": null},
  "history": {
    "mapped": 2,
    "total": 2,
    "rebuilt": 2,
    "needing": 2,
    "reapplied": 0,
    "unchecked": 0,
    "features": [
      {"name": "Base sketch", "kind": "sketch", "status": "mapped", "reason": null},
      {"name": "Block", "kind": "extrude", "status": "mapped", "reason": null}
    ]
  },
  "losses": [
    {"level": "Info", "code": "step/native.source-record-omitted", "subject": "step/native.source-record-omitted",
     "message": "45 source-native records were not represented in STEP"}
  ]
}
```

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

The optional `note` string in `dutchman.convert/1` (and each result of
`dutchman.convert-all/1`) describes a result that is neither a failure nor a loss.
A part with only sketches says "This part has only sketches; Dutchman wrote them as
sketches."

Default SolidCraft paths use `.sc`; targets before 0.25.1 use `.solidcraft`.
Explicit output paths keep their given extension. The container format stays `solidcraft/23`.

| Field | Meaning |
|---|---|
| `ok` | `true` when the design was written with no unplaced parts and no missing geometry. An output can be written with `ok: false` and partial verification when occurrence positions could not be read; the conversion CLI returns exit code 3. See `completeness`. |
| `estimate` | Quick pre-read estimate, including on memory refusals: `peak_bytes` and `seconds` are unsigned integers; `seconds_exact` is an additive fractional-second elapsed estimate (`seconds` is its ceiling); time bands apply to `seconds_exact`; `band` is the legacy shared heuristic (`0.5` means ±50%); `memory_band` is the separate relative RAM band and `time_band` is a relative time band or `null` when uncalibrated. `history_memory_uncertain` is `true` when history is kept and its memory is not measured well for the format (SolidWorks parts and assemblies): the peak can then be far above `peak_bytes` and `memory_band`. `band` remains the shared compatibility field; current phase models use their total-memory envelope there, while older combined models retain their heuristic. `null` when unavailable. No design is decoded; a Fusion archive's designs are read one at a time for their own directories. Calibrated on measured conversions (see [Choosing what to keep](presets.md)). Measured formats add independent read, conversion, and checking costs; other formats keep their combined heuristic. |
| `source_version` | The version of the program that saved the input file, as `major.minor.revision` numbers, read from the file's own numeric record. Recorded for Inventor files only (the `RSeDb` database's saving-application version; the newest when a file holds several; Inventor's major number is its release year minus 1996, so `25` is 2021). Omitted for every other format and when the file states none. Only the input file's own version is recorded, never a part's or component's. This is not preflight's `scan.source_version`, which is always `null` today and is read before conversion. |
| `threads` | `{requested, used}` records the per-part worker limit (`0`: automatic, `1`: serial) and the bounded maximum used across component slicing and SolidCraft preparation. Counts are limited by part count and available memory, and never below `1`. Present on SolidCraft writes and on assembly reads that reach component slicing, including inspection and other output formats; omitted for pre-read estimates and reads/writers with no part-worker stage. Batch entries and watch reports carry it within each conversion report. Native decoding stays serial. |
| `solidcraft` | SolidCraft output only: `target` is the selected `x.y` minor; `found` is the discovered CLI release as `x.y.z`, or null when unavailable or not checked. `known_newest` is the newest known minor (`0.70`). `status` is `newer`, `too_old`, `older_than_target`, `older_loses_history`, `current`, or `none_found`. `older_than_target` means the installed release meets the 0.18.2 floor but is older than the selected output target; update SolidCraft or select an older target. The history status requires an older installed release and a selected target whose writer gates retain less history than newest; `current` includes older releases with no gated history loss. Included even with verification off. When `found` is null, `search` says why: `outcome` (`not_found`, or `found_no_answer` when a CLI was found but did not report its version in time) and `places`, each `{"place", "outcome"}` for `SOLIDCRAFT_CLI`, `PATH`, `beside Dutchman` and the platform's install folders (`Program Files`, `Program Files (x86)`, `per-user install folder`, `Windows registry`, `Applications`, `user Applications`, and on Linux `Flatpak`, tried only when nothing else was found), with `outcome` `unset`, `set_but_missing`, `not_found`, `found` or `used`. This local report adds each `path` and the `cli` chosen; the [anonymous report](report-anon.md) does not. An explicit target wins; otherwise the supported found or cached version capped at the default, or the support-window floor (`WINDOW_OLDEST`, currently 0.61.0) when an installed CLI cannot answer after a 3-second probe and one 15-second retry. With no CLI, the built-in default (0.69) is targeted. `target_reason` explains the selection: `explicit`, `installed_or_cached`, `cli_unreadable` (support-window floor), or `no_cli` (built-in default). With `no_cli` nobody picked a release and none was found, so say that the written file needs SolidCraft `target` or newer; an explicit target (`--solidcraft-version x.y.z`, or `solidcraft_version` over MCP) picks an older one. |
| `choices` | `part_positions` is `smart` (default), `last-shown`, or `first-placed`. Smart admits current poses after checking touching joints, assembly bounds, and repeated inserted designs; last-shown uses available current poses; first-placed ignores later moves. Compatibility `stored_placements` is true only for first-placed. Selected `preset` (`fast`, `standard`, or `full`) and effective `history`, `sketches`, and `joints` booleans after narrowing. `history` is false when Standard leaves history out to fit memory. These describe requested retention, not proof that every feature maps. FreeCAD output honors history only. |
| `verify` | SolidCraft output: false when SolidCraft checking was turned off (`--no-verify`, MCP `verify: false`), true otherwise. Kept out of `choices` so it never changes when a journal entry is reused. The text reports use it to say whether an unchecked history needs checking turned back on or only a STEP export beside the file. |
| `part_positions` | Per-conversion placement summary: `mode`, `total`, and disjoint rule counts `displayed`, `current`, `first_placed` whose sum equals `total`. `displayed` counts saved-scene poses, directly bound or derived from agreeing displayed children, which take precedence without the current-pose guards. `bound_displayed` and `derived_holders` partition `displayed`. Only bound rows are used; an absent arena supplies none. `derived_holders` counts world poses inferred bottom-up from displayed children whose estimates agree within 0.001 mm and 1e-6 rotation entries; `holder_conflicts` counts disagreements; the holder keeps its first placement. In Smart a displayed holder whose subtree would leave the grown bounds is counted under `bounds` and reverts with everything inside it, so `derived_holders` counts only holders still displayed. `fallbacks` counts `no_current_pose`, `ambiguous`, `unsupported`, `joints`, `bounds`, and `instances`. Fallback reasons can overlap for ambiguous carriers and are not a partition. Counts describe source occurrences including holders, excluding extra history representations. Smart keeps first placements for unsupported checks; bounds use conservative geometry envelopes. The matching Info note has subject `part positions`. `assumed` lists each part (not holders) whose position nothing confirms, as `{"part", "reason"}`, with `part` naming what holds it, outermost first: `identity` (the placement could not be read and the part sits at its design's origin; a Degraded loss names these), `later_pose_unused` (the file holds a later pose that was not used), or `only_stored_pose` (the stored pose is all the file holds and no joint holds the part). The last two are usually right, so an Info note names the first 20. With `first-placed`, only `identity` is listed, since that mode ignores later poses by choice. The anonymous report leaves part names out. A non-assembly read has zero counts; decode refusals may have no summary. |
| `input.format` | `fusion_archive`, `fusion_multi_document`, `inventor_part`, `inventor_assembly`, `solidworks_part`, `solidworks_assembly`, `freecad_document`, `catia_part`, `creo_part`, `nx_part`, `creo_view`, `edrawings_part`, `edrawings_assembly`, `rhino`, `acis`, `step`, `iges`, `openscad`, `onshape_bundle`, `unclassified_part`, `inventor_drawing`, `solidworks_drawing`, `fusion_drawing`, `dwg_drawing`, `dxf_drawing`, `solid_edge_drawing`, `solid_edge_part`, `solid_edge_sheet_metal`, `solid_edge_assembly`, `null`, `format_name`, `unclassified_part`, `alibre_part`, or `null` for an unknown extension. `format_name` is the same for people. Creo and NX share `.prt` and are distinguished by contents; inconclusive contents give `unclassified_part`. |
| `input.words` | Reader status: `reads geometry`, `opens, no geometry yet`, `recognized, not read yet`, or `open it in SolidCraft directly` (IGES); `null` for an unknown format. Present on successes and failures, including batch results and MCP reports. The conversion's history and verification describe what this file kept. |
| `input.program`, `input.extension` | Program or format family, and the input's actual suffix without a dot, used for status text (`prt.12` for a numbered save). Unknown programs are `null`. |
| `output.format` | The SolidCraft design format written. |
| `mode` | `history`: editable feature history, with the original geometry kept beside it, suppressed. A sketch-only design also uses `history`, with sketches and parameters and no bodies or STEP fallback; sketches need no source timeline row. When undecoded native timeline operations remain, sketch-only output uses `partial_history` with `verification.status: partial`; its reason states whether the retained sketches replayed, and no STEP Import is written because there are no source bodies. Its `verification.status` is `verified` when SolidCraft replays it without errors and creates no bodies, or `not_applicable` with a reason when replay is unavailable. `partial_history`: the retained editable features, a Remove of the bodies they make, then one Import of the rest of the design (the history object's `rest_imported_from` names the first feature not converted). `import`: geometry, possibly with reference sketches. |
| `retried_after_low_memory` | Present and `true` when a batch file stopped for low memory alongside other files and was converted again alone at the end of the batch. The report is of that second try: if it converted, an Info line under `memory` says so; if not, `error` holds the memory stop. |
| `verification_tolerances` | Present when a SolidCraft history check ran: the history verified, partly kept (`partial`), or rebuilt and found to differ (`flattened` with a reason beginning `replay differs`). Absent when the check did not run (`unverified`, `not_applicable`, `--no-verify`), for geometry-only output, and for other output formats. The same object in the CLI's `--json`, the MCP tools and batch results. `version` is `1`. `replay`: `volume_relative` (1e-4), `area_relative` (1e-3), `position_min_mm` (0.01) and `position_diagonal_relative` (2e-4) for the box center and corners, `mesh_chord_relative` (5e-5) and `mesh_chord_floor_mm` (1e-4) for the measuring mesh's allowance in volume, and the text fields `bodies`, `face_count`, and `center` saying what is and is not compared. `stored_bodies`: `exact_box_min_mm` (0.5), `exact_box_diagonal_relative` (0.01), `sampled_box_min_mm` (1.0), `sampled_box_diagonal_relative` (0.02), `step_volume_relative` (1e-4), `step_idle_volume_relative` (1e-7) and `step_idle_box_mm` (1e-6) for a Boolean step that changes nothing in the replay, `step_change_volume_relative` (1e-6) for one that changes a body in the source, and the text fields `step_box`, `step_volume`, `step_centroid`, and `step_face_count` for a Fusion design's stored states. `import`: `no_volume_mm3` (1e-6); `no_cavity_mm` (1e-3), the size below which a flat-sided cavity SolidCraft leaves out is not missing. `edge_proof`: `position_mm` (1e-6), `stored_end_mm` (1e-5, the most the source's own tolerance may add for the stored ends of an edge whose middle is proven), `direction` (1e-6), `blame_distance_mm` (0.01). `face_proof`: `position_mm` (1e-5), `direction` (1e-5), `area_relative_straight` (1e-4), `area_relative_curved` (0.02), `plane_mm` (1e-4), `line_cover_relative` (1e-4), `arc_radius_relative` (1e-3), `turn_rad` (2e-3). `cap_proof`: `area_min_mm2` (1.0), `area_relative` (0.03), `plane_mm` (1e-4). `preview`, for a part against the mesh its file keeps for the screen (see [Missing geometry](#missing-geometry)): `size_min_mm` (0.01), `size_diagonal_relative` (0.01), `area_relative` (0.02), and `corner_mm` (0.01), how near the mesh must pass to a corner of the part to count as going through it. What each compares is in [How a history is checked](history.md#verification-tolerances). Fields are only added within `version`. |
| `history_check_skipped` | Optional object when a requested SolidCraft check was skipped for memory: `needed_bytes`, `available_bytes`, and `reason` (`History check skipped: needs about N GB, M GB free`). The built file is kept with `ok: true`; verification is incomplete. Time and memory limits never remove written features. Applies to batch result objects and MCP as well. |
| `source_errors` | Present only when a FreeCAD file already had features that failed in FreeCAD itself before Dutchman read it: FreeCAD saves a failed feature as `Invalid` with its error message. Object with `program` (`FreeCAD`), `count` (all such features), `features` (up to 200 of `{name, label, error}`: the internal name, the label FreeCAD shows, and FreeCAD's own message or null) and `message`, the sentence shown to people: `This file already had errors in FreeCAD before converting: Pad001, Fillet (fix them in FreeCAD for a full conversion).` These are not Dutchman's own `losses`, are never counted in them, and a feature only pending a recompute (`Touched`) is not listed. In an assembly, labels start with the part's file name. The [anonymous report](report-anon.md) leaves this out. |
| `verification.status` | `verified`: the history was replayed in SolidCraft, or the FreeCAD output was measured, and matches the original. `differs`: a FreeCAD rebuild differs or restored STEP (`reason` names the part). `unverified`: the history was written without that check (`reason` says why: no `solidcraft-cli`, a timeout, `--no-verify`). `partial`: only partial history is retained; `reason` names the blocker, gives kept/total source feature counts, and states whether retained features replayed or remain unverified. This never claims the full history matches the original. `flattened`: the source has a feature history and no body-building prefix of it was retained (`reason`: the blocker or replay failure, including a history cadmpeg keeps entirely in native form or holds only in its design layer, a history left out because the full model failed cadmpeg's checks and the geometry was written alone (loss code `history/left-out-for-checks`), and, for an assembly, each part named with its blocker). `not_applicable`: there was no history to write (none in the source), or `--import-only` (the SolidCraft plugin's report says `Keep editable history is turned off` instead). A source with a feature history never reports `not_applicable`: when nothing of it is rebuilt, the status is `flattened` and the reason says why. For an assembly, `unverified` names each part whose history was not checked, and why. |
| `history.features` | Every source feature in timeline order. `status`: `mapped`, `not_needed` (the target needs no feature, e.g. a principal datum plane, a structural tree node such as equations or a folder, or an unused construction helper), `left_out` (suppressed in the source, changes no geometry in the source, makes construction geometry only and no later feature uses it, a reference sketch omitted by choice, a sketch whose plane or 3D curves the source does not state, a Fusion Sketch item with no plane or curves that could be read, or an unnamed opaque Fusion operation with no stored result or later input consumers), `blocked` (does not map; `reason` says why), `frozen` (can't be rebuilt, so it holds the body the source stores right after it and later features build on that; `reason` says why it can't be rebuilt, and `mode` is then `partial_history`). Every non-mapped history row has a nonempty `reason`, including `not_needed` rows. Each feature also has `ordinal` (its position number in the design's timeline, as the source model numbers it; null when it has none) and `variant` (a short form such as `extrude, to a plane`, or null for kinds without one). `profile_unverified: true` appears on a `mapped` extrude whose profile region could not be checked by the source end-cap area or boundary proof: it is kept, but that proof did not establish the region it swept. An extrude whose profile region does not match the source is `blocked` with a `reason` of `its profile region doesn't match the source (swept A mm², the source B mm²)` and a loss with code `history/profile-region-mismatch`. `inferred` appears on a `mapped` feature whose profile region, blend edges, or shell direction the source does not record and Dutchman inferred by comparing candidate boundaries with stored geometry or measuring candidates in SolidCraft; it is never an exact reading of the source: `selection` (`profile_region`, `edges`, or `shell_direction`), `candidates` (how many were considered), `matches` (how many matched the source's measures; above 1 when the face count alone chose one), `measured_against` (`original_shape`: the source's final solid; `stored_bodies`: the centers of the bodies the source stores right after the feature) and `deviation_mm` (the largest distance between the kept candidate's surface and the source's, when the two solids were compared directly, else null). Absent on every other feature. `stated` appears on a `blocked` feature the source describes, but with an edge, face, body, profile, or other operand Dutchman could not read, such as a fillet whose edges are not resolved: `kind` is the operation (`fillet`, where the row's own `kind` can be `native`), `values` holds each value the source states, and `reason` still says why the feature stopped. No step is built from these values. |
| `history.rebuilt`, `history.needing` | Features that became SolidCraft features, out of those that need one: all but left-out and not-needed ones. These are the counts to quote. |
| `history.reapplied` | Kept features that re-apply to a base body Fusion stores only as the design ends (a join, cut or intersection after it), so editing them may not change the shape. They are mapped, but not counted in `history.rebuilt`. |
| `history.unchecked`, `history.features[].body_unchecked` | Of the features `history.rebuilt` counts in a partial history, those that build or edit a body whose position and shape could not be confirmed against the original; `body_unchecked: true` marks each one and is absent otherwise. Confirming it needs the bodies the source stores at the point where the history stops or, in a Fusion design, right after the feature. Many files store only the final shape; a step before an assumed one is then confirmed when the bodies it changes match the original's finished ones. It also needs the same number of bodies there, each with a known volume and face count that equal the original's: equal positions are not enough. In a Fusion design whose stored states confirm no step, steps that stay because their bodies match finished ones are not confirmed by that. Right after a feature in a Fusion design, a body with free-form faces has no comparable face count, so its volume and center of mass decide, and a hole of less than 0.01 % of its volume can go unnoticed. Where Fusion can store a pattern, a mirror, or an import of several bodies without its last changes, a measured difference leaves the feature marked, and `verification.reason` states it. Such a feature replays, but its shape may be in the wrong place. Sketches are never counted: they make no body. A history that makes fewer bodies than the original confirms no feature, also when each body it does make matches. |
| `history.rest_imported_from` | With `mode: partial_history`: the name of the first source feature that is not converted. The converted features before it are live in the part's timeline; from it on, the part is one imported body. Absent otherwise. |
| `history.features[].reapplied`, `final_body` | `true` on such a kept feature, and on the base feature written with its final body. Absent otherwise. |
| `history.mapped`, `history.total` | Mapped or not-needed features, out of all but left-out ones. `mapped` counts features that needed nothing, such as component inserts and joints, so it isn't a count of editable features. |
| `history.features[].source`, `category`, `upstream`, `reason_raw` | Present only on a feature SolidCraft itself refused when it replayed the history. `source` is `solidcraft`; `reason` then reads `SolidCraft refused feature "X": ...` without SolidCraft's internal site number, and `reason_raw` keeps the original text. For a fillet or chamfer too wide for the faces beside its edges, `reason` says so in plain words, with the largest size that fits when SolidCraft reports one. `category` is `solidcraft-refused` for a refusal not yet recognized, or a specific name such as `fillet-overflows-neighboring-face` (the blend is larger than the neighboring faces; older reports spell it `fillet-overflows-neighbouring-face`). `upstream` is the link to the SolidCraft issue that tracks a known category, else `null`. Absent for Dutchman's own mapping limits. |
| `history.parts` | For an assembly written as SolidCraft components: each part's history, in the order written. `name`; `status` and `reason` as in `verification` (`not_applicable` when the part has no source features, else `flattened` with its first blocker, including features held only in its design layer, `partial`, `unverified` or `verified`; the design's own independent sketches, listed as `<design> independent sketches`, are `not_applicable` when SolidCraft checks the design: they have no bodies to compare, and the final opening check replays them; without that check they are `unverified`, saying why). The design-level `unverified`, `partial` and `flattened` reasons name the parts concerned, grouped by reason, listing at most 3 names per reason and 3 reasons, and counting the rest; `mapped`, `total`, `rebuilt`, `needing`, `reapplied`, and `unchecked` as in `history`. A part placed several times is listed once. Absent for a single part. |
| `completeness` | For an assembly or a single design with unreadable local occurrence positions: `placed` counts placements with geometry and assembly holders of children; `placed_empty` counts placements of leaf parts with no bodies. Empty leaves no longer inflate `placed`. `unplaced` maps part names to occurrence counts whose positions were assumed or could not be decoded, including children that depend on such a parent. These do not count in `placed` or `placed_empty`. `placements` is `placed + placed_empty + sum(unplaced values) + sum(left_out.count)`. Such conversions use `verification.status: "partial"` with a plain explanation; `ok` is `false` when parts are unplaced, even though output was written. Counts include every recorded placement through placed sub-assemblies, each as often as placed. A SolidWorks document container does not add a source occurrence. `left_out` lists those not placed by cause, most first: `file` (the file placed, or `null`), `reason`, `stage`, and `count`. Absent for a single part without unreadable local occurrences. For a flattened single design, overlapping reader counts use the largest count under `Local components with unreadable positions`; this is a conservative count because the reader cannot bind those carriers to distinct occurrences. Decoded bodies absent from every written component occurrence appear in `left_out` at stage `map`, counted once per body, with loss code `dutchman/assembly.bodies-without-occurrences`. |
| `missing_linked_components` | Present only when the design places linked or inserted components whose designs the file doesn't contain: `count` (how many), `names` (up to 200 known component names in source order; empty when unknown), `designs` (up to 200 distinct known designs in source order, each with `name` and complete `copies` count), `design_count` (the number of distinct known designs before the cap), and `message`, the same sentence as the Dropped `linked components` loss, such as "2 linked components aren't in this file (Pin, Bracket). In Fusion, export the assembly as .f3z, or put the linked designs' .f3d files next to it". It is set even when the design's own bodies make no assembly and `completeness` is absent; such a result is never `verified`, and the command line, the app card and the batch line call it incomplete. |
| `reason` | Present when `ok` is `false` and there is no `error`: the conversion wrote output but is incomplete. `stage` (`project`), `kind` (`incomplete`), `code`, and `message`. `code` is `unplaced_parts` (parts whose archive positions could not be read) or `missing_linked_components` (linked components that are not in the file; `message` is the `missing_linked_components` sentence, followed by the unplaced-parts sentence when both apply). The app's "Error: …" line in a message to support shows this `code`, never `unknown`. |
| `joints` | For an assembly whose joints were written: how many of each kind, `{"revolute": 5, "rigid": 1}` (kinds `revolute`, `slider`, `rigid`). Grounded joints count as `rigid`, fixing their occurrence to the design at its stored placement. Absent when none were. |
| `names` | Every name the conversion met, sorted: the paths and folders it read from, and the names the design gives its parts, components, bodies, features, sketches, parameters, and properties. For tools that take names out of a report before it is shared (the anonymous report does); absent when there were none. |
| `losses` | What did not survive intact. `level` is `Info` (no effect on geometry), `Degraded` (carried in a weaker form) or `Dropped` (left out). `code` is a stable cadmpeg or Dutchman loss code when available, else `null`; `subject` says what was affected; `message` is for people. `stage` and `upstream` say where it arose (below). `summary` is one plain sentence for the person who opens the design: what is missing or different and, when there is something to do, what to do; for a note without a plain sentence it is the `message`. `shown_by_default` is `false` for notes that change nothing the person sees (records STEP has no place for, a placement statistic or any other count of nothing); the app, plugin, and command line leave those out of their default view, and the app's Details, and keep them in the saved full log or behind `--verbose`. Every note stays in `losses`, and `code`, `subject`, and `message` are unchanged. |

An empty leaf retains its component and joints and adds a `Degraded` loss whose
`subject` is `part N`, using the anonymous catalog number from `diagnose` and `--part`.
Assembly holders are not empty leaves. A STEP finding with code
`step/topology.region-solid-reduced-to-sheet` also adds a `Degraded` geometry loss
at stage `write` with the count of affected solid regions. Intended sheets do not
receive that loss.

The conversion `estimate.peak_bytes` includes the requested SolidCraft check unless
`--no-verify` / MCP `verify: false` is selected. Geometry-only work still checks the
converted shape, with its own calibrated extra cost. Conversion-only preflight can allow a run
whose check will not fit; a post-read memory stop ends checking and keeps the built file, with
`history_check_skipped` and an incomplete verification reason.
The check allowance uses the same metadata-based extra check estimate as the desktop,
compared with current free memory after reading and again before replay. It does not
multiply the resident design's memory. Automatic part workers use at most two workers and can reduce to
serial work for a large per-part peak or retained preparation queue.

Offset datum planes need no building feature when their support resolves or all their
consumers carry independent resolved sketch placements. Otherwise the history reason
names the unresolved plane reference; resolved skipped planes count as `not_needed`.

A feature's `mapped` status means its neutral operation has a target representation.
It does not establish that the rebuilt body matches the source. Use
`verification.status` for a single part and `history.parts[].status` for assembly
parts. A measured mismatch in position, box, volume, or area removes the
unconfirmed edited body from the file and keeps the imported final shape. The
existing `reason` states the check and measured difference, including absolute
volume and area differences. Source imports before the unconfirmed edit and
independent sketches may remain. Numerical `eval` also includes legitimate hidden
prefix bodies; use `document.inspect` body `visible` flags for final-shape comparisons.

When confirming an inferred profile against stored bodies, Dutchman also compares available per-body volumes using the final verification's relative volume tolerance, and face counts when both sides provide them. A mismatch refuses the inferred region and names the differing measure in its reason. Missing measures keep the existing center check.

Exact straight-cap confirmation uses the existing `history/profile-region-inferred` loss
code and `inferred` fields. It reports `measured_against: "original_shape"` with no replay deviation:
the new-body extrude's region boundary matches its stored outward end cap within tolerance.
The extrude must be the sole body builder or its own final body must be provably untouched
by every later operation. This confirmation requires a unique candidate; body identity or
equal cap areas do not establish a match.

A part converted with `--stop-at-feature N`, where N is short of the end, has an `Info` loss
with code `history/cut-on-request`, subject `part`, and the message "its history stops at
feature N of M". Its stored shape stays the finished design's, so SolidCraft output writes the
kept history as a partial history that stops there ("history stopped at the feature where its
history was cut on request"), and no kept feature is compared with the finished shape. The
partial history's feature counts are those of the kept history. A cut that leaves out only
sketches or other features that build nothing is still written as partial.

A part whose first body came from the file it was copied from has an `Info` loss with code
`history/linked-body`. The rebuilt part matched the stored one, and later edits of the linked
file are not followed. See [Part copies](solidedge.md#part-copies).

A partial history that replays but whose bodies differ from what the source stores at the same
point adds a `Degraded` loss with code `history/body-mismatch`, and `verification.reason` says
so: fewer bodies, or a body the source has with no replayed body whose box center is near
enough. The mismatching edited body is removed; only earlier source imports and
independent sketches are retained when no earlier edited state can be proved.
When the source marks a body's box as the solid's own (Fusion's `body_centers_exact`),
its center must be within the larger of 0.5 mm and 1% of the replayed body's box diagonal.
Other boxes are taken over edge vertices, interior samples, and proven arc extremes; their
centers must be within the larger of 1 mm and 2% of the replayed body's box diagonal.
The source's list can leave bodies out, so more
replayed bodies than it lists don't count. It is compared when the last retained feature that isn't a
sketch carries the source's bodies, which Fusion files can. In a design with components, a list
that features of more than one component carry isn't any one component's state, so it isn't used.
A base feature written with its body as the design ends (`final_body`) isn't compared either: the
source's stored state after it is the body before later features changed it.
A base feature written with its own body as the source keeps it (a history body) is compared
like any other feature.

Face extrusions on imported bases require a matching source result after the input
face is proved. Earlier extrusions are checked against the stored result after that
feature, with the same body measurements and surface tolerance as the final check.
Without a stored result, a run of face extrusions on one imported base is judged by the
last one's result, when that is the last feature that builds; otherwise Dutchman keeps the
final imported shape and reports
`a face extrude on an imported base is not supported yet without a matching source result check`,
followed by the measured difference or `the source states no result after this feature`. Where
the source records the face at the opposite end of an identical profile, the extrusion
starts from the end that the next feature's face or the final shape confirms. Unavailable
checks and measured mismatches also keep the final imported shape. Surface checks cover up
to 32 bodies after an earlier extrusion, and one body after the last feature that builds;
larger states remain refused.

A mapped Split can emit an extra Import for its consumed history body; `history.features`
still has one outcome per source feature. Unsupported splitting faces name the missing input
geometry or nonplanar tool in `history.features[].reason`. No report fields or counts are
added for the generated Import. Targets below SolidCraft 0.40 receive a named version reason
for the new Split history body imports and input-face tools, and the existing
`older_loses_history` notice. Existing Base Feature imports retain their version support.

A body split with unread native options that SolidCraft's replay proved adds an Info loss with
code `history/split-options-unread`. Its subject names the split, and its detail lists the
option keys and says that exactly one rebuilt result matched the recorded bodies. When one
piece was left out, the split's outcome lists the ids of both the Split and the Remove that
follows it. A split that was not proven adds no such note; its `history.features[].reason` starts
with `split options are not read yet` and the names of the options and settings, and names the version for targets below
SolidCraft 0.69.

A state whose source marks any body center as based on incomplete edge evidence
(`body_centers_incomplete`) is not compared, even if every body has a center entry, so the
history stays unverified there.

A feature whose source profile is the whole of a sketch with more than one profile is kept only
when SolidCraft confirms it: the full history matches the original, or, in a partial history, the
replay holds the bodies the source stores at that point. When an extrude is not confirmed,
Dutchman measures which of the sketch's profiles it takes. Exactly one matching solid keeps it
`mapped`, with an `inferred` object (`selection: "profile_region"`) and a loss with code
`history/sketch-profiles-measured` and level `Info`, which names the feature in `subject` and says
which sketch it uses and how many of its profiles were taken. `matches` is above 1 when several
choices of profiles make that same solid. Otherwise the history stops before it, saying its profile
is the whole of a sketch with several profiles. Onshape's whole sketch takes every
region, so a sketch whose outlines all lie apart needs no confirmation there.

A helical sweep whose profile sketch is on a plane across the coil's axis is rewritten on a plane
through the axis, because SolidCraft 0.51 needs that. The loss `history/coil-profile-moved` has level
`Info`, names the helical sweep in `subject`, and says the sketch's dimensions were not kept. A profile
already on a plane through the axis keeps its sketch and gets no such loss.

`history/flange-edge-inferred` has level `Degraded` and names the flange in `subject`: its
edge was not read from the file, and exactly one candidate on the base sheet rebuilt the
original shape. The message says what was inferred: the edge, and the bend position and width
when those were not read either. Its `inferred` object uses `selection: "edges"` and `measured_against: "original_shape"`.

`history/flange-datum-inferred` has level `Degraded` and names the flange in `subject`: the
source doesn't state where its height is measured from, and of the outer and the inner faces
exactly one rebuilt the original shape. The message says which. The feature has no `inferred`
object.

An unresolved `sketch_selection` may retain a candidate built from selected neutral curve ids or
its carrier sketch only after the same source body comparison confirms it. The loss
`history/profile-region-inferred` has level `Degraded`, names the consuming feature in `subject`,
and says Dutchman inferred the region and the source body check confirmed it. This body check is
separate from an extrude's end-cap area proof, which `profile_unverified` continues to describe.
A failed or unavailable check blocks the feature with `its inferred profile region could not be confirmed by
the source body check`. Trimmed regions select interior points from their directed boundary
intervals; an unclosed or ambiguous boundary blocks with `its trimmed profile boundary does not
close unambiguously or has no unambiguous interior point`, followed by a colon and the case that
stopped it. These add no report fields.

Retained sketch loops beside a historical-face fallback are candidate regions, not an exact
selection. When the fallback cannot map or its replay differs, a unique loop subset may be kept
after the complete final-body comparison. `history/profile-selection-confirmed` has level
`Degraded` and names the extrude. Its existing `inferred` object uses `selection: "profile_region"`,
`measured_against: "original_shape"`, `matches: 1`, and the number of mapped candidates measured;
subsets that cannot map are discarded. `deviation_mm` is null because this retry uses the ordinary
body comparison rather than a direct surface-distance measurement. It adds no report fields.

An extrude starting on a planar face at a slant to its sketch has no single flat
end-cap height, so it retains `profile_unverified` and uses the existing replay check.
Slanted face starts and ends require a target of SolidCraft 0.44 or newer; older
targets report the release requirement in `history.features[].reason` and retain
the final geometry. No report fields or schema versions change.

`history/extent-face-inferred` has level `Degraded` and names the extrude in
`subject`. On SolidCraft 0.52 or newer, a final new-body blind extrude whose
circular starting-face reference disagrees with its source checkpoint can retain
a uniquely confirmed parallel face of the same earlier body. Every candidate
must be measured within one 120 s deadline; complete body measurements and direct
surface comparisons confirm the unique replacement. Unknown measurements and
ties keep a named blocker. This code identifies the inferred start; it adds no
report fields and does not use the profile/edge `inferred` object.

`history/parameter-expression-kept-as-value` has level `Degraded` and names the parameter in
`subject`. The parameter's expression failed cadmpeg's checks, so the parameter keeps its stored
value without it. The rest of the design's history is kept.

`history/component-slice-refused` has level `Degraded` and subject `components`. It says how many
components have their geometry written alone because their history could not be separated from the
design, names up to three of them, and gives the first reason.

`history/shell-direction-inferred` has level `Degraded` and names the shell in
`subject`. The file does not state whether the shell grows inward or outward;
for SolidCraft 0.69 or newer, Dutchman builds both and keeps the only one whose
volume, area, box, and surface match the original shape at the final
body-building step, or else the state the file stores right after the shell.
The step's `inferred.selection` is `shell_direction`. When both or neither
match, one can't be measured, or there is nothing to compare with, the shell is
refused with a reason that starts `its shell direction is not resolved` and no
such loss is reported. A shell that can't be built for
another reason keeps that reason.

`history/body-scope-confirmed` has level `Info`, names the extrude in `subject`,
and says that the source body check confirmed its selected target bodies. It is
emitted only for SolidCraft targets from 0.44, at the final body-building feature
when replay matches the final source geometry. Intermediate body centers do not
establish body scope and never produce this note. Report fields and schema
versions are unchanged.

On SolidCraft 0.44 and newer, a consumed boolean tool with no final body row
keeps a name only when its identity is proved: the source retains exactly one
history body with `produced_by` matching its single-output producer, or the
complete replay matches the final source geometry. Replay candidates keep
their names only after that check passes; intermediate body centers cannot
confirm them. An output ID alone is not proof. Without proof, selecting the
tool stops editable history with "it selects a body that an earlier feature
has not named". Older targets keep the previous mapping.
Successful consumed-tool replay confirmation adds an Info note: "The source
body check confirmed the consumed tool bodies". Report fields are unchanged.

An unresolved profile with one stored loop and other solid sketch curves does not
map directly to all regions. Without source-confirmed inference the feature is
`blocked`; its reason may say `its unresolved profile region cannot be proven from
the sketch's one stored loop yet: other solid curves remain` or report the failed
source body check. Later features stay behind that blocker, with the final shape
and reference sketches retained. Report fields are unchanged.

When neither candidate is confirmed, every region of the carrier sketch the selection can name is
measured in SolidCraft ([fusion.md](fusion.md)). A unique match is kept with the `Degraded` loss
`history/profile-region-measured`, which names the feature in `subject` and says how many candidate
regions were rebuilt; the feature carries `inferred`. Otherwise the feature is blocked with a reason
starting `its profile region could not be inferred:` (more candidate regions than measured, more
than one matching equally, none matching, some not measurable, or the time allowed running out).
A last fillet or chamfer whose input edges cannot be proven is measured the same way; it carries
`inferred` with `selection: "edges"`, and a refusal adds `; its edges could not be inferred: …` to
the proof's reason. Features kept this way, and the inferred profiles above, are marked `inferred`.
New measured regions are tried only at the last body-building feature. Final-shape inferences
require a measured surface distance and both face counts for a one-body part. If that
comparison is unavailable, the earlier refusal stands and no `inferred` object is added.
Every source and replayed body must supply finite volume, area, complete bounds and derived
placement. A region without a proven selection is refused, including centroid-only results from
`sketch.inspect`; the reason says `without proven interior selections`. One 120 s feature budget
covers discovery, mapping, and candidate evaluations, and late results are refused. These stricter
requirements apply to new measured inference; the earlier two-reading comparison is unchanged.

Offset faces targeting SolidCraft 0.45 or newer bind their historical face points to the
unique earlier named body in the part's history. Circular boundaries use points clear of
both outer trims and holes. An offset-face body blocker means ownership is not proven;
when the input holds several bodies, the owner of the faces is named by the one earlier step
that made it, or as the only body left when every other one is named. Two possible bodies are
refused. The original geometry is kept.
Older targets keep the previous point-only representation.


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
thickness and inward or outward direction, and an earlier named body: the only one, or the one
that holds all the removed faces in the model right before the shell. A shell input-face
blocker means the source selection or historical boundary is not supported yet; final-body
faces cannot establish which face existed before shelling.

A through-all cut with no earlier named body is `blocked` before replay, with a reason
asking for its body-producing feature to resolve first. Source storage order does not
change replay order: the neutral ordinal controls it.

SolidCraft version presentation uses minors: `solidcraft.target` and
`solidcraft.known_newest` now contain `x.y` strings (for example, `"0.50"`), changing their
previous `x.y.z` representation. `solidcraft.found` keeps the full CLI release (for example,
`"0.44.0"`). Status comparisons use minors, so all 0.70 patches are current; 0.71 is newer
and 0.17 is too old. Patch-sensitive writer gates and the internal 0.18.2 verification
floor remain unchanged. Explicit `solidcraft_version` inputs still accept `x.y.z` for
precise gate control.

`solidcraft.status` compares the installed minor with 0.18 and `known_newest`:
`newer` is above the newest minor, `too_old` is below the floor, and `none_found` has no readable
installed version. Within the supported range, `older_loses_history` requires an older
installed release and a selected target that disables editable writer capabilities;
otherwise it is `current`. Today those capabilities are sketch-profile coils and ordered
mirror-pattern chains, both introduced in 0.25 patch 1. Onshape fillets and chamfers that
blend only their listed edges need a 0.40 or newer target; for older targets their
`history.features[].reason` says `blending only its listed edges needs SolidCraft 0.40 or newer
(target 0.30)` (with the actual target). They are left out of this status, which every input
format shares. The 0.22 patch 1 entry-recess tip representation
change preserves geometry and does not count as history loss. These fields use local
version discovery only.

SolidCraft history verification compares body count and each body's position, box, area,
and volume. Position and box checks allow the larger of 0.01 mm and 0.02% of the
larger box diagonal, for the center distance and each minimum/maximum coordinate. Volume and
area retain their measuring mesh tolerances. Bodies are paired by nearest box center,
with volume breaking ties. A position mismatch gives a reason such as `a body sits 6.000 mm
from the original's position`; a box mismatch gives `a body's box differs from the
original's by 2.500 mm`. When SolidCraft gives no box for a pair, only area and volume are
compared, together with available merged face and analytic surface-kind counts. Raw
kernel counts and merged edge-count differences do not reject a history. Merged face
or analytic surface-kind differences do. An open-shell warning alone does not reject matching measurements.

When the source is one solid body with several disconnected regions, STEP imports
those regions as separate solids. If history retains them in one body, verification
requires every source region to import with positive volume, area, and complete bounds,
then compares their summed volume and area and combined bounding box with the replayed
body. Available centroids are combined by volume; closure requires every region to
be closed. Missing regions still fail. If replay also splits the regions, the usual
per-piece checks apply. Single-region bodies and designs with multiple source bodies
keep their existing one-to-one comparisons.

Geometry-only output has no history to replay. Its volume is compared with the source's where the
file has a reliable reference (see [Volume compared with the source](#volume-compared-with-the-source)); evaluation errors, unmeshable faces, solids
without volume, solids opened as open shells, and bodies inside out still produce `Degraded` losses with subject `geometry` and stage `solidcraft`.
Sheets remain exempt from volume and closed-shell checks. The GUI, CLI, web app, and MCP
present these same losses; `verification.status` continues to describe history, and the
schema is unchanged.

IGES (`.igs`, `.iges`) is recognized as `input.format: "iges"` and refused before decoding
in conversion, inspection, batch results, and MCP reports. Its `error.message` is
`Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import).`,
with `error.stage: "decode"` and `error.upstream: null`. Batch results count it as a refused
file (`ok: false`); the CLI and GUI do not offer a fixtures invitation for IGES.
The command exits with status 1 for a refused IGES file, on every platform.
The formats listing reports `status: "not_supported"`, `words: "open it in SolidCraft directly"`
and `converts: "SolidCraft imports IGES itself (File > Import)"`.

When SolidCraft has a quarantine attribute without the user-approved flag on macOS,
`verification.reason` explains how to allow its first run in Finder or System Settings
and try again; the history stays `unverified`. A geometry check that cannot run records
the same guidance in its `not checked` loss message.

Stored geometry (`history.features[].kind: "stored_geometry"`) becomes a mapped base-body
Import feature. When the mapped features are only stored geometry, `mode` is `"import"`
and `verification.status` is `"not_applicable"`, with reason “This part holds an imported
solid; there is no feature history to bring over”. The same message appears in `losses`
with level `"Info"`; nothing was dropped. Later mappable features keep the usual history
mode and verification. The desktop app shows the same Info message from this report.
These use existing fields in the schema; `inspect` reports the same stored-only outcome.

FreeCAD external links use the existing assembly fields: missing or unreadable referenced
`.FCStd` files appear in `completeness.left_out` with `file`, `reason`, `stage`, and `count`,
and in `losses`. Available linked Bodies and Parts convert as placed components; link-array
elements count once. Grounded parts appear as rigid joints, and unsupported joints have
loss notes while stored placements are retained. No report schema fields are added.

Closed circular input edges can become editable fillets and equal-setback chamfers when
targeting SolidCraft 0.44.1 or newer. Their source edge must reference an exact
circle that the feature's input topology stores beside the edge, with center, axis, radius, and a
full-turn parameter range. Its input topology must hold a single body, or name the body that holds
the edge when it holds several. That body must be one earlier named body; only it supplies replay
candidates, even when another body has a coincident rim.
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
existing verification behavior. A failed source evaluation or unusable source-solid volume
now produces `flattened` with a visible reason, preserving the original geometry. When
no source body is available, the rebuilt history remains `unverified`.

For FreeCAD fillets and chamfers, `history.features[].reason` reports missing stored input
edge geometry or a failed replay proof. Resolved edges without proven membership in an
earlier stored feature result are refused. This uses the existing feature status and reason
fields; no report fields change.

Explicit sweep targets can name input bodies or all bodies. Named input bodies use the same
body-name resolution as extrudes on supported targets. Other selections keep a reason
that names the unsupported form, such as `its sweep target selection rule is not supported yet`. No report fields change.

For a blocked sweep, `history.features[].reason` names the unsupported option, such as
`sweeps with round corner transitions are not mapped yet` or
`sweeps with linear section interpolation are not mapped yet`. Tangent-path extension and
post-sweep simplification also block history. These are messages within the existing schema;
no report fields change.

A mapped `helical_sweep` becomes a sketch-profile coil only for targets 0.25 patch 1 or newer.
For older targets, `history.features[].reason` says
`needs SolidCraft 0.25 patch 1 or newer (target 0.18)` (with the actual target), and the history
line explains the blocker. `--solidcraft-version x.y.z` selects the target on `convert`,
`convert-all`, and `watch`; it must be at least 0.18.2. By default the found verification
CLI's version is used, even with `--no-verify`, else the default (currently 0.69). The supported rolling 14-day window is currently 0.61–0.70;
older targets down to 0.18.2 retain the existing feature simplifications.
When a written coil or flat entry-recess tip uses the newer mapping, the history line
includes the actual target, such as `target SolidCraft 0.25 patch 1`. No new report fields are added. Counterbore and countersink holes use an explicit flat tip
for targets 0.22.1 or newer, retaining the source's flat bottom.

Conical helices report
`conical helical sweeps are not supported yet: SolidCraft's sketch-profile coil
has no radial growth or cone angle` in `history.features[].reason`. Dimensions without
feature parameter bindings produce a `Degraded` loss saying their resolved values were
kept. These use existing schema fields.

For holes, a blocked feature's `reason` names the unsupported entry form, placement, or end
(for example, `a hole ending at the last encountered face is not mapped yet`). A tapped hole
maps with an ISO metric thread label; thread details it can't keep are a `Degraded` loss on
that feature. The wording is text for people, not a stable code.
Planar historical hole entries with circular boundaries report `mapped` only after their
source boundary and SolidCraft replay prove the face before the hole. Existing holes are
excluded from valid placement locations. Missing replay, an unproven boundary, or outward
drilling reports `blocked` with its specific `reason`. This adds no report fields.
This extension requires a target of SolidCraft 0.40.0 or newer; older targets retain the
original geometry with a named reason.
Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry. The
bounded-hole refusal remains `SolidCraft holes take a drill point only on a plain drilled
hole` in the existing blocked feature and reason fields; no report fields change.

Holes ending at a proven earlier planar cap can retain both an entry countersink and
a drill point. For Fusion Extents To, the cylindrical shoulder reaches the face and
the tip extends beyond it. An unproven target still blocks body-building history.

Sheet-metal edge flanges with proven input-edge picks and supported dimensions report
`mapped`. Attached rectangular plates and their paired bends can also report `mapped` on an
unchanged simple polygonal base, using the actual straight profile edge. A base that is not
one closed, non-crossing perimeter with distinct straight edges reports a base-profile reason;
base holes or partial regions remain unsupported by this proof. These reasons use the existing
`blocked` status and `reason` field. Other flanges report `blocked` with the specific selection or dimension reason
(for example, "its input edge midpoint does not identify exactly one rebuilt edge"). Hems
report the form or developed length SolidCraft cannot express. A blocked history falls back
to geometry. Contour flanges with an open line/arc chain, a blind normal sweep and material on one side
also report `mapped`; unsupported contour forms report `blocked` with their specific reason.
These use the existing report fields; no schema fields change.

Renamed parameter names are included in `names` so anonymous reports can remove them.
Fusion consumed tools and removed bodies are omitted only when cadmpeg marks them hidden
and no component owns them, with an Info `bodies` note giving the count. User-hidden
component members stay available, marked hidden (SolidCraft 0.42 and newer open them hidden;
older releases show mixed shown/hidden parts whole), with an Info
note. See [Fusion visibility](fusion.md#parts-and-history).

Parameter expression fallbacks use the existing `losses` records: `subject` is
`parameter <written name>`, `level` is `Degraded` when a scalar value is retained, and
`Dropped` when neither expression nor scalar value can be written. The message names the
unsupported function, conditional, unresolved or ambiguous reference, cycle, or syntax
limitation. Spreadsheet text and empty cells produce no parameter loss; unused numeric
cells produce an `Info` note. These are mapping observations, not additional schema fields.
`verification.status: verified` compares initial geometry and does not certify that every
source expression was decoded or that edits reproduce the source design's dependencies.

SolidWorks assembly reports use `input.format: "solidworks_assembly"` and
`input.words: "reads geometry"`. The existing assembly completeness and loss fields report
external occurrences left out and configuration fallbacks.
When no referenced part can be read, `error.message` names up to three distinct part files,
followed by `...` if there are more; repeated placements do not repeat the file name.

A failed file always names what stopped it: `error.message`, `error.stage`, `error.kind`, and a
reason code in `error.code`. A converter that stopped without a report says how: for example
`kind: "worker_exit"`, `code: "signal_9"` and a message ending “signal 9 SIGKILL: likely out of
memory”, `code: "panic"` with the panic message, or `code: "exit_3"` for exit code 3. An error
that came back with no text gets a message saying the reader gave no reason. A panic in one file
of a batch is that file's failure.

A failure carries `"ok": false`, `input`, and `error`, and exits 1:

```json
{"schema": "dutchman.convert/1", "ok": false,
 "input": {"path": "part.prt", "format": "creo_part", "format_name": "Creo part (.prt, .prt.N)"},
 "error": {"message": "cannot read this design: no geometry could be read from this Creo part (.prt, .prt.N) file; … Export a STEP file from Creo and convert that instead",
           "stage": "decode", "upstream": "cadmpeg"}}
```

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

A mesh body that is kept appears as an `info` row in `report.losses`, subject `geometry`,
"mesh kept as a mesh body (N triangles)", and `verification.status` for a design of meshes alone is
`not_applicable`. No report fields or error kinds are added. The refusal for FreeCAD and SolidWorks
output of meshes alone is reported at `error.stage: "write"`.

When cadmpeg reports `f3d/design.mesh-only-untransferred` for a Fusion design with no decoded
B-rep bodies or placed components (its only bodies are meshes, and none of them could be
read), Dutchman says "it holds only mesh bodies, which Dutchman doesn't convert yet, and none
of them could be read" with the same advice, at `error.stage: "decode"`. That loss carries no
mesh count, so the message names none.

`error.message` is for people; do not parse its wording. Unreadable-container errors retain
cadmpeg's cause and add recovery advice and a link to the
**A file didn't convert** issue form. The CLI and MCP return the same message, stage, and upstream.
Normal JSON reports contain file names and paths. For sharing, request `--report-anon FILE`
(MCP `report_anon`) and review that file first; keep logs, journals, keys, and salts private.

The desktop app shows Info messages with subject `history` directly on result cards,
including Standard's explanation when history is left out to fit in free memory.
These are existing `losses` entries; desktop estimates and preset labels add no report fields.
The desktop file row shows a live total, including checking only when
checking is on and a usable CLI was found, and showing Standard's reduced history choice.
Its separate read, conversion, and check figures and remembered controls are desktop
presentation; CLI and MCP keep the existing estimate fields without adding a split.
The calibrated stage costs add to `peak_bytes` and `seconds_exact`; `seconds` is the
ceiling of that total. Checking is included for geometry-only conversion too.
The CLI and desktop display small estimates as “under 0.1 GB” and “under a minute”;
JSON `estimate.peak_bytes` and `estimate.seconds` remain numeric and unrounded.

Appearance bindings that cannot reach written component geometry, resolve an appearance, or
select a mixed-color face are recorded in `losses` with subject `appearance` (possibly
prefixed with a part name) and level `Dropped`. Their messages identify the binding.
Unplaced definition-level body and face bindings also identify
the target and distinguish “its target is absent from the decoded model” from “its target
exists in the decoded model but has no placed component geometry”. These use the existing
loss fields and schema. Targets deliberately filtered as consumed or removed Fusion
geometry have a separate message. Face-pick failures distinguish an unnamed written body
from a face without a resolved interior point. A decoded body proven to have no writable
STEP shape says “its body has no geometry the STEP writer can write”. Uniform face
appearances carried as a body color are preserved and do not produce a loss.


### Conversion field inventory

This inventory covers the successful conversion serializer and its conditional
fields. `[]` denotes object array entries; maps with user-defined keys and the
measurement payloads have their detailed contracts elsewhere in this page. A
synthetic full report test checks these paths in both directions. Error reports,
drawing extensions, and batch wrapper fields retain their separate contracts.

<!-- conversion-fields:start -->
| Field | JSON type | Meaning | When present |
|---|---|---|---|
| `arch` | string | Build architecture. | Always in a successful report. |
| `board_bodies` | string | Accepted component bodies mode. | When supplied by the electronics module; board_variant omitted for base design. |
| `board_mask` | string | Accepted solder mask mode. | When supplied by the electronics module; board_variant omitted for base design. |
| `board_missing_models` | array of objects | Missing component model references. | When supplied by the electronics module. |
| `board_missing_models[]` | object | One missing-model record. | For each missing model. |
| `board_missing_models[].designator` | string | Component reference. | For each missing model; fallback and partial only when supplied. |
| `board_missing_models[].fallback` | string | Standard stand-in, value standard. | For each missing model; fallback and partial only when supplied. |
| `board_missing_models[].footprint` | string | Footprint name. | For each missing model; fallback and partial only when supplied. |
| `board_missing_models[].link` | string | Expected model path. | For each missing model; fallback and partial only when supplied. |
| `board_missing_models[].partial` | boolean | Whether the model is partial. | For each missing model; fallback and partial only when supplied. |
| `board_model_sources` | object | Model provenance counts. | When supplied by the electronics module. |
| `board_model_sources.board` | unsigned integer | Number of placements from board. | When supplied by the electronics module. |
| `board_model_sources.embedded` | unsigned integer | Number of placements from embedded. | When supplied by the electronics module. |
| `board_model_sources.file` | unsigned integer | Number of placements from file. | When supplied by the electronics module. |
| `board_model_sources.kicad` | unsigned integer | Number of placements from kicad. | When supplied by the electronics module. |
| `board_model_sources.missing` | unsigned integer | Number of placements from missing. | When supplied by the electronics module. |
| `board_model_sources.project` | unsigned integer | Number of placements from project. | When supplied by the electronics module. |
| `board_model_sources.standard` | unsigned integer | Number of placements from standard. | When supplied by the electronics module. |
| `board_model_sources.user` | unsigned integer | Number of placements from user. | When supplied by the electronics module. |
| `board_source_inputs` | object | Board input provenance. | When at least one usable source input is reported. |
| `board_source_inputs.files` | array of objects | Files listed by the module. | When source inputs are reported. |
| `board_source_inputs.files[]` | object | One source input. | For each source input. |
| `board_source_inputs.files[].path` | string | Local source file path. | For each source input. |
| `board_source_inputs.files[].sha256` | string | Source file SHA-256 digest. | For each source input. |
| `board_source_inputs.incomplete` | boolean | Some manifest inputs were omitted or unusable. | When at least one usable source input is reported. |
| `board_summary` | string | Plain board description. | When supplied by the electronics module; board_variant omitted for base design. |
| `board_variant` | string | Selected variant name. | When supplied by the electronics module; board_variant omitted for base design. |
| `board_variants` | array of strings | Available variant names. | When the module lists any variants. |
| `choices` | object | Effective requested retention. | When conversion options are attached. |
| `choices.history` | boolean | Keep history. | When conversion options are attached. |
| `choices.joints` | boolean | Keep joints. | When conversion options are attached. |
| `choices.part_positions` | string | Placement policy. | When conversion options are attached. |
| `choices.preset` | string | Selected preset. | When conversion options are attached. |
| `choices.sketches` | boolean | Keep sketches. | When conversion options are attached. |
| `choices.stored_placements` | boolean | Compatibility flag for first-placed policy. | When conversion options are attached. |
| `commit` | string | Short build commit, or unknown. | Always in a successful report. |
| `completeness` | object | Assembly placement accounting. | When assembly completeness is recorded. |
| `completeness.left_out` | array of objects | Omitted placement groups. | When completeness is recorded. |
| `completeness.left_out[]` | object | One omitted group. | For each omitted group. |
| `completeness.left_out[].count` | unsigned integer | Omitted placement count. | For each omitted group. |
| `completeness.left_out[].file` | string or null | Referenced file. | For each omitted group. |
| `completeness.left_out[].reason` | string | Reason omitted. | For each omitted group. |
| `completeness.left_out[].stage` | string | Stage of omission. | For each omitted group. |
| `completeness.placed` | unsigned integer | Placements with geometry. | When assembly completeness is recorded. |
| `completeness.placed_empty` | unsigned integer | Empty leaf placements. | When assembly completeness is recorded. |
| `completeness.placements` | unsigned integer | Total recorded placements. | When assembly completeness is recorded. |
| `completeness.unplaced` | object | Map from part names to unsigned unproven-position counts. | When assembly completeness is recorded. |
| `estimate` | object or null | Pre-read RAM and time estimate. Integers: peak_bytes, seconds. Numbers: seconds_exact, band. Nullable numbers: memory_band, time_band. Boolean: history_memory_uncertain. See estimate details above. | When conversion options are attached; null if unavailable. |
| `history` | object | History mapping outcome. | When an outcome is recorded. |
| `history.features` | array of objects | One outcome per source feature. | When history is reported. |
| `history.features[]` | object | Source feature mapping outcome. | For each source feature. |
| `history.features[].category` | string | Classified refusal category. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].body_unchecked` | boolean | True when the position and shape of the body it leaves could not be confirmed against the original. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].final_body` | boolean | True for a base holding final geometry. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].inferred` | object | Selection inferred rather than read. | When selection was inferred. |
| `history.features[].inferred.candidates` | unsigned integer | Candidates tested. | When selection was inferred. |
| `history.features[].inferred.deviation_mm` | number or null | Largest measured surface deviation in millimeters. | When selection was inferred. |
| `history.features[].inferred.matches` | unsigned integer | Candidates matching the source. | When selection was inferred. |
| `history.features[].inferred.measured_against` | string | original_shape or stored_bodies. | When selection was inferred. |
| `history.features[].inferred.selection` | string | profile_region, edges, or shell_direction. | When selection was inferred. |
| `history.features[].kind` | string | Neutral feature kind. | Always per feature. |
| `history.features[].name` | string or null | Source feature name. | Always per feature. |
| `history.features[].ordinal` | unsigned integer or null | Source timeline ordinal. | Always per feature. |
| `history.features[].output_ids` | array of unsigned integers | IDs in the written design. | Always per feature. |
| `history.features[].output_match` | string | emitted, no_output, or not_written. | Always per feature. |
| `history.features[].profile_unverified` | boolean | True when the profile has not been checked. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].reapplied` | boolean | True when reapplied to an existing result. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].reason` | string or null | Explanation, including empty-sketch notes on mapped features. | Always per feature. |
| `history.features[].reason_raw` | string | Original replay refusal. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].selected_face_ids` | array of strings | Unresolved source face IDs. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].source` | string | solidcraft for a classified replay refusal. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].source_id` | string | Source feature ID. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].stated` | object | What the source states about a feature with an operand that was not read. | When such a feature is blocked. |
| `history.features[].stated.kind` | string | The operation, such as fillet, extrude, or pattern. | With `stated`. |
| `history.features[].stated.truncated` | boolean | True when some values were left out, because there are more than 256 or one is very long. | Only when true. |
| `history.features[].stated.values` | object | Each stated value by its place in the operation, such as `sets.0.section.size.radius`: lengths in millimeters, angles in radians, flags, words, or a list of picked IDs. `unread` marks an operand that was not read. | With `stated`. |
| `history.features[].status` | string | mapped, not_needed, left_out, blocked, or frozen. | Always per feature. |
| `history.features[].upstream` | string or null | Upstream refusal owner. | Only when the corresponding evidence, true flag, or classified refusal is available. |
| `history.features[].variant` | string or null | Feature form description. | Always per feature. |
| `history.mapped` | unsigned integer | History mapped count; see count definitions below. | When history is reported. |
| `history.needing` | unsigned integer | History needing count; see count definitions below. | When history is reported. |
| `history.parts` | array of objects | Per-part history outcomes. | When assembly parts have history outcomes. |
| `history.parts[]` | object | One part history outcome. | For each reported part. |
| `history.parts[].mapped` | unsigned integer | History mapped count; see count definitions below. | When history is reported. |
| `history.parts[].name` | string | Part name. | For each reported part. |
| `history.parts[].needing` | unsigned integer | History needing count; see count definitions below. | When history is reported. |
| `history.parts[].reapplied` | unsigned integer | History reapplied count; see count definitions below. | When history is reported. |
| `history.parts[].reason` | string or null | Part reason. | For each reported part. |
| `history.parts[].rebuilt` | unsigned integer | History rebuilt count; see count definitions below. | When history is reported. |
| `history.parts[].status` | string | Part status. | For each reported part. |
| `history.parts[].total` | unsigned integer | History total count; see count definitions below. | When history is reported. |
| `history.parts[].unchecked` | unsigned integer | Rebuilt features not confirmed against the original. | When history is reported. |
| `history.reapplied` | unsigned integer | History reapplied count; see count definitions below. | When history is reported. |
| `history.rebuilt` | unsigned integer | History rebuilt count; see count definitions below. | When history is reported. |
| `history.rest_imported_from` | string | First feature not converted; later geometry is imported. | For partial history with a blocked feature. |
| `history.total` | unsigned integer | History total count; see count definitions below. | When history is reported. |
| `history.unchecked` | unsigned integer | Rebuilt features not confirmed against the original. | When history is reported. |
| `history_check_skipped` | object | Memory refusal of history checking. | When history checking is skipped for memory. |
| `history_check_skipped.available_bytes` | unsigned integer | Available memory. | When history checking is skipped for memory. |
| `history_check_skipped.needed_bytes` | unsigned integer | Estimated required memory. | When history checking is skipped for memory. |
| `history_check_skipped.reason` | string | Plain explanation and next step. | When history checking is skipped for memory. |
| `input` | object | Source file identity. | Always. |
| `input.extension` | string or null | Actual suffix without a dot. | Always. |
| `input.format` | string or null | Format identifier. | Always. |
| `input.format_name` | string or null | Human-readable format name. | Always. |
| `input.path` | string | Local input path. | Always. |
| `input.program` | string or null | Program or format family. | Always. |
| `input.words` | string or null | Reader capability text. | Always. |
| `joints` | object | Map from joint kind to unsigned count. | When any joints are recorded. |
| `kicad_install_found` | boolean | Whether a KiCad installation was found. | When supplied by the electronics module. |
| `kicad_version_used` | string | KiCad version used, bounded to 128 bytes. | When supplied by the electronics module; board_variant omitted for base design. |
| `losses` | array of objects | All losses, including hidden informational notes. | Always in a successful report. |
| `losses[]` | object | One conversion loss. | For each loss. |
| `losses[].code` | string or null | Stable loss code when assigned. | For every loss. |
| `losses[].level` | string | Info, Degraded, or Dropped. | For every loss. |
| `losses[].message` | string | Full explanation. | For every loss. |
| `losses[].shown_by_default` | boolean | Whether default views show the note. | For every loss. |
| `losses[].stage` | string | Stage of loss. | For every loss. |
| `losses[].subject` | string | Affected feature or component. | For every loss. |
| `losses[].summary` | string | Plain display summary. | For every loss. |
| `losses[].upstream` | string or null | Upstream owner. | For every loss. |
| `edge_gaps` | object | Bodies whose edges lie off their faces in the written design; see [Edges off their faces](#edges-off-their-faces). | When a gap is 0.01 mm or more. |
| `edge_gaps.bodies` | array of objects | One entry per body name, largest distance first. | With `edge_gaps`. |
| `edge_gaps.bodies[]` | object | One body with such edges. | For each affected body. |
| `edge_gaps.bodies[].edges` | unsigned integer | Edges that lie off their faces. | For each affected body. |
| `edge_gaps.bodies[].largest_mm` | number | The largest distance, in millimeters, as SolidCraft measured it. | For each affected body. |
| `edge_gaps.bodies[].message` | string | The sentence about this body. | For each affected body. |
| `edge_gaps.bodies[].name` | string | The body's name. | For each affected body. |
| `edge_gaps.bodies[].partial` | boolean | Whether this gap makes the result partial. | For each affected body. |
| `edge_gaps.message` | string | The sentences for the bodies that need a look. | When a gap makes the result partial. |
| `missing_geometry` | object | Faces or bodies of the source that the written design lacks, and solids with another volume than in the source; see [Missing geometry](#missing-geometry). | When the result lacks source geometry or a volume differs. |
| `missing_geometry.message` | string | What is missing, in words. | With `missing_geometry`. |
| `missing_geometry.parts` | array of objects | What is missing from each part. | With `missing_geometry`. |
| `missing_geometry.parts[]` | object | One part with missing geometry. | For each affected part. |
| `missing_geometry.parts[].bodies` | unsigned integer | Source body count. | For each affected part. |
| `missing_geometry.parts[].bodies_missing` | unsigned integer | Source bodies absent from the result. | For each affected part. |
| `missing_geometry.parts[].checked` | boolean | Whether SolidCraft opened the result. | For each affected part. |
| `missing_geometry.parts[].edges_unread` | unsigned integer | Edges whose curves could not be read. | For each affected part. |
| `missing_geometry.parts[].faces` | unsigned integer | Source face count. | For each affected part. |
| `missing_geometry.parts[].faces_missing` | unsigned integer | Source faces absent from the result, including unread faces. | For each affected part. |
| `missing_geometry.parts[].message` | string | What is missing from this part. | For each affected part. |
| `missing_geometry.parts[].missing_bodies` | array of objects | Missing bodies that SolidCraft named; empty when it named none clearly. At most `bodies_missing`. | For each affected part. |
| `missing_geometry.parts[].missing_bodies[]` | object | One missing body. | For each named body. |
| `missing_geometry.parts[].missing_bodies[].name` | string | The body's name. | For each named body. |
| `missing_geometry.parts[].missing_bodies[].reason` | string or null | `faces_do_not_fit` or `solid_not_closed`; null when SolidCraft gives no reason of these. | For each named body. |
| `missing_geometry.parts[].name` | string | Part or body name. | For each affected part. |
| `missing_geometry.parts[].open_solids` | unsigned integer | Source solids that open as surfaces. | For each affected part. |
| `missing_geometry.parts[].preview_area_mm2` | number or null | Area of the file's own preview, when it is clearly more than the result's. | For each affected part. |
| `missing_geometry.parts[].preview_size_mm` | array or null | X, Y, and Z size of the file's own preview, when it is clearly larger than the result. | For each affected part. |
| `missing_geometry.parts[].solids` | unsigned integer | Source solid count. | For each affected part. |
| `missing_geometry.parts[].solids_without_volume` | unsigned integer | Closed source solids without a measurable volume in the result. | For each affected part. |
| `missing_geometry.parts[].stated_area_mm2` | number or null | Area the file states for the part, when it agrees with the preview. | For each affected part. |
| `missing_geometry.parts[].written_area_mm2` | number or null | Area of the result, with `preview_area_mm2`. | For each affected part. |
| `missing_geometry.parts[].written_size_mm` | array or null | X, Y, and Z size of the result, with `preview_size_mm`. | For each affected part. |
| `missing_geometry.parts[].volume_differences` | array of objects | Solids whose volume differs from the source's; empty when none does. | For each affected part. |
| `missing_geometry.parts[].volume_differences[]` | object | One solid with another volume. | For each solid whose volume differs. |
| `missing_geometry.parts[].volume_differences[].body` | string or null | The solid's name in the source. | For each solid whose volume differs. |
| `missing_geometry.parts[].volume_differences[].source` | string | Where the source's volume comes from: `stated_volume` or `display_mesh`. | For each solid whose volume differs. |
| `missing_geometry.parts[].volume_differences[].source_mm3` | number | Its volume by the source, in mm³. | For each solid whose volume differs. |
| `missing_geometry.parts[].volume_differences[].written_mm3` | number | Its volume in the written design, in mm³. | For each solid whose volume differs. |
| `missing_linked_components` | object | References absent from input. | When missing links are recorded. |
| `missing_linked_components.count` | unsigned integer | Missing component count. | When missing links are recorded. |
| `missing_linked_components.design_count` | unsigned integer | Distinct missing designs. | When missing links are recorded. |
| `missing_linked_components.designs` | array | Missing designs with copy counts, at most ten. | When missing links are recorded. |
| `missing_linked_components.designs[]` | object | One missing design. | When missing links are recorded. |
| `missing_linked_components.designs[].copies` | unsigned integer | Placements of that design. | When missing links are recorded. |
| `missing_linked_components.designs[].name` | string | Design name. | When missing links are recorded. |
| `missing_linked_components.message` | string | Explanation and next step. | When missing links are recorded. |
| `missing_linked_components.names` | array of strings | Missing component names. | When missing links are recorded. |
| `mode` | string | history, partial_history, or import. | When an outcome is recorded. |
| `names` | array of strings | Sorted source names seen during conversion. | When names were recorded. |
| `note` | string | Result explanation that is neither an error nor a loss. | When the writer supplies a result note. |
| `ok` | boolean | Whether the design was written without unplaced parts. | Always in a successful report. |
| `os` | string | Build operating system. | Always in a successful report. |
| `output` | object | Written design. | When output is written. |
| `output.format` | string | Output container format. | When output is written. |
| `output.path` | string | Local output path. | When output is written. |
| `part_positions` | object | Source occurrence placement accounting. | When placement accounting runs. |
| `part_positions.assumed` | array of objects | Unconfirmed part positions, each with string part and reason (identity, later_pose_unused, or only_stored_pose). | When placement accounting runs; may be empty. |
| `part_positions.bound_displayed` | unsigned integer | bound displayed occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.current` | unsigned integer | current occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.derived_holders` | unsigned integer | derived holders occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.displayed` | unsigned integer | displayed occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.fallbacks` | object | Overlapping fallback reason counts. | When placement accounting runs. |
| `part_positions.fallbacks.ambiguous` | unsigned integer | ambiguous fallback count. | When placement accounting runs. |
| `part_positions.fallbacks.bounds` | unsigned integer | bounds fallback count. | When placement accounting runs. |
| `part_positions.fallbacks.instances` | unsigned integer | instances fallback count. | When placement accounting runs. |
| `part_positions.fallbacks.joints` | unsigned integer | joints fallback count. | When placement accounting runs. |
| `part_positions.fallbacks.no_current_pose` | unsigned integer | no current pose fallback count. | When placement accounting runs. |
| `part_positions.fallbacks.unsupported` | unsigned integer | unsupported fallback count. | When placement accounting runs. |
| `part_positions.first_placed` | unsigned integer | first placed occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.holder_conflicts` | unsigned integer | holder conflicts occurrence count; see placement rules above. | When placement accounting runs. |
| `part_positions.mode` | string | Placement policy. | When placement accounting runs. |
| `part_positions.total` | unsigned integer | total occurrence count; see placement rules above. | When placement accounting runs. |
| `schema` | string | Schema identifier: dutchman.convert/1. | Always in a successful report. |
| `solidcraft` | object | Target and evaluator identity. | For SolidCraft output; discovery search and target_reason are described above. |
| `solidcraft.found` | string or null | Discovered CLI release; null when unavailable. | For SolidCraft output; discovery search and target_reason are described above. |
| `solidcraft.known_newest` | string | Newest known minor. | For SolidCraft output; discovery search and target_reason are described above. |
| `solidcraft.status` | string | Compatibility status described above. | For SolidCraft output; discovery search and target_reason are described above. |
| `solidcraft.target` | string | Selected target minor. | For SolidCraft output; discovery search and target_reason are described above. |
| `solidcraft_target` | string or null | Selected target release; null before selection. | Always in a successful report. |
| `source_errors` | object | Errors saved by FreeCAD. | When saved source errors are available. |
| `source_errors.count` | unsigned integer | Total source errors. | When saved source errors are available. |
| `source_errors.features` | array of objects | Bounded source error entries. | When source errors are available. |
| `source_errors.features[]` | object | One saved source error. | For each source error. |
| `source_errors.features[].error` | string or null | Internal name, display label, or saved error message, respectively. | For each source error. |
| `source_errors.features[].label` | string | Internal name, display label, or saved error message, respectively. | For each source error. |
| `source_errors.features[].name` | string | Internal name, display label, or saved error message, respectively. | For each source error. |
| `source_errors.message` | string | Plain source-error summary. | When saved source errors are available. |
| `source_errors.program` | string | FreeCAD. | When saved source errors are available. |
| `source_version` | string | Saving program version, not the converter version. | When recorded in the input. |
| `threads` | object | Part-worker limits. | When a part-worker stage runs. |
| `threads.requested` | integer | Requested limit; zero means automatic. | When a part-worker stage runs. |
| `threads.used` | integer | Largest bounded worker limit selected. | When a part-worker stage runs. |
| `up_axis` | object | Source orientation and applied policy. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.applied` | string | stood_up or kept_axes. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.disagreement` | string | Assembly axis disagreement. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.found` | string | Source axis, or unknown. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.mode` | string | Requested orientation policy. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.origin` | string | Evidence source. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.reason` | string | Why the axis is unknown. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `up_axis.summary` | string | Plain orientation explanation. | When orientation is worth stating; reason and disagreement only when known; mode, applied, and summary after writer orientation. |
| `verification` | object | Overall check result. | When an outcome or incomplete placement is recorded. |
| `verification.reason` | string or null | Explanation of the status. | When an outcome or incomplete placement is recorded. |
| `verification.status` | string | Verification status described below. | When an outcome or incomplete placement is recorded. |
| `verification_checks` | array of objects | Detailed verification checks; see Source comparison evidence below. | When the writer supplies these measurements. |
| `verification_tolerances` | object | Detailed verification tolerances; see Source comparison evidence below. | When the writer supplies these measurements. |
| `verify` | boolean | Whether SolidCraft checking was requested. | When conversion options are attached. |
| `version` | string | Dutchman build version. | Always in a successful report. |
<!-- conversion-fields:end -->

### Counts-only anonymous report: `dutchman.report-counts/1`

`convert` and `convert-all` accept `--report-counts --report-anon FILE`.
MCP `convert_all` accepts `report_counts: true` with `report_anon` as its destination.
Both write locally on explicit request. Review the file before sharing; choosing this
profile does not authorize sending it. Existing confirmation requirements still apply.
The profile cannot be combined with a report salt or private key. The ordinary report
remains the default. The local MCP result reports `report_anon: {path, profile: "counts"}`
without a salt; that local destination path is outside the shareable payload. The browser plugin has no anonymous-report entry point.

This is an allow-list schema, built directly from conversion reports. Its serializable
Rust types have private fields containing only enums, booleans, integer counters, numeric
version components, and collections of those types. There are no source strings, arbitrary
JSON values or user-defined map keys. Unknown input words become `unknown`; no scrubbing
or substring replacement is involved. Names, paths, messages, IDs, dimensions, geometry,
source version strings and exact durations have no representation. Counts and version
components are unsigned 64-bit integers.

| Field | Meaning |
|---|---|
| `schema` | The single fixed word `dutchman.report-counts/1`. |
| `converter_version` | Three built-in numeric release components: major, minor, patch. No environment or source text. |
| `files` | Aggregate rows with `source_format`, `source_version_band`, `document`, `verification`, `timing`, `converted` (boolean), and `count`. Identical rows are combined; there is no per-file identifier. |
| `features_by_kind` | Total recorded timeline features by fixed kind. Sum of each kind's outcome counts. Empty when the converter records no feature outcomes, including geometry-only conversion. |
| `features` | Aggregate rows with fixed `kind`, `outcome`, `reason`, and integer `count`. No feature names, ordinals, variants, selections, or output IDs. |

`source_format` uses the fixed input format identifiers defined above, plus `unknown`.
`source_version_band` comes from the convert report's `source_version`, and only for
Inventor files: `inventor_2016` through `inventor_2027` for the release year,
`inventor_older` below 2016 and `inventor_newer` for the few versions after 2027 (file
versions 32 to 40). A file version above 40 is treated as a damaged record, not a release. An
assembly's band is the `.iam` file's own saving version, not its parts'. Every other format, and any
Inventor file whose version is absent or is not three plain numbers, is `unknown`. It never
guesses a version from a name or error message. `document` is `part`,
`assembly`, or `unknown` when the format is not recognized, based on the recorded assembly or the fixed source-format category.
`verification` is `verified`, `partial`, `differs`, `unverified`, `flattened`,
`not_applicable`, or `unknown`.

`timing` is `unknown` when absent, `under_second` for less than one second, `seconds` for
less than one minute, `minutes` for less than one hour, or `over_hour` for an hour or more.
These are display bands, not resource estimates.

Feature `kind` accepts only the neutral operation words enumerated in
[`counts.rs`](../crates/dutchman/src/counts.rs) and `unknown`. An exhaustive compile-time test requires a category for every operation enum
variant. Outcome and reason pairs are:

| Source outcome | `outcome` | `reason` |
|---|---|---|
| Mapped | `mapped` | `none` |
| Mapped with an inferred selection | `changed` | `inferred` |
| Mapped by reapplying to a final body | `changed` | `reapplied` |
| No target feature needed | `mapped` | `not_needed` |
| Left out | `dropped` | `left_out` |
| Blocked with a replay category | `stopped` | `replay` |
| Other blocked feature | `stopped` | `mapping_limit` |
| Kept as a frozen shape | `changed` | `mapping_limit` |
| Unrecognized or absent status | `unknown` | `unknown` |

Reasons are broad categories of recorded outcomes. Free-form explanations and replay
category text are never copied. Counts describe recorded outcomes, not an independent
inventory of a file that could not be decoded. Enum coverage tests intentionally fail
compilation when an operation, outcome, verification status, or reason enum grows without
an explicit category decision. Fixture goldens and hostile-field tests guard the payload.

### Stages

Every loss, and every failure's `error`, says where in the conversion it arose, so a report of
it reaches the code that can fix it:

| `stage` | Where | `upstream` |
|---|---|---|
| `input` | The file itself, or how it was asked for: missing, too large, the wrong kind, an assembly's parts not beside it. | `null` |
| `decode` | cadmpeg reading the file's bytes: a record or stream it could not decode. | `cadmpeg` |
| `project` | cadmpeg turning what it read into its neutral model: something read but not carried into it (unresolved, unprojected, kept native). | `cadmpeg` |
| `map` | Dutchman mapping the neutral model onto SolidCraft's: a feature, sketch, parameter, or joint it does not carry. | `null` |
| `write` | Writing the design: Dutchman's writer, and cadmpeg's STEP restatement within it (a loss with a `step/…` code). | `cadmpeg` for a `step/…` loss, else `null` |
| `solidcraft` | SolidCraft opening or checking the written design. | `solidcraft` |

`upstream` names the project whose code it arose in when that is not Dutchman's. Report it on
Dutchman all the same: Dutchman's maintainers take it upstream.

A final SolidCraft opening check can add uncoded `geometry` losses with `stage: "solidcraft"`
and `upstream: "solidcraft"` even when the timeline has no errors. Warnings saying geometry
was not imported or left out have level `Dropped`; a solid imported as surfaces has level
`Degraded`. The message includes the feature name and SolidCraft warning. These losses
do not rewrite the output or change the meaning of the history verification status.

A cadmpeg loss is at `decode` when its code says the bytes could not be read (`…-undecoded`,
`…-unparsed`, `…-untyped`, framing, a missing or unreadable stream, `…not-transferred`), else
at `project`.

### Source comparison evidence

`verification_checks` is an additive array in conversion reports. Each entry names `part`
and `comparison` (`final_history_against_source_geometry`). Entries describe the attempted
final history, including a rejected replay when conversion retained original geometry instead.
They are preserved when part reports are merged. An absent array means this comparison was
not attempted; it must never be interpreted as a pass.

`geometry.body_count` records source and written counts. `geometry.bodies` pairs bodies by
box position, then volume, retaining zero-based `source_index` and `written_index`.
Indices refer to the comparison's source and replay body lists, rather than native topology ids.
For a single source body whose disconnected regions import separately but replay together,
the source comparison list contains one combined body at index zero. Its volume and area
are sums, its box encloses all regions, its centroid is volume-weighted when available,
and its closure is true only when all regions report closed. Kernel counts are summed.
All imported regions must be present before combining; single-region and multiple-source-body
comparisons keep their existing pairing.
Each body's `checks` contains `volume`, `surface_area`, `bounding_box`, `centroid`, `faces`,
`edges`, `shells`, `merged_faces`, `merged_edges`, `analytic_faces`, `closed_shell`, and `manifold`. Geometric,
merged face, closure, and parameter checks use `status`: `pass`, `fail`, or `not_checked`. Kernel face, edge, and shell counts are
informational: `info` when equal, `differs` when unequal, or `not_checked` when unavailable.
Raw count differences never reject a history. `merged_faces` compares SolidCraft's
top-level evaluated `faces` counts, with `pass`, `fail`, or `not_checked` when either
count is unavailable. These counts merge adjacent pieces of one surface and periodic
seams. Available face counts must match per paired analytic body. `merged_edges`
records top-level `edges` counts as informational: `info` when equal, `differs` when
unequal, or `not_checked` when unavailable. Mirror and full-turn revolve operations
can split edge chains differently across SolidCraft releases without changing the shape. If either body has `other`
or `mesh` surface kinds, merged totals are `not_checked`: separate free-form surface
records can split equivalent geometry differently.

For a single body with disconnected regions, merged topology counts and surface-kind
counts are summed across regions only when every region supplies them. Missing,
malformed or overflowing counts remain absent and the corresponding check is
`not_checked`.

`analytic_faces` compares the merged `face_types` counts for `plane`, `cylinder`, `cone`, and `sphere`, recording source and
written count objects and `pass`, `fail`, or `not_checked`. Absent kinds in an available
map count as zero; absent maps or a mesh body are `not_checked`. When the source has free-form (`other`) faces, its explicit analytic counts are
minimums: replay may recognize B-spline surfaces as analytic, but may not lose
explicit analytic source faces. Otherwise the counts must match exactly. Thus a
body with free-form faces still cannot lose explicit cylindrical hole faces silently. A mismatch rejects
the final replay and retains the imported final shape, even when volume and area pass.
Available counts retain `source` and `written`
integers. When the rebuilt design splits faces, SolidCraft keeps the pieces of a split face
apart in these merged counts but can join them on the imported original. Both checks then pass
when the raw face, edge, and shell counts are equal, no surface kind lost a face, and the
replay's extra faces are pieces the original has too; `split_face_pieces` gives their number,
and `note` says that the position of the split line on the face is not compared.
Failures retain compared evidence. Continuous measurements also
record absolute `difference` and inclusive `tolerance`.
Unavailable checks carry `reason`.
An unmatched source body has `written_index: null`, `status: not_checked`, a reason and
unavailable per-body checks; body count still fails. If evaluation cannot complete,
`geometry.checks` lists unavailable checks with reasons. An entry with no evaluator also
has `status: not_checked` and `reason`, with an empty `parameters` array.

Volume, area, and box checks use the existing measured replay tolerances above.
The box difference is the larger of the distance between box centers and the largest
absolute difference of a minimum or maximum coordinate, preserving both existing criteria. Centroid
compares the actual center of mass in source coordinates with the existing position allowance;
a box center is never substituted. Raw kernel face, edge, and shell counts are informational;
merged face counts are required to match for analytic bodies when available;
analytic surface-kind counts are compared for bodies with free-form faces too.
The existing descriptive `replay.face_count` and `replay.center` tolerance fields (older reports spell the second `replay.centre`; both spellings are still accepted when reading) describe
the base geometry comparator retained for inference; `source_comparison` describes these
additional final history checks.
Raw counts describe the evaluated representation: splitting or merging equivalent faces
can change them without changing the shape. Merged face counts avoid periodic seam differences; merged edges remain informational;
matching counts alone still do not establish surface equivalence. Closure must match the source, allowing sheets
that are open in both. Manifoldness is `not_checked` because the evaluator exposes no explicit
manifold result; closure and counts do not establish it.

`parameters` lists source parameter ids, mapped `name`, canonical `unit` (`mm`, `deg`,
empty for scalars, or null), declared replay `written_unit` (or null), and a `check`.
Both numeric values use the canonical `unit`, even when the declared replay unit differs.
Replay parameter lists above 100,000 rows are not checked and carry a limit reason.
Quantity kinds must match: lengths, angles, and scalars cannot substitute for one another;
an unavailable or unrecognized replay unit is `not_checked`. Values come directly
from the source model and the replay's evaluated named parameters, in millimeters, degrees,
or scalar units. Serialization roundoff allows 5e-12 times the larger of one and the source magnitude.
`verification_tolerances.source_comparison` records `parameter_relative` (5e-12),
`parameter_scale_floor` (1), `centroid_min_mm` (0.01),
`centroid_diagonal_relative` (2e-4), and explanatory `counts` and `manifold` fields. Evaluation errors and mismatched available
values fail; omitted or renamed parameters, absent source numeric values, and unavailable
replay values are `not_checked`. A parameter renamed by mapping is not checked, even when
its mapped name is present; a missing mapped name is also `not_checked`. Source expressions and written expressions are not used as proof of equality.
A failed check prevents an otherwise matching final history from being reported as verified.
Unavailable checks never strengthen the existing overall verification status.

## `dutchman.convert-all/1`

Results with unplaced parts or missing geometry count under `failed`, with `ok: false`, even when their
output was written. Their individual reports retain the partial verification and
completeness counts.

`dutchman convert-all --json --out-dir DIR <files and folders>…` converts every file named, and
every file Dutchman knows in the folders named (with their subfolders; symbolic links are not
followed), several at a time (`--jobs N`, default: the machine's cores, at most 8). Each
design goes to `DIR`, keeping the folder layout below each folder named. A file that fails
does not stop the others.

Files beyond the 10,000-file cap receive failure reports. Split larger batches into
separate folders of at most 10,000 files and run each folder separately.

```json
{"schema": "dutchman.convert-all/1", "ok": false, "converted": 1, "failed": 1, "skipped": 1,
 "skipped_by_extension": {"txt": 1}, "skipped_revisions": [], "resumed": 0,
 "results": [ {"schema": "dutchman.convert/1", "ok": true, "input": {"path": "part.f3d", "format": "fusion_archive"}, "output": {"path": "part.sc", "format": "solidcraft/23"}, "elapsed_ms": 412},
              {"schema": "dutchman.convert/1", "ok": false, "input": {"path": "empty.f3d", "format": "fusion_archive"}, "error": {"stage": "map", "message": "The design has no solids or surfaces to convert."}, "elapsed_ms": 96} ]}
```

When a batch output is renamed to avoid another planned output or an existing file,
its `output.requested_path` records the original planned path and `output.note`
explains the saved name. `output.path` is the actual destination. These optional
fields also appear in the per-file text summary. Planned names are reserved using
case-insensitive comparisons; later collisions get `-2`, `-3`, and so on, even
with `--replace`.

Report paths are preserved as supplied, rather than rebased to the batch input folder or
output folder. For ordinary local files and folders, `results[].input.path` includes the
input folder argument and its subfolders; `results[].output.path` includes `--out-dir`
and the mirrored subfolders. Absolute arguments produce absolute paths; relative
arguments produce paths relative to the process's working directory. Input and output
arguments can independently be absolute or relative. The text report on stdout and
`DIR/dutchman.log` use the same paths. Spaces and non-ASCII characters are preserved.
For example, from the working directory, input folder `batch café` and output folder
`sortie été` report `batch café/pièces détachées/unit cube.f3d` and
`sortie été/pièces détachées/unit cube.sc` (using the platform's path separators).

`results` holds one `dutchman.convert/1` report per file (inputs that are neither a file nor a
folder come first), in the order found, each with `elapsed_ms`, the time it took. `skipped`
counts older numbered saves and files in the folders searched that are not in a format Dutchman knows; unknown formats are not
converted and not reported one by one, and `skipped_by_extension` counts them by extension
(lower case; `none`, or `other` for one that is not 1–8 letters and digits). `resumed` counts
the files whose reports came from `--journal` rather than a new conversion. `ok` is `true` only
when no conversions failed, including when there was nothing to convert. The exit
code is then 0, else 1; skipped files do not count as failures.

When explicitly named files share an output name, the first keeps that name and
later inputs get `-2`, `-3`, and so on before the extension. For example,
`first/part.f3d second/part.f3d` produces `part.sc` and `part-2.sc` in the output
folder. This also applies to `a.step` and `a.STEP`, and with `--replace`.
Each JSON `results` entry maps `input.path` to the actual `output.path`.
Existing files can require an additional free-name suffix.

For numbered `.prt.N` saves found in a directory, only the highest numeric revision per
part in that folder is converted. `skipped_revisions` lists each older save as
`{"path": "bracket.prt.3", "newer": "bracket.prt.7"}` (full paths as supplied).
These skips count in `skipped`, separately from `skipped_by_extension`. Explicit file
arguments are converted as named. A numbered save strips exactly one revision suffix
before deriving its base output name (`bracket.sc`); existing outputs are kept.
These report additions retain `dutchman.convert-all/1`; existing fields keep their types.


On Windows, batch output names use a stable safe spelling: replace `: * ? " < > |`
and control characters with `_`. Remove trailing dots and spaces from the stem
and insert `_` after a reserved device name (`CON.sc` becomes `CON_.sc`, including
names such as `NUL`, `COM1`, and `LPT1`). An empty stem becomes `_`. Safe names keep their
spelling. Trailing dots, spaces, and reserved device names are escaped on every platform.
Collisions use the existing numbered-name policy. Each affected batch
conversion report records the original path in `output.requested_path` and explains
the change in `output.note`, alongside the actual `output.path`.

Each file converts in a process of its own. One that runs past `--timeout` or holds more than
`--max-memory` is stopped and fails alone, its `error.stage` the stage it had reached; so does
one that crashes the converter. `--report-anon FILE` also writes the anonymous report,
[`dutchman.report-anon/1`](report-anon.md).

## `dutchman.formats/1`

`dutchman formats --json` lists the native formats Dutchman knows:

```json
{"schema": "dutchman.formats/1", "ok": true, "formats": [
  {"id": "fusion_archive", "name": "Fusion archive (.f3d)", "extension": "f3d",
   "extensions": ["f3d"], "words": "reads geometry", "level": "L5",
   "status": "converts", "converts": "geometry; feature history (…) when every feature maps; …"}
]}
```

`status` is `converts`, `coming` (in progress) or `not_supported`; `converts` says, for people,
what carries across.
`words` is `reads geometry`, `opens, no geometry yet`, `recognized, not read yet`, or
`open it in SolidCraft directly` (IGES).
`level` is cadmpeg's published headline in its format-support ladder (`L0`–`L9`),
or `null` when none is published. It supplements `words` and does not promise conversion
of a particular file. This additive field retains `dutchman.formats/1`.
`extensions` lists all accepted suffixes without dots (`prt.N` denotes a numbered save);
the existing `extension` remains the preferred suffix.
Dutchman attempts conversion when the format reads geometry and its codec is available in
this build. SolidWorks assemblies and unclassified `.prt` files are recognized
without readers. Reader status does not promise
that a particular file will convert or that every feature will map.
`--quiet` suppresses only the text volunteer invitation after a conversion run; JSON
reports contain neither that invitation nor status prose outside the report.
The invitation appears once for programs with `ok: false`, `verification.status: "flattened"` or `"partial"`,
or `history.mapped < history.total`, except IGES and circuit boards, and offers test-file recipes at
<https://dutchmancad.xyz/fixtures/> and private help in Discord.

## `dutchman.inspect/1`

The same fields as `convert` except `output` (with `completeness` for an assembly), plus
`geometry`, `conversion`, and for an assembly
`assembly: {"parts": <part files read>, "placements": <parts placed at the top level>}`:

```json
{
  "schema": "dutchman.inspect/1",
  "ok": true,
  "input": {"path": "part.f3d", "format": "fusion_archive", "format_name": "Fusion archive (.f3d)"},
  "geometry": {"bodies": 1, "faces": 6},
  "conversion": {"possible": true, "reason": null},
  "mode": "partial_history",
  "verification": {"status": "partial", "reason": "history stopped at feature \"Shell1\": shell waits on input face geometry (2 of 3 features rebuilt); the rest is the imported final shape; prefix unverified: inspect writes nothing"},
  "history": {"mapped": 2, "total": 3, "rebuilt": 2, "needing": 3, "reapplied": 0, "unchecked": 0, "features": [
    {"name": "Sketch1", "kind": "sketch", "status": "mapped", "reason": null},
    {"name": "Extrude1", "kind": "extrude", "status": "mapped", "reason": null},
    {"name": "Shell1", "kind": "shell", "status": "blocked", "reason": "shell waits on input face geometry"}
  ]},
  "losses": []
}
```

`conversion.possible` is `false` when converting the file would fail, with `reason` saying
why, for example a design whose only geometry is a sketch: "the model has no solids or surfaces
SolidCraft can import". `geometry` counts what was read, whether or not it can be written.

`inspect` writes nothing and runs no SolidCraft, so a history that would be written reports
`verification.status` `unverified`, or `partial` when mapping identifies a retained prefix
(the reason states that the prefix is unverified). Both reports look at every feature;
`blocked` includes operations after the first blocker, and `verification.reason` names the
first blocker.

Sketches that fail replay are retried without constraints and reported at `Degraded` level;
their mapped feature reason records that loss. If the solved geometry still cannot replay,
the sketch is left out and reported as `blocked`.

Signed horizontal and vertical sketch distances that map to positive magnitudes retain
their constraints and expression dependencies without a constraint-loss message. Report
fields and verification statuses are unchanged.

Sketch B-splines use the existing feature status and reason fields. Periodic and unclamped curves are
clamped by exact endpoint knot insertion. Clamped uniform curves (including equal-weight
rational curves) stay one spline; other spacing and repeated interior knots become exact
spline chains, up to 200 pieces. Constraints that cannot apply to a chain are reported as
Info with `a constraint on an exact spline chain is not carried`; the solved geometry
remains exact. A periodic curve with unequal weights is blocked with `weighted periodic
splines are not supported yet: SolidCraft control splines have no weights`. No report
fields or schema versions change.

Sketch constraint losses keep the existing report fields and schema. Their `message`
counts source constraints, for example `2 of 2 constraints not carried (angle difference:
solver scalar identities have no sketch entity binding, scalar equality: solver scalar
identities have no sketch entity binding); its geometry is exact`. Repeated reasons are
counted with `×N`. Each reason ends with the constraints it drops in square brackets, such
as `[#1, #4 "d3"]`: `#N` is the constraint's position among the sketch's constraint rows
(inactive ones included), followed by the source's name for it in double quotes when it
has one (its own name, or the name of the parameter a dimension drives). After eight
constraints the list ends with `and N more`. The Info note for a chain constraint names the
constraint too: `a constraint on an exact spline chain is not carried (#3: ...)`. Unsupported constraints are `Degraded` losses at `map`; they do not
change a mapped sketch's feature status. Inactive and disabled relations do not create a
loss. Relations in virtual sketch space are counted separately because SolidCraft has no
separate virtual solver space.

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
bodies) can keep editable history; their bodies must be named by earlier mapped features,
whether cadmpeg lists them alone or keeps a native reference for each one.
Shells and fixed-plane drafts keep editable history when their faces are faces of the
feature's own input topology. Faces known only on the final body, where the feature has
already removed or tilted them, are refused. Drafts need SolidCraft 0.46.1 or newer.
Replacing a source shape with its mirror is not supported yet: SolidCraft's mirror keeps
the original. Cosmetic threads lack a resolved standard and pitch in CADIR, so assigning
SolidCraft's ISO metric designation would invent thread data; these stop the editable prefix.

When a design falls back to imported geometry, a single Info loss with subject `sketches`
reports `kept N sketches for reference`, followed by `; M left out` when any sketches were
omitted. Only mapped sketches with resolved planes are retained, hidden after the import;
they do not change the body comparison or the report's `mode` and verification status.
`--import-only` leaves out history while retaining reference sketches when the preset
keeps sketches. Use `--no-sketches` as well, or `--preset fast`, for geometry alone.

Assembly timeline folders are reported as Info losses with subject `timeline folders`,
`code: null`, and message `"Name": N features grouped`, one per folder added. Assemblies
with multiple top-level designs group each design's features, including the root's own
features when present; joints remain outside folders, and feature order is unchanged.
Parts and assemblies with one top-level design have no folders and no such notes.

### FreeCAD macro output (experimental)

For `convert --to freecad` (MCP `to: "freecad"`), `output.format` is
`"freecad-macro/1"` and `output.path` ends in `.FCMacro`. The schema remains
`dutchman.convert/1`; no fields are removed or renamed. Batch results use the same per-file
report. A macro with at least one rebuilt part has `mode: "history"` and
`verification.status: "unverified"` unless headless verification was requested.
An entirely imported macro has `mode: "import"` and `verification.status:
"not_applicable"`. In a mixed assembly the `history.features` and losses identify the parts
kept as STEP. A partial history keeps prefix features and all mapped sketches as `mapped`,
with reference reasons; later body-building features are `blocked`. A `Degraded` loss says
`rebuilt N of M features; kept as reference`, counting sketches but excluding suppressed
features (`left_out`) and organizational features (`not_needed`). These macros also use
`mode: "history"` and `verification.status: "unverified"` unless headless verification was requested; the visible final result remains
STEP when it differs from the prefix. `import_only` blocks all mapped features and retains
no prefix. Runtime rebuild failures restore embedded geometry and warn inside FreeCAD. Headless
execution also records these failures in the conversion report. Scalar parameter values are retained; their expressions are stored as
inert text and are not evaluated by the macro.

Assembly losses use the existing `subject: "joints"`: `Degraded` names each joint option
or operand that cannot be written, and `Info` records inferred grounding and the need to
run the macro. Supported workbench joints retain frames, limits, and suppression. A failed
runtime solve removes the joints, restores stored placements, and warns in FreeCAD;
it cannot modify this conversion report. Joint reconstruction does not change how
`mode` or `verification.status` describe the part histories. `import_only` omits joints.

The CLI also accepts `--to fcstd`: `output.format` is `"freecad-document/1"` and the
output is a native `.FCStd` document. This runs FreeCAD and always measures the result.
`--to freecad --verify` measures without saving a native document. Both use the existing
`verification` object: `status: "verified"` when every part's solid count, volume, and bounds
match its source STEP, or the added status `"differs"`, with a `reason` naming the part
and differing measurement or runtime fallback. Runtime fallback reasons also appear as
`Degraded` losses with subject `FreeCAD rebuild`. Feature statuses continue to describe
mapping; a failed runtime rebuild is identified by verification and losses. Volumes use
SolidCraft's 1e-4 relative tolerance; bounds use the same tolerance relative to the largest
local span (minimum 1 mm). Parts without solids cannot be verified. Macro execution errors
use `"unverified"` and `"not checked: …"`; native execution errors fail the conversion.
The default timeout is 300 seconds, changed with `--freecad-timeout`. Output remains
experimental. These CLI additions do not change MCP's existing `to` choices.

For self-hosted browser conversions, [Dutchman Web](web.md#settings) documents the shared
zip budget, concurrent upload and saved-data limits, private data folder, and allowed browser
origins. Uploads may be refused with 403 (origin check) or 503 (capacity); the CLI and MCP
reports are unchanged.

For `dutchman-web --solidcraft`, converted SolidCraft files also have `output.open`, the
same-origin link to open the design in the configured web app. FreeCAD macros have no `open`
field. The link is built when the report is returned, from the current server settings; see
[Open in SolidCraft](web.md#open-in-solidcraft).

## `dutchman.contents/1`

`dutchman contents --json` and the MCP `contents` tool list what a file holds and what
Dutchman can map of each feature, without converting: nothing is written and SolidCraft is
not run.

```json
{
  "schema": "dutchman.contents/1",
  "ok": true,
  "input": {"path": "part.f3d", "format": "fusion_archive", "format_name": "Fusion archive (.f3d)", "program": "Fusion", "extension": "f3d", "words": "reads geometry"},
  "solidcraft_version": "0.43.0",
  "parts": [{"name": null, "bodies": 1, "features": 3, "parameters": 2, "history_reason": null}],
  "bodies": {"count": 1, "items": [
    {"part": null, "name": "Body1", "kind": "solid", "hidden": false}]},
  "features": {"count": 3,
    "verdicts": {"after_blocker": 0, "left_out": 0, "mapped": 2, "needs_solidcraft_check": 1, "not_needed": 0, "not_supported_yet": 0},
    "items": [
      {"part": null, "ordinal": 0, "kind": "sketch", "name": "Sketch1", "variant": null, "suppressed": false, "verdict": "mapped", "reason": null},
      {"part": null, "ordinal": 1, "kind": "extrude", "name": "Extrude1", "variant": null, "suppressed": false, "verdict": "mapped", "reason": null},
      {"part": null, "ordinal": 2, "kind": "fillet", "name": "Fillet1", "variant": null, "suppressed": false, "verdict": "needs_solidcraft_check", "reason": "its input edges are found on SolidCraft's replay of the history before it, while converting"}]},
  "parameters": {"count": 2, "items": [
    {"part": null, "name": "width", "value": 40.0, "unit": "mm", "expression": "40 mm", "feature": null},
    {"part": null, "name": "d1", "value": 20.0, "unit": "mm", "expression": "width / 2", "feature": "Extrude1"}]},
  "losses": []
}
```

| Field | Meaning |
|---|---|
| `schema` | Always `dutchman.contents/1`, including failure reports. |
| `ok` | `true` for a listing; `false` for a failure, which carries `error` as in the shared error report. |
| `input` | Source metadata: `path` is the supplied path, `format` is the format identifier, `format_name` is its display name, `program` is its program family, `extension` is the source suffix without a dot, and `words` is the short reading capability description. Unrecognized formats have `null` format, display name, program, and capability description. |
| `bodies.count`, `features.count`, `parameters.count` | Total number of rows in the corresponding `items` array across all listed parts. |
| `solidcraft_version` | The SolidCraft release the verdicts are for: the newest Dutchman knows at build time. An installed CLI is not discovered or launched. |
| `parts` | One row per part listed: `name` is the part file inside an assembly (the component's name for a part held in the assembly's own file), `null` for a single part; counts of its bodies, features, and parameters; `history_reason` says why none of its history maps, when none does (for example "the design carries no feature history"), else `null`. A part an assembly repeats is listed once. Assembly containers with their own features or parameters also have rows, labeled `assembly: /Root/Child[1]` (one-based child indices disambiguate names); their records use that label in `part`. Records already held in same-file child slices and aggregate container bodies are excluded to avoid double counting. |
| `bodies.items` | Each body: `part`, `name` (`null` when the source has none), `kind` (`solid`, `sheet`, `wire`, or `general` for mixed topology), and `hidden` when the source hides it. |
| `features.items` | The timeline in order: `part`, `ordinal` (the source's timeline number), `kind` (cadmpeg's operation name), `name`, `variant` (its form, as in `history.features` of `dutchman.convert/1`), `suppressed`, `verdict`, and `reason`. A feature with an operand that was not read also has `stated`, as in `history.features`. |
| `features.verdicts` | How many features have each verdict; every verdict word is present. |
| `parameters.items` | Design parameters first, then each feature's, in source order: `part`, `name`, `value` (a number, whole number, true/false, or text; `null` when the source stores none), `unit` (`mm` for a length, `deg` for an angle, else `null`), `expression` (as written in the source) and `feature` (the feature it belongs to, `null` for a design parameter). |
| `assembly` | For an assembly: `{"parts": <part files read>, "placements": <parts placed at the top level>}`. |
| `losses` | What reading the file lost, as in `dutchman.convert/1`. Mapping notes are left out; `inspect` reports them. |

Each feature's `verdict` is one of:

| Verdict | Means |
|---|---|
| `mapped` | It becomes SolidCraft features as it is. |
| `needs_solidcraft_check` | It maps, but converting keeps it only when SolidCraft confirms it. `reason` says what is checked: a fillet's or chamfer's input edges, found on SolidCraft's replay; a profile region inferred from the sketch selection; the whole of a sketch with several profiles; or a profile region the final check compares. Without a SolidCraft CLI, converting leaves these out. |
| `not_needed` | SolidCraft needs no feature for it (a default plane, a component insert); `reason` may say why. |
| `left_out` | Suppressed in the source, or it changes no geometry there; `reason` says which. |
| `not_supported_yet` | Dutchman can't map it yet; `reason` says why. |
| `after_blocker` | An earlier feature stops the editable history, so this one is not looked at and stays in the imported final shape. |

The verdicts are the history mapping's, the same as `inspect` and `convert` use, with each step
only SolidCraft can confirm named rather than run. Where a feature needs SolidCraft, `inspect`
reports `mapped` or `blocked` from what it can tell without running SolidCraft, and a blocked
one stops the features after it; `contents` names the check and goes on mapping the rest. A failure (an unreadable file, an unknown format) is the usual
`{"ok": false, "error": …}` report with this schema.

## Sync events: `dutchman.sync-event/1`

`dutchman sync DIR --json` streams newline-delimited JSON, one object per
checked link record, in path order. There is no enclosing array or final summary.
With `--watch`, subsequent checks emit events as sources change.

| Field | Meaning |
|---|---|
| `schema` | `"dutchman.sync-event/1"` |
| `event` | `"unchanged"`, `"updated"`, `"failed"`, `"source_missing"`, `"changed"`, or `"onshape"` |
| `path` | Design path relative to DIR, using platform path separators; an unreadable record is named by its record path instead |
| `elapsed_ms` | Unsigned milliseconds spent checking and, when needed, updating this design |
| `message` | Empty when no explanation is needed; otherwise the failure, missing-source, change, or Onshape refresh explanation |
| `report` | The `dutchman.convert/1` result when a conversion produced one; otherwise null |

`changed` means the source changed but automatic updating is off. Missing sources
leave the previous design and record in place. Paths and messages can contain private
local locations; these events are not anonymous reports.

## Watch events: `dutchman.watch-event/1`

`dutchman watch INBOX --out-dir DIR --json` streams newline-delimited JSON, one object
per completed attempt. There is no enclosing array or final batch report. Each object has:

| Field | Meaning |
|---|---|
| `schema` | `"dutchman.watch-event/1"` |
| `event` | `"converted"`, `"failed"` or `"skipped"` |
| `path` | Input path relative to the inbox, using platform path separators |
| `elapsed_ms` | Milliseconds spent converting and publishing this result |
| `message` | Empty on success; the error or skip reason otherwise |
| `report` | The `dutchman.convert/1` result, or null when the input changed during conversion |

For example:

```json
{"schema":"dutchman.watch-event/1","event":"skipped","path":"parts/cube.f3d","elapsed_ms":93,"message":"input changed during conversion","report":null}
```

An existing unrelated destination produces `skipped`; its nested report describes the
staged conversion, while `event` describes publication. Successful reports name the final
output path and are also saved as `<stem>.report.json`; failed reports are saved as
`<stem>.failed.json`, always under the output folder. Reports include `elapsed_ms`.
Ignored files, unsettled uploads, and previously recorded hashes emit no event.
The private `.dutchman-watch.json` state has schema `dutchman.watch-state/1`, an `inbox`
identity, `files` mapping relative paths to SHA-256 hashes to `{ "outcome": ... }`, and
`owned` mapping relative output paths to `{ "sha256": "...", "input": "..." }`.
The ownership input is relative to the inbox; numbered `.prt.N` saves share the base `.prt`
owner. Outputs belonging to another input are protected. It is not a conversion report.
Watcher events and state contain paths; keep them private like batch journals.

Unused construction helpers have `history.features[].status: "not_needed"` and an Info
loss `helper not converted: nothing uses it`. Helper Info notes remain present when another
feature or a replay mismatch flattens the history. A used datum whose placement is already
resolved in its dependent sketch, pattern, or datum also has status `not_needed`. Used helpers
that cannot be resolved keep status `blocked` and a specific `reason`. These statuses
measure mapping eligibility; `mode` and `verification` still determine whether history
was written and replayed successfully.

Partial history adds `mode: "partial_history"` and `verification.status: "partial"` within the
existing schema; existing values retain their meanings. `history.rebuilt` counts retained
source features marked `mapped`, and `history.mapped` those marked `mapped` or `not_needed`,
not mapping eligibility after the blocker.
Later body-building features have status `blocked` and a reason saying they follow the
blocker. Resolved later sketches can still be `mapped`. Counts exclude suppressed features.
Orphan sketches without source feature rows are retained but do not increase source feature
counts. An assembly with partial component history also reports `partial_history` / `partial`;
the reason identifies each affected part. Hidden bodies are included in SolidCraft's numeric
evaluation, so evaluating the whole saved design is not a visible-body comparison.

Assembly visibility reports count source-hidden placements separately from retained
editable history. An Info `visibility` note, `N editable-history component placements
are placed hidden`, counts the latter across repeated and nested placements. Both use
the same bounded hidden-occurrence paths; a Degraded note reports paths left shown
past the 4096-path limit.

Assembly placement validation uses the existing `losses` and `completeness` fields.
No placement-specific schema fields are added. An Info loss with subject `placements`
says `N occurrences placed by a reflection were written with a mirrored copy of their
component`; the count covers occurrence records in the written component definitions.
Mirrored definitions share reflected geometry and keep imported geometry only; a Degraded
`history` loss explains discarded history, and a Dropped `joints` loss explains joints
touching mirrored components. Non-finite, scaled, or sheared placements outside the 1e-6
orthogonality/determinant tolerance produce Dropped `placements` losses with a zero-based
occurrence index local to the containing assembly, name, and kind. They are excluded from
`completeness.placed` and counted in `completeness.left_out` at stage `write`. Tiny numeric
drift is re-orthonormalized before writing.

### Drawings (additive to `dutchman.convert/1`)

A file that holds a drawing adds a `drawing` section (schema `dutchman.drawing/1`) to its
report: a FreeCAD file with TechDraw pages (beside the model's report), a Fusion `.f3z`
that holds `.f2d` drawings, and every drawing file on its own (`.idw`, `.slddrw`, `.f2d`,
`.dft`, `.dwg`, `.dxf`). A drawing file whose sheets cannot be read is a failed conversion
(`ok: false`, `error.kind: "not_supported_yet"`) that still carries the section, so it
is saved as `<name>.failed.json` and never skipped.

| Field | Meaning |
|---|---|
| `format` | `freecad-techdraw`, `inventor-idw`, `autocad-dwg`, `solidworks-slddrw`, `fusion-f2d`, `solid-edge-dft`, or `onshape-export` (a `.dxf`). |
| `status` | `converted` (everything read was written), `partial` (something was written, the losses say what was not), `not_decoded` (the format is accepted but its contents are not decoded yet; nothing written), `failed` (the drawing could not be written). |
| `sheets`, `dimensions`, `annotations` | `{read, written}`. |
| `views` | `{read, written, by_kind}`; `by_kind` counts the views read as `base`, `projected`, `section`, `detail`, `other`. |
| `model` | `{source, converted}`: the model file the drawing belongs to, when there is one, and whether it was converted. |
| `first_stop` | `{code, item, message}` of the first thing dropped, or `null`. |
| `losses` | `[{level, code, item, message}]`, in the same words as model losses. |
| `output` | The SolidCraft design that holds the drawing, or `null`. |

Reason codes: `drawing.format.not_decoded`, `drawing.format.content_mismatch`,
`drawing.format.unreadable`, `drawing.sheet.unreadable`, `drawing.sheet.size_assumed`,
`drawing.view.unsupported_kind`, `drawing.view.model_missing`, `drawing.view.no_direction`,
`drawing.view.scale_fitted`, `drawing.view.rotation_dropped`, `drawing.view.up_assumed`,
`drawing.view.source_whole_model`, `drawing.dimension.unsupported`,
`drawing.annotation.unsupported`, `drawing.template.not_carried`, `drawing.write.unavailable`,
`drawing.write.refused`, `drawing.write.no_design`, `drawing.limit`,
`drawing.view.written_as_base` (Info: a projection group's view is written as a view of its
own, not projected from its group's front view), `drawing.note.not_written` (a free text
note's text or place was not read, it has no text, or it is too long),
`drawing.note.rotation_dropped` (Degraded: a rotated note is written level),
`drawing.view.perspective_dropped` (Degraded: a perspective view is drawn orthographic from
the same direction),
`drawing.note.style_not_carried` (Info, once per drawing: notes use SolidCraft's drawing font
and a capital height of 0.7 of the source text size). A `message` is one
line with no path and no sheet or view name; names go in `item`.

For FreeCAD TechDraw to SolidCraft, `drawing.dimension.unsupported` and
`drawing.annotation.unsupported` losses identify each omitted source object in `item`,
rather than combining all dimensions or annotations into a count-only loss. Dimension messages
distinguish missing or ambiguous semantic records, absent model references, and source
references whose SolidCraft geometry-name mapping is not supported yet. Counts retain their
existing meaning; no associative dimensions are reported as written. `annotations.written`
counts the notes in the saved drawing: free text annotations are written as notes, and rich
text annotations, balloons, symbols, images, and leaders are not written yet.

`views.by_kind.other` and `model.source` are present for every report; for the formats
that are not decoded, every count is 0 and `model.source` is `null`. `views.read` counts
what the file holds, so a projection group that only places its child views is not a
view of its own.

### DXF pages (additive to `dutchman.convert/1`)

`convert --to dxf --json` adds `pages`, in source page order. Each entry has
`name` (FreeCAD object name), `path`, `format` (`dxf/AC1015`), `units` (`mm`),
`entities_per_layer` (a map including empty declared layers),
`dimension_representation` (`lines_and_text` when all visible dimensions are written,
`partial_lines_and_text` when some have only text or are omitted, `text_only`
when all dimensions have labels but no lines, `partial_text_only` when some labels
are omitted and none have lines, `omitted_missing_ir` when none can be written,
or `none` when the page has no visible dimension), and
`losses` with the same fields as conversion losses. Info notes describe kept content;
Degraded notes describe presentation changes; Dropped notes name unavailable view,
dimension and template content and unmapped metadata/resources. IR gaps use
`stage: "project"`, `upstream: "cadmpeg"`; writer omissions use `stage: "map"`. The top-level
`losses` includes every page's mapping losses prefixed by page name, plus decode
and unassigned-object losses. `output.path` names the first page and `output.format`
is `dxf/AC1015`; consumers must use `pages` to find every output. Failures use the
existing error envelope and write no page results. Publication I/O failures can
leave already-written pages on disk.

`dutchman.formats/1` adds `drawings`, an array of drawing capabilities with `input`,
`name`, `output`, and `converts`; `input` uses the existing native format id
(`freecad_document`). The FreeCAD TechDraw entry describes DXF
page output and its reported limitations. Existing `formats` fields keep their meaning.

## `dutchman.diagnostics/1`

Live diagnostics are opt-in on CLI `convert`, `convert-all`, and `watch`, MCP `convert`
and `convert_all`, and the desktop app. See [locations and sharing](troubleshooting.md#diagnostic-logs-for-unfinished-runs).
`--diagnostics-default` creates a unique UTC timestamp file in the platform's diagnostic
folder, retaining 50 logs, including legacy time-only names. Automatic names include the
Dutchman version and `running`, then change to `converted`, `failed`, or `stopped` after all
writers close. A crash or rename failure leaves `running`; a rename failure never changes
the conversion result. `--diagnostics PATH` appends to an explicit file without retention
or renaming. Reusing an older version's log gives an advisory version notice.
MCP uses `diagnostics_default: true` or `diagnostics: "/absolute/path/run.jsonl"`.

Each line is one JSON object. Common fields are `schema: "dutchman.diagnostics/1"`,
`type`, `file` (the anonymous report's salted file id), and `elapsed_ms` since that
conversion's start. A batch/watch log interleaves conversions; group by `file` and each
`start`/`end` pair. Repeated conversions of one file can reuse its id within a run.

| `type` | Other fields |
|---|---|
| `start` | `dutchman` version; `cadmpeg` version and pinned revision; `os: {family, name, version}`; `cpu_count`; `total_memory_bytes`; `available_memory_bytes`; `choices` (the shared preset/history/sketches/joints choices object); `threads` (chosen concurrent conversions); `input: {format, size_bytes}`; `members` (Fusion ZIP member list, or null). |
| `stage` | `stage`: `input`, `decode`, `project`, `map`, `write`, or `solidcraft`. Written when the stage changes, including the initial stage. |
| `design` | `count` of successful designs read and `total` (null while unknown). Written when these counts change. |
| `heartbeat` | `stage`; `rss_bytes`; `cpu_ticks` (process user + system CPU ticks); `cpu_ticks_per_second`; `cpu_ms` (derived process CPU time); `member` (last started member id, or null). Every 30 seconds from an independent timer. Linux reads `/proc`; unavailable resource measurements are null. Windows and macOS use sysinfo; their CPU ticks are milliseconds (`cpu_ticks_per_second`: 1000). |
| `member` | `member` (salted id); `event`: `start`, `finish`, or `fail`; `ms` (0 at start, duration at finish/failure); `code` (fixed decoder error category on failure, else null). |
| `member_classified` | `member` (the same salted id as member rows); `ms` (total preparation duration); `nested_scan_ms` (member expansion and nested scanning); `layers_ms` (layer classification and merging); `metadata_ms` (reference metadata extraction). All durations are milliseconds. |
| `phase` | `phase` (fixed category); `event`: `start` or `finish`; `ms` (0 at start, elapsed duration at finish); `bytes` (source container length, not inflated bytes). |
| `end` | `error` (anonymous failure facts, or null on success); `ok` (boolean); `stage` last reached; `losses` (code-to-count object); `repeated_losses` (total extra occurrences of identical losses); `member_decodes` (member-id-to-start-count object); `redecoded` (sum of starts after each member's first start). |

`end.error` contains `stage` (failure stage, or null if unavailable), `kind` (fixed error
category, or `other`), `findings` (cadmpeg check-code counts), and `curve_kinds` (counts of
referenced carriers for parameter-domain, carrier-reachability, and geometry-consistency
errors). Only error/blocking findings count. Curve categories are `procedural`, `nurbs`,
`analytic`, `other`, and `unavailable`. Each carrier counts once per finding; counts are
empty when no structured reference can be resolved. These fields contain no finding text,
entity ids, names, paths, or geometry values. CLI/MCP JSON errors from the conversion core
also add `kind` and, for check failures, `findings` and `curve_kinds`; their existing
`message` stays private. Other failures use diagnostic kind `other`.
Model check failures have failure stage `project`, independently of the last progress stage.

Phase categories are `codec_selection`, `container_prepare` (codec entry to the first
member start), `archive_scan`, `archive_classify`, and `archive_session_open` (the steps of a
Fusion archive's preparation, inside `container_prepare`), `container_compose` (between member attempts and after the last one), and
`model_validation` (including any geometry-only recheck). Without member callbacks,
`container_prepare` covers the whole codec call. A finish closes the timed scope, including
error returns; it does not claim success. Start records identify a phase even if the
process is killed before it finishes. During `archive_classify`, one `member_classified`
record identifies each classified F3D member, including unreachable members, before the
first member decode starts. Its fixed timing fields separate nested scanning, layer work,
and metadata extraction without exposing the member path. Durations include completed
work before a refusal; a classification record does not claim success. Classification
records are capped at 100,000 per conversion.

Each `members` entry is `{id, compressed_bytes, uncompressed_bytes, nested_content_bytes}`.
The last value is the sum of a nested design archive's declared uncompressed content sizes,
or null when unavailable or beyond the bounded metadata-read budget (64 MiB total).
Directories and metadata entries are included with anonymous ids. Archive directories are
bounded to 10,000 members and the existing memory estimator's directory size limits.

Per-member records appear when the decoder reports them. The pinned Fusion decoder reports
actual `.f3z` member decode attempts, including re-decodes during composition; these are
not unique design completion counts. Error categories are `wrong_format`, `malformed`,
`invalid_input`, `truncated`, `resource_limit`, `unsupported_dialect`, `unsupported_target`,
`not_implemented`, `io`, or `other`. They contain no exception text.
`member_decodes` tracks at most 100,000 distinct ids per conversion.

```json
{"schema":"dutchman.diagnostics/1","type":"member","file":"f0123456789abcdef","elapsed_ms":245,"member":"fabcdef0123456789","event":"fail","ms":23,"code":"resource_limit"}
```

```json
{"schema":"dutchman.diagnostics/1","type":"end","file":"f0123456789abcdef","elapsed_ms":246,"ok":false,"stage":"decode","losses":{},"repeated_losses":0,"member_decodes":{"fabcdef0123456789":2},"redecoded":1}
```

Names, paths, geometry, file contents, messages, and the salt are never written. Loss codes
use the same generic code/subject mapping as [report-anon](report-anon.md); messages are
used only in memory to count repeated identical losses. A combined anonymous report and
diagnostic log share the run's salt and file ids. Member ids use that same derivation on
literal member paths without resolving them on the host filesystem, so the `start` list,
member events, and heartbeats agree.

Every record is appended and flushed as it occurs. `sync_data()` runs at least every five
seconds, at start/end, and on stage changes. Complete lines remain readable after a kill;
ignore a trailing incomplete line. A missing `end` means that conversion did not finish
reporting. A supervised worker's timeout/cancellation writes an error `end` if its parent
is still alive. Fields may be added within this schema version.

Default diagnostic filenames use UTC, computed from `SystemTime` without a subprocess.
Start-record OS and total-memory metadata are collected only with diagnostics enabled.
On Windows `os.version` is `"windows"`. Windows and macOS read total and available memory
through sysinfo without launching a memory-probe command. Linux reads `/proc` and caps
available memory by remaining cgroup headroom, including ancestor limits. Memory-budget
refusals happen before decode, never at `map`; Standard accepts the history-free estimate
when it fits.

## `dutchman.diagnose/1`

`dutchman diagnose INPUT [--out FOLDER] [--time-limit T] [--memory-limit GB] [--json]` writes
`FOLDER/diagnose/report.json` in this schema, rewriting it after each part so an interrupted run
keeps its results. An existing `diagnose` folder is refused. Every field is a number, a fixed
category or a code; the report holds no name, path, identity, message, or geometry, and is safe
to share. See [Find what breaks in a large private file](diagnose.md).

| Field | Meaning |
|---|---|
| `schema` | `dutchman.diagnose/1`. |
| `versions` | `dutchman` release and `cadmpeg` version. |
| `input` | `format` (Dutchman's format id) and `size_class` (as in `dutchman.repro/1`). |
| `status` | `running` (in progress, or interrupted), `complete`, or `read_failed` (the design could not be read, so no part was tried). |
| `limits` | `time_limit_s` per part and `memory_limit_mb` (null for none). |
| `read` | How reading the design went: `outcome` (`ok`, `failed`, or null while reading), `time_ms`, `peak_memory_mb`, and, if it failed, `stage`, `error_kind`, and `findings`. |
| `summary` | Counts: `parts`, `finished`, `ok`, `failed`, `timed_out`, `out_of_memory`, `container`, `not_run`, `restarts` (how often the design was read again after a part stopped the converter) and `elapsed_ms`. |
| `parts` | Every part, ranked: failures first (slowest first), then parts not run, then parts that converted (slowest first, biggest first among equals), then sub-assemblies with nothing of their own. |
| `advice` | Fixed next steps: `{"code": "convert_part", "part": N}`, `{"code": "repro", "part": N}`, `every_part_converts` or `read_failed`. |

Each of `parts`:

| Field | Meaning |
|---|---|
| `rank` | Position in this ranking, from 1. |
| `part` | The part's number, from 1: the number `dutchman convert --part` takes and `dutchman repro` uses. |
| `parent` | The number of the sub-assembly holding it, or null. |
| `kind` | `part`, or `assembly` for a sub-assembly. |
| `depth` | How many sub-assemblies it sits inside. |
| `outcome` | `ok`, `failed`, `timed_out`, `out_of_memory`, `container` (a sub-assembly, or a component, with no geometry of its own: nothing to convert), or `not_run` (given up after too many restarts, or the run was stopped). |
| `stage` | The stage it stopped at (`map`, `write`, ...), or null. A part stopped for time or memory is at `map`. |
| `error_kind` | A fixed category such as `restate`, `encode`, `cadmpeg_checks`, `no_geometry`, `panic`, or `crash`, or null. |
| `findings`, `curve_kinds` | cadmpeg check codes with counts, and referenced curve categories, as in `dutchman.repro/1`. |
| `time_ms` | How long the part took (until it was stopped, if it was). |
| `peak_memory_mb`, `extra_memory_mb` | The most memory the converter held while on the part, and how much of that came on top of what it held before the part. |
| `bodies`, `entities` | Size: bodies, and all the entities (faces, edges, features, sketches, and the rest) the part holds. |

`FOLDER/diagnose/local-key.json` uses `dutchman.diagnose-local/1`, with `warning` and the
private `input` path and each `parts` entry's `part` number and `name`. It must stay local, and
is written readable by its owner only.

The `--json` result also uses `dutchman.diagnose/1` with `ok`, `summary` (text), `status`,
`paths` (`report`, `text`, `local_key`), `share`, and `private` (which files are which) and
`report` (the content of `report.json`). It holds local paths and stays local.

`dutchman convert --part N` and the part-stop message of a conversion that cannot fit in memory
use the same numbers.

## `dutchman.narrow/1`

`dutchman diagnose --narrow INPUT [--out FOLDER] [--time-limit T] [--memory-limit GB]
[--step-time-limit T] [--json]` writes `FOLDER/diagnose/narrow.json` in this schema when it
finishes. Every field is a number, a fixed category or a code, and the file is safe to share. See
[Let Dutchman do all of it](diagnose.md#let-dutchman-do-all-of-it---narrow).

| Field | Meaning |
|---|---|
| `schema` | `dutchman.narrow/1`. |
| `versions` | `dutchman` release and `cadmpeg` version. |
| `status` | `narrowed`, `read_failed` (the design could not be read), `not_repeated` (parts failed in the ranking, and none failed again), `nothing_to_narrow` (every part and the whole design converted) or `stopped` (a step ran past its limit). |
| `parts`, `failing_parts` | How many parts the design has, and how many failed in the ranking. |
| `part` | The number of the part narrowed to, or null. |
| `scope` | Where it fails: `alone`, `neighbors` (older reports spell it `neighbours`; only with the parts either side of it) or `design` (only in the whole design); null when no failure was isolated. |
| `features` | How many features the part's history has (those not suppressed), or null. |
| `first_failing_feature` | The first feature it fails at, from 1, in timeline order: its history up to there fails the same way and its history up to the one before does not. Null when no feature was found. |
| `bracket` | When the bisection ran past its limit: `passes` and `fails`, the feature numbers it had got to. Otherwise null. |
| `stored_shape` | True when the part fails with no history at all, so the failure is in its stored shape. |
| `stopped_at_step` | The step that ran past its limit, or null. |
| `trials` | How many tries it took, across resumes. |
| `signature` | The failure's signature ([`dutchman.signature/1`](#dutchmansignature1)), or null. |

Exit code 0 for `narrowed`, `read_failed` and `nothing_to_narrow`, 1 for `not_repeated` and
`stopped` and for a run that could not go on. The `--json` result uses the same schema with `ok`,
`status`, `summary` (text), `paths` (`result`, `state`, `report`, and with a signature
`signature`, `anonymous`, `next_steps`) and `result` (the content of `narrow.json`). It holds
local paths and stays local.

`FOLDER/diagnose/narrow-state.json` (`dutchman.narrow-state/1`) is the checkpoint a stopped run
resumes from. Its fields are internal and may change with a release. It holds numbers, fixed
categories and the size and SHA-256 of the input, and no names or paths. `local-key.json` gains
`feature` (`part`, `number`, and the private `name`).

## `dutchman.signature/1`

`FOLDER/diagnose/signature.json`, and `narrowing.signature` in `kit/anonymous.json`. It says what
kind of thing failed and how. Every value is a fixed category or a count of loops: it holds no
name, path, identity, or dimension, and is safe to share. The type is
`dutchman::diagnose::signature::Signature`.

| Field | Meaning |
|---|---|
| `schema` | `dutchman.signature/1`. |
| `hash` | The SHA-256, in lowercase hex, of the signature's text form below. Two signatures with the same hash are the same signature. |
| `error.outcome` | `failed`, `timed_out`, or `out_of_memory`. |
| `error.stage` | The stage it stopped at, or null. |
| `error.kind` | The error's fixed category (`restate`, `encode`, `cadmpeg_checks`, `panic`, `crash`...), or null. |
| `error.codes` | The check-finding codes, sorted, without counts. |
| `feature` | The feature the failure was narrowed to, or null. |
| `feature.kind` | Its operation (`extrude`, `fillet`, `hole`...). |
| `feature.options` | The choices made in it, by option: `op`, `direction`, `start`, `extent`, `end`, `first_end`, `second_end`, `inner_wire_taper`, `pattern`, `family`, `type`, `solid`, `refine`, `draft` (`yes` when it has one). Each only where the feature has it. A feature in its source program's native form has none. |
| `feature.profile` | For a feature with a profile: `source` (what it is made from), `loops`, `inner_loops` (how many sit inside another; null when that cannot be told), `curves` (the kinds of curve in it, sorted). |

The text form is the schema, then one `field=value` line for each of `outcome`, `stage`, `kind`,
`codes` (joined with commas), and, with a feature, `feature`, each `option.<name>` in name order,
and, with a profile, `profile.source`, `profile.loops`, `profile.inner_loops`, and `profile.curves`.
An absent value is empty. A change to this form is a new schema version.

## `dutchman.same-failure/1`

`dutchman diagnose --same-failure SMALL --out FOLDER [--json]` compares a small rebuilt file with
the signature in `FOLDER`. It exits 0 only when `verdict` is `same`.

| Field | Meaning |
|---|---|
| `schema` | `dutchman.same-failure/1`. |
| `ok` | True when the comparison ran. |
| `verdict` | `same`, `converts_fine`, `different`, or `too_broad` (same stage and category, with no feature or check code to prove it the same failure). |
| `same` | True when `verdict` is `same`. |
| `differs` | For `different`: the fields that differ, from `outcome`, `stage`, `kind`, `codes`, `feature`, `options`, `profile`. |
| `expected`, `got` | The two signatures; `got` is null when the file converts. |
| `summary` | What to do next, in words. |

`FOLDER/diagnose/same-failure.json` keeps the verdict, with `small_file` (size and SHA-256) so
that `--make-report` knows which file passed.

## `dutchman.made-report/1`

`dutchman diagnose --make-report SMALL --out FOLDER [--json]` sends nothing. It refuses a file
that has not passed `--same-failure` (`same` or `too_broad`), and the original design.

| Field | Meaning |
|---|---|
| `schema` | `dutchman.made-report/1`. |
| `ok` | True. |
| `summary` | What was made, in words. |
| `paths` | `zip` (`dutchman-report.zip`, holding `anonymous.json`, `signature.json`, and the small file as `small.<extension>`) and `issue_link` (`issue-link.txt`). Local paths. |
| `issue_url` | The link that opens the GitHub issue form filled in. It carries the format, versions, system, the signature's short hash, stage, and error kind, and no file. |
| `private_send` | `text` and `url`: how to send the zip without GitHub. |
| `signature` | The signature's hash. |

## `dutchman.repro/1`

`dutchman repro INPUT --out FOLDER [--json]` and the MCP `repro` tool write a local kit.
An existing `FOLDER/kit` is refused. Temporary conversion output and diagnostics live in a
random temporary directory under `FOLDER` and are removed when the call returns normally,
including on errors. A killed process can leave that directory behind; keep it private.
The command performs the default SolidCraft conversion and its normal checks and recovery.
It makes no network requests.

`kit/anonymous.json` is the shareable artifact. It is built from fixed categories and
counts, using the diagnostic log's allowlist for the failure object. It contains no source
names, paths, entity identities, file hashes, geometry, parameter values, raw messages,
exact input byte lengths, or timings.

| Field | Meaning |
|---|---|
| `schema` | `dutchman.repro/1`. |
| `versions` | `dutchman` release and pinned `cadmpeg` version plus commit. |
| `input.format` | Stable Dutchman format id, or null. |
| `input.size_class` | `under_1_mib`, `1_to_16_mib`, `16_to_256_mib`, `256_mib_or_more`, or null if unavailable. Boundaries are powers of two. |
| `status` | `failure` or `no_failure_to_reproduce`. A recovered conversion is a success. |
| `failure` | Null on success; otherwise fixed `stage`, `kind`, error `findings` by code and referenced `curve_kinds` by category, as in diagnostics. Counts describe the original failure. |
| `narrowing.members` | Independent F3Z member trials with one-based `ordinal`, `total`, fixed `status` (`decoded` or `decode_failed`) and `trial_failure` (anonymous stage/category/check facts, or null). Includes tested members only. |
| `narrowing.path` | Ordered steps with `unit` (`part`, `member`, `component`, `occurrence`, `body`, `feature`, `sketch`), one-based `ordinal` and `total`, and for a `feature` its `kind` (a fixed category). `part` is the first step when the kit followed a [`dutchman diagnose`](diagnose.md) report, and its ordinal is diagnose's part number. Each step is scoped to the previously retained unit. |
| `narrowing.from_diagnose` | True when the kit went straight to the failing part of a diagnose report (found in `--out`, or given with `--from-diagnose`). |
| `narrowing.smallest_failing_unit_isolated` | True when a single body or smaller independent feature/sketch subset retained the same stage, category, and complete finding-code set. Does not prove the globally smallest model or identify the native operation responsible. |
| `narrowing.signature` | The failure's [signature](#dutchmansignature1) in a kit `dutchman diagnose --narrow` wrote; null in a `dutchman repro` kit. |
| `narrowing.limits` | Fixed explanatory sentences for unavailable levels, unsuccessful trials, or a trial budget. |
| `retained_unit_kinds` | Null when no checked subset is available; otherwise `surface_kinds`, `feature_kinds` (fixed enum categories; unlisted kinds become `other`), `finding_entity_kinds` (arena names cited by structured errors, or null when unavailable), and `use_curve_outside_carrier` (structurally detected coedge range/carrier-domain mismatch count). Counts cover the retained unit, without carrier values. |

The object fields below make the nested shape explicit. Category maps may gain keys.

| Field | Meaning |
|---|---|
| `input` | Anonymous format and coarse size information. |
| `versions.dutchman` | Dutchman release string. |
| `versions.cadmpeg` | Pinned cadmpeg version and commit string. |
| `failure.stage` | Fixed conversion stage from diagnostics. |
| `failure.kind` | Fixed error category from diagnostics. |
| `failure.findings` | Map of structured error codes to counts. |
| `failure.curve_kinds` | Map of referenced curve categories to counts. |
| `narrowing` | Anonymous subset trials, selected path, signature, and limits. |
| `narrowing.path.unit` | Fixed unit category listed above. |
| `narrowing.path.ordinal` | One-based index within the preceding step's scope. |
| `narrowing.path.total` | Number of units in that scope. |
| `narrowing.path.kind` | Fixed feature category; present for feature steps. |
| `narrowing.members.ordinal` | One-based archive member index. |
| `narrowing.members.total` | Number of archive members. |
| `narrowing.members.status` | `decoded` or `decode_failed`. |
| `narrowing.members.trial_failure` | Null or an object with the same fields as `failure`. |
| `retained_unit_kinds.surface_kinds` | Map of fixed surface categories to counts. |
| `retained_unit_kinds.feature_kinds` | Map of fixed feature categories to counts. |
| `retained_unit_kinds.finding_entity_kinds` | Map of referenced arena categories to counts, or null. |
| `retained_unit_kinds.use_curve_outside_carrier` | Count of coedge ranges outside their carrier domain. |

For model check failures, only cadmpeg's checks run again on the retained model. The full
code set must match; counts may decrease. For F3Z, cadmpeg's bounded independent-member
session decodes members before testing their models. Then dependency-closed component,
occurrence, body, feature, and sketch subsets are tried in arena order. Dependencies are
retained, so a subset may require several bodies or features. A feature referencing the
same final geometry does not isolate the feature that produced the fault. No native
records are edited and feature regeneration is not supported. At most 256 trials and
100,000 entities per subset are considered. Member composition errors and unstructured
decoder/encoder errors have no check-code signature: no isolated unit is claimed for them.
Writer failures are retried on component/body/feature/sketch subsets. Matching only their
stage and category produces candidate steps, with isolation false and an explicit limit;
the broad category alone does not establish equivalent failures. Mapping, restatement and
any replay run together as one writer operation; this API cannot retry them separately.
Unsupported stages are stated in `limits`.

`kit/local-key.json` uses `dutchman.repro-local/1`, with `warning: "Do not share"` and
the private `input` path, `source_document` name (or null), `members` (tested archive ordinals and names), and `ordinals`: selected steps with `unit`, `ordinal`, `total`, `parent_step` (zero-based index
of the preceding scope, or null), `name` (or null) and a local lookup hint. Ordinals use
CADIR arena order; native CAD programs may show a different order. Names come directly
from the source model. This file must stay local.

`kit/README.md` identifies `kit/anonymous.json` as the only file safe to share and warns
against uploading the whole kit, the local key, or the original design.

`kit/next-steps.md` contains fixed recipes chosen by finding code and carrier kinds,
anonymous ordinal lookup instructions, limits, and exactly what may be sent. A recipe
suggests a candidate; the rebuilt design must reproduce the same stage and code set.
Unknown codes get the body-copy/rebuild recipe. Neither instructions nor anonymous JSON
include local-key content.

The CLI `--json` and MCP response envelope also uses `dutchman.repro/1`, with `ok` (kit
creation succeeded), `summary`, `paths` (`anonymous`, `local_key`, `next_steps`), and
`anonymous` (the artifact content). This envelope contains local output paths and stays
local. A conversion failure still has `ok: true` when the kit was written. MCP includes
`local_key` content only with explicit `include_local_key: true`; keep that response local.

## `dutchman.investigate/1`

`dutchman investigate INPUT [--out FOLDER] [--json]` prints one object.

| Field | Meaning |
|---|---|
| `schema` | `dutchman.investigate/1`. |
| `ok` | True when the summary was made. A failure prints the usual failure object instead. |
| `input` | The design, as in `dutchman.convert/1`. |
| `out` | The private folder. |
| `summary_path` | `summary.md`, the one file made to be shared. |
| `report` | Where the conversion report came from: `saved` (beside the design), `given` (`--report`) or `converted` (converted here, into `convert/` in the folder). |
| `narrowed` | Null when the conversion succeeded; else whether narrowing found the first failing feature. |
| `synthetic` | Whether a synthetic case was made (always false in this version). |
| `builds` | Null with `--no-compare`; else one entry per newer build compared: `label` (`nightly` or the candidate's name), `title`, `compared`, `not_compared_because` (local wording, may name local paths), `regresses`, `converts`, `rebuilt`, `better`, and `worse` (feature counts). Local only, like the rest of this result. |
| `asked` | Whether the user was asked on the terminal. |
| `sent` | Whether the summary was sent. |
| `receipt` | The receipt id, when it was sent. |
| `send` | The [`dutchman.report-send/1`](#report-preview-and-sending-dutchmanreport-send1) result, when sending was tried. |
| `private` | Files in the folder that are never sent: `local-key.json` (the salt and the design's path), `convert/`, and `anonymous.json`. |
| `summary` | One sentence on what happened and what to do next. |

## Recipes and known failures

`dutchman.narrow/1` adds `recipe` (Markdown text, or null without a signature) and
`known_failure` (null or an object with `hash`, `class`, `status`, `message`) to its findings
object, also returned under `result`. Status `known_failure` means an exact shipped match
was found; no further isolation or bisection is needed. `status` in a known-failure record
is `fixed_next_version` or `workaround`. Class is the feature kind, or `generic` without a
feature. Full signature hash and class must both match. Existing checkpoint files remain
readable; a missing `known_failure` is treated as null.

The embedded catalogs use `dutchman.recipes/1` and `dutchman.known-failures/1` and are
versioned independently of signatures. Recipes contain no source dimensions or geometry.

## `dutchman.part-trial/1`

MCP `convert_part` and `stop_at_feature` discard geometry and return `schema`, `ok`,
`part` (one-based), `neighbors` (boolean; older reports spell it `neighbours`), `stop_at_feature` (null or a zero-based count
of retained features), `features` (full history length), `converted` (boolean) and
`signature` (null on success, otherwise `dutchman.signature/1`). `ok` means the trial ran,
including a conversion failure; `converted` tells whether conversion succeeded.

The anonymous diagnostic MCP tools omit local `paths` from the existing CLI reports.
On an argument or I/O error, they return `ok: false`, null input, and a fixed anonymous
message in the corresponding schema, so even error responses do not reveal source names.

## `dutchman.doctor/1` and `dutchman.compare-step/1`

Private doctor `complete.json` checkpoints include `checkpoint_schema`
(`dutchman.doctor-checkpoint/2`). Earlier or unreadable checkpoints are rechecked.
Reuse depends on source and referenced-file metadata rather than unrelated folder
entries; project ZIPs are fingerprinted as a whole. These private files are not
part of the anonymous report schema.

`doctor` writes and returns an anonymous report. `ok` means orchestration completed
without planning or checkpoint errors, not that every conversion succeeded or all
checks passed. `files` contains numbered `file`, `converted`, `check_status`,
`target_part`, `placement_checks`, `history_replay` (conversion verification status),
and `step_comparison`. `planning_failed` counts planning errors without names.
`budget` records actual `jobs`, total `memory_bytes` and `per_worker_bytes`.
`advisory: true` requires review. `findings` groups a `dutchman.signature/1` signature,
`count` and numbered `occurrences` (`file`, nullable `part`). A broad signature only
suggests related failures. Checkpoints contain private conversion results and paths;
only the top-level `report.json` is intended for sharing.

Each doctor file also has nullable `completeness`, containing numeric `placed`,
`placed_empty`, `placements`, and `left_out` (the number left out, without names or
reasons). Empty placements add a finding with outcome `degraded`, stage `map`, kind
`no_geometry`, and code `empty_placements`. Solid regions reduced to sheets add a
finding with outcome `degraded`, stage `write`, kind `geometry`, and code
`solid_reduced_to_sheet`. These findings count affected files; placement counts are
in each file's `completeness`.

Diagnose reports add nullable `target_part`, `placement_checks`, and `step_comparison`.
Placement checks have `status`, `advisory`, `coincident_transform_tolerance` (1e-9),
`bounds` (explicitly unavailable without an independent source envelope), and numbered
`findings` with `code` (`placement_nonfinite`, `placement_coincident`,
`geometry_untrimmed_torus`), `part`, and
optional body/placement/other-placement numbers. Coincidence requires the same part
definition. Similar bounds alone do not establish duplicate geometry. Placement
sanity uses joint-solved transforms when joints are kept, and stored transforms
when joints are omitted, matching the conversion.
`geometry_untrimmed_torus` adds numbered `body` and `face` for a toroidal face with
no trim loops in a shell with other faces; a single-face torus shell is allowed.
Assembly findings name the owning extracted part; container copies of its faces
do not produce duplicate findings.

A STEP comparison has `status` (`measured` or `unavailable`), `parts` (body comparisons,
worst first), `advisory`, and numeric `thresholds`. Each row has `body` and
`reference_body` (nullable for unmatched bodies), `matched`, `source`, and `reference`
(`volume_mm3`, `area_mm2`, `bbox_mm` as min XYZ then max XYZ, `faces`; missing measures
are null), `differences` (`volume_relative`, `area_relative`, `bbox_max_mm`,
`placement_mm`, `faces`), `status` (`measured`, `incomplete`, or `unmatched`), `looks_wrong`, and
`findings`. Codes are `step_volume`, `step_area`, `step_bbox`, `step_placement`, and
`step_unmatched`. Face differences are informational. Placement is the Euclidean
distance between bbox centers. Matching is one-to-one, by geometry with placement and
order breaking ties; it is a heuristic, not proof of identical topology. Evaluated
body numbers differ from diagnose part numbers in assemblies. No names, paths,
CLI messages or geometry bytes are returned. Missing kernel support gives a fixed
recovery message and `unavailable`. A null comparison means no matching export was used.

MCP `compare_step` wraps this as `schema: dutchman.compare-step/1`, `ok`, `comparison`.
MCP diagnose omits local paths; errors from these three local-check tools are anonymous.
Numeric comparison thresholds include `position_ceiling_mm` (0.5), in addition to
`position_floor_mm` (0.1) and `position_diagonal_relative` (0.001). The position
allowance is the diagonal fraction clamped to that floor and ceiling.
See the guide for the thresholds and calibration limits.

Doctor also fills `geometry_checks` with the same measurement structure, comparing
stored source geometry with the converted SolidCraft design, using the conversion's
joint setting for the reference pose. Its finding codes use
`geometry_` instead of `step_`. Partial-history outputs intentionally include extra
hidden editable bodies, so this comparison is skipped for that mode; existing replay
verification still runs. For flagged comparisons, `preview_status` says whether local
SolidCraft snapshots were produced. Preview paths and bytes stay private under the
checkpoint's `diagnose/preview/{step,geometry}/` folders. They show the full design,
not an isolated part. No preview is included in anonymous output or report submission.
BBox coordinates beyond 1e12 mm are treated as unavailable measurements.

### Report preview and sending (`dutchman.report-send/1`)

Preview: `ok`, `report_id` (the diagnostic file id), `source_format`, `signature`,
`parts` (role and uncompressed `bytes`), `bundle_size` (gzip bytes),
`metadata` (the exact anonymous summary envelope with default consent: schema, report id,
app version, OS, source format/app, signature, claim hash, and sharing choices),
`bundle_available`, `summary_size` (summary JSON bytes with default consent), `default_choice` (`bundle` when available, otherwise `summary`), `public_test` (false), `summary`.
No contents or claim secret are returned. Sending takes explicit consent and returns
`sent`: true only with a matching Worker `report_id` and unsigned Unix `received`.
Failure returns `sent: false`, `summary`, `local_folder`, optional `bundle`,
`github` and `private_send`. Paths are local, not sent in the multipart request.
The request includes `dutchman_version` (the build version), `source_format`, and
`source_app`, derived from the native format family (Fusion, Inventor, SolidWorks,
FreeCAD, CATIA, Creo, NX, Creo View, eDrawings, Alibre Design, or Rhino). Exchange formats (STEP, IGES, ACIS),
unclassified `.prt` and unrecognized formats use `unknown`: the authoring app cannot
be inferred from those formats. No file is opened to derive this field.
`signature` for a converted result reported as wrong is
`converted-with-problem: <stage>/<upstream>/<code or feature kind>` when a usable first
stop is recorded. It uses the first dropped loss code, otherwise the first blocked history
feature kind, and only diagnostic tokens without names, numbers, paths, or IDs.
`upstream` is `dutchman`, `cadmpeg`, or `solidcraft`. Without a usable stop it remains
`converted-with-problem`.
There is no free-text description field in this envelope. The CLI `dutchman report`
returns this same preview and supports explicit summary sending; MCP uses `report_preview`
and `report_submit`.
The request records consent choice, text version 1 and public-test permission;
only a claim hash leaves the app. A local `submission.json` freezes that choice for
retries; `prepared.json` holds the private claim secret. Keep both private.

Release details may include `fixes_reports`: lower-case SHA-256 report-id hashes.
The desktop compares locally and shows one fix notice by the update prompt.
There is no per-report status request or contact field. Discord follow-up is optional:
the app copies `claim <id>-<code>` and opens Dutchy's DM on a click.

For GitHub release feeds, append machine-readable release metadata to the release
notes as `<!-- dutchman-release {"fixes_reports":["<64 lower-case hex digits>"]} -->`.
The update check reads that comment in the existing Atom feed, including for package
installations, and hides it from displayed notes. Release JSON may also supply the
same `fixes_reports` array directly. No report ids are sent during update checks.

Desktop report review describes the summary in plain language; this does not change
the report fields or consent values sent to the report service.

Reproduction bundles use `dutchman.repro-bundle/1` for local extraction refusal and
verification results. Extraction of a proven bundle returns the existing report-send
preview. Diagnose and narrow results add `bundle` (a preview, unavailable result, or
null). Doctor checkpoints add the same field. These previews include `manifest`, an
array of `{arena, rows, serialized_bytes, description}`, plus `bundle_sendable` and
`private_send`. `parts` describes saved payload roles and uncompressed byte sizes;
`bundle_size` is the gzip byte size. `default_choice` is `bundle` when available,
otherwise `summary`. `request_size` includes multipart framing and metadata (default
public-test permission false), `request_limit` is 25 MiB, and `bundle_limit` reserves
64 KiB below it. `bundle_sendable` requires both limits to fit. Oversize bundles stay
local for the private Discord steps; summaries remain available.

Verification returns `reproduces`, `signature` (hash only), `manifest`,
`compressed_bytes`, and `uncompressed_bytes`. Bundle contents and local paths are never
returned. The gzip contains a CADIR fragment with cadmpeg's reproduction contract and
opaque context keys `dutchman_part`, `feature_index`, and `failed_operation_kind`;
unknown context values are null. Keep the gzip and prepared metadata private.

Cut refusals (including the fragment byte limit) return `ok: true` and
`bundle_available: false`, with a plain `summary` and `private_send`; no bundle is saved.

Desktop Onshape report review uses the same report-send envelope with
`source_format: "onshape-bundle"` and a single part whose role is `Onshape bundle`.
Its gzip wraps the original offline ZIP archive, including the manifest and source
geometry. It is a whole document attachment; it is not a minimal reproduction.
No fields or consent values change. Oversize archives remain available through
the private-send card.

### Appearance loss codes

Dropped appearance assignments use `dutchman/appearance.wire` (wire body or saved free
edge), `dutchman/appearance.face-pick-missed` (face geometry has no resolved output pick),
`dutchman/appearance.target-absent` (target absent from the decoded model),
`dutchman/appearance.unwritable-body` (body cannot be written), or
`dutchman/appearance.other` (other mapping gaps). `dutchman/appearance.redundant-face`
is reserved for face colors equal to their body color; these are retained and have no
loss count. Kept assignments never produce dropped appearance losses.

These fixed categories reach both `dutchman.report-anon/1` loss counts and
`dutchman.diagnostics/1` `end.losses`. Anonymous appearance entries omit `example` and
contain no binding or target ids or names. See [the anonymous report](report-anon.md#appearance-loss-causes).
Ordinary conversion losses keep `subject`, `message`, `stage`, and `upstream` as before;
Dutchman's appearance codes have `stage: "map"` and `upstream: null`.

Appearance bindings scoped to one placed instance or an evaluation state use
`dutchman/appearance.other`; their message names the unsupported scope. Scoped
source attributes are dropped with subject `attributes` and a message naming
that scope. Neither assignment is applied to the shared component definition.
No report fields or schema versions change.

The desktop report panel stays visible below output controls in wide windows. Narrow
windows pin **Report a problem…** (or **Report this design…** with a result selected) above
**Convert**; it scrolls to the full numbered cards in the page. Discord comes first, with
a **File a GitHub issue ↗** backup button (a public issue under the user's GitHub name).
**Review and send report**, beside it, opens review before direct cloud upload.
Partial history says **Partly converted**; geometry-only or flattened results say
**Converted, no history**, in amber. Full history keeps **Converted** in green unless
degraded content needs review. Report fields
and CLI/MCP behavior are unchanged.
## Onshape fetch (`dutchman.onshape-fetch/1`)

CLI `onshape fetch --json` and MCP `onshape_fetch` share this report builder.
All reports contain `schema`, `ok`, and `calls` (the number of HTTP attempts,
including retries and failures). Success adds `output` (local bundle path),
`microversion`, and `cache_hits` (raw response and absence-marker hits, excluding
cached document names and version resolutions). Failure adds `error: {code, message}` with a
stable `onshape/` code: `url`, `auth`, `budget`, `yearly-limit`, `throttle`,
`transport`, `response`, `io`, `limit`, `privacy`, `not-supported`, `export`, or
`changed`. A `budget` stop and an `approval` stop add `estimated_calls`, the calls the whole
fetch is expected to need, when it is known. `changed` reports “the document changed while fetching; try again, or
use a version link” after the workspace changes during both allowed captures.
No supplied URL, key, bearer token, authorization header, or remote error body is echoed.
Authentication options add no report fields or schema version. CLI `--bearer-token-file`
and MCP `bearer_token_file` accept only a local path; `DUTCHMAN_ONSHAPE_BEARER_TOKEN`
is read from the process environment. A file takes precedence over that variable.
Token files that fail ownership, privacy, type, or size checks return `onshape/auth`
with `calls: 0`. Windows refuses token files because privacy cannot be checked yet and
directs users to clear the file selection and use the environment variable instead.
Mixing a token with API keys (including saved keys) returns `onshape/auth` with `calls: 0`.
Selecting a token file alongside API-key environment variables reports the authentication
conflict before reading the file on every platform.
Bearer HTTP 401/403 returns `onshape/auth` and explains that the token expired or lacks
access, with instructions to obtain and supply a fresh token with read access. Echoed
credential material returns `onshape/privacy` without echoing the credential.

The ZIP's manifest uses separate schema `dutchman.onshape-bundle/1` and records
`fetched_at` (RFC 3339), `fetcher`, `api_version` (`v17`), `document` (`id`, `name`,
`workspace_or_version`, `wvid`, `microversion`), `elements` (`id`, `name`, `type`,
`files`), `external`, and `calls`. New captures add `root_element`, the selected
Part Studio or assembly element ID. `files` maps roles to archive paths, including
`definition` and `features` for assemblies. `external` lists `documentId`,
`elementId`, and `microversionId` for other-document references. Raw API responses
are retained verbatim. Part Studio roles are `features`, `bodydetails` (the rollback
index file), `sketches` (the raw sketch-information response at
`partstudios/<element>/sketches.json`), optional `configuration` and `variables`, and
`step`. The optional additive `sketches` role keeps bundle schema v1; older bundles
retain their existing reading behavior. Each sketch entry binds its `featureId`
to a sixteen-value row-major `sketchMatrix` (sketch-to-world, translation in meters).
Missing or contradictory face-attachment frames keep `onshape/history.not-supported`
with final STEP geometry; no report fields or loss codes change. The request adds
one HTTP attempt per uncached Part Studio to the existing `calls` count.

Successful manifests also contain `consistent: true` and `file_sources`, mapping each
archive path (including generated indices and manifest) to `path_kind` (`m`, `v`, or
`w`) and `microversion`. Each file records its owning document's microversion. Derived references are captured
under `references/<document>/<version>/<element>/` with their own manifests and pins;
their `file_sources` entries are also included in the root manifest. These captures may
use a different document or version from the root. `external` continues to describe
uncaptured assembly references.
Version content reads use `v`; workspace reads use `m` where supported and `w` for
STEP/variables. Exported STEP records its initiating request's path kind, since
poll/download endpoints identify jobs/files directly. Generated files inherit the
content pin. No bundle is written after two changing workspace captures or an
unfinished final check. See [Onshape](onshape.md#fetching-a-document) for consistency and cache rules.

Onshape assigned-variable features count as `not_needed`: their named parameters
remain editable without adding a solid feature. Sketch-only bundles have no STEP
reference to compare: with a SolidCraft CLI their `verification.status` is `verified` when every
sketch replays without an error and no body is built, and `differs` otherwise (`reason` says
why); without one it is `not_applicable`. Unresolved tangent chains and unsupported variable expressions
use `onshape/history.not-supported`; unresolved external origin references use
`onshape/sketch.constraint-not-supported`. A feature value written with variables that
no SolidCraft parameter can keep driven (for example a fillet radius or hole size) is
written as its evaluated value with a Degraded `onshape/history.variable-evaluated`
loss at stage `map` naming the value. Suppressed features, including parent-suppressed
features, do not produce these losses. Report fields and schema versions are unchanged.

`onshape/sketch.solution-unread` is a Degraded loss at stage `map` with the sketch as its
subject. It names the sketch entities that keep the geometry of the last manual edit
because the solved sketch does not state them in a usable form.

`onshape/member.not-supported` identifies a skipped member, body topology table or
sketch-information record, with that record as its subject. `onshape/design.operation-native`
identifies a native design timeline member whose decoded operation remains in model history.
Both are Degraded losses at stage `map`; report fields and schema versions are unchanged.

Appearance bindings scoped to one placed instance or an evaluation state use
`dutchman/appearance.other`; their message names the unsupported scope. Scoped
source attributes are dropped with subject `attributes` and a message naming
that scope. Neither assignment is applied to the shared component definition.
No report fields or schema versions change.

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

## `dutchman.plugin.report/2`

The plugin returns SolidCraft's loss report (`summary`, `items`, and `details`). Version 2
replaces the earlier `dutchman.plugin.loss/1` details projection with plain-language
`result`, `shape_check`, `features`, `parts`, `losses`, and `help` fields. Results use the
desktop app's wording; help offers the Discord invite and Dutchy DM before GitHub.
The plugin assembly details add `unplaced_parts` (rows with `part` and `placements`)
and nullable `placement_summary` for unreadable archive positions. Its result is
`Incomplete` when any position is unreadable.

Visible items prioritize geometry/body losses within each severity, then features/history,
then parameters. Unrewritten degraded or informational reader notes share one technical-note
item after dropped losses; Details keeps every original loss. Truncation counts that group
as one visible row.

See [the plugin report](plugin.md#loss-report) for field shapes and truncation bounds.
Internal archive paths are omitted from this host-facing report and failure notices.
CLI and MCP `dutchman.convert/1` schemas are unchanged. The plugin checks its memory and
time budget before native decoding; a refusal returns an importer error, without output,
and directs the user to the desktop app download.

`history/sketch-unresolved` is a `Degraded` loss naming a sketch feature in `subject` whose
plane or 3D curves the source does not state, or a Fusion Sketch item with no plane or curves
that could be read. The feature row has status `left_out` with that reason, and the history
continues: later features that name curves of another record of the sketch map with them.

`history/body-fallback-imported` is a `Degraded` loss naming the feature in `subject`.
Its stored result becomes a timeline Import and the feature row has status
`mapped`, as for Base Feature body imports. The loss explains why its recipe could
not map: its required profile or path is absent from this design. A CADIR reference
or a cadmpeg `feature.extrude-profile-sketch-absent` loss attributed to that feature
must prove the absence. Ordinary mapping and measured inference run first;
unsupported recipes and unconfirmed selections in existing sketches keep their
usual refusal.
These rows count as mapped and rebuilt, like Base Feature Imports. The source must
supply a unique history body produced by the feature, or its final output body with
no later active modification. Joins, cuts, and intersections remain blockers.

`history/curved-end-imported` is a `Degraded` loss naming a new-body extrude in `subject`
whose to-face or to-shape end on one curved face could not map. Its stored result becomes a
timeline Import exactly as for `history/body-fallback-imported`, the feature row has status
`mapped`, and `detail` keeps the refusal reason. Joins, cuts, and extrudes with no stored
result keep their usual refusal.

### History output links (additive to version 1)

History feature rows optionally include `source_id`, the source feature's string id
(`feature.id`). It is omitted when the source id is unavailable.
When a face-profile pick cannot be found among the faces rebuilt before the feature,
`selected_face_ids` lists the selected source face id strings for that pick. These ids
refer to the source input topology, not the saved design's faces. The field is omitted
when empty. Both fields are additive within the existing schema version.

`history.features[].output_ids` and `output_match` are additive fields within
`dutchman.convert/1` and `dutchman.inspect/1`. Existing fields keep their names,
types and meanings. Readers can ignore the additions; older saved reports may omit
them. Batch envelopes and per-file report schemas are unchanged.

`output_ids` is an array of integer feature ids in the saved design's feature timeline
order. One source feature may produce several output features. Ids are recorded at
emission and adjusted when parts join an assembly; names are never used for matching.
`output_match` is `emitted` when the ids link to retained features, `no_output` when
no independently produced feature survives (including dropped or merged rows), or
`not_written` for inspection, which saves no design. Library planning outcomes used
by preflight follow the same rule. Empty arrays do not change the existing status
or counts: a feature can map during planning and be removed by fallback.
Retained reference sketches link to their final ids even after fallback. No link points
to the replacement geometry merely because it contains the source feature's shape.

For example, a split row can contain `"output_ids": [12, 8], "output_match": "emitted"`;
ids follow timeline order rather than numeric order. A dropped row contains
`"output_ids": [], "output_match": "no_output"`.

## Export add-ins: `dutchman.addin/1`

`dutchman addin status [fusion|inventor] --json` prints one document with an `addins` array, one
object per program:

| Field | Meaning |
|---|---|
| `schema` | `dutchman.addin/1`. |
| `addins[].program` | `fusion` or `inventor`. |
| `addins[].state` | `not_available` (no build for this computer), `program_not_found`, `not_installed`, or `installed`. |
| `addins[].version` | The installed release, or the add-in's own version when Dutchman did not install it; null otherwise. |

`dutchman addin install fusion|inventor --json` prints one document and exits 0 only when the
add-in was installed:

| Field | Meaning |
|---|---|
| `schema` | `dutchman.addin/1`. |
| `ok` | True when the add-in was installed. |
| `program` | `fusion` or `inventor`. |
| `state` | `installed` when `ok`; otherwise the program's state, as above. |
| `version` | When `ok`: the release installed. |
| `next_step` | When `ok`: what to do in the program to start the add-in. |
| `message` | When not `ok`: why nothing was installed, and what to do. |

## Modules that write: `dutchman.module-write/1`

`dutchman module write FILE --with MODULE --json` prints one object, and exits 0 only when the
file was written. See [Modules that write](modules.md#modules-that-write).

| Field | Meaning |
|---|---|
| `schema` | `dutchman.module-write/1`. |
| `ok` | True when the file was written. |
| `module` | `{"name", "version"}` of the module, or null when it was not found or did not answer. |
| `input` | The design file. |
| `output` | The file written (or that would have been), or null when none was chosen. |
| `message` | When not `ok`: why nothing was written, and what to do. |
| `history` | When `ok`: `kept`, `partly`, or `none`. |
| `counts` | When `ok`: `{"mapped", "frozen", "dropped", "not_reported"}`, the number of steps that ended each way. |
| `steps` | When `ok`: every step of the history, in its order, as `{"id", "name", "outcome", "reason"?}`. `outcome` is `mapped`, `frozen`, `dropped`, or `not_reported`. `name` is null when the history has none. |
| `notes` | When `ok`: `{"severity", "message"}`, with `severity` `Info`, `Degraded`, or `Dropped`: the module's own notes, then Dutchman's about its reply. |

```json
{
  "schema": "dutchman.module-write/1",
  "ok": true,
  "module": {"name": "summary", "version": "0.6.2"},
  "input": "plate.FCStd",
  "output": "plate.txt",
  "history": "partly",
  "counts": {"mapped": 2, "frozen": 0, "dropped": 1, "not_reported": 0},
  "steps": [
    {"id": "s1", "name": "Sketch", "outcome": "mapped"},
    {"id": "s2", "name": "Pad", "outcome": "mapped"},
    {"id": "s3", "name": "Loft", "outcome": "dropped", "reason": "lofts are not read yet"}
  ],
  "notes": [{"severity": "Info", "message": "A summary is plain text and holds no geometry."}]
}
```

## Community modules: `dutchman.modules/1`

`dutchman module list --json` prints one document:

| Field | Meaning |
|---|---|
| `schema` | `dutchman.modules/1`. |
| `source.saved_copy` | True when the list shown is the copy saved earlier, because a fresh one could not be fetched or used. |
| `source.age_seconds` | How old the saved copy is; null for a fresh list. |
| `source.problem` | Why a fresh list was not used; null when it was. |
| `modules[]` | Every module the list holds, in the list's order. |
| `modules[].name`, `display_name`, `description`, `author`, `repository`, `license` | As in the list. |
| `modules[].standing` | `official`, `community`, or `unverified`. |
| `modules[].reads`, `writes` | The extensions, without the dot. |
| `modules[].interface`, `version` | The module interface and the version the list holds. |
| `modules[].installed` | True when a program of this name is installed. |
| `modules[].installed_version` | Its version, as recorded when Dutchman installed it; null when it is not installed, Dutchman did not install it, or it changed since. |
| `modules[].update_available` | True when a newer version is listed and can be installed on this computer. |
| `modules[].available_here` | True when the list has a download for this computer and this Dutchman's interface. |
| `modules[].withdrawn` | `{"reason"}` when the module was withdrawn; otherwise null. |
| `installed_not_listed[]` | Installed modules the list does not hold: `name`, `version` (null when unknown), `path`, `problem` (null, or why the version is not known). |
| `withdrawn_installed[]` | Installed modules the list withdrew: `name`, `reason`. |
| `notes[]` | One sentence for each entry that was left out of the list, and why. |

The list itself is `dutchman.module-list/1`, described by
[dutchman.module-list-1.schema.json](schemas/dutchman.module-list-1.schema.json). What
`dutchman module install` installed is recorded in `modules-installed.json` in the per-user
modules folder as `dutchman.modules-installed/1`: `modules[]` with `name`, `version`, `sha256` (of
the installed program), `repository`, and `time` (UTC, `YYYY-MM-DDTHH:MM:SSZ`). Dutchman keeps
the last good list in its cache folder as `module-list.json` (`dutchman.module-list-cache/1`) for
use without a connection.

## Preflight

`dutchman preflight <file> --json` returns `dutchman.preflight/1`.
The following partial-history example abbreviates the repeated unknown target
entries; actual output always includes `sc`, `fcmacro`, `fcstd`, and `dxf`:

```json
{
  "schema": "dutchman.preflight/1",
  "advisory": true,
  "tier": "planned",
  "stop_reason": null,
  "detail": null,
  "scan": {
    "format_hint": "freecad_document", "detected_codec": null,
    "source_version": null, "assembly_hint": false,
    "document_kind": "part", "size_bytes": 4096,
    "max_input_bytes": 1073741824, "bytes_read": 8192,
    "readable": "readable", "reason": "planned",
    "feature_count": 3, "feature_kinds": ["extrude", "native", "sketch"]
  },
  "message": "The design was read and its history planned without writing output.",
  "targets": [{
    "target": "sc", "target_version": "0.43.0", "outcome": "partial", "reason": "planned",
    "driving_feature_kinds": ["extrude", "native", "sketch"],
    "mapped_features": 2, "total_features": 3,
    "first_blocking_feature": {"kind": "native", "reason": "This feature is not supported yet."},
    "detail": null
  }]
}
```

`tier` is `prefix` or `planned`; only the latter ran target planning. A decode
refusal can still have prefix tier and a specific decoding `detail`.
`stop_reason` is null or `byte_budget`, `time_budget`, `feature_budget`,
`resource_limit`.
Budget exhaustion makes every forecast unknown, even if some planning completed.
Time enforcement is cooperative; see [bounds and limitations](preflight.md).

Hints describe the suffix; `assembly_hint` does not establish actual contents.
`document_kind` is `part`, `assembly`, or null. `detected_codec` requires a unique
strong prefix signal. Null means unknown, including counts and kind lists.
`readable` is `readable`, `not_readable` or `unknown`. Decoded feature counts
include suppressed features and aggregate local part models; target totals count
active timeline outcomes only. Target mapped counts include features needing no
row. `first_blocking_feature` identifies the first blocked active timeline row.
Assemblies aggregate their mapped part outcomes in the writer's planning order.
Leaves without exportable geometry contribute no timeline outcomes, as in
conversion.

Target outcomes are `full_history`, `partial`, `solid_only`, `refused`, `unknown`.
Only the default writer currently exposes planning without producing output;
other targets use `target_planner_unavailable` rather than borrow its forecast.
Drawing-only conversion may work even when design decoding does not.
`target_version` identifies the build-known release used by the default planner;
it is null for other targets. No target installation is probed. Static planning
does not perform final replay
or establish output permissions and capacity.

Reasons are `planned`, `reader_unavailable`, `target_planner_unavailable`,
`decode_failed`, `byte_budget`, `time_budget`, `feature_budget`, `resource_limit`,
`input_unavailable`, `not_a_file`, `empty_input`, `input_too_large`,
`format_not_supported`, `format_mismatch`. The suffix refusal follows the existing
conversion gate;
shared part suffixes need content evidence. Messages and decoding details are
human-readable; use reason codes in programs.

## Output orientation

The CLI options `--stand-up` and `--keep-axes` (alias `--no-stand-up`; MCP `stand_up` and
`no_stand_up`) control the saved design orientation. When a source states or fails to state
its up axis, or an option overrides it, the report has an `up_axis` object with `found`,
`origin`, optionally `reason` and `disagreement`, `mode`, `applied`, and `summary`. Source
coordinates in reports are unchanged. See
[the command reference](command-line.md) for the rotation and default.

Spatial hole arrays with complete parallel, coplanar directed entries can map as one
source feature with a helper location sketch for SolidCraft 0.44.1 or newer. The helper
does not increase source feature counts. Unsupported generated edge identities use
`its generated edge identity has no resolved source geometry, which is not supported yet`
as the existing history blocker reason. The report schema and field names are unchanged.

### Whole-folder summaries

`dutchman batch-report <output-folder>` reads existing `dutchman.convert/1`
`<stem>.report.json` and `<stem>.failed.json` reports recursively, without opening
source designs. `convert-all --batch-report` summarizes that invocation's results.
The desktop app offers **Batch report** in the bottom bar after a folder run
finishes, beside the converted and failed counts. After writing, its status
says `<converted> converted, <failed> failed · Report saved to <output folder name>/`. JSON schemas are unchanged.

The Markdown and CSV files are named `dutchman-batch-report.md` and
`dutchman-batch-report.csv`. Columns are Input path, Output path, Outcome, and
First reason. Directly below the Markdown heading, a totals line counts all
files and each of the four outcomes, including zero categories, using “1 file”
for a single file. Both files begin with a build identity line. After that line,
CSV contains its column header and one row per file. CSV is UTF-8 without a byte
order mark (BOM), with comma delimiters and CRLF row endings; quoted cells may
contain embedded line breaks. For Excel on Windows, import as UTF-8 and skip the
identity line as described in the [user guide](guide.md#batch-report).
Inputs are relative to their common parent; outputs beneath the
output folder are relative to that folder. Output paths elsewhere remain as
recorded. A failed file without an output path has an empty cell. Rows sort by
input path. CSV fields use double quotes, with embedded quotes doubled; commas,
pipes, and line breaks are preserved inside fields. Markdown escapes pipes and
replaces line breaks with spaces so each file occupies one table row. Both
formats keep the column order listed above. Full history and Geometry only describe the retained mode; they do
not add a verification claim. Partial N of M uses `history.rebuilt` and
`history.needing`, falling back to `history.mapped` and `history.total` for older
reports. Flattened verification always gives Geometry only.

First reason uses the failure message, otherwise the first `blocked` or
`left_out` feature reason, excluding downstream notes (including “after the
first” and “follows … blocker”), then the verification reason or first loss.
When both success and failure sidecars name the same input, the newest sidecar
wins; equal timestamps choose the last report in path order. Other duplicate
input paths follow the same rule. Unreadable or unrecognized reports stop the
export with an error. Reads skip symbolic links and are bounded to 32 directory
levels, 100,000 entries, 10,000 reports, 64 MiB per report, and 256 MiB in total.
Each output file is replaced atomically. These are local reports containing
names, paths, and unredacted reasons.

The [public fixture score workflow](fixture-score.md) wraps the conversion report
in the fixture sweep result record (`exit`, `reopen_exit`, `report`, `evaluation`,
`seconds`). Download skips add `skip_reason`; execution failures add
`failure_reason`. These records are workflow artifacts, separate from CLI report
schemas. `run.json` records the build and manifest provenance.

Rebuild failures use existing report fields and schema versions. A failed history feature is
`blocked`, with its name and refusal in `reason`; `partial` or `flattened` describes the
retained prefix and final source shape. The final opening check adds `history/rebuild-failed`
(Degraded) when it replaces a refused feature with the final source shape, or `geometry/import-failed` (Dropped) when the available final source shape also fails and omission is the last
resort. Its detail says the body geometry is `MISSING` and names the part, feature, and
refusal; the refused import and its dependent features are left out. Removed feature IDs are
cleared from `history.features[].output_ids` and use `output_match: "no_output"` when none
remain. A combined import can omit a whole part; the loss names the import feature and
SolidCraft's reason. Geometry-only output uses `flattened` with the named omission as its
reason. No successful verification is claimed for the removed history. A named failure that
cannot be safely repaired stops conversion before the output is written. An evaluator error or
nonzero exit without named failed features is unavailable verification: output is still written
with `verification.status: "unverified"` and the reason. Disabled verification remains
unverified.
Linked components the file places but doesn't contain are reported as a Dropped `linked components`
loss naming them, counted under `completeness.left_out` (when the design makes an assembly) and in
`missing_linked_components`, and the design is `unverified`: its parts are not all there, whatever
the replay says.
For a Fusion `.f3d` whose inserted components come from designs the file doesn't contain, each is a Dropped
`inserted design <name>` loss and the summary reads "N inserted components come from other Fusion designs
that this .f3d doesn't contain; convert the whole export folder (or its zip) so the inserted designs come
along, or export the assembly as a Fusion Archive (.f3z) from Fusion's File > Export." (see
[fusion.md](fusion.md)). Its count and summary are also in `missing_linked_components`.
The final opening check has its own time, at least 15 minutes, not what earlier checks left.
Opening and geometry checks share a successful evaluation only for identical written bytes with the same SolidCraft evaluator; repaired designs are evaluated again.
A body of the written design that SolidCraft can't measure stands for one it can't measure in the
source, if there is one, and the measured bodies decide. A measured difference is still a difference.
When the measured bodies match and an open sheet or a solid of the source is left over, verification is
`unverified`, with a reason such as "SolidCraft could not measure every body of the rebuild" or "No
comparable volume was reported for an open body". A history whose pattern must be checked by a replay
isn't kept whole then.
When SolidCraft doesn't finish it, verification is `unverified` with the reason "Not verified:
SolidCraft ran out of time after N s; on a faster or less busy computer it may convert".
A Degraded loss `geometry/solid-written-open`, with the subject `geometry`, says how many solid regions
of a part were written as open sheets because their shells are incomplete or open. It names the part.
The part can still open complete, for example when its steps are rebuilt. If it opens incomplete in
SolidCraft, export STEP from the source application and convert that file instead.
An Info loss `geometry/sheet-edges-split` names a refused STEP import whose edge uses beyond
the first two receive identical edge records. The repaired blob is rechecked before any
feature is omitted; source faces, curves, vertices, body names, and placements stay unchanged.
Only an import that still fails after available repairs may be reported as MISSING.

A Degraded loss `geometry/empty-body-surfaces` names a body SolidCraft showed no geometry for,
written instead as one open surface for each face, with how many of its faces show when
SolidCraft says. It is not a solid, and the result stays incomplete. A Dropped loss
`geometry/empty-body-left-out` names a body that is left out: SolidCraft shows nothing of it, as
written or as surfaces, or its STEP holds no face. A Degraded loss `geometry/body-not-measured` names a body SolidCraft
can't measure, kept as written; nothing confirms that it matches the source. A Degraded loss
`geometry/body-without-shape` names a body SolidCraft shows only as a point or a line, or without
faces, kept as written. All of these have the body's name as the subject. A Degraded loss
`geometry/empty-body-search-stopped`, with the subject `geometry`, says that the search for such
bodies stopped at its import or time limit; when it was time, the message says so.

When no final source shape exists, `history/rebuild-failed` also describes retaining the
editable prefix alone. Its reason names the failed feature, the omitted dependent features,
and the rebuild error. The remaining design is checked again before writing.

Variable-radius fillets retain `variable fillets need a proven chain direction: their
radius stations are not bound to a source start vertex, which is not supported yet` when
the source states no chain start: carrier sample order alone does not supply a direction. The
refusal retains the editable prefix and original final geometry.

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

The shared settings file uses `dutchman.sync-state/1`: `folders` contains output, optional
source, auto_update, enabled, and optional last_checked. Top-level `paused` and
`start_at_login` default to false. A link record source path falls back to absolute when
no shared parent beyond the root exists, including across Windows drives.

### Sync helper state

The per-user `sync-state.json` (`dutchman.sync-state/1`) now adds `designs` to
each folder (defaults to an empty array for older state files). Each entry has
`design` (output path), `program` (source program or extension), `status`
(`up_to_date`, `changed`, `updating`, `failed`, `missing`, `onshape`), `percent` (0–100),
`report` (optional local JSON report path), and `update_requested` (manual update
request). These local paths and reports are private; they are not anonymous reports.

Onshape Sync sources in 0.5.0 report `onshape` in `dutchman.sync-event/1` and
helper design status. The event message and desktop status read
“Onshape source: refresh it by fetching again”.
They are never fetched or converted by Sync. Link records gain nullable
`source.url`, the original Onshape fetch URL when saved metadata is available.
It contains no credentials; fetching again uses the normal estimate and approval flow.

Sync's shared state includes `theme` (`light`, `dark`, or `system`; absent means
System). Link records accept a SolidCraft minor (`X.Y`, meaning `X.Y.0`) as well
as a full release; newly written records retain the full target release.

Link records may include `source.original_path`, the absolute source location at conversion.
When a record is copied, Sync tries its relative source first, this original location next,
then matching records in registered output folders.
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
`board_bodies`, when present, names the electronics module bodies mode used (`"standard"`, `"file"` or `"none"`). It is omitted for non-board conversions and when the module rejects the selected mode; a report note explains that the module default was used.

Circuit board mask and variants: `--board-mask conformal|flat` (MCP `board_mask`) selects a solder mask that follows copper (default), or a flat sheet. Advanced › Circuit boards offers Solder mask when the module advertises it. Older modules use their default if the option is rejected.

After conversion, available variants appear on the result card. Choose Convert a variant… to convert one, or pass `--board-variant NAME` (MCP `board_variant`). The module must advertise variant support or list the selected name in its manifest. Reports add optional `board_mask` and `board_variant` strings naming the modes used, and `board_variants`, an array of available names.

`board_mask` is omitted when the module did not accept mask selection.
`board_variant` is omitted for the base design. `board_variants` is omitted when
the available list is empty.

Circuit board results say **Converted** in green and describe the layers and part count listed by the electronics module. They do not offer **Add matching STEP** or a feature-history warning.

Successful board reports may include `board_summary`, a plain description of the board, overlay kinds, and component count listed in the module manifest (excluding the board substrate).

When checkpoint replay locates a partial-history difference, the existing
`history/body-mismatch` loss and feature reason say
the recorded step name and `body differs from the source after this feature`, followed by the measured difference.
When no step can be identified, the reason says the difference is in the whole history. In a Fusion
design whose stored states confirm no step, earlier steps can still stay then, marked
`body_unchecked`: every body they leave matches one of the original's finished bodies.
Where the file stores no body states, that reason also says why no earlier step could be confirmed.
Steps whose bodies match the original's finished bodies stay instead, without this loss, and
`verification.reason` says `the bodies they make match the original's finished bodies`; see
[Steps before an assumed one](history.md#steps-before-an-assumed-one).
In a Fusion design, a step of a partial history is also compared with the state Fusion stored
after it: both corners of each body's box, its volume, and its center of mass. Steps are left unchecked where the file stores no state, where cadmpeg reports that it
inferred the state, and where a body can't be measured. A step that differs stops the history
after the last step that was compared without a conflict, with the same loss and reason. The
reason also names the first step in between that could not be checked. A later step that agrees
doesn't excuse a difference. A pattern, a mirror, or an import of several bodies can be stored
without its last changes, so a difference there counts only if the next step compared differs
too. Otherwise that step stays, marked `body_unchecked`, and the reason states the difference.
A step after which one rebuilt body holds several separate bodies of the source can also stay, when
their box, volume, and center of mass agree taken together and the finished bodies don't differ. That
step and every later one are marked `body_unchecked`, and the reason names the step.
A join, cut, intersection, or hole that changes nothing in the replay, while the states before
and after it show a changed body, stops the history at that step with the same loss. Its reason
says `changes nothing in the rebuilt design, but in the source it changes a body's volume`.
An unchecked step stops nothing by itself.
A reason that says `the result could not be prepared for verification`,
`the final solid could not be prepared for comparison` or
`the steps could not be prepared for the comparison` goes on with the cause after a colon:
`Dutchman could not write the design for the check`, with why, or what SolidCraft said when it
rebuilt the result, such as `SolidCraft refused feature "Combine1"`. The cause is one line of
limited length, and file paths in it are replaced by `a file`.
When only the whole replay differs, the history stops after the last step that was confirmed.
The conservative removal boundary does not identify the step that caused the difference.
Earlier edits remain only when their source checkpoints pass: each stored body center has a
measured replayed body within tolerance. A checkpoint that is missing, whose replay fails, or
whose replayed bodies lack a center or box stops the history with a `Degraded` loss coded
`history/checkpoint-unverified` and the reason
`source checkpoint could not be verified after this feature`.
At any checkpoint, an explicit measurement error naming a source body from a stored
base import at or before that checkpoint leaves that body unchecked instead of blocking the feature. Measured bodies
must still match stored centers. Each unchecked body produces a `Degraded` loss coded
`history/checkpoint-body-unchecked` naming the body and SolidCraft's reason.
Errors on rebuilt bodies still stop the checkpoint; final-design verification is unchanged.

Electronics modules may add `board_model_sources`, an object with all eight unsigned counts: `embedded`, `file`, `project`, `kicad`, `user`, `standard`, `board`, `missing`. Each count is capped at the package placement limit. `board_missing_models` lists bounded `designator`, `footprint`, and `link` strings with optional `fallback: "standard"`. `kicad_install_found` is a boolean; optional `kicad_version_used` is a string of at most 128 bytes. These fields are absent with older modules. Missing-model lists are bounded by the package placement limit, strings by 4096 bytes.

Circuit board bodies now default to `file`: preserve the board’s own models and use stand-ins only where models cannot be found. Restore the previous behavior with **Part bodies: Standard** or `--board-bodies standard` (MCP: `board_bodies: "standard"`). Cards list stand-ins with their reference, footprint, and expected model path.

A module’s `missing_models[].fallback: null` is accepted as an absent fallback and omitted from `board_missing_models`. Other fallback values must be `"standard"`. A row may also carry `partial` (true or false), which is kept; any other field a newer module adds to a row is dropped from `board_missing_models` instead of refusing the board, and an Info note names the fields that were ignored.


Onshape fetch reports additionally include `assembly_step_note` (string or null):
a plain explanation when the optional assembly STEP could not be fetched or saved.
Bundle success is independent of this optional export.
`assembly_step` (path string or null) identifies the assembly STEP sidecar written by
this fetch, when available. It is an attachment rather than a conversion input.
Onshape fetch errors use `onshape/host-mismatch` when API keys belong to a different
host from the link. The message names both hosts and `calls` is zero.

When all decode check errors are geometric consistency findings in stored history-body
nests, Dutchman leaves out only those stored states. Each affected history step gets a
`Degraded` loss at stage `project`, with the feature identity as `subject` and the total
number of affected steps in `message` ("N history steps' stored states left out"). These
notes have no loss code. History checks needing those states are skipped; final-model
check failures still refuse the design.

When decoded Fusion CADIR contains CAM setups, operations, or tools, conversion reports
`f3d/cam-not-converted`: CAM setups, toolpaths, and the design's tool library were not
converted. The loss detail includes decoded record counts for each kind; these are
record counts, not proof of complete toolpath decoding. No new JSON fields are added.

Independent source sketch features retained outside a part’s body timeline contribute to assembly history counts. Their output links identify the emitted sketch features; suppressed or unwritten sketches do not gain mapped counts.

A mapped sketch with no drawable points or curves carries a non-null
`history.features[].reason` beginning `Empty sketch placeholder:`. This stable
field explains the absence of geometry without claiming the original sketch was
empty. A decoder loss scoped to that sketch supplies its known cause, when present.
When the decoded model provides no cause, it explicitly says the cause is
unknown. The same explanation appears in the CLI history row and the app's
history notes. Consumers must not interpret a non-null reason as a blocked status.

History mapping reports `history/terminal-cylinder-axis`, `history/curved-face-hole`,
`history/through-all-body-unresolved`, `history/face-extrude-object`,
`history/fillet-construction-unresolved`, `history/fillet-edge-ambiguous`, and
`history/thread-unit-mismatch` as
Degraded map-stage losses when these constructions stop editable replay. Their
messages retain the mapper's reason and explain the missing construction evidence.
The imported final geometry and existing history stop are unchanged. These are
additional loss records; no fields or schema versions change.

`history/blend-overlap-unresolved` reports overlapping historical blend edge groups with
different tangent-chain settings. Their combined selection is not proven equivalent, so
Dutchman retains the original final geometry rather than dropping a continuation or
blending an already replaced edge twice.

`history/fillet-construction-unresolved` also covers variable-radius,
curvature-continuous, and weighted fillets.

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

Placed-parts package `models` entries accept an optional `format` string, defaulting
to `step`; supported embedded alternatives are `sldprt` and `sat`. Modules advertise
these via `read_options.accept_model.values` and supply them only when requested
with repeatable `--accept-model`. Currently only `sldprt` is negotiated, matching
electronics PR #255; SAT is accepted by the reader but not requested. Unknown or unreadable model formats produce
existing named model/part losses without refusing the board. No report fields change.

Decoded assembly joint drives that cannot be preserved add individual Dropped notes
with the existing `subject: "joints"`. Each note identifies the joint and drive
position, and the drive name or id when available, even if the joint connectors
cannot resolve. No report fields are added.

Alibre geometry conversion reports `alibre/history.not-supported` as a degraded
loss only when no history rows are written: the geometry is retained, but feature
history, sketches, and parameters are not transferred. When datums, parameters and
mapped features are written as history, a feature that stops the history has its own loss.

Conversion, batch, diagnose, and doctor reports add top-level `version` (Dutchman build version), `commit` (short build hash, or `unknown`), `solidcraft_target` (version string, or null before a target is chosen), `os`, and `arch` fields. Diagnostic JSONL start records include a human-readable `header`, `commit`, `arch`, and `solidcraft_target` alongside their existing version and OS fields.
`commit` is the first seven characters of the `DUTCHMAN_COMMIT` the program was built with
(7 to 40 lowercase hex characters), and `unknown` when the build gave none.

Link records (`dutchman.link/1`) add `options.layers`: an array of
`{"source":"Mechanical 10","role":"silkscreen-top"}` entries, retained in order
for synchronization. An absent field means the original default layer drawing.
The `layers` command forwards the electronics module's
`dutchman.module-layers/1` JSON list, including format, source names,
default drawing roles, types, purposes, and item counts.

For `onshape/response` errors in the Onshape fetch report (including MCP), the
`error` object also contains `call` (a fixed endpoint category), `status` (an HTTP
status number, or null for body/shape/size problems), `problem` (a short fixed
label), and `body` (the reply's kind from its Content-Type header: `JSON`, `HTML`, `text`,
`other`, `unlabeled`, or `cached`; null when no reply body applies). These fields contain no
request identifiers or response body text.

Fetch reports also include `notes` (an array of strings) for non-fatal capture gaps, including the number of references to other documents whose geometry was not fetched. Versioned external Part Studios successfully stored in the bundle are excluded from this count; the report schema and fields are unchanged.

Design-history projection refusals retain their specific reason in feature status
and conversion diagnostics, including unsupported sheet-metal rule field names.

Design history projection retains final body output identities proven by stored states and
reads stored input topology for extrusions and revolves. No report fields change.

Progress events (`dutchman.progress/1`, on stderr) also include `message`, the current
human-readable step with elapsed time. During SolidCraft checking this names the check
and explains that `--no-verify` skips it. This does not change the stdout report.

## Conversion schema stability

Current conversion report schema: `dutchman.convert/1`.

`dutchman.convert/1` is a stable integration contract. Removing or renaming a
field, changing its JSON type or meaning, or changing enum values that readers
rely on is breaking and requires `dutchman.convert/2`. Optional fields remain
conditional on the conversion; failure reports have their documented error shape.
Adding fields is compatible: readers must ignore unknown fields. Adding values
to an enum is compatible only when that enum is explicitly documented as open
and readers are instructed to handle unknown values. Existing enum values keep
their meanings. No blanket promise that all enums are open is implied.

### Conversion schema changelog

| Schema | Changes |
| --- | --- |
| `dutchman.convert/1` | Initial conversion report contract; subsequent fields are additive as documented above. |

`version --json` returns build identity (`version`, `commit`), `report_schemas`
as an array of strings, and `formats` as an array of format descriptor objects.
CLI partial outputs now use exit 3; their existing JSON shape is unchanged.

SolidWorks `sldprt/geometry.carrier-approximated` loss details explain the risk to curved
boundaries and recommend checking the source. They retain cadmpeg's fit evidence. The loss
code, severity, stage, and JSON fields are unchanged; this is not a surface-faceting diagnosis.


Design-history blend radii, chamfer distances, chamfer angles, and tangency weights use the
same parameter binding projection as extrusion and revolution dimensions, for every
input format. A binding uses the parameter's resolved IR value (including a negated
binding) and retains its source name in the projected row's existing
`source_properties.bound_parameter` property. An expression without a resolved value
is refused with the parameter's name; Dutchman does not evaluate it or guess a value.
A binding finds its parameter in whichever design scope states it (the root or a component),
by its id, or by the id without a member-document qualifier (`f3d:<document>@model:...` and
`f3d:model:...`) when exactly one parameter matches. The SolidCraft history writer reads the
bound parameter names from `source_properties.bound_parameter`, for every feature kind.

Datum history projection reports provenance keys retained as notes with Info code
`design-history/native-options-kept`; the subject names the datum and the detail lists
its native option keys. This uses the existing loss fields.

A Fusion canvas or coordinate system in the design history is reported with the Info code
`design-history/body-free-item-omitted`; the subject names the item. Its row in
`history.features` has status `not_needed`. This uses the existing loss fields.

A helical sweep that states native options is projected with them unread, and reports
the Info code `design-history/native-options-unread`; the subject names the feature and
the detail lists the option keys.

Onshape losses may include `onshape/in-tree-reader` (informational): cadmpeg refused
the bundle dialect or capability, and the legacy Part Studio reader was attempted.
The detail includes the codec’s refusal reason, even if the fallback also fails.
When cadmpeg reads an assembly but its rollback evidence is incomplete, that reader takes over
too, and an Info note without a code says so.

The loss code `body.check-failed` has stage `project` and severity `dropped`.
Its subject names the omitted body (its CADIR identity if unnamed); its detail says
`left out: <check> failed; not supported yet`. It is emitted once per omitted body,
only after the retained model passes cadmpeg's checks. Multiple failed checks for one
body are listed together. No report fields are added.

STEP restatement diagnostics use existing `losses` entries, with stage `write` and
subject `geometry`; no report fields are added. A Degraded entry counts closed shells
whose edges are not used exactly twice and the affected edges. An Info entry counts
multi-coedge bounds containing edges with no stated end vertices, whose decoded order
is retained. Counts appear in the human-readable detail, not as structured fields.

Doctor file summaries also include `solidcraft_notice`: a compatibility advisory string, or null when no advisory applies.

Appearance mapping losses under `dutchman/appearance.other` also name omitted source
appearance fields, including shader property keys, textures, and library/material
identities. We retain a complete representable opaque PBR response and report
incomplete, out-of-range, or translucent responses instead of inventing values.
Parts-package parts and overlays retain their defined IOR of 1.5 and SolidCraft
roughness floor of 0.045; their mapped metallic and roughness do not add a loss.
The upstream `step/appearance.reduced-to-base-color` describes the embedded STEP
payload, rather than the resolved looks stored alongside it.

Stored design input topology edge samples may additionally include `curve_kind`
(`line` or `circle`) beside their endpoints, interior point, and tangent. Blend
witness resolution uses this additive field to check a supplied curve category
against the feature's input geometry.

Design input topologies for pinned blend selections may include `selection_at`,
the original pinned anchor (`kind: "pinned"`, with its position in `value`). These
rows have an evaluation-specific id so they remain distinct from the feature's
implicit input topology. The implicit input uses the nearest preceding evaluated
boundary in global design timeline order, across streams and scopes.

Where a design scope stores no evaluation, a blend's `edges` may be `kind: "carrier_edge"`:
`value.edges` lists each pick's witness `curve` (a `line` or `circle` in model coordinates) and,
where the source names it, the producing `feature`.

In the same scopes, the faces of a face offset, move, or deletion, the faces a shell removes, and
the planar `profile` of an extrude may be `kind: "carrier_face"`: `value.faces` lists each pick's
`plane` (`origin` and `normal` in model coordinates) and, where the source states them, the
`curves` around the face, its outward `side`, and the producing `feature`.

Neutral design validation emits `history/validation-issue` informational losses
before attempting feature-local recovery. Their `message` is a JSON object with
`phase` (`initial` or `candidate`), `kind` (the check), `code` (the validator rule),
`names_entity`, `related_count`,
`names_feature_or_pick` (whether an explicit identity or path locates a consumer),
and `owner_ordinals` (zero-based source timeline positions). No source identities
or finding text occur in this diagnostic message. An owner may be inferred from a
missing selection anchor even when `names_feature_or_pick` is false.
`history/validation-recovery` distinguishes unavailable ownership, a failed
candidate recheck, and accepted feature-local recovery. Each step given up is also named in a
`degraded` loss with this code and the subject `step <name>`; its shape is not affected. A sketch,
constraint, parameter, or stored state left out has the subject `design record <name>`.
A `dropped` `model.check-failed` loss counts the records that failed a check and belong to no
single body, such as an unused curve or surface.
Recovery also distinguishes unavailable recipe definitions and failures to
serialize or encode refusal recipes from missing ownership. These failures no
longer report that feature ownership is unavailable. Diagnostic ownership and
recovery use the same attributed issue records.

Extrusion direction refusal text distinguishes an oblique `along` vector by its
angle in degrees from the oriented profile normal, and unsupported direction kinds
by their kind and direction/payload field names. Operand values are omitted from
the kind diagnostic. These reasons use existing history and loss fields; report
schemas are unchanged.

When a through-all hole's target is unread but one rebuilt entry face contains
all resolved positions with the required drilling direction, an `info` loss entry
says "its target face is not stated in the file; Dutchman used the one face at the hole positions".
A single hole written to point out of the material (SolidCraft 0.54 or newer)
accepts a face that faces along the stated direction and keeps that direction.
It is compared with the source result only when it is the last feature that
changes a body. No match or several matches remain feature refusals.
No match or several matches remain feature refusals.

A Creo hole's placed position and direction fix its cut. Where its entry face is named only by
the feature that made it and the plane it lies on, and every position is on that plane with the
direction into it, the hole is rebuilt from the positions without binding the face. The Creo
reader takes the direction of a hole with no entry face from the sign of its stored axis, which
the file does not confirm. If that sense points away from the only body and would remove
nothing, the feature reports `blocked`. A hole whose file states its direction is kept as
stated. A Creo hole with no entry face is shown as the model only when its rebuilt geometry was
compared with the original; otherwise the original stays visible beside the history.
An unread hole body target recovered from a unique input body instead adds an
`info` entry saying "its target body is not stated in the file; Dutchman used the only body at this point".
When the stored states leave bodies out and one stored body has the hole's walls after the step,
that entry says "its target body is not stated in the file, and the stored states leave bodies out;
Dutchman used the one stored body that has the hole's walls after this step".

The Info code `design-history/option-ignored`, with the feature name as subject,
records a typed option ignored because it has no effect on geometry: an
extrude's false outside flag or zero draft, or an extrude's or revolution's
zero profile fit. The report fields are unchanged.
It also records a Solid Edge reference plane that names how it was made (its construction
method, the object that selects the method, or its parent objects): the plane keeps its
stored position, and the link to what it was made from is not kept.

A hole, or an extrude, revolution, sweep, or loft that joins, cuts, or intersects, can lack a
stated target body. If the source also stores no bodies for that point in the history, the step
takes the only body that the earlier steps leave. `losses[]` then holds an
`Info` note with code `design-history/target-body-inferred` and the step's name in `subject`.
The schema is unchanged. The step stops with a reason when the earlier steps leave several
bodies or a sheet, when one of them doesn't say whether it is active, or when another component
builds a body. After a join, cut, or hole that may have left separate pieces, the saved bodies
must show that one piece is left, and a cut or intersection stays unread. The target also
stays unread there when several steps start a body and one of them states no solid, since a
surface could then make up the count of saved bodies. When the source saves a sheet body, one
such step is enough to keep it unread. A
saved body that is not proven to be a solid or a sheet counts as a possible solid, and after a
possible split it keeps the target unread. A later hole also keeps it unread when a join, cut,
or intersection could have split the body. Where only holes could have split it, Dutchman
assumes that no later hole removes one of the pieces completely.

The Info code `design-history/plane-limit-fixed`, with the feature name as subject, says
that an extrude starts or ends at a plane made from other geometry or placement steps. The plane
keeps its stored position; the link to what it was made from is not kept.

The Info code `history/next-end-as-all`, with the feature name as subject, says that a cut
ends at the next face in the source and is written as a cut through everything. A comparison
with the source's bodies confirmed the same shape. The link to the next face is not kept, so
material added behind the cut later is cut too. The report fields are unchanged.

An Inventor sheet-metal Cut converts as a plain extruded cut. Each of its options that is on
adds one Degraded loss at stage `map`, with the Cut's name as subject:

- `design-history/sheet-cut-across-bend`: "Cut Across Bend" is on. Inventor cuts the unfolded
  sheet; the SolidCraft cut goes straight through the folded part.
- `design-history/sheet-cut-normal`: "Cut Normal" is on. Inventor makes the cut's walls square
  to the flat faces; the SolidCraft cut keeps them along the cut direction.

The losses do not say whether this cut touches a bend, and they appear also when the Cut itself
is not projected. An option that is off, or that cadmpeg could not read, adds no loss. The
report fields are unchanged.

The `design-history/native-options-unread` diagnostic also reports unread native option
maps on sheet walls, contour flanges, edge flanges, and their referenced sheet rules.
Those rebuilt features require a successful geometry comparison with the original;
an unavailable or differing replay keeps the original geometry visible.

The Info code `design-history/sheet-metal-assumed`, with the feature name as subject, says how
a base flange, contour flange, or edge flange was read where the source doesn't state a value or
SolidCraft can't keep it: a bend radius taken as the inside radius, a bend relief or neutral
factor that isn't kept, a thickness taken from the document's sheet-metal rule, a thickness side code
read along the profile's lines, or a contour flange with a different width to each side of its
profile written as one sweep from a copy of the profile. One entry is given per reading. The rebuilt geometry must match the original
before the feature is kept live.

Loft native-option maps also emit `design-history/native-options-unread` at info severity.
The subject names the loft, and the detail lists the option keys and states that rebuilt
geometry requires verification. This note does not assert that verification succeeded;
consult the conversion outcome. Without verification, the original remains visible.

A Creo sweep or loft also reports this code. Its record classes, parent features, generated
entities, held sketches, and recipe name record the rows it was read from, so the feature is
rebuilt without them and needs the same verification. A sweep that holds a sketch which
neither its section nor its path names stays unprojected.

A sweep or loft whose source states neither a solid nor a surface is written as a solid when
every saved body is a solid, and reports the Info code
`design-history/body-form-unstated`, with the feature name as subject. It needs the same
verification.

The `design-history/construction-unstated` informational note also applies to 3D
sketches. Its detail is "the source did not state which sketch entities are
construction geometry; they were read as profile geometry". The projected
feature's `source_properties.construction_stated` is `"false"` for these sketches,
as for flat sketches. Internal projected spatial sketch rows also retain a
boolean `construction_stated: false` so path readers can require a proven chain.

The `design-history/no-solid-geometry` informational note identifies a native
feature omitted because its unique, complete, current stored states before and
after are exactly equal and it has no consumers. Its detail is "the feature was
left out because it makes no solid geometry; its complete stored states before
and after are equal". The subject is the feature name.

The `design-history/joint-not-read` loss identifies a joint or rigid group that
the reader typed but could not decode. The step is projected as an assembly joint
row with `source_properties.unread_joint` set to `"true"`, so it does not stop the
part's history, and the history reports it as left out. Its detail is "left out:
this joint can't be read yet. It changes no body, but parts may not sit where the
joint puts them." The subject is the feature name. A suppressed or rolled back step
gets no loss. In an assembly the joint list also names the step, in quotes:
`joint 3 ("Rigid 1"): what it holds together can't be read yet`.

The `design-history/unplaced-plane-left-out` informational note names a datum plane left
out because its position could not be read and nothing in the design refers to it. A
plane that a feature, sketch, or parent list names is still refused, as is one that a
reference the reader did not read could name. Edge selections cannot name a plane.

The `design-history/construction-step` informational note identifies a step left out
because it makes construction geometry only and changes no solid. The subject is the
feature name, and the feature's row has the status `left_out`. The rebuilt part must
match the original before the history is shown. A later step that uses the construction
geometry has the status `blocked`, and its reason names the construction step.

The `history/pasted-body-stored` informational note, with the feature as subject, says that the
bodies of a Fusion Copy/Paste Bodies were inserted as the file stores them, not as a copy of
their source body, and gives the reason. The feature's row is `mapped`; its `kind` is
`base_feature`, or `move_body` when the source body is proven but is available only as the
design ends. The report fields are unchanged.

The `design-history/target-with-copies` informational note, with the feature name as
subject, says that the design names the target body only by the step that made it, and that
the copies a pattern or mirror made of that body are taken as part of it. The report fields
are unchanged.

Sheet-metal source settings on walls, contour flanges, and edge flanges use the
Info loss `design-history/native-options-unread`. Its detail counts unread keys
on the feature and its rule without listing their values. The rebuilt geometry
must match the original before the feature is kept live.

Unsupported design-history operations include their stated native kind or family in the
refusal reason when it is a short label (at most 64 ASCII letters, digits, underscores,
hyphens, colons, periods, or spaces). Other labels keep the original reason.
Feature names and native entity names are not used as kind labels. These diagnostics
do not enable additional rebuilding or change replay, verification, or version checks.


In the projected history, a variable radius is `{"kind": "variable", "stations": ...}` with
evaluated station fractions and radii, the source's interpolation, and, where stated,
`chain_start` as `{"vertex": <id>}` (empty when the source's pick does not resolve to one
vertex). Each sampled input edge gains `ends_vertices`, the vertex ids at its `start` and
`end`. See [history](history.md) for what is converted. Refusals start with
`variable fillets` and carry `history/fillet-construction-unresolved`. No report schema
version changes.

`history.features[].fillet_order_evidence` is optional for two-offset fillets:
`schema convention` identifies order established by CADIR's forward-loop or first-face-set
convention; `none` means it was not established. Absent when that proof was not attempted.
Stored-result faces, or final faces when there is no stored result, cross-check this order.

`history.features[].blend_diagnostics` is an optional array of enum-only four-element
rows: blend kind (`fillet`, `chamfer`), cross-section kind (`offsets`, `radius`, `chord`,
`variable`, `distance`, `two_distances`, `distance_angle`, `unknown`), set kind (`edge`,
`face`, `unknown`), and input edge seed resolution (`resolved`, `unresolved`). Resolution
means the seed identities exist in the feature's composed input evaluation; it does
not mean that all side geometry or the eventual SolidCraft cut was proven. No source
names, IDs, paths, dimensions, or topology are included.

MCP calls refused by `DUTCHMAN_MCP_ROOT` return a tool error with schema
`dutchman.mcp-path/1`, `ok: false`, a null `input`, and the standard failure
message naming the allowed root. Validation happens before tool execution, including
for anonymous diagnostic tools. Calls without this environment setting are unchanged.

The plugin readable report also includes `assembly.summary`, the shared placement headline.

Human report messages use singular or plural nouns according to their counts; JSON field
names and structured counts are unchanged.

A `verification_checks` entry with `kind: "saved_design_replay"` describes report-only
verification of the finished SolidCraft archive. `status` is `complete` or `incomplete`;
`step` names the current check and `reason` explains an interruption, including a time
or memory limit. `checked` and `not_checked` count source features with saved output IDs.
`features` links each `source_id` and `name` to `output_ids` and its verification `status`
(`checked` or `not_checked`). This does not change the feature's conversion status or
output links: a mapped feature remains in the file even when it was not checked.
`checked` here means that its saved replay succeeded, not a new claim of source geometry
equivalence; earlier source-comparison evidence remains available. At most 100,000
feature verification rows are listed; any omitted rows count as not checked and the
report names the work limit. Completed checkpoint batches remain checked if a later
batch or the final opening check reaches a limit. When the saved features are only sketches
and datums, there are no checkpoint batches: opening the finished file once replays them all, and
if that opening does not succeed all of them count as not checked. No verification result rewrites this
finished archive.

An interrupted check also gives an `Info` loss with the code `verification/incomplete` and the
subject `verification`, whose message is the `reason`. When time ran out, that message says
"SolidCraft ran out of time after N s; on a faster or less busy computer it may convert". The
features it didn't reach stay `not_checked`: they are neither verified nor found to differ.

An `Info` loss with the code `verification/out-of-time` says what else was left unchecked because
a time limit ran out: the steps mapped after SolidCraft stopped answering in time, which profiles
of its sketch a step takes, or edges off their faces that may be missing from the list. Its
message has the same sentence. It says nothing about whether the design is right.

The loss code `edge.check-failed` has stage `project` and severity `degraded`. It is
emitted once per repaired edge, only after the repaired model passes cadmpeg's full check.
Its subject names the edge, such as `edge 12`, or gives its whole CADIR identity when two
edges have the same number. Its detail says which copy of the edge was wrong, by how much it
missed the edge's ends, what was dropped, what is used instead, and which check failed, such as
`its curve on face 7 missed the edge's ends by 0.8 mm and was dropped; the edge's 3D curve is
used (check geometry_consistency.pcurve-mapped-through-face-surface-misses)`. When only the
edge's direction was wrong, the direction is reversed and no curve is dropped. Two wrong copies
of one edge are listed together, separated by `; `. The JSON report lists every repaired edge;
the default text output names the first 20 and gives the count of the rest. No report fields
are added.

The loss code `body.check-failed` has stage `project` and severity `dropped`.
Its subject names the omitted body and its owning part when recorded (their CADIR identities if unnamed); its detail says
`left out: <check> failed; not supported yet`. It is emitted once per omitted body,
only after the retained model passes cadmpeg's checks. Multiple failed checks for one
body are listed together. We mark the outcome check as partial even when the retained
bodies pass replay verification. No report fields are added.

When a void in one solid of a SolidWorks part can't be written as a closed shell, we
leave that solid out and convert the others. A dropped `body.voids-not-closed` loss names
the solid and its part, and the result is partial (exit code 3). If no solid remains, the
part is refused as before. If we can't tell which features depend on the missing solid, the
others are written without history and the report says so. Designs that already convert
don't change.

Preflight's existing `detail` field includes observed usage, the ceiling, and
the CLI option for byte, time, feature count, and decoder resource budget stops.
Byte and feature observations can be lower bounds after an early stop. Decoder
resource diagnostics are retained, including fixed limits that CLI options
cannot raise. No fields or reason codes change.

### Missing geometry

`missing_geometry` is present when the written design lacks faces or bodies that the source
has, or has a solid whose volume clearly differs from the source's. `ok` is then `false`, `verification.status` is `partial`, the `reason` code is
`missing_geometry` (unless parts are also unplaced), and the exit code is 3.

| Field | Meaning |
| --- | --- |
| `message` | What is missing, in words. It names the first three parts and counts the rest. |
| `parts[].name` | The part. |
| `parts[].message` | What is missing from this part. |
| `parts[].missing_bodies` | The missing bodies that SolidCraft named, each with `name` and `reason` (`faces_do_not_fit`, `solid_not_closed`, or null). Empty when it named none clearly. |
| `parts[].faces`, `parts[].faces_missing` | Faces in the source, and how many of them the result lacks. Faces we couldn't read are included. |
| `parts[].edges_unread` | Edges whose curve we couldn't read, when SolidCraft didn't check the result. |
| `parts[].solids`, `parts[].open_solids`, `parts[].solids_without_volume` | Solids in the source, how many open as open surfaces, and how many SolidCraft can't measure a volume for. |
| `parts[].bodies`, `parts[].bodies_missing` | Bodies in the source, and how many the result lacks. |
| `parts[].preview_size_mm`, `parts[].written_size_mm` | X, Y, and Z size of the mesh the file keeps for the screen, and of the result, when a side of the first is longer by more than 1% of its diagonal (at least 0.01 mm). Otherwise null. |
| `parts[].preview_area_mm2`, `parts[].written_area_mm2` | Area of that mesh, and of the result, when the first is more by over 2% of itself. Otherwise null. |
| `parts[].stated_area_mm2` | The area saved in the file, when it agrees with `preview_area_mm2` and not with the result. Otherwise null. |
| `parts[].volume_differences` | Solids with every face whose volume isn't the source's: `body`, `written_mm3`, `source_mm3`, and `source` (`stated_volume` or `display_mesh`). |
| `parts[].checked` | `false` when SolidCraft didn't open the result, so only what we read is known. |

The opened result decides. Faces that SolidCraft merges or splits are not missing when every
solid is closed and, where the source states a volume, has that volume. A surface body can't
close, so the surface bodies are compared on their own: together they may open with fewer faces
only by as many as can be merged, that is, neighboring faces on one surface that share an edge.
When that is all that is wrong, `faces_missing` counts the surface faces gone beyond that. When
they can't be compared, the loss `geometry/faces-not-compared` says so. In an assembly, the faces
of all placed surfaces are first compared together; when too many are gone, the parts with
surface bodies are opened one by one, within the time of the opening check, and each is reported
by its own count. When every one of them is whole on its own, the `Degraded` loss
`geometry/assembly-faces-missing` says how many surface faces the assembly lacks; where closed
bodies may hold them, `geometry/faces-not-compared` says that instead. Solids and parts that
are left out by name count in `message` and are listed under `losses`; a part file that was not
found does not make the result partial.

A part that is clearly smaller than the file's own preview, in size or in area, is incomplete
even when everything we read is there: we didn't notice a body in the file. The preview fields
are set only when nothing else says what is missing. The preview follows curves with short
straight lines, so it is never clearly larger than a whole part. We leave the comparison out when
the preview may show something else: another configuration, hidden or surface bodies, a whole
assembly, a part that is turned or moved against it, or an older state of the part. An area or volume saved in the file can be
older than the part, so by itself it never makes this comparison fail.

Faces and edges that we couldn't read always give a loss with their count, with the code
`geometry/faces-not-read` or `geometry/edges-not-read`, even when the opened result is
complete.

### Edges off their faces

SolidCraft measures how far a body's edges lie from its faces' surfaces when it reads imported
geometry. The surfaces may be slightly wrong where they do, although every face is there.
`edge_gaps` states the measured distance; the tolerance the source file states plays no part.
SolidCraft up to 0.70 states the tolerance it gave such an edge instead. Below 0.5 mm that is three
times the distance. From 0.5 mm it can be as little as 1.5 times the distance, so `edge_gaps` then
has the largest distance the tolerance allows.

| Largest distance | Result |
| --- | --- |
| Under 0.01 mm | Nothing is said. |
| 0.01 mm or more | An informational loss with the code `geometry/edges-off-faces`, and `edge_gaps`. |
| Over 0.1 mm and over 0.2% of the body's box diagonal | `ok` is `false`, `verification.status` is `partial`, and the exit code is 3. |

The `reason` code is `edges_off_faces`, or `missing_geometry` when faces or bodies are also
missing; its `message` then has both sentences. Where a design's feature lists only its first
warnings, the CLI reads that STEP import again for the whole list. A host that runs SolidCraft
itself, such as the plugin, reads only the warnings listed.

### Volume compared with the source

When SolidCraft opens a part, we compare the volume of each solid with what the source file says
of it. For a single part this adds no evaluation, and nothing is compared with `--no-verify` or
without SolidCraft. Two references count:

- A volume that the file states for checking a transfer (a validation property), for exactly
  the solids we read.
- The file's display mesh, when it is closed, has one mesh for each face, meets every corner we
  read, and belongs to the active configuration.

A saved mass property is not a reference: the file doesn't say whether it is older than the last
edit. For a mesh, the allowed difference grows with what its facets cut off curved faces, so a
small error on a coarsely meshed curved part can go unnoticed. A part already reported as
missing geometry gets no second record here. `geometry/shape-not-compared` is also given when
the file has a reference, but SolidCraft didn't open the result or couldn't verify the history.

In an assembly, each distinct part with a reference is compared. A part is first looked for in
the opening of the whole assembly: it is right when there is a solid of the same volume and box
sides for each of its solids in each placement, and no other part could claim those solids.
Where the box says nothing, the volume alone counts: for a placement turned by an angle that
isn't a multiple of 90 degrees, and for the stated volume of a part with one body. That needs no
further evaluation. Any other part is opened once by itself, within the time of the opening
check, and compared as a single part is. This happens for a part with one stated volume for
several bodies, and can happen for right parts that share their volume with a part that
differs. A part that isn't
compared is neither called right nor wrong: one `geometry/shape-not-compared` loss names all
such parts, grouped by reason. Among them are a part with surface, wire, or hidden bodies, a
part SolidCraft ran out of time or memory to open, and a part whose mirrored copy couldn't be matched
in the assembly.

These codes use subject `geometry` and stage `solidcraft`:

| Code | Severity | Meaning |
| --- | --- | --- |
| `geometry/volume-differs` | Degraded | A solid's volume clearly differs from the source's. The detail has both volumes, and `missing_geometry` lists the solid. |
| `geometry/shape-not-compared` | Info | The file has no reliable reference; the detail says why. The exit code doesn't change. |
| `geometry/mesh-size-differs` | Info | The display mesh has another size than the converted solid, so the mesh may be older than the model and the volume was not compared. The exit code doesn't change. |

### FreeCAD relationship losses

These additive codes use stage `map`, severity `Dropped`, and the source object name as
the subject. They describe omitted relationships, even when stored geometry converts.

| Code | Detail left out |
| --- | --- |
| `freecad/sketch-reference` | Associative external geometry or carbon-copy sketch references. |
| `freecad/spreadsheet-layout` | Spreadsheet grid, formatting, and text cells; numeric parameters can still convert. |
| `freecad/expression-binding` | Source bindings the decoder does not resolve; supported formulas and saved scalar values can still convert. |
| `freecad/assembly-workbench` | Assembly3 or Assembly4 solver and attachment behavior; stored link placements can still convert. |

Reports retain these rows even when a document has no convertible geometry. The failure
message then includes the named omissions rather than only a generic geometry error.

### Loss-code vocabulary

Dutchman-defined loss codes are described throughout this reference; the tables
below cover the remaining mapping and writer codes. A code identifies a cause;
read its `message`, `level`, and `stage` for the affected object and outcome.
A loss may have a null code when only a human-readable explanation is available.

| Code | Meaning |
| --- | --- |
| `camtools/tool.approximated` | A tool uses an approximate CamCraft representation; the message lists the differences. |
| `camtools/tool.field-not-carried` | Source tool fields have no CamCraft equivalent and are omitted. |
| `camtools/tool.holders-not-converted` | Standalone holder entries are not converted into tools. |
| `camtools/tool.not-represented` | The tool cannot be represented and is omitted from the library. |
| `camtools/tool.note` | Additional information about a converted tool. |
| `camtools/tool.renamed` | A duplicate tool name receives a unique name. |
| `history/cut-off-by-custom-feature` | Not emitted yet, because custom features are not supported. |
| `history/frozen-step` | A feature that can't be rebuilt is kept as the body the file stores right after it; later features build on that body. |
| `history/adjust-pattern-imported` | A pattern that recomputes each copy (Fusion's Adjust) is kept as its stored result, because equal copies aren't proven. So is a pattern or mirror of a step SolidCraft can't repeat, because that step is such a pattern or one replaced its bodies. Later features build on those bodies. |
| `history/blend-listed-edges` | SolidCraft couldn't continue a fillet or chamfer along the tangent edges next to its picks, so it runs on the listed edges only. |
| `history/sheet-side-from-body` | The side of its sketch on which a flat sheet lies comes from the saved body, because the file doesn't state it. |
| `history/visiting-step-left-out` | A step of another component changes this part and is left out of its editable history. |
| `history/visiting-step-unmatched` | Steps of other components that change this part are left out, because the history with them couldn't be shown to match the original bodies. |
| `onshape/history.parameter-not-projected` | A setting of an Onshape feature isn't read; the feature isn't rebuilt from it. |
| `onshape/split.consumed-tool-retained` | An Onshape split uses up its tool, but the reader still lists the tool as a body. |
| `history/omitted-solid` | A feature that makes a solid left out of the design (for example, one whose void can't be written as a closed shell) is left out of editable history. |
| `history/point-end-fixed` | An extrude that ends at a point in the source ends at a fixed distance in the design, and no longer follows the point. |
| `history/faceless-body-left-out` | Stored geometry with no solid or surface is left out of editable history; a later step that uses it stops. A stored mesh or subdivision cage, or a body whose faces were not read, still stops the history. |
| `history/split-face-left-out` | The split-face feature is left out of editable history. |
| `history/split-options-unread` | A body split's native options were not read; exactly one rebuilt result matched the bodies recorded after it. |
| `history/k-factor-unchecked` | The file doesn't say for certain the K-factor of a sheet-metal step's bends. It changes only the flat pattern, so no comparison of the folded body can confirm it. |
| `history/step-component-assumed` | The file doesn't say which component a step belongs to; it is in this one by its place in the file or by the bodies it changes. |
| `history/thread-face-resize-unproven` | An equivalent resize of the threaded face has not been proven; editable thread mapping is not supported yet for this selection. |

OpenSCAD conversion uses these codes:

| Code | Meaning |
| --- | --- |
| `openscad/color-mixed` | A combined result has differing colors that cannot all be preserved. |
| `openscad/customizer-comment` | Customizer comments are not carried into the design. |
| `openscad/empty-solid` | An operation produces no writable solid. |
| `openscad/exact-curves` | Curves are written exactly rather than using OpenSCAD's faceting settings. |
| `openscad/extrude-scale` | The extrusion's scale is not supported yet. |
| `openscad/extrude-twist` | The extrusion's twist is not supported yet. |
| `openscad/flat-shape` | A 2D shape has no standalone solid representation. |
| `openscad/hull` | Convex hull mapping is not supported yet. |
| `openscad/include-refused` | An include is refused by the include policy. |
| `openscad/library-missing` | A referenced library cannot be found. |
| `openscad/minkowski-sum` | Minkowski sum mapping is not supported yet. |
| `openscad/non-rigid-transform` | A transform cannot be represented as a rigid placement. |
| `openscad/parameter-expression` | A parameter expression cannot be preserved as an editable expression. |
| `openscad/parameter-flag` | A Boolean variable is written as the numeric parameter 1 or 0. |
| `openscad/parameter-not-numeric` | A nonnumeric parameter cannot become a design parameter. |
| `openscad/parameter-renamed` | A parameter receives a compatible, unique name. |
| `openscad/pattern-expanded` | Pattern instances are expanded into separate operations. |
| `openscad/pattern-too-large` | A pattern exceeds the supported instance limit. |
| `openscad/polygon-invalid` | Polygon construction is not supported for the supplied points or paths; see the message. |
| `openscad/polyhedron` | Polyhedron mapping is not supported yet. |
| `openscad/projection` | Projection mapping is not supported yet. |
| `openscad/revolve-crosses-axis` | A revolve profile crosses its axis and cannot be mapped. |
| `openscad/special-variable` | An OpenSCAD special variable is not carried as a design parameter. |
| `openscad/target-too-old` | The requested target version does not support the operation. |
| `openscad/unsupported` | The operation has no supported mapping yet. |
| `openscad/unsupported-dropped` | An unsupported operation is omitted. |
| `openscad/unsupported-kept` | Supported child geometry is retained without the unsupported operation. |

Reader and STEP exporter losses from cadmpeg retain their upstream codes and
messages. These are open families: `f3d/…` (Fusion), `inventor/…` (Inventor),
`sldprt/…` and `sldasm/…` (SolidWorks), `solidedge/…` (Solid Edge),
`freecad/…` (FreeCAD), `onshape/…` (Onshape), `alibre/…` (Alibre),
and other codec prefixes identify source-reading or projection gaps.
`step/…` identifies STEP reading or restatement losses. For example,
`geometry.carrier-not-written` under a codec prefix means a geometric carrier
could not be written. These families can gain codes when the cadmpeg pin changes;
use the message to identify the specific limitation and affected object.

The OpenSCAD evaluator also creates `openscad/<kind>` from its loss kind:
inspect the first 48 characters, lowercase ASCII letters, keep ASCII digits,
replace runs of other characters with a hyphen, and trim leading and trailing
hyphens. An empty result becomes `openscad/unsupported`. For example, `hull`
and `Minkowski sum` become `openscad/hull` and `openscad/minkowski-sum`.
These codes identify evaluator operations or limitations described by the message;
the fixed OpenSCAD writer codes above describe how the evaluated result maps to
the output design.

`losses[]` holds an `Info` note with code `design-history/target-body-inferred` when a step's target
body can't be identified or isn't stated, and Dutchman tried the only body there is. `subject` is the
step's name. The step's own status says whether the finished shape confirmed it.

Assembly feature totals retain projected source steps that no part reports. Each has a
`reason` and no output ids. A shape step has `status: "blocked"`, and its presence prevents
a complete-history verdict. A sketch or datum that no rebuilt step uses has `"not_needed"`,
and a step suppressed in the source or changing no geometry has `"left_out"`; neither changes the verdict.

The `history/extrude-start-profile` informational loss code reports a translated
fixed profile helper sketch. Source sketch constraints are not copied. Internal
source result samples are removed before rendering and are not document fields.

Sheet profile picks can retain proven sketch regions rather than expanding to the
whole sketch. Unproven sheet boundaries produce a `blocked` feature with a reason;
earlier editable sketches remain in partial history even when no earlier feature
builds a solid. This adds no report fields.

Decoded geometric sheet boundaries retain trimmed parameter ranges after bounded
line/arc carrier and loop closure proofs. Failure remains a blocked feature with
its reason; no report schema fields change.
Fragment split-count failures use the existing feature `reason` field. The reason
names the sketch and the curve's one-based position in its decoded entity list,
then states the expected and found split-point counts. Internal curve identifiers
and archive paths are omitted. No report fields are added.

`design-history/expression-evaluated` is an informational diagnostic naming a bound parameter
whose missing number the consumer evaluated from a neutral expression. It does not indicate a
stored source value; `bound_parameter` continues to name the editable binding. An evaluated value
must have the unit its field takes (a length, an angle, or a plain number for a count, a weight, or
a fraction); otherwise the feature is declined with a reason that names the parameter.

A datum plane rebuilt from its complete stored frame despite unread definition members
reports `design-history/datum-members-unread` at `Degraded` level. The warning says
that part of the definition was not read; it does not claim the construction was solved.

Resolved design sketch blocks expanded into ordinary editable entities report the
informational loss code `history/sketch-block-expanded`. Their projected sketch
feature's existing `source_properties` map includes `block_expansion_note`, stating
that the target stores expanded geometry without a reusable block definition.
Unresolved placement or unsupported internal constraint placement retains the named
sketch refusal.

A projected extrude face termination with an offset may include `offset_kind`: `"distance"`
when the face is offset along its own normals (CADIR LimitOffset::Distance), or `"translated"`
when it is moved along the travel (CADIR LimitOffset::Translated). The offset is positive farther
along that side's travel in both cases, whichever way the face looks. An offset from a curved
face is kept only when the rebuilt result matches the source's body. A `to_plane` termination for a pinned face may include the same
`offset`, from the stated plane, which has to be parallel to the profile. On either
termination, `offset_side: "unsettled"` means that the source gives the size of the offset but
not its side: its sign says nothing, and only the stored result can settle it.
