# Dutchman in SolidCraft

## What the plugin does

The Dutchman plugin adds these to SolidCraft's **File > Open**:

- Fusion files (`.f3d`, `.f3z`), Inventor files (`.ipt`, `.iam`), SolidWorks files (`.sldprt`,
  `.sldasm`), Solid Edge files (`.par`, `.psm`, `.asm`) and FreeCAD files (`.FCStd`).
- Designs exported from Onshape. An Onshape export is a single file ending in `.onshape-bundle`
  that holds the design and its parts. Make it with the Dutchman Convert app or CAD Lifeboat,
  then open it here. SolidCraft 0.55 and newer accept both `.onshape-bundle` and
  `.onshapebundle`. On 0.52–0.54, install the separate `solidcraft-0.52-0.54`
  package and rename the file to `.onshapebundle` first.

The file opens as a new, unsaved design with its editable history where possible. SolidCraft
shows what could not be carried over in its Import report window, one line per kind of loss.
The plugin works on your computer only. It has no network access, so it cannot reach Onshape.

Dutchman is in active development and provided as is. Keep a copy of your designs somewhere else,
just in case.

## Plugin or desktop app?

The plugin opens one Fusion, Inventor, SolidWorks, Solid Edge, FreeCAD, or downloaded Onshape file at a time, inside SolidCraft, with no network. The Dutchman Convert app does the rest: it converts whole folders, fetches designs from Onshape with or without an Onshape API key (without a key it goes through CAD Lifeboat), and keeps a folder converted with Sync. When the plugin reaches a limit it says so in one line and points to the app: https://dutchmancad.xyz/download

| What you want | Plugin | Dutchman app |
|---|---|---|
| Open one Fusion, Inventor, SolidWorks, Solid Edge, or FreeCAD file | Yes | Yes |
| Open an Onshape download (a `.onshape-bundle` file, a saved copy of an Onshape document) | Yes | Yes |
| Download an Onshape document from its link, with an Onshape API key | No | Yes |
| Download an Onshape document without an API key (CAD Lifeboat, no keys needed) | No | Yes |
| Open a Fusion or Google Drive share link | No | Yes |
| Open a folder, a zip, or a batch of files at once | No (one file at a time) | Yes |
| Keep converted designs up to date when the source changes (Sync) | No | Yes |
| Electronics boards (KiCad, Altium, tscircuit) | No | Yes |
| Other formats (STEP, CATIA, Creo, NX, Rhino, drawings) | No | Yes |
| An assembly whose linked or missing parts must be found or downloaded | Only parts already in the folder you give it | Yes: folders, zips, share links, export from Fusion |
| A very large assembly or long history | Up to what SolidCraft allows a plugin (see below) | Yes |
| A full failure report file and the problem-report steps | Report text in the message | Yes |

It needs a SolidCraft release that includes plugin importer support (the file-first dialog,
folder access, a plugin's minimum version, and per-user settings), on the desktop. SolidCraft's
browser version does not run plugins yet. The main package needs SolidCraft 0.55.0 or newer; the separate legacy package needs 0.52.0 or newer, which can tell the plugin how much fuel, time, and memory it has. SolidCraft 0.51.2 and older refuse to install it and
say which capability or field they lack (0.49.1 says it needs `folders 0.1`): the plugin asks for
folder access and per-user settings, which they do not have. Update SolidCraft to 0.52.0 or newer,
or keep the plugin from an earlier Dutchman release, which those versions install.

## Install

1. Download the plugin from <https://dutchmancad.xyz/plugin> (the latest release's
   `dutchman-plugin.zip`). The release also has `dutchman-plugin-X.Y.Z.zip`, the same file, and
   lists `dutchman-plugin-X.Y.Z.zip.sha256`; `dutchman-plugin.zip` is the same file under a name
   that does not change. On SolidCraft 0.52–0.54, choose the release's
   `dutchman-plugin-X.Y.Z-solidcraft-0.52-0.54.zip` instead.
2. In SolidCraft, choose **Install plugin...**, then pick the zip. No change to **Max plugin
   fuel** is needed.
3. Read the confirmation screen: it shows the plugin's name, version, and what it asks for (see
   below):
   - **2048 MiB of memory**, above SolidCraft's usual 128 MiB plugin limit;
   - **100,000,000,000 fuel**, SolidCraft's default ceiling;
   - **read access to the input folder**, the folder of each file you open, for an assembly's
     parts.

   **Install** approves the package's memory and folder access; **Cancel** installs nothing.

