# Releasing

Releases ship the files built by their final release candidate. A candidate is a tag
`vX.Y.Z-rc.N` on a `main` commit; it runs the full release build. When one is good, the release
tag `vX.Y.Z` on the same commit promotes those files into a draft in about five minutes.
Candidate tags run the full release build; stable tags promote without recompiling. PRs
run the quick checks, and the merge queue the slow ones; full CI on the exact commit remains a release prerequisite.

## Pause scheduled runs during a release

Before tagging, set the repository variable `RELEASE_WINDOW` to `1`:

```sh
gh variable set RELEASE_WINDOW --body 1 -R dutchman-cad/dutchman
```

While it is `1`, scheduled workflow runs skip all jobs, including result and issue
reporting jobs. Manual (`workflow_dispatch`), push (including tags), pull request
and merge group runs keep their usual behavior. This does not stop runs already
in progress. Only `1` pauses schedules. An unset variable or any other value allows schedules as usual;
CI warns on scheduled runs when a nonempty value other than `1` is set. An
organization-level variable named `RELEASE_WINDOW` applies to every repository
with access to that variable.

After the final release ships, restore schedules:

```sh
gh variable delete RELEASE_WINDOW -R dutchman-cad/dutchman
```

These steps are manual for now; the release tool will manage the variable later.

## Links that must resolve before a release

- The CAD Lifeboat download link, `LIFEBOAT_DOWNLOAD_URL` in
  `crates/dutchman-gui/src/onshape/lifeboat.rs`, today
  `https://github.com/cad-lifeboat/lifeboat/releases/latest`. The app shows it when CAD Lifeboat
  cannot be started. Open it signed out and check that it shows a release.

## Choosing the version

Pick the version bump by this rule before cutting the first release candidate.

A patch release, `0.x.Y`, carries:

- better results on formats Dutchman already accepts: more features rebuilt, fewer refusals,
  better placements;
- a newer cadmpeg pin with no user-visible change of shape;
- bug fixes, wording, documentation, and performance.

A minor release, `0.X.0`, carries any of:

- a new way in: a new format, a new source such as Export from Fusion, or a new module;
- a new command, option, setting, or app flow;
- any breaking change: CLI flags or exit codes, the output file layout, the plugin manifest, or
  dropping a supported SolidCraft version;
- moving the newest supported SolidCraft to a new minor.

Release notes get a "Breaking changes" section whenever there is a breaking change. Version
1.0.0 is when Dutchman promises stability; until then the rule above applies.

A patch release can come from its own branch, such as `release-0.6.x`. The next minor release comes
from `main`, so a fix that only reaches the release branch would be lost there. Every pull request
into a `release-*` branch therefore has one of these lines in its description:

- `On main: #1234`, the open or merged pull request that brings the fix to `main`, or, until there
  is one, an open issue with the next release's blocker label, such as `0.7-blocker`;
- `Not needed on main: <reason>`, when `main` can't have the fault, or the change belongs to this
  release only (a version bump, for example).

CI checks the line with `scripts/check-release-line.py`. After editing the description, run the
`release-notes` job again. Before the final release, go through the branch's commits since the last
tag and check that each named pull request has merged or its issue still blocks the next release.

Run `python3 scripts/check-version-claims.py` after changing SolidCraft versions or version
claims. The release-notes CI job checks the README, format guides, installed skills, and
pending changelog fragments against `NEWEST_SOLIDCRAFT` and `DEFAULT_SOLIDCRAFT` in
`crates/dutchman-solidcraft/src/verify.rs`. Describe older supported targets without calling
them the newest or the default. Published changelog entries are not checked.

1. Refresh the SolidCraft window alongside the cadmpeg pin. `WINDOW_OLDEST` records the
   exact oldest release from the rolling 14-day window, never below the internal
   `OLDEST_SOLIDCRAFT` floor (0.18.2). `NEWEST_SOLIDCRAFT` names only the newest known
   minor, currently `[0, 70]`; a patch release requires no Dutchman constant or docs update.
   Choose the oldest release and newest minor from SolidCraft's release dates, then run
   `GITHUB_TOKEN=... scripts/solidcraft-window.sh 0.40.0 0.50` with a read-only GitHub token.
   The script reads the authenticated GitHub releases list, selects the highest published
   stable patch of that minor, and checks its checksum metadata. It prints the constants,
   the oldest checksum, and the newest minor's dynamic CI matrix entry. Copy the constants
   into `crates/dutchman-solidcraft/src/verify.rs`; the CI matrix's `newest` entry follows
   that constant, so `.github/workflows/ci.yml` needs no edit for a new minor.
   CI resolves that newest minor again at each run with the workflow's `GITHUB_TOKEN`,
   downloads its `SHA256SUMS.txt`, and verifies the exact archive before extracting it.
   It takes the newest full release of that minor. SolidCraft ships each X.Y.0 as a GitHub
   pre-release and marks a later patch as the full release, so for the newest minor only, while
   no full release of it exists, an announced pre-release tagged exactly vX.Y.Z is used (the job
   logs that it did). Nightlies and any other tag with a suffix, drafts, an older minor with no
   full release, missing minors, and ambiguous checksums fail rather than falling back.
   Keep the 0.18.2 opens-in entry pinned. Update minor names in README and docs when the newest
   minor changes. Internal writer targets default to newest-minor.0; explicit and found
   targets retain patches for feature gates and the 0.18.2 verification floor.
   Keep target-version and roundtrip checks for the 0.18.2 opens-in floor and newest release in CI.

   A new minor does not have to wait for a person: the `SolidCraft window` workflow
   (`.github/workflows/solidcraft-window.yml`) checks SolidCraft's releases every day and,
   when a new minor `x.Y.0` appears, runs `scripts/solidcraft-window.py 0.Y 0.Y.Z` and opens
   the "Refresh the SolidCraft window to 0.18–0.Y" pull request, then starts CI on its
   branch. The script moves the newest end of the window only; the oldest end and the design
   format stay as they are, so check the release notes for a format change before merging.
   Patch releases do nothing. The repository setting "Allow GitHub Actions to create and
   approve pull requests" must be on for the workflow to open the pull request.
