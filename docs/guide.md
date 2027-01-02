# Getting started

On GitHub, this guide describes the development version, which can do more than the released one. Every
download includes the guide for its own version.

Use `dutchman --help` to list commands and `dutchman <command> --help`
to read the command’s arguments and options.
CLI help wraps descriptions within 100 columns, including when `COLUMNS` is unset.

Converted `.sc` files use neutral embedded STEP PRODUCT ids (`root` and stable
`product-<n>` ids in file order), keeping product names unchanged. Partial history
imports are labeled **Rest of the design**. Source names and hashes in
`dutchman.json`, and parameter names, remain unchanged.

Large-design conversion streams container JSON while writing. Decoder memory
limits still apply.

With verification enabled and a SolidCraft CLI available, conversions targeting SolidCraft 0.51 or newer include a Parts library picture when rendering succeeds.
When it doesn't, the report gives SolidCraft's reason, such as too little free memory; open and save
the design in SolidCraft to create the picture.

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
default window’s controls in view. The version number sits on the same line as the app name,
in smaller muted type on the same baseline. Estimate values in commands, tools, and JSON reports are unchanged.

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

Every sketch constraint loss, for any format, names the constraints it drops: `#N` is the
constraint's position in the sketch, followed by its source name in double quotes when the
source gives one (an Inventor dimension is named by its parameter, such as `#4 "d3"`). Use
these to find the constraints to add again in SolidCraft.