Installing never runs the plugin. After that, **File > Open** offers the Dutchman file types, and
Dutchman is listed in the Plugins menu. The dialog asks for the file first and then shows the
options, so the options are the ones for that file; **File > Open** and drag-and-drop already have
the file and go straight to the options. **Change file...** keeps the options open. Updates now appear inside SolidCraft. Plugins from 0.5.2 and earlier (including 0.5.1)
need one manual reinstall of the newer zip because their installed manifest names no update
repository. After that, SolidCraft 0.55 and newer offers future updates. On 0.52–0.54 it offers
none: install the newer `solidcraft-0.52-0.54` zip over the old one. After moving to SolidCraft
0.55 or newer, install `dutchman-plugin.zip` once to get updates again. To remove the plugin, use **Remove** on its card
in **Preferences > Plugins**. Designs you made with it stay as they are.

The package includes a small Dutchman ship icon in SolidCraft's vector icon format,
referenced by the conversion entry's option schema. Its solid and wireframe sails
keep the mark readable at small sizes; SolidCraft's palette supplies its theme and
accent colors. SolidCraft documents schema icons for command buttons, menus and
dialog headers; it does not document a ribbon button or icon display for importers.

SolidCraft checks the converted history against the original geometry. A history that matches
is the visible model; one it cannot check stays hidden beside the original geometry, marked as
not checked.

## First run in one pass

Everything the plugin needs is set once, before the first file. The default **Max plugin fuel**
is enough:

| Step | Where | Value | What it is for |
|---|---|---|---|
| 1 | **Preferences > Plugins > Max plugin memory (MiB)**, only if SolidCraft refuses the memory request | at least 2048 | Room for the decoded model. |
| 2 | **Install plugin...** and approve | memory and "read access to the input folder" | Assembly parts are read from the folder of the file you open. |

The plugin cannot change SolidCraft's preferences, so these are SolidCraft's
settings, not something Dutchman can do for you. What Dutchman does itself: when you open a
`.iam` or `.sldasm` and the folder was not granted, it stops before reading anything and says
which grant is missing and what it is for, instead of failing on the first missing part.
The same goes for the folder you pick in the dialog (below): if SolidCraft has not granted it,
the message names the **Folder with the parts** field. A
design above the plugin's estimate is sent to the Dutchman app before any work is done.
The plugin asks SolidCraft what it allows and checks the design against that. On SolidCraft 0.53 and
newer an import has no fuel or time limit and 4 GiB of memory, so only a design that would not fit
4 GiB is sent to the app. On 0.52 a design that needs more work than the fuel the plugin has
(100,000,000,000 by default) is not attempted; open it in the Dutchman app instead.

## What it asks for

| Asks for | Why |
|---|---|
| Read access to the folder of the file you open | An assembly names its part files; the plugin reads them from that folder. Without it, only the file you open is read. |
| Read access to a folder you pick, for one file | **Folder with the parts**: an assembly whose parts are somewhere else, such as a Fusion export folder. SolidCraft grants it only when you pick the folder in the dialog, only for that file, and the plugin never writes there. |
| Your own settings | The three options below, kept in SolidCraft's per-user settings and nowhere else. |
| 2048 MiB of memory | Real CAD files need it; see below. |
| 100,000,000,000 fuel | The work budget on SolidCraft 0.52 (0.53 and newer lift it for a file you open). Larger designs go to the Dutchman app. |

It has no network access and no clock, and no permission to write files. It
cannot change the design you have open: it only produces a new one.

## The memory ceiling

SolidCraft limits a plugin to 128 MiB unless its manifest asks for more and you approve that at
install. Dutchman asks for 2048 MiB, because converting a Fusion, Inventor, SolidWorks,
FreeCAD or Onshape file keeps the whole decoded model in memory, not only the file's bytes. The install
screen says how much it asks for and what your ceiling is; **Cancel** installs nothing. The figure
is a limit for one conversion, not memory the plugin holds on to between files.

Measured: the public test files (5 to 15 KB each) need 3 to 15 MiB inside the plugin. Real
designs are far larger, and memory grows with the design's size and its number of features, not
the file size alone. A 68 MB Fusion archive with a long history needed about 3.8 GiB on the command
line, which is more than the plugin can have. File size alone cannot predict whether a
design fits: the plugin checks expanded archive sizes and estimated work before decoding.
Designs above its conservative conversion budget are directed to the Dutchman app, which
can save a `.sc` to open in SolidCraft. See [the preflight limits](plugin.md) for the formula
and its calibration.

