# Working a SolidWorks issue with an AI agent

For the SolidWorks sub-issues of [#866](https://github.com/dutchman-cad/dutchman/issues/866).
Read [AGENTS.md](../../AGENTS.md) first: it has the build, the checks, and the pull-request rules.
This page adds what is specific to SolidWorks.

## Where the work splits

Open a pull request when you're ready; for a bigger change, a short comment on the issue first
helps avoid duplicate work (it isn't a reservation).

cadmpeg reads the file; Dutchman maps what cadmpeg read onto SolidCraft. Dutchman already
converts SolidWorks parts and assemblies: the geometry and placed parts come through, and the
history stays editable up to the first feature it can't map ([docs/sldprt.md](../sldprt.md)).
Almost every remaining gap starts in cadmpeg, where a feature's inputs (its profile, face,
edges, seeds, sections, or path) aren't bound yet. Never read SolidWorks bytes in Dutchman: that
belongs in cadmpeg's `cadmpeg-codec-sldprt` (its spec is
[`docs/formats/sldprt.md`](https://github.com/cadmpeg/cadmpeg/blob/main/docs/formats/sldprt.md),
open questions in
[`docs/formats/sldprt-open-items.md`](https://github.com/cadmpeg/cadmpeg/blob/main/docs/formats/sldprt-open-items.md),
and the rules in cadmpeg's [AGENTS.md](https://github.com/cadmpeg/cadmpeg/blob/main/AGENTS.md)).

## The order

1. **Do the cadmpeg issue first.** Each Dutchman issue names it under **Depends on**. Read its
   **Status** line first: if it says the work is in progress upstream (someone already has a
   cadmpeg pull request open), don't start a second one. Review or test theirs, and build the
   Dutchman side on their branch.
2. **Open the Dutchman pull request at once, as a draft, against the cadmpeg branch.** Point
   every `cadmpeg-*` crate in the workspace `Cargo.toml` at the cadmpeg branch's commit (the
   same `git` and `rev` for all of them), build once without `--locked` so `Cargo.lock` follows,
   commit both, and link the cadmpeg pull request in the description.
3. **Mark it ready once Dutchman's cadmpeg pin includes the merge.** The pin is the `rev` of the
   `cadmpeg-*` crates on Dutchman's `main`. Rebase, put the `rev` back to the pin (or a later
   cadmpeg `main` commit that includes the merge), re-run the checks, and mark it ready.

## Steps

1. **Read the issue.** Its **Known**, **Unknown**, and **How to verify** sections are the brief.
   Read the cadmpeg issue it depends on; its first lines give the test file, the feature and
   what `cadmpeg query item` shows for it.
2. **Get the test parts.** Our own copies aren't public at the moment, because SolidWorks saved
   their authors' folder names inside them. A file name in an issue, such as
   `solidworks-2023_P03a.sldprt`, names the SolidWorks release and the recipe (P03a). Make the
   same part yourself:
   - With SolidWorks, run our [SolidWorks builder](https://fixtures.dutchmancad.xyz/builders/solidworks/),
     or build the recipe by hand. Every recipe, with its dimensions, is on the
     [recipes page](https://fixtures.dutchmancad.xyz/recipes) and in the
     [booklet](https://fixtures.dutchmancad.xyz/booklet.pdf). Save a STEP file beside the part.
     For an assembly, keep its part files in the same folder.
   - Without SolidWorks, work with synthetic models (step 6), and ask in the issue for a run on
     the real files.
3. **See what cadmpeg gives you.** Convert the repro with
   `dutchman convert <file> -o out.sc --json` and read the `history.features` rows: each has a
   `kind`, a `status`, and a `reason`. The first `blocked` row is the target. A reason that names
   cadmpeg, or an unresolved or native reference, is cadmpeg's; anything else is Dutchman's.
4. **Find the mapping.** Feature history mapping is in
   `crates/dutchman-solidcraft/src/history/`, one file per operation (`extrude.rs`,
   `revolve.rs`, `hole.rs`, `blend.rs` for fillets and chamfers, `pattern.rs`, `shell.rs`,
   `sweep.rs`, `loft.rs`, `sheet.rs`, `profile.rs`, `sketch.rs`...); assemblies and joints are
   in `crates/dutchman-solidcraft/src/assembly.rs`. SolidWorks features arrive as the same
   CADIR operations every format uses, so most work extends an existing mapping instead of
   adding one.
5. **Respect the SolidCraft versions.** Run `scripts/solidcraft-window.sh --print`. New mapping
   targets only the releases it lists; older targets keep the original geometry with a named
   reason. `python3 scripts/check-version-gates.py --base origin/main` checks it.
6. **Test with synthetic models.** Add a test to `crates/dutchman-solidcraft/tests/all/history.rs`
   (assemblies: `tests/all/assembly.rs`) that builds the CADIR operation in code (see the helpers
   near the top, such as `cube_with_history`, `loft_history`, `sweep_history`), converts it and
   checks the mapped feature. Never commit a SolidWorks file or a private design, not even
   one you made from a recipe.
7. **Verify in SolidCraft.** With a SolidCraft release's `solidcraft-cli` at `SOLIDCRAFT_CLI`,
   the history tests replay the written design and compare volume and shape:
   `SOLIDCRAFT_CLI=/path/to/solidcraft-cli cargo test -p dutchman-solidcraft --test all history::`.
8. **Verify on the real part.** Convert it again with `solidcraft-cli` installed: the target
   row is `mapped` and `verification.status` is `verified` (Dutchman replays the history in
   SolidCraft and compares it with the part's own shape). Put the before/after numbers
   (`history.rebuilt` out of `history.needing`, and the status) for every file the issue lists
   that you have in the pull request.
9. **Open the pull request.** Docs for the change (`docs/sldprt.md` and, if a row changes,
   `docs/formats.md`), a `changelog.d/` fragment, "Part of #866" and "Closes #N" in the
   description. The SolidCraft round trips run later, in the merge queue; the `ci-full` label
   runs them on the pull request.

## Paste into your agent

```text
Work on <URL>
Read AGENTS.md and docs/agents/solidworks.md, then follow the issue brief.
```

Synthetic history fixtures that edit the legacy model view must translate captured input
states into design evaluations after generating output snapshots. Generated fixture snapshots
may be rebuilt after edits; explicitly captured design evaluations remain authoritative.

The cadmpeg pin is `de2ca232ff7e2eb76a2e221b1bf1ca775a481300`: cadmpeg 0.7.11 with one fix from
our fork. Typed attached plates and their joining bends project to the existing edge-flange
mapper, preserving the explicit `plate` reference and named input-edge selections.
The mapper still requires a rectangular plate and a proven base edge; unsupported
profiles retain geometry with a named reason. Unchanged corners remain unsupported.

When constructing synthetic lofts, declare every section's sketch geometry before
projecting the fixture. Translate explicit regions into design boundary picks;
a whole-sketch pick does not preserve a selected region. Historical attached-plate
edges use resolved entity picks. Sheet rules keep typed thickness operands even
for centered thickness, and face-pattern seeds carry their selection directly.

The same construction order applies to synthetic split-face histories: install
all datum or tool-face records and captured input samples before the first design
projection. A temporary native tool can stop projection and leave no editable
input topology in the model view for later fixture edits.

Synthetic coordinate-system helpers use the design datum `frame` element, retaining
the resolved origin and all three axes. Both legacy coordinate-system names and
projected datum-frame names must translate to that element.
