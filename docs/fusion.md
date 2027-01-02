# Fusion: what converts today, and what stands in the way

Dutchman reads Fusion archives (`.f3d`) through cadmpeg's Fusion codec,
cadmpeg's most complete native reader. This page says what Dutchman makes of what that codec
gives and which upstream gaps remain. Improvements land in cadmpeg and reach Dutchman when the
pin is bumped.

State at the cadmpeg commit pinned in `Cargo.toml` (`dff3e1bcd7`, cadmpeg 0.7.8 with fixes from our fork):
tagged Fusion-history fork stack.
More thread and hole forms, healed Delete Face operations, shell wall selections, loft
sections and rails, circular pipes, and pattern placements decode for history mapping.
More extrude profiles and face ends, fillet edge selections, body moves, and component
placements resolve. Mapping still depends on the resolved operands each feature needs.
A loft section reported as a native profile has no resolved boundary or point for the writer
to use. When the loft makes a new solid and the file keeps the model right after it, the solid's
flat end face in the section's sketch plane shows which outline was lofted: Dutchman takes the
whole lines, arcs, and circles of the sketch that run along that face's one edge loop. A loft that
joins a body is read the same way when the file also keeps the model right before it: only a face
the loft itself added counts, not one in a plane where that model already had a face, nor one that
meets an earlier face. A section that lies inside the joined body leaves no end face and stays
refused. Otherwise the section remains a named loss, with the original shape retained. Resolved historical face
boundaries and terminal points already have editable sketch representations; Dutchman does
not interpret native selection identifiers. A profile picked inside a sketch that does not name
its boundary curves converts only when the whole sketch proves one region; otherwise the
report says that the curves are missing.
A face or body pick can carry the source's own name for it beside the one face or body cadmpeg
resolved it to. Dutchman binds it by that identity, when it is in the feature's input, for the
faces of Delete Face, Replace Face, Move Face, Split Face, loft sections, and extrude, revolve,
and sweep profiles, and for the body seeds of mirrors and of linear and circular patterns.
A Move/Copy Body pick binds the same way, to a body its own input holds. Shell, draft, and
Offset Face picks that carry the name are still refused. The
rule is not only Fusion's: cadmpeg's SolidWorks and FreeCAD readers also state picks this way.
A pick with no resolved identity, or whose cached surface differs from the face's, stays a named
loss, and so does a step whose pick cadmpeg reports as assumed, with two exceptions. An extrude of
a face of an imported base is kept when its result matches the source's. An extrude, Delete Face,
or Move Face is mapped like any other when the shapes the file stores right before and right after
it confirm the assumed faces:

- For an extrude, the shape after it has a new flat face with the picked face's outline, at the
  distance the extrude states. After a join or a cut the picked face itself is gone.
- For Delete Face and Move Face, exactly the picked faces have left their surfaces.

Every other face of the shape before is tried as well, and the pick stands only when none of them
fits. The refusal says whether the shapes point to another face, fit several, or don't show the
face, or which of the two shapes is not stored whole. Drafted extrudes, extrudes that start away
from the face, and outlines with curves other than lines, arcs, and circles can't be confirmed
this way.
Newer cadmpeg versions read more kinds of steps, and say where they only assumed how: which region
of its sketch a step uses, which way an extrude or revolve runs, where it ends or how it tapers,
the side of a rib, the settings of a loft or of a pattern along a path, or the bend values of a
sheet-metal rule. Such a step is mapped, and kept only when the result confirms it.
First, SolidCraft's replay up to the step is compared with the bodies the file stores right
after it. There have to be as many, and their volume and center of mass may be off by no more
than a thousandth of what the step itself changes, or a hundredth where faces aren't flat. So a
small cut in the wrong place shows on a large body too. An error that is the same on two
opposite sides doesn't show in that. A step that changes too little to be seen is not
confirmed. A stored state that may lack a step's last changes, as after a pattern, says
nothing. A mirror of a single body or feature has only one copy to store, so its state counts.
These checks use at most half of the time limit below.
When the file stores nothing after the step that is known closely enough, the bodies it stores
after a later step count, or the finished body. These prove the steps up to there together, not
each one: a wrong step whose effect a later one removes again is not noticed there. A design
with more than eight such steps compares neighbors together first, and tells them apart when
that fails.
Without a match, or without SolidCraft to compare with, the history stops at the step and says
what was assumed. All these comparisons of one part share the time limit of one, and nothing
else uses it up; when it runs out, the history stops at the first step not confirmed yet. A
reading that cadmpeg always gave stays as it was, also where it now says that it is assumed. A
thread is kept as stated, because its position doesn't show in the body. A K-factor changes
only the flat pattern, so the report names it as not checked (`history/k-factor-unchecked`).
When the file doesn't say which component a step belongs to, and cadmpeg took it from the step's
place in the file or the bodies it changes, the report names the step
(`history/step-component-assumed`).
The stored state of a derived base whose history cadmpeg assumed
(`history.derived-base-history-assumed`) proves nothing at that step.
Sketch names follow their timeline sketch features.
Extrudes ending on a historical whole cylindrical face require SolidCraft 0.51.2
or newer and a unique replay match of the carrier, area, and boundary. Curved
starts remain not supported yet. An axial end can use a blind distance only when its
own stored result cap identifies exactly one rim plane, with matching profile area;
the earlier cylinder and the resulting geometry still require replay proofs. No
near-rim or far-rim convention is assumed (see docs/history.md).
Independent F3Z member decodes state their own document root, so minimum-reproduction
checks validate each member as a complete document.

Face partitions made by one datum plane, or by flat faces of the input that lie on one plane,
can retain editable history on SolidCraft 0.52 or newer for surface intersection with an
extended tool, when the historical input faces have resolved boundaries and lie on one
uniquely named earlier body. A flat tool face extended is its plane, so the partition is
written as a split by that plane. A datum or origin plane is taken whole, whether or not the
source extends it. A tool of sketch curves on an earlier planar sketch is written as a split by those curves swept along the sketch normal, joined end to end: a
closed loop cuts along itself and an open chain is extended straight past its ends. Lines,
arcs, circles, and ellipses are mapped when no three curve ends meet at one point and every
open end is on a line; when the tool picks some of a sketch's curves, a copy of the sketch
keeps only those curves solid. A sketch tool that is not extended is mapped too when its
curves close into loops with no open end, since a closed loop has nothing to extend; an
unextended tool with an open end or a face is left out, and the reason names "Extend Splitting
Tool". With the setting on, a curved face, faces on several planes, or a surface body as the tool
is left out with a reason that names it too. Branching curves, open chains that end on an arc, splines,
3D sketch, edge, and curved-face tools, several planes, and incomplete face selections are
left out with a named reason; a Split Face changes no shape, so the features after it keep
their editable history on the unpartitioned faces.
A Fusion Split Face that projects its tool, along a vector or to the closest point, instead of
intersecting it with the faces stops the history with a named reason.

Linked components whose designs are absent from the file are left out and reported,
including unresolved placeholders in definition-owned product structure. Export the
assembly as `.f3z`, or put the linked designs' `.f3d` files beside it. Breaking a link
before export stores the component locally and does not report it as missing. Each missing
occurrence is counted as left out for this reason, whether or not the design states where it sits.

Revolve profiles and axes now follow their stored curve and region selections, including
resolved unions of subdivided regions. Unresolved stored selections remain native and
reported; a known sketch carrier can still map when Dutchman's source body check confirms
the inferred region.
An unreadable sketch point no longer discards otherwise readable design history. More
component occurrence frames and inserted-component placements resolve, and construction-plane
mirrors read their selected work plane. Known simple and clearance hole forms no longer
report an assumed diameter; tapped holes still report how their stored bore is interpreted.
A Fusion coordinate system or joint origin that cadmpeg keeps as a native construction
reference builds no geometry, so history continues past it when unused. The same holds for
any plane, axis, point, or frame step whose position can't be read. Consumers that
already carry resolved placements need no separate datum; unresolved consumers remain
reported with a reason.