## When the plugin says to use the app

Each of these ends with one line: what the plugin cannot do here, then **Use the Dutchman app**
with the download link.

- An Onshape download is opened: the plugin cannot download from Onshape or open an Onshape link;
  the app fetches your Onshape documents, with or without an Onshape API key (CAD Lifeboat, no keys needed).
- The import report is "Incomplete" because linked or missing parts are not in the folder.
- A file is not one the plugin opens (a link file, a zip, a circuit board, STEP, ...).
- A file, or the design made from it, is over the plugin's size, or an assembly reads more than 4096 files.
- SolidCraft has not allowed the plugin to read the folder.
- The design is too large for the plugin's time, work, or memory (the existing size line).

## When a file does not convert

The message SolidCraft shows says why, in the app's plain words, and then carries the full
failure report: the `dutchman.convert/1` report the Dutchman app writes to `<name>.failed.json`,
with the error's kind, stage, and reason codes, as one line of JSON under "Full report". The
Dutchman app writes the same file when you open the design in it, which also works when the
message is cut short in SolidCraft's status area.

SolidCraft gives a plugin no clipboard and no file to write (its importer interface can only
read the file you open and the folder beside it, and answer with a design or an error), so the
message text is the only place the plugin can put the report. SolidCraft's refusal dialog for
importers is not in a release yet; the report is in the text it will show. A design that is only
too large for the plugin gets one plain line instead, with no report: it says which limit,
what the design needs, what the plugin has, and sends you to the Dutchman app.

## Options

The dialog shows three options, and a folder field. Its titles, help text, and axis
choices use German when SolidCraft supplies a German dialog locale, and English for
an English locale. Hosts that supply no locale keep English. See
[Translations](translations.md) for the catalogs.

The options are:

- **Keep editable history** (on): keep the features Dutchman could map next to the original
  geometry. Turn it off for geometry only.
- **Up axis**: **Automatic** (the default) turns SolidWorks parts and assemblies, which are
  Y-up, to Z-up and keeps the file's coordinates otherwise. **As in the file** always keeps
  them. **Stand up (Y-up to Z-up)** turns every design.
- **Include hidden bodies** (off): also bring in hidden or consumed bodies.
- **Folder with the parts** (empty, optional; shown only for files that can have parts:
  `.iam`, `.sldasm`, `.f3d` and `.f3z`): for an assembly whose parts are not beside it, pick
  the folder that holds them with **Browse...**. Pick the export folder itself, with the parts
  where the assembly expects them. Leave it empty to use the folder that holds the file. A
  folder you type or paste counts as picked; a folder SolidCraft remembered from earlier does
  not, so you choose it each time. Scripts and the command line cannot grant it and use the
  install approval for the file's own folder.

Dutchman remembers your last three options for each format (Fusion, Inventor, SolidWorks,
FreeCAD and Onshape downloads) in your SolidCraft user settings, saved when SolidCraft accepts an import. When you pick
a file, the dialog offers the choices you made for that file's format as its defaults. A format
you have not imported yet gets your latest choices. A conversion
that fails or is canceled saves nothing. The parts folder is never remembered. Removing the
plugin asks whether to keep these settings (it keeps them by default).

While a file imports, the plugin reports its stage (reading, decoding the design) and, for
the history, which feature it is on and how many there are ("Mapping feature 12 of 80",
"Checking feature 12 of 80"). It is shown where SolidCraft displays plugin progress, so a slow
part does not look stuck.

## Limits

- A SolidCraft release with plugin importer support, desktop only for now.
- SolidCraft defaults to a ceiling of 100,000,000,000 fuel and the plugin asks for exactly that.
  A package runs with the fuel its manifest declares; raising **Max plugin fuel** does not give
  it more.
- One file per conversion, at most 1 GiB read and 256 MiB written, as SolidCraft sets.
- A file that SolidCraft's own reader handles (for example FreeCAD) still opens with SolidCraft's
  reader on File > Open when both are installed; pick Dutchman's entry from the Plugins menu to
  use the plugin.

For how the plugin is built and tested, see [the plugin notes](plugin.md).

The dialog's about line uses the plugin manifest version. Packaging stamps that
version from the workspace's Cargo version by default (or the explicit release
version passed to `scripts/package-plugin.sh`); source tests also check that the
checked-in manifest matches the plugin crate version.

Onshape size checks use expanded bundle contents (feature JSON and STEP exports),
not the compressed download size. The existing memory, time, and input limits still apply.