2. Pick the version bump by the rule in "Choosing the version" before cutting the first RC.
   Bump the version in its own small pull request, before the first candidate. Set the
   workspace `version` in `Cargo.toml` to `X.Y.Z` (and the `version` of the `dutchman-core` and
   `dutchman-solidcraft` workspace dependencies), and run `cargo build` so `Cargo.lock` follows.
   Candidates use final `X.Y.Z` everywhere: binary `BUILD_VERSION` (no
   `DUTCHMAN_PRERELEASE`), plugin.json, Workshop ZIP names, macOS Info.plist,
   MSI ProductVersion, archives, and checksums. Only the candidate tag identifies the RC.
   Candidate binaries therefore do not offer the same-version final as an update.
   The README uses version-less latest-release downloads.
3. Write `release-notes/X.Y.Z.md` in a documentation-only pull request, before the tag: one
   intro paragraph, then `## What's new` with at most 7 bullets, each with a bold lead phrase. Use
   plain words and Oxford commas; describe the highlights rather than copying the CHANGELOG.
   CI checks the newest versioned note with `python3 scripts/check-release-notes.py`; pass
   explicit note paths to review older releases. It reuses the US spelling and serial-comma
   checks and rejects changelog fragment paths and current fragment filenames.
   Put `## Breaking changes` before `## What's new` when the release has one, and `## Known issue` if needed. Images are kept for milestones, such as a design that now
   converts fully: commit one under `docs/images/releases/X.Y.Z/` (from a public, licensed
   file) and place it after the intro as
   `![description](https://raw.githubusercontent.com/dutchman-cad/dutchman/vX.Y.Z/docs/images/releases/X.Y.Z/<file>)`,
   so the release page and announcements show the file at the tag. The release-notes check
   fails when a shown image has no alt text or its file is not committed.
   Preview the full body with
   `python3 scripts/release-notes.py X.Y.Z`; it adds the downloads, install commands, and
   a link to the CHANGELOG on `main` (its entry for the release is added after the tag, step 8;
   once it exists, the link points at the entry). Documentation-only, so it starts no full build.
4. Compare CPU time and memory with the last release, before the Mac builds start. The candidate
   tag in the next step starts them, so a slowdown found later costs a whole new candidate. Convert
   all large designs with the last release's published program (from its GitHub release, not a
   local build) and with a release build of the commit to tag:

   ```sh
   python3 scripts/release-compare.py --old last-release/dutchman --new candidate/dutchman @large-designs.txt
   ```

   `large-designs.txt` has one `name<tab>path` line per design. The list and the script's output
   stay out of the repository and the pull request when a design is private.
   No design may go above 1.2 times in Dutchman's own CPU time or memory without a named reason:
   fix it, or write down which change causes it and why it is worth it. The script repeats a
   design over the limit before it counts, and ignores differences of up to 5 seconds and 200 MB.
   Wall time is no measure: SolidCraft's checks have time limits, so how far they get, and how long
   a conversion takes, depends on the machine's load. SolidCraft's CPU time is shown apart for the
   same reason.
   `ENDED DIFFERENTLY` (a crash, a missing output, or another number of rebuilt features) needs a
   named reason too. `NOT COMPARABLE` means a program stopped for lack of memory and the two had
   different amounts to work with (held + free in its message): it says nothing about either
   program, so run that design again with the same amount of memory for both.
5. Compare the candidate with earlier releases first: convert the public FreeCAD files and check each
   against the best result any release reached. A file that does worse blocks the tag unless
   `corpus/below-best.toml` lists it with a reason, so a pull request reviews every exception.
   Then tag a candidate and push it: `git tag vX.Y.Z-rc.1 <commit> && git push origin vX.Y.Z-rc.1`.
   `release-build.yml` runs the full build (see "Release candidates" below) and keeps the
   release files for 30 days. If it finds a problem, fix it in a pull request and tag
   `vX.Y.Z-rc.2` on the new `main` commit; each candidate keeps its own build. Candidates install over each other (the MSI allows same-version upgrades).