The desktop app also accepts pasted files, paths, Onshape links, and confirmed HTTPS
downloads; see [pasting files and links](desktop.md#paste-files-and-links).

The desktop drop zone lists CAD programs on its first format line and circuit board
programs on a second line. The board list comes from the installed Electronics module,
so new readers appear automatically after a module update and app restart. If the module
cannot answer, Dutchman shows the bundled list; without a module, it omits the board line.

A dropped file that is not a supported design, or a folder with no designs in it, is named
in a line under the list and left out; the other dropped files are still added.

**Onshape connected ✓** opens the account dialog with the document link field.
This adds no CLI flags, MCP tools, or report fields.

Desktop Onshape jobs keep the `.onshape-bundle` beside the `.sc`; **Show bundle**
reveals it and **Send to Dutchman** opens private report review with it attached.
To share a document with us, send the .onshape-bundle; never send your keys.

Fusion canvases and coordinate systems in design history are reported as `not_needed`
for the body, so later features can rebuild. The report says these reference items
were left out. A feature that needs an unresolved reference to one still refuses,
naming the reference; a resolved placement or axis continues through the usual checks.

Features whose source records that they changed no geometry are reported as `left_out`
with reason "changes no geometry in the source"; later features can keep editable history.
When Dutchman can't rebuild such a feature, the reason also says why.

If a reader supplies only CADIR v11 design history, the final geometry is kept and
the report says its ordered selections and evaluation states are not mapped yet.
See [the port audit](cadir-v11.md) for the pinned reader contract.

Local Onshape bundles (`.onshape-bundle`) convert through the same command:
`dutchman convert bracket.onshape-bundle bracket.sc`. The reader works offline on
a root Part Studio plus its captured Derived studios, including sketch-only bundles
without STEP. Assembly bundles convert with each instance at its saved position, and
fastened, revolute, and slider mates become joints. Supported history includes
built-in-plane sketches, tangent chains, construction-line revolve axes,
counterbore/countersink holes, midpoint relations, assigned variables, and symmetric
blind extrudes. Variables become SolidCraft parameters that keep sketch dimensions,
extrude depths and revolve angles driven. Up-to-next extents map when exact intersections with stored input faces prove coverage
and the first termination over the complete closed profile. Face/cap sketch attachments
need a stored complete frame; unresolved cases report `onshape/history.not-supported`.
Up-to-face extrudes retain their selected planar input face. A face
at a slant to the sketch needs SolidCraft 0.44 or newer as the target. Older targets
retain a named loss and the final geometry. Unresolved selections and unsupported
expressions retain named losses.
Planar up-to-face ends with circular or mixed line/arc boundaries need SolidCraft
0.52 or newer. Fusion also supports starts at those planar faces and resolved
analytic curved ends at that version. A recovered Fusion circular start reports
`history/extent-face-inferred`; review that inferred face in SolidCraft.
Fusion designs saved without design history keep their imported bodies and planar sketches, without inventing a feature timeline.

Fusion body-state changes without a resolved timeline position stop history with a
named reason. They retain the imported final shape until cadmpeg associates those
states with an owning feature; they are not skipped as geometry-neutral records.
Ellipses and elliptical arcs keep editable geometry. Variables keep their units and
expressions, including when conversion falls back to STEP with no usable sketch.
Thin walls from Onshape are not supported yet. The original shape is kept, with
`onshape/extrude.thin-not-supported`.
Repeated ellipse carriers use solved chord endpoints and intersection records to retain distinct trimmed regions.
Asymmetric chamfers explain the missing input reference-face ordering.
Unproven open dividers and exhausted cumulative region-recovery budgets produce
`onshape/history.not-supported` before writing, including with verification off.
Simplify the sketch or split the bundle when the recovery budget is exhausted;
the final STEP shape remains available. Native symmetric distances and parameter
fallback defaults stay unchanged.

Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry.

Holes ending at a proven earlier planar cap can retain both an entry countersink and
a drill point. For Fusion Extents To, the cylindrical shoulder reaches the face and
the tip extends beyond it. An unproven target still blocks body-building history.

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

See [Onshape](onshape.md) for editable features, required rollback
responses, and the STEP fallback when a feature is not supported yet.
Bundles marked `consistent: false` are refused; fetch again or use a version link.
Older v1 bundles without consistency metadata still convert. Default-plane sketches
and explicit sketch-region extrudes also accept the API's compressed query records;
ambiguous boundaries retain a specific history loss and the final STEP geometry.
Custom FeatureScript features are not supported yet. The history stops at one with the reason,
and the original shape is kept.

## Public share links

Paste a public Fusion or Google Drive **file** share link into the desktop app's link
field and choose **Add link**, paste it when no text field is focused, or drop a saved
`.url` or `.webloc` link shortcut into the window. The file downloads in the background,
then joins the same queue as local files. Choose an output folder and convert as usual.
URI text drops also work when delivered by a desktop integration. Some desktop/browser combinations do not deliver
raw URL drops through the window toolkit; paste the link in that case.

The CLI accepts the same links:

```sh
dutchman convert 'https://drive.google.com/file/d/FILE_ID/view' -o design.sc
```

Quote links in a shell. With no output path, the CLI writes in the current folder using
the downloaded file's name; an existing default output still requires `--force`.
Project ZIP links use the existing bounded project extraction and batch conversion.

Only public files needing no login work. Google Drive file links use
`https://drive.google.com/uc?export=download&id=FILE_ID`, including Drive's virus-scan
confirmation page. Drive folders and Google Docs documents are not file downloads.
Fusion links from `a360.co` or `*.autodesk360.com` work when the share page exposes a
public download URL or download link. If downloads are disabled or require login,
Dutchman asks you to download the design yourself and drop the file into the app.
Private and expired links get the same plain explanation.

Downloads use HTTPS, a 200 MB cap matching the web app's default upload limit, a two-minute
total timeout across DNS, connection, TLS, and response streaming, and at most twelve
requests. Every redirect and confirmation action is checked before contacting its host.
Resolved addresses must be public unicast: local, private,
link-local, CGNAT, reserved, and cloud metadata destinations are refused, including
IPv4-mapped IPv6 forms. Each connection uses the screened DNS answer without a second
lookup. Drive downloads stay on `drive.google.com`,
`drive.usercontent.google.com`, or `googleusercontent.com` and its subdomains; Fusion
stays on `a360.co`, `autodesk360.com` and its subdomains, or `autodesk.com` and its subdomains. Other download hosts require a manual download.

The original share link is never included in reports or sent to another service as a
referrer. Dutchman uses no browser login or credentials and does not load the page's
scripts, images, or other resources. Downloaded files live in a private temporary folder;
failed downloads are removed immediately. The CLI removes its download after conversion,
errors, Ctrl-C, and intentional exits (including a closed output pipe); the app retains downloads while queued files or result cards need them, then removes
them when cleared or when the app closes. Converted outputs stay in your output folder.

## Ask your assistant about a saved desktop result

A desktop conversion saves `<stem>.report.json` beside its design, including an incomplete
design. `.failed.json` is used when no output was written. Older `.failed.json` reports still
open through the design or the report itself. The app says the design was written and names
what is missing. When items are missing and SolidCraft has not opened the design, the result
says once: "SolidCraft hasn't opened this design yet, so more can be missing than listed here."
A complete design without feature history keeps the "Geometry without history" outcome;
missing history alone does not make a design incomplete.
The saved report uses the CLI's full per-file JSON schema. These reports contain private local
paths. A converted card with losses (and a failed card) has **Ask your AI about this file**: it
copies a short prompt, shown under the button too, naming the original, the design, the saved
report and the run's log. Paste it into an assistant with local file and command access.
It sends the assistant to the installed `AGENTS.md` (or its GitHub copy when absent), which
explains how to read them and the `dutchman` commands to use in a fresh scratch folder. It does
not require a server connection and asks before sending anything. See [desktop usage](desktop.md#ask-your-ai-about-this-file).

## Project inputs

Files whose names start with `~$` are lock files. They are ignored in project planning
and excluded from job, failure, and skipped-file counts.

ZIP directory data and ZIP64 extensible records are limited to 16 MiB each before
the ZIP directory is allocated; entry budgets count every declared entry.
Project ZIPs normalize backslashes to folder separators, then refuse parent paths (`..`),
absolute paths, and drive letters before extracting any entries. Names that differ only
in case are preserved when the filesystem supports them. If an entry's output file already
exists, extraction stops without overwriting it. Refusal messages name the entry.

When an installed electronics module recognizes a ZIP as a Gerber fabrication set,
we send it directly to that module in the desktop app and CLI. We keep the project
archive route for every other ZIP, including when the module is missing, does not
support ZIP detection yet, or cannot answer within its query limit.

Folders and project ZIPs can be passed directly to `dutchman convert` or `convert-all`.
When `convert` receives a folder, it identifies it as a folder and suggests
`convert-all` with the same input and options. Use `--out-dir` in place of
`-o`, `--output`, or a positional output folder with `convert-all`.
The default output is a new `Project (SolidCraft)` folder beside the input. Project planning
selects top-level Inventor and SolidWorks assemblies by their references, converts them
with parts resolved inside the project, then converts parts no assembly uses. Same-name adjacent STEP exports are fallbacks
for failed native conversions; the same holds for files passed by name (`convert-all *.SLDPRT`), in any letter case of `.step`/`.stp`, and a STEP passed along with its native file is not converted twice. See [Project inputs](command-line.md#project-inputs).

Dutchman Convert turns native CAD files into [SolidCraft](https://github.com/tangency-labs/solidcraft)
designs (`.sc`). This page takes you from install to an open design in four steps: install, convert, read the report, and open the result; the
[docs list](../README.md#docs) has everything else.

See the [release notes of the current version](https://github.com/dutchman-cad/dutchman/releases/latest) and the
[changelog](../CHANGELOG.md).

A design stores its geometry compressed, so a large assembly stays small: SolidCraft refuses design files over its limit (256 MB by default).

SolidCraft also limits each STEP import to 512 MB (536,870,912 bytes), before compression.
A restatement over that limit is stored as one import per body in the same design; smaller
restatements are stored as a single import. Splitting does not reduce the memory a conversion
uses. A single body over the limit is refused with its name and STEP size.
If one part alone is too large, simplify it in the source application and convert again.

## Install

- **Mac:** `brew install --cask dutchman-cad/tap/dutchman-convert` for the app, or
  `brew install dutchman-cad/tap/dutchman` for the commands.
- **Windows:** the [per-user installer](install.md#windows-the-installer) adds the app to Start
  and the commands to your user PATH without administrator rights, and updates itself. A [portable ZIP](https://github.com/dutchman-cad/dutchman/releases/latest/download/dutchman-x86_64-pc-windows-msvc.zip) is also available. Or `scoop bucket add dutchman-cad https://github.com/dutchman-cad/scoop-bucket`,
  then `scoop install dutchman-cad/dutchman`.
- **Linux:** [x86_64 AppImage](https://github.com/dutchman-cad/dutchman/releases/latest/download/dutchman-x86_64.AppImage) or [ARM64 AppImage](https://github.com/dutchman-cad/dutchman/releases/latest/download/dutchman-aarch64.AppImage), with [install instructions](install.md#linux-the-appimage).
- **Arch Linux (x86_64):** Download the `.pkg.tar.zst` file from the [current release](https://github.com/dutchman-cad/dutchman/releases/latest) and install it with `sudo pacman -U` and the file's name.
- **SolidCraft plugin:** Install from the SolidCraft Workshop, which picks a compatible build. For SolidCraft 0.55 or newer, download [dutchman-plugin.zip](https://github.com/dutchman-cad/dutchman/releases/latest/download/dutchman-plugin.zip) and use **Install plugin...** in SolidCraft. For SolidCraft 0.52 to 0.54, use the file ending in `-solidcraft-0.52-0.54.zip` from the [current release](https://github.com/dutchman-cad/dutchman/releases/latest) and update it by hand; see [the plugin guide](solidcraft-plugin.md).
- **FreeCAD add-on:** Follow the [Addon Manager custom repository instructions](freecad-addon.md#install) to open other CAD formats in FreeCAD.
- **Any system:** a [release archive](install.md#from-a-release-archive), [Docker](docker.md),
  or [from source](install.md#from-source).

[Install](install.md) has every option, checksums, and the one-time
[first-run approval](install.md#opening-the-app-the-first-time) on macOS. Install
[SolidCraft](install.md#solidcraft-optional-recommended) too: Dutchman uses it to check each
converted history. Dutchman targets SolidCraft 0.69 by default and supports targets down to 0.18.2. Each history is checked on SolidCraft 0.43 and newer, and designs can target versions down to 0.18.2: a feature that needs a newer SolidCraft than the target keeps its original shape, with the reason in the report. Use `--solidcraft-version x.y.z` to choose a target. Partial histories with independent roots require SolidCraft 0.69 or newer to preserve imported body names. Blind holes starting on a datum require 0.60 or newer to preserve their end positions, or 0.69 or newer when they have a drill point; older targets retain the original geometry with a named reason.


A design can hold several modeling timelines, such as two bodies built side by side. Dutchman keeps the
first one editable and imports the shapes of the others beside it, on SolidCraft 0.69 and newer. A step
that uses another timeline's result stops the history there, with the reason in the report.

### With a SolidCraft older than 0.69

A design written for SolidCraft 0.69 needs 0.69 or newer to open. What you get with an older one
depends on the target:

- When Dutchman finds your SolidCraft on the computer that converts, it writes for that release
  unless you choose another target. The file opens in it.
- When the converting computer has no SolidCraft, or the file is for somebody else, name their
  release with `--solidcraft-version x.y.z`. Without it the target is 0.69.

For a target older than 0.69, a feature that needs 0.69 is not rebuilt. The steps before the first
step that can't be rebuilt stay editable. From that step on the part comes in as its final shape,
and the report gives the step's reason; the steps after it say
they follow it. The reason names 0.69 when Dutchman can write that step for it. A step the file stores a body for can instead be kept as a
[frozen shape](history.md#a-step-kept-as-a-frozen-shape), and later steps go on. A design with
several modeling timelines, of which 0.69 keeps the first editable, keeps none of them below 0.69.

## Your first conversion

You need a native CAD file: your own, or one of the small test files below. To see converted
designs first, open the [browser demo](https://dutchmancad.xyz/demo/). It also has a robot arm, the MIT-licensed [fusion2URDF example](https://github.com/Adriaeik/fusion2URDF) (`examples/Assem1_description/Assem1.f3z`): 41 parts and 36 joints you can drive in SolidCraft. Its parts are geometry only, without part history or constraints yet. Dutchman's tests use
small synthetic files that are fine to try: they are in
[`crates/dutchman-core/tests/fixtures/`](../crates/dutchman-core/tests/fixtures/), with
where each came from in that folder's README. None is a real design. `solidworks_cube.sldprt`
is a 10 mm cube; `generated_unit_cube.f3d` and `synthetic_cube.ipt` are the same cube as
Fusion and Inventor files. To download them:

```sh
fixtures=https://raw.githubusercontent.com/dutchman-cad/dutchman/main/crates/dutchman-core/tests/fixtures
curl -fLO "$fixtures/solidworks_cube.sldprt"
curl -fLO "$fixtures/generated_unit_cube.f3d"
curl -fLO "$fixtures/synthetic_cube.ipt"
```

```sh
dutchman convert solidworks_cube.sldprt cube.sc
```

`convert` needs file paths: `-` for stdin or stdout is not supported yet.
Save the input with its original extension and choose an output file such as `cube.sc`.

```text
SolidWorks .sldprt: reads geometry
Estimate: under 0.1 GB (its history can need much more), conversion under a minute; SolidCraft check duration cannot be estimated
Target SolidCraft 0.69 (found 0.75.0; checked with that version, not with 0.69)
converted  solidworks_cube.sldprt -> cube.sc (geometry without history)
dutchman: Info: orientation: Stood up: the format convention says this design is Y-up
Developer details (26)
```

The third line depends on the SolidCraft you have installed. **Developer details** counts the
technical notes this short report leaves out; `--verbose` prints them. The written geometry is
one 10 mm cube (1,000 mm³). The sample has no editable feature history. Check the result in
SolidCraft as [below](#open-the-result-in-solidcraft).

The exit code is 0, and the first line, on stdout, says what was written where: here the
geometry, as this file has no feature history (else `editable history, verified in SolidCraft`
or `editable history, unverified`). After progress updates, the lines on stderr are the loss report, explained
[below](#reading-the-loss-report). Long notes are cut to their first sentence, marked `…`;
`--verbose` prints them whole. An existing file at the output is never
replaced: the design is written to the next free name (`part (2).sc`), and its reports
beside it carry the same number. `--replace` replaces it. If writing fails because the output is read-only, the error names the file
and suggests making it writable or choosing another output. On Linux and macOS,
`--replace` can still replace a read-only file when the folder permits it. Nothing is written when the
conversion fails.

Use `--quiet` or `-q` before or after any subcommand to hide progress lines.
This includes `convert`, `convert-all`, and `diagnose`, and suppresses progress even
with `--verbose` or `--json`. Conversion results and loss reports remain visible;
the volunteer invitation is hidden. Errors still go to stderr in text mode
(JSON mode keeps errors in the JSON report), and exit codes stay the same.

Replacing a design is atomic: a failed conversion keeps the old design.

Inventor attached sheet-metal plates and their bends can keep editable history on an unchanged
L-shaped or notched base. The plate must span one proven straight profile edge at 90 degrees;
see [sheet-metal limits](history.md#sheet-metal). Unproven picks or base perimeters with curved,
open, crossing, disconnected, or collinear edges keep geometry and name the blocked feature.

SolidCraft output accepts `.sc`, `.solidcraft`, and `.solvecraft`; each uses the same container.
Other targets use their own extension.
To get one machine-readable report on stdout instead
of the text, add `--json` ([json.md](json.md) describes every field):

```sh
dutchman convert --json generated_unit_cube.f3d cube.sc
```

```json
{"history":{"features":[],"mapped":0,"total":0},
 "input":{"format":"fusion_archive","format_name":"Fusion archive (.f3d)","path":"generated_unit_cube.f3d"},
 "losses":[
  {"code":"f3d/material.not-transferred","level":"Degraded","message":"Materials and appearances were not carried over.","shown_by_default":true,"stage":"decode","subject":"f3d/material.not-transferred"},
  {"code":"step/attribute.source-record-not-written","level":"Info","message":"7 source attribute records were not written to STEP","shown_by_default":false,"stage":"write","subject":"step/attribute.source-record-not-written"}],
 "mode":"import","ok":true,
 "output":{"format":"solidcraft/23","path":"cube.sc"},
 "schema":"dutchman.convert/1",
 "verification":{"reason":"the design carries no feature history","status":"not_applicable"}}
```

(Printed on one line; wrapped here, with some fields and notes left out.)

SolidWorks parts convert in their saved configuration when its body membership is known.
An Info note counts bodies left out from other configurations and names the saved configuration.

SolidWorks assemblies (`.sldasm`) convert with their external part files. Keep parts beside
the assembly or give `--project DIR` and `--search DIR`. Missing or unreadable occurrences
are reported and left out. Each missing reference names the part, the searched locations,
and how to recover: copy the parts beside the assembly with their referenced names, or zip
the project with its parts and convert the ZIP. Parts that are present still convert.
Unavailable referenced configurations use the saved active
configuration with a Degraded loss. See [SolidWorks assemblies](sldprt.md#assemblies-sldasm).
If no referenced part can be read, the stop message names up to three distinct part files to find.

eDrawings support is new and experimental: compare the result with the original.
eDrawings parts (`.eprt`) and assemblies (`.easm`) convert as flat-faceted solids, with
no feature history. An `.easm` holds all its parts, so it needs no other files. See
[eDrawings](edrawings.md).

Before a history is built, Dutchman checks each extrude's profile region against the
source. When the design's only geometry-building feature is a blind one-sided extrude whose
end face survives in the stored model, the area of the region the extrude sweeps must match
that face's area (within 1 mm² or 3%, which absorbs arcs measured as fine polygons); a mismatch blocks the extrude, and the history stops
there. An extrude whose region cannot be checked this way stays kept and is marked
`profile_unverified` in the JSON report (see [json.md](json.md)).

For an inferred straight-sided region, a unique match of its complete boundary to its own
outward end cap can confirm the selection without a SolidCraft replay. This requires a sole
new-body extrude or a final body that every later operation provably leaves untouched. Holes,
curved or disconnected edges, transforms, or several matching regions still require replay.

When a history stops early, Dutchman compares the kept features with the bodies the source
stores at that point, and in a Fusion design also with those stored right after each feature.
Many files store only the final shape, so the kept features can't be confirmed. The report then
says for how many rebuilt features that holds: they replay, but could be in the wrong place or
have the wrong shape. The imported final shape is not affected.

The final comparison also checks for raised and recessed features that traded places.
Matching volume, area, bounds, and center of mass alone can miss them. When a source
face has no matching face in the rebuilt part, Dutchman compares material on both
sides of it; a face split differently is allowed. Open surface bodies skip this
inside/outside check. If SolidCraft cannot answer, or the sampling limit or time limit
is reached, the history stays unconfirmed with a reason; this alone never rejects it.
This check needs SolidCraft 0.70 or newer. An older version may not answer for every face; the
result stays as it is without the check, and a note says so.

When an inferred sketch region fails the source body comparison, the refusal includes
its measured difference (such as area, volume, or face count) when available. If no
candidate matches, the report gives the closest candidate's failure: the one that passed
the most checks (body count, position, box, volume, area, then surface). This is
diagnostic evidence, not proof that the other candidates failed the same check.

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

Reading a design has a memory limit of its own: half of the memory free on the computer, at
least 4 GiB and at most 32 GiB. A design that needs more stops with a message naming the limit
and the free memory. Close other programs, use a computer with more memory, or export the
design from Fusion in smaller pieces (the designs of a `.f3z`, or a design's components, as
separate `.f3d` files). `--part` does not help here, because the whole design is read first.

History checks stay on by default and fit themselves to free memory. If a second build
will not fit after reading the design, the built file is still written and verification
is reported incomplete with `History check skipped: needs about N GB, M GB free`.
The computer's load never selects a shorter written history. Peak estimates include checking.
The runtime guard uses the same calibrated extra check figure as the desktop estimate,
without multiplying the memory already held by the decoded design.
Geometry-only conversions also check the converted shape by default. Their allowance is
calibrated separately; **Check in SolidCraft** can turn checking off in the desktop.
Use `--no-verify` to keep checks off or `--no-memory-check` to force requested checks.
Desktop Advanced has the matching **Convert and check history even if memory is low**
control. Automatic assembly preparation uses at most two workers and reduces that count
for detailed parts or large retained preparations. See [presets](presets.md).

The desktop shows the same estimate in the file row and starts converting when you press
Convert; see [the desktop guide](desktop.md).

## OpenSCAD scripts

`dutchman convert part.scad part.sc` reads an OpenSCAD script and writes its variables as
design parameters and its solids as editable features, with circles kept exact. Changing a
parameter in SolidCraft rebuilds the features whose dimensions, positions, polygon points or
loop counts depend on it. Constructs with no
SolidCraft feature (`hull`, `minkowski`, `polyhedron`, missing libraries) are named in the
loss report under codes starting `openscad/`. If a script is cut off mid-statement, the
error names the line and column and says the file may be incomplete. Save the complete
script from OpenSCAD and try again. See [OpenSCAD](openscad.md).

## Reading the loss report

Each note leads with one plain sentence: what is missing or different, and what you can do
about it. Notes that change nothing you see (records STEP has no place for or keeps as they are,
an edge tolerance, a timeline folder, a placement statistic of nothing) are left out of the default view. `--verbose` prints every note as
Dutchman wrote it, `LEVEL: SUBJECT: MESSAGE` with the code first in the subject, and the JSON
report always keeps every note, with the sentence added as `summary`
([JSON report](json.md)). A note without a plain sentence yet prints as before. The sentences
live in one table, `PLAIN_NOTES` in `crates/dutchman-core/src/plain_notes.rs`. Beside an
editable history that was not checked, the text report says what "unverified" means (SolidCraft
did not replay it and compare the result with the original shape; it is not a warning that the
history is wrong) and how to check it. The advice follows the report's top-level `verify`: with
`--no-verify` it says to run again without it, with a STEP export of the same design beside the
file; with checking on it never mentions `--no-verify`, and says either that the kept part of a
partial history replayed and matches (the rest is the imported final shape) or that the history
was not replayed and a STEP export of the same design beside the file gives the check something
to compare with.

An assembly's conversion first says how complete it is, under the line saying what was
written:

```text
converted  top.iam -> out/top.sc (geometry without history)
assembly: 18 of 20 placements placed; 2 left out:
  pin.ipt ×2: not found at its stored path or in the project folder /work/Robot
```

Empty leaf parts are counted separately as `placed empty`, and make the desktop and
web result card Incomplete. For example, `67 of 88 placements placed; 13 placed empty;
8 left out` means 13 component placements retain their joints but have no bodies.
A design that places linked components it doesn't contain (a Fusion `.f3d` exported
without its linked designs) is Incomplete too, even when only its own bodies convert: the
card, the report and the batch line say how many are missing and to export the design
from Fusion as `.f3z` (File > Export > Fusion Archive) so they come along.
Designs with only linked components still convert as assemblies: components embedded in
the archive supply their geometry. When the design has no geometry of its own, unavailable
designs remain empty occurrences with a loss explaining how to include them. Designs that
already contain geometry keep their existing placements and report unavailable links.
Each empty leaf adds a Degraded line naming its anonymous part number, as used by
`diagnose` and `--part`. An assembly holder of children is not an empty leaf.

In every format, an assembly with a missing part and nothing left to write (no part holds a
body or a sketch, and the assembly file holds no body of its own) is refused with "none of the
assembly's parts could be found or read", which names the missing files. No output is written.

A design is also refused, with exit code 1, when it would come out empty although its file holds
something: a shape that couldn't be read, a step that makes a body and isn't converted, or parts
with only sketches or only meshes that can't be kept in the assembly. The same goes for a parts
package whose STEP files hold only curves or points. The message says which, and what to do next.
When the assembly's own sketches are written but such a step or shape is missing, the result is
Incomplete (exit code 3). A design whose components are all empty in its
own program is still written with them.

If an Inventor `.ipt` file is truncated or its compound-file header cannot be read,
Dutchman says the file looks incomplete. Open the original in Inventor, save it again,
and retry. The message also keeps cadmpeg's original diagnostic for troubleshooting.

An Inventor, SolidWorks, or Solid Edge assembly that ends with no placed component, no body and no
feature, after the decoder reported a record it could not read (`decode/record.undecoded`), is
refused with that reason rather than written as an empty design; the conversion fails like any
other refused one.
When a solid region becomes an open sheet, a Degraded geometry line counts the
affected regions. Intended surface bodies are not reported as degraded for being open.
When SolidCraft states that a body has no faces and gives it no bounding box, or gives it a box
that is only a point or a line, Dutchman writes its faces as separate open surfaces and opens the
design again. A flat surface is not such a body. The report names the body and how many of its
faces show, and the result stays partial: surfaces are not a whole solid. A body that is stated to
show nothing as surfaces either is left out and named. A body SolidCraft only can't measure is
never taken away: a solid stays as written and is named, and a surface model is written face by
face only when that shows more of it. These need SolidCraft to check the design. Without it, only
a solid or surface body whose written STEP holds no face at all is left out and named. When
leaving bodies out leaves a design with nothing that has a shape (at most sketches), the file is refused instead of written
empty. In each case the report or the message says what to do: export STEP from the source
program and convert that.
Doctor includes these findings and the assembly's placement counts.

Mirrored assembly placements use a shared mirrored copy of the component's geometry;
ordinary copies keep the original. An Info `placements` note counts the converted
reflections. Mirrored copies retain imported geometry only, with a history note when
needed. Non-finite, scaled, or sheared placements beyond tolerance are left out with a
Dropped `placements` note naming the occurrence index and kind. Check those placements
in the source and convert again. Tiny numeric drift is corrected.

A component that is only placed mirrored is in the design only as its mirrored copy. When a
component can't be mirrored, its mirrored placements are left out and named, and the exit
code is 3; if it is placed nowhere else, the component itself stays in the design, not
mirrored.

The count takes in every placement the assembly and its sub-assemblies record, each
sub-assembly as often as it is placed. Each cause names the file and how many placements it
cost. A part not found usually means its project folder is elsewhere: give it with
`--project`, or a library with `--search` (see
[Finding the part files](inventor.md#finding-the-part-files)). `inspect` says the same as
`would place: …`.

Every conversion lists what it could not carry across intact. A design with more than 12
losses, an assembly's usually, gets them by component instead, the design itself first, then
the parts with the most that matters:

```text
losses: 182 in 14 components
  the design: 1 Degraded, 3 Info
  pin.ipt: 1 Dropped
  base.ipt: history flattened (feature "Shell1": a native face reference is not supported yet: cadmpeg does not resolve it to a model face); 2 Degraded, 9 Info
  …
```

`--verbose` prints every line, and `--log FILE` writes them all to a file. In the desktop app,
each part's losses fold away under its own heading, and **Save the full log…** writes them
out.

CLI text logs are separate reports for each run; they are never appended. If a log already
exists, Dutchman keeps it and writes to the next free numbered name: for example,
`--log convert.log` writes `convert (2).log`, then `convert (3).log`. The batch log
(`dutchman.log` in the output folder by default) follows the same rule, including when
`--log` chooses a different path. With `--replace`, the new log replaces the file at
the requested path instead. Copy or rename a log first if you want to keep it there.

Each loss line reads `LEVEL: SUBJECT: MESSAGE`:

| Level | Meaning | What to do |
|---|---|---|
| `Info` | No effect on the geometry. Something was left out that SolidCraft does not use, or the line just says what happened. | Nothing. |
| `Degraded` | Carried across in a weaker form. | Check that part of the design in SolidCraft. |
| `Dropped` | Left out of the design. | Compare with the original; redraw what is missing, or convert again when Dutchman or cadmpeg supports it. |

When cadmpeg's model fails its checks, Dutchman retries with geometry and assembly structure
alone. It removes history, sketches, parameters, and associated design records before checking
again, including parameter links on joints. A `Degraded: history` loss says these were left out
and gives the original check failure. Duplicate parameter names therefore cannot block this
retry; geometry checks still apply.

Repeated stderr notes of the same kind are grouped with a count. `--verbose`, `--log`,
and JSON retain each individual loss. Fusion’s material warning can also appear for a
default material: the decoded model does not establish that no source appearance was lost.

Appearance or attribute bindings for one placed instance or an evaluation state are
left out with a specific loss: Dutchman has no per-occurrence override for them.
Definition-level appearance bindings still color every placement of that definition.

We retain resolved body and face base colors, alpha opacity, and appearance names as
copied look labels. We carry an opaque PBR response only when the decoded appearance
states all three neutral properties: `metallic` (0–1), `roughness` (0.045–1), and
`dielectric_ior` (1–3). We do not invent missing values or clamp native source values. Parts-package parts
and overlays keep their format defaults: IOR 1.5 and a minimum roughness of 0.045.
Native shader properties, textures, library identities, and physical material tokens
have no exact mapping yet; the appearance loss names the omitted fields. A library
name is a label, not a request to substitute a similarly named SolidCraft recipe.
We cannot create a physical material from an appearance without a stated density.
The STEP loss describes the embedded geometry payload; resolved looks stored beside
that payload can preserve more than STEP's base color.

We retry unresolved face appearance points with a finer bounded surface-parameter grid,
including thin rims around holes. We keep points on the exact surface and check them
against the trim loops and boundary clearance; unresolved faces still report a loss.

A Dropped definition-level appearance binding names its body or face target.
“Its target is absent from the decoded model” means no decoded geometry can receive it; “its target exists in the decoded
model but has no placed component geometry” means the target was decoded but is not placed.
Bindings to consumed or removed Fusion geometry have a separate explanation. “Its body has
no geometry the STEP writer can write” means the decoded target exists, but its shape cannot
be carried through STEP. Compare the named part with the source design when reviewing these losses.

Lines from the examples above, in plain words:

- `Info: history: flattened: the design carries no feature history`: the file has no
  history to convert, so the design is the solid geometry alone.
- `Info: step/native.source-record-omitted: 45 source-native records were not represented
  in STEP`: internal records of the native file that have no place in the converted geometry.
  The shape is not affected.
- `Degraded: f3d/material.not-transferred: Materials and appearances were not carried over.`:
  the decoder could not confirm that materials carried over. Set any missing materials
  again in SolidCraft.
- `Degraded: f3d/sketch.dimension-native: 1 sketch dimension retains native operands …`:
  a sketch dimension could not be tied to the sketch geometry it measures. The sketch is at
  the right size, but that dimension may not drive it.

`Dropped` lines name what was left out. For example, a part in an Inventor assembly whose
file cannot be found is reported as `Dropped: <part>: its part is not in a separate file
Dutchman can find`, and the rest of the assembly still converts.

Joint mapping notes use the source's browser name when it has one, such as
`joint "Latch pivot": it joins a component of another design`. Unnamed joints keep
their one-based number (`joint 1`). Duplicate names also include that number, such as
`joint "Latch pivot" (joint 2)`, so you can tell the joints apart.

The first part of a subject such as `f3d/material.not-transferred` is a stable code from
cadmpeg; in `--json` it is the `code` field, which scripts can match on.

Sketch length dimensions keep a named parameter only when its value in millimeters agrees
with the solved sketch. A disagreement keeps the measured literal and adds an informational
note naming the parameter and both values.

Sketch dimensions keep parameter expressions when their operands map, including
point-to-line distances and parallel-line spacing. An equation that names a variable in
double quotes, as SolidWorks writes `"Port1 C"`, keeps that reference. A loss saying a historical thread face
has no input surface geometry means the thread annotation could not be placed safely;
see [Feature history](history.md#feature-by-feature). Check size edits on the editable body
when the result also contains the original imported shape.

Clamped sketch splines with nonuniform spacing or repeated interior knots convert as chains
of exact spline pieces, up to 200 pieces, instead of leaving out the sketch. Periodic
and unclamped splines are clamped first. Uniform splines stay one spline. Endpoints are shared, and
profiles and sweep paths select the whole chain. Constraints that cannot apply to a chain
are left out with an Info message; the solved geometry remains exact. A loft through such a
chain is not mapped yet (more edges in a section would change the lofted surface).

Fusion Remove features leave out a stored body only when no later active feature produces
that body again. This preserves solids re-created under the same body identity.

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
A body split whose file holds options Dutchman does not read stays editable only when
SolidCraft's replay up to it shows which pieces the source kept. Dutchman tries both pieces
and each single piece, and compares each result with the bodies the file records right after
the split: their count, volumes, areas, boxes, and centers. When no later feature changes the
geometry and the file records no such state, the final solids are compared instead. Exactly
one result must match; an Info note then says the options were not read. Without a recorded
state, with no match or several, or with `--no-verify`, the split is refused and conversion
keeps the original geometry. This needs SolidCraft 0.69 or newer; older targets keep the original
geometry with a named version reason.
The new Split history body imports and input-face tools need SolidCraft 0.40 or newer.
Existing Base Feature imports retain their version support.
Older targets keep the original geometry with a named version reason; existing datum-plane splits remain available. Targeting an installed 0.25–0.39 release also shows the usual older-version notice.

A hole can also start or end on a flat face that the source names in the finished part, when
that face is an end of the extrusion just before the hole. Its outline may have straight
edges, circular arcs, or be a full circle. Dutchman compares the outline with the extruded
sketch edge by edge: line ends, and for arcs also the center, the radius, and the way they
bulge. If no end matches, or both do, the hole stays blocked. The hole's position follows its
sketch, or stays fixed when the source gives only a point or an axis, as on straight-edged
faces. A face with any other kind of edge, such as a spline, is refused with that kind named.
Faces with circular edges need a target of SolidCraft 0.40.0 or newer.

A Split that states a setting with an unknown meaning stops with a reason that names the setting.

A hole on a planar face can retain its history even when that face has a rounded corner or
an earlier circular hole. Dutchman checks the source boundary and asks SolidCraft to prove
that face exists before drilling. A placement inside an existing hole, outside the face,
or facing out of it stays blocked with a specific reason; conversion keeps the original
shape. This proof needs SolidCraft replay; when replay is unavailable or disabled, the
original shape stays visible.
This extension requires a target of SolidCraft 0.40.0 or newer; older targets retain the
original geometry with a named reason.

## Open the result in SolidCraft

In the SolidCraft app, use File, Open, or start it with the design:

```sh
solidcraft cube.sc
```

From the command line, `solidcraft-cli eval` opens the design, rebuilds its timeline and
prints its bodies as JSON:

```sh
solidcraft-cli eval cube.sc
```

When source solids exist but SolidCraft cannot evaluate them or measure their volume,
Dutchman keeps the original geometry and reports why the rebuild could not replace it.
Matching bounds or area alone does not prove a solid matches. If no source solid is
available, the rebuild remains explicitly unverified.

Check that `body_count` is what you expect, that no `timeline` entry has an `error` or a
meshing warning, and compare each body's box position, box bounds, `area_mm2`, and
`volume_mm3` with the original design. History position and box checks allow
the larger of 0.01 mm and 0.02% of the larger box diagonal, for the center distance and each
minimum/maximum coordinate; volume and area retain their measuring mesh tolerances.
A face-count difference alone does not establish a defect. An AI agent can do the same through SolidCraft's MCP server: open the design with
`solidcraft-cli mcp --in cube.sc` and call its `measure` tool.

For a source consisting of one solid body with disconnected lumps, verification can
compare the imported pieces together against one replayed body. Every source region
must remain present; their summed volume and area and combined bounds must agree.
Single-lump and multiple-source-body comparisons retain their existing checks. See
[How a history is checked](history.md#how-a-history-is-checked).

Conversion JSON includes `verification_checks` when a final history comparison is attempted.
It records each body's measurements, counts, closure, and center of mass against source
geometry, plus source parameter values and quantity kinds after replay. Geometric, closure
and parameter checks say `pass`, `fail`, or `not_checked` with evidence or a reason. A failed check can cause conversion to retain the
original geometry. Raw kernel face, edge, and shell counts are informational: `info` when equal and
`differs` when unequal. These raw count differences alone never reject a history. Omitted or renamed parameters are `not_checked`. Manifoldness remains explicitly unchecked because
there is no evaluator result proving it. See [JSON reports](json.md#source-comparison-evidence).

Final SolidCraft history verification also requires matching available merged face
counts per body (`merged_faces` in `verification_checks`). Merged edge counts
(`merged_edges`) are informational: mirror and full-turn revolve operations can split
edges differently across SolidCraft releases while preserving the faces and shape.
Face counts merge adjacent pieces of one surface and periodic seams. Bodies with
free-form or mesh surfaces skip merged totals, since equivalent pieces can have different
surface records. Available analytic surface-kind counts (`analytic_faces`) must still
match for planes, cylinders, cones, and spheres. For sources with free-form faces,
explicit analytic counts are minimums, allowing source B-splines to replay as analytic
surfaces. Mesh bodies skip that check too. A face split leaves its pieces apart in the
rebuilt design's merged counts and can be joined in the original's; that is no mismatch when the raw
face, edge, and shell counts are equal. Where the split line lies on the face is not compared, because
no measurement shows it; the report says so beside these counts. Any other mismatch
retains the imported final shape, even when volume and area pass. Raw kernel counts remain
informational.

Which SolidCraft a design is written for, and how Dutchman finds the installed one, is in
[SolidCraft versions](command-line.md#solidcraft-versions).

The desktop app uses one combined update check and prompt for Dutchman, the Electronics
module and the CAD Lifeboat app. Electronics updates are checked automatically under the same
automatic-update switch. See [Desktop updates](desktop.md#updates).

**Settings > Export from inside Fusion and Inventor** installs the export add-ins that run inside
those programs: each row says whether the program and its add-in were found, and **Install Fusion
add-in** or **Install Inventor add-in** downloads the newest release, checks it, and installs it.
See [Export from inside Fusion](fusion.md#export-from-inside-fusion) and
[Export from inside Inventor](inventor.md#export-from-inside-inventor).

**Settings > Privacy** has the one switch for the optional daily conversion counts, which are
off unless you say yes when the app first asks. Turning it off stops sending at once and deletes
the counts not sent yet; **Show the pending report** shows exactly what would be sent. See
[Privacy and network traffic](privacy.md).

**About Dutchman**, at the end of Settings, shows the version, the license, the credits, and what
leaves your computer.

## Supported formats

Run `dutchman formats --json` for the formats this build knows. **Reads** describes
what can be read; **Converts** describes what the output can keep.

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
| Alibre Design part | `.AD_PRT`, `.AD_SMP` | Reads geometry | L4 | Geometry; sketches and extrusions as editable history where they map |
| Alibre Design assembly | `.AD_ASM` | Reads geometry | L4 | Placed components with their grounding, constraints as joints, and configurations, read from the part files beside the assembly; the parts' sketches and extrusions as editable history where they map |
| eDrawings part | `.eprt` | Reads geometry | L2 | Flat-faceted solids rebuilt from the display mesh; no exact curved surfaces, no feature history |
| eDrawings assembly | `.easm` | Reads geometry | L2 | Flat-faceted solids rebuilt from the display mesh, with part placements and names from the one file; no exact curved surfaces, no feature history |
| Rhino | `.3dm` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| ACIS | `.sat`, `.sab`, `.smt`, `.smb` | Reads geometry | L3 | Geometry through STEP; solids and surfaces SolidCraft can import |
| STEP | `.step`, `.stp` | Reads geometry | L8 | Geometry through STEP; solids and surfaces SolidCraft can import |
| Onshape bundle | `.onshape-bundle` | Reads geometry | L4 | A root Part Studio plus its captured Derived studios, downloaded with CAD Lifeboat and converted offline; geometry and editable history where features map; assembly instances at their saved positions; fastened, revolute, and slider mates as joints |
| IGES | `.igs`, `.iges` | Recognized, not converted | – | Import it in SolidCraft directly (File > Import) |
| OpenSCAD script | `.scad` | Reads geometry | – | Top-level variables as parameters and the solids as editable history: boxes, cylinders, cones, spheres, extrusions, revolves, patterns, and booleans, with true circles; constructs SolidCraft has no feature for are named in the report |
| Circuit board | `.PcbDoc`, `.PrjPcb`, `.kicad_pcb`, `.circuit.json`, `.tsx` | Reads geometry with the electronics module | – | Placed parts and flat board layers, through the bundled electronics module (`dutchman-electronics`, bundled with the app and command-line packages; Altium boards and projects, KiCad 4 to 10 boards, Eagle `.brd` (also from Fusion Electronics), IPC-2581 `.xml`, and ODB++ ZIPs; tscircuit boards, `.tsx` built with the tscircuit CLI (`tsci`) when no saved export is available; recognized Gerber fabrication ZIPs) |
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

FreeCAD TechDraw pages are written into the converted SolidCraft design as a drawing (sheets and views), and also convert to DXF (`--to dxf`): page curves, dimensions, annotations, and templates, with unsupported content reported as Dropped.

Fusion tool libraries (`.tools`, `.json`) also convert to CamCraft's `.camtools` (`dutchman library.tools`): tool geometry, holder, and cutting data, with every tool and field CamCraft has no place for named in the report. See docs/camcraft-tools.md.

Output is a SolidCraft design (`.sc`), or, experimental, a FreeCAD rebuild macro (`.FCMacro`, `--to freecad`).
<!-- /formats -->

## Where next

- [The desktop app](desktop.md): presets, estimates, the SolidCraft version, and updates.
- [The command line](command-line.md): options, `inspect`, `contents`, whole folders, watching a folder.
- [Choosing what to keep](presets.md): Fast, Standard, Full, and the memory and time estimate.
- [Formats](formats.md): what converts from each program. The bundled electronics module reads
  Altium `.PcbDoc` / `.PrjPcb`, KiCad 4 to 10, Eagle XML `.brd` (also from Fusion Electronics),
  IPC-2581 `.xml` (revisions B to C), ODB++ ZIPs, and Gerber sets as a ZIP.
- [Feature history](history.md): what maps onto SolidCraft, and what stops a history.
- [Troubleshooting](troubleshooting.md): common problems and diagnostic logs.

## Moved sections

This page used to hold everything. Each part now has its own page:

### Assembly workers

[Assembly workers](command-line.md#assembly-workers)

### Choosing what to keep

[Choosing what to keep](presets.md)

### Homebrew or Scoop

[Homebrew or Scoop](install.md#homebrew-or-scoop)

### macOS: the app

[macOS: the app](install.md#macos-the-app)

### Opening the app the first time

[Opening the app the first time](install.md#opening-the-app-the-first-time)

### From a release archive

[From a release archive](install.md#from-a-release-archive)

### Channels: stable and nightly

[Channels: stable and nightly](install.md#channels-stable-and-nightly)

### From source

[From source](install.md#from-source)

### Docker

[Docker](docker.md)

### Dutchman Web, in a browser

[Dutchman Web, in a browser](install.md#dutchman-web-in-a-browser)

If an upload exceeds the server’s limit, the message names the limit and gives a local
conversion command. See [upload limits](web.md#uploads).

### SolidCraft (optional, recommended)

[SolidCraft (optional, recommended)](install.md#solidcraft-optional-recommended)

### Desktop app

[Desktop app](desktop.md)

**Export from Fusion…** works through CAD Lifeboat, which sets up the Fusion add-in. When the
add-in is missing, the window offers **Install CAD Lifeboat** (its installer is downloaded from
its latest release and checked against the release's checksums) or **Open CAD Lifeboat**, and
a hand-installed exporter keeps working.
See [Export from Fusion and CAD Lifeboat](desktop.md#export-from-fusion-and-cad-lifeboat).

### Options

[Options](command-line.md#options)

### Look before you convert: inspect

[Look before you convert: inspect](command-line.md#look-before-you-convert-inspect)

### List what a file holds: contents

Assembly-owned features and parameters are included under their component paths,
with records already present in child parts counted once.

[List what a file holds: contents](command-line.md#list-what-a-file-holds-contents)

Contents reports what maps for the newest SolidCraft release known to this build,
without looking for or launching an installed SolidCraft CLI.

### Progress during conversion

Assembly conversion progress shows the planned job, the current assembly's parts,
and the current part's feature timeline. The job label separates input files from
planned designs: "Job: file 1 of 1 · design 2 of 5", including the file count for a
single input. Under the Part bar, the step reads "Building history: 0 s" without
repeating the part name. Single-part cards retain their existing step wording.
CLI `convert-all` progress includes skipped files and planning failures as completed
inputs, so its final file count matches the converted, incomplete, failed, and skipped summary.
The job bar weights source features when
available, with one unit for a design without a feature count.

[Progress during conversion](command-line.md#progress-during-conversion)

Conversion refuses an output path that is the input file, including symlink and case aliases
on case-insensitive disks, even with `--replace` or `--force`.
Choose a different output path. For `convert-all`, choose a different output folder
when the output extension matches the input extension; the run stops before writing
any designs, diagnostics, or journal entries.

### Convert a whole folder: convert-all

Read-only output folders or volumes are refused by `convert` and `convert-all` before
conversion starts (exit code `1`). Choose a writable output folder or enable write access
to the folder or volume named in the message.

Batch output names are compared without case on every platform. If two inputs would
write `A.sc` and `a.sc` in the same output folder, the second gets `a-2.sc`;
the report explains the numbered name. Inputs in different output subfolders stay separate.

Files beyond the 10,000-file cap receive failure reports. Split larger batches into
separate folders of at most 10,000 files and run each folder separately.
On Windows, batch output names use a stable safe spelling: replace `: * ? " < > |`
and control characters with `_`. Remove trailing dots and spaces from the stem
and insert `_` after a reserved device name (`CON.sc` becomes `CON_.sc`, including
names such as `NUL`, `COM1`, and `LPT1`). An empty stem becomes `_`. Safe names keep their
spelling. Trailing dots, spaces, and reserved device names are escaped on every platform.
Collisions use the existing numbered-name policy. Each affected batch
conversion report records the original path in `output.requested_path` and explains
the change in `output.note`, alongside the actual `output.path`.

Folder runs in the desktop app and CLI keep paths relative to the input folder:
`in/ProjectA/part.f3d` becomes `out/ProjectA/part.sc`. Designs with the same name in
other subfolders stay separate. When multiple inputs still map to the same output
(for example, two input folders that both contain `part.f3d`), the first keeps
`part.sc` and later inputs get `part-2.sc`, `part-3.sc`, and so on. Names are compared without regard to case, even on
case-sensitive systems: `A.f3d` and `a.f3d` keep separate outputs. This rule
also applies with `--replace`, which never lets two inputs overwrite each other
within a run. The summary reports each renamed output and its requested path.
Linked design companions and desktop reports stay
beside their design. Repeating a run into an explicit output folder reuses those
paths, and a design already there is kept: the new one gets the next free name
(`part (2).sc`) unless `--replace` is set; edited linked companions
are kept and reported as a conflict. Single-file output paths are unchanged.

For ordinary folder runs, both text and `--json` output use the same exit codes:

| Outcome | Exit code |
| --- | --- |
| All designs converted completely | `0` |
| Linked parts are missing, and no design failed | `3` |
| Some designs failed | `1` |
| All designs failed | `1` |
| Nothing to convert (empty folder or only skipped files) | `0` |

Skipped files do not count as failures. A memory-budget refusal uses exit code `2`.
Written designs with missing linked parts count as `incomplete`, separately from `converted`
and `failed`. Their lines name the missing parts and their count, including inside archives
and project ZIPs. Two complete files and one assembly missing a linked part give
`2 converted, 1 incomplete, 0 failed`; the exit code is `3`. If any file fails, the usual
failure exit code takes priority. The per-file JSON values stay unchanged.

When explicitly named files share an output name, the first keeps that name and
later inputs get `-2`, `-3`, and so on before the extension. For example,
`first/part.f3d second/part.f3d` produces `part.sc` and `part-2.sc` in the output
folder. This also applies to `a.step` and `a.STEP`, and with `--replace`.
Each JSON `results` entry maps `input.path` to the actual `output.path`.
Existing files can require an additional free-name suffix.
If no designs are found (the folder is empty or contains only unsupported files),
Dutchman says so and points to `dutchman formats` for supported extensions. The exit
code is 0 when no attempted conversions failed.

#### Select files by extension, glob, or hidden name

`convert-all` has no include/exclude extension, glob, or hidden-file flags.
Pass selected files explicitly, or let your shell expand a glob before Dutchman
runs. Dutchman does not expand quoted glob patterns itself.

For example, suppose `designs/` contains `plate.step`, `bracket.STEP`,
`spare.step`, `notes.txt`, `.hidden.step`, `sub/nested.step`, and
`.cache/cached.step`:

- **Extensions:** in Bash with its default glob settings,
  `dutchman convert-all designs/*.step --out-dir converted` selects exactly
  `plate.step` and `spare.step`. The shell pattern is case-sensitive and
  does not recurse; add `designs/*.STEP` to also select `bracket.STEP`.
- **Include/exclude names:** `dutchman convert-all designs/plate*.step --out-dir converted`
  selects exactly `plate.step`. To exclude `spare.step` from the visible
  top-level STEP files, name the remaining files:
  `dutchman convert-all designs/plate.step designs/bracket.STEP --out-dir converted`.
  This selects exactly those two files.
- **Hidden files:** `dutchman convert-all designs --out-dir converted` selects
  all six STEP files above, including `.hidden.step` and
  `.cache/cached.step`; `notes.txt` is skipped. Dot-prefixed files and folders
  are searched by default. To select just the hidden top-level file, use
  `dutchman convert-all designs/.hidden.step --out-dir converted`.
  To omit hidden paths, pass the visible files you want instead of the folder.

These examples describe Bash's default dotfile and glob settings; other shells
or changed settings may select different files. Use patterns that match at least
one file. A quoted pattern such as `'designs/*.step'` is treated as a literal
input path.

Ctrl+C keeps finished outputs and removes pending output writes. With `--journal FILE`,
run the same command again with the same journal path to resume. An unchanged incomplete
file is reused and still counts as incomplete. A missing part appearing in the search
folders, a changed or removed linked file, or changed search options converts only the
affected assemblies again. Unrelated files do not affect reuse. If we cannot check a
dependency, we convert the assembly again. This also applies to project ZIP members.
Without a journal, repeating the command converts finished files again.

[Convert a whole folder: convert-all](command-line.md#convert-a-whole-folder-convert-all)

`convert` and `convert-all` follow symbolic links passed as file or folder inputs.
Reports keep the supplied path and the link name determines the output name. A dangling
link names its missing target; restore it or choose another input. Link loops fail
without continuing the search. Folder searches skip nested symbolic links to avoid
cycles and duplicate conversions.

Batch workers remove their temporary folders after success, failure, or a forced stop.

### Long Windows paths

`convert` and `convert-all` accept input and output paths longer than 260
characters on Windows, including deep folders and long file names. Use ordinary
absolute or relative paths; you do not need to add a `\\?\` prefix. Quote paths
that contain spaces. Each folder or file name must still fit the filesystem's
component limit (usually 255 characters). If Windows rejects a name or path as
too long, shorten the file name or move the input and output folders closer to
the drive root, for example `C:\CAD` and `C:\out`.

### Watch a folder

[Watch a folder](command-line.md#watch-a-folder)

### Formats

[Formats](formats.md)

### Pilot

[Pilot](pilot.md)

### Feature history and the SolidCraft check

Body moves require SolidCraft 0.45 or newer, and fixed-plane drafts 0.46.1 or newer. These
requirements apply only to designs with a body move or a draft; it does not trigger a general history-loss notice
for older targets.
Dutchman keeps resolved translations
and axis-angle rotations, including explicit pivots, when every selected body has
a proven earlier name. CADIR supplies millimeters and radians; the writer never
infers a transform from final geometry. Unresolved body selections, unresolved
point-to-point motion, and copied body result identities remain blockers. Bodies
available only as final geometry also require a captured pre-move body. Older
targets keep the original final geometry with a named version refusal.

An axial historical cylinder end may be reported as a blind distance from a matching
stored result cap. This preserves the recorded depth rather than retaining the curved
face dependency. Missing or ambiguous cap evidence keeps the named refusal; both the
input cylinder and the reduced result require replay verification (see [History](history.md)).

[Feature history and the SolidCraft check](history.md)

Cosmetic thread conflicts name the designation's nominal diameter and pitch alongside the
secondary numeric values. CADIR thread lengths must be in millimeters; unlabeled inch
values require evidence from the designation. The native decoder converts proven fractional,
numbered, and matching decimal inch sizes to millimeters; decimal nominal sizes with unproven units report
`feature.thread-nominal-unit-unresolved`. ISO metric table designations tolerate decimal rounding and
floating-point unit-conversion noise. UNC/UNF values in millimeters or TPI are checked, and a Unified thread is written for
SolidCraft 0.50 and newer; earlier targets report it. See
[cosmetic threads](history.md) for details. Historical thread selections use the cylinder from their own input snapshot, scoped to one earlier named body. Inch threads explicitly retain the Unified form so SolidCraft rebuilds their designation.

Separate modeled Thread features keep their helical shape in the imported final geometry
and stop editable history. When reached in the timeline, a Degraded `history/modeled-thread-retained` loss
preserves the designation when available and explains that an exact groove profile with tolerance allowances cannot be reproduced by
the target modeled thread. Resolved hand, class and diameters alone do not establish an exact mapping.
The designation remains in the report; no cosmetic face selection is guessed on the
threaded final body. See [thread history](history.md).

One stored sketch loop does not prove a native profile selection when other solid
curves remain, including curves needed by a later trimmed cut. Dutchman requires
source-confirmed inference in that case; otherwise it preserves the final shape
and reference sketches instead of rebuilding extra regions. A later fillet may
therefore be reported behind the earlier unresolved profile.

Contour flanges map when cadmpeg supplies an open sketch chain of lines and arcs, a blind
sweep along the sketch normal to one or both sides, and material on one side. One attached to edges
of a base sheet maps to an edge flange for each bend. Their thickness, bend radius and
supplied K-factor become a sheet rule. Unsupported contour forms keep the original geometry
and report the reason; see [sheet-metal history](history.md#sheet-metal).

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
newer; older targets pick the hole too, so they keep the refusal. When a
native profile selection can't be resolved, Dutchman tries the selected curves and then the whole
sketch, and keeps the feature only when SolidCraft's body check confirms it; the loss
`history/profile-region-inferred` says so. Otherwise the feature stays blocked with its reason.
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

Offset datum planes need no building feature when their support resolves or all their
consumers carry independent resolved sketch placements. Otherwise the history reason
names the unresolved plane reference; resolved skipped planes count as `not_needed`.

Offset faces targeting SolidCraft 0.45 or newer bind their historical face points to the
unique earlier named body in the part's history. Multiple source names for that same body
count as one body. Circular boundaries use points clear of
both outer trims and holes. An offset-face body blocker means ownership is not proven;
when the input holds several bodies, the owner of the faces is named by the one earlier step
that made it, or as the only body left when every other one is named. Two possible bodies are
refused. The original geometry is kept.
Older targets keep the previous point-only representation.
An offset face on an imported body that no step has changed is kept only when each of its
points lies on a flat face of that body; a face whose edges cannot be read is judged by its
plane alone. Otherwise the body is not stored as the step took it, the history stops at the
step, and the original geometry is kept.

Shells require removed faces from their own historical input topology, a resolved
thickness and inward or outward direction, and one earlier named body. A shell input-face
blocker means the source selection or historical boundary is not supported yet; final-body
faces cannot establish which face existed before shelling. A face that the source names only
by its own identity is found by the plane or cylinder that the pick states, when exactly one
face of the input lies on it.

Some files (Creo parts) store no model before a shell and name the removed face only by the
feature that made it. Dutchman rebuilds such a shell when the only step before it that builds
geometry, apart from fillets and chamfers, is a blind extrude of a sketch, one-sided or symmetric, making a new body, and the surface the file
states for the face fits exactly one of that extrude's faces: its end cap, its start cap, or
the side made from one line, arc, or circle. The report says the face was found this way. A
later step other than a hole, fillet, or chamfer, or a surface that fits no face or two
faces, leaves the shell unrebuilt. A Creo file doesn't say which body a step makes, so such a
shell states no body when that extrude sweeps one region: SolidCraft then shells the only body
there is. An extrude of separate outlines makes several bodies, and the shell is not rebuilt.

A body made by a new-body feature is named from the source; when the source leaves it
unnamed, it is named "Body 1", "Body 2" and so on (the first number not yet taken), so later
features can still target it. An extrude stored as a join before any feature has built a
body makes that first body. On SolidCraft 0.50 or newer, a through-all cut can also use
an earlier body named by its unique captured feature result, even without a final-model
output ID. Missing or ambiguous captured identities do not supply a name. A through-all
cut is `blocked` before replay if no earlier mapped feature supplied a usable body name,
with a reason asking for its
body-producing feature to resolve first. Source storage order does not
change replay order: the neutral ordinal controls it.

### Diagnostic logs for unfinished runs

[Diagnostic logs for unfinished runs](troubleshooting.md#diagnostic-logs-for-unfinished-runs)
include UTC time, Dutchman version, and result in automatic filenames. Explicit
`--diagnostics PATH` files keep their chosen path. Reusing a log from another version shows
a notice and still converts. Desktop result cards show or copy their own run's log.

### Troubleshooting

[Troubleshooting](troubleshooting.md)

### FreeCAD output (experimental)

[FreeCAD output (experimental)](freecad.md#freecad-output-experimental)

### Conversion details

[Conversion details](command-line.md#solidcraft-versions)

### Presets and estimates

[Presets and estimates](presets.md#choosing-what-to-keep)

Anonymous diagnostic logs include timed decoder preparation phases and, on failure, the
failure stage and error category. Model check failures add check-code counts and available
referenced curve-kind counts. A geometry-only recovery rechecks the decoded model in memory
only when failing checks involve history, sketches, or parameters; geometry failures stop
without repeating the decode. Fusion archives also record anonymous `member_classified`
timings for nested scanning, layer classification, and reference metadata extraction before
the first member decode starts. See [diagnostic fields](json.md#dutchmandiagnostics1).

## Make a minimum reproduction

When a failing design must stay private, run:

```sh
dutchman repro part.f3d --out reproduction
```

Use a fresh output folder each time. This runs the default SolidCraft conversion with
local diagnostics and writes `reproduction/kit/anonymous.json`, `local-key.json` and
`next-steps.md`. `--json` returns the summary, kit paths, and anonymous content. Exit 0
means the kit was written, including when conversion failed; exit 1 means kit creation
failed. A successful conversion says **no failure to reproduce**.

Only `anonymous.json` is intended for sharing. `local-key.json` maps anonymous ordinals
to your own names and is marked **Do not share**. Follow `next-steps.md` in your CAD
program to rebuild a small design and compare the failure stage and finding-code set.
Temporary conversion output and diagnostic logs are removed after the command returns.
No files are uploaded. Narrowing uses retained CADIR subsets and stops where an independent
subset cannot reproduce the same structured check codes; it does not regenerate features.
The [kit schema](json.md#dutchmanrepro1) describes these limits.

## Rebuild a small failing example

`dutchman diagnose --narrow part.f3d --out diagnosis` now includes a numbered rebuild recipe for
Fusion, Inventor, SolidWorks, and FreeCAD in `diagnosis/diagnose/kit/next-steps.md`. Recipes
use round starting sizes and the signature's options and profile counts. Unknown feature
classes get a generic recipe. An exact match in the release's known-problem list gives a
workaround or next-version fix advice before further narrowing when enough fields are known.

In the desktop app, choose **Diagnose this file** on the failure card for progress, resume,
the recipe, **Check my small file**, and **Make the report**. The report ZIP stays local
and contains the small file's geometry. Review it before choosing to share it.
The [MCP tools](mcp.md#anonymous-diagnostic-tools) provide the same steps for an assistant.

## Check a folder locally

`dutchman doctor designs --out checked --jobs 2 --memory-mb 8192 --json` plans
folders and project ZIPs with the same rules as `convert-all`: top-level assemblies,
their referenced parts, and unused parts. It converts in isolated workers, then runs
part diagnosis. `--memory-mb` is the total converter budget, divided across concurrent
designs; CPU availability caps `--jobs`. `--time-limit 5m` limits each diagnose part.
Run the same command again to resume. Completed checks are reused when the
source and referenced-file metadata, choices, budgets, and matching STEP metadata agree.
Changing an unrelated design keeps completed checks for unchanged designs. ZIP changes
recheck the archive. Unreadable or older saved checks are rechecked automatically;
run the same command again after an interruption. Keep the output outside
the input folder. Default output is a stable sibling named `designs (Doctor)`.

Only `checked/report.json` is anonymous. Converted designs, `local-key.json` and
`private-checkpoints/` stay private. Findings are grouped locally by signature with
counts. A broad error category is a candidate group, not proof of the same defect.
Nothing is sent. Review advisory findings before making a report.

`dutchman diagnose big.f3z --step big.step --out checked` compares stored geometry
against an export of the same design. An unambiguous same-name `.step` or `.stp`
beside a native file is found automatically, including inside a folder or ZIP.
`doctor --step reference.step` accepts a project with one conversion job. Use
`diagnose --part 17` or `doctor --part 17` to record a report target. This does not
change the geometry being compared or replace `convert --part`.

STEP results use evaluated **body numbers**, which can differ from diagnose part
numbers for assemblies and repeated occurrences. Matching uses geometry, placement
and stable order, never names. Results are worst first and contain volume, area,
bounding box, face counts where available, and placement differences. Current
thresholds are 1% volume/area. Bounds/placement allow 0.1% of the body diagonal,
with a 0.1 mm floor and a 0.5 mm ceiling, so a 1 mm move still flags on large bodies.
Face counts alone never flag a difference. Missing measurements are explicit. Checks remain advisory; unavailable comparisons do not count as passes.
No automatic report is sent. The observed false-positive rate for the two
placement-golden assemblies is 0/329 evaluated body rows (0%);
[calibration results and limits](doctor-calibration.md) give the coverage and denominators.
The STEP itself stays local; use the private Discord steps if you choose to share it.

The structural checks also flag `geometry_untrimmed_torus`: a toroidal face without
trim loops sharing a shell with other faces. Review its boundary before reporting a
defect. A whole torus in its own shell is allowed, including a separate cavity shell.
An isolated part cannot be called floating without an independent placement reference;
the comparison checks detect movement relative to stored geometry or a matching STEP.

Every successful SolidCraft result also gets an advisory body comparison against the
source's stored geometry, using the same joint setting and assembly pose as the
conversion. Partial-history outputs skip this comparison because eval
includes intentionally hidden editable bodies; the normal history verification still
runs. A measured replay difference removes the unconfirmed edited body and uses
the imported final shape. The report names the failed position, box, volume, or area
check and its measured difference. Source imports before the unconfirmed edit and
independent sketches remain available. Where supported, SolidCraft writes private
whole-design snapshot pairs for flagged comparisons under `diagnose/preview/`. Their PNGs and staged designs carry
geometry. Review them locally; they are excluded from anonymous tool results.

Memory supervision includes kernel subprocesses on Linux, macOS, and Windows; a stopped
worker stops its process group/tree too. These are sampled resident-memory limits,
not an operating-system reservation. If a worker crashes or the operating system kills it
before writing a complete report, the batch records that file as failed, continues with the next file, and exits with code 1.
For an unexplained crash or kill, the message suggests `--max-memory` or reporting the failure; setting a per-file memory
limit can help stop a worker before the operating system runs out of memory.
The folder planner runs before worker supervision.
Resume fingerprints include resolved external assembly references (up to 10,000 files);
an incomplete dependency inventory is checked afresh.

Real SolidCraft controls on the three published synthetic cube fixtures (Fusion,
Inventor and SolidWorks) produced 0 flags in 3 comparisons against matching STEP.
A planted 1 mm move in a two-instance assembly was detected, and snapshot pairs were
produced. These small controls establish basic behavior, not a false-positive rate
for large assemblies or arbitrary designs.

<a id="report-consent"></a>
In wide windows, **Is there a problem? Is something missing?** stays pinned below the
output controls, even with **Advanced** and output choices expanded. Input and output
controls scroll above it; long report reviews scroll below the question. Narrow windows
keep one scrolling page. **Report this file…** selects that file in the panel, and the
top-bar **Report a problem** opens the same panel.
Partial history says **Partly converted**; geometry-only or flattened results say
**Converted, no history**, in amber. Full history keeps **Converted** in green unless
degraded content needs review.
With one result and compact output controls, the panel sits directly below the steps;
several results or expanded choices keep it pinned and visible.
After a conversion, Step 2, **Choose where to save them**, folds into a summary. Click its folder path or
**Change…** to reopen all output settings. **Clear** removes the designs and results and
restores the expanded settings.

In narrow desktop windows, **Report a problem…** (or **Report this design…** with a result
selected) stays above **Convert** and scrolls to the full numbered cards in the page.
See [reporting a problem](desktop.md#reporting-a-problem).

Report consent is per report. In the desktop app, Discord is the first route, with a row
below the three steps that starts with the small label **Not on Discord?**, then the
**File a GitHub issue ↗** backup button and **Review and send report**
(greyed out until the file finishes); **More** holds AI help and diagnosis. It opens a review for the chosen file
with bundle or summary. A bundle is selected when available; otherwise
only the anonymous summary is offered and selected: version, OS, format, source app and
problem signature only. Converted results use `converted-with-problem` and never
reuse a prior failure bundle. The review displays the exact metadata and sharing choices.
Descriptions are not supported in the anonymous envelope; describe the problem privately
or in the GitHub form without private names or paths. Whole files go privately to Dutchy on [Discord](https://discord.gg/yTcseBEdeu). For files larger than 10 MB, type `/upload` there to receive your own private upload link by DM, for files up to 500 MB. A separate box,
**You may use this report in a public test case**, starts unticked.
Nothing is sent before clicking Send. A report is sent only when a matching receipt
arrives. A temporary failure gets one short retry, then keeps the report locally;
retrying later requires clicking **Retry**, which appears after a failure. A daily cap
asks you to try again tomorrow.
**Review and send report** sends to the cloud inbox after review. **File a GitHub issue ↗** opens the
prefilled public issue form under your GitHub username. Never attach a geometry bundle
there. For a converted result the form asks what differs from the original, without claiming conversion failed.

For the CLI, first make a local preview (always printed as JSON):

```sh
dutchman report --folder reports/converted --report-id f0123456789abcdef --source-format f3d --signature converted-with-problem
```

Replace the example id with the file id from your diagnostic log or private report key.
Use a fresh report folder for this converted result. No design is opened or uploaded.
Read the preview's `metadata`, then send that summary explicitly:

```sh
dutchman report --folder reports/converted --send-summary --yes
```

`--public-test` separately permits a public test case and defaults off. The same command
retries a failed submission only when you run it again. Saved desktop report folders can
also be reviewed with `dutchman report --folder reports/converted`. MCP offers the same path through
[`report_preview` and `report_submit`](mcp.md#report-preview-and-sending).

Release builds send to Dutchman's report service; `DUTCHMAN_REPORT_ENDPOINT` at compile
time replaces it. A debug build has no default: clicking Send keeps the report locally
and offers the same fallbacks, and development tests use a loopback HTTP stub.

Report summaries identify the authoring app from the native format, such as Fusion or
Inventor. Exchange formats and unclassified `.prt` use `unknown` because their authoring
app cannot be inferred. The build version is included alongside this information.

Desktop anonymous reports take `versions.solidcraft` and `run.verify` from the saved
conversion report, so changing the installed CLI or verification setting afterward does
not rewrite what checked that file. No schema fields change.

In wide desktop windows, the report question stays visible below the input and output
controls. Its body has its own scrollbar, so **More** and long reviews remain reachable.
The input controls and results scroll separately; narrow windows use one scrolling page.
Each reporting step shows its own copied-message notice beside the action.
**Check a folder** keeps the app header; **Part to check** selects a part for local checks.

`dutchman diagnose part.f3d --bundle --out diagnosis` cuts a private reproduction
bundle without narrowing. Ordinary diagnosis, narrowing, and doctor also try to save a
bundle when cadmpeg's decoded model fails a check. A cut must reproduce the same
failure signature; Dutchman widens it if needed and keeps no bundle if proof fails.
A refused cut, including a closure wider than the current fragment byte limit, is a
normal no-bundle result; choose summary or the private Discord steps.
Shrinking runs for up to ten seconds (or the shorter time limit). Creating
`diagnose/cancel-bundle` in the output folder stops shrinking between candidates and
keeps the last proven cut.

The report folder `diagnose/repro` holds `bundle.json.gz`, `manifest.json`, and private
report metadata. The manifest lists retained arenas, row counts, sizes, and purposes;
previews never show their contents. Bundles contain numeric geometry. Review them locally
before choosing to send. A bundle is the default when available. The service caps the entire multipart request at 25 MiB, including metadata and
upload overhead. Dutchman keeps gzip bundles at least 64 KiB below that cap and checks the complete
size before enabling Send. If it will not fit, use the
private Discord steps or send a summary. Decode refusals have no bundle yet; choose
an anonymous summary or the private Discord steps. Nothing is sent by diagnosis.

## Assembly placements

**Part positions** offers **Smart** (default), **As last shown in the original program**, and
**As first placed**. Smart accepts current poses only when touching joints close, geometry
stays within first-placement assembly bounds grown by 10%, and repeated inserted designs
move together. It keeps first placements when a check fails or cannot be established.
Last-shown accepts available current poses without those checks. First-placed ignores later
moves and restores the old placement choice. Joints work from the selected placements.

Parts whose archive positions could not be read appear under `completeness.unplaced`
in the JSON report and do not count as placed. The CLI, app, and plugin say
“N parts couldn't be placed (their position in the archive couldn't be read).”
The result is incomplete, with `verification.status` set to `partial`. Output is
still written; JSON `ok` is `false` and the CLI returns exit code 3
when parts are unplaced. That report has no `error`; its `reason` object (`stage`, `kind`,
`code: "unplaced_parts"`, `message`, such as “47 of 49 parts placed: 2 parts couldn't be
placed …”) says why, in batch results and in `<stem>.report.json`. This also covers single designs whose local components
remain flattened because their occurrence positions could not be read. A replay
against the same flattened source cannot prove their positions. Geometry and
fallback transforms are unchanged. Decoded bodies without a written component
occurrence are counted in `completeness.left_out` with their cause.

Use CLI `--part-positions smart|last-shown|first-placed`, MCP `part_positions`, or desktop
**Advanced → Part positions** (remembered). `--stored-placements` remains a first-placed
alias. Smart and last-shown prefer decoder-bound displayed poses when available, without
current-pose guards. Ambiguous and unbound rows are skipped; an absent arena supplies none.
Fallback current poses may be stale. An Info note counts the selected rules. JSON includes
`choices.part_positions` and `part_positions` counts and fallback reasons.

Missing assembly holder poses are inferred bottom-up from displayed children only when
their world-pose estimates agree within 0.001 mm and 1e-6 rotation entries and reproduce
every displayed child. A conflicted holder keeps its first placement, even inside a holder
that moves, and is reported. Smart uses displayed positions however far they are from the first
placement; its checks are for the other current poses. JSON `part_positions` adds `derived_holders`
and `holder_conflicts`; `bound_displayed` and `derived_holders` partition `displayed`, preserving the displayed/current/first-placement total.

Local CLI and desktop progress names the running part or stage and its elapsed time, the
feature a design's history is on ("Feature 29 of 37 · Extrude 1"), including “Still …” notices and full-sentence check-limit consequences. Durations use one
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

## Fetch your own Onshape document

To open an ordinary Onshape link without API keys, install the CAD Lifeboat app, paste the link
in Dutchman's Onshape panel and choose **Open with CAD Lifeboat (no API key)**: CAD Lifeboat
exports the document on your computer and Dutchman opens the saved bundle (see
[Without an API key: CAD Lifeboat](onshape.md#without-an-api-key-cad-lifeboat)). A saved
`.onshape-bundle` converts offline with `dutchman convert`. With your own Onshape API keys,
the command line fetches the document directly:

`dutchman onshape fetch '<document-url>' --out snapshot.onshape-bundle`
uses the keys saved by `dutchman onshape login` (or Connect Onshape in the app), or `ONSHAPE_ACCESS_KEY`/`ONSHAPE_SECRET_KEY` for scripts, and prints the HTTP
attempt count. It first estimates the calls the fetch needs and prints the estimate; above 50 (Onshape's Free plan allows 2,500 a year) it asks `y/N` on a terminal, and elsewhere stops unless you pass `--yes` or an explicit `--max-calls N`, which is a hard ceiling. In the app, a fetch above 50 estimated calls asks Continue or Cancel first. `--min-interval SECONDS` spaces the calls apart to stay under Onshape's rate limit; `--version VERSION_ID` selects an immutable version; `--json` prints
`dutchman.onshape-fetch/1`. This fetcher saves API responses without converting CAD.
To use OAuth instead, pass `--bearer-token-file PATH` (a private UTF-8 file, mode 600 on
Unix), or set `DUTCHMAN_ONSHAPE_BEARER_TOKEN` in the process environment. The file wins
if both token sources are set. Remove API-key environment variables and saved keys
(`dutchman onshape logout`) first: mixed authentication is refused before any request.
Never pass the token value in command arguments. The desktop's **Use bearer token file**
option and MCP's `bearer_token_file` use the same authentication. HTTP 401/403 means the
token expired or lacks access; obtain a fresh token with read access, replace it, and retry.
Token files are opened once on Unix, with symlinks and special files refused and ownership
and permissions checked on that handle. On Windows, file privacy cannot be checked yet:
clear the token file selection and use `DUTCHMAN_ONSHAPE_BEARER_TOKEN` instead.
Credentials stay out of logs and reports, including `--json`.
Selecting a token file alongside API-key environment variables reports the authentication
conflict before reading the file on every platform.
Part Studios include features, stored sketch placements, needed input topology,
variables/configuration, and final STEP; assemblies include their same-document
Part Studios. Version links use version paths throughout. Workspace links pin supported reads to a microversion,
use workspace paths for STEP/variables, and recheck the head before writing. A
change triggers one refetch; a second change stops with “the document changed while
fetching; try again, or use a version link”. Successful manifests record per-file
path kinds/microversions and `consistent: true`. See [Onshape](onshape.md#fetching-a-document) for keys,
limits, caching, and privacy. Each uncached Part Studio now needs one additional
sketch-information call. Fetch older bundles again when a face-attached sketch
reports a missing attachment frame; conversion keeps the final shape with
`onshape/history.not-supported` until that frame is stored.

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

## SolidCraft plugin component

The [plugin front end](plugin.md) converts files through the same core and SolidCraft writer,
with host-drawn conversion options and a structured loss report. It implements SolidCraft's
`craft:plugin` importer interface; see that page for the build. To install it, see
[Dutchman in SolidCraft](solidcraft-plugin.md). It also opens a downloaded
[Onshape bundle](onshape.md) (`.onshape-bundle`) offline, with the same reader and report as
`dutchman convert`; it has no network access, so make the bundle first with
`dutchman onshape fetch`.

The plugin aborts on host input failures before writing output. Its bounded loss report
prioritizes dropped and degraded losses and includes an explicit truncation notice and
`details.truncation` counts when shortened; see [the plugin contract](plugin.md).

A new-body extrude, revolve, sweep, or loft can still be reported as `mapped`
when its required profile or path is absent from the source and its stored result
is written as a named Import so later features can continue. This fallback runs only
after ordinary mapping and measured inference fail. An unresolved selection in an
existing sketch, an unsupported option or an unconfirmed measurement keeps its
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
This also applies to planar sketch records with unresolved attachments. With reference sketches
kept on SolidCraft 0.44 and newer, supported spatial curves survive even when their planar
record has no usable plane. Coordinates are kept as supplied by cadmpeg; Dutchman does not
guess a projection plane or recover geometry absent from the decoded source.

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

## Scan before converting

Run `dutchman preflight part.f3d` (or add `--json`) for bounded input evidence.
The planned tier reads geometry and history, then forecasts the default target
without writing a design. Partial results include retained feature counts and
the first blocker. Other targets and budget overruns stay unknown. Exit 0
includes unknown; it does not promise that conversion will succeed.
See [preflight](preflight.md) for bounds and available facts.

Preflight also refuses suffixes the current build cannot convert, following the
existing converter gate before reading payload bytes. A shared part suffix stays
unknown until its contents identify a reader.

Library planning outcomes used by preflight keep empty output ids with
`not_written`; preflight saves no design.

## Orient a Y-up design

For SolidWorks versus STEP placement comparisons, see
[Compare placement with STEP](sldprt.md#compare-placement-with-step).

A design is stood up (+90° about +X, so +Y becomes SolidCraft's +Z) by default when
its source states that it is Y-up, as a Fusion export's manifest does; Z-up designs and
designs of unknown up axis keep their axes, except SolidWorks parts and assemblies,
which use the Y-up format convention. Use `--stand-up` with `convert` or
`convert-all` to always rotate; `--keep-axes` (or `--no-stand-up`) never rotates. For MCP `convert` and
`convert_all`, use `stand_up: true` or `no_stand_up: true`; the two options
cannot be combined. This changes the saved design's orientation, while history
checks use the source coordinates.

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

For partial histories in assemblies, cleanup uses the bodies present after replaying
any assembly body renaming. If those names cannot be verified, the editable history
stays hidden beside the final source shape, with a reason in the report.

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
unavailable: the design is still written, marked unverified, with the reason. A transport
timeout or memory stop ends only verification: the built design is written unchanged,
and the report names the unfinished step and remaining features not checked. Verification
turned off remains unchecked.

The final opening check also reports SolidCraft warnings that say an imported solid was
not imported, had faces left out, or was imported as surfaces, even when every timeline
feature reports success. These geometry losses name the import feature and preserve
SolidCraft's warning. Compare the result with a matching STEP export before using it.
Ordinary healing notices and open-sheet warnings alone do not establish geometry loss.

Variable-radius fillets with an unproven chain direction report `variable fillets need
a proven chain direction: their radius stations are not bound to a source start vertex,
which is not supported yet`. Mapping a radius law requires
an ordered, directed input chain with its radius positions bound to that traversal.
Carrier sample order alone does not supply that binding. The editable prefix and original
final geometry are retained when the direction is unresolved. A radius law that runs along
one picked edge needs no separate start: it starts where the edge's own direction starts.

The SolidCraft plugin checks estimated memory and time before native decoding. When it
says the design is too large to open inside SolidCraft, use the
[Dutchman desktop app](https://github.com/dutchman-cad/dutchman/releases/latest) to save a
`.sc` and open that in SolidCraft. Its Import report uses the app's result wording and
"Is there a problem? Is something missing?" help, with Discord and Dutchy before GitHub.
See [the plugin guide](plugin.md).

### Batch report

After a folder run finishes in the desktop app, choose **Batch report** in the
bottom bar, after the converted and failed counts. The button is hidden before
a run and while conversion is running. Writing runs in the background; the
status then says `<converted> converted, <failed> failed · Report saved to <output folder name>/` or shows a folder
permission error.

For a fresh CLI run, use `dutchman convert-all designs --out-dir converted --batch-report`.
For saved results, run `dutchman batch-report converted`. Both write
`dutchman-batch-report.md` and `dutchman-batch-report.csv` in the output folder.
Markdown starts with totals for full history, partial history, geometry only,
and failed files, including zero counts. CSV has a header and one row per file,
with no summary rows. Each file has its relative input path, output path,
outcome (Full history, Partial N of M, Geometry only, or Failed), and first reason. Partial counts use
rebuilt features and features needing rebuilding, with older mapped/total counts
as a fallback. These local summaries include names and paths.
Saved results include both `.report.json` and older `.failed.json` reports. When reports
name the same input, the newest report wins, regardless of its name or outcome.

The CSV is UTF-8 without a byte order mark (BOM), uses comma delimiters and
CRLF line endings, and begins with a build identity line before the column header.
In Excel on Windows, use **Data > From Text/CSV** instead of double-clicking the
file. Select **65001: Unicode (UTF-8)** as the file origin and **Comma** as the
delimiter so names such as `café` and `支架` display correctly. Choose
**Transform Data**, remove the first row (the build identity), and use the next
row as headers before loading the table. If Excel automatically promoted the
identity line to a header, first use **Use Headers as First Row** to restore it.

The [public fixture score workflow](fixture-score.md) checks public fixture
history on GitHub runners each week or on demand. It records conversion and
SolidCraft reopen evidence for the fixture scoreboard.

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

## Before starting

Open a pull request when you're ready; for a bigger change, a short comment on the issue first
helps avoid duplicate work (it isn't a reservation).

### Keep converted folders up to date

The desktop app's **Keep this folder up to date** switch appears when Dutchman Sync
is installed beside the app (or available on PATH). It shares folder settings with
the helper and reflects helper Quit within a second while the app is open.
Without the helper, use the on-demand changed-source list or the CLI.
On desktop windows, the changed-source list and report actions scroll with the
left column, keeping them above the conversion footer even with larger fonts.
See [Keep designs up to date](keep-up-to-date.md) for the commands and shared settings.

Link records normally name the source relative to the output folder. When the paths
have no common parent beyond the root, including different Windows drives, they
keep an absolute source path; moving the folders does not retarget that path.

When both the source and destination design change, Sync names the design and confirms
that neither copy was overwritten. Its message explains how to keep the destination or
replace it from the source; see [Keep designs up to date](keep-up-to-date.md).

Dutchman Sync keeps failure reports in `sync-reports` beside its shared
`sync-state.json` in Dutchman's per-user settings folder. The Sync window's **Why?**
action opens that report. Reports use a hashed design path and are removed after a
successful update; no failure report is written beside your design.

## Open a design from SolidCraft

`dutchman from-solidcraft design.sc` opens the desktop actions for a design:
update it from its source, revisit the original conversion options, or report a
problem privately. It starts the desktop app or hands the file to the running app,
and emits no JSON. See [Send to App](send-to-app.md) for the SolidCraft setup and
record lookup rules.

If the file cannot be read as a SolidCraft design, check its location, read permissions,
and that it was saved as a design in SolidCraft, then send it again. If its container
format is not supported yet, update Dutchman, and then send the design again. Paths with
spaces and non-ASCII characters are supported.

Dutchman Sync follows the app's Day, Night, or System appearance. An explicit app
appearance choice stays selected until the shared appearance changes; folder
status updates do not reset it. Quitting Sync
also closes its folder window. The app refreshes its changed designs list when
Sync publishes a new state; repairing a source clears the previous failure on
the next check.

If a linked source moves, restore it at the path Sync reports, or convert it again
from its new location to create a new link record. If Sync cannot read a source,
check its permissions and try again. Sync keeps the previous design and link record
when the source is missing or cannot be read. Multiple designs linked to the same
source are updated independently.

Dutchman Sync gives each source its own converted design, including parts used by an assembly.
Its badged icon distinguishes it from Convert. Copied designs with their link records can
find their source at its original location; keep that source available when updating.
If Dutchman cannot read the SolidCraft version in a link record, convert the source file
again to recreate the record before updating the design.

On macOS, `dutchman from-solidcraft` also finds Dutchman Convert in
`~/Applications`, as well as `/Applications` and the command's own app bundle.
Sync's **Open Sync** restores and focuses its existing window. Progress refreshes
throughout an update; notification delivery runs separately from scanning.
Circuit boards offer **Part bodies** under **Advanced › Circuit boards**: **From file** (default) keeps the board’s own models and fills only missing models with stand-in bodies, per part. **Standard (realistic part bodies)** selects Dutchman’s packages. Explicit saved Standard choices are preserved. The CLI equivalent is `--board-bodies standard|file|none`.

Circuit board mask and variants: `--board-mask conformal|flat` (MCP `board_mask`) selects a solder mask that follows copper (default), or a flat sheet. Advanced › Circuit boards offers Solder mask when the module advertises it. Older modules use their default if the option is rejected.

After conversion, available variants appear on the result card. Choose Convert a variant… to convert one, or pass `--board-variant NAME` (MCP `board_variant`). The module must advertise variant support or list the selected name in its manifest. Reports add optional `board_mask` and `board_variant` strings naming the modes used, and `board_variants`, an array of available names.

Circuit board results say **Converted** in green and describe the layers and part count listed by the electronics module. They do not offer **Add matching STEP** or a feature-history warning.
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

Circuit board conversions accept `--models-dir DIR` (or `DUTCHMAN_MODELS_DIR`). In the desktop app, choose **Advanced > Circuit boards > 3D models folder**; the choice is remembered. Point it at the folder that holds your KiCad 3D models (KiCad shows it under Preferences > Configure Paths, as KICAD10_3DMODEL_DIR, KICAD9_3DMODEL_DIR, or KICAD8_3DMODEL_DIR). Recent electronics modules report model sources and missing references; older modules keep the existing result card. A part whose board names no 3D model, such as a mounting hole, is counted on its own line, not as left out.

Circuit board bodies now default to `file`: preserve the board’s own models and use stand-ins only where models cannot be found. Restore the previous behavior with **Part bodies: Standard** or `--board-bodies standard` (MCP: `board_bodies: "standard"`). Cards lead with the number of parts that have 3D models and their nonzero sources, in order: KiCad library, project, board file, models folder, then bodies drawn from the board. Stand-ins and missing parts are counted separately. Cards list stand-ins separately from parts left out because a model was not found, with their reference, footprint, and expected model path. Each list shows at most five parts and the number remaining; the JSON report keeps the full lists. The library-copy hint and folder chooser appear only when no part used a KiCad install model and at least one part was left out.

For project-local models, place a `3dmodels` folder beside the `.kicad_pcb`, containing KiCad’s `.3dshapes` folders with their usual layout. The project root is the folder holding the `.kicad_pro`; model paths using `${KIPRJMOD}` resolve to that project root, as in KiCad.

For an assembly link, `dutchman onshape fetch '<document-url>' --assembly-step` also requests a
single placed assembly STEP. It is opt-in and costs 2 to 22 more API calls:
submission, status polling, and download (longer translations need more polls).
The STEP is saved beside the bundle and is not converted. A failed optional STEP
export leaves the bundle conversion available.

Designs containing only sketches can be converted to SolidCraft with editable sketches
and parameters even when the source has no sketch timeline rows. Keep sketches and
editable history enabled. These designs have no bodies; when SolidCraft is available,
Dutchman checks that they open and replay without creating a body.
Undecoded native timeline operations are reported as partial history while the
independent sketches remain editable.

A part that holds only sketches, or only the wire bodies of its sketches (edges, no faces),
is written the same way, also beside reference images, which build no geometry, and the report says: "No solid in this file. This part has only sketches; Dutchman wrote
them as sketches." A part that holds no bodies, features, or sketches is empty, not a failure:
Dutchman writes no design for it and reports "This part is empty: it holds no bodies,
features or sketches." In a folder run it counts as converted, and the desktop app shows the
note without an error or a report button. Today this applies to Solid Edge parts (`.par`,
`.psm`).

If a Solid Edge part (`.par`) cannot be read because its container is truncated or
its compound-file header is damaged, Dutchman says the file looks incomplete.
Save it again in Solid Edge and try converting the new copy. The message keeps
cadmpeg's diagnostic details after the recovery advice.

Empty sketch placeholders carry an explanation in the history report and history
notes. When cadmpeg supplies no drawable geometry or cause, Dutchman says so;
it does not assume the original sketch was empty.

On SolidCraft 0.52, sheet extrudes can retain whole-sketch curves and supported
closed-profile selections as surface extrudes. Selected open-curve profiles and
sheet boolean operations are not supported yet; the history reason names the
limit and the original geometry is retained. Older targets retain the original
geometry with a reason asking for SolidCraft 0.52 or newer.

On SolidCraft 0.52 and newer, a through-all cut can also follow a single earlier
new-body extrude or sheet-metal base flange without a decoded body name, provided only
sketches intervene.
An Inventor sheet-metal Cut converts as a plain cut along its direction; when "Cut Across Bend"
or "Cut Normal" is on, the report names the option, so check that cut at bends and slanted walls.
Multiple unnamed producers, intervening body operations, and stored result bodies
that do not resolve to one body retain the named
`history/through-all-body-unresolved` loss. A face-profile extrude starting from
the same historical input face with zero offset uses its proven profile plane;
the existing boundary and outward-normal replay checks still apply. When the decoder
retains sketch loops alongside a fallback face selection, component extraction
carries the sketch into the part without treating those loops as a resolved region.
If the face replay differs or cannot be mapped, Dutchman can try up to seven subsets of one retained
loop list (at most three loops). Only a unique complete-shape match replaces the
face fallback; subsets that cannot be mapped are discarded. Ties, unavailable
measurements, offset planes, and a 120-second retry limit keep the previous result. A confirmed choice reports
`history/profile-selection-confirmed`. On
SolidCraft 0.69 and newer a face profile can also start at another face and end
at a face or a parallel work plane. Older targets keep the original geometry
and report `history/face-extrude-object`. So does an object end after a starting
face with an offset.

Historical blend edges may match a complete, non-overlapping chain of straight rebuilt
edges on one body, including source edges split across rebuilt faces. Fillets,
equal-distance chamfers and distance-and-angle chamfers at proven right-angle corners
can use these partitions. Open circular arcs may also match by both ends, measured
circular carrier and analytic length when display midpoint samples differ. A 45-degree
distance-and-angle chamfer may also run along open circular arcs and the lines beside
them, or along only those lines, when SolidCraft's replay shows each edge's faces meeting
square, and those of every edge SolidCraft carries the chamfer on to along a smooth run
(SolidCraft 0.46.1 or newer; older targets say so). Missing
measurements, gaps, overlaps, edges merged beyond the source endpoints and ambiguous
picks retain the original geometry with a named history loss. Position checks use the
existing millimeter tolerance; they do not grow with model coordinates.

Historical blend edges may match a complete, non-overlapping chain of straight rebuilt
edges on one body. Open circular arcs may also match by both ends, measured circular
carrier and analytic length when display midpoint samples differ. Missing measurements,
gaps, overlaps, and ambiguous body matches retain a named history loss. Position checks
use the existing millimeter tolerance; they do not grow with model coordinates.

In the desktop app, **Replace existing files (you choose per file before it starts)**
sets the default choice for existing outputs. Pressing Start lists every existing planned
output, its Dutchman provenance, and a Replace / Keep both choice. Untouched outputs made
from the same input default to Replace; all other defaults follow the checkbox. Start
accepts the choices, and Cancel leaves the batch unstarted. No collision questions appear
while conversion runs.

After conversion, a numbered result offers **Replace the original** (with a confirmation
naming the original) and **Rename…** (choose a free destination name). These actions move
the converted design; existing reports keep their original names. The CLI retains its
existing behavior: explicit `--replace` permits replacing any existing output.

When locating a history mismatch, Dutchman can measure several source checkpoints in one
SolidCraft process. It keeps the same body comparisons and stops at the first unproven
checkpoint. If measured timeline rollbacks are unavailable or incomplete, it uses individual
prefix evaluations instead. This reduces process launches without changing conversion choices.

On SolidCraft 0.53 and newer, verification first requests body measurements and timeline
diagnostics through a measured document inspection. Incomplete answers use the full
evaluation path with the same per-call timeout. A transport timeout ends the saved-file check without changing the built archive. Empty or sketch-only designs keep full
evaluation so that sketch failures remain visible. Older and unidentified releases retain
the existing evaluation path.

Saved conversion logs and batch reports begin with the Dutchman version, build commit, SolidCraft target, and OS/architecture; diagnostic JSONL start records carry the same identity in `header`, and copies saved from the app begin with that plain header.

For circuit boards, we also offer `none` (app: **None (placed parts only)**) for part bodies when the installed electronics module advertises `bodies.values` containing `none` in `info --json`. This places components without 3D bodies or missing-model notes. We keep `file` as the default. Older modules receive no `--bodies none` flag; the report explains an unsupported selection. Saved settings and worker commands retain the selected mode.

### Choose board artwork layers

We keep each board's default layer drawing unless you supply a mapping. Run
`dutchman layers board.PcbDoc` (or a KiCad board) to list source names, types,
and default drawing roles in an aligned table, followed by a mapping example.
Gerber sets show where each role came from instead of a layer type, and list a
drill file that does not say whether its holes are plated as a Drill file: map it
with `--layer "NAME=plated-holes"` or `"NAME=unplated-holes"`. Use
`dutchman layers board.PcbDoc --json` for the complete, pretty-printed module
JSON, including purposes and counts, for scripts. For an Altium project,
`--board NAME` chooses its board.

Use repeatable conversion options such as
`--layer "Mechanical 10=silkscreen-top"` or
`--layer "purpose:CourtyardTop=none"`. We accept `silkscreen-top`,
`silkscreen-bottom`, `mask-top`, `mask-bottom`, `paste-top`, `paste-bottom`,
`mechanical`, `none`, and `copper-N` or `copper-NAME`. Copper numbering starts
at 1 on top. A source name wins over a purpose mapping; the last mapping of
the same source wins. Link records retain these choices for `dutchman sync`.

The desktop's **Advanced › Circuit boards › Layers…** table offers the same
drawing choices. Under each layer name we show what it holds (lines, arcs, areas,
texts, and pads, or holes for drill files, and vias and 3D bodies when the module counts them), as
the electronics module counts them. A layer with nothing counted shows no contents: the
counts leave out the mask openings Altium makes from pads, and electronics modules up to
0.3.0 don't count vias or 3D bodies. A layer whose bodies are its only contents says **Via Part
bodies** as its default drawing: its bodies become part bodies, set by **Part bodies**,
rather than layer artwork. The command line table shows these counts in its **Holds**
column.
For a Gerber set it lists each artwork file, and a drill file
that does not say whether its holes are plated offers only Plated holes and
Unplated holes. Tscircuit boards take no mapping.
An older electronics module must be updated before we can offer these choices.

Before you convert in the desktop app, a short note below **Convert** explains what
to expect for selected Fusion files and Onshape bundles or pasted links. Fusion
linked components need a .f3z export; Onshape assembly instances keep their saved
positions, and fastened, revolute, and slider mates become joints. Each note links to the export guide.

### Missing linked components

The result card puts missing linked components first, with the Fusion export fix. It lists
up to 10 known names on a separate "Missing:" line, followed by "… and N more"; when names
are unknown, it shows only the count. The command line shows the same warning before the other result details.
The linked-components loss remains in the detailed report.

If another file appears at an output name during desktop conversion, Dutchman asks
whether to replace it or keep both. Keeping both saves the conversion under a
numbered name. Inputs in the same batch always get separate output names.

Matching STEP recovery replaces an unchanged partial native design automatically.
A design you edited or put in its place still requires your replacement choice.
Dutchman replaces without asking a design Dutchman made from this same file and that is unchanged since; anything else asks. The mark checks the source path and the document.json CRC, so an untouched older conversion from that same path also qualifies. Immediately before replacement, the entire file must still match the content digest and file identity checked before conversion or retry.

The conversion estimate includes the SolidCraft check when checking is enabled and a
checking duration is available. It uses the format's size-based loading and history
replay model; complex surfaces and a busy machine can take substantially longer.
When the checking duration cannot be estimated, the estimate says so explicitly.
The desktop shows conversion time separately from an unknown check duration, with
localized memory and duration estimates in English and German.
During checking, the terminal and desktop receive progress every five seconds with
elapsed time. `--json` sends progress events on stderr; the final JSON report on stdout
is unchanged. `--no-verify` skips the SolidCraft check, saving time but leaving the
converted design unchecked.

When conversion reports a `numeric-range guard`, a decoded or computed measurement exceeds
what the design writer supports. Check the source dimensions and placement, then retry.
The writer refuses excessive measurements rather than saving a design that cannot open;
sketch planes whose origin is outside the length range (including negative and non-finite
coordinates) are omitted with a history loss reason.

Before a design is imported, the conversion report names closed shells in the written
STEP with edges used once or more than twice; these may import open or as separate bodies.
The report also counts multi-coedge bounds with unstated edge endpoints. Their decoded
order is retained: endpoints are not evaluated from the edge curve. These diagnostics
do not change the STEP geometry or repair the source topology.

Files written for the default SolidCraft 0.69 target need SolidCraft 0.69 or newer to open. When no SolidCraft is found and you picked no version, the report and the end screen say "This file needs SolidCraft 0.69 or newer" and how to pick an older one. The desktop app says it above the results. For a target older than 0.69 they name the first step 0.69 or newer would keep editable, when that is known. The newest known release is 0.80. Where Dutchman finds an older installation it writes for that release; for a SolidCraft it can't find, select the target, for example with `--solidcraft 0.60`. [What an older SolidCraft gets](#with-a-solidcraft-older-than-069). In the desktop app, the **Target SolidCraft** selector offers **Match installed SolidCraft (0.69 if none is found)**, **SolidCraft 0.80 (newest)**, **SolidCraft 0.69**, and **Opens in SolidCraft 0.25 and newer**, in that order. An installed release older than the selected target gets a warning to update or choose an older target.
### Reading body conversion notes

In the desktop report, browser HTML report, saved text report, and command-line summary,
missing or open bodies come first in each body's component section, with the reason each
could not be carried over as a solid. Changes naming a body or feature remain visible.
Changed notes naming only internal face, edge, or decoder identities are collected at the end
as **Developer details (N)**. This group starts collapsed in the desktop app and HTML;
text reports and CLI summaries show one count line. Expand the group for the individual
notes, or use `--verbose` in the CLI. Saved JSON retains every original loss entry.

When only some bodies of a design fail the model checks, Dutchman leaves those bodies out and
converts the rest. The report names each body left out and the check it failed. When every body
fails, or a check doesn't say which body it means, the conversion still stops.

Raw diagnostic codes, numeric entity IDs, and kernel implementation notes are grouped under Developer details. The full text log includes their original wording beneath that heading. Plain-language summaries remain in Losses. The reason a design was flattened appears with the result rather than as a second Info row.

In German mode, the desktop also translates plain-language result notes, report actions, help cards, input source headings, completion counts, checker hints, and the footer. Saved reports and logs keep their original wording.

### Review a completed batch

The app groups completed results so you can review both successes and problems:

- **Converted perfectly** means the full feature history rebuilt and shape verification
  passed. Features reapplied to a rebuilt body count as retained history. Info notes do
  not disqualify a file. Use **Open** beside a file to open its output
  in SolidCraft.
- **Real problems** include shape differences, missing geometry, missing placements, and history
  that stopped or flattened. The summary lists the affected original files.
- **Notes only** stays collapsed. These notes do not change the shape.

**Send these N files privately** opens one review listing only the problem files,
with each report summary and its original source attachment (the original
`.onshape-bundle` for Onshape). Nothing is uploaded until you click **Send**.
Send uploads each through the private cloud report inbox and shows per-file progress
and results: sent, too large, or failed with a reason. The same 25 MiB request limit
and reserved metadata overhead apply as in the single-file review. Files that cannot
fit must use their original source with the private-send card's DM/upload-link route;
the review identifies those files rather than silently sending only their summaries.
Logs stay on this computer, and the files are never used as public tests. Files without verification or
rebuilt history are not labeled perfect; their detailed result cards remain available.

When the disk fills while `convert` or `convert-all` writes a design, report, or
log, the error names the output path and asks you to free space on that disk.
A design write failure returns exit code 1. A log write failure prints a warning
on stderr and keeps the conversion's exit code: a successful conversion still
returns 0. A failed write leaves no partial file under the final name and preserves
any existing file there. Free space and run the command again.

If `convert` or `convert-all` cannot write a design because the output folder is full
or not writable, the error names that folder. Free up space, check the folder's
permissions, or choose another output folder and retry. A failed write removes its temporary output file and preserves an existing design.

For MCP clients, optionally set `DUTCHMAN_MCP_ROOT` in the server environment to
an existing folder. Supplied input, output, and auxiliary paths must resolve inside
that folder; refusals name the root. Without the setting, path behavior is unchanged.
See [MCP documentation](mcp.md) for scope and limitations.

When a STEP file ends before reading finishes, Dutchman says the file looks
incomplete and asks you to export it again from the source application. The
message keeps cadmpeg's explanation, including the line where reading stopped
when cadmpeg supplies one.

STEP files containing only points, curves, or empty assembly records cannot produce a design.
Conversion leaves the final output unwritten and asks for usable geometry; exports with no
shapes retain the existing empty-export explanation.
Export solid bodies or surfaces from the source CAD program, then convert the new STEP file.

For a Rhino `.3dm` that looks incomplete, open the original in Rhino and save it again,
then convert the new copy. See [Troubleshooting](troubleshooting.md) for recovery messages.

Zero-byte inputs are reported as empty files. Unreadable headers or truncated files
may be reported as incomplete. Re-export the design from the original CAD program
or re-copy the file, then try again. Both `convert` and `convert-all` return exit
code 1 when conversion fails; no converted design is written for that input.

For unreadable nonempty inputs, `Details:` preserves the underlying failure reason
after the recovery advice. Zero-byte inputs need no additional decoder details.

Historical sketch profile recovery examines at most seven retained loop subsets. Each
candidate receives the same counted proof allowance; earlier candidates do not consume
the work available to later candidates. A unique complete shape match is required.

History inference uses fixed work limits instead of elapsed-time search allowances.
Starting-face inference examines at most eight planes, and region and edge inference
examine at most 24 candidates. Retained historical profiles have at most seven candidates.
A 120-second proof allowance corresponds to 240 evaluator calls at a fixed calibration
of 0.5 seconds per call; this conversion is never calibrated on your computer.
Prefix repair permits 64 replay attempts. Exhaustion names the proof work limit.
Geometry selection and repairs finish as counted construction work before the final
saved-file check. Construction requests have no verification deadline. Transport timeouts
and memory stops end only that final check: the archive is written as built. Completed
checkpoint batches stay checked; remaining written features are `not_checked`, never
refused or dropped because checking stopped. The report names the limit and check step.
Actual decoding or construction failures still stop conversion if no completed archive
can be produced. Failed CLI version probes are retried on the
next request, and memory pressure in an earlier conversion does not disable later checks.

When checking a conversion or running `doctor`, a SolidCraft CLI below 0.18.2 or
above the newest supported minor produces an advisory with the full discovered
version, supported range, and recovery steps. Install a supported SolidCraft for
an older CLI. Designs still open in a newer SolidCraft; if a check fails there, update
Dutchman or choose a supported CLI.
The advisory does not change the selected output target or block a newer CLI.
In the desktop app, the SolidCraft version window also says which copy it is using and where
it came from (`Using: <path> (from PATH)`), and when the version is outside the supported
range it lists the places searched, marking the one that held the copy as `found <version>`.

### Saved desktop settings

The desktop app remembers the following choices between launches. The names in
backticks are the saved field names; use the app's controls to change them.
Defaults below apply before you make a choice. See also the [desktop guide](desktop.md).

| Field | What it does and default |
| --- | --- |
| `preset` | Chooses conversion detail; Standard by default. |
| `custom` | Remembers whether you customized the conversion choices; off by default. |
| `import_only` | Keeps geometry without rebuilding feature history; off by default. |
| `no_sketches` | Leaves sketches out of the converted design; off by default. |
| `no_joints` | Leaves assembly joints out; off by default. |
| `no_verify` | Turns off checking the result in SolidCraft; off by default, so checking is enabled. |
| `part_positions` | Chooses how assembly parts are positioned; Smart by default. |
| `up_axis` | Chooses the output's up direction; Auto by default, standing up sources that declare Y-up and keeping other axes. |
| `copper` | Chooses board copper layers; the outer layers by default. |
| `board_mask` | Chooses the board's solder mask shape; conformal (following copper) by default. |
| `board_bodies` | Chooses component bodies; uses models from the file, filling missing models with stand-ins, by default. Saved only after an explicit choice. |
| `models_dir` | Adds a folder to search for board component models; no folder by default. |
| `solidcraft_cli` | Remembers a manually selected SolidCraft command-line program; absent by default, which uses automatic discovery. |
| `onshape_min_interval` | Sets the minimum spacing between Onshape requests in seconds; zero by default. |
| `onshape_assembly_step` | Uses the assembly STEP export route for Onshape; off by default. |
| `onshape_keys_saved` | Remembers whether Onshape credentials have been stored; false by default. This marker contains no keys. |
| `report_ids` | Remembers report identifiers associated with report consent; empty by default. |
| `fusion_exporter_dismissed` | Remembers the Dutchman version whose Fusion exporter suggestion you dismissed; null by default. A different version offers it again. |
| `dismissed_unfinished` | Remembers the unfinished conversion notice you dismissed; absent by default. |
| `update` | Groups the remembered update and header-link choices below. |
| `update.automatic` | Checks for updates automatically; on by default. |
| `update.skipped` | Remembers a skipped app release; empty by default. |
| `update.remind_at` | Remembers when an app update reminder may reappear; zero (no delay) by default. |
| `update.show_donate` | Shows the donation link in the header; on by default. |
| `update.show_discord` | Shows the Discord link in the header; on by default. |
| `report_policy` | Caches reporting instructions so reporting can use the bundled policy before a refresh. |
| `report_policy.text` | Stores fetched reporting instructions; none by default, using the bundled instructions. |
| `report_policy.etag` | Remembers the server's cache tag for reporting instructions; none by default. |
| `report_policy.next` | Remembers when reporting instructions may refresh; zero (no delay) by default. |

Explicit diagnostic memory limits must fit in 64-bit bytes. Limits above installed
RAM are accepted unchanged: they are ceilings, not allocations. CLI `--memory-limit`
uses decimal GB, accepts fractions, and truncates fractional bytes; values below
one byte, zero, negatives, and nonfinite values are refused. MCP `memory_limit_mb`
requires a whole number of at least 1 MiB; `memory_mb` requires at least 256 MiB.
Neither alias wins: supplying both non-null values is refused with
"Choose memory_mb or memory_limit_mb, not both", even if they agree.
Errors name the option so you can choose a smaller or supported value.

Numeric resource options reject nonnumbers, negative values, and values outside their
supported range before conversion starts. The error names the option and its range.
Worker counts (`--jobs`, web `--uploads`, and web `--runs`) are capped at 65,536;
`--threads` accepts any count and uses at most what the computer has. Integer time limits and scan intervals allow 1–31,536,000 seconds; duration
options also accept positive fractional seconds and `s`, `m`, or `h` suffixes, up to
the same limit. Memory and storage limits allow up to 1,073,741,824 MiB;
`diagnose --memory-limit` allows 0.000001–1,048,576 GB. Onshape `--max-calls`
allows 0–4,294,967,295 (0 reads only the cache), `--min-interval` allows 0–31,536,000
seconds, and web `--keep` allows 1–525,600 minutes. Existing defaults stay the same. Zero still means automatic
for `--threads`, unlimited for `--max-memory`, and no added delay for
`--min-interval`; `--settle` and web `--min-free` also continue to accept zero.
Part numbers and feature indices keep their existing meaning, including zero.

Assembly summaries include every omitted placement in the left-out total, including
unreadable positions, with counts for each reason below it. Missing linked designs
are listed once each, with copy counts; at most ten design names are shown.

If a CATPart file looks incomplete, open it in CATIA and save it again, then retry
conversion. Dutchman gives this advice when cadmpeg reports an unreadable CATPart
container; unsupported capabilities still retain cadmpeg's explanation.

When one saved copy of an edge fails cadmpeg's model checks and the other copies prove it
wrong, we drop that copy and check the whole model again. A curve on a face, or a face's own
3D curve for the edge, is dropped only when the edge's 3D curve meets both vertices, lies on
every face of the edge, and agrees with every copy that stays, all along the edge. The 3D
curve is dropped only when the curves on both faces meet the vertices and agree along the
edge. An edge that runs against its curve is reversed only when that makes its ends meet.
The repaired model is used only when it passes every check, each repaired body is still one
closed solid, and a volume the file states for it or its part matches. A
degraded `edge.check-failed` loss names the edge, the check, the distance, and the dropped
copy. Seam edges, edges whose copies all disagree, and every other kind of failure are
handled as before. No tolerance changes, and a file that passes the checks converts as before.

When cadmpeg's model checks identify failing bodies, we leave out those bodies
and convert the rest only if the retained design passes the checks again. Each omitted
body is named in a loss with the failed check. Failures without a body attribution, or
failures affecting every body, still stop conversion. Designs that pass the checks are
unchanged. A decoder failure before a model is available still stops conversion.

If a stored solid's hollow cannot be placed inside it, we name the body and mark the result
partial (exit code 3). Its volume and mass can be wrong, so compare it with the original.

When a void in one solid of a SolidWorks part can't be written as a closed shell, we
leave that solid out and convert the others. A dropped `body.voids-not-closed` loss names
the solid and its part, and the result is partial (exit code 3). If no solid remains, the
part is refused as before. If we can't tell which features depend on the missing solid, the
others are written without history and the report says so. Designs that already convert
don't change.

Preflight budget stops report observed usage, the ceiling, and the option to
raise it. Use `--byte-limit <bytes>` (default 67108864) for cumulative source
reads and the per-decode resource ceiling, `--time-limit <milliseconds>`
(default 750), and `--feature-limit <count>` (default 10000).
Observed bytes and features can be lower bounds when decoding stops early;
they are not estimates of the work needed to finish. Decoder resource stops
also retain the decoder's diagnostic. Fixed entity and nesting limits cannot
be raised with these options.

ZIP metadata readers accept at most 10,000 members and 16 MiB of directory data.
Onshape Derived bundles retain their 4,096-member limit. If an archive exceeds these
limits, choose a smaller archive or export it again; optional metadata is omitted
when its archive cannot be read within the limits.

Fusion archive diagnostics cap directories at 50,000 members and 16 MiB.
Tool-library ZIP readers retain their 1,000-member limit and check the directory
before allocating its member table. A refusal identifies the count or size limit
and asks you to choose a smaller archive or export it again.

### When geometry is missing

When faces or bodies of the source are missing from the result, we still write the design, and
we say so: "5 of 27 faces are missing from "Cover"; it opens as an open surface, not a solid."
The result is partial, and the command line exits with code 3. The same holds when a solid
opens as an open surface, or when SolidCraft can't measure a volume for it.

With SolidCraft installed, we check the opened design. Without it, we go by the faces and edges
we couldn't read and the surface faces the STEP writer left out. Faces that SolidCraft merges
are not missing, even when the file states another volume, which can be from before its last
edit. A flat-sided cavity less than
0.001 mm across, which SolidCraft leaves out, isn't either.

A solid shows that nothing else is gone by closing. A surface body can't, so we compare the
faces of the surface bodies on their own, and count how many neighboring faces lie on one
surface and can be merged. Where all of them are flat with straight edges, we also compare their
area and the number of faces SolidCraft holds before it merges any: neighbors that are almost in
one plane may then be shown as one, and a small face that is gone is still reported. When more faces than that are gone, the rest are reported as
missing. A surface face the STEP writer recorded as left out is always missing, even when other
faces could merge. We count each omitted face once, including when several losses name it.
When we can't compare the remaining faces, a note says so. In an assembly we count the surface
faces of all placed parts together first, and open the parts with surfaces one by one only when too
few are there. If each of those is whole on its own, we report that the assembly has too few
surface faces, so you can check it. An omitted face counts once for every placement of its part.

Many files also keep a preview of the part for the screen. With SolidCraft installed, we compare
the result with it, since we can miss a whole body without noticing. When the preview is clearly
larger, or has clearly more area, the result is partial too: "geometry is missing from "Cover":
the preview in the file has an area of 900.0 mm², the result only 700.0 mm². Export the part as
STEP from the program that made it to get the whole shape." We don't compare them when the
preview may show something else, such as another configuration or hidden bodies.

A solid can also have every face and still be wrong, for example when a face is trimmed on the
wrong side. So for a single part or a part of an assembly, we compare the volume SolidCraft
measures with the source file's own: a volume stated for checking, or a closed display mesh of
the same shape. When they clearly disagree, the report names the solid with both volumes, the
design is still written, and the exit code is 3. Compare that solid with your source before
using it.

Some files keep a ball face as a circle turned about its own diameter. It can then be unclear
which side of its edge the face covers: a small cap or the rest of the ball. Such a part is only
called verified when the file's display mesh has the same volume and area, and is fine enough to
show the difference. Otherwise the report names the ball face, the design is still written, and
the exit code is 3. `--no-verify` skips this check too.

In an assembly, the parts are first looked for in the opened assembly. A part that can't be told
apart there is opened once by itself, which makes the conversion take longer. The parts that
weren't compared are named together, with the reason.

Many files have nothing reliable to compare with: no such volume, or a mesh that is open, too
coarse, or perhaps older than the model. The JSON report and `--verbose` then say that the shape
was not compared, and the exit code doesn't change. They say so too when the file has something
to compare with, but SolidCraft didn't open the result or couldn't verify the history. A part
already reported as smaller than its display mesh gets that one message. `--no-verify` skips the
comparison.

A part file that an assembly refers to, but that wasn't supplied, also returns exit code 3
when output is written. The result line starts with "incomplete" and names the part.
This includes missing linked or inserted Fusion designs. The JSON fields stay unchanged:
missing linked parts alone keep `ok: true` and the existing verification status. Read
`missing_linked_components` and `completeness.left_out` for the omissions.

### SolidCraft discovery on Linux

An explicit desktop `solidcraft_cli` setting, `--solidcraft`, or `SOLIDCRAFT_CLI`
takes precedence. Otherwise Dutchman chooses the newest CLI from PATH and install
folders, then falls back to Flatpak. It probes `io.tangencylabs.solidcraft` before
`ai.storyteller.solidcraft`, with a three-second deadline per probe. When both are
installed it chooses the newest CLI version, preferring the newer app ID on a tie.
Doctor names the Flatpak and its app ID, and the desktop version window says
`Using: flatpak run <id> (from Flatpak)`.

Verification and replay run through `flatpak run --command=solidcraft-cli <id>`.
Dutchman stages scratch files in the app’s private cache and checks filesystem
permissions for other files. If access is unavailable, the message names the path
and suggests `flatpak override --user --filesystem='<dir>' <id>`; run it yourself
only for folders you want to share, then retry. Dutchman does not change overrides.

### Saved cylindrical hole supports

A hole referring to a saved cylindrical face can be rebuilt when the solid
operation just before it proves the entire entry wall: a full cylinder primitive,
or a blind, undrafted new-body solid extrusion of one filled circle. Reference
geometry and suppressed features in between do not count. The face must share the
cylinder's axis and radius, and the hole must enter within the height that
operation made. Directed placements retain their entry point and drilling
direction. Unsigned axes retain the radial-entry rule, including refusal when the
origin cannot choose an entry side. Other intervening operations, reversed faces,
annular profiles, thin walls, sheets, draft, and unmatched cylinders are not
supported yet by this saved-face proof.

## Activity log

Use `dutchman convert part.step out.sc --activity-log activity.log` to choose where
Dutchman appends its timestamped process, file, and network activity. Command-line
recording is off unless requested. With `DUTCHMAN_FEATURE_ACTIVITY_LOG=1`, folder runs
use `activity.log` beside `dutchman.log`. `DUTCHMAN_ACTIVITY_LOG` can also select a file.
The desktop app shows it with **Show activity** in **Settings** and includes these lines in its
saved full text log. See [Desktop activity](desktop-app.md) for storage and privacy details.

A translated extrusion start profile is reported as a fixed helper sketch. Its
source constraints are not copied. Stored result checks must confirm the prescribed
start and direction; otherwise Dutchman keeps the original geometry.

Sheet-metal base flanges can use a selected region of one sketch when its boundary
is proven from that sketch's curves. Contour flanges can use an open sketch or
ordered picks of its curves. Projected curves need solved geometry in the sketch;
a stored-state sketch copy needs its own curves and an earlier history carrier.
An unsupported sheet operation stops rebuilding at that feature and retains the
earlier editable history, including a prefix containing only sketches.

For sheet profiles that carry a decoded geometric boundary and explicitly name
its sketch, Dutchman proves each line or arc against a unique bounded carrier in
that sketch (absolute tolerance 0.0000001 mm). Trimmed line segments and arc spans
are retained as trimmed regions; the ordered outer loop and holes must close.
This supports regions bounded by intersecting sketch lines without selecting the
whole sketch. Missing, ambiguous, off-carrier, or open boundaries remain blocked.
Opaque native profile identifiers still need decoded boundary data.

A selected history boundary may contain several separate outlines, each with its own holes.
When exact curve tests prove their nesting, features that accept several regions use them
together. Islands inside holes become separate regions. Touching, crossing, and unproved
boundaries still stop with a reason; features that accept one region still refuse several.

## Profile sketch references

Profile sketch references prefer exact identities, then a unique match after decoding one
percent-encoding layer or removing a member qualifier. Two different member qualifiers never
match each other. A complete reference sketch outside the timeline is carried once, before the
first feature that names it as its profile or loft section. Sweep sections, helix sections and
sheet-metal profiles do not carry one yet. Forward timeline references remain unsupported.
Unsupported profile targets name their target kind without exposing identities.

Fusion feature dimension lookup retains member identity when matching encoded stream
keys. Missing or ambiguous bindings stop with a named reason.

When STEP writes a solid as an open sheet, the conversion report names the affected part
and records `geometry/solid-written-open`. The part can still come out complete, for example
when its steps are rebuilt. If it opens incomplete in SolidCraft, export STEP from the source
application and convert that instead.

When a part contains solid geometry and separate open surfaces, the report names each
surface and its count once per part, even when an assembly places that part repeatedly.
These surfaces stay in the design, and the note does not change the exit code or placement.
The source identifies them as sheet bodies; the note does not judge whether they were
intentional. A solid that opens as a surface is reported separately as a geometry fault.
A part containing only surfaces keeps its existing report wording.

See the [environment variable reference](command-line.md#environment-variables) for
runtime settings and platform paths, including their effects and defaults.
