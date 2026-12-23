# The desktop app

The window opens wider than tall (1280 by 800 points, or 90% of a smaller monitor) and
never smaller than 520 by 420. In a wide window, the choices and results columns scroll
separately above the Convert bar. The results scrollbar includes the batch summary and
private upload review, so its Send and Cancel buttons can be brought fully into view.

## Fusion tool libraries

A Fusion tool library (`.tools`, or the `.json` export of one) converts to CamCraft's
`.camtools`. The Designs list counts it as a tool library, its result says `Converted` or
`Converted, some tools left out` with how many tools were written, and the only button on the
card is **Show in folder**. The report panel asks about missing tools or wrong sizes, and its third step asks for the
same library exported the other way (`.tools` for a `.json`, `.json` for a `.tools`). The
Designs list shows each entry's name, with the full path in its tooltip. On macOS, **Show in folder** selects the file in Finder with `open -R`, without asking Finder for Automation access.

## Ask your AI about this file

Each completed conversion saves its full `dutchman.convert/1` JSON report beside the
design as `<stem>.report.json`, the same schema as CLI `convert --json`. Failed files
save `<stem>.failed.json` in the output folder instead. Reports include local paths,
file and feature names, and detailed messages: they stay local and are not anonymous.
If saving fails, the app shows a notice; the conversion result is still available.