6. Cut the release: tag the candidate commit that passed with `vX.Y.Z` (no `-rc`) and push the
   tag: `git tag vX.Y.Z <commit> && git push origin vX.Y.Z`. `release.yml` selects
   the newest successful candidate run on exactly that SHA, requires all artifacts including
   the plugin, verifies checksums, the exact file set and Linux `--version`, and creates a draft.
   No Rust build runs on the final tag. Missing or expired artifacts require a new candidate;
   there is no fallback rebuild. Review the draft and downloads before publishing.
   Publishing the release (not the tag or the draft) runs `Release image`
   (`release-image.yml`), which publishes `ghcr.io/dutchman-cad/dutchman:X.Y.Z` and `:latest`
   from the published release's checksum-verified Linux archives, with no second Rust build;
   a draft never reaches the registry. To republish a release's image, run it on demand with
   that tag (`gh workflow run release-image.yml -f tag=vX.Y.Z`). Candidate, merge-queue, and manual full
   runs build both image architectures without logging in or pushing.
   Publishing also moves the `latest-release` branch to the release's commit (`release-branch.yml`), so
   a Nix flake or git dependency that follows `latest-release` gets the newest release. Candidates and
   drafts never move it, and it only moves to a higher version number: a fix release for an older
   line (say 0.3.1 after 0.4.0) leaves it where it is. Versions are compared as numbers, not by
   history, so a release tagged on main replaces one tagged on a release branch that main never
   merged. `scripts/release-branch.sh` makes the move. To point it at a published tag by hand:
   `gh workflow run release-branch.yml -f tag=vX.Y.Z`.
   The same run then builds the Arch Linux package: the `arch-package` job turns the draft's
   x86_64 archive into `dutchman-bin-X.Y.Z-x86_64.pkg.tar.zst` with `makepkg` in an
   `archlinux:latest` container (as a non-root user) and attaches it and its `.sha256` to the
   draft. After the release is published, point `packaging/arch/` at it in a documentation-only
   pull request: `packaging/arch/update.sh X.Y.Z` sets `pkgver` and the checksums in `PKGBUILD`
   and rewrites `.SRCINFO`; commit the three files. Publishing to the AUR (`dutchman-bin`) needs
   the maintainer's AUR account: copy `PKGBUILD`, `.SRCINFO`, `dutchman.desktop` and
   `dutchman.svg` into the AUR repository and push.
7. crates.io: releases ship as GitHub release archives only, until the core API settles. The
   crates.io `dutchman` crate stays the 0.0.1 placeholder. When crates are published, the
   order matters: `dutchman` depends on `dutchman-core` and `dutchman-solidcraft`, so those go
   first (`cargo publish -p dutchman-core`, then `-p dutchman-solidcraft`, then `-p dutchman`).
   Both are `publish = false` today, and publishing them makes their APIs public. Run
   `cargo publish --dry-run -p <crate>` before each.
8. After the release is published: in a documentation-only pull request, run
   `python3 scripts/changelog.py release X.Y.Z` to fold the fragments into a dated `CHANGELOG.md`
   entry (use `--date YYYY-MM-DD` to override today), review it, add any known issue, and stage
   the deleted fragments. It follows the release tag, so it builds nothing.

In short: bump pull request, notes pull request, the comparison with the last release,
`vX.Y.Z-rc.1`, fixes, and `rc.2`, `vX.Y.Z` on the chosen candidate's commit, draft in about five
minutes, publish, fold the CHANGELOG.

If a release cannot be drafted because its candidate files are gone (they expire after 30
days) or the candidate run cannot be used, tag a new candidate on the commit, wait for it to
pass, then run `gh workflow run release.yml -f tag=vX.Y.Z`. The release workflow compiles nothing, including the plugin.

A tag push runs `release.yml` as it was at the tagged commit. When the workflow has been fixed
on main since the candidate was tagged, start the release from main instead, so the fix applies
while every build still comes from the tag's commit (the release's own scripts, such as the
candidate-run finder, run from the workflow's commit too):
`gh workflow run release.yml --ref main -f tag=vX.Y.Z`. A dry run
(`v0.0.0-dryrun*`, dispatched the same way) does everything except create the release; when no
`v0.0.0-rc.dryrun*` candidate exists for the commit, it reuses that commit's real candidate
builds, since it publishes nothing.

### Release candidates

`release-build.yml` is the full release build. It runs for:

| Trigger | Runs |
|---|---|
| Candidate tag `vX.Y.Z-rc.N` | Full build and packaging of that commit; files kept 30 days. Fails first if `X.Y.Z` differs from `Cargo.toml`'s version. Each candidate tag keeps its own build. Restores the nightly's release Rust cache and saves none. |
| Tag `v0.0.0-rc.dryrun*` | The same, without the version check (for measuring) |
| Release tag `vX.Y.Z` | Promotion only, without release builds; the release waits only for green CI on the exact release commit (`scripts/require-green-ci.py`, described below), never for reported-only jobs such as the Docker image build; independently, `release.yml` promotes the candidate's files into a draft release |
| Tag `v0.0.0-dryrun*` | The same, but no release is created and the elapsed time is logged |
| Pull request (including packaging changes and labels) | The quick checks in `ci.yml`: formatting, Clippy, the Linux tests, and the release notes and version gates; docs-only changes use focused docs tests. The slow checks wait for the merge queue, except on a release branch, when CI or Cargo files change, or with the `ci-full` label (see [Merge queue](merge-queue.md)). The macOS test runs only when the pull request touches macOS-specific code or packaging (a path naming macOS, Darwin, a `.plist`, `.dmg`, or `.icns`, or a `target_os = "macos"` line) |
| Merge queue group | Required by `ci-result`: the Linux tests, lints, and SolidCraft round trips in 0.18.2 and the newest release, and the `wasm` builds of the core and the plugin, for every code change; the two small placement checks when conversion code or the cadmpeg pin changed; the pin corpus comparison when the pin changed; the plugin size and host checks when the plugin, its packaging, or the pin changed; the Windows tests when platform code changed; the Rust 1.89 build when a Cargo file changed. The full matrix runs on every push to main |
| Push to `main` | `ci.yml` only, one run at a time, and the newest commit's run waits next. Jobs the merge queue passed on the same commit (formatting, Clippy, the Linux tests, the SolidCraft round trips, the `wasm` builds) are not repeated (`scripts/queue-passed.py`), except that Clippy and the Linux tests run when the Cargo files changed since the last finished main run; it saves the debug Rust caches that pull requests restore |
| Run by hand (`gh workflow run ci.yml --ref <branch>`) | Full queue matrix, including placements and release builds |
| Run by hand (`gh workflow run release-build.yml --ref <branch>`) | Release builds only |
| Nightly | Its own daily build of `main`; on a night it builds the pinned cadmpeg it saves the release Rust cache per target that the release builds restore |