Bodies now follow the component that stored them, and component placements read from saved
local occurrence paths, so more designs open as placed parts with their own history. A local
occurrence whose placement no stored path proves stays unplaced and is reported.
When a joint supplies a missing holder pose from a placed descendant, the descendant keeps
its world position while the holder is placed. Holders with stored poses keep those poses.
The reader also retains Combine operations, partial Sweeps, path patterns, face-group edits,
spheres, Emboss, and mesh conversions in neutral history. Emboss and engrave map onto one flat
or cylindrical face (see [history.md](history.md#emboss-and-engrave)). Features that still need an operand
or form Dutchman does not map stay blocked, with the final shape preserved.
Fusion sheet-metal bends drawn on sketch lines, contour flanges, unfold and refold, mixed and
partial chamfers, mesh removals, combinations and plane cuts, surface untrim settings, and
timelines with empty slots also come through as neutral history. A Combine whose tools are
generated in another component binds them to the feature that made them. A Combine also maps
when its input holds several bodies, as long as each body it selects is one an earlier feature
named. The first body feature of a component is read against the bodies the model already held,
so its new body keeps a name that a later cut or join of only some bodies can pick. An extrude,
revolve, loft, or sweep that made several bodies at once does not say which is which, and neither
does a pattern of bodies. A later Combine that takes all the bodies of one extrude or revolve, or
all the copies of one pattern, needs no such answer and maps: a join of all of them, or a cut,
join, or intersection that uses all of them as tools. For a pattern of bodies, SolidCraft has to
make as many copies as the source stores, in rows or on a circle, also with places left out, and
it needs SolidCraft 0.69 or newer; an only copy that a later step picks keeps its own name, or is
called "Body N" where SolidCraft could have given that name to an earlier body. When a later step
picks one of several, SolidCraft's replay up to the step that made them has to show it. Dutchman
looks for up to eight of the flat faces stored for that body, those whose whole boundary it can
read: exactly one rebuilt body has to have all of them. One that no rebuilt body has, as where
SolidCraft leaves a flat face divided, is passed over when at least three others are found for
it. The name then goes to that solid, also when the step already named its bodies in another
order. A body the replay does not show keeps the name its step gives it now, or has none. When
the replay shows that the step's names are on the wrong solids and more than one body is not
shown, or SolidCraft makes more or fewer solids, those bodies lose their names. The history stops
at a step that picks a body without a name, and the reason names the step that made it and why no
replay showed it. Tools that a Combine of all the bodies keeps get their own names and colors
only when a replay shows them; otherwise they are numbered, and the Combine stays editable. This
needs a SolidCraft CLI and verification left on. Each history gets up to 16 such replays, which
share 240 SolidCraft calls and two minutes; bodies made by later steps stay as they are. The
pieces of cuts and splits have an allowance of their own, which they share: 8 replays, 120 calls
and one minute.
Both pieces of a body split by a plane can be picked too, also one that a later step removes: the
shapes stored before and after the split show the side each piece is on. Where a split leaves
several pieces on one side, the same kind of replay has to show every piece when a later step
picks one. When Fusion keeps the split body as the first piece behind the plane, the plane is
turned round, which takes a second replay. Where SolidCraft still leaves the split body's name on
another piece than Fusion, or Fusion keeps none as the split body, the pieces are named only if
that piece has no name of its own in Fusion, nor the split body. In a model too large to read
whole, only the bodies in question are read, and of bodies that are too large themselves only a
few flat faces; bodies made together there use the allowance of cuts and splits. A cut can leave
a body in several pieces too. When a later step picks a new one, the same kind of replay has to
show every new piece. Where SolidCraft leaves the cut body's name on another piece than Fusion,
the names change places, unless Fusion has a name of its own for one of the two. Picking one body
or one piece needs SolidCraft 0.69 or newer. When a later step picks the body that is left of
several a join makes into one, the join names them as its targets, that body first: SolidCraft
keeps the first target the join meets, or the oldest body when none is named. Dutchman does so
where SolidCraft would keep another body, or where the order it would take them in isn't known.
The finished body then has the name and color Fusion keeps. This needs SolidCraft 0.69, and a
join written as several features is left as it is. A stored body that the finished design no
longer holds, such as a pasted body that a Combine uses up, gets a name when a later step can
only be written with it.
Selecting the same body twice, or a native body reference
that resolves to no body, is
not supported yet; Dutchman keeps the final geometry and reports the reason. Bodies a definition
holds without being placed (stored frames) are placed with the occurrence that inserts them,
and an archive whose design metadata joins an asset identity to its version now reads.

A Move whose pick names a body that the shape stored before it does not hold is settled by the
shapes stored on both sides of it: as many bodies must have changed as the Move picks, and each
must lie where the Move states. Otherwise the Move stops and the reason says what is missing. A
copy is not settled this way.

Shell, Draft, Offset Face, Move Face, Replace Face, and Delete Face steps accept a picked face that
the design states together with its source record. The face must be resolved in the step's input state, or be the only face there on
the stated surface; otherwise the step stops with that reason. When a Split Body, Split Face, Move
Face, Replace Face, or Delete Face pick states its surface and the picked point, and several input
faces lie on that surface, the one face whose boundary holds the point is taken. A point in no face
or in two, or a face whose boundary is not read, stops the step with the same reason.
A Shell states only the faces it removes. When the part has several bodies, the shell works on the
body that holds all of those faces in the model right before it. That body needs a name of its own
from an earlier step; otherwise the step stops with that reason.

The reader also retains more box, Pipe, unequal-wall Shell, and UnStitch definitions in
neutral history. These still need the operands and feature forms Dutchman supports;
UnStitch remains a blocker, with the final shape preserved. A box maps when its frame lies along the model axes (cadmpeg places a box by its minimum corner); one turned off them stays a blocker, since SolidCraft's box is axis-aligned.

Historical body centers use bounded samples along curved edges as well as vertices and
proven circular extrema. cadmpeg identifies incomplete edge or topology evidence separately;
only bodies certified as exact have exact bounding-box centers.

For SolidCraft 0.44 and newer, an extrude join, cut or intersection can select the
bodies it modifies. Dutchman tries the reader's modified-body outputs as targets
when earlier features have named every one, and keeps that scope only at the final
body-building feature when replay matches the final source geometry. Intermediate
body centers do not establish all participants, even when exact; an intermediate
join with one output body is the exception when the source stores as many bodies
right after it as right before it: it consumed none, so it targets its output body.
Other intermediate features keep the previous mapping. Unknown or conflicting evidence also retains
the previous mapping. Native participant expressions are not interpreted. A join
with several output bodies still uses the previous mapping because its surviving
body identities are not established by those outputs.

An extrude whose typed record says its join, cut or intersection applies to only some
bodies, each picked as a body an earlier feature made, combines with only those bodies on
SolidCraft 0.69 and newer; those stored targets take the place of the scope inferred from
its outputs. A pick must name one body an earlier feature has named, or the extrude stops
the history with "its target bodies are not resolved" and the reason. Older targets keep
the final geometry with "an extrude that combines with only some bodies needs SolidCraft
0.69 or newer". A pick that also carries the resolved identity of its input body is listed
from the input state instead where the older rule reaches it, from SolidCraft 0.69. A native
pick with no resolved identity names nothing by itself: unless the states around the step settle
it, as below, the extrude stops the history.

A step that removes bodies can pick one only by a number of the source. It is then the body that
the state before the step holds and the state after it does not. The step stops the history when
the number of such bodies is not the number of different picks. After the last step of a part,
the current model is the state after it.

A join, cut or intersection can pick its targets the same way. A step changes only its targets,
so they are the input bodies that the states on each side of it show changed or gone, when there
are as many of those as different picks. When there are as many picks as input bodies, the picks
name all of them. For a Combine the target is the one input body that changed and stayed, and
the tools are the bodies that went, or with kept tools all the other bodies. The order of the
picks is not used. A count that does not fit, a resolved pick of a body that the step did not
change, or a missing state stops the history, and the reason says which.

A target body keeps the name of the step that made it. The bodies a step makes are those its
stored end state holds and the state before it does not. After a sketch or a work plane, which
store no state, the state before is the one of the last step that changed a body.

On SolidCraft 0.44 and newer, a consumed boolean tool with no final body row
keeps a name only when its identity is proved: the source retains exactly one
history body with `produced_by` matching its single-output producer, or the
complete replay matches the final source geometry. Replay candidates keep
their names only after that check passes; intermediate body centers cannot
confirm them. An output ID alone is not proof. Without proof, selecting the
tool stops editable history with "it selects a body that an earlier feature
has not named". Older targets keep the previous mapping.
An output missing from current geometry can bind to its exact producer's unique
historical body. A component with no current bodies retains its last proved
historical output, including its own bodies when it also holds child components.
Ambiguous history states are left unresolved.
Where the reader states that the stored states leave out the bodies of part of
the history, such a state proves no body absent and none the only one. A body or
face it does hold is still used.

A mirror of one body names its single new output for later combines.
A generated selection can resolve through its earlier producer when that
producer has one declared result body and one named output. Ambiguous generated
results, historical selections, and native body references remain blockers.
Targets before 0.44 keep the previous output.

## Set up Export from Fusion with CAD Lifeboat

Export from Fusion in the desktop app asks an add-in, the Fusion exporter, to export designs
from inside your Fusion. The [CAD Lifeboat](https://github.com/cad-lifeboat/lifeboat) app sets
that add-in up in Fusion and keeps it current, so Dutchman does not install the exporter
itself. The exporter runs only in Fusion, so the entry appears on Windows and macOS.

1. Open **Export from Fusion**. Dutchman looks for the running add-in every few seconds. It
   reads the small file the add-in keeps in `.cad-export/agents` in your home folder, and
   counts the add-in as running while that file was updated in the last minute. A stale file with
   Fusion's process still alive shows "Fusion is busy" and keeps waiting (Fusion can take
   minutes over one large design); a stale file with the process gone means Fusion closed.
2. If the add-in is not found and CAD Lifeboat is not installed, the window says that CAD
   Lifeboat sets up the Fusion add-in and offers **Install CAD Lifeboat**. Dutchman downloads
   the installer for your computer from CAD Lifeboat's latest release, checks it against the
   release's `SHA256SUMS` before running anything, runs it (on macOS it opens the disk image;
   drag CAD Lifeboat to Applications), and then opens CAD Lifeboat. If the download or the
   check fails, the window says so and links to CAD Lifeboat's download page.
3. If CAD Lifeboat is installed, the window offers **Open CAD Lifeboat**. Its Fusion section
   installs or updates the add-in and shows the one step you do yourself.
   The "Waiting for the Fusion add-in" spinner appears only after **Install CAD Lifeboat** or
   **Open CAD Lifeboat** has started the app (or its installer); before that the window shows
   only the status and the button.
4. Switch the add-in on once in Fusion. No program can do this for you: press Shift+S
   (Utilities > Add-Ins > Scripts and Add-Ins), find FusionBulkExport, tick **Run on Startup**,
   then switch **Run** on. Dutchman keeps waiting and carries on by itself when the add-in
   starts.

An exporter you installed by hand (a `FusionBulkExport` folder in Fusion's Add-Ins folder) keeps
working: Dutchman uses whichever exporter announces itself, whatever installed it. If that
folder holds an exporter that is not switched on, the window shows its version and the
switch-on steps instead of offering CAD Lifeboat. Dutchman does not download, replace or
update the exporter, and Settings > Updates shows no exporter row; CAD Lifeboat's own row there
covers the app.

## Public Fusion shares

The desktop app accepts pasted `a360.co` and `*.autodesk360.com` links and dropped
`.url`/`.webloc` shortcuts (or URL text where the desktop delivers it);
`dutchman convert <url>` accepts them too. The share page must expose a public file
download URL or download link reachable without login. Dutchman downloads that native
file and runs the existing local conversion; conversion coverage is unchanged.

Public share downloads screen resolved addresses on every hop and connect only to the
screened public destinations. DNS, connection, TLS, and body streaming share the two-minute
deadline. CLI cancellation and intentional exits remove the temporary source.

When a share needs login, has expired, disables downloads, or exposes no public download,
Dutchman asks you to download the design in Fusion and drop the file into the app.
Downloads stay on allowlisted Autodesk HTTPS hosts, with a 200 MB cap and two-minute
timeout. See [Public share links](guide.md#public-share-links) for limits and cleanup.

## Export from inside Fusion

A separate add-in, [Dutchman's Fusion exporter](https://github.com/dutchman-cad/dutchman-export-fusion)
(preview), reads the timeline of the design you have open in Fusion and saves it as a SolidCraft
design with its feature history. Dutchman Convert reads the saved `.f3d` file instead. Try the
add-in when a converted file keeps the shape but loses features you want to edit.

You need Fusion on Windows, or on a Mac with Apple silicon, and SolidCraft 0.61 or newer on the same computer.

1. Start Fusion once, so its add-ins folder exists.
2. In Dutchman, open **Settings** and, under **Export from inside Fusion and Inventor**, choose
   **Install Fusion add-in**. Dutchman downloads the add-in's newest release (the highest version,
   pre-releases included), checks it against the
   release's checksums, and writes it into Fusion's add-ins folder. Nothing needs a terminal.
3. In Fusion, open **Utilities > Add-Ins**, select **DutchmanExport**, and press **Run**.
4. Open a design, choose **Utilities > Add-Ins > Export to SolidCraft...**, and pick where to save.
5. Open the saved `.sc` file in SolidCraft.

From a script: `dutchman addin install fusion` (`dutchman addin status` shows what is installed).
**Reinstall** in Settings, or running the command again, replaces the add-in with the newest release.

A feature the add-in can't export exactly is refused by name, with the reason. The release page
lists what exports and what doesn't yet. This add-in is not the one **Export from Fusion** uses
below: that one downloads many designs from your account as files.

### Without Dutchman

1. Start Fusion once, so its add-ins folder exists.
2. Download the zip for your system from the
   [release page](https://github.com/dutchman-cad/dutchman-export-fusion/releases/tag/v0.1.0-preview.2)
   and unzip it.
3. Open a terminal in the unzipped folder and run:
   - Windows: `.\bin\dutchman-export-fusion.exe install-addin`
   - Mac: `xattr -dr com.apple.quarantine . && ./bin/dutchman-export-fusion install-addin`
4. In Fusion, open **Utilities > Add-Ins**, select **DutchmanExport**, and press **Run**.

## Export from Fusion

On Windows and macOS, Dutchman Convert can ask the Fusion exporter, an add-in running inside
your Fusion, to export designs from your Fusion account, and convert them. It needs the exporter
running (open Fusion with the exporter switched on). Choose **Export from Fusion…** (in the bar with Convert) and:

1. Dutchman asks Fusion for the list of your hubs, projects, and designs. Nothing is opened
   or changed in your account.
2. Pick designs in the list (hub, project, folder, design). The search box matches any of
   those names. Everything a picked design inserts is exported with it.
3. **Export** starts the export. The window shows which design Fusion is on and how many are
   done. **Stop** keeps everything finished so far.
4. When it ends, the export folder is converted like a folder you dropped on the window, and
   the results appear as usual.

If the window cannot find the exporter, it says so and offers **Install CAD Lifeboat** (or
**Open CAD Lifeboat** when it is installed); see [Set up Export from Fusion with CAD
Lifeboat](#set-up-export-from-fusion-with-cad-lifeboat). The window keeps waiting, and carries on
with the list of your designs by itself as soon as the exporter is running. While Fusion is busy with a large
design it says so and waits.

Dutchman writes the export into its own folder, `Dutchman Fusion exports` in your home folder.
The same set of designs always goes to the same folder, so asking again carries on where an
earlier export stopped, and designs that already exported are checked and skipped.

If some designs fail, the window says how many and offers **Try again**; the same export
resumes and only retries the failed ones. A failed or stopped export says in plain words what
happened and what to do: another export using the folder, Fusion signed out or out of
memory, a full disk, Fusion closed during the export, and so on. **Convert what exported**
converts what was finished.

Dutchman waits for Fusion while a list or an export runs. If Fusion closes, or the exporter stops
answering, for a whole minute, or Fusion does not take a request within two minutes, Dutchman gives
up with a plain message and **Try again** (the export carries on where it stopped). **Stop**
asks Fusion to stop; **Stop waiting** leaves the step without waiting for an answer. If the list
cannot be made, the window says why and waits for **Try again**; it never asks again by itself.
Dutchman only uses the exporter whose jobs folder is the `jobs` folder inside `.cad-export`, and it
shows at most 100,000 designs and 32 levels of folders.

This uses the exporter's job files in `~/.cad-export` (`%USERPROFILE%\.cad-export` on Windows):
an `inventory` job into Dutchman's folder, then an `export` job with the picked designs by id,
`include_references: true`, `formats: ["f3d", "step"]`, `rebuilt_f3z: true` and
`older_versions: "move"`. Progress comes from the job's status file, **Stop** creates its
`.cancel` file, and after the job ends Dutchman deletes its three job files. Everything the
exporter writes stays on your computer.

## Linked components

The result card puts missing linked components first, with the Fusion export fix. It lists
up to 10 known names, followed by "and N more"; when names are unknown, it shows only
the count. The command line shows the same warning before the other result details.
The linked-components loss remains in the detailed report.

A single .f3d whose components are linked from other files, and are not inside it, has no
bodies of its own. Dutchman says "this Fusion design links its components from other files,
and they aren't inside this .f3d" and asks you to export it from Fusion as .f3z (File >
Export > Fusion Archive), which carries the linked components. The JSON error has `kind`
`assembly` and stage `input`.

## Mesh bodies

A Base Mesh Feature is kept at its position in the editable timeline when cadmpeg resolves
its tessellation IDs to decoded mesh bodies. Later independent features can continue replaying.
Operations that use the mesh as an operand are not supported yet and stop replay with a named
reason. Unresolved or unavailable mesh geometry also keeps the existing fallback. Mesh history
uses the same placed vertices, welding, colors, and version-dependent shading normals as the
mesh output described below; mesh imports are supported throughout the SolidCraft target window.

A Fusion mesh body (an imported STL, OBJ, or 3MF, or a scan) is kept as a SolidCraft mesh
body. Dutchman writes the triangles cadmpeg decodes as one Mesh feature, in millimeters with the
design's placement already applied, in a component of its own that is stood up like the solids
(Fusion designs are Y-up), and the report says
"mesh kept as a mesh body (N triangles)". Equal vertices are welded so a closed mesh stays
closed, degenerate triangles are dropped, and a mesh body's name and color carry over. Shading
normals the source stores per corner are kept for SolidCraft 0.45 and newer (older targets get the mesh without them). SolidCraft's file has
no hidden state for a mesh body, so one hidden in Fusion is shown and the report says so.
A design that has only mesh bodies converts to a design of those meshes; there is no history to
replay, so the check reads "not applicable". A design with both solids and meshes converts its solids
as before and adds the meshes after they are checked, so the meshes never affect the history check.
Meshes decoded in the assembly document are also kept, using the document coordinates
supplied by the reader; occurrence placements are not applied again. Meshes available only
in separately read part files are not written yet. FreeCAD and SolidWorks output cannot keep a mesh
body: for a design of meshes alone they still say "it has mesh bodies (N), which Dutchman
doesn't convert yet, and no solid bodies could be read" and ask you to convert the meshes to
solids in Fusion, then save a new copy. The count comes from typed mesh selections and from
decoded meshes, also those of a design without a mesh-import feature, such as a mesh-workspace
design; a mesh counts once.
An undecoded mesh container or an unresolved source alone cannot supply a count, so the existing read
error remains. Designs with both B-rep and mesh bodies report reader losses for meshes it could not
decode.

Cadmpeg projects decoded mesh containers as CADIR tessellations in model millimeters,
with placement applied, and links them from mesh-import features. When a container cannot
be decoded, a mesh-import feature may instead retain native body members with the loss
`f3d/feature.mesh-import-tessellations-unresolved`. Those references carry no triangles.
Dutchman does not reconstruct mesh geometry from native records.

When cadmpeg reports `f3d/design.mesh-only-untransferred` for a Fusion design with no decoded
B-rep bodies or placed components (its only bodies are meshes, and none of them could be
read), Dutchman says "it holds only mesh bodies, which Dutchman doesn't convert yet, and none
of them could be read" with the same advice, at `error.stage: "decode"`. That loss carries no
mesh count, so the message names none.

## Parts and history

Body moves require SolidCraft 0.45 or newer. This requirement applies only to designs
with a body move; it does not trigger a general history-loss notice for older targets.
Dutchman keeps resolved translations
and axis-angle rotations, including explicit pivots and moves stored as one fixed placement
matrix, when every selected body has
a proven earlier name; in a design state that holds several bodies, a moved body is the
one earlier named body whose creating feature affected exactly its history slot. CADIR supplies millimeters and radians; the writer never
infers a transform from final geometry. Unresolved body selections, unresolved
point-to-point motion, several copies, and copies of several bodies in one move remain
blockers; a move that copies one body keeps the original and names the copy. A matrix that
scales, shears, or mirrors, and one that disagrees with the result the source stores beside it,
are blockers too. Bodies
available only as final geometry also require a captured pre-move body: a pasted or base body
that a later move shifts is imported as the source stored it right before that move. Older
targets keep the original final geometry with a named version refusal.

A face extrusion on an imported base needs a matching source result as well as a
proved input face. Matching a boundary and its outward side cannot establish that
the historical base and the final body use the same frame. The writer checks a
single-body result at the final body-building feature, including surface distance;
a missing or differing result refuses the extrusion and retains the imported final
shape. An earlier extrusion is checked against the result the source stores after it.
Without a stored result, a run of face extrusions on one imported base is judged by the
last one's result; any other such extrusion is not supported yet, because its own result
cannot be proved.

The source can record the extruded face at the opposite end of an identical profile, as on a
bar. The writer then starts the extrusion from the end that puts its far end on the next
feature's face or, for the last one, from the end whose result matches the source. A face with
a hole is extruded with the hole open.

A component that cadmpeg names no bodies for does not stop the design from being written as
components, as long as cadmpeg attributes bodies to at least one component. It stays as a
named, empty component, any bodies of it sit with the design's own bodies at their stored
position, and a Degraded `components` note names it. When no component has attributed
bodies, the design still converts as stored.

A placed part that ends up with no bodies is named in the report with its reason: its shape is
stored only as a mesh, it links to a design that is not in the file, or no bodies were found
for it.

As-built joints build no geometry and do not stop the part's feature history. Typed
assembly-joint timeline rows also need no part feature, and neither do rows that copy a
component or move it into another component (Copy/Paste and Cut/Paste of components): the
placed occurrences carry them. A pasted component stops the history when the stored states
around it show that it added or removed a body of that part. Paste New, whose body is the new
component's, doesn't stop it. A later step that uses a face, an edge or a body of a pasted component
is refused itself when that component doesn't lie where the part does. Unresolved connector context and
assumed motion bindings are reported separately.

A joint or rigid group that Dutchman can't read yet does not stop the history either,
because it changes no body. It is left out, and the report names it. Parts may not sit
where the joint puts them.

Bodies a Combine used up as a tool, or that a Remove step took out of the design, are left out when cadmpeg marks them hidden and no component owns them; an Info `bodies` note gives the count. A body an active Remove deletes is left out too, even when cadmpeg lists it as shown, as long as cadmpeg resolves which body the Remove names; an Info note on the Remove gives the count. Bodies you hid yourself stay available and are written marked hidden: SolidCraft 0.42 and newer open them hidden, while older releases show a part with both shown and hidden bodies whole. An Info note gives the count. A hidden body the editable history rebuilds has no STEP of its own to carry that mark, so it is listed in the design's hidden bodies instead, at every placement of its part, and opens hidden too.

Leaving these bodies out works from a plan of what to remove; the model is copied only after that plan is made, so a large design does not hold its full description and the copy in memory at the same time.

Fusion's own STEP export leaves hidden bodies out, so a STEP you export from Fusion can have fewer bodies than the design Dutchman writes, and a design whose bodies are all hidden exports as an empty STEP. When the counts differ, check the extra bodies in SolidCraft's browser: if they're hidden there, they're the bodies you hid in Fusion, not extra geometry.

| What the codec gives | What Dutchman does |
|---|---|
| The design's B-rep, with body transforms applied. | Converts it: restated as STEP, written as SolidCraft's import. |
| A design saved while Fusion was offline, which records no cloud lineage. | Reads it like any other design. |
| A Base Feature that holds a stored solid (no recipe), typed as a base body. | Writes it as a SolidCraft Import at its place in the timeline; later features keep their history. Each body it lists is judged on its own. (1) A stored state shows the body as the Base Feature left it: that shape is imported and the later features rebuild on it; the replay right after it is compared with the bodies the source stores there. The state is the one right after the Base Feature, or the nearest one before the first step that may change the body, when only steps that cannot change it stand between: sketches, construction geometry, joints, component inserts, other Base Features, features that make a body of their own, and moves of other bodies. Only a state of the body itself is used, never that of another body. The Base Feature's own captured result decides before any state, unless it shows the body with the faces the design ends with: it can be a copy of the finished body, so it proves nothing. Several states at one place must agree in every record, and a state there that lacks the body ends the search. A state is no evidence when cadmpeg gave the body to every state as the design ends with it, when it filled a gap in the body's own history, or when it could not read the states of the timeline. (2) No such state, and no later feature changes or moves the body: it is imported as the design ends, unless a state that is no evidence shows its faces elsewhere: then the Base Feature is refused. (3) No such state, and only joins, cuts, intersections, and holes change it later, and no step moves it or its faces: it is imported as the design ends, and those features re-apply without changing the shape, so they are kept but counted as re-applied, not rebuilt. (4) Otherwise the Base Feature is refused, naming the later feature. A move, face offset, or draft whose body cannot be told counts as one that moves every body. Bodies of both kinds give two Imports; a feature of (3) that also changes a body of (1) refuses the Base Feature. A body an earlier step already made is left out with a note when the states right before and after the Base Feature hold it unchanged; without that proof the Base Feature is refused, because importing the body again would double it. A Base Feature that holds no bodies, or none but such, is not needed. |
| A Copy/Paste Bodies that copies one body within its component (`extract`). | Writes a SolidCraft Move that copies the source body in place, on SolidCraft 0.45 and newer. cadmpeg finds the source by the names of the finished design and says that this is an assumption (`feature.body-design-link-assumed`), so the step is kept only when the stored states around it prove it: the source is in the state before, the paste adds one body and changes no other, and that body has the source's corners, curves, and surfaces at the source's place. Otherwise, as when another body with the same shape lies there too, when one paste copies several bodies, or when cadmpeg doesn't resolve the source, the copies come over as a SolidCraft Import of the bodies the file stores after the paste. The same goes, on SolidCraft 0.45 and newer, when the file gives the source body only as the design ends. The Info note `history/pasted-body-stored` then gives the reason. This needs stored states that show exactly the pasted bodies as new, none gone, and none of the others in another shape. They also have to show the copies' component for certain, or the copies must end where the paste put them; else the history stops at the paste. It also stops there when a later step changes only some of the copies of one paste. |
| A Copy/Paste Bodies that pastes copies into another component (`insert_bodies`, or `extract` with other owners in the stored states). | Writes the copies as a SolidCraft Import at the paste's place in the timeline, like the bodies of a Base Feature. It keeps no link to the source, which is in another part. cadmpeg can name the occurrence the source was picked on; the stored states decide without it. When the stored states don't show the component of the source and of the copy, or cadmpeg only assumed it (`history.state-owner-assumed`, `assembly.component-body-owner-*`), or a later step can move a body to another component (cadmpeg then gives the body its last component at every step), the source is not proven, and the rule for such copies in the row above decides. |
| A Cut/Paste Bodies: stored bodies with a `linked` origin and `f3d:source_removed`, or any stored-body step of a Fusion design that the stored states show taking another body away. | In the component the body goes to, the same Import. With `f3d:source_removed` only when the stored states show that the source went and only the stated bodies came; else that step is refused. In the component it leaves, the step is refused when an earlier step there works on the body: the history stops at the paste and the final shape stands, so the body is never there twice. The same goes for a step that takes a body away and puts one in within one component; in Fusion, use Move instead. A body whose faces go on in another one only changed its name and stops nothing. When neither the paste nor the states say which body goes, the component it leaves is not stopped. |
| A thin extrude with a decoded typed wall definition. | On SolidCraft 0.44 and newer, writes a thin-wall Extrude with its symmetric, one-sided, or two-sided wall thickness. Supported spans and joins come from that typed record; a start away from the profile plane maps as it does for a solid extrude. A wall along a picked sketch region follows every boundary of the region, holes included, on the side the source states. A one-sided or uneven wall around a hole is kept only when the stored bodies prove the result, because the source states one side for all boundaries. Regions that share an edge (the source doesn't say how their walls join), picks that don't match the resolved regions one for one, a boundary that uses only part of a curve, an unstated side, unsupported options, and unresolved selections stop the history with a named reason; older targets keep the final geometry. Target bodies are settled as for a solid extrude: the model history reads the picks against the bodies the file stores before the step, and writes either every body or a list of only those picked (the list needs SolidCraft 0.69). Where the picks don't name bodies proven to be there, the step stops and says what is missing. A sweep from one side of the sketch plane to the other that states a different wall on each side is refused. |
| A thin extrude whose wall thickness is still undecoded (its loss `f3d/feature.extrude-wall-thickness-native` names the extrude). | Stops the history at that extrude with "its wall thickness is not decoded yet, so this thin extrude is not supported yet", keeping the final geometry. |
| A Canvas: a reference image placed in the design, including a native `Canvas` operation retained by older decoders. | Needs no feature: it builds no geometry, so it is counted as not needed and doesn't stop the history. |
| Stored geometry from any format (`stored_geometry`) with output bodies, solids, and sheets. | The same Import, holding exactly the bodies it outputs. |
| A mesh body whose container cadmpeg cannot decode. | Leaves it out and reports it as an undecoded mesh body. |
| Parameters, planar sketches with typed and native constraints. | Mapped, including point-on-curve coincidences, point-to-line distances, resolved finite-endpoint distances, and parallel-line spacing. Dimensions keep their parameter expressions, so user parameters drive the editable geometry. Native constraints without neutral operands are reported as not carried. |
| Spatial (3D) sketches. | Mapped as SolidCraft 3D sketches at their solved positions (lines, arcs, circles, splines, points). On targets 0.44 and newer, neutral point joins, point distances, line lengths (including repeated lengths), principal-axis directions, and line-to-line and line-to-arc endpoint tangencies carry across; dimensions keep their parameters. Meeting endpoints alone do not create relations. Sweep paths and rails follow their selected curves. Other constraints and links to model edges are reported as not carried; a relation that cannot be read does not drop the curves. Curves and points projected, intersected, or included from model geometry, such as a model edge included in the sketch, are kept where the source last solved them, with a note of how many no longer follow the model. A curve projected onto a curved face comes in as a drawn curve, with no link to the model and no such note. A curve that cannot be written, such as an ellipse or elliptical arc, is left out and reported alone, and a feature that uses it stops with its own reason. |
| A sketch whose plane or 3D curves cadmpeg does not state, or a Sketch item with no plane or curves that could be read. | Left out with the Degraded loss `history/sketch-unresolved`; it no longer stops the history. A Sketch item with nothing readable leaves later features no curves of its own. Otherwise, a later extrude, sweep, or other feature that names the sketch's planar or 3D curves directly still maps with them, and on SolidCraft 0.44 and newer a 3D sketch it names is written just before it. When reference sketches are kept, 3D sketches nothing uses are kept as reference geometry on 0.44 and newer. An unresolved planar attachment no longer blocks independently resolved features; its spatial curves are retained even when the source also has a planar record without a usable plane. Older targets keep the original geometry for a feature that needs a 3D sketch, with its reason. |
| Cosmetic thread annotations with diameter, pitch, extent, and a resolved cylindrical face. | Writes a cosmetic ISO metric thread, including a blind length or the whole face. The designation supplies the nominal size (a Unified numbered size such as 2-56 UNC or #10-32 UNF is read by its gauge diameter, 0.060 + 0.013 x N inches); secondary diameter and pitch may agree at their stated decimal precision. An absent designation is derived exactly from diameter and pitch. Contradictions name both sizes; UNC/UNF cosmetic Thread output (written only on a SolidCraft release with Unified thread support, none yet), modeled threads, and unresolved faces remain reported losses. A thread whose stored face is slightly smaller than the nominal-size sketch circle or revolved profile line that made it (the thread class's diameter, such as Ø9.85 for M10) is rebuilt as an offset-face feature that sets the cylinder to the stored size, then the cosmetic thread: a SolidCraft cosmetic thread cannot change the size itself. Unspecified construction keeps the annotation with a Degraded note. Historical face IDs without input surface geometry remain reported losses. |
| Body Mirror and Remove steps. | A Mirror of bodies maps when its bodies are named by earlier features, are a body the final model leaves out that cadmpeg names by the extrude that made it, or are the only body in the Mirror's own input; it joins its copy to the body when Fusion did, also when only the stored states before and after the Mirror show that. A mirror plane given as a picked flat face is read from that face in the Mirror's input, when the source's own point and normal agree with it. A Remove of such bodies maps as a SolidCraft Remove on SolidCraft 0.40 and newer. |
| Typed extrudes, revolves, fillets, chamfers, and more, with selections often native. | Extrudes, revolves, lofts, sweeps, spheres, tori, coils, and whole cylinders map and whole cones on SolidCraft 0.24.1 and newer (see ARCHITECTURE.md for the cases); boxes map when their frame lies along the model axes; simple, counterbore, and countersink holes drilled at a sketch's points map, on a face of the extrusion or box made just before them; constant-radius fillets and equal-setback chamfers map from proven feature input edge geometry, including on full circles such as a boss's top edge or a hole's rim, and 45-degree distance-and-angle chamfers along a round's arc, the edges beside it, or only those edges, when SolidCraft's replay shows their faces, and those of the edges its tangent chain carries the chamfer on to, meeting square, and unequal chamfers on straight edges and full circles with the face their distance runs along proven on the source's body as stored right after the chamfer (its final body where the states do not show for certain what the chamfer made of it), matched on SolidCraft's own replay of the history before them; an edge that a later group of the same size repeats (for example through a selected face) is blended once; groups of the same size whose edges run on smoothly into each other (an edge, then a round's arc beside it) become one blend, since SolidCraft's first blend would otherwise take the next group's edges along; selections on several bodies become one independent blend per body, with one mapped source outcome (a fillet with a tangency weight of exactly 1 maps as a circular fillet, with an Info note; any other weight is refused, curvature-continuous (G2) fillets map on SolidCraft 0.54.1 and newer only along straight edges between planar faces with planar end faces, when replay verification passes; older targets and unproven or unsupported geometry stop the history there; a fillet or chamfer set with its tangent chain off blends only its listed edges; a chord-length fillet maps as SolidCraft's chord fillet, with the same width between its contact lines; a fillet or chamfer that states non-default or unknown corner options, vertex setbacks, overflow options, or a second size value beside its radius or distance is refused by name rather than mapped with the wrong shape); a fillet with an edge cadmpeg picked as the likeliest of several possible edges (its loss `history.fillet-edge-ambiguous`) stops the history there with the Degraded loss `history/fillet-edge-ambiguous`, since a mirror-image edge would round to the same size and can pass the final check; other blends and holes placed on unresolved faces wait on input geometry (see guide.md). |

Typed fillets accept an explicit rolling-ball corner style or no corner style. Setback
fillet corners and other native corner styles are not supported yet and receive named refusals.
Typed chamfers accept Fusion's default corner (`f3d:chamfer`); mitered and blended chamfer
corners are not supported yet and receive named refusals.

Fusion fillet and chamfer option defaults audited at cadmpeg
`ca79146b3a0394d3db1ff1950dc46290d88b9d21`:

| Blend | Exact option key | Accepted default | Other decoded values |
| --- | --- | --- | --- |
| Fillet | `rolling_ball_corner` | boolean `true` (rolling-ball corner) | `false` |
| Chamfer | `corner_type` | string `"chamfer"` | `"miter"`, `"blend"` |

These exact defaults in `native_options` or `source_settings` preserve the ordinary
blend mapping. Non-default values and unfamiliar keys containing setback, corner,
overflow, roll, miter, vertex, or keep stop the history with the key named.
The pinned decoder actually retains these two settings in the JSON strings
`source_properties["fillet:sets"]` and `source_properties["chamfer:sets"]`, rather
than emitting either option arena. It names no additional option keys containing
those words (including no keep-edge flag); no default is assumed for such keys.
Group fields and radius/distance laws retain their separate checks.


Fusion stores consumed Combine tools (with keep-tools off) and bodies removed by the
timeline alongside its live bodies. For `.f3d`, designs inside `.f3z`, and component parts,
Dutchman leaves out bodies cadmpeg marks hidden only when no CADIR product definition lists
them in its `bodies`. Their exclusive geometry is left out too, with one Info note giving
the count and reason. History remains available; a reference that can no longer map is
reported as a history blocker.

User-hidden bodies that still belong to a component are kept, with an Info note. Hidden
occurrences remain hidden; the current writer shows a part with both shown and hidden bodies
whole, so its hidden members can appear visible in SolidCraft.

Extrudes starting or ending at resolved planar faces bounded by circles or mixed
lines and arcs map on SolidCraft 0.52 or newer. Resolved analytic curved end faces
also map; curved starts, unresolved trims and planar faces with holes retain named
blockers. A recovered circular starting face reports `history/extent-face-inferred`;
review that inferred face in SolidCraft. Replay still compares the result with the
source checkpoint. Older targets preserve the original geometry with a named
version reason. Where the design states whether an extrude ends at the nearest or the farthest
place on a curved face, the extrude is kept when the geometry settles the place, or when the
volumes of the source's bodies at that step, a later one, or the end match SolidCraft's. An end
stated as the nearest place is also kept where the volume between the two places isn't known, as
on a cone or a torus, because the design states that of a plain end too.

Through-all holes omit the drill-point angle because no bottom forms, for every entry form and
every target down to SolidCraft 0.18.2. This preserves the geometry without a loss note. Blind
and to-face counterbores, countersinks, and chamfered entries retain their point on SolidCraft
0.22.1 and newer; older targets retain the existing refusal and original geometry.

Holes ending at a proven earlier planar extrusion or box cap retain their drill point,
including countersunk entries. Fusion measures Extents To to the cylindrical shoulder;
the conical point extends beyond the selected face. Dutchman resolves that distance
along the drilling direction and keeps the countersink at the entry. Unresolved,
offset, tilted, or unproven terminating faces retain a specific history blocker.

Where an extrusion's start or end faces are stored as a selection rule, Dutchman reads the
result the design states for that rule and proves each face in the model before the extrusion,
as it does for faces picked one by one. A rule with no stated result, or one that removes faces
or extends past its picks, keeps the history blocker with that reason.
There is one exception: where an extrusion ends at a picked face and the faces beside it, Dutchman
ends it at the picked face. The faces beside it matter only where the profile runs past the picked
face. The shapes the file stores after that step, after a later one, or at the end have to match.
Otherwise the history stops at that step.
A terminating face with arcs, circles, or inner loops in its outline is mapped when SolidCraft's
replay before the hole contains exactly that face.
Later features rebuild when the hole maps. A refused hole still stops body-building
history; independently resolved reference sketches remain available.

Holes placed at picked sketch points use the point that the pick names. Other details the file
stores with the pick, such as the shapes it resolved to, do not stop the hole. A pick that also
names a region is not supported yet and receives a named refusal.
A hole that starts on the plane of the sketch holding its points keeps those points; a start on
another sketch's plane or axis is not supported yet.

A hole whose picked points lie in several sketches becomes one hole for each sketch, so every
point stays linked to the sketch that holds it. The last one keeps the source name, the others
are named after their sketch number, and the report counts them as the one source step. This
needs sketches in one plane with the same normal, a stated drilling direction, a start on that
plane, and a stated depth or a hole through all. Holes of different sketches must not touch each
other. Patterns of the step repeat all of its holes; another later step that names the hole is
refused. Whole sketches picked for the points of one hole are not supported yet.

An extrude or loft that joins, cuts, or intersects only some of the bodies present is written
with those bodies, on SolidCraft 0.69 or newer. Each one is named by the earlier step that made
it, or as the only body left when every other body present is named. When two names stay
possible, or the body behind the name left may be gone, the step is refused.

A hole that names only some of the bodies it could drill is written with those bodies, on
SolidCraft 0.69 or newer; older targets retain the original geometry. One body pick can list
several bodies, when each is a body the model holds just before the feature.

Closed-edge blends need an exact historical curve carrier in addition to their
sample positions and adjacent face identities. When that carrier is missing, the
conversion reports `its closed input edge has no resolved historical curve carrier, which is not supported yet`.
The samples alone cannot distinguish a circle from an ellipse or another closed
curve. The original final geometry and the editable prefix are retained.

A placed hole can state no drilling direction. Dutchman then drills along the hole axis the
file states, and the start face only says which way along it is into the body. Without an axis,
the hole drills straight into its start face. That needs flat start faces of a solid body, all
facing the same way, as they were just before the hole; otherwise the report says why the hole
was not rebuilt.

Holes on planar historical entry faces can keep their editable history when the boundary
includes circular arcs or whole circles, including a rounded corner or an earlier through
hole. The source's own input-edge ends, midpoints, and tangents establish the circular
centers, radii, and common plane. SolidCraft must then rebuild exactly that bounded face
before the hole; matching the plane alone is insufficient. Placements must lie inside the
filled face, clear of its curved boundary and existing holes, and drill inward. An unsigned
axis takes its drilling side from the proven face. Non-planar faces other than the existing
whole-cylinder radial-hole case remain refused with a specific reason. Without replay,
conversion keeps the original geometry and reports why the hole history cannot map.
Previously mapped straight-cap holes keep their existing output.
This extension requires a target of SolidCraft 0.40.0 or newer; older targets retain the
original geometry with a named reason.

A straight-edged entry face that is no earlier extrusion cap, such as an extrusion's side
wall, or a cap with another feature in between, is proven the same way: SolidCraft must
rebuild exactly that face before the hole.

Sketch ends that miss each other by no more than 0.0001 mm, such as an arc's end computed
from its angles and the line that meets it, are written as one point, so the profile closes.

When every active feature using a sketch selects explicit whole-loop regions, unused lines
crossing selected whole circles are kept as construction geometry. This preserves
layout lines through hole centers without splitting the circular holes during replay. If
another active consumer needs the whole sketch or a different selection form, those lines
stay solid.

A feature that picks every loop of a sketch takes the whole sketch when its other curves bound
nothing. When another feature takes a region between other lines, outside those loops, the
picked loops are listed instead, so the first feature doesn't take that region too.

When a complete-loop extrusion needs a region that solid curves it does not use subdivide
(those lines, or a notch drawn from the loop's edge that another feature's region keeps
solid), it uses an editable profile copy of the sketch. The copy retains its points, curves,
constraints, and parameter expressions, with every unused curve that touches, enters, or crosses
a selected loop as construction geometry. Trimmed selections, which take parts of curves,
continue to use the shared sketch. SolidCraft takes only the undivided area around a point, so
a trimmed region that solid curves divide is named by a point in each part. A part that a
smaller picked region covers is left to that region, but what lies in its holes isn't covered.
Lofts and sweeps take the parts as one section. A helix takes one area only and is refused
then. One point stays for a region when a curve of the sketch that can reach it cannot be
followed, when the region holds too much to compare (some 50 to 100 round holes), or when a
part is too narrow to hold a point. Each selected boundary must still match exactly one
SolidCraft region; unavailable or ambiguous boundaries remain history blockers.

Resolved `to_plane` extrude ends map before any body-building feature when the terminating
plane is parallel to the sketch. The plane origin becomes a fixed SolidCraft To Object point;
a construction plane or body face need not exist there. After earlier geometry, a `to_plane`
end on a face's surface maps as a pick of that face; other plane ends (a construction plane
or point) map as a blind distance from the extrude's start to the plane, on SolidCraft 0.46
or newer, on either side of a two-sided extrude whose other side is blind. Older targets keep
the stored geometry and name the release. An end at a vertex of another component is placed by the
position cadmpeg resolves in the coordinates of the extrude. Tilted plane ends and other native,
generated, or historical vertex selections are not supported yet. An end at a point with an offset is
refused, because the file doesn't say on which side of the point the extrude ends. Symmetric To Object ends
remain unsupported. A two-sided extrude whose end against the sketch normal reaches a face or
plane, with a blind other side, runs against the normal to that end with the blind side as its
second distance. On SolidCraft 0.52 and newer targets, two-sided extrudes with two non-blind ends, or through all against the normal,
use two one-sided features from the same profile, keeping each side’s draft. New-body
extrudes join the second side to the first body; joins and cuts apply both sides.
The report counts one source feature. Intersections remain unsupported because successive
intersections cannot preserve the union of the two sweeps.

Planar historical face selections also search intervals between trim-loop crossings when
corner-triangle picks all land in holes. Each new point must lie in the material region,
clear of every loop and the error from sampling circular boundaries. This retains offsets
on perforated frames without selecting a hole. Moves along the normal are offsets, which
SolidCraft 0.43 already supports. Other translations, and rotations, need its Transform Face
feature, so they convert for SolidCraft 0.52 or newer and stay refused for older targets.

One Move Face step that translates several connected flat faces, such as the walls of a boss with
a pocket in it, converts to one Transform Face for each face whose plane changes, on SolidCraft 0.69
or newer. Faces that only slide in their own plane follow their neighbors. The faces move in an
order in which none runs into another part of the body. The step stays refused without such an
order, with a curved face among them, or on a body no earlier step names. It also stays refused
when that body has a sphere, torus, or freeform face, or an elliptical or freeform edge, anywhere,
since Dutchman can't tell how far those reach (see docs/history.md).

An extrude whose profile is a face of the model as it was earlier in the timeline
(`historical_faces`, "extrude this face") is rebuilt from that face's boundary. CADIR carries no
surface for such a face, but it keeps the ends, midpoint, and tangent of every edge around a
selected face in the feature's own input topology. Dutchman reads those edges as straight lines,
circular arcs and full circles in one plane, chains them into closed loops (a loop inside a loop is
a hole) and writes a sketch of them on that plane, ahead of the extrude, taking every profile. The
extrude runs along the face's outward normal, which only the body knows: after SolidCraft has
replayed the history before the extrude, Dutchman finds the face among the rebuilt faces (same
plane, same area, every boundary edge on it and named for it; SolidCraft reports a curved edge from
its mesh, so an arc counts as found when the pieces it reports, a single chord for a small rounded
corner, span the arc's whole turn about its center) and mirrors the sketch if it was written on the
inner side; fillets and chamfers after a mirrored sketch are then proven on a fresh replay that has
the extrude on its outward side. An extrude that starts at a plane parallel to the face starts on
that plane whichever side the sketch was first written on: its start offset is restated along the
outward normal. When two bodies that touch both have the face, as the halves of a split do, it is
the one on the body the source has it on. A face it still cannot find exactly once, an edge that is
not a line or circular arc, a boundary that does not close or is not flat, an input topology
without edge geometry for the face, a direction of its own, unresolved object ends or starts, and
an extrude that re-applies to a base body cadmpeg gives only as the design ends (where the face's
outward side is not the one it had) leave the extrude unmapped with the reason. Faces that share an
edge are refused. Without a SolidCraft CLI to replay the history, the extrude waits for one like a
blend does.

An extrude profile can also be picked by a rule, such as a group of faces. Dutchman takes the faces
cadmpeg says the rule came to. Where cadmpeg notes that it inferred or assumed them, the shapes
stored around the extrude have to confirm them, or the extrude isn't mapped. A rule that removes
picks or extends past them isn't read yet.

On SolidCraft 0.69 and newer, face profiles can end at a resolved face or parallel work plane
and start from a resolved face. A start at a parallel plane is a start offset, on every target.
Object travel and plane start offsets stay in world space when replay mirrors the profile
sketch. An object end after a starting face with an offset, object ends that need the two sides
written as two features, and body targets with multiple candidate faces remain unsupported.

### Faces stated only by their planes

Some designs store no evaluation for any step, so a picked face has no input state to be looked
up in: the pick states only the plane the face lies on. For these designs Dutchman finds the face
on the body SolidCraft rebuilds just before the step. Exactly one rebuilt flat face must lie on
the plane, within the same position and angle limits as other face checks. When the pick also
states curves around the face or its outward side, the face must have them. A plane's own normal is
not taken as the outward side, as it belongs to the surface.

This keeps Offset Face, Delete Face, Move Face, and Shell editable, and extrudes whose profile is
one flat body face: the profile is that whole face with its holes, and the extrude runs along its
outward side. The target must be SolidCraft 0.69 or newer. The step stops, with the reason, when no rebuilt face lies on the plane, when more
faces do than there are picks that state them, when the face looks the other way or has another
boundary, when there are more picks of the same faces than faces, or when the faces of one step belong to several bodies. The nearest or largest face is
never chosen instead. Offset Face, Move Face, and Shell name the body the face was found on. Delete
Face cannot name one yet, so it stops when faces of several bodies share the plane.

A face that SolidCraft rebuilds flat but does not report as a plane also stops the step, rather
than being left out of the count.

The plane alone does not say which part of it the source meant. If SolidCraft rebuilt one face where
the source had two on the same plane, or the source's face is missing and another lies on its plane,
the step takes that face. The comparison of the finished shape with the source is what catches this.

Not supported yet for these designs: picks that state only a curved surface, a Shell that also
names its bodies, an extrude of several faces, an extrude of a face that starts at a plane or has
two sides with an end that is not a set distance, an extrude of a face to or from an object, and a Draft, which needs the outward side of its
neutral face from a stored state. A design that stores states keeps using them: a pick they do not
resolve is still refused. The finished shape is compared with the source as for any other history.

### Cylinder and cone history

A Fusion cylinder or cone without a sweep angle is a full one and stays an editable feature.
When some of its values could not be read, the angle is unknown, so the step stops with that reason.

### Draft history

A Fusion fixed-plane Draft keeps editable history when its drafted faces and its one neutral
face are faces of the draft's own input topology, and that topology states which side of the
neutral face is outside. SolidCraft drafts the same faces by the same angle about the neutral
plane. The faces narrow along the pull, which is the neutral face's outward normal, or its
reverse when the draft is flipped. cadmpeg's flag already accounts for a negative angle, so the
angle's size is written. This was checked against Fusion's own results for flipped, unflipped,
negative and slanted drafts. A neutral plane given as more than one face or as anything other
than a face of the input, and an angle of 0 or of 90 degrees or more, are refused with that
reason, and the original geometry is kept. A pattern or mirror that repeats a draft stops
the history there for now. Drafts need SolidCraft 0.46.1 or newer; older
targets keep the original geometry with a named version reason.

### Split Body history

Fusion Split Body keeps editable history when its tool is one whole construction or origin
plane, of the Split's own component or
[taken over from another](#planes-and-sketches-of-other-components). "Extend Splitting Tool" is
ignored there: a plane has no end, so Fusion splits alike with it on and off. The piece that
keeps the body's name in the source keeps it in SolidCraft too. A target body that the source names only by a surface of one of
its faces is that face's body in the input state. Input faces whose boundaries prove they lie on one plane split
too: their plane extends through the target body. With "Extend Splitting Tool"
off, SolidCraft has to confirm the history unless two stored pieces with flat sides show that
the faces reach across the body. With the setting on, a Split Body by flat
faces on one plane splits by that whole plane, as Fusion's extended faces do, however many pieces
it leaves. With the setting on, a curved face, faces on several planes, a surface body, or a sketch
as the tool stops the Split with a named reason, and the final shape is kept. A split by a surface
body or a sketch, a trim, or a split whose kept pieces the source doesn't state is not supported
yet. Curved or noncoplanar tools, incomplete input selections, and
final-body face selections receive specific refusal reasons; conversion keeps the original
geometry.
A body kept only earlier in the timeline is imported from the source's history body before
the Split. When a Base Feature already imported that same body, or the history already names the
body that earlier state belongs to, the Split reuses it. The body check after a Split compares the
source's bodies with the result of the Split itself, not with the import placed ahead of it.
Each piece is told apart by which side of the plane its vertices lie on, and the plane is written
facing the piece that the source treats as the split body: the one with its id, or else its name.
Where several pieces lie on one side, SolidCraft's replay has to show each of them when a later step
picks one. The plane is turned to face the split body then too, when that shows it in front. A piece whose body
has a placement of its own is placed by it first, so a piece of a moved body is named too.
A Split Body that cuts several bodies by one plane and keeps every piece is written as one split for
each body, named after the source's (`Split1 (body 1)`, …, and `Split1` for the last). The shapes stored
before and after it have to show two pieces of each body, one on each side of the plane, and earlier
steps must have built each body; otherwise it stops with a named reason. This needs SolidCraft 0.69 or
newer.
A Split Body by a plane needs only the list of bodies right before it, so it also works when that
model is too large to read face by face. A Split Face whose tool is picked as a body by Fusion's own
record is left out with its reason, and the features after it can keep their history.
The new Split history body imports and input-face tools need SolidCraft 0.40 or newer.
Existing Base Feature imports retain their version support.
Older targets keep the original geometry with a named version reason; existing datum-plane splits remain available. Targeting an installed 0.25–0.39 release also shows the usual older-version notice.

A Split that states a setting with an unknown meaning stops with a reason that names the setting.

The mapper uses only cadmpeg's resolved plane, input face boundaries, and nested
`history_bodies` (`produced_by` / `consumed_by`). It does not infer a splitting plane
from final result bodies when the tool is native. Component slices carry history bodies
with their producing or consuming feature, without mixing their topology into final geometry.
They carry the stored states of their own timeline (`design.evaluations`) the same way, though
no other row points at them, so a component's features can still pick a face, edge, or body of an
earlier step. Each state is restated over the bodies the component's steps change, read, or end
with; the other components' geometry stays out of it.
The current Fusion reader pin emits produced snapshots but does not populate `consumed_by`.
A native target without a consumed body association remains a reported loss; consumed-body
preservation and mapping are covered by synthetic tests against the current neutral model API.


## Appearances

Body and face appearance bindings follow the component definition's own BREP ids into its
written geometry, including imported and stored solids. Every placement inherits that
geometry's looks. Complete xref and instance identities are kept distinct through the shared
component index. Saved wire edges beside a solid do not consume its imported body name or
discard its appearance. When STEP omits an unwritable sibling body, Dutchman checks each
body separately, for groups of up to 32 bodies, before keeping the remaining body names
and colors. These solids keep their existing STEP import names, including numbered
siblings; matching their colors does not rename them or change other components' names.
A body binding supplies
the body color, and face bindings override it per face.
When a body has no body binding and all its faces have the same resolved appearance,
Dutchman writes one body color, which SolidCraft shows in its body appearance controls.
Mixed appearances remain face looks, selected by interior points in the component's
coordinates. Resolved analytic and NURBS faces use bounded trim-curve sampling in surface
coordinates, with spatial edge evaluation when parameter-space curves are unavailable.
Planes, cylinders, and cones also have analytic picks when a trim chart is unavailable.
A projected trim must stay within
0.002 mm of its support, and its pick must clear the sampled boundary by eight times that
deviation. Cylindrical and conical trim charts account for periodic seams and holes;
narrow torus bands also check their trim orientation and retry across the minor-angle seam.
Sampling preserves exact knot endpoints. Spherical corners bounded by three minor
great-circle arcs use an oriented interior pick across the pole. Disconnected charts and
carriers that cannot be evaluated retain a Dropped note.
Resolved trim charts take precedence over vertex-only picks, so a cylindrical face keeps
its own long arc and a planar appearance cannot pick through a hole in its outer boundary.
Imported body names are made unique across the design so an unpainted namesake in another
component cannot receive a painted body's appearance.
When a partial or unverified editable history is hidden beside the final shape, the
visible final-shape Import receives its own names and colors. Names remain distinct
from those of the editable copy.
When a partial history is kept hidden, appearance losses refer to the visible final
shape rather than to final bodies absent from that partial copy.
A hidden editable-history copy builds no body of its own: its body-building features are
written suppressed and only its sketches stay live. The visible final-shape Import is the
part, so a STEP export, a render, a body count, or a mass measure of the design sees each
part once. To edit the history, unsuppress its features in the timeline and suppress or
hide the final-shape Import while you work. The conversion check in
`scripts/written-design-compare.py` fails when any hidden editable-history copy holds a
body, and names the part it would duplicate.
The look keeps the resolved color, opacity, and appearance name; it does not infer a
physical material from a visual preset.

A binding whose target or appearance cannot be resolved is reported as Dropped under
`appearance`. An unplaced binding identifies its body or face target and distinguishes a
target absent from the decoded model from existing geometry that is not placed. Missing
decoded targets need a cadmpeg decoding fix; Dutchman does not guess another instance by
matching an id suffix. Bindings to consumed or removed Fusion geometry are reported
separately when that geometry is filtered out. Faces without a resolved interior point
cannot receive SolidCraft's point-selected face looks yet; their bindings are also reported
as Dropped. A decoded body without geometry that STEP can write retains a separate note;
its writable siblings can still receive their colors.
Uniformly painted curved bodies can still use a body color. Conflicting assignments to
one target are left out and reported. Textures and shader properties are not mapped by this
look mapping.

The pinned cadmpeg CADIR supports body and face appearance targets, but has no component or
occurrence appearance target kind. cadmpeg must project those assignments onto body/face
targets, or represent them through an IR extension, before Dutchman can map them. Source
assignments absent from CADIR cannot be reconstructed; remaining gray bodies may therefore
still need additional decoding in cadmpeg.

## Assembly memory

Reference sketches are mapped from the sketch, feature, and parameter data alone, built once per
conversion: on the Voron V1.8 that takes the peak from 11.0 GB to 8.7 GB, with the same output.

## Planes and sketches of other components

A step can use a plane, axis, point, or sketch that another component or the design's root holds,
when a part is designed in the context of its assembly. Dutchman brings it into the part, moved
from its component's coordinates into the part's by where both components are placed:

- **A plane, axis, or point** comes with its position only. How it was made stays with the
  component that made it.
- **A sketch** keeps its dimensions when they use nothing but its own curves. Otherwise its curves
  come in fixed, and the report says so.

A step that states the solved position of such a plane itself, as a mirror and the start or end of
an extrude do, gets that position moved the same way. Only planes picked as construction planes are
moved: for a face or an origin plane of another component, the file doesn't say whose it is, and
the plane stays where the step states it.

A plane whose component the design doesn't state also stays, without a note in the report.

A later joint or captured position can have moved the components since. Joints count only when they
connect to one of the two components, directly or through other joints and rigid groups, or when a
side of one of them can't be read. Which joints a motion link (`f3d:MotionLink`) ties isn't read, so
in a design with one, every later joint counts. When the position isn't certain:

- **For a plane, axis, or point that is brought in,** the history stops at the step and the report
  says why. That is when either component is placed more than once, isn't placed, is scaled or
  mirrored, or can have moved since.
- **For a plane whose solved position the step states,** the faces of the stored result decide,
  where they show it: a cap the step made on its end plane, or a mirror image of every flat and
  round face the mirror made. Otherwise the step keeps the stated position, and the report says
  that it isn't certain (`history/foreign-plane-unsure`). So it does when an extrude from its
  sketch left a cap at neither place. When the step also uses a sketch of the
  same component, the plane goes with that sketch instead, with the same note. The history stops
  only when the part or the other component is placed more than once and none of the places fits.
- **When the two components are at one place now but can have been apart,** the position is used,
  and the report says that it isn't certain. The same goes where the design shows one of them
  elsewhere than it stores it, for example after a drag whose position wasn't captured.
- **For a sketch,** see [the rules for each component's history](#components).

An extrude or revolve can take its profile, and a split its cutting lines, from a sketch of another
component. Where that sketch was when it was picked comes from one of two sources:

- The file stores where the two components were, and cadmpeg states it when they lie differently to
  each other now (`f3d:ProfilePlacement`, or `f3d:ToolPlacement` for a split).
- Otherwise the pick names the component of the sketch and that of the step. They still lie to
  each other as then, so Dutchman computes the position from where the file stores them.

The sketch goes into the part at that position, and where the design shows the components doesn't
count. The axis of a revolve is a line of a sketch in the same component, and moves with the sketch.

- The position is one in the component that the step belongs to. When that isn't the part's own, it
  counts only if the step made a face along every line and arc of the profile there (for a revolve,
  a cylinder or flat face about its axis for every line, and the first and last face of a part
  turn), and no other place that the rules for a step without such a position try fits. A split of
  another component has no such faces to show. A sketch of the part's own component stays where the
  part draws it.
- A position that isn't a plain move and turn isn't used. The sketch then goes where it would
  without one.
- A part holds each sketch once. When its steps need one sketch at different places, the first step
  whose place is known decides, and the history stops at the first other step that needs it
  elsewhere. Suppressed and rolled-back steps don't count. A step without such a position needs the
  sketch where the components are now.
- When a pick names a component but there is no usable position, the history stops at the step.

The sections and the path of a loft or a sweep can be sketches of several other components. cadmpeg
names their components only when none has moved since. Each sketch then gets its position from the
named occurrences. A loft or sweep stops when the part holds one of these sketches elsewhere, and
when a position isn't known. A loft to a point of another component isn't supported yet.

The report names a step when its sketch isn't certain to be where it was
(`history/profile-position-unusable`), and the step is kept. That is when:

- the position isn't a plain move and turn;
- the part holds the sketch elsewhere than the position puts it, also for a suppressed or
  rolled-back step. A step of another component that took the part's own sketch counts only when
  the part is placed more than once;
- the file doesn't show that the position is one in the step's own component, and no faces prove it;
- there is no position and the pick names no component, but the design shows the two components
  elsewhere to each other than it stores them;
- the design isn't split into its components, and there is a position.

An extrude can also start or end at a face of another component. cadmpeg names the occurrence that
holds the face and states its surface in that component's own coordinates. A flat face then moves
into the part as a plane, so the step no longer follows the other component:

- Where the file states how the two components lay when the face was picked, that position counts
  (`f3d:StartFacePlacement`, `f3d:Side1TargetPlacement`, `f3d:Side2TargetPlacement`, only stated
  where it differs from the current one).
- Otherwise the stored positions count, of the very occurrence the pick names, even where the
  design shows it elsewhere. When cadmpeg couldn't confirm them, knows the face by its name alone,
  or couldn't show that the stated position is relative to the step's component, the report names
  the step (`history/foreign-plane-unsure`), unless the step left a cap there.
- The history stops at the step when neither gives a position, when the face isn't flat, or when two
  ends state positions and nothing says which is which. An offset from such a start face isn't
  supported yet.
- A step of another component than the part's stops as well, unless the file states the position
  for the one face it ends at, and the stored faces show that the step's own sketch lies in the
  part's coordinates.

cadmpeg can also state such a position, or say that it couldn't confirm one, for a face without
naming its component: it then lies in another copy of the step's own component. The history stops
at such a step.

## Sketch text

Fusion sketch text maps to SolidCraft sketch text, and SolidCraft sets the letters. The words,
font, bold, baseline start, angle, height, and the horizontal (left, center, right) and vertical
(top, middle, bottom) alignment are kept. Width scaling, a medium weight, and top or bottom
anchoring (which can sit differently in SolidCraft's font box) are reported as degraded notes.
A text with no stored placement, or one laid out along a curve, is left out of its sketch
with a degraded note, and the rest of the sketch maps. For fonts whose capital height is not
known, the font's nominal height is used with a degraded note, and a step that takes those
letters is refused. See [Feature by feature](history.md#feature-by-feature) for the steps that
can take letters.

Where a design's own history doesn't state the place of a text, the text is left out of its
sketch with a degraded note that names what is missing, and the other curves stay. A step that
takes the letters is not converted. An extrude of a region picked beside the text still is.

A sketch of text alone that a step takes as a whole maps to SolidCraft sketch text, and the step
takes the letters with their counters as holes. This needs the text's font, height, and anchor
point. A font named by its file, such as `OpenSans-Bold.ttf`, is written as its family and style;
a computer without that font sets the letters in SolidCraft's built-in font.

## Sketches without a timeline row

Fusion keeps some sketches with no Sketch step in the timeline; cadmpeg then lists the sketch
alone. A feature whose profile uses such a sketch gets it written just before itself, so the
feature finds it; any other such sketch is kept for reference after the timeline, as before.

Some designs, such as Fusion Electronics board models, hold many such sketches. cadmpeg can
give their owners as a group at the start of the timeline; Dutchman then writes those sketches
first in the history, before every timeline feature. A group that holds anything other than
sketches is not projected yet, and the design keeps its final geometry with a named reason.

## Sketches on construction planes

Most Fusion sketches start at the model origin projected onto their plane, and some start at a point
of their own. When the decoder states which, the sketch is written there. When it doesn't, and the
sketch lies exactly on the anchor point of a construction plane, the stored bodies can show it: if
the faces that an extrude or revolve of the sketch made lie along its curves at the point the file
stores, and no step of the sketch has its sides at the projected origin, the sketch starts at that
point. The step has to start on the sketch's plane, with a face there, or at a face, and to have no
taper, profile offset, or thin wall. Without such a step, the sketch is written at the projected
origin instead, and the report says to check it. A sketch that is stated to start at the anchor
point stays there, but when the faces its steps made lie only at the projected origin, the report
says to check it. The stored bodies are not read for this in models of more than 20,000 faces, or
when more than 256 steps would have to be compared. A sketch moved in Fusion keeps its own origin.
This rule is for Fusion only: a sketch of any other source keeps the origin that the source states.

## A design whose timeline did not decode

A design that carries no feature history converts as an import, and the report says "the design
carries no feature history". When the file does hold a timeline but cadmpeg could not decode it (for
example a sheet-metal settings record it could not read), the report says so instead: the feature
timeline is in the file, but cadmpeg could not decode it, followed by what it could not read.

One parameter whose expression fails cadmpeg's checks does not cost the design its history. The
parameter keeps its stored value without the expression, and the Degraded loss
`history/parameter-expression-kept-as-value` names it. If a component's history cannot be separated
from the design, its geometry is written alone, and the Degraded loss
`history/component-slice-refused` names the component and the reason.

## Trimmed and unresolved profile regions

Profile fragments with stated ends use those ends to trim their analytic carrier,
including across a closed curve's seam. Dutchman checks that both ends lie on the
carrier and preserves a stated traversal direction. Without ends, the sketch
arrangement must still prove the fragment numbering. Coincident ends remain
unsupported because they do not distinguish an empty span from a complete turn.

A line that stops beside another line or an arc is stated with its own end, while the piece it
cuts off ends on its own curve, less than 0.000009 mm away. Where a line runs
into an arc without a corner, rounding can put the line's cut as far from the arc's end. When
an outline of such pieces doesn't close exactly, Dutchman joins two ends up to 0.000009 mm
apart, but only when no other end of the outline lies within 0.00002 mm of either, and only
when the closed outline is wider than the gaps. An end that stops this close beside a curve
also divides it when the source counts the piece. The curves are not moved: SolidCraft joins
curves this close itself. An outline that closes exactly is read as before, and one with a
wider gap, a second end nearby, or a spline is still refused with "fragment boundary is not
uniquely closed". When the pieces have no stated ends and the count still doesn't fit, the
refusal says "the source divides this curve at". Picks that run along each other are
divided where they do, and keep their "coincident" refusal when that doesn't close the outline.
Only when they run past each other by no more than 0.000009 mm at their ends are those ends
joined like the two sides of a gap. The same reading applies to outlines of curve pieces from
every format; the distances were measured on Fusion designs only.

A hole that touches the region's outline in a point, such as a circle tangent to a side of its
plate or a rectangle that meets a notch corner to corner, is stated by Fusion as part of the outer
boundary. Dutchman reads the outline and its holes from it when the exact lines, arcs, and circles
prove that they touch only there. A circle or ellipse that touches the outline can be stated in
pieces or as one use of the whole curve; both give the same region. Two areas that are joined only
in a point, and a hole that cuts the region in two by touching it twice, are refused.

Splines take part in this too. Dutchman computes where a spline crosses the lines, circles,
arcs, ellipses, and other splines of the sketch, and numbers the pieces of a spline along its
parameter. Fusion can state the same crossing up to about 0.00001 mm apart for the two curves
that meet there; when exactly one computed point lies within 0.0001 mm of a stated end, the
piece ends at that point. A curve that ends on another one meets it there, also when it runs
in smoothly. A spline that only touches another curve between their ends, or runs along it, has
no decided meeting point: pieces without stated ends are then refused with "the point where
they meet is not decided". Splines with zero or negative weights, and profiles with several
separate loops of which one has a spline, are not supported yet. A sketch curve that can't be
read stops a profile only when the profile uses it or has a piece without stated ends.

A through-all hole can use the proven cap of an earlier extrusion whose explicit profile
region takes its single sketch loop. The complete cap boundary must still match; a
face present only in the final shape does not prove an entry face for the hole.

One stored sketch loop does not prove a native profile selection when other solid
curves remain, including curves needed by a later trimmed cut. Dutchman requires
source-confirmed inference in that case; otherwise it preserves the final shape
and reference sketches instead of rebuilding extra regions. A later fillet may
therefore be reported behind the earlier unresolved profile.


Trimmed regions select a point strictly inside their stored boundary, for revolves and other
profile consumers. Parameter intervals and traversal directions distinguish regions that share
whole curves, including the two halves of a circle split by a diameter. Boundaries must close
unambiguously; a missing interior point blocks the feature with a named reason. Angular carriers
whose stored chart differs from the solved sketch still require consistent directed closure.

Narrow regions use a finer search only when the existing point search cannot select them.
It samples curves more closely, scans between boundary crossings in both directions, and
scales the preferred clearance to the room inside the region, capped at 0.001 mm. The point
must still pass the even-odd boundary test inside that region and outside its holes and
smaller selected regions, with clearance greater than the sampled curves' sagitta and
measured endpoint gaps, plus displacement from merging defining sketch points. Regions
narrower than that combined bound are refused. Successful existing point selections keep
their exact coordinates.
Legacy angular readings that agree only within the existing 0.001 mm tolerance retain
that uncertainty in the clearance proof; narrow regions cannot settle an ambiguous chart.

When a native profile selection cannot resolve to a region, Dutchman tries its selected neutral
curve identities, when available, and then its carrier sketch. Each candidate runs the normal
feature mapping and is kept only when the existing source body comparison confirms its replay.
At the last body-building feature, the complete rebuilt shape must match the original. Earlier
features need usable stored source bodies at that same state. Unknown or failed checks block the
feature. Every accepted inference adds `history/profile-region-inferred`; the original geometry
remains available as before.

A solid, blind, undrafted new-body extrude can also confirm a straight-sided region
without a SolidCraft replay: its boundary must match the unique outward stored end cap,
including vertex positions within the cap-plane tolerance. It must be the sole body builder,
or its own final body must be provably untouched by every later operation. Body identity
or equal area alone is insufficient. Curved or disconnected boundaries, transformed bodies,
holes in the cap, multiple matching candidates, and missing end caps keep the existing replay
requirement. Unknown later effects and implicit Boolean targets cannot establish that a body
survives unchanged. Selections that choose a point in a divided sketch region still need
replay to establish their emitted boundary. Component slices retain each selected scope's evaluation
caches, including their predecessor states, so stored results remain available to the shared
state resolver.

When neither candidate is confirmed, measured inference takes over. The regions of the carrier
sketch come from its loops, each loop with the loops directly inside it as holes (a ring and the
disc inside it are two regions); a selection of one native pick tries each region, a selection of
two tries each pair (under even-odd nesting a union is the loops in an odd number of them). A
choice that takes every loop is measured like the others. When
other curves divide those loops (a line across a circle, a loop cadmpeg does not list), the
regions SolidCraft finds in the written sketch (`sketch.inspect`) have no proven selectors yet.
Their area centroids may lie outside their own regions; an annulus and its inner disc can share
one. Dutchman refuses this fallback rather than omit a candidate and claim a unique match.
Source-loop candidates retain their explicit boundaries, and deduplication uses those loop
identities. When the loops bound one region and a native pick is read as that region, the extrude
gets its own copy of the sketch with the curves crossing the loops made construction, so
SolidCraft finds that one region, while the shared sketch keeps them for other features.
A profile that picks the same region twice is written with that region once. SolidCraft takes at
most 128 regions in one profile, and a region with more holes than that is refused too: such a
feature stops with a reason naming the limit instead of writing a design SolidCraft can't open.
At most 24 candidates and one 120 s budget per feature, covering region discovery,
including `sketch.inspect`, mapping, source, replay, and surface evaluations; late results are
refused.
Each candidate is mapped normally and replayed in
SolidCraft against the original final shape: body count, box, volume, and area within the check's
tolerances, both face counts, and the largest distance between the two surfaces from
`inspect.compare` with the source loaded beside the replay, within the box allowance of 0.01 mm
or 2e-4 of the body's diagonal. When a later feature builds geometry, the same comparison uses
the body the source stores right after this feature instead of the final shape. That needs
exactly one body that this feature made or changed, in exactly one current stored state. When the
state is missing, stored twice, or belongs to another feature, the feature stays blocked; the
final body is never used in its place, and a stored body center alone never proves a new
region. Exactly one match is kept, with
`history/profile-region-measured`. Of several, the one alone with the source solid's face count is
kept; otherwise it is a tie and the feature stays blocked, as it does when none matches or any
candidate cannot be measured; the reason then says how many candidates remain. New final-shape inferences require a one-body part and a successful
surface comparison with both face counts. Every source and replayed body must also have
finite volume, area, complete bounds, and derived placement; unavailable comparisons or missing
measurements keep the refusal. The earlier two-reading comparison stays permissive, except that
when the source stores only a body's center after the feature, both readings are tried and two
that share that center keep the feature blocked. A final shape that later differs from the source cuts the timeline
before the first measured feature, so it never keeps fewer features than without measuring.

The same applies to the last fillet or chamfer of a history when its input edges cannot be proven
on the rebuilt body (a midpoint off every edge, or an edge with other ends or length). For each
source edge the candidates are the up to three nearest rebuilt edges of its kind (straight or
curved) within 2 mm of its midpoint; every combination using distinct edges, up to 24, is written
and the complete replay compared with the original final shape. Blends before the last stay
refused: the bodies the source stores after them barely move with a fillet, so they cannot tell
candidate edges apart.

## Profiles and axes picked by part

A Fusion extrude or revolve can pick a part of a sketch without the file saying which region.
Dutchman rebuilds it only when the sketch holds exactly one closed region: one closed curve, or
one loop of lines and arcs that doesn't cross itself, with no other curves apart from
construction ones. In any other sketch, an extrude needs proof of the regions it used.

Dutchman looks for that proof in the bodies Fusion stores right before and right after the
extrude. Just past the profile plane, a cut leaves no material over the regions it used, and a
join or new body adds material there. Dutchman uses the regions only when exactly one choice of
the sketch's closed regions matches, every new edge in that plane follows a sketch curve, and
any point stated with the pick lies in a chosen region. The report then has
`design-history/profile-region-from-body` for that extrude.

The extrude is named as not rebuilt when no choice matches, or when several do; the message
then gives their number. It is also not rebuilt when the sketch has an ellipse or spline, or
the extrude is symmetric, runs to both sides, or starts at a face. Revolves don't use stored
bodies for this.

When the stored bodies give no answer at all, and the file records one or two such picks by
name or by point, the SolidCraft conversion tries the sketch's possible regions and compares
each rebuilt result with the source body. The extrude stays editable only when exactly one
matches, and the report says the region was inferred. Without SolidCraft, or without a stored
shape to compare with, it is not rebuilt.

A revolve's axis can name a line of its profile sketch or of another sketch. Dutchman keeps that
link when all the named curves are in one sketch and lie on the axis the file states. Picks in
several sketches, in another component, or off the stated axis are not rebuilt, and each says
why. The axis itself must still lie in the plane of the profile.

## Coordinate orientation

Fusion 360 models in a right-handed coordinate system that defaults to Y-up in older versions
(Autodesk made Z-up default for new installations around 2019). SolidCraft uses Z-up.

By default (automatic), Dutchman stands a design up when its source states that it is Y-up,
and keeps the source coordinates when it is Z-up or when nothing states the up axis. It never
guesses. The Fusion exporter writes each design's `up_axis` (`"y"` or `"z"`, or `null` with
an `up_axis_error`) in the export folder's `manifest.json`; an export without the field, or a
design outside an export folder, has an unknown up axis. Standing up rotates the model +90°
about +X (mapping source +Y to SolidCraft +Z and +Z to -Y), for imported geometry, assemblies
and rebuilt history.

`--stand-up` always rotates, and `--keep-axes` (or `--no-stand-up`) never does, whatever the
source says. In an assembly every design shares one frame: the root design's up axis applies,
and the report names any inserted design that states another.

The report's `up_axis` object gives `found` (`y`, `z`, or `unknown`), `origin`
(`export_manifest`, `file`, or `none`), `reason` when unknown, `mode`, `applied` (`stood_up` or
`kept_axes`) and a `summary` such as "Stood up: the export says this design is Y-up" or
"Kept the file's axes: up axis unknown (...)". The same sentence is an information line under
the subject `orientation`.

## Assembly placements

**Part positions** defaults to **Smart**. For each occurrence, Smart prefers a displayed
pose bound to it by the decoder's `native.f3d.display_poses` arena. Only rows with
`binding.state: "bound"` select a pose; ambiguous and unbound rows are skipped. These
root-design world matrices are already in millimeters and bypass the current-pose guards.
Missing holder worlds are derived bottom-up as child displayed world × inverse of child
local placement, only when all available children agree within 0.001 mm and 1e-6 rotation
entries and reproduce each of them. A holder whose children conflict keeps its first
placement, even inside a holder that moves, and is reported. Admitted float32 scene rotations
are normalized before inversion; translations are unchanged.
Smart also checks every displayed holder (bound or derived): when a part below it that follows
its pose, or a part with a displayed pose that is known to lie outside, would leave the
first-placement assembly bounds grown by 10%, the holder, and everything inside it keep their
first placement. A local placement that matches the stored one within 0.001 mm and 1e-6
rotation entries is written unchanged, so components whose copies keep the same arrangement
stay shared.
An absent arena supplies no displayed poses; unbound scene matrices do not choose a
placement. Otherwise it accepts a native
current pose only when touching joints close (or there are none), the placed geometry fits
inside the assembly's first-placement bounds grown by 10%, and copies of the same inserted
design keep their relative placement. Other occurrences retain their first placement.

Bounds checks use conservative geometry envelopes. Unsupported or missing bounds keep the
first placement, as do unsupported touching joints and ambiguous pose carriers. Rejections
are deterministic. Joints then work from the selected placements as before.

The report names the parts whose position nothing confirms. A part whose placement could not be
read sits at its design's origin, and the sentence always shown on the result card says so,
naming the first few, with all of them in a warning below. A part with only a
stored pose and no joint, or with a later pose that was not used, is named in a note, because
those positions are usually right: when one looks misplaced, it's the place to look. The full list is
`part_positions.assumed` in the [JSON report](json.md).

An occurrence with no displayed pose uses its own stored transform. A component with neither
is left out, with what it holds, and the report says that the design states no placement for
it. **As first placed** reads no displayed poses, so it needs the stored transform.

**As Fusion last showed them** prefers the displayed-pose source, then uses current poses
where available without Smart's checks, and first placements otherwise. Until displayed
poses are bound by the decoder, this option relies on current poses, which can be stale.
**As first placed** ignores later poses throughout. Native current-pose matrices use centimeters and are
converted to millimeters. A pose in an inserted design is composed with that document's
insertion. Definition-local operation poses are not used as world poses. First placements retain
the decoder's existing path and component-operation placements; native current-pose records
remain a separate selectable source.

Select with CLI `--part-positions smart|last-shown|first-placed`, desktop **Advanced →
Part positions**, or MCP `part_positions`. The desktop remembers the choice. To restore
the old placement choice, use `--part-positions first-placed`; `--stored-placements` remains
an alias. Reports include an Info summary of the rule counts, `choices.part_positions`,
and `part_positions` counts and fallback reasons. Counts describe source occurrences,
including assembly holders, rather than additional history representations in the output.

## Components

At this pin, each product definition lists its children once. Dutchman expands
those children for every insertion and applies nested placement, visibility and
suppression overrides along that insertion path. File definitions that also stand
for a root component retain the document container in the written component tree.

Exact placement compatibility remains blocked for archives whose joint operands
lose an insertion path during cadmpeg's shared-occurrence rewrite. The product
placements survive, but the joint can no longer select one copy. This is an
upstream limitation, not a reason to substitute a guessed placement; see
[the product API notes](cadir-v11.md#definition-owned-product-structure).

Assemblies with multiple top-level designs group each design's features into a uniquely
named timeline folder, including the root design's own features when present, while keeping
feature order and leaving joints outside folders; a single part or one top-level design
gets no folders.
Features of one design separated by another design's features use numbered folders to
preserve timeline order.

A Fusion design can define components and place them, several times over (a copy and paste
of a component places it twice). cadmpeg gives each placement as a local occurrence with its
transform, and each component as a product definition.

- **When a component lists its bodies,** Dutchman writes the design as SolidCraft components:
  one per component, holding only that component's bodies as an import, one occurrence per
  placement, and the design's own loose bodies as one more component at the origin. This works
  for any format whose CADIR says which bodies a component owns.
- **Each component keeps its own history:** all features and parameters cadmpeg identifies as
  belonging to its definition, including features with no output-body links, plus the features
  that make its bodies and the sketches it owns with their building features. Referenced
  features come along, but timeline predecessors alone do not. A feature explicitly owned by
  another component stays out; without ownership, the existing body and sketch links still
  select history. A sketch another component builds that a feature of this one uses (designed
  in the context of the assembly) is the exception: when each of the two components has a single
  instance, its sketch feature comes in as this component's, with the sketch's plane moved into
  this component's coordinates. A component placed more than once also takes the sketch when
  exactly one of its instances puts the selected profile on the part. If none or several do,
  the history stops at the feature that uses it.
  A step owned by a component without bodies goes to the part whose body it changed when the
  stored result shows where the step was made: a fillet, chamfer, shell, face offset, or face
  removal works on the body's own faces, an extrude must have a face on its sketch plane and
  side faces along its profile, and a revolve must have a cylinder and a flat face about its
  axis where its profile has them. The part's component can have been moved since. The result of
  the last step of a timeline is the current geometry, when the source states that its current
  state stands after that step. When the result shows no place, or more than one, the history
  stops at the step.
  Root-owned history goes to the design's loose-body component when it exists.
  Each sketch is written under the part that owns it, once per part however often it is
  placed, and a sketch owned by a component that holds no bodies goes under that component;
  only sketches with no owner, or whose owner component is not written, stay in the assembly
  root (counted in the report).
  A sketch the part's history builds nothing on, or that the source hides, starts hidden.
  The component's history is then mapped and checked like a single part's; when it does not
  map, the component keeps its bodies as an import and the report names its first blocker.
  Steps of a design inserted more than once go to the part whose body they change when every
  insertion holds that part at the same place inside the design. Where the insertions differ, the
  steps are in no part.
  A step can have shaped a body that the finished design no longer has. When the stored states show
  that the body is gone at the end and no other step used it, the report lists the step as not
  needed ("its body was removed later"), and it doesn't stop the history. When a step of a part
  used the body up as a tool, the steps that made the tool go into that part with it if their
  component is at the same place. Otherwise the step stays refused, and the report names the step
  that uses its body. A step also stays refused when its body is still in the design but no part
  owns it, or when the stored states don't show what became of the body.
- **When it does not,** the design converts as stored and the report says so (Degraded,
  `components`): the geometry is written once, so a placement whose geometry the file does
  not store separately is not shown.
- **Instances that hold different layouts** are written as one definition per layout. When
  two instances of a component hold different components, or the same ones at different local
  placements (compared deepest first, within 1e-7 of each cell, so a difference anywhere below
  makes every component above it differ), the component becomes `<component>` for the first
  layout met and `<component> (2)`, `<component> (3)` for the others, in order of first
  appearance; every instance sits at its resolved pose, and instances with the same layout
  share one definition. The report notes how many components were written as how many
  definitions. A component's own bodies are the same in every layout, but each definition
  carries its own copy of them (the geometry and its STEP data are written once per
  definition). Mirrored placements combine with this: a mirrored instance of a layout uses
  that layout's `(mirrored)` copy.
- **Mirrored placements** use a shared component named `<component> (mirrored)` with
  reflected geometry and outward-facing solids. Ordinary copies retain the original
  component and its history. Nested reflections compose, including pairs that cancel.
  Mirrored definitions keep imported geometry only; the report notes any history left out.
  Joints touching a mirrored component are left out with a note and the placed pose retained.
  Tiny numeric drift in placements is corrected. Non-finite, scaled, or sheared placements
  beyond tolerance are left out with a Dropped note naming the occurrence index and kind.
- **Components inside components** become sub-assemblies: a component that holds others
  becomes a SolidCraft component with them beneath it, placed by occurrences inside it, and its
  own bodies as one more component at its origin. cadmpeg places the components a design's root
  component contains inside one occurrence of that root component, so such a design converts
  as the root component with its components beneath it. A component placed several times that
  holds different components in different instances is written once per layout (above); when
  a placement is inside an occurrence the design does not place, the design converts as stored
  and the report says why.
- **Hidden components and bodies** stay hidden: a placement whose occurrence the design hides,
  or whose part holds only bodies the design hides (a design's own body hidden beside its
  components, say), is written as a SolidCraft occurrence hidden in every placement of what
  holds it. Its geometry is still converted and can be shown again in SolidCraft. In a part with
  shown and hidden bodies, the hidden ones are written marked hidden: SolidCraft 0.42 and newer
  open them hidden, older releases show the part whole.
- **Suppressed components** (an occurrence the source itself marks suppressed, as in Inventor
  and Solid Edge assemblies) are placed hidden at their position, the same way; they stay in
  the design and its part list, and an Info `suppressed components` note names them. A
  component a Fusion insertion does not hold (the suppression Fusion uses to select a stored
  layout) is left out as before.
- **Joints** between components become SolidCraft joints: fixed ones rigid (their offset kept),
  revolute ones turning about the connector's z axis with their limits, slider ones along it.
  A joint that is suppressed in the file is written suppressed. It moves no part, and no
  part is grounded because of it.
  A joint's rest position isn't carried over. A joint whose limits can't be read is written
  without them. The report says both. A joint whose position an expression sets is written
  without the expression, so it can move.
  Each connector frame is in its own part. Offsets apply to the second connector:
  `C0 = C1 * T(offset) * Rz(angle) * F`, where `C0` and `C1` are the stored connector
  world frames. `F` is a half turn about x for `opposed` frame sense (also the default),
  or identity for `aligned`. Fixed offsets translate in the second connector's axes before
  turning about its z axis; a revolute's angular offset turns that same connector.
  Dutchman folds these offsets into SolidCraft's second snap, so placement and the written
  joint use the same relation. Slider translation offsets also apply to the second snap;
  their distance is expressed along the first snap's z, with its sign reversed for aligned
  frames. With no offsets, opposed frames meet face to face: the same origin and opposite
  z axes; aligned frames meet with their axes pointing the same way. Fusion can store a joined
  part where it was before its joints were solved, so Dutchman places joined parts where their
  joints put them: from the design's own root, each joint places the part at its other end; a
  joint neither of whose parts is placed yet normally moves its first part to its second,
  as Fusion moves the first part picked for a joint. When starting a group of joints that
  reaches nothing placed, a non-identity stored world pose takes precedence over an identity
  pose on the other side; otherwise the outermost occurrence stays put. Joints that already
  close at the stored poses hold their parts in their common component before any open joint
  moves a part. That component can still travel with an outer joint.
  A joint to a part inside an identity-placed component carries the component when child
  poses describe its relative layout, or all its children belong to the joined group, and
  the joints reaching into it agree on its place. An unrelated internal joint is insufficient. If that outer component is only an organizer,
  Dutchman tries the deepest smaller holder whose children are connected, then the named part.
  A body's identity placement at a holder's origin can also identify the holder as the moving
  assembly, including a holder with a non-identity placement, provided every outside joint
  reaches it through that same body. A joint that names the holder itself prevents this
  promotion. Children independently reached by other joints stay with their own placements.
  Internal joints solve first, so the outer joint uses the inner part's
  solved connector position. A file pose, grounding joint, or earlier joint holds that component in
  place instead; a conflicting outer joint is suppressed. Of a joint between a component and a
  part inside it, as a rigid group holds its members to its first, the inner part moves and the
  component keeps its own placement; a component holding a part already placed by an outer
  joint is never moved to meet that part, as that would move the part too. A component a joint
  moves leaves the parts inside it that outer joints placed already where they are, and carries the
  parts the file poses inside it, whose poses are relative to it. Internal
  joints alone do not fix their holder in the assembly. A component the file stores at the pose it shows
  it in starts placed: its joints are checked there instead of moving it back to where it was
  inserted. Within an already posed component, an isolated leaf pose marker yields to a
  partner held by joints that already close; the design root alone does not override that
  child pose. Explicit holder poses and child poses already
  confirmed by a solved joint stay protected. A joint from the design root to a child with
  an explicit source pose checks that child's placement directly, including when its containing
  component has no pose of its own. This also preserves a child component named by
  a contained pose inside an inserted design when that design has no current pose of its own. An inserted design's own current
  pose holds the design; its children still use their own poses or joints. A contained pose is
  matched within that design instance and its stored owner chain, so an
  unrelated component or mirrored sibling does not inherit the pose. A part two joints would
  place differently is reported, and the joint that cannot hold it is written suppressed:
  SolidCraft solves the joints when it opens a design, and the part stays where the file places
  it. Earlier internal joints are checked again after outer joints place their holders,
  so an active joint cannot move those parts again on open. A joint to the design's root component holds its occurrence to the design. Fusion joint motion converts from Dutchman 0.1.5 on (before it, every Fusion joint was
  fixed). A revolute limit on one side only is left out, and the report says so. A component
  placed more than once is held once in the SolidCraft design, so a joint between two parts
  inside one copy of it is that component's own: it is written once, through the first copy, as
  SolidCraft solves joints between repeated parts in the first placement's frame, and every copy
  follows; so is a joint between a copy and a part inside that copy. A joint from a part inside
  one copy to something outside that copy cannot hold the part alone, so it holds the whole copy
  where the part is, and the report says so; when another joint already holds that copy itself
  to the same occurrence, as a rigid group holding both does, the part's joint is left out
  instead. A part inside a design inserted into a component, which Fusion names by its key
  alone, is found inside that component. A joint whose path ends in such keys is written when the
  keys, taken together, fit exactly one placement; else the report says that the file doesn't
  hold the component, or doesn't say which placement of it is meant.
  A rigid group holds a part inside a linked design too,
  also where that design is inserted more than once: the joint goes to the copy the group names,
  and holds that whole copy as above when the other side is outside it. A member that no part
  matches, or that more than one part matches, is left out, and the report says which of the two
  it is. A component empty in its source becomes an empty
  SolidCraft component, so the joints to it are kept. 
  A joint to a part inside a component that
  isn't written, such as a linked design whose file is missing, holds the whole component where the
  part is, and the report says so. This needs the design to say where the part is; otherwise the
  joint is left out. A grounded part that isn't written, and a part named only by a key that
  nothing in the design has, still hold the component around them without a note. A joint is left out, and reported as
  Dropped (`joints`), when it is of another kind, joins a component to itself, to one in
  another design or to one this design does not place, names its parts by way of the assembly they are in (not supported yet), or
  grounds a part inside a component placed more than once (grounding it would ground every copy).

### Upstream gaps

1. **Component bodies.** cadmpeg says which bodies a component owns when the file binds the
   component to its entities (its naming space): the bodies whose body-map entries lie in the
   component's entity range. A component placed by an operation the file does not bind (as in
   some copy-and-paste designs) has no bodies, so that design converts as stored.
2. **Joint motion.** cadmpeg reads revolute and slider joints, and revolute limits; other
   motion types, slider limits, and one-sided limits stay fixed with its
   `assembly.joint-motion-undecoded` loss, which the report carries.
3. **Joints between referenced designs.** In an `.f3z`, a joint names each part by its design's
   Fusion document id and occurrence id, which cadmpeg does not yet tie to the occurrences it
   merges, and the merged occurrences do not say which bodies they hold; such a design converts
   as stored.

`.f3z` multi-document archives (a design with the designs it references) convert like `.f3d`:
cadmpeg merges the referenced designs into the root design with their placements, as
components. Links resolved inside the archive use their occurrence transforms, even when
the original link record does not repeat the pose; explicit unreadable-placement findings
still report the affected parts as unplaced.

While reading an `.f3z`, Dutchman shows the current stage and elapsed time with a five-second
still-working heartbeat. cadmpeg owns member discovery and composition; decode attempts
can repeat, so the progress display does not infer unique design counts or a determinate
reading bar for `.f3z`.
A single `.f3d` reports one design when its read succeeds.

Optional [diagnostic logs](troubleshooting.md#diagnostic-logs-for-unfinished-runs) record salted `.f3z`
member ids, sizes, actual decode starts/finishes/failures, and re-decode counts. Per-member
records appear when the decoder reports them; they do not establish a unique design total
for the progress bar. The pinned decoder's observer is installed on the decoding thread.

### Spatial sketch profiles on SolidCraft 0.44

An explicitly selected closed planar loop in a 3D sketch can supply an extrude.
Lines, circles, arcs, and NURBS with an exact planar representation are supported.
Dutchman keeps the 3D sketch and writes a separate planar profile sketch in CADIR's
resolved profile frame. Its source body check must confirm the extrusion before it
is retained. Skew loops, curves with no exact planar representation and native selections without
neutral boundaries remain blockers. The profile copy retains its initial geometry;
line lengths and in-plane axis directions also carry into that copy. Other relations
do not drive subsequent edits to the profile copy. The copy has a total budget of
400,000 constraints, counting every repeated line occurrence across all rows.
Exceeding that budget refuses the profile with a constraint copy limit reason;
reduce repeated relations and convert again. The original shape is retained.

The pinned decoder does not expose neutral fixed, parallel, perpendicular, collinear
or equal spatial-line constraints, or spatial radius/angle dimensions. Those native
relations remain reported losses. One sketch carries at most 400,000 wire constraints;
additional relations are reported and their solved geometry is retained. An unresolved sketch binding cannot be replaced
by guessed geometry; the sketch is left out (`history/sketch-unresolved`) and later features use
only the curves they name. A nonplanar historical face boundary remains a separate face
selection blocker. Targets before 0.44 keep their existing output and refusals.

## A .f3d whose inserted designs are missing

A Fusion assembly saved as one `.f3d` can hold components inserted from other Fusion designs. The
`.f3d` keeps the placements but not those designs, so only its own parts convert. cadmpeg states
each such insertion's prototype as unresolved (`f3d/assembly.component-insert-container-assumed`,
`f3d/feature.component-insert-membership-assumed`). Dutchman reports one Dropped loss per missing
design (subject `inserted design <name>`) and one summary (subject `linked components`):

> N inserted components come from other Fusion designs that this .f3d doesn't contain; convert the
> whole export folder (or its zip) so the inserted designs come along, or export the assembly as a
> Fusion Archive (.f3z) from Fusion's File > Export.

The summary is also the `completeness.left_out` reason, the status line of the command line and the
app, the batch line, and the plugin's `missing_parts` reason; the JSON report counts the missing
components in `missing_linked_components`. A design whose own bodies make no assembly, with every
component inserted or linked, is still marked incomplete with the same sentence, on the card, in the
report and in the batch summary. The design is never marked verified. Convert the
export folder (or its zip) as below, or in Fusion use File > Export > Fusion Archive (`.f3z`), which
carries the inserted designs inside it.

## Converting an export folder with inserted designs

A bulk export writes every design an assembly inserts as its own `.f3d` next to the assembly, and a
`manifest.json` that lists, per design, the designs it references (`references[]`: the design's `id`
and, in newer manifests, its `version` and the path of the design's newest exported file). Give Dutchman the export
folder (or its zip) and each top-level assembly converts whole:

```
dutchman convert "My export" --out converted
dutchman convert "My export.zip" --out converted
```

A single `.f3d` converts the same way when its folder (or a folder above it, up to eight levels)
holds the `manifest.json`: `dutchman "My export/Gauge Assembly v14.f3d"`.

- Dutchman reads only the manifest's JSON listing. It never reads a design file itself: every
  inserted design is read through the same decoder as any other `.f3d`, and placed where the
  assembly's insertion puts it, like the components the assembly holds itself. Designs inserted
  into inserted designs are placed in turn.
- Each insertion is matched to a listed design by what cadmpeg states about it. When the reader
  states the identity of the design an insertion places (its document id, and version when
  stated), that identity is matched to the reference's `id` (and `version`). Otherwise the
  insertion's name (`<design> v<version>:<instance>`) is matched to the listed design's name and
  version. A stated identity that fits no listed design, a name that fits none, or one that fits
  more than one, matches none, and that insertion is reported as missing (below), never guessed.
  Some files state an insertion only by a kind label or a role identifier and no design identity;
  those cannot be matched until the reader states which design each insertion places, and they
  stay missing, with a note saying how many designs the manifest lists for the assembly. A stated
  version that is not a number matches nothing.
- When a reference states a `version`, that exact version is placed, whatever its `path` (the
  newest export of the design) says: it is found by `id` and `version` among the entries that are
  `done` (their `.f3d`) or `moved` (the file under `Older versions/`). A version the export
  deleted (`removed`), or never held, is reported as missing; a newer version is never placed
  under the older one's name. A `path` must name a `.f3d`.
- A listed design is read once however often it is inserted, by any assembly at any level of the
  nesting. A reference whose file is not in the
  export, or a path that leaves the export folder, is left out and reported; so is a listed design
  that cannot be read, with its reason.
- In a folder or zip, a design that an assembly actually places (an insertion of the assembly is
  matched to it and it can be read) is placed inside that assembly and not converted again as a
  result of its own. A design the manifest lists for an assembly that no insertion matches, or
  that cannot be read, still converts as a result of its own, as do designs nothing references.
  When assemblies insert each other in a cycle, the first of them by path stays a result of its
  own and the plan says so. When the
  export also holds a rebuilt `.f3z` beside an assembly's `.f3d`, the `.f3z` is converted (it
  carries the inserted designs) and the `.f3d` is not converted a second time.
- Limits: a manifest over 128 MB or listing over 200,000 designs is refused (the manifest is read
  as a stream and keeps only the fields it needs); an assembly inserts at most 1,000 designs and
  reads at most 4,000 design files in all, at every level of nesting; designs nest at most 32
  deep, and the report says when a level below that is not read.

## Hidden parts with `--import-only`

`--import-only` (stored geometry only) keeps every part the design hides, hidden as in the
source, so it holds the same parts as the default preset. A hidden occurrence is still placed, its
component still holds its stored body as an Import, and the design's `visibility.hidden_occurrences`
lists it. The default preset adds, beside many parts, an "Editable history" component with the
rebuilt body, named `Body (<part>)` or `Body 1 (<part>)`; those rebuilt copies exist only there, so
a body-name count is higher in the default result without any stored part being missing. On the
public RailCore II 300ZL (CC BY-SA 4.0), `--import-only --no-sketches` holds 287 occurrences in 188
components with 20 hidden occurrences, 270 bodies; the default preset holds the same 287
occurrences plus 29 "Editable history" occurrences, and 333 bodies. TopPanel, ElectroGuard,
Right_Panel, Back Panel, X_Endstop_Mount, Front_Motor_Mount, Titan_Mount, 5015BlowerFan,
Back_X_Carriage, Front_X_Carriage, 300ZL Bed, and Belt_Retainer_Clip are bodies in both.

## A step kept as a frozen shape

When one step of a one-body design can't be rebuilt and the file stores the shape right after
it, Dutchman keeps that stored shape as an Import under the step's own name and carries on with
the later steps. The report lists the step as `frozen`, with a `history/frozen-step` loss:
parameters used before it no longer change the shape after it. The design counts as partly
converted. [Feature history](history.md#a-step-kept-as-a-frozen-shape) gives the conditions;
when one isn't met, the history stops at the step.

## Stored body fallback

When a new-body extrude, revolve, sweep, or loft requires a profile or path absent
from the source, Dutchman can keep its stored result as an Import named after the
feature and continue the later history. Ordinary mapping and measured inference
must fail first. Unresolved selections within existing sketches, unsupported options
and failed measurement checks keep their usual refusal. A missing input is proved
by its CADIR reference or a missing-profile loss attributed to that feature; an
unresolved carrier alone does not establish that it belongs to an external design.
It uses the history body produced by that feature first. A final-model body is used
only when no later active feature changes it. Joins, cuts, and intersections never use
this fallback: replacing them would discard earlier body history. No geometry is
reconstructed from an unavailable sketch. The feature is `mapped`, written as an Import, and
`history/body-fallback-imported` reports the lost recipe as Degraded. Later features
and verification use the imported body as usual.
When a later feature changes that final-model body (a fillet, a moved face) and the source keeps no
history body for the feature, the feature is refused: the source stores the body only as the design
ends, so neither a stored result nor a profile read from the faces of that body can be proven. The
reason keeps the original refusal first, says the source states no sketch for the profile, and names
the later feature that changes the body.

A new-body extrude that ends on a curved face Dutchman cannot rebuild for the target (a
surface kind other than a cylinder, cone, sphere, or torus, a target older than SolidCraft
0.52, or a face it cannot pin down) is also written as its stored result: the source's
history body for that feature, or its final body when no later feature changes it. The
Degraded loss `history/curved-end-imported` keeps the refusal reason, and later features
continue. Joins, cuts, and extrudes with no stored result still stop there.

This includes an extrude whose "to" face is a historical face of the feature's own input state
that the source states as curved (the reason then says it is a curved face, naming the kind, so
it can be told from a flat one). A face the source states as flat, or with no single stated
carrier, keeps its ordinary refusal.

Fusion thread construction records carry a designation, nominal-size text, profile/type,
physical pitch, and, in extended records, class and hand controls. The cosmetic mapper reads
the designation, numeric `diameter`, string `standard`, pitch, and extent from CADIR, or
the nominal size and standard from an extended ThreadSpec. A length that a parameter
drives is written as the number the parameter has in the file. The mapper
does not reproduce the class annotation, hand, or pitch diameter;
modeled operations stop before that mapping. Their presence alone does not prove an exact
target groove profile.
Dutchman uses only that neutral operation. The table designation supplies the nominal size;
secondary numeric values are compared at their serialized decimal precision. Unsupported
class or hand suffixes in a designation are still reported. See [cosmetic threads](history.md)
for rounding, inch units, and target limits.

On SolidCraft 0.54.1 and newer, a cosmetic thread can also resize a cylinder to its
stored class diameter: the external major diameter or internal minor diameter.
Dutchman proves the change from the resolved class-sized face and an earlier cylinder,
or pairs a design-layer ThreadSpec with its model-history projection by feature identity.
In the latter case, literal class dimensions and the captured input-cylinder witness
establish the resize even when the legacy projection omits those dimensions. A resolved
face identity still describes final geometry; it must not replace the input witness
when the thread changed the cylinder's radius. The face still needs
a complete cylindrical band, and the radius change must stay within 3 %.
Dutchman inserts an offset-face step before the annotation and requires complete replay
verification. Cylinders already at the class radius keep their size; older targets keep
the existing behavior and report an unproven resize as
`history/thread-face-resize-unproven`.

A captured base import can name the same body by its final and historical geometry
identities. A Move selecting the sole body in its own input state resolves those
aliases to one earlier SolidCraft body name. Distinct earlier body names remain
ambiguous and are refused; native identifiers and final geometry do not establish
a historical match. A Combine, Mirror, Move, or pattern that selects that body by its final
identity also finds the one body, not two bodies sharing a name.

Modeled thread history remains blocked even on SolidCraft 0.45: SolidCraft's nominal
profile without tolerance allowances cannot prove an exact helical reconstruction. The final modeled geometry is
retained, with the source designation in a Degraded `history/modeled-thread-retained`
loss. See [modeled threads](history.md) for the profile and face-selection limits.

A Fusion Thread whose record the decoder does not decode (no designation, nominal size or
faces) arrives as an unresolved Thread. The history stops there with "threads whose
construction is unresolved are not supported yet", now followed by what is missing: the
source does not say whether the thread is cosmetic or modeled, so Dutchman cannot map it.
The fix is in the decoder, which has to recognize that thread's record layout.

Where the file doesn't settle which component owns a body, cadmpeg lists the body in a part of
its own, placed at the origin. Its features keep the sketches of the component they belong to
where that component has them, since the stored body is in the same coordinates.

Unreadable local and xref positions, including local stored-frame fallbacks and
positions assumed to be the identity, count
as unplaced in `completeness.unplaced`, together with children whose world position
depends on them. They produce an incomplete result with partial verification and JSON `ok: false`.
This includes single designs flattened into one part when local occurrence poses
remain unreadable. Overlapping native-envelope and unresolved-path findings use
the largest aggregate count, since the reader cannot identify distinct occurrences.
The position-selection counters still describe expanded occurrences, so those
counters can be zero while completeness reports unplaced local components.
Bodies decoded into the neutral model but absent from written component occurrences
are counted in `completeness.left_out`; an undecoded geometry blob remains a reader
loss and does not establish how many bodies it contains.
The release gate rejects these positions even when the written design matches the
imported source. Exceptions must name each part and document the reason and tracking
issue in the gate matrix's `unplaced_allowances` map; unmatched legacy loss
explanations also need an explicit allowance key. There are no default exceptions.

SolidCraft 0.52 and newer can retain symmetric and two-sided extrude drafts.
Symmetric distance is the total thickness: a distance the Fusion file states per side is
doubled, and one it states as the total is kept. Two-sided extrudes keep each side's
draft angle, including an undrafted side and travel against the sketch normal.
Older targets keep the original geometry with the named draft refusal.
Drafted extents with both ends on the same side of the sketch, and inner wires
specified to taper like the outer wire, remain unsupported.

When decoded Fusion CADIR contains CAM setups, operations, or tools, conversion reports
`f3d/cam-not-converted`: CAM setups, toolpaths, and the design's tool library were not
converted. The loss detail includes decoded record counts for each kind; these are
record counts, not proof of complete toolpath decoding. No new JSON fields are added.

Revolve axes use the decoded CADIR construction's model-space `axis.origin` and
`axis.direction`. The selected reference may be a sketch line, construction axis,
straight edge, or origin axis; its resolved placement supplies the sweep direction.
An unresolved axis remains a stop: Dutchman does not choose a nearby sketch line or
an origin axis on the source's behalf. A newer decode that resolves the construction
can therefore move the first stop to a later feature without a mapper change.

When a hole reports that the source decoder did not resolve its termination,
CADIR contains an unresolved end condition. Dutchman keeps the imported shape;
it cannot safely infer a blind depth or a through-all hole from this record.
Resolving that end condition requires a decoder improvement before the hole can
be rebuilt as editable history.

Replay placement checks compare body centers and bounding boxes independently. A
missing box does not discard a measured center, and a missing center does not
discard measured bounds. A differing placement keeps the stored geometry visible
instead of promoting the rebuilt result. This does not infer a missing component
frame or establish that every offset reported in issue #924 is resolved.

Component history keeps the design parameters its features reference, including their
parameter dependencies, even when the complete parameter table cannot be projected.
Bindings use the full parameter identity, including member-document qualifiers and source
paths; similarly named parameters in other components are not substitutes. A binding still
needs a resolved numeric value.

Design-layer fillet and chamfer selections use cached resolved edges only when they
belong to the feature's input state. Native picks and resolved rule-chain members
can also identify a unique input edge by their historical witness: endpoints and
interior point, with direction and curve kind checked when supplied. Final-body
edge identities alone do not establish input geometry; missing or mismatched
witnesses leave the feature blocked with a reason.

Fusion can leave a fillet or chamfer pick with several candidate edges, or with none. Dutchman
then compares the stored states before and after the feature. A candidate is one the feature
replaced when no edge afterward runs through its middle and one new face lies along it, with an
edge beside it on each of the two faces the old edge was between. Picks that list the same
candidates take the replaced ones when their number matches, within one set of equal size. One
pick takes several when they are every candidate and meet end to end on one line or circle. A
pick with no candidate takes what is left of the input edges. An edge is compared only with its own
body after the feature, so an edge of a touching body in the same place does not count as the picked
one. When as many picks list the same candidates as there are candidates, they take all of them once
every one is gone and has a new face beside it, also where that face is not shown to replace just
that edge; spline and elliptical edges can only be read this way. Otherwise the feature stays
blocked, and the reason gives the number of candidates. A face beside the edge that cannot be read
afterward proves nothing, and nothing is read without both states.

Two bodies can have an edge or a full circle each in one place: a body and its copy, or bodies
that touch along an edge. The point that finds the picked edge then finds both. Dutchman takes the
edge on the body that holds the picked edge in the stored state, when the history makes that body
under a name of its own, and looks for all other edges of the feature on their own bodies too. The
feature stays blocked when one of those bodies is not known, has two edges there itself, or no
longer has the whole edge because an earlier group of the feature shortened it. A sweep path, a
variable fillet, and a fillet or chamfer with two different setbacks stay blocked too.

When the stored state before a fillet or chamfer does not describe a picked edge, the edge can
come from an earlier stored state. Every state in between must record that nothing changed; a
changed body, name, or placement ends the search, and an ambiguous match is still refused.

Extrude face origins and face limits use resolved face identities only when they
belong to the feature's stored input topology (the evaluation after its preceding
feature). Native picks whose identities changed, and witness-only picks, can instead
name a unique input face with exactly matching stored surface geometry. A resolved
face that the input topology does not hold exactly once, on a pick without a witness,
is refused as not a unique member of the input topology. Ambiguous
or differing witnesses and picks with neither an input identity nor a witness stay
as geometry with a named reason; bare picks still need cadmpeg#3611. This proof
applies to both `origin.faces` and the start and end of a span. It never searches
the final body for a replacement face. Witnesses with additional constraints are
not supported yet.

A source can also pin an extrude's face to the state after an earlier feature, not the state
just before the extrude. Dutchman then takes the plane that face has in the pinned state, and
the extrude starts or ends on that plane, whether or not the face is still there. The face's
plane in the stored state and the plane the pick records must agree; when only one of the two
is there, it is used. An end becomes a distance from the start, so it does not follow later
edits to the face.

The pinned state can also come after the extrude, in the same timeline. Then both the plane
the pick records and the face in the stored state at that position must be there, and they
must agree. The extrude starts or ends on that fixed plane, and the report says for that
feature that it does not follow the later step.

An end can also lie at an offset from the pinned face. Its plane has to be proven as above; a
positive offset then ends farther along the extrude's own direction and a negative one short
of the plane, whichever way the face looks.

The history still stops, with its reason, when the pin is to the extrude itself, or to a
feature of another component or timeline, when neither plane is there (for a later step, when
either one is missing), when the two or several picked faces do not lie on one plane, for a
face that is not planar, on a moved body, or in a component occurrence, for a start at an offset
from the face, and for a plane that is not parallel to the sketch.

Design-history sketch projection preserves unique entity references when an assembly
member qualifier is omitted. Stored stream paths remain part of the identity, and
ambiguous references remain unsupported. Native region text on named sketch picks
is retained for the profile mapper. Sketch points do not partition trimmed regions.

Design-history extrusions, revolves, lofts, and sweeps with explicit Boolean body targets
can use the complete input body set when a unique stored input topology proves that set.
Symmetric amounts still require a stated total or
per-side measure; an unstated measure is not guessed.

A sweep, a loft, a helical sweep, a coil, or a solid primitive (box, cylinder, cone, sphere, or torus)
can join, cut, or intersect only the bodies it names. Each named body must be in the
feature's own stored input state and must have a name from an earlier feature. A list of
every input body is written as before, without a list. A list of some bodies needs
SolidCraft 0.69 or newer: sweeps, lofts, and coils keep it as their target bodies, and primitives
keep it as the feature's participants. A body that is unknown, already used up, or ambiguous
stops the history with a reason; the step never changes other bodies instead.

Design-history projection indexes stored evaluations once per projection and resolves states
only when needed for input topology or body bindings. Tool evaluations whose result is not
used are no longer resolved in a discarded preliminary pass. These performance changes keep
the same projected history and final-body bindings.

Unnamed opaque Fusion operations with no stored result and no later input consumers
are reported as left out: “an unidentified Fusion operation with no stored result was
skipped”. Later history continues to map. Final geometry verification still decides
whether the history can be retained; a mismatch keeps the imported final shape.

Sketch-region fragment picks that resolve to equivalent bounded carriers share one
selection when their resolved spans agree. Duplicate lines may run in either direction;
round curves must state the same geometry and parameter bounds. Duplicate carriers do
not create intersection cuts. Collinear carriers with different extents, inconsistent
fragment counts, and boundaries that do not close uniquely remain named refusals.

For design-layer picks, the implicit input is the nearest evaluated state before
the feature in the design's global timeline order, including evaluations stored
in another stream or scope. An unevaluated intervening feature does not hide that
state. A pinned `at` anchor uses exactly its stated position; it does not fall back
to a nearby evaluation. Missing input geometry remains a refusal.

Typed design combines retain their existing body and pinned-producer selection
paths, including tool naming, retention, and target-version checks. A previously
refused native pick can additionally resolve through its explicit neutral body
identity when exactly one earlier stored feature result holds that identity.
Missing, ambiguous, and forward identities remain refused; native expressions
are not interpreted. This fallback preserves join, cut, intersection, and tool retention.
Several picks of one body in a Combine, Move, or Boolean target count as that one body;
a repeat that names one body and resolves to another, and a repeated pattern seed, stay unsupported.
A body pattern takes its picked body also when its input holds several bodies, and when a later
step uses that body up: it then has the name of the one step that made it. A circular
pattern over a whole turn spaces its copies evenly around the circle; over any other span the
last copy stands at the end of the span.

One body pick can resolve to several entries, for example a body and some of its faces.
In a Combine and in the targets of a Boolean or a hole, Dutchman follows each entry to its
body in the shape stored just before the step: a body by its own identity there, a face
through the body that owns it, and an edge through the body that owns the faces beside it.
Entries that all lead to the same body count as that body. When they lead to different
bodies, a list (the tools of a Combine, or the targets of a Boolean or a hole) uses each
body once, in the order the pick states them; the target of a Combine must be one body, so
the step is refused with the number of bodies. An entry that the stored shape does not hold,
an edge shared by two bodies, and an entry that is not a body, face, or edge are refused with
separate reasons. A Boolean or hole that would then act on only some of the bodies present
stays refused.

Whole selected design-layer profile boundaries read only their named carriers.
An unrelated curve does not block that boundary's projection. Fragment selections
still require the sketch's complete nonconstruction arrangement to prove their
cut counts; unsupported intersections and ambiguous chains remain unsupported.

Sketch mapping now refuses duplicate resolved entity identities and arcs with zero or
multiple-turn sweeps (including full turns that need a circle). Nonpositive circle and
arc radii are refused too. Reports name endpoint sharing that moves defining points,
and datum-anchor placement corrections; check
those sketches' closed regions and placement before editing. Resolved projected, included,
intersected, linked, and offset curves use their solved neutral sketch-space geometry;
unsupported references remain reported. Closed-region count and area equivalence is not
yet independently verified for every sketch.

Infinite reference lines and retained construction curves remain available as dimension
anchors and do not count as lost profile curves. Unresolved curves that are actually
left out still report a loss, or stop profile mapping.

Native profile picks can use explicit sketch regions or boundary curves in an earlier sketch.
Opaque native tokens are never interpreted as geometry. A pick explicitly bound to a sketch
can also use the regions that the sketch's lines and arcs bound, or disjoint circles: without a
point there must be exactly one region; a point must lie strictly inside one region and in the
sketch plane. A sketch of lines alone has to be one closed outline.
A pick that states only the sketch's own plane counts as one without a point.
A surface does not use this rule, because such a pick does not say which curves it takes.
The pick must be read in the feature's input state.
Ambiguous boundaries, overlapping circles, and unsupported selection contexts retain the
original geometry. Witnessed explicit resolutions still require a supported proof.

Feature dimension bindings resolve scope- and owner-qualified names and member-qualified
stream identities, including encoded prefixes. Exact identities take precedence. A stream
identity that states no member matches one that does, but two different members never match.
Missing or ambiguous references retain a named refusal. Sketch dimension constraints match
exact parameter identities only.

A join, cut, or intersect can name one target body that can't be identified, or that no stored
state from before the step confirms. This goes for extrudes and revolves. Dutchman then takes
the only body the part has at that point, when every earlier step was read and the finished part
holds one solid. The step stays only when the finished shape matches the original. Otherwise the
history stops before it, keeps the earlier steps, and the report names the step and the reason. A
join that doesn't state its target and comes first in its component is treated the same way beside
other components with bodies: it can belong to one of theirs. The Info code
`design-history/target-body-inferred` marks both. A stored state before the step always decides
instead.

The timeline of an inserted design with several components belongs to the design itself,
which can hold no bodies of its own. Dutchman gives such a step to the part whose bodies
its stored states change, when they change bodies of that part only and the part sits where
the timeline's design does. Historical bodies are followed to the finished ones through the
topology their stored states share. Neither a name, nor timeline order, nor a similar shape proves anything.
A step after a sketch is compared with the last stored state before that sketch, so it isn't
credited with bodies that were already there.

A grounding, a motion link, a geometric relationship, and a cut or copy of a component change
no body's shape. Dutchman reports such a step as not needed, and it doesn't count it between two
stored states, so the difference can still belong to the one step that builds something there.
A joint, a rigid group, and a placement, pattern, or mirror of components don't count there
either, unless cadmpeg couldn't read the state after such a step or no other step lies between.
A cut or copy of bodies is a different kind of step and is not treated this way.

The removal of a component gives no body to another component, so it leaves no doubt which component
the bodies of the earlier steps belong to. That doesn't show that it changes no body. Between two
stored states it counts as a step that may have.

A box, cylinder, cone, sphere, or torus can also go to a part that sits elsewhere or is placed
several times. Every face of the one body it made must then lie exactly where the step's own
position puts it. A cone that ends in a point states no direction this way and isn't given to
such a part.

A cut or an intersection that names all its target bodies changes only those. A body that stands
in the stored state next to it, but in no finished part, doesn't make it a step of several parts.

When a step of that timeline changes a part's body but can't be given to the part, the part's
history stops at that step and the report names it with the reason. The steps before it stay.

Every other step gets a row in the report with its reason: no stored state shows what it
changes, it changes bodies of several parts, or its part sits elsewhere. Where the step belongs
to a component that holds no body in the finished design, the reason says that too: its bodies
may have been removed or moved, and nothing stored shows which. Rebuilt and named
rows add up to the source's steps; placements and joints are stated with the assembly.

Open circular blend edges can match a complete measured partition on one rebuilt
body. Gaps, overlaps, missing measurements, and ambiguous picks still stop the
history; path, trimmed, and unequal chamfer selections retain their existing rules.
When an input pick lies away from the rebuilt edge, the reason names the source
feature the rebuilt body was checked after.

A parallel displaced start on a one-sided blind drafted extrusion uses a translated
fixed profile sketch. The helper preserves local curves and region selection but
does not copy source constraints or external links. Slanted drafted starts and
non-blind displaced draft are not supported yet. Reversed blind face starts also
use the translated plane. These constructions require one stored source result
checkpoint, and every stored edge sample must lie on the rebuilt result within
the existing position tolerance. Missing or differing checks keep the original
geometry; no alternative taper reference or sign is tried. The check compares the
whole body, so a difference left by an earlier step stops the history here too.
Fusion also saves some edges on their own, such as the outline of a face that a later step
changes. cadmpeg gives each as a wire body of its own that holds nothing else. No rebuilt body has
them, so this check leaves them out. It leaves out none where the stored shape shows that a part of
a body could not be read, because a face may be missing there. And when it leaves some out, one of
the edges it still compares has to be of a body that the extrusion made or changed, where the
source stores the shapes before and after it. All other edges are compared, except those whose
curve or ends can't be read; those were never part of this check.

A cut with a draft, and a drafted extrusion that starts away from its sketch plane, state
an angle whose direction is not settled by the file alone. The angle is read as on an
extrusion from its sketch plane (positive grows outward) and is kept only when the edges
stored after that step confirm it. Without one stored result, or when the edges differ,
the history stops at the drafted step with the reason; the draft is never left out.

Displaced extrusion starts can use sampled edges from the stored state immediately after
the extrusion, including a checkpoint separated from it by sketches or datums. A state
after another body-changing feature cannot prove the extrusion result; missing or stale
checkpoints keep the original geometry with a named reason.

Fusion feature patterns using Adjust compute retain their stored result when identical
copies cannot be proven. The import replaces only the bodies that the stored states show the
pattern change, at that point in the timeline; the other bodies stay as the history built them,
and later history continues on both. This requires SolidCraft 0.69 or newer, a complete stored
state before the pattern, and one after it. When the pattern is the design's last step, the
finished bodies are that second state. States that the reader only inferred, or that can lack
changes, are not used. A body that the states do not show to be this component's, also because a
later step may have moved it to this component, stops the history there. In a part of an assembly,
a body the part does not end with counts as its own only when the states of the whole design give
every body the pattern changes or adds to that component, and the pattern is a step of it too. A rectangular pattern with only its original slot
keeps the native pattern because it makes no adjusted copies.
A pattern or mirror is written as its stored result in the same way, whatever it computes, when
SolidCraft can't repeat what it repeats: a pattern imported as its stored result, a step all of whose
bodies such a pattern replaced, or a pattern of one of these. Other patterns using identical
compute keep their existing output.

Lofts through explicitly selected sketch regions can retain inner loops on SolidCraft
0.69 and newer when every section has one material region and the same hole count.
Inner loops correspond in boundary order. Different hole counts stop the history with
a named reason; ambiguous selections of several whole-sketch loops remain unsupported.

A loft section or guide rail can be curves picked in one 3D sketch, on SolidCraft 0.69 and
newer. The curves of a section must form one closed loop in one plane. SolidCraft lofts planar
profiles, so Dutchman keeps the 3D sketch and writes an exact planar copy of the loop for the
section; a later edit of the 3D sketch does not move that copy. The curves of a rail must meet
end to end as one open chain, and the loft follows them in the 3D sketch itself. The history
is shown only when the rebuilt shape matches the original. An open section, curves that
branch, cross past their corners, or form several loops, a section that is not planar, and a
curve that is not resolved stop the history with a named reason.

An extrude starting on a historical planar input face with a nonzero offset uses a
start offset measured along the profile normal: the signed distance to the input
plane plus the stated offset in the extrusion's travel direction. Opposite face
normals do not change that sign. Curved input faces and planes not parallel to the
profile keep the original geometry with a named reason.

Repeated picks that resolve to the same body form one body operand. Different
resolved bodies remain separate operands; picks with several possible identities
remain unsupported. An input position stored by the consumer's own component takes
precedence when several container boundaries share a timeline traversal position.

Fragment split-count refusals identify the sketch by name and the curve by its
one-based position in the decoded entity list, without archive paths or internal
identifiers. Line–circle touches within the arrangement's positional tolerance
count once; distinct crossings still count twice. Bounded carrier checks, stated
fragment counts, and unique boundary closure remain required. Explicit fragment
ends continue to select their stated spans and traversal direction.

A Remove step that deletes chosen bodies is rebuilt when each of those bodies is found in
the shape Fusion stored just before the step. A removal that keeps the chosen bodies and
deletes the rest, or that does not state which it does, is not supported yet. A later step
that names a removed body is refused with "it selects a body that an earlier step removed".

A Move or Remove can pick a body by a reference only Fusion understands. Dutchman then needs
either the body that reference resolves to, or one face or edge that belongs to a single body
in the stored shape before the step. A pick of a body inside a component instance, a pick
that fits no body or several, and a body missing from that stored shape are not supported
yet. Dutchman never chooses a body by its name, order, or position.

A Move of whole bodies needs only the bodies of that shape, not its faces. When the shape is
too large to read face by face, Dutchman uses its list of bodies, also when only sketches and
construction planes, axes, or points stand between the stored shape and the Move. If a step
in between can change a body, or several shapes are stored at that place, that list is not
used. A Move whose direction, distance, points, or axis is not stated is refused, and the
reason names the missing part.

An extrude that ends at an offset from a flat face keeps that offset. A positive offset ends
farther along the extrude's own direction and a negative one ends short of the face, whichever
way the face looks. A face whose boundary is known becomes a To Object end with its offset, at
a slant only on SolidCraft 0.44 and newer. When only the plane of the face is known and it is
parallel to the sketch, the end becomes a distance, on SolidCraft 0.69 and newer after earlier
geometry. An offset from a curved face is kept only when SolidCraft's result matches the body
the source stored or finished with. Otherwise, and when an offset brings the end back to the
start or behind it, the history stops with a named reason.

Some files give the size of that offset but not the side it runs to. Dutchman then looks at the
shape Fusion stored right after the extrude. If its only new end plane lies at that distance from
the face, on either side, the extrude ends there, as a distance. This takes a one-sided,
untapered extrude of a sketch and an end plane parallel to it. In every other case the history
stops and the reason says that the side of the offset is not proven.