A converted card with losses, and a failed card, offers **Ask your AI about this file**.
Clicking it always copies a short prompt (a paragraph) and opens it in a read-only text box
under the button (about five lines tall, scrolling inside), with **Copy** to copy it again and **Close**. **Copied. Paste it into your AI
assistant.** shows for about two seconds after each copy; **Copy** and **Close** keep working while it
shows and after it goes. The box stays until you close it or
the card is replaced by a new conversion. The prompt names the original file, the converted
design (not for a failed file), the saved report (`<stem>.report.json`, or `<stem>.failed.json`)
and the log of that run. It tells the assistant to start by running
[`dutchman investigate`](command-line.md#look-into-a-conversion-that-went-wrong-investigate) on
the original file, as the `AGENTS.md` beside the app explains (on GitHub for a source build),
and to explain the `summary.md` it writes. That guide asks you one question, whether to send
that summary, and explains how to go further in a fresh scratch folder, leaving the original,
design and report untouched. Nothing is sent and no server
connection or extra setup is needed. Use an assistant that can read local files and run
local commands. The prompt says to ask before sending anything anywhere; pasting it into an
assistant is your choice, so check that assistant's privacy settings before sharing private
paths or reports.

Each file converts in its own process, so running low on memory or a crash ends that file and not the app, and closing the app ends what is still converting. A file stopped because it ran out of memory alongside others converts again on its own at the end of the run, and its card says so. On Windows these processes open no terminal windows.

While a file converts, its card shows the design-read count and a separate running-step
line beneath it: **Building history for Bracket: 12 s** or **Checking Bracket in SolidCraft: 12 s. Turn off "Check feature history in SolidCraft" to skip this step.**. The time belongs
to that step and updates every five seconds, even while the count stays at, for example,
261 of 264. Parallel conversion shows the current step that has run longest. Reading,
checking the decoded model, and saving also have their own stage lines.

During a folder run, the bottom bar keeps the longest-running file visible below the
completed-file count, even when its card is offscreen. It shows the filename, stage and
current step on two lines, for example **Assembly.iam: building history (2 other files running)** above
**Still checking Bracket (rebuilt history) in SolidCraft: 1 min 1 s. Turn off "Check feature history in SolidCraft" to skip this step.**. The other-running count excludes queued and finished files;
selection follows total file time, even when a part's step clock resets.

Times use one format throughout: **45 s**, **1 min 1 s**, **2 min**, **1 h 5 min**, or **1 h**.
Past the usual duration the line says **Still checking Bracket in SolidCraft: 1 min 1 s. Turn off "Check feature history in SolidCraft" to skip this step.**.
While a design's history is built, the card names the feature it is on, such as
**Feature 29 of 37 · Extrude 1**, and, while SolidCraft checks that feature by measurement,
adds a short note that features checked by measurement take longer.
A target check that reaches its enforced limit says what happens next: the check stops,
and history stays unverified, imported geometry stays visible, or document conversion
stops, according to the output and check being run. Usual durations are notices rather
than deadlines. See [progress during conversion](command-line.md#progress-during-conversion)
for each threshold and limit. Part and design names in this area are local text and do
not enter the anonymous diagnostic log.

Every desktop run keeps a local diagnostic log in the diagnostics folder (**Open diagnostics
folder** opens it), never beside your designs. It holds no names or contents from your file
and stays on your computer. The folder keeps the newest 50 logs.

If a run was cut off, the next launch says **The last run didn't finish.**, with a button to its
log folder. **Dismiss** keeps that run's notice away after a relaunch; another unfinished run
shows its own.

## Paste files and links

With no text field focused, press ⌘V on macOS or Ctrl+V on Windows/Linux anywhere
in the main window. The line under the buttons that add designs, **Drop, or paste files or links**,
is the reminder. Dutchman handles these clipboard contents in order:

- Files or folders copied in Finder, Explorer, or your file manager: queued just like dropped files.
- A local path, or several paths on separate lines (including `file://` URLs): queued the same way.
- An Onshape Part Studio or assembly link: fetched and converted using your saved keys. If you have not
  connected yet, the connection dialog keeps the link and continues after **Save**.
- A direct HTTPS link whose filename has a supported CAD input extension. GitHub `blob`
  links are changed to `raw.githubusercontent.com` links. Dutchman asks **Download <name>
  (<size>) from <host>?** before downloading; when the host does not supply a size,
  it says **size unknown**. Downloads are limited to 2 GB, follow at most five HTTPS
  redirects, and send no cookies or credentials. Progress and conversion results appear
  in the main job list. Downloads stay in a temporary folder for inspection and retry
  until the app closes. Choose an output folder if one has not been selected.

Other links show **Dutchman can't open this link. Download the file and drop it here.**
Fusion and Google Drive share links are not supported yet. Download those files first.
Pasting into a focused text field edits that field normally.

Once connected, **Onshape connected ✓** opens the account dialog with
**Paste your Onshape document link (Part Studio or assembly)**. Under the link, the dialog
offers two routes. **Export without an API key (recommended)** comes first, with
**Open with CAD Lifeboat (no API key)** as the main button (Enter in the link field does the
same), because it uses no Onshape API calls. **Or use your own API keys** comes second, with
its **Open** button. Before an API fetch starts the app says "This download uses about N of
your Onshape API calls."; above 50 calls it asks you to continue first. See
[connecting your Onshape account](onshape.md#connect-your-onshape-account).

## Project inputs

Files whose names start with `~$` are lock files. They are ignored in project planning
and excluded from job, failure, and skipped-file counts.

ZIP directory data and ZIP64 extensible records are limited to 16 MiB each before
the ZIP directory is allocated; entry budgets count every declared entry.

Drop a CAD file, a folder, or a project `.zip`. The card shows assembly, part, and STEP
counts before conversion. A new folder beside the input, named `Project (SolidCraft)`,
is selected automatically; **Choose…** can select another output folder. Existing folders
receive a numbered alternative.

A file dropped while a conversion runs joins the list, and a note names it; press **Convert** when this
conversion finishes. A link dropped then starts on its own after it.

Folder runs keep the input tree under the selected output folder. For example,
`in/ProjectA/part.f3d` becomes `out/ProjectA/part.sc`, with linked design companions
and its `.report.json` beside it. Same-named designs in different subfolders stay
separate. Every design Dutchman writes carries a small "made by Dutchman" record: its version, the
source file's name, a checksum of the source and the options. Repeating a run into the
same selected folder replaces a design Dutchman made from the same file when nothing has changed
since (a normal re-convert, no copies pile up); any other file already there is kept, and the new
design gets the next free name (`part (2).sc`) with its `.report.json` beside it. The result says
so: "part.sc already existed and wasn't made from this file, so saved as part (2).sc".

**Replace existing files** (Advanced, off by default) lets a run replace any file at the planned
names. Before it does, one question lists the files Dutchman did not make from these files:
"Replace 1 file you made yourself?". **Replace** goes ahead; **Cancel** keeps them and saves
under numbered names. A replaced file goes to the trash (or stays beside the new one as
`name.replaced-<time>.sc`). Identical linked companions are reused, and edited companions are kept
with a conflict report.

ZIP projects unpack into a private temporary folder, limited to 10,000 entries and 4 GiB
of extracted data. Paths outside the project are refused and symbolic links are skipped.
Temporary files are removed when the conversion and its retained retry rows are released.
Inventor and SolidWorks assembly references select the top-level roots, which convert
with their parts resolved inside the project; unused parts convert afterwards. A same-name STEP export beside
a native file is kept as a fallback if the native conversion fails. It is not used when the native result kept feature history and lacks only some geometry; that result is reported as partial.

The **Inventor project** row under **Advanced** (the folder, **Automatic**, and **Choose…**) appears only for inputs containing Inventor files.
Available memory is labeled as memory and hidden when unknown. Automatic SolidCraft
selection compares the versions found on PATH, beside Dutchman and in installed applications, choosing
the newest; `SOLIDCRAFT_CLI` remains an explicit override.

### How Dutchman finds SolidCraft

Dutchman checks histories with `solidcraft-cli`, the command-line tool that comes with
SolidCraft. The desktop app, the command line and the server all search for it the same way,
in this order:

1. `SOLIDCRAFT_CLI`, an environment variable you can set to the full path of a
   `solidcraft-cli` (`solidcraft-cli.exe` on Windows). When it names an existing file, that
   file is used and nothing else is searched.
2. `PATH`, then the folder `dutchman` runs from. If several are found, the newest release is
   used.
3. The folders SolidCraft installs into: on Windows `Program Files`, `Program Files (x86)`
   and your per-user programs folder (`%LOCALAPPDATA%`), then the install folder the
   installer recorded in the registry; on macOS `SolidCraft*.app` in `/Applications` and
   `~/Applications`.
4. On Linux, a Flatpak install of SolidCraft (`io.tangencylabs.solidcraft`, or the older
   `ai.storyteller.solidcraft`), only when nothing above was found. A Flatpak puts no program
   on `PATH`, so Dutchman runs `flatpak run --command=solidcraft-cli` for you through a small
   launcher script it keeps in `~/.cache/dutchman/solidcraft-flatpak`, and checks filesystem permissions before handing files to the app. Checks use the
   app’s own cache for scratch files. Dutchman never grants filesystem access automatically. The search list shows this place as `Flatpak`.

Setting `DUTCHMAN_SOLIDCRAFT_SEARCH=none` turns off steps 2 to 4: only `SOLIDCRAFT_CLI` is used.
Scripts and tests use it to behave the same on every machine, whatever SolidCraft is installed.

A file you chose with **Choose solidcraft-cli…** in the SolidCraft version window is used
instead, until you press **Find automatically**; one that no longer answers as SolidCraft is
ignored. When nothing is found, that window lists the places that were searched. Opening it
searches again, so a SolidCraft installed (or slow to start) after Dutchman opened is picked
up without restarting. To set the variable on Windows, search for "environment variables" in
the Start menu, add `SOLIDCRAFT_CLI` as a user variable, and restart Dutchman.

Dutchman Convert (`dutchman-gui`) converts without a terminal. [How to use it](../README.md#how-to-use-it) shows it step by step.

## Converting

The window has three numbered steps, one under another, then a row with **Convert**.
**1. Add your designs** groups the ways to add: **From this computer** (**Add files…**,
**Add folder…**, **Check a folder**), **From a link** (the link field and **Add link**) and
**From Onshape** (**Connect Onshape**). **Clear** sits under the list of added designs.
**2. Choose where to save them** has **Save to**, the output folder (cut in the middle when
it is long), and **Choose…**. **3. Pick how to convert them** holds the conversion options,
each label before its control: **Preset**, **Advanced** (**Part positions**, **Up axis** and
the **Keep** checkboxes), **Output format**, **Existing files**, and **Checks**. Mechanical
designs and other designs use the same layout.

Open `dutchman-gui`, add design files, folders, or project ZIPs, and press
**Convert**. Convert stays visible while you scroll through settings or results. The
**Preset** selector starts at **Standard**:

- **Fast**: shape only, least memory.
- **Standard**: history, sketches, and joints; leaves history out if it would
  not fit in free memory.
- **Full**: everything, most memory.

Under **Advanced**, **Feature history**, **Sketches**, and **Joints** let you leave content
out of the selected preset. A changed checkbox makes the selector read **Custom (based on
Standard)** or **Custom (based on Full)**. Choosing a preset again resets these switches.
Fast already leaves all three out; choose Standard or Full to enable them. These choices
are remembered between launches. Older `import_only` settings restore with **Feature
history** unchecked and Standard as the base.

Queued files show **part.f3d needs about N GB of memory and about M min to convert.**
when an estimate is available. The folder has its own wrapping line with the full path
on hover. A folder or several files show one complete summary sentence: memory is the
highest per-file estimate, and total time sums the displayed per-file estimates. Hover over
the summary to read each file’s full estimate sentence. Files without estimates are excluded
from the summary. At wide window sizes, the folder and estimate share a wrapping row
to keep the default window’s controls in view. Estimates below 0.1 GB show **under 0.1 GB**,
and times below 60 seconds show **under a minute**, just as in the CLI. **M GB of memory free** appears
once when the machine's free memory can be read. On a Mac this counts memory the system can give back
(not in use by apps, system or compression), not only the few pages it keeps empty. These are estimates, not limits or promises; an unavailable estimate
leaves no label. For SolidWorks files with feature history on, the sentence ends with **The design history can need much more memory.** An estimate of five minutes or more, or of more than half the free memory
(8 GB when that is unknown), is shown in the warning color. Planning and estimation run in the
background.

Pressing Convert starts the conversion at once; there is no memory dialog. The estimate in the
file row and box comes from the file's size and can be far off either way, so it never
refuses or delays a conversion. Dutchman measures memory while it converts and stops with a
clear message if the computer really runs out. When the estimate was above free memory, the
result card's **memory** Info note says so. On x86-64 Linux, memory a finished step no longer
needs goes back to the computer while the conversion runs; other systems use their own memory
management. **Stop** starts no further file and ends the
isolated converter and its children promptly; it reads **Stopping…** until then, and that file shows
**Not started**. Preset descriptions appear on hover or keyboard
focus in the preset selector. The **Convert and check history even if memory is low** control
in Advanced stays.

Archive sizes are read in the background once; changing choices updates the figures without
reading the archive again.

When Standard leaves history out to fit in memory, its result card shows the
history Info message even with the full loss log collapsed. The original geometry is kept.

When a Fusion Base Feature holds its body as the design ends and later joins or cuts re-apply to it,
the card counts those features apart ("43 of 235 features rebuilt, 76 kept and re-applied to the
final body") and says "Base Feature 1 holds the body as the design ends. The features after it are
kept but re-apply to that body, so editing them may not change the shape."

When a history stops early and the source doesn't store its bodies at that point, the card counts
the features it couldn't check and names up to five of them: "The position and shape of 2 rebuilt
features (Extrude 1 and Hole 2) couldn't be checked against the original. The finished shape is the
original; compare those features with it before you edit them." The middle sentence is left out when
geometry, linked files, or placements are missing, or when features were re-applied to the final
body. The JSON report marks each such feature with `body_unchecked`.

A result card ends with how many rebuilt extrudes may use the wrong sketch region, such as "2
rebuilt extrudes may use the wrong sketch region; it couldn't be checked against the source."
They replay, but nothing proves they swept the right region; the JSON report marks each with
`profile_unverified`.

When a partial history replays but its bodies differ from what the source stores where the
history stops, the card says so and what to do, such as "The rebuilt features don't match the
original where the history stops (0 bodies where it has 1). The final shape is correct; check the
rebuilt features before editing them." In an assembly it gives how many parts. The JSON report has
the loss `history/body-mismatch`.

Each note on a result card leads with one plain sentence: what is missing or different and, when
there is something to do, what to do. Notes that change nothing you see (records STEP has no place
for or keeps as they are, an edge tolerance, a timeline folder, a placement statistic of nothing) are left out and not counted, and so is a note that is only
a count of nothing. **Details**, under the notes, holds the code and message Dutchman wrote for
each note listed above it, for a bug report. **Save the full log…** saves every note, including
those the card leaves out. A note Dutchman has no plain sentence for yet keeps its own words. When an
editable history was written without being checked, the card says what "unverified" means: SolidCraft
did not replay it and compare the result with the original shape, which is not a warning that it
is wrong; turn on **Check feature history in SolidCraft** and use **Add matching STEP** to check it.

Expanded **Losses** lists wrap long feature ids inside their result card. Ordinary text
wraps at spaces.

A converted design opens in SolidCraft from its card, in the SolidCraft the version pill shows
when you chose a `solidcraft-cli`: on macOS the `.app` that `solidcraft-cli` sits in (`open -a`),
on Linux the `solidcraft` app, AppImage, or Flatpak of the same install, on Windows the
`SolidCraft.exe` beside it. If that install has only the command-line tool, the card says so and
opens nothing. With no `solidcraft-cli` chosen it is the app that `SOLIDCRAFT_APP` names, else
`solidcraft` on `PATH` or beside Dutchman, else the system's app for `.sc` files, and the status
line says when the system's app was used. When an Inventor assembly's part
files are not found, its card names them: **Search a folder…** or **Find a file…** converts it
again, searching there too. The app follows the system's light or dark setting, or can be set to
Day or Night, and its **Output format** choice also offers a FreeCAD macro.

Before anything has converted, the results area says to add a design and press **Convert**, in
English or German. In the Fusion export window, a search that matches no design says so and
suggests clearing it or typing a shorter part of the name.

Below a result for a format we are still teaching Dutchman to read, the window may invite you to
help: it links the short test-file recipes and our Discord, for example "type /volunteer in our
Discord (https://discord.gg/yTcseBEdeu)". Both links open in your browser.

## SolidCraft version

The header’s SolidCraft status pill opens a small panel with **Target SolidCraft** and a
notice explaining when the installed SolidCraft is newer than Dutchman knows, too old
(before minor 0.18), or older and the selected target loses editable history. Only the last case suggests newer SolidCraft for more history;
0.44 patch 1 through 0.70 currently need no such notice. The notice never blocks conversion.
The pill shows the detected release, or **SolidCraft not found** with a download link in its
panel. **Advanced > SolidCraft version…** opens the same panel. Narrow windows show only
the version or **not found**, shorten **Update**, and put theme choices in a menu.
When space is limited, header controls sit on a second row below the title and version,
so Settings, the SolidCraft status, themes, problem reports, and updates stay reachable.
The logo stays level with the title at every window width.
Settings, the SolidCraft status, **Update**, **Donate**, and **Discord** share one button
shape and height, and the theme choices and **Report a problem** sit on the same line.
The header has **Donate** (opens the donate page at dutchmancad.xyz) and **Discord** (opens
the Discord invite) beside Settings; each only opens your browser. **Settings** has **Show the
Donate button** and **Show the Discord button**, both on by default, and the choice is saved.
For an installed release newer than known, the panel has an **Update Dutchman** button, which
opens the update window, when the update check already knows a newer Dutchman. Too-old releases have a
[Download SolidCraft](https://github.com/tangency-labs/solidcraft/releases) link.

**Choose solidcraft-cli…** in the panel picks the command-line tool that checks histories and
remembers it; **Find automatically** goes back to searching. A file that does not answer as
SolidCraft, or answers as a release older than 0.18.2, is refused with a message saying so. A
tool that is too slow to answer, as SolidCraft's can be the first time it runs, is refused with
"took too long to answer"; choose it again in a moment and it is asked again. Choosing the SolidCraft app uses the
`solidcraft-cli` beside it. Without one, the panel says so: on Windows, the single-file SolidCraft
download leaves it out, and the portable ZIP and the MSI installer include it.

Choose the target with the **Target SolidCraft** selector: it defaults to the found CLI's version, else the built-in default (currently 0.69), even when history checking is off. **Match installed SolidCraft (0.69 if none is found)** follows the detected installation (capped at the built-in default), or uses the default when none is found. The remaining choices, in order, are **SolidCraft 0.70 (newest)**, **SolidCraft 0.69**, and **Opens in SolidCraft 0.25 and newer**. The last choice targets the older compatible format and keeps supported FreeCAD helices as editable coils.

History checking stays on by default. Before a SolidCraft rebuild, Dutchman compares the
memory needed for a second build with free memory, using what the design holds after
reading. If it will not fit, conversion still succeeds: the original shape stays visible,
retained editable history stays hidden and unverified, and the card and report say
**History check skipped: needs about N GB, M GB free**. Other designs are checked normally.

Turning **Check feature history in SolidCraft** off stays off. Advanced also offers
**Convert and check history even if memory is low**, the equivalent of CLI
`--no-memory-check`. This forces the requested work and can run out of memory; it does
not turn checking back on when you switched it off. The override lasts for the current
app run. Automatic part preparation uses at most two workers, with fewer when a detailed
part's temporary peak or the retained preparation queue would consume free memory.
Small imports avoid extra preparation workers.

The window opens where and at the size it was last closed. A saved size smaller than the
app's minimum, 520 by 420 points, is ignored, and the window opens at its default size instead.

Versions up to 0.4.0 opened at 760 by 680 points, which shows one column with no **Results**, and
restored that size on every start. Dutchman marks the saved window state it writes with
`window_layout`. A saved state with no mark and a width under 1100 points is the old default, so
the window opens at the default size once, and keeps any size you choose after that.

With no saved size, the window opens centered at 1280 by 800 points, or 90% of the screen where
that is smaller, which fits the whole main screen with the **Advanced** choices open and nothing
scrolled. From 1100 points wide, steps 1 to 3 stand in a left column, with
**Is there a problem? Is something missing?** in the room under them, and **Results** in a right
column. Results that do not fit scroll inside their own column, the left column scrolls on to
the report panel when the window is short, and a long list of designs scrolls inside step 1;
the rest of the screen stays in place. Below 1100 points the main screen is one column,
the three steps, **Results**, then the report panel, and scrolls as one page
(down to the 520 point minimum).

## Reporting a problem

The window's title and top row show its version beside **Dutchman Convert**, for example
**v0.2.6**; a nightly shows its nightly version. `dutchman-gui --version` and
`dutchman-gui --help` print and exit without opening a window (on Windows, read the version
with `dutchman --version`).

**Is there a problem? Is something missing?** is always in the window: at the bottom left,
under the steps, in a wide window. With one result and compact output controls, it
sits directly below the steps; it stays visible with several results or expanded choices.
In a narrow window, a compact bar above **Convert** keeps the question and **Report a problem…**
visible. With a result selected, the button says **Report this design…**. Click it to scroll to
the full panel and its three numbered cards at the end of the page; you can also scroll there
yourself. The route is there before a run, while files convert, and after, whatever the cards
say: Dutchman never
decides for you that a result has no problem. **Report a problem**, at the top right beside
the **System / Day / Night** theme switch, brings the same panel into view.
For a drawing whose sheets are not read yet, the panel's first line names the app from the file's
format, for example "Dutchman doesn't read Inventor drawings yet. If you can share the file, these steps send it privately; you don't have to:".

The panel is about one file: the first that needs attention, or the one chosen. With several
results, **About** chooses another; **Report this file…** on any finished card chooses that
card's file and brings the panel into view. Its numbered cards are the way to reach us, Discord
first:

1. **Join our Discord**: **Open invite** opens the invite. Already in? Skip this step.
2. **DM Dutchy**: **Copy and open DM** copies a message and opens Dutchy's DM. A file within
   Discord's upload limit is dragged in, and its folder opens for that; for a larger one, Dutchy
   replies with a private upload link. See
   [Send the file privately](troubleshooting.md#send-the-file-privately).
3. **Please add a STEP export**: advice, not a button. A STEP export of the same design lets us
   check every part. It is left out for a STEP file.

Each card says on itself what its button did, for example "Copied. Paste it into the DM, say
what's wrong, then drag the file in." The copied message says what happened, then has one line
of details for Dutchy, then a last line for your own words:

```text
Dutchman converted my file, but something is wrong or missing.
Details for Dutchy: Dutchman 0.3.0 couldn't convert my file. Error: converted-with-problem. Report id: <id>. Size: 0.1 MB. STEP: unknown. Run log: <log name>. It contains no names or contents from the design.
What's wrong or missing:
```

The details line keeps its fixed wording so Dutchy's automatic upload links work. A failed
file's message is that details line, with its error code, then "Anything else we should know:".
Before any file has finished, or while one is still converting, the message names only the
version and how long it has been running.

A row starting with the small label **Not on Discord?** and holding **File a GitHub issue ↗** and, last, **Review and send report** sits directly below the three steps.
While the file is still converting the cloud button is greyed out and says "Available when this
file finishes". **Review and send report** opens the review for a direct upload to the cloud inbox; nothing is sent
until you review it and click Send. **File a GitHub issue ↗** is the public backup. It opens the
[A file didn't convert](https://github.com/dutchman-cad/dutchman/issues/new?template=file-did-not-convert.yml)
form in your browser with Dutchman's version, your system and the error's stage, upstream and
code filled in, and copies the file's anonymous report, which names no file and no folder.
Paste it into the form's **Anonymous report for this file** box and read it before you submit.
Never attach the design; a link to a file that is already public is welcome. The link stays
under 2,000 characters so GitHub opens it while you are signed in. For converted files, the
form says that the result is wrong and asks what differs from the original. With no finished
file, it opens the empty form.

**More** offers **Ask your AI
about this file**, and, for a failed file, **Diagnose this file**. The review opens in the panel,
under its steps, not in another window. **Send the whole file privately** in it goes back to the
steps; with a saved bundle, **Send this bundle privately** makes the DM step show the bundle's
folder instead of the original's. The panel names the selected bundle and uses its size
for the same drag-or-upload-link route that the copied DM uses. **Get updates on Discord** copies a claim code to paste on its
own in Dutchy's DM, after joining the server.

Each result card shows its run's log path as a small "Run log:" line (hover it for the whole path),
then **Show this run's log** and **Copy log to…**, available when
the run ends. Show selects that file on Windows and macOS, or opens its folder on Linux.
Copy lets you save it elsewhere,
using the same filename by default. Every card in a batch uses the same log; retries keep
the other cards linked to their original run.

Log names include UTC date and time, Dutchman version, and result, for example
`2026-11-02_163710_dutchman-0.2.6_failed.jsonl`. A live or crashed run keeps `running`;
completed runs use `converted`, `failed`, or `stopped`. **Open diagnostics folder** opens the
folder containing the newest 50 logs, including older time-only names.

**Review and send report** names this run's log automatically and lets you show or copy it.
The log contains no names or contents from the design. Send uploads only the summary or
bundle described in that review; the log stays local. The copied Discord DM names the same
log so you can attach it without guessing which file belongs to the run. An older log's
version is shown as an advisory notice, such as "This log is from Dutchman 0.2.5; this is
0.2.6." It never blocks conversion.

For a completed batch, **Send these N files privately** opens one review of the
problem files only. It lists each source attachment and the exact summary metadata.
Nothing is sent before **Send**. Send uploads each summary and original source through
the same cloud report inbox, with per-file sending, sent, too-large, or failure results.
The same request and attachment limits apply. Too-large files are named in the review;
use the original file with the private-send card's DM/upload-link route instead.
There is no automatic summary-only substitution. The review explains that uploads go privately
to us, logs stay on this computer, and the files are never used as public tests.

The batch group headings and private-send entry button follow the app language override
(`DUTCHMAN_LANGUAGE=de` for German). CI screenshot comparisons cover both languages
at 1280×800 in day and night themes. Private review captures show the heading,
consent and first file at the top, then scroll to show Send and Cancel at the bottom.

Onshape result cards also offer **Show bundle** and **Send to Dutchman**. The fetched
`.onshape-bundle` stays beside the `.sc` with the same base name after the app closes,
including when you opened the document by pasting or dropping its link. It is named after
the design, `<document name> - <tab name>.onshape-bundle`, and the result row shows that
name while the fetch runs. **Show bundle**
reveals the source archive in Finder or Explorer. **Send to Dutchman** opens the existing
report review with that archive attached; **Send** uploads it privately. The private-send
card uses the original archive when the report upload is too large.
To share a document with us, send the .onshape-bundle; never send your keys.

Descriptions are not supported in the anonymous report envelope yet. Describe what is
wrong in the private DM or GitHub form, leaving out private names and paths. Converted
summaries group by the first recorded stop, using the signature
`converted-with-problem: <stage>/<upstream>/<code or feature kind>`. These are short
diagnostic categories, without file or feature names, numbers, paths, or IDs. When no
usable stop is recorded, the signature stays `converted-with-problem`. Summaries contain no design geometry;
they never reuse an earlier failure's bundle. The review shows the exact metadata,
including sharing choices, and nothing is sent until **Send** is clicked.

Partial history says **Partly converted**; geometry-only or flattened results say
**Converted, no history**, in amber. Full history keeps **Converted** in green unless
degraded content needs review. Errors that name a web address show it as a link.
**Diagnose this file** narrows reproducible conversion failures, not visual problems in a
converted result; its window opens below the top row. **Add matching STEP** can check a converted file locally against an export.

The panel takes the invite, the limits, and the message from a small policy built into the app.
Once a day at most, where update checks run, the app reads a newer copy from
<https://dutchmancad.xyz/report-policy.json> in the background. The request says nothing
about your files. `DUTCHMAN_UPDATE_CHECK=0`, turning off automatic update checks, and source
builds all stop it, and the built-in copy is used.

Right-click the report panel's heading and choose **Copy report** to copy the selected
file's complete text report, including all loss notes. This is the same text that
`dutchman convert --log FILE` writes. Reports can contain private file names and paths;
review the text before sharing it.

## Provided as is, and your files

The bottom of the main window says: "Dutchman is in active development and provided as is. Keep a
copy of your designs somewhere else, just in case." **More** opens this section.

- Dutchman is provided as is, without warranty, under the Apache-2.0 license (see `LICENSE`).
  Dutchman is in active development, and there is a small chance that something goes wrong.
- Dutchman only reads your original files. It never changes them.
- Converted files are written to the output folder you choose, as new `.sc` designs and reports.
  Dutchman never replaces your original files with them. **Replace designs already in the output
  folder** (on by default) lets a new conversion replace an earlier converted copy of the same
  design there, so choose an output folder that holds no files of your own, or untick it.
- Keep a backup of your designs somewhere else, just in case.

## Updates

Release builds run one combined update check at startup and hourly. One **Updates available**
window lists Dutchman, the Electronics module, the CAD Lifeboat app (when it is installed),
and newer supported SolidCraft releases. Each row shows installed and available versions and a
short release summary. All items start checked. **Update selected** installs the module and
the CAD Lifeboat app first, then opens Dutchman's package confirmation; the restart happens
at the end.
Versions are ordered by semver with pre-releases: `0.2.0-rc.1 < 0.2.0-rc.2 < 0.2.0 < 0.2.1`.
A release candidate build reports `X.Y.Z-rc.N` (its Updates row and `dutchman --version`), so it
is offered the final `X.Y.Z`; a nightly (`X.Y.Z-nightly.<commit>`) is too. Only final releases
are ever offered, to anyone: the app, the Electronics module and CAD Lifeboat have no channel
for candidates.
SolidCraft opens its releases page. While Dutchman's default SolidCraft (currently 0.69) is
older than the newest supported release (0.70), the default is the recommended version: a
SolidCraft on it, at any patch, shows **Up to date (0.69 is the recommended version)** in
Settings and gets no update offer, and an older SolidCraft is offered 0.69, not 0.70. A
SolidCraft already on the newest release is supported and shows **Up to date**. When the
default and the newest release match again, any older SolidCraft is offered the newest. Offers wait until conversions, diagnosis, and Fusion exports
finish. While installation runs, new conversions and exports wait. **Remind me later** waits three days; **Skip these versions** remembers each item and
version separately. A newer version is eligible again.

Closing the update prompt or pressing Escape dismisses it without skipping versions or
setting a reminder. The offers remain available in Settings.

**Settings > Updates** shows the same results, skipped versions and errors. **Check now**
requests a combined pass. A source that cannot be reached does not hide other updates.

The **CAD Lifeboat** row (with the gray note "Fusion and Onshape export") is the CAD Lifeboat
app, not its Fusion add-in: the app installs and updates the add-in itself, so Dutchman never
updates the add-in from this window. The row appears only where the app is installed, and its
version and release notes come from the app's own GitHub releases. Dutchman finds the
installed version in the app's record on each system: the uninstall entry on Windows, the
app's `Info.plist` on macOS, the package list for the `.deb` on Linux, or, for an AppImage, the
version in its file name (in `~/Applications`, `~/.local/bin`, `~/AppImages` or `~/Downloads`).
If the app is installed but records no readable version, the row says "Installed" and offers
nothing, because there is nothing to compare. **Update** downloads the installer for how the
app was installed (`.msi` or `-setup.exe` on Windows, `.dmg` on macOS, `.deb` or `.AppImage`
on Linux), checks it against the release's `SHA256SUMS`, and runs it: the Windows installers
run on their own, the AppImage is replaced beside the old file, and the macOS disk image and
the Linux package open in Finder or your software installer for you to finish.

### Export from Fusion and CAD Lifeboat

**Export from Fusion…** works through the Fusion exporter, an add-in inside Fusion that the CAD
Lifeboat app sets up. While waiting, Dutchman checks for CAD Lifeboat at most every 30 seconds
and reads the Add-Ins folder every three seconds. While no exporter is running, the window says so and offers:

- **Install CAD Lifeboat** when the app is not installed. It downloads the installer for your
  computer from CAD Lifeboat's latest release, checks it against the release's `SHA256SUMS`,
  runs it, and opens CAD Lifeboat. On macOS it opens the disk image for you to drag the app to
  Applications. The window shows progress and any failure, with a link to CAD Lifeboat's
  download page.
- **Open CAD Lifeboat** when it is installed. Its Fusion section sets up the add-in.

If Fusion has not taken the job after a few seconds, the window says how to switch the add-in on in
Fusion (Shift+S, FusionBulkExport, Run) and reminds you to close any open Fusion dialog.

Dutchman no longer downloads or installs the exporter, and Settings > Updates has no exporter
row. An exporter you put in Fusion's Add-Ins folder by hand still works for exports. See
[Fusion conversion](fusion.md#set-up-export-from-fusion-with-cad-lifeboat).

Homebrew and Scoop installations offer **Update with Homebrew** or **Update with Scoop**.
Homebrew runs `brew update` followed by `brew upgrade --cask dutchman-cad/tap/dutchman-convert`
(or `brew upgrade dutchman-cad/tap/dutchman` for the formula), with
`HOMEBREW_NO_AUTO_UPDATE=1` for the upgrade. The window shows progress and the last 12 output
lines. Closing the update window keeps Homebrew running; reopening it shows the same progress.
After success, **Restart Dutchman** opens the installed app and closes this copy. Homebrew can
replace the running app on macOS.

Scoop needs Dutchman to close before Windows can replace its executable. **Update with Scoop**
first explains the hand-off; **Update and restart** confirms it, and **Cancel** leaves the app
open. A detached, hidden PowerShell helper waits up to two minutes for Dutchman to exit, runs
`scoop update` then `scoop update dutchman` for the `dutchman-cad/dutchman` package, and opens
Dutchman from its Scoop shim whether the update succeeds or fails. Settings save on normal
close. Finish active conversions before confirming. Output goes to
`%LOCALAPPDATA%\Dutchman\diagnostics\scoop-update.log`. On the next start, a failed or
incomplete result opens the update window with its error, output tail, and **Copy command**;
the log is consumed once and deleted. Success opens no update window.

Windows copies have two update paths, using the versioned package and its `.sha256` from
the same stable release. Nothing changes until the SHA-256 matches; a failed download or
checksum check deletes the download and leaves the installed copy untouched. **Download**
remains available for a manual install.
The release check and the Windows and AppImage downloads give up on their own: up to 15 seconds
for the host-name lookup and then up to 15 seconds for each connection attempt, and 30 seconds
without a single byte arriving. The release check, the API fallback and the checksum file also
have 20 seconds in total; each package download has a 30-minute deadline across redirects,
including a connection that keeps sending tiny amounts of data. The window reports the current
download or verification/preparation stage every three seconds, with elapsed time. The Homebrew and Scoop hand-offs run those tools, which are only bounded
by the 15-minute limit on their commands.
Behind a firewall that blocks `github.com` or its download hosts, the update then stops with a
plain message, leaves the installed copy untouched, and offers **Try
again** and **Download manually**. Nothing retries by itself, and
Dutchman can be closed while a download is still running.

- **MSI: Install (closes Dutchman).** Detection requires the running executable at
  `%LOCALAPPDATA%\Programs\Dutchman\dutchman-gui.exe` and a matching `InstallDir` string in
  `HKCU\Software\Dutchman CAD\Dutchman Convert`, written by the MSI. Paths are compared
  without case, separator, trailing separator, or Windows extended-prefix differences.
  After download and verification, the install window reopens if hidden. Dutchman asks
  before closing if conversions are running:
  **Finish files and install** stops new files from starting, lets active files finish,
  then closes and installs. If the files finish before you answer, **Close and install**
  still asks for your confirmation. **Cancel install** deletes the prepared download and
  keeps Dutchman open; a queue already asked to stop stays stopped. New conversions wait
  while the installer is being prepared. Close an open diagnosis window after it finishes.
  With no running conversions, Dutchman closes normally so settings save. A detached
  PowerShell helper waits for the process to exit, runs `msiexec /i <file> /qb /norestart`
  without administrator rights, and restarts Dutchman after the installer finishes.
  Its verbose log is `%LOCALAPPDATA%\Dutchman\diagnostics\msi-update.log`. The helper
  waits up to two minutes for exit and up to 15 minutes for installation, including any
  permission prompt. While installing it writes a waiting message to the log every three seconds. Failed or
  incomplete installations show the log location on the next start. Uninstall keeps settings and logs.
- **Portable ZIP: Update now.** When neither MSI nor Scoop identifies the copy, all three
  release programs beside the Windows executable identify a portable folder. Dutchman
  downloads and verifies the ZIP, stages all three programs and bundled guidance on the
  install volume, renames each file the package lists (the three programs and the files under
  `docs`, `skills`, and `AGENTS.md`) to `<name>.dutchman-old`, and puts the new files beside
  them. Your own files, including other files inside `docs` or `skills`, are never moved.
  If replacement fails, it attempts to restore the originals and explains any recovery
  needed. The running app keeps working; **Restart now** becomes available once conversions
  finish. A detached helper waits for this copy to exit before opening the updated app.
  The backups are recorded in `.dutchman-update-state`; the next start deletes exactly those
  and nothing else, so your own `.old` files stay. A folder without write access offers the manual
  download fallback. Other Windows copies keep **Download**.

On Linux, **Update now** replaces an AppImage only when this Dutchman is running from it
(`APPIMAGE` names the Dutchman file and the running program lives inside its `APPDIR`
mount). An `APPIMAGE` inherited from another app's terminal is ignored and Dutchman offers
the download.

Scoop and Homebrew retain their package-manager paths. macOS and Linux downloads are unchanged.

No package-manager commands run until confirmed. Missing commands, failed commands, and a
15-minute update timeout retain the copy-command fallback. **Copy command** remains a
secondary action for both package managers; close Dutchman before running it with Scoop.
**Skip this version** hides that release; **Remind me later** hides updates for three days.
These choices persist in the desktop settings. **Settings** offers **Check for updates
automatically** (on by default) and **Check now**, which also shows skipped releases.
`DUTCHMAN_UPDATE_CHECK=0` disables all checks, including **Check now**. Builds from source
never check; only release-workflow builds enable this feature.

### Electronics module updates

Settings separates **Updates** from **Header buttons**. Each source has the same row: its
bold name and installed → available versions on the left, the release summary in the middle,
and its own **Update** and **Skip** buttons on the right, or its installed version and
**Up to date**. The update window keeps each checkbox level with the first line of the summary.
A summary is the release notes' first sentence, or their whole first paragraph when that is
short; it is always shown in full over as many lines as it needs, never cut or ellipsized, and
the complete notes are on hover. A generic message appears only when notes are absent. Rows
stack their buttons only when the panel is too narrow.
The automatic-check checkbox shares a row with **Check now**, and **Show buttons:** groups
the **Donate** and **Discord** checkboxes on one row. The Electronics installed
version's tooltip names its origin (included or your modules folder). The Settings
availability dot follows the shared module offer. The CAD Lifeboat app appears in both
Settings and the update window on every system where it is installed.

The update window's title-bar × and Escape close it without choosing an action. Its restart
line appears only while Dutchman itself is selected: “Dutchman restarts at the end to finish
its own update.” Module-only and CAD Lifeboat-only selections do not show that line.

The Electronics module is checked automatically under the same **Check for updates
automatically** switch as Dutchman. Module replacements go to your modules folder, preserving
the included copy. Downloads are verified before replacement. Errors appear in Settings.

### Community modules

**Settings > Community modules** is a section that stays closed until you open it. Opening it
(or pressing a button in it) is the only thing that fetches the [list of community
modules](modules.md#community-modules). It starts closed on every run, whatever it was when you
last closed the app, and nothing is fetched when Settings opens. The saved copy of the list is
only read from disk, and only when you open the section. It uses the same code as `dutchman module list`,
`install`, and `remove`, so the two always agree.

The section starts with one line: these are programs other people made, each can do anything you
can do on this computer, and we don't maintain them. A search field narrows the list by name,
author, description, or a file type it reads or writes. Each module shows its name, author,
standing (**Official**, **Community**, or **Unverified**), version, what it reads and writes, its
description, a link to its repository, and one of:

- **Install** for a module you don't have.
- **Update**, with **Remove**, for one you installed that has a newer version on the list.
- **Remove** for one you installed.
- The reason there is no button: it needs a different version of Dutchman, there is no download
  for this computer yet, it was withdrawn, or only the saved copy of the list is available (an
  install needs the current list, as on the command line).

Installed modules that aren't on the list come after the list; one of them that we installed has
**Remove**. An installed module the list withdrew gets a warning that names it above the list
and its reason on its row, and can only be removed.
When the list shown is the saved copy, the section says how old it is and why. With
`DUTCHMAN_NO_DOWNLOADS` set it says downloads are turned off and shows the saved copy, **Check
again** is off, and nothing can be installed or updated.

**Install** and **Update** first check the module against the current list, then open a question
with the same facts and warning the command line prints: who made it, its repository, license,
standing, what it reads and writes, the download size, and that it is a full program that can do
anything you can do on this computer, that we don't maintain it, and that we haven't done a
security review. Nothing is downloaded until you agree. The question starts with the focus on
**Cancel**, so Enter and Escape both leave things as they are, and the focus goes back to the
button that opened it (or to its row when that button is gone). **Remove** asks once too. The
download size is shown in MB.

Getting the list, installing, and removing run in the background, one at a time; the window keeps
working and a second click does nothing until the first piece of work is done. Closing Settings
or the app in the middle leaves no half-installed module: a program is checked, and then put in
place in one step. A failed install says why and keeps what you had.

A program in your modules folder that Dutchman didn't install, or that changed since, has no
button. Replacing or removing it needs `--force`, which the app doesn't offer, so the row names
the command instead. To replace one, run `dutchman module install NAME --force`. To remove one,
run `dutchman module remove NAME --force`. An update to an installed module needs
`--force` on the command line when we didn't install it. The Electronics module keeps its own updater, in **Updates**.

## Privacy

The first time the app starts it asks whether to send daily conversion counts: formats and
outcomes with rough sizes and times. The question says that Dutchman never sends your files,
file names, paths, or design content. Sharing is off unless you choose **Send daily conversion
counts**; **No thanks** keeps it off for good, and **Settings** opens **Settings > Privacy**.
Nothing is counted or sent before you say yes, and closing the question leaves it for the next
start.

**Settings > Privacy** has the **Send daily conversion counts** switch, **Show the pending
report** (the exact JSON Dutchman would send next) and **Reset ID** (a new random ID, and the
counts not sent yet are deleted). Turning the switch off stops sending at once and deletes the
counts not sent yet. When `DO_NOT_TRACK`, `DUTCHMAN_NO_TELEMETRY` or an administrator's policy
file turns sharing off, the switch is greyed out and says which one. Counts are sent after the
day's first conversions, then at most every six hours, never while something is converting
and never when Dutchman quits; **Check for updates automatically** off or `DUTCHMAN_UPDATE_CHECK=0`
stops the sending. If Dutchman's service cannot be reached, nothing is shown and the counts
wait for a later send. Builds from source never count or send. [Privacy and network
traffic](privacy.md) lists every field that is sent, where it goes, how long it is kept, and
everything else Dutchman sends or fetches.

## Installing it

On macOS it comes as **Dutchman Convert.app** in a disk image: open it and drag it onto Applications in the window that appears (see
[opening it the first time](install.md#opening-the-app-the-first-time): approve it once
and the commands inside it run too). It ships in the
release archives beside `dutchman`, or build it from source with Rust 1.89 or newer:

```sh
cargo install --git https://github.com/dutchman-cad/dutchman dutchman-gui
```

On macOS, let SolidCraft itself run once before the first check: open SolidCraft from
Applications, click **Done** when macOS stops it, then click **Open Anyway** in **System
Settings > Privacy & Security**, the same steps as for Dutchman Convert. Dutchman reads the
app's quarantine attribute and its user-approved flag without changing them. The desktop app
retries a blocked check when its window regains focus or you start a conversion.

On Linux it needs a desktop session (X11 or Wayland with OpenGL); the file dialogs use the
desktop portal, reached through the system's libdbus, and dropping files works without it.

## What the update check sends

For the Dutchman item in direct downloads, MSI installations, and portable Windows ZIP
copies, each pass sends an HTTPS GET to
`https://github.com/dutchman-cad/dutchman/releases.atom` with
`User-Agent: Dutchman-update-check/<version>` and, on repeat checks, `If-None-Match`
containing that endpoint's saved ETag. A 304 response reuses the validated cached body.
If the feed cannot be read, the check tries
`https://api.github.com/repos/dutchman-cad/dutchman/releases/latest` instead.
A newer version in a readable feed needs no API request during the check.

The Windows app item fetches no package-manager metadata. The other items in the combined
pass have their own public endpoints, listed below. Clicking **Install (closes Dutchman)** additionally fetches:

- `https://github.com/dutchman-cad/dutchman/releases/download/vX.Y.Z/dutchman-X.Y.Z-x86_64-pc-windows-msvc.msi.sha256`
- `https://github.com/dutchman-cad/dutchman/releases/download/vX.Y.Z/dutchman-X.Y.Z-x86_64-pc-windows-msvc.msi`

Clicking **Update now** in a portable ZIP copy additionally fetches:

- `https://github.com/dutchman-cad/dutchman/releases/download/vX.Y.Z/dutchman-X.Y.Z-x86_64-pc-windows-msvc.zip.sha256`
- `https://github.com/dutchman-cad/dutchman/releases/download/vX.Y.Z/dutchman-X.Y.Z-x86_64-pc-windows-msvc.zip`

These are the offered stable release's published checksums and packages. All four asset
requests use the same User-Agent, without an ETag. Each download follows at most five redirects,
only over HTTPS to this repository's GitHub release-download path,
`release-assets.githubusercontent.com`, or `objects.githubusercontent.com`. Checksums are
limited to 4 KiB, packages to 512 MiB, and selected ZIP contents to 512 MiB across at most
1,000 archive entries. No other URL is fetched by these Windows app installation paths. Installing,
swapping, cleanup, and **Restart now** make no additional update requests.

For package-manager installations, the hourly check first sends an HTTPS GET to exactly one
of these public package files, using the same User-Agent and a conditional `If-None-Match`
header with that file's ETag:

- Homebrew cask: `https://raw.githubusercontent.com/dutchman-cad/homebrew-tap/main/Casks/dutchman-convert.rb`
- Homebrew formula: `https://raw.githubusercontent.com/dutchman-cad/homebrew-tap/main/Formula/dutchman.rb`
- Scoop: `https://raw.githubusercontent.com/dutchman-cad/scoop-bucket/main/bucket/dutchman.json`

Package metadata and the release feed have separate conditional caches. The pass reads the
package version and the feed, reusing validated bodies on 304 responses. It offers only a
newer stable version available through that package manager and uses matching feed notes
when present; otherwise the app confirmation links to the release page. Package metadata
failures retry later without offering a feed-only app update.

The same pass checks these release manifests where their items apply:

- Electronics module: `https://github.com/dutchman-cad/dutchman-electronics/releases/latest/download/release.json`
- CAD Lifeboat app (where installed): `https://api.github.com/repos/cad-lifeboat/lifeboat/releases/latest`, and the release's `SHA256SUMS`

It also refreshes `https://dutchmancad.xyz/report-policy.json` when the daily refresh is due.
These endpoints have separate conditional caches too. Selecting a module or CAD Lifeboat update
additionally downloads its verified release file. SolidCraft comparison uses
the locally detected version and Dutchman's built-in supported version; its item opens the
public releases page instead of installing anything.

These update-check requests send no cookies, identifiers, usage data, file names, paths, or
file contents. Clicking **Update with Homebrew** or confirming **Update with Scoop** runs
that package manager, which contacts its own configured package sources and download hosts
using its own network and privacy settings. The contacted servers see the connecting IP
address, ordinary HTTPS request metadata, the app version in the User-Agent, and any ETag
they returned earlier. Clicking **Download** opens
the release asset or page in the default browser, under that browser's privacy settings.

## Diagnose a failed file

Choose **Diagnose this file** on a failed conversion card. The wizard runs the same local
narrowing as `dutchman diagnose --narrow`, showing numbered steps and feature progress.
Its checkpoint and reports live beside the source, in `<filename>.diagnosis/diagnose`.
After a crash or restart, choose the action for that same file again to resume. An open
wizard also has **Resume diagnosis** to rerun from its checkpoint.

Follow the recipe for your CAD program, then choose **Check my small file** and pick the
new file. The result says whether it fails the same way, converts fine, or differs.
**Make the report** becomes available after a matching or explicitly broad check. It writes
a local ZIP containing the small file, its signature and anonymous.json. **Open diagnosis
folder** lets you review it. The ZIP contains geometry; share it only if you are free to
share that small file. Nothing is sent by the wizard.

## Check a folder and matching STEP

Use **Check a folder** to run local folder diagnosis with concurrent-design and total
memory controls. Completed folder checks resume on the next run. Results and converted
designs are kept in a sibling `(Doctor)` folder. Only the top-level `report.json` is
anonymous; keep all other output private. **Add matching STEP** on a result card opens
local checking for that file. A same-name STEP is shown automatically; choose another
export if needed, set a numbered report target, then click **Start local checks**.
Comparisons are advisory measurements, not a rendered visual proof. Nothing is sent.

When the installed SolidCraft CLI supports snapshots, flagged comparisons show stored
source and matching STEP or converted geometry side by side. These are whole-design
views. On a file check, click **Target part N** to save the report target. Comparison
body numbers still need local resolution to the correct assembly part.

**Review and send report**, in **Is there a problem? Is something missing?**,
reviews the part roles and exact sizes; bundles contain geometry. The public-test permission is
separate and unticked. Extraction is not supported yet: choose anonymous summary, or send the
whole file privately with the panel's Discord steps. Send/retry always requires a click. If the endpoint does
not answer, the report remains in the output folder under `reports/<id>`.

## Assembly placements

Open **Advanced → Part positions** to choose:

- **Smart** (default): accept current poses only when touching joints close, geometry fits
  within first-placement assembly bounds grown by 10%, and repeated inserted designs move
  together. Keep first placements when a check cannot be established.
- **As last shown in the original program**: use current poses where available, then first placements.
  The desktop app names the program (for example **As Inventor last showed them**) when
  every queued design comes from one.
  Current poses can be stale when a bound displayed pose is unavailable.
- **As first placed**: place parts where they were first placed, ignoring later moves.

The choice is remembered. **As first placed** restores the old placement choice. Joints work
from the selected placements. The report's Info note counts the placement rules and explains
Smart's fallbacks. Smart and **As last shown in the original program** first use decoder-bound saved-scene
displayed poses when available, without the current-pose guards. Ambiguous and unbound
scene rows do not select placements; older decoders can omit the arena.

Settings shows **Electronics module** with the program path, or “not found” and the
search order: beside Dutchman, the per-user modules folder, then PATH. This text is read-only.

SolidCraft can open a converted design's actions directly in Dutchman:
[Set up Send to App](send-to-app.md).


When Dutchman Sync is installed, **Keep this folder up to date** starts the helper
when switched on, including when it was stopped. Switching off saves the folder
setting. Quitting Sync turns the switch off within a second. **About Dutchman Sync**, beside
the switch, opens the [Dutchman Sync](keep-up-to-date.md#dutchman-sync) page of the guide in
your browser.
After one file converts to a design, its card offers **Keep it up to date** (with the line "Will
you keep editing this file? Dutchman Sync converts it again whenever it changes."), which opens
Dutchman Sync with that file's folder and the output folder already added.
Sync's first-run source/output picker closes after **Start** and shows a notification.
Open its status window from the tray or launcher. At startup, Auto-update off leaves
sources alone; Auto-update on prepares only sources without an output.
See [Keep a converted design up to date](keep-up-to-date.md).
On macOS, the replaced file goes to the Trash without asking for Finder access.
If moving it to the Trash fails, or `DUTCHMAN_NO_TRASH` is set, it stays beside
the new file as `name.replaced-<time>.sc`.

Circuit board results say **Converted** in green and describe the layers and part count listed by the electronics module. They do not offer **Add matching STEP** or a feature-history warning.

Onshape result cards also offer **Save STEP** beside **Show bundle**. This saves the
STEP already captured in the bundle without contacting Onshape. The dialog starts
beside the bundle and confirms replacement; sketch-only Part Studios have no STEP.

In **Connect Onshape**, below the link field, select **Also fetch an assembly STEP for assembly
links (uses 2 to 22 more API calls, depending on how long Onshape takes)**, initially off and
remembered in GUI settings. **Open** starts fetching immediately. The option applies only when
the fetched document is an assembly; its tooltip explains extra polling. This STEP stays beside
the bundle and is not converted.

Fetched Onshape sources already stay beside the converted output in this version:
the GUI also keeps their captured STEP beside the bundle. Existing STEP files are
preserved; use **Save STEP** to choose another location or confirm replacement.
The Add files dialog lists formats from Dutchman’s format table and the installed
electronics module, including KiCad and Altium boards. Its Drawings filter also
includes FreeCAD documents containing TechDraw pages.

Update failure cards state what happened, with recovery actions on their buttons. The
release-check headline is “Could not check for updates.”; its **Retry** and **Download page**
buttons provide the next step. Standalone errors and logs retain recovery instructions.

SolidCraft checking keeps the running progress bar below full until conversion finishes.
Measured estimate uncertainty is displayed as a range. When checking time cannot be
estimated, the conversion estimate excludes it: the check runs afterward and shows its
elapsed time. Turn off **Check feature history in SolidCraft** to skip checking.
The GUI screenshot workflow covers the Dutchman Sync first-screen explanation and the
post-conversion offer in English and German at 1280×800, in Day and Night themes.
Its artifacts include side-by-side language comparisons for checking text fit.

Files written for the default SolidCraft 0.69 target need SolidCraft 0.69 or newer to open. The newest known release is 0.70. Where Dutchman finds an older installation it writes for that release; for a SolidCraft it can't find, select the target, for example with `--solidcraft 0.60`. [What an older SolidCraft gets](guide.md#with-a-solidcraft-older-than-069). In the desktop app, choose **Match installed SolidCraft (0.69 if none is found)** in the **Target SolidCraft** selector. An installed release older than the selected target gets a warning to update or choose an older target.

Memory ranges whose lower end rounds to zero say **up to 1.8 GB**
(**bis zu 1,8 GB** in German), rather than starting at 0.0 GB.
Decimal commas apply only to numeric estimates; design names and extensions stay unchanged.