The release gate accepts a commit in two ways, so the release need not wait for CI to run again on the tag:

- `ci-result` passed in a push run on that commit, on main or on the tag. That is the full matrix.
- `ci-result` passed in the merge queue's run on that commit, which is the Linux set (and Windows for some changes), and the Windows, macOS, and ARM tests each passed. Main runs one CI run at a time, so a newer commit's run can replace a waiting one. For each system, the oldest result on the release commit, or on a newer main commit that contains it, decides: green passes, red blocks, and a canceled or skipped job leaves it to the next run. A later green doesn't make up for an earlier red, because the fix may be in the later commit. If the red was a flaky test, rerun that job.

A pull request's own run never counts.

On Linux each build job also runs `scripts/package-appimage.sh`, which makes
`dutchman-X.Y.Z-<arch>.AppImage` (`<arch>` is `x86_64` or `aarch64`) and its `.zsync`, each with a
`.sha256`, from the built programs, and runs it once (`--run dutchman --version`, a link named
`dutchman`, an MCP ping). The AppDir holds the four programs, `packaging/linux/AppRun` (the
desktop app by default; `--run <program>`, a link's name, or `DUTCHMAN_APPIMAGE_RUN` picks a
command line program), and the desktop entry and icon in `packaging/arch/`, shared with the Arch
package. `appimagetool` (1.9.1) and the type 2 runtime (20251108) are downloaded from their
official releases and checked against SHA-256 values pinned in the script; to move to a newer
tool, change the version and both checksums for each architecture together. The AppImage embeds
`gh-releases-zsync|dutchman-cad|dutchman|latest|dutchman-*-<arch>.AppImage.zsync`, so the
`.zsync` must stay attached to every release. `release.yml` requires the four AppImage files
(and their checksums) and adds version-less copies like the other assets. Changes under
`packaging/linux/` receive the full build in the merge queue or a manual full run.

The SolidCraft plugin is built by `release.yml`'s `plugin` job, from the release tag's
commit: `dutchman-plugin` for `wasm32-unknown-unknown` with the size settings in
`.cargo/config.toml`, wrapped by `scripts/package-plugin.sh` into `dutchman-plugin-X.Y.Z.zip`
(the manifest stamped with the version, and the component) with its `.sha256`. The release
checks that checksum, attaches the zip, and adds the version-less `dutchman-plugin.zip`.
It also publishes the identical `dutchman-X.Y.Z.zip` and `dutchman-X.Y.Z.zip.sha256`
for SolidCraft updates. Each checksum uses `sha256sum` format (hex digest, two spaces,
filename). The manifest must name `updates.github` as `dutchman-cad/dutchman`.
The release check requires both versioned ZIP names and their checksums, and checks
the update repository in every main plugin ZIP. The `solidcraft-0.52-0.54` ZIP names no update
repository: SolidCraft picks the update by asset name alone, and that package needs 0.55. App archives have platform suffixes, so
only the plugin matches the exact `dutchman-X.Y.Z.zip` update asset name. The
candidate builds (`release-build.yml`) don't build the plugin yet. A change to
`crates/dutchman-plugin/plugin.json` or `.cargo/config.toml` starts the full build on a pull
request. See [the plugin notes](plugin.md).

The draft release uploads `dutchman-plugin.zip` first, so it is the release's first `.zip`: community plugin catalogs offer a release's first `.zip` as the plugin download. `release.yml` checks that the plugin ZIPs hold `plugin.json` at their root and the app ZIP does not, and that the first `.zip` on the draft is `dutchman-plugin.zip`; `site-version.yml` checks the same on the published release.

CI's `plugin-size` job builds and packages the shipping plugin for every push to
main, and for queue groups that change the plugin, its packaging, or the cadmpeg pin. A pull request
runs it only when it runs the slow checks itself (see [Merge queue](merge-queue.md)). To ask for it
there on any code change, add the `plugin-size` label and then the `ci-full` label, which starts the run.
Other changes skip it before merging.
The nightly workflow repeats the check before publishing, providing a daily backstop,
using the same `scripts/build-shipping-plugin.sh` commands as the release job. It warns
at 58 MiB (60,817,408 bytes) and fails above the package budget (67,000,000 bytes by
default, controlled by `PLUGIN_WASM_MAX_BYTES`). The job summary reports component bytes
and headroom to the warning threshold, package budget, and SolidCraft's 67,108,864-byte
component cap, including when packaging rejects an oversized component. The separate
`plugin-host` test build uses a larger budget and does not check shipping size.

For just the Linux x86_64 tarball and its checksum, dispatch with `targets: linux-x86_64`: `gh workflow run release-build.yml --ref <branch> -f targets=linux-x86_64`.

A full build makes each platform's archive
(`scripts/package-archive.sh`: `dutchman`, `dutchman-mcp`, and `dutchman-gui`, plus `dutchman-web` on Linux, with LICENSE,
NOTICE, README, and a SHA-256), the Windows per-user MSI, and the macOS disk image
(`scripts/macos-dmg.sh`: Dutchman Convert.app, universal, signed ad hoc), and keeps exactly the
files a release attaches, with their `.sha256`, as workflow artifacts
(`dutchman-X.Y.Z-<target>.tar.gz` or `.zip`, with the MSI, and `dutchman-X.Y.Z-macos`). The two Mac targets
build in parallel on separate Apple silicon runners (Intel is cross-compiled). A small
packaging job checks and unpacks both archives, then uses their binaries to build the
universal app with `lipo` and make the disk image, without compiling again. It also makes
`dutchman-X.Y.Z-macos-universal.tar.gz` with universal `dutchman`, `dutchman-mcp`, and
`dutchman-gui` binaries, using the same archive layout and checksum format as the per-chip
archives. The per-chip Mac archives remain release assets for Homebrew. On Windows the job
installs the MSI, upgrades it from a lower version and over a second build of the same version
(`MajorUpgrade` allows same-version upgrades, so rc.2 installs over rc.1),
refuses a downgrade, installs as a standard user, uninstalls, and runs the release-mode updater
tests. Rust caches are kept per target and profile for those checks and saved only by pushes to `main`. The full release builds (queue groups, candidate tags, runs by hand) restore the
release cache that the nightly saves on `main` for each target (`release-<target>`) and never
save one. The nightly saves it only on a night its probe picked the pinned cadmpeg, the commit a
release builds, so a tag can't change what later builds start from. The cache holds only third-party
dependencies: Dutchman's own crates are always compiled from the tagged source. Its key covers
`Cargo.lock`, the Rust toolchain, and the `CARGO*`/`RUST*` variables, so the nightly's release
build jobs set the same ones as `release-build.yml`; `scripts/tests/test_release_build_cache.py`
checks they match. A build that finds no match (a new toolchain or lock file before the next
nightly) starts from an older cache of the same toolchain, or from scratch, within the 300-minute cap.

Job time limits keep one hung job from holding a release. `native-build` stops at 150 minutes (a
cached build takes about 55; 0.6.1's candidate had one Windows job hang for over three hours while
the rest finished in under an hour). `build` keeps 300 because an uncached Windows run measured 176
minutes. The packaging, check, and promotion jobs have limits sized to their work, and the two jobs
that wait for CI on the release commit (`ci-gate`, and `find` in `release.yml`) allow the 360-minute
wait of `scripts/require-green-ci.py` plus slack.

The final tag never repeats the candidate's build. `release-build.yml` runs only on candidate tags
and by hand; the release tag runs `release.yml`, which downloads the newest successful candidate
run's artifacts for exactly the tagged commit (checked by `scripts/find-release-run.sh` against the
run's head SHA). Candidates are built with the final `X.Y.Z` as their version, so those files already
carry the release version in every binary, manifest, and installer, and the tag itself is the only
mark of a candidate; `release.yml` still checks every checksum, the exact file set, the plugin
manifests and `dutchman --version` on what it publishes, then regenerates the published checksums.
Nothing embeds the tag name, so no artifact is rebuilt at release time. When there is no such
candidate run for the commit (none, a different commit, or expired files), the release stops and asks
for a new candidate instead of compiling.

The `plan` job enables all release targets for every queue group or candidate tag,
and manual full run. It no longer filters packaging paths or reads PR labels. The queue
calls `release-build.yml` as a reusable workflow, so `ci-result` waits for it; tags run it
directly so release promotion can still find the candidate's artifacts. A full CI dispatch
stores release artifacts under its CI run; a standalone release-build dispatch remains
available for `scripts/fetch-ci-binary.sh`.

The release tag finds the candidate with `scripts/find-release-run.sh`: a successful run of
`release-build.yml`, started by pushing a tag `vX.Y.Z-rc.*`, for exactly the tagged commit, which
still has every release artifact for the version (the newest such run). No other commit
counts: the release tag goes on the candidate's own commit. A dry run
(`git tag v0.0.0-rc.dryrun1 <commit>`, then `git tag v0.0.0-dryrun1 <commit>`; push each, then
delete them with `git push origin :refs/tags/<name>`) does all of it but creating the release.

Programs between releases: `scripts/fetch-ci-binary.sh main <target> <dir>` takes the newest
nightly build of `main`, `rc`, or a tag such as `v0.2.8-rc.1` takes a candidate's and a pull
request number takes its full build when it has one (CONTRIBUTING.md).

## Packaging

Release and nightly Mac downloads offer a universal `.dmg` for the desktop app and a
universal `.tar.gz` for the command line. Both run on Apple silicon and Intel. Stable
releases also attach version-less copies, including `dutchman-macos-universal.tar.gz`
and its `.sha256`. Only after a release containing that archive is published, switch
`scripts/downloads.py`'s `latest` table to the universal archive and regenerate the README
download table with `python3 scripts/downloads.py latest README.md`.

Linux release and nightly archives include `dutchman-web`; it needs no desktop libraries.
Windows and macOS archives currently leave it out: native builds of the web server have not
yet been verified there. Build it from source on those platforms until that check is complete.

`scripts/macos-dmg.sh` builds the universal app and a compressed, read-only HFS+ disk
image. The installation window opens in icon view with about 640 × 440 points of content,
96-point app and Applications icons under the ends of a teal arrow, and the read-me below
them. The toolbar, status bar, and sidebar are hidden.

The original background and its provenance live in `assets/dmg/`; regenerate both PNG
sizes from the SVG using the Rust example documented there. Packaging uses macOS `sips`
and `tiffutil` to combine @1x and @2x images into a hidden multi-resolution TIFF.
It needs no additional packaging dependencies.

macOS does not provide a standard headless writer for Finder's `.DS_Store` layout.
The script mounts a temporary writable image and asks Finder to save the view, positions
and background before detaching and compressing it. Finder needs a logged-in session and
permission for the build to control it (GitHub's macOS runners have both). Finder has a
30-second request timeout and an outer 45-second process limit. If styling fails, including when Finder is
unavailable or automation access is denied, the script discards that image and builds
the plain app, Applications link, and read-me image from the untouched staging folder.
Image creation, signing, detaching, and final `hdiutil verify` errors still stop packaging.

On macOS, mount the finished image afresh, check the icon positions and background in
both appearances and on Retina and standard-density displays, open the read-me, then
drag the app into Applications and launch it. Eject and remount to check persistence.
Also build with a failing `osascript` earlier on `PATH` to check that the plain fallback
still mounts, retains all three items and passes `hdiutil verify`.

## Where release binaries are built

Every binary that is published (release archives, the AppImage, the Windows installer, the
plugin zip, the container image) is built on GitHub's hosted runners, which start clean for
each job. The self-hosted `flyer` runners run CI checks only (`ci.yml`: clippy,
docs, the SolidCraft round-trip, the `wasm` and `msrv` checks and the plugin
size and host jobs; `placements.yml`: the two small placement checks), never anything that ships.
A Linux job runs on one of our `flyer` runners while there is a place in their short line, and on
GitHub's when the line is full or ours are offline. `scripts/assign-flyer.py` gives each free place
to one job, in a fixed order that starts with the Linux `test` job. `.github/hosted-linux-jobs.txt` lists the Linux jobs that always
stay on GitHub and why.
The `wasm`, `msrv`, and plugin jobs need the runners labeled `flyer-wasm`, which carry the 1.89
toolchain beside stable, both wasm targets, `wasm-tools`, and a permanent swap file, so the jobs
never install anything or need root there. A job uses them only when the run is a merge queue group, a
push to `main`, or a pull request from this repository (not a fork) whose author is not a bot
(Dependabot stays on GitHub, because it runs new dependencies' build scripts); everything else,
and every run while the repository variable `FLYER` is `off`, uses GitHub's runners. ARM, Windows,
Docker and root-needing jobs stay on GitHub.

Our self-hosted runners supplement GitHub's. At the start of each run,
`scripts/pick-runners.sh` reads the repository's queued and running jobs: a macOS job (tests, the
first-run check, the nightly Mac builds) uses our Mac runner only when no other job is running on
it or waiting for it. Each `flyer` runner has two places, one for a running job and one for a
waiting job, less the jobs that hold or wait for one. The runner is chosen before a job starts, so
without the waiting place a runner whose job ends early stands idle while jobs wait at GitHub. Set
the repository variable `FLYER_PLACES` to 1 to drop the waiting place. The
runners counted are `FLYER_SLOTS` (repository variable, default 4), and never more than those online
now: the repository variable `FLYER_ONLINE`, kept current by the fleet, where unset counts as none,
so an offline flyer never queues a job. The two small placement checks choose later, when their
build is done. Merge groups and `main` may take every free place; a pull request
or a run started by hand leaves one for them. Otherwise, and whenever the check fails, the
job runs on GitHub's hosted runners (`macos-latest`, `ubuntu-latest`). Pull requests from forks
always use GitHub's runners. Moving a release
build to a self-hosted runner needs a GitHub build and a self-hosted build of the same commit
to match bit for bit first.

## Stable and nightly

Dutchman pins cadmpeg at `de2ca232ff7e2eb76a2e221b1bf1ca775a481300`, cadmpeg 0.7.11 with one
fix from our fork. Dutchman reads every design's history through cadmpeg's design layer, which
replaced the history-body, spreadsheet, and drawing-kind APIs the earlier tagged fork stacks
(`dutchman-pin-2026-12-09` and before) were kept for
(https://github.com/dutchman-cad/dutchman/issues/1271).

A stable release depends on cadmpeg at one commit of its `main` branch, taken from cadmpeg's
own repository (`https://github.com/cadmpeg/cadmpeg`) and pinned as the same `rev` for every
cadmpeg crate in the workspace `Cargo.toml`. Every pin PR gets the corpus comparison: CI builds the base and head release converters,
runs the public, checksum-pinned placement assemblies in `scripts/pin-corpus.json` across
eight shards with a 420-second limit per file and revision, and requires no rebuilt-history
losses or new timeouts. The merge queue repeats the comparison. This initial corpus covers
three public assemblies; it does not cover the full reference library. To accept a deliberate
change, add an `## Expected changes` heading to the PR body and a bullet
``- `filename.f3d`: reason`` (with backticks around the exact corpus filename).
Each exception needs a reason; gains need no exception. Artifacts retain per-file results
and the comparison summary records counts before and after.

Move the pin after a batch of
cadmpeg merges: set the new commit, run `cargo update -p cadmpeg-core -p cadmpeg-ir -p
cadmpeg-registry`, then the full tests, the SolidCraft round trip, and the anonymous-report
leak check on a real library before merging it. The pin pull request must pass the "Placements" check
(`corpus/placements/`); if a golden legitimately changes, regenerate it in the same pull request
after looking at the converted picture (see `corpus/placements/README.md`). A fix merged on cadmpeg's `main` after the
pinned commit reaches users through the nightly channel: the `nightly` pre-release, rebuilt
each day from Dutchman's `main` against cadmpeg's `main` (`scripts/use-cadmpeg-main.sh`, see
`.github/workflows/nightly.yml`). Each build publishes the pre-release anew, so its date on the
releases page is the build's. The stable release after the pin moves carries it.

While the pin is a commit of the `raykholo/cadmpeg` fork, every commit the fork carries beyond cadmpeg's
`main` should say where it stands: `Upstream: cadmpeg/cadmpeg#NNNN` (an open or merged pull request) or
`Upstream: none: <reason>` in its message; a cherry pick may rely on the line of the commit it was picked from.
`scripts/check-cadmpeg-upstream.py` lists the commits that don't. The "cadmpeg pin" check runs it on pull
requests that change `Cargo.toml` and only warns; `--strict` refuses, and `--override "<reason>"` prints the
line to record in the pin tag's message.

If cadmpeg's `main` does not resolve or build with Dutchman's `main` (a probe job runs
`cargo check --workspace --tests` on it first), the nightly is built on the cadmpeg commit
`Cargo.toml` pins instead. Its release notes name that commit, say that cadmpeg's `main` doesn't
build with Dutchman's `main` yet, and quote the first error. Every test and the SolidCraft round
trip still have to pass; a build whose tests failed is never published. The workflow keeps one
issue, titled "Nightly build problem" with the label `nightly`: it opens or updates it when the
fallback was used or no nightly could be published, and closes it when a nightly on cadmpeg's
`main` succeeds again. The decisions live in `scripts/nightly-cadmpeg.py`, tested by
`scripts/tests/test_nightly_cadmpeg.py`. Probe diagnostics strip Cargo terminal colors before
selecting the first error, so downloads of crates such as `thiserror` do not hide it.
The tracking issue distinguishes a published pinned build from a failed or skipped publication.

Nightly and release macOS builds use the same release profile, target triples, packages, and
default features. The nightly saves their Rust cache per target (`release-<target>`) on `main`, on pinned-cadmpeg nights;
release candidate builds restore it and save nothing.

Regular releases build with the `release` profile: thin LTO and 16 codegen units. A major or
stable release, starting with 0.3.0, builds with a slower, fully optimized profile instead
(one codegen unit and fat LTO).

All cadmpeg crates, including cadmpeg-registry, come directly from the pinned git revision.
`scripts/use-cadmpeg-main.sh <sha>` updates the dependencies and checks their lockfile sources.

## Candidate builds

`docs/candidates.toml` lists builds that are neither stable nor nightly: one Dutchman commit
against one cadmpeg commit (a fix not yet merged, say), for a few targets (by default
Windows x86_64 and Linux x86_64). A change to the file on `main` runs
`.github/workflows/candidates.yml`, which builds each with the `release` profile and replaces
the rolling `candidates` pre-release with the archives, their SHA-256 files and
`candidates.json`. `dutchman investigate` compares a user's design against them and the
nightly. Remove an entry once its fix is released; an empty list publishes an empty release.

## SolidCraft Workshop listing

`solidcraft-workshop.json` at the repository root is what the SolidCraft Workshop reads to list the
plugin. Its `version` must equal the workspace version and `min_app_version` the plugin manifest's
`min_host_version`; a unit test checks both, and that the package is `dutchman-plugin-<version>.zip`,
the release's plugin file. The Workshop reads the file from the default branch and the package from
the release tagged `v<version>`, so a version bump changes the listing file in the same pull request.

The listing's `files` also names the picture: an entry with `"role": "image"` and a `path` inside the
repository (`docs/workshop/workshop-card.png`, 1200 x 900). The Workshop uses the first image as the
listing's cover.

## Container image

The Linux archive builds run in Debian bookworm so their glibc requirements fit the
`debian:bookworm-slim` runtime. `docker/release.Dockerfile` installs the CLI and MCP
server, plus `dutchman-web` whenever it is included in the archives, and retains the
license files. Image license metadata comes from `Cargo.toml`. Only the image publishing
jobs receive `packages: write`. The nightly image job waits for the nightly pre-release
publication to succeed, then publishes `ghcr.io/dutchman-cad/dutchman:nightly` from the
same run's Linux artifacts.

Check the image job in the workflow, then check the published manifest and executable:

```sh
docker buildx imagetools inspect ghcr.io/dutchman-cad/dutchman:X.Y.Z
docker run --rm ghcr.io/dutchman-cad/dutchman:X.Y.Z --version
```

The manifest must include `linux/amd64` and `linux/arm64`; test `--version` on each
architecture. On first publication, check that the GHCR package is public so anonymous
pulls work. See [Docker](docker.md) for conversion, MCP, and Compose examples.

## Public corpus sweep

The **Public corpus sweep** workflow (`.github/workflows/corpus-sweep.yml`) converts the CAD
files of public repositories on GitHub's free runners, so a sweep over a real-world corpus does
not need anyone's machine. `corpus/public.toml` lists the sources: only public repositories under
an open license, each with its SPDX license. The workflow reads the license from the GitHub API
and skips a source whose license no longer matches. A repository with no open license is not
listed (the file says which were left out). It fetches only the CAD files, never the whole
repository, and publishes nothing: the results are workflow artifacts and the run summary.

Dispatch it from the Actions tab, or with the GitHub CLI:

```
gh workflow run corpus-sweep.yml -f sources=PrintersForAnts/Crucible -f step=true
```

| Input | Meaning |
|---|---|
| `sources` | Comma list of `owner/name` to restrict the run to (default: every source). |
| `dutchman` | `branch` (the code of the branch the run is on; the default) or `nightly` (the nightly release build). To sweep a pull request, run the workflow on its branch: `gh workflow run corpus-sweep.yml --ref <branch>`. |
| `cadmpeg` | `pinned` (the commit Dutchman pins) or `main` (cadmpeg's main, as the nightly builds it). |
| `step` | Include `.step` and `.stp` files. |
| `preset` | `standard` (default), `fast`, or `full`. |
| `keep_sc` | Comma list of path fragments: files matching keep their converted design as an `sc-*` artifact. Others are deleted after conversion. |

The `build` job builds the Linux binary once, `plan` lists each repository's files and groups
them into at most 256 chunks (files over 40 MB and `.f3z` alone, the rest about 20 at a time),
and one `convert` job per chunk converts each file with `--no-verify`, a 90-minute limit per
file, and records exit code, wall time, and peak memory. A file that needs more memory than the
runner has, refused by Dutchman's memory check or killed for memory, is reported as "needs more
memory (runner)", not as a conversion failure. The `report` job builds `REPORT.md` (also shown in
the run summary) and `results.json`, uploaded as the `corpus-report` artifact. The report has, per
source, the files by type, converted, failed, and needs-memory counts, how many kept full, partial
or flattened history, assemblies placed against total, and the slowest file's time and peak
memory; then the top failure causes with an example and the layer that owns each (cadmpeg,
Dutchman or SolidCraft), and the top reasons history stopped. `scripts/corpus_report.py` is tested
by `scripts/tests/test_corpus_report.py`.

For report fix notices, include the portal's `fixes_reports` hashes in release notes
as the hidden `dutchman-release` JSON comment documented in [json.md](json.md).
Use hashes of the exact diagnostic report ids, including their existing prefix.
The app reads this through its normal release check and compares locally.
Release builds send reports to the service address in `crates/dutchman/src/report_send.rs`.
`DUTCHMAN_REPORT_ENDPOINT` at build time replaces it, for example for a staging service.

## Bundled electronics module

`packaging/electronics.lock` pins the module version, asset URL, and SHA-256 for each target,
including macOS universal. Before merging a version update, run
`scripts/update-electronics-lock.sh 0.1.0` on a machine with network access and review the
checksums fetched from the module release's `.sha256` files. PLACEHOLDER values fail packaging;
all must be filled before merge. The module archives must include their license files.

Set `DUTCHMAN_ELECTRONICS_DIR` to an already-fetched folder containing the target’s
`dutchman-electronics` (`.exe` on Windows) and `THIRD-PARTY/` to package it without a download.
Tests use synthetic programs and notices through this override. When it is unset,
the shared archive, AppImage, MSI, and disk image packagers fetch and verify the module before
including it beside Dutchman's programs. The app includes it in both MacOS and Helpers before
ad hoc deep signing. Notices go in THIRD-PARTY/dutchman-electronics (in the app's Resources
or the AppImage's license folder). The container images inherit the module and notices from
the Linux archives. A final release promotes that candidate build unchanged.
`packaging/arch/update.sh` reads the same lock when updating PKGBUILD and .SRCINFO; run it
after filling the lock and before publishing the Arch package.

The candidate smoke check converts the synthetic `electronics-smoke.kicad_pcb` fixture with
the packaged Dutchman command and asserts a nonempty SolidCraft output. Intel macOS is
cross-compiled; the universal app's command is checked on the Apple silicon runner.
Release workflow changes need a green dry run from the branch before merge.

### Release build latency

The plan job only validates the tag/version. Full CI approval runs concurrently in
`ci-gate` and still gates success; promotion independently checks CI on the exact SHA.
Native programs link in separate jobs per target and binary, preserving the package
feature union and release profile (thin LTO, 16 codegen units). A separate Windows
native leg compiles the release updater harness. Packaging downloads these programs,
restores Unix executable permissions, and runs the existing smoke and installer tests;
Windows runs the precompiled updater harness. No shipped program is compiled by packaging.
Native intermediate artifacts expire after three days; candidate release files retain
thirty days. Warm dependency caches are required for the latency target; splitting links
increases cold-cache runner work. Measure job/step timings and cache hits in a green full
candidate dry run before merging workflow changes.

Windows tests run on every push to `main` and before every release tag. The merge queue, and
pull requests that run the slow checks themselves, select Windows from added and removed platform cfg, process, and path or file handling
lines, changes to the listed platform modules or Windows installer files. On those pull
requests the `windows` label selects it too. Python, workflows, docs, and test-only changes do not select it on their own;
manifest and lock changes select it only for platform-specific dependencies. An unreadable
diff selects Windows. The required `ci-result` and runner assignment use the same `platform` output.

`scripts/ci-main-signal.py` keeps one issue for failing CI on `main`. The issue names the systems
whose tests failed, along with the pull requests merged since the last passing commit.
