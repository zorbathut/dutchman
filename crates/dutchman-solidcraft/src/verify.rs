//! Checks written designs in SolidCraft's own command-line tool, since Dutchman has no kernel
//! of its own: a written history against the original geometry (evaluating both in the same
//! SolidCraft makes any kernel difference cancel out), and geometry written as an import
//! against what the model holds.

use crate::SolidCraftEvaluator;

pub(crate) mod checkpoints;
mod evidence;
pub(crate) mod finished;
mod regions;
pub(crate) mod states;
#[cfg(not(target_family = "wasm"))]
use dutchman_core::activity::Process;
#[cfg(not(target_family = "wasm"))]
use dutchman_core::time::Instant;
pub(crate) use evidence::{compare_report, record_unavailable};
use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;

#[cfg(not(target_family = "wasm"))]
#[path = "version_cache.rs"]
mod version_cache;

/// How long CLI version discovery may run.
#[cfg(not(target_family = "wasm"))]
pub(crate) const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

/// The relative difference in volume at which a replay no longer matches the original, when
/// SolidCraft gives no area and box to bound its meshes' error by (see [`mesh_slack`]).
pub const VOLUME_TOLERANCE: f64 = crate::tolerances::VOLUME_RELATIVE;

/// SolidCraft measures a body from a mesh whose chords keep within this fraction of the body's
/// size of its faces, and never closer than [`MESH_CHORD_FLOOR`].
const MESH_CHORD: f64 = crate::tolerances::MESH_CHORD_RELATIVE;

/// The closest, in millimeters, SolidCraft's measuring mesh keeps to a body's faces.
const MESH_CHORD_FLOOR: f64 = crate::tolerances::MESH_CHORD_FLOOR_MM;

/// Position and box allowance: (minimum millimeters, share of the larger diagonal).
/// Separate evaluations of exact versus imported surfaces differed by at most 0.0022 mm
/// on a 38 mm helix (5.7e-5 of its size); flat bodies agreed to about 1e-14 mm.
/// Four mesh chord sags and a 0.01 mm floor leave margin above that measured noise,
/// while the smallest measured real placement error was 4 mm. The size term is a
/// conservative allowance for other scales, not a measured scaling law.
const POSITION_BOX_ALLOWANCE: (f64, f64) = (
    crate::tolerances::POSITION_MIN_MM,
    crate::tolerances::POSITION_DIAGONAL_RELATIVE,
);

/// The relative difference in area at which a replay no longer matches the original. A mesh
/// misses a curved face's area by about a third of its chord over the face's radius, and
/// SolidCraft keeps that chord within 3e-4 of the smallest radius: well inside this.
const AREA_TOLERANCE: f64 = crate::tolerances::AREA_RELATIVE;

/// How long one SolidCraft evaluation may run before the check gives up.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// The environment variable that names the SolidCraft command-line tool.
pub const CLI_ENV: &str = "SOLIDCRAFT_CLI";
/// Set to `none` to look for SolidCraft only where `SOLIDCRAFT_CLI` points.
pub const SEARCH_ENV: &str = "DUTCHMAN_SOLIDCRAFT_SEARCH";

/// The SolidCraft command-line tool's file name.
const CLI_NAME: &str = "solidcraft-cli";

/// How often a running evaluation is polled.
#[cfg(not(target_family = "wasm"))]
const POLL: Duration = Duration::from_millis(20);

/// How a written history is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verification {
    /// With the SolidCraft CLI named by `SOLIDCRAFT_CLI`, else the newest found on `PATH`
    /// or inside an installed SolidCraft app (see [`find_cli`]).
    Auto,
    /// With this SolidCraft CLI.
    With(PathBuf),
    /// Not at all.
    Off,
}

/// What the check found.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The replayed bodies match the original's.
    Matches,
    /// The replay does not match; why.
    Differs(String),
    /// The check could not be made; why.
    Unverified(String),
}

/// The SolidCraft CLI `verification` checks with: for [`Verification::Auto`], the one
/// `SOLIDCRAFT_CLI` names (when that file exists), else the newest `solidcraft-cli` found on
/// `PATH`, beside this program, or inside an installed SolidCraft app: on macOS `SolidCraft*.app`
/// in `/Applications` or `~/Applications`, newest version first; on Windows
/// `SolidCraft\solidcraft-cli.exe` in Program Files or `%LOCALAPPDATA%`, else in the install
/// folder the installer recorded in the registry (`InstallDir`, or beside the registered
/// `solidcraft.exe`). The command line, the desktop app, the server and the reports all search
/// through this one function, so they find the same CLI (see [`discover`]).
pub fn find_cli(verification: &Verification) -> Result<PathBuf, String> {
    match verification {
        Verification::Off => Err("verification turned off".to_owned()),
        Verification::With(path) => Ok(path.clone()),
        Verification::Auto => discover().cli.ok_or_else(|| {
            format!("no {CLI_NAME} found (install SolidCraft, set {CLI_ENV}, or add it to PATH)")
        }),
    }
}

/// One place the search for the SolidCraft CLI looks, and what it found there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// A generic name for the place (`SOLIDCRAFT_CLI`, `PATH`, `Program Files`), never a path.
    pub label: &'static str,
    /// `unset`, `set_but_missing`, `not_found`, `found`, or `used` (the CLI that was chosen).
    pub outcome: &'static str,
    /// The CLI file found there (or the file `SOLIDCRAFT_CLI` names), for local reports only.
    pub path: Option<PathBuf>,
}

/// Where the search looked and the CLI it chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    /// The CLI chosen, if any.
    pub cli: Option<PathBuf>,
    /// The places tried, in search order.
    pub places: Vec<Place>,
}

/// Where the search looks, as plain values, so the order can be tested without a real
/// SolidCraft installed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sources {
    /// The value of `SOLIDCRAFT_CLI`.
    pub env_cli: Option<std::ffi::OsString>,
    /// The value of `PATH`.
    pub path: Option<std::ffi::OsString>,
    /// The folder of the running program.
    pub program_folder: Option<PathBuf>,
    /// Windows folders that may hold a `SolidCraft` folder, labeled.
    pub windows_bases: Vec<(&'static str, PathBuf)>,
    /// Folders that hold `SolidCraft*.app` bundles (macOS), labeled.
    pub app_folders: Vec<(&'static str, PathBuf)>,
    /// Whether to read the Windows registry for the install folder.
    pub registry: bool,
    /// Where to look for a Flatpak install of SolidCraft (Linux), when nothing else is found.
    pub flatpak: Option<FlatpakSearch>,
}

/// How to look for a Flatpak install of SolidCraft.
#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct FlatpakSearch {
    /// The app ids to try, newest first.
    pub app_ids: Vec<&'static str>,
    /// The folder that holds one small launcher per app id (see [`flatpak_launcher`]).
    pub launcher_root: PathBuf,
}

/// The Flatpak app ids SolidCraft has shipped under, newest first.
const FLATPAK_APP_IDS: [&str; 2] = ["io.tangencylabs.solidcraft", "ai.storyteller.solidcraft"];
/// The folder under Dutchman's cache folder that holds the Flatpak launchers.
const FLATPAK_LAUNCHERS: &str = "solidcraft-flatpak";

impl Sources {
    /// The places this system installs SolidCraft.
    fn system() -> Self {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        // `DUTCHMAN_SOLIDCRAFT_SEARCH=none`: use only an explicit `SOLIDCRAFT_CLI`, never PATH or an
        // installed SolidCraft, so scripts and tests behave the same on every machine.
        if var(SEARCH_ENV).is_some_and(|value| value == "none") {
            return Sources {
                env_cli: var(CLI_ENV),
                ..Sources::default()
            };
        }
        let mut sources = Sources {
            env_cli: var(CLI_ENV),
            path: std::env::var_os("PATH"),
            program_folder: std::env::current_exe()
                .ok()
                .and_then(|program| program.parent().map(Path::to_path_buf)),
            ..Sources::default()
        };
        if cfg!(target_os = "macos") {
            sources
                .app_folders
                .push(("Applications", PathBuf::from("/Applications")));
            if let Some(home) = var("HOME") {
                sources
                    .app_folders
                    .push(("user Applications", Path::new(&home).join("Applications")));
            }
        } else if cfg!(windows) {
            for (label, name) in [
                ("Program Files", "ProgramFiles"),
                ("Program Files", "ProgramW6432"),
                ("Program Files (x86)", "ProgramFiles(x86)"),
                ("per-user install folder", "LOCALAPPDATA"),
            ] {
                if let Some(base) = var(name) {
                    sources.windows_bases.push((label, PathBuf::from(base)));
                }
            }
            sources.registry = true;
        } else if cfg!(target_os = "linux") {
            let cache = var("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| var("HOME").map(|home| Path::new(&home).join(".cache")));
            sources.flatpak = cache.map(|cache| FlatpakSearch {
                app_ids: FLATPAK_APP_IDS.to_vec(),
                launcher_root: cache.join("dutchman").join(FLATPAK_LAUNCHERS),
            });
        }
        sources
    }
}

/// Searches this system for the SolidCraft CLI: [`CLI_ENV`] first (when it names a file), then
/// the newest found on `PATH`, beside this program, or in the places this system installs
/// SolidCraft. Every caller that needs "the SolidCraft CLI" goes through here.
pub fn discover() -> Discovery {
    discover_in(&Sources::system(), &|cli| {
        version_of(cli)
            .ok()
            .flatten()
            .and_then(|line| parse_version(&line))
    })
}

/// [`discover`] over the given sources, ranking candidates by the version `version` reports.
pub(crate) fn discover_in(
    sources: &Sources,
    version: &impl Fn(&Path) -> Option<[u64; 3]>,
) -> Discovery {
    let mut places = Vec::new();
    let named = sources
        .env_cli
        .as_ref()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    match &named {
        None => places.push(Place {
            label: CLI_ENV,
            outcome: "unset",
            path: None,
        }),
        Some(path) if path.is_file() => places.push(Place {
            label: CLI_ENV,
            outcome: "found",
            path: Some(path.clone()),
        }),
        Some(path) => places.push(Place {
            label: CLI_ENV,
            outcome: "set_but_missing",
            path: Some(path.clone()),
        }),
    }
    if let Some(path) = named.filter(|path| path.is_file()) {
        if let Some(first) = places.first_mut() {
            first.outcome = "used";
        }
        return Discovery {
            cli: Some(path),
            places,
        };
    }
    let exe = format!("{CLI_NAME}{}", std::env::consts::EXE_SUFFIX);
    // (label, file) in search order; labels may repeat and are merged below.
    let mut candidates: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut labels: Vec<&'static str> = vec!["PATH"];
    if let Some(path) = &sources.path {
        candidates.extend(
            std::env::split_paths(path)
                .map(|dir| ("PATH", dir.join(&exe)))
                .filter(|(_, file)| file.is_file()),
        );
    }
    labels.push("beside Dutchman");
    if let Some(folder) = &sources.program_folder {
        let file = folder.join(&exe);
        if file.is_file() {
            candidates.push(("beside Dutchman", file));
        }
    }
    for (label, base) in &sources.windows_bases {
        if !labels.contains(label) {
            labels.push(label);
        }
        for folder in [
            base.join("SolidCraft"),
            base.join("Programs").join("SolidCraft"),
        ] {
            let file = folder.join(format!("{CLI_NAME}.exe"));
            if file.is_file() {
                candidates.push((label, file));
            }
        }
    }
    for (label, folder) in &sources.app_folders {
        if !labels.contains(label) {
            labels.push(label);
        }
        if let Some(file) = in_app_bundles(std::slice::from_ref(folder)) {
            candidates.push((label, file));
        }
    }
    if sources.registry {
        labels.push("Windows registry");
        if let Some(file) = registered() {
            candidates.push(("Windows registry", file));
        }
    }
    // A Flatpak install exposes no program on PATH, so it is the last resort.
    if candidates.is_empty() && sources.flatpak.is_some() {
        labels.push("Flatpak");
        if let Some(file) = sources.flatpak.as_ref().and_then(|search| {
            flatpak_launcher(search, sources.path.as_deref().unwrap_or_default(), version)
        }) {
            candidates.push(("Flatpak", file));
        }
    }
    let mut seen = Vec::new();
    candidates.retain(|(_, file)| {
        let key = std::fs::canonicalize(file).unwrap_or_else(|_| file.clone());
        !seen.contains(&key) && {
            seen.push(key);
            true
        }
    });
    let chosen = newest_cli(candidates.iter().map(|(_, file)| file.clone()), version);
    for label in labels {
        let here = candidates.iter().find(|(l, _)| *l == label);
        let used = here.is_some_and(|(_, file)| Some(file) == chosen.as_ref());
        places.push(Place {
            label,
            outcome: if used {
                "used"
            } else if here.is_some() {
                "found"
            } else {
                "not_found"
            },
            path: here.map(|(_, file)| file.clone()),
        });
    }
    Discovery {
        cli: chosen,
        places,
    }
}

/// The program `flatpak` on `path`.
#[cfg(target_os = "linux")]
fn flatpak_program(path: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join("flatpak"))
        .find(|file| file.is_file())
}

/// The app id of the Flatpak SolidCraft whose launcher `cli` is (see [`flatpak_launcher`]).
pub fn flatpak_app_of(cli: &Path) -> Option<String> {
    let id = cli.parent()?;
    let root = id.parent()?;
    (cli.file_name()? == CLI_NAME && root.file_name()? == FLATPAK_LAUNCHERS)
        .then(|| id.file_name()?.to_str().map(str::to_owned))?
}

/// Stage Flatpak evaluations in its own cache, which is visible inside the sandbox.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn scratch_folder(cli: &Path) -> std::io::Result<tempfile::TempDir> {
    #[cfg(target_os = "linux")]
    if let Some(id) = flatpak_app_of(cli) {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| std::io::Error::other("Set HOME to stage a SolidCraft Flatpak check"))?;
        let cache = PathBuf::from(home)
            .join(".var/app")
            .join(id)
            .join("cache/dutchman");
        std::fs::create_dir_all(&cache)?;
        return tempfile::tempdir_in(cache);
    }
    let _ = cli;
    tempfile::tempdir()
}

/// A launcher keeps all existing CLI callers on the same Flatpak route.
#[cfg(target_os = "linux")]
fn launcher_script(flatpak: &Path, id: &str) -> String {
    format!(
        "#!/bin/sh\nexec '{}' run --command=solidcraft-cli {id} \"$@\"\n",
        flatpak.display().to_string().replace('\'', "'\\''"),
    )
}

/// Run a small Flatpak probe with a deadline and bounded output.
#[cfg(target_os = "linux")]
fn flatpak_probe(flatpak: &Path, args: &[&str]) -> Option<String> {
    use std::io::{Read, Seek};
    let mut output = tempfile::tempfile().ok()?;
    let mut child = dutchman_core::background_command(flatpak)
        .args(args)
        .stdin(Stdio::null())
        .stdout(output.try_clone().ok()?)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < VERSION_TIMEOUT => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    output.rewind().ok()?;
    let mut text = String::new();
    output.take(65536).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Conservative filesystem permission check. Sandbox-private system directories are never
/// the host's files, even with a broad host grant.
#[cfg(target_os = "linux")]
fn flatpak_reachable(path: &Path, permissions: &str, home: &Path) -> bool {
    if [
        "/tmp", "/usr", "/etc", "/app", "/run", "/proc", "/sys", "/dev",
    ]
    .iter()
    .any(|root| path.starts_with(root))
    {
        return false;
    }
    let mut allowed = false;
    for grant in permissions
        .lines()
        .filter_map(|line| line.strip_prefix("filesystems="))
        .flat_map(|line| line.split(';'))
    {
        let grant = grant
            .strip_suffix(":rw")
            .or_else(|| grant.strip_suffix(":create"))
            .unwrap_or(grant);
        // Read-only access is insufficient for replay output.
        if grant.ends_with(":ro") {
            continue;
        }
        let (deny, grant) = grant
            .strip_prefix('!')
            .map_or((false, grant), |g| (true, g));
        let matches = match grant {
            "host" => true,
            "home" | "~" => path.starts_with(home),
            _ if grant.starts_with("~/") => {
                path.starts_with(home.join(grant.trim_start_matches("~/")))
            }
            _ if grant.starts_with('/') => path.starts_with(grant),
            _ => false,
        };
        if matches {
            if deny {
                return false;
            }
            allowed = true;
        }
    }
    allowed
}

#[cfg(target_os = "linux")]
fn check_flatpak_paths(cli: &Path, command: &Command) -> std::io::Result<()> {
    let Some(id) = flatpak_app_of(cli) else {
        return Ok(());
    };
    let paths: Vec<PathBuf> = command
        .get_args()
        .filter_map(|arg| {
            let path = Path::new(arg);
            (path.is_absolute() || path.exists()).then(|| path.to_path_buf())
        })
        .collect();
    if paths.is_empty() {
        return Ok(());
    }
    let flatpak = std::fs::read_to_string(cli.with_extension("flatpak"))?;
    let permissions = flatpak_probe(Path::new(&flatpak), &["info", "--show-permissions", &id])
        .ok_or_else(|| std::io::Error::other(format!("Cannot read filesystem permissions for Flatpak {id}. Check flatpak info --show-permissions {id} and try again.")))?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    for path in paths {
        let absolute = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()?.join(path)
        };
        let resolved = std::fs::canonicalize(&absolute).or_else(|_| {
            absolute
                .parent()
                .and_then(|dir| std::fs::canonicalize(dir).ok())
                .zip(absolute.file_name())
                .map(|(dir, name)| dir.join(name))
                .ok_or_else(|| std::io::Error::other("Cannot resolve the file's folder"))
        })?;
        if !resolved.starts_with(home.join(".var/app").join(&id))
            && !flatpak_reachable(&resolved, &permissions, &home)
        {
            let dir = resolved.parent().unwrap_or(&resolved);
            return Err(std::io::Error::other(format!(
                "SolidCraft Flatpak {id} cannot reach {}. Grant access with flatpak override --user --filesystem='{}' {id}, then try again.",
                resolved.display(), dir.display().to_string().replace('\'', "'\\''")
            )));
        }
    }
    Ok(())
}

/// The launcher for the Flatpak SolidCraft that is installed, if any: for each app id (newest
/// first), `flatpak info <id>` says whether it is installed, and a small script in the launcher
/// folder then runs `flatpak run --command=solidcraft-cli <id>` with the arguments it is given.
/// The launcher is a file, so every caller can run it like any other `solidcraft-cli`.
#[cfg(target_os = "linux")]
fn flatpak_launcher(
    search: &FlatpakSearch,
    path: &std::ffi::OsStr,
    version: &impl Fn(&Path) -> Option<[u64; 3]>,
) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let flatpak = flatpak_program(path)?;
    let mut candidates = Vec::new();
    for id in &search.app_ids {
        let installed = flatpak_probe(&flatpak, &["info", id]).is_some();
        if !installed {
            continue;
        }
        let folder = search.launcher_root.join(id);
        let file = folder.join(CLI_NAME);
        let script = launcher_script(&flatpak, id);
        if std::fs::read_to_string(&file).ok().as_deref() != Some(script.as_str()) {
            std::fs::create_dir_all(&folder).ok()?;
            let partial = folder.join(format!(".{CLI_NAME}.{}", std::process::id()));
            std::fs::write(&partial, &script).ok()?;
            std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755)).ok()?;
            std::fs::rename(&partial, &file).ok()?;
        }
        std::fs::write(
            file.with_extension("flatpak"),
            flatpak.as_os_str().as_encoded_bytes(),
        )
        .ok()?;
        candidates.push(file);
    }
    newest_cli(candidates.into_iter().rev(), version)
}

#[cfg(not(target_os = "linux"))]
fn flatpak_launcher(
    _: &FlatpakSearch,
    _: &std::ffi::OsStr,
    _: &impl Fn(&Path) -> Option<[u64; 3]>,
) -> Option<PathBuf> {
    None
}

/// How the SolidCraft CLI search went, for the reports: `outcome` is `found` (the CLI answered
/// with its version), `found_no_answer` (a CLI was found but did not report a version in time),
/// `not_found`, or `turned_off` / `chosen` when no search was made; `places` lists each place
/// tried with its outcome. A `path` appears on a place only when `with_paths` is set, so the
/// anonymous report carries generic labels only.
pub fn search_report(verification: &Verification, with_paths: bool) -> Value {
    let (found, places, outcome) = match verification {
        Verification::Off => (None, Vec::new(), "turned_off"),
        Verification::With(path) => (Some(path.clone()), Vec::new(), "chosen"),
        Verification::Auto => {
            let discovery = discover();
            let outcome = if discovery.cli.is_none() {
                "not_found"
            } else {
                "found"
            };
            (discovery.cli, discovery.places, outcome)
        }
    };
    let outcome = match (&found, outcome) {
        (Some(cli), "found" | "chosen") if version_of(cli).ok().flatten().is_none() => {
            "found_no_answer"
        }
        _ => outcome,
    };
    let places: Vec<Value> = places
        .iter()
        .map(|place| {
            let mut entry = serde_json::json!({"place": place.label, "outcome": place.outcome});
            if let (true, Some(path)) = (with_paths, &place.path) {
                if let Some(fields) = entry.as_object_mut() {
                    fields.insert(
                        "path".to_owned(),
                        serde_json::json!(path.display().to_string()),
                    );
                }
            }
            entry
        })
        .collect();
    let mut report = serde_json::json!({"outcome": outcome, "places": places});
    if let (true, Some(cli)) = (with_paths, &found) {
        if let Some(fields) = report.as_object_mut() {
            fields.insert(
                "cli".to_owned(),
                serde_json::json!(cli.display().to_string()),
            );
        }
    }
    report
}

/// The SolidCraft CLI in the same folder as `file`, if there is one.
fn beside(file: &Path) -> Option<PathBuf> {
    let cli = file
        .parent()?
        .join(format!("{CLI_NAME}{}", std::env::consts::EXE_SUFFIX));
    cli.is_file().then_some(cli)
}

/// Whether `file` is named as a SolidCraft app rather than its command-line tool, including the
/// single-file Windows download (`SolidCraft-0.30.1-windows-x64.exe`).
fn named_as_app(file: &Path) -> bool {
    file.file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|stem| stem.starts_with("solidcraft") && !stem.starts_with(CLI_NAME))
}

/// The SolidCraft CLI to use for a file somebody chose: the file itself, or the CLI beside it when
/// they chose the SolidCraft app. An app is never started, as that would open its window. The
/// error says what to do instead.
pub fn chosen_cli(chosen: &Path) -> Result<PathBuf, String> {
    let cli = if named_as_app(chosen) {
        beside(chosen).ok_or_else(|| {
            "That is the SolidCraft app, and there is no solidcraft-cli beside it. Dutchman \
             checks designs with solidcraft-cli. On Windows, the single-file SolidCraft download \
             leaves it out; the portable ZIP and the MSI installer include it."
                .to_owned()
        })?
    } else {
        chosen.to_path_buf()
    };
    #[cfg(not(target_family = "wasm"))]
    let version = version_cache::chosen_version(&cli)?;
    #[cfg(target_family = "wasm")]
    let version = version_of(&cli)?;
    #[cfg(not(target_family = "wasm"))]
    if version.is_none() && version_cache::timed_out(&cli) {
        return Err(format!(
            "{} took too long to answer. SolidCraft's command-line tool can be slow the first time it runs while the system checks it; choose it again in a moment.",
            cli.display()
        ));
    }
    let says_solidcraft = version.filter(|line| {
        line.to_ascii_lowercase().contains("solidcraft") && parse_version(line).is_some()
    });
    if let Some(line) = says_solidcraft.as_deref() {
        if let Some(oldest) = older_than_supported(line) {
            return Err(format!(
                "{line} at {} is older than {oldest}, the oldest Dutchman supports. Choose the \
                 solidcraft-cli of a newer SolidCraft.",
                cli.display()
            ));
        }
    }
    match says_solidcraft {
        Some(_) => Ok(cli),
        None => Err(format!(
            "{} did not answer as solidcraft-cli. Choose the solidcraft-cli that comes with SolidCraft.",
            cli.display()
        )),
    }
}

/// The oldest accepted SolidCraft target, retained for simplified output.
pub const OLDEST_SOLIDCRAFT: [u64; 3] = [0, 18, 2];

/// The newest minor known at build time. Patch releases need no constant update.
pub const NEWEST_SOLIDCRAFT: [u64; 2] = [0, 70];

/// The minor targeted when no CLI or explicit target says otherwise.
pub const DEFAULT_SOLIDCRAFT: [u64; 2] = [0, 69];

/// The oldest SolidCraft release published in the 14 days before the tag, never below
/// OLDEST_SOLIDCRAFT. Update alongside NEWEST_SOLIDCRAFT and the CI roundtrip pins at release time.
pub const WINDOW_OLDEST: [u64; 3] = [0, 61, 0];

/// Writer capabilities whose output depends on the target release.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VersionGate {
    /// Assembly cuts recovered from retained sketch regions after a full source-shape check.
    HistoricalProfileRecovery,
    /// Independent drafts on symmetric and two-sided extrudes.
    MultiSideTaper,
    /// Two-sided extrudes with two non-blind ends, written as two one-sided extrudes.
    SplitTwoSidedExtrude,
    /// Rigid moves of resolved earlier bodies. This feature-specific gate does not
    /// count towards an installed release's general history notice.
    MoveBody,
    /// Fixed-plane drafts of faces of the feature's own input topology.
    Draft,
    /// Trimmed regions whose boundary is pinched where a hole touches the outer boundary from
    /// inside, named by one interior point; older releases pick a different region there.
    PinchedRegion,
    /// Trimmed regions settled by how their boundary's pieces meet: joined within tolerance,
    /// touched by several holes, or run along both ways. New work, so it starts at the oldest
    /// release in the support window.
    BranchedRegion,
    /// Sketch dimensions from a point or circle to the edge of a circle or arc. SolidCraft has
    /// had them since 0.60.0; the gate starts at the default target, which is inside the support
    /// window.
    SketchCircleDistance,
    /// Planar face translation and rotation with a replay proof.
    TransformFace,
    /// Linked Insert Design with cached bodies and a source file.
    LinkedDesign,
    /// Thin walls verified against the current SolidCraft document format.
    ThinExtrude,
    /// Sweep paths selected from proven input edges.
    TopologicalEdges,
    /// A sweep path joining the curves of several sketches. SolidCraft has stored one since 0.45.0;
    /// the gate starts at the default target, which is inside the support window.
    CrossSketchPath,
    /// Explicit flat tips compensate for changed entry-recess angle handling.
    EntryRecessTip,
    /// Editable sketch-profile coils.
    SketchProfileCoil,
    /// Editable ordered mirror-pattern chains.
    MirrorChain,
    /// Cone and frustum primitives.
    ConePrimitive,
    /// A tapped hole's thread length and left hand (`thread_depth`, `hand`). SolidCraft has
    /// stored a thread length since 0.22.1; the gate starts at the oldest release of the
    /// support window, and older targets keep the full-length label and report the loss.
    HoleThreadDepth,
    /// A tapped hole's tolerance class (`thread_class`), first stored by SolidCraft 0.43.0.
    HoleThreadClass,
    /// Fillets and chamfers that blend only their listed edges (`tangent_chain: false`). Only
    /// Onshape and refused Solid Edge blends need it, so it does not count towards an installed release's history notice.
    BlendListedEdges,
    /// Fillets with a setback on each face (`type: two_distance`). New work targets SolidCraft 0.68
    /// and newer; older targets retain the original geometry.
    TwoDistanceFillet,
    /// Join, cut and intersect extrudes whose source names only some bodies as targets. SolidCraft
    /// has accepted extrude `targets` by body name since 0.44 (see `ScopedBodies`); the gate starts
    /// at the default target, which is inside the support window. Older targets retain the original
    /// geometry.
    StoredBodyTargets,
    /// 45-degree distance-and-angle chamfers proven square from SolidCraft's replayed faces: on
    /// open circular arcs and straight edges beside a curved one, with or without the curve in
    /// the selection, and every edge the tangent chain carries the chamfer on to. The gate
    /// starts at the oldest release of the support window; older targets keep the original
    /// geometry. Every target before it already loses split-face history, so it adds no history
    /// notice.
    SquareFaceChamfer,
    /// Negative source revolve angles composed with the proven sketch sweep side.
    SignedRevolve,
    /// Unequal two-sided partial revolves (`angle` and `angle2`). SolidCraft stored both
    /// before the support window; the gate starts at the default target, inside it.
    UnequalRevolve,
    /// Extrude From and To Object on a flat face at a slant to the sketch.
    SlantedFaceExtent,
    /// Planar extrude face picks evaluated from circular or classified trims.
    CircularFaceExtent,
    /// Resolved analytic curved faces used as extrude ends.
    CurvedTerminalFace,
    /// To Object with an offset from a curved face.
    OffsetSurfaceEnd,
    /// To Object on a whole cylindrical terminal face.
    CylindricalTerminalFace,
    /// Removals of whole bodies (`remove`).
    RemoveBody,
    /// Earlier body snapshots used by editable history.
    HistoryBody,
    /// Coplanar input faces used as a Split Body tool.
    SplitFaces,
    /// Historical face partitions using a datum plane.
    SplitFaceHistory,
    /// Scoped extrude booleans and identities for consumed body results.
    ScopedBodies,
    /// Blends selected by a proven closed circular path.
    ClosedCircleBlend,
    /// Complete spatial hole entries represented by an editable location sketch.
    SpatialHoleLocations,
    /// Sketch-point holes that keep a stated direction leaving the material (`single`, `flip`).
    /// 0.54.0 is the oldest release checked to take both.
    HoleSketchPointSide,
    /// Directed through-all holes that keep their open side with the sketch-point side control.
    /// New work, so it starts at the default target, inside the support window; older targets keep
    /// SolidCraft's legacy single placement.
    DirectedThroughHoleSide,
    /// Thread features named by an inch Unified designation such as `1/4-20 UNC-2A`
    /// (solidcraft#20136). No release carries it yet, so it has no minimum version and no
    /// known target supports it. When a release does, give it that release here.
    UnifiedThread,
    /// Extrude ends at a work plane or point after earlier geometry, written as a blind
    /// distance from the extrude's start to the plane. Blind extents predate the window; the
    /// gate starts at the oldest release of the support window.
    WorkPlaneExtent,
    /// Corner Join (`sheet_corner_join`) between two edge flanges. SolidCraft has it since
    /// 0.51.0; the gate starts at the default target, which is inside the support window.
    CornerJoin,
    /// Body splits and cuts whose kept pieces are read from the source's stored states, and
    /// projected split lines. The Split, Remove and Split Face they write are older; the gate
    /// starts where new history gates start.
    StoredResultSplit,
    /// Body splits with unread options, kept when one replayed reading matches the recorded
    /// bodies. The gate starts at the default target, which is inside the support window;
    /// older targets keep the original geometry.
    MeasuredSplit,
    /// Body splits of Onshape sources: by a plane or by swept sketch curves, with the pieces
    /// the source discards removed. SolidCraft has had both features longer; the gate starts at
    /// the default target, which is inside the support window.
    PartSplit,
    /// A fold of a flat sheet along a line (`sheet_fold`). SolidCraft has had it longer; the
    /// gate starts at the default target, and older targets keep the original geometry.
    SheetFold,
    /// A hole to both sides of its sketch plane, written as two holes with the sketch-point side
    /// control. New work, so it starts at the default target, inside the support window.
    HoleBothSides,
    /// A mirrored part copy: the linked body, a Mirror that names its copy, and a Remove of the
    /// unmirrored body. The gate starts at the default target, which is inside the support
    /// window.
    MirroredPartCopy,
    /// Lofts of a thin wall between two open sections, written as a loft between two closed
    /// section sketches. New work, so it starts at the default target, inside the support
    /// window; older targets keep the original geometry.
    ThinLoft,
    /// Extrude From and To Object on construction planes at a slant to the sketch. SolidCraft has
    /// had them since 0.52.0; the gate starts at the default target, which is inside the support
    /// window.
    SlantedPlaneExtent,
    /// Blind holes with a drill point that start on a datum, written to end at their shoulder.
    /// Flat-bottomed ones have ended there since 0.60, so they keep that gate.
    DatumPointedHoleEnd,
    /// Edge flanges whose inner faces meet at the picked edge (`position: material_outside`).
    /// SolidCraft has the value since design format 37, which is before 0.28 (format 45); the gate
    /// starts at the default target, which is inside the support window. Older targets keep the
    /// original geometry.
    FlangeMaterialOutside,
    /// An edge flange that stops short of the ends of its edge (`start_setback` and
    /// `end_setback`). SolidCraft has had both since 0.60.0; the gate starts at the default
    /// target, which is inside the support window.
    FlangeSetback,
    /// Walls of one edge flange mitered at a common corner, with the gap and the round or
    /// rectangular corner relief of the sheet rule. Measured on SolidCraft 0.60 and 0.70; the
    /// gate starts at the default target, which is inside the support window.
    MiteredFlangeCorner,
    /// A coil of hollow section, written as an outer coil and a coil cut along it. SolidCraft
    /// 0.18.2 fails that cut. New work, so it starts at the default target, inside the support
    /// window.
    HollowCoil,
    /// Driven sketch dimensions that publish their measured length under a name
    /// (`driven_param`), which point patterns follow. New work, so it starts at the default target, inside the support
    /// window; older targets keep the original geometry.
    MeasuredDimension,
    /// An emboss or deboss on a picked face. 0.68.0 is the first release whose inspection
    /// reports the face name an emboss captures, which the written step needs.
    Emboss,
}

impl VersionGate {
    fn minimum(self) -> SolidCraftVersion {
        match self {
            Self::SplitFaceHistory => SolidCraftVersion::V0_52_0,
            Self::HistoricalProfileRecovery => SolidCraftVersion::V0_52_0,
            Self::MultiSideTaper => SolidCraftVersion::V0_52_0,
            Self::SplitTwoSidedExtrude => SolidCraftVersion::V0_52_0,
            Self::UnifiedThread => SolidCraftVersion::V0_50_0,
            Self::TransformFace => SolidCraftVersion::V0_52_0,
            Self::MoveBody => SolidCraftVersion::V0_45_0,
            Self::Draft => SolidCraftVersion::V0_46_1,
            Self::PinchedRegion => SolidCraftVersion::V0_54_0,
            Self::HoleSketchPointSide => SolidCraftVersion::V0_54_0,
            Self::DirectedThroughHoleSide => SolidCraftVersion::V0_60_0,
            Self::LinkedDesign => SolidCraftVersion::V0_44_0,
            Self::ThinExtrude => SolidCraftVersion::V0_44_0,
            Self::TopologicalEdges => SolidCraftVersion::V0_44_0,
            Self::EntryRecessTip => SolidCraftVersion::V0_22_1,
            Self::ConePrimitive => SolidCraftVersion::V0_24_1,
            Self::HistoryBody | Self::SplitFaces => SolidCraftVersion::V0_40_0,
            Self::SketchProfileCoil | Self::MirrorChain => SolidCraftVersion::V0_25_1,
            Self::HoleThreadDepth => SolidCraftVersion::V0_40_0,
            Self::HoleThreadClass => SolidCraftVersion::V0_43_0,
            Self::BlendListedEdges => SolidCraftVersion::V0_40_0,
            Self::SignedRevolve => SolidCraftVersion::V0_60_0,
            Self::TwoDistanceFillet => SolidCraftVersion::V0_68_0,
            Self::SquareFaceChamfer => SolidCraftVersion::V0_46_1,
            Self::CylindricalTerminalFace => SolidCraftVersion::V0_51_2,
            Self::SlantedFaceExtent => SolidCraftVersion::V0_44_0,
            Self::CircularFaceExtent | Self::CurvedTerminalFace => SolidCraftVersion::V0_52_0,
            Self::RemoveBody => SolidCraftVersion::V0_40_0,
            Self::OffsetSurfaceEnd => SolidCraftVersion::V0_65_0,
            Self::ScopedBodies => SolidCraftVersion::V0_44_0,
            Self::ClosedCircleBlend | Self::SpatialHoleLocations => SolidCraftVersion::V0_44_1,
            Self::WorkPlaneExtent => SolidCraftVersion::V0_46_0,
            Self::CornerJoin => SolidCraftVersion::V0_60_0,
            Self::HollowCoil => SolidCraftVersion::V0_60_0,
            Self::BranchedRegion => SolidCraftVersion::V0_60_0,
            Self::UnequalRevolve
            | Self::CrossSketchPath
            | Self::StoredBodyTargets
            | Self::MeasuredSplit
            | Self::StoredResultSplit
            | Self::PartSplit
            | Self::SheetFold
            | Self::HoleBothSides
            | Self::MirroredPartCopy
            | Self::ThinLoft
            | Self::SlantedPlaneExtent
            | Self::DatumPointedHoleEnd
            | Self::FlangeMaterialOutside
            | Self::MeasuredDimension
            | Self::FlangeSetback
            | Self::SketchCircleDistance
            | Self::MiteredFlangeCorner => SolidCraftVersion::V0_69_0,
            Self::Emboss => SolidCraftVersion::V0_68_0,
        }
    }

    /// Whether this target can write the gated representation.
    pub fn supported(self, target: SolidCraftVersion) -> bool {
        target >= self.minimum()
    }
}

/// Whether the writer's release gates can retain less history than the newest target.
pub fn target_loses_history(target: SolidCraftVersion) -> bool {
    (VersionGate::SplitFaceHistory.supported(SolidCraftVersion::default())
        && !VersionGate::SplitFaceHistory.supported(target))
        || loses_history_before_split_faces(target)
}

/// Whether `target` lacks a capability the newest target has, apart from split-face history
/// (SolidCraft 0.52). Every older target loses that one, so the per-version tests check the rest.
fn loses_history_before_split_faces(target: SolidCraftVersion) -> bool {
    if VersionGate::ThinExtrude.supported(SolidCraftVersion::default())
        && !VersionGate::ThinExtrude.supported(target)
    {
        return true;
    }
    if [
        VersionGate::HistoryBody,
        VersionGate::SplitFaces,
        VersionGate::ScopedBodies,
        VersionGate::ClosedCircleBlend,
        VersionGate::SpatialHoleLocations,
    ]
    .into_iter()
    .any(|gate| gate.supported(SolidCraftVersion::default()) && !gate.supported(target))
    {
        return true;
    }
    [
        VersionGate::EntryRecessTip,
        VersionGate::SketchProfileCoil,
        VersionGate::MirrorChain,
        VersionGate::ConePrimitive,
    ]
    .into_iter()
    .any(|gate| {
        !matches!(gate, VersionGate::EntryRecessTip)
            && gate.supported(SolidCraftVersion::default())
            && !gate.supported(target)
    }) || (VersionGate::SlantedFaceExtent.supported(SolidCraftVersion::default())
        && !VersionGate::SlantedFaceExtent.supported(target))
}

/// Installed-version status, independent of CLI discovery or network access.
pub fn solidcraft_status(target: SolidCraftVersion, found: Option<&str>) -> &'static str {
    let Some(found) = found.and_then(parse_version) else {
        return "none_found";
    };
    let release = found;
    let [major, minor, patch] = found;
    let found = [major, minor];
    // The release parser refuses anything below the opens-in floor, patch included.
    let below_floor = format!("{major}.{minor}.{patch}")
        .parse::<SolidCraftVersion>()
        .is_err();
    if found > NEWEST_SOLIDCRAFT {
        "newer"
    } else if below_floor {
        "too_old"
    } else if release < target.0 {
        "older_than_target"
    } else if found < NEWEST_SOLIDCRAFT && target_loses_history(target) {
        "older_loses_history"
    } else {
        "current"
    }
}

/// Explain why an installed release cannot open the selected target.
pub fn target_version_notice(target: SolidCraftVersion, found: &str) -> Option<String> {
    if solidcraft_status(target, Some(found)) != "older_than_target" {
        return None;
    }
    let installed = solidcraft_minor(found)?;
    let context = if target == SolidCraftVersion::default() {
        "which Dutchman writes for by default"
    } else {
        "which Dutchman is writing for"
    };
    Some(format!("SolidCraft {installed} is older than {}, {context}; update SolidCraft, or choose a target no newer than {found} to write for it.", target.minor()))
}

/// A discovered version's minor, including releases below the writer's target floor.
pub fn solidcraft_minor(line: &str) -> Option<String> {
    let [major, minor, _] = parse_version(line)?;
    Some(format!("{major}.{minor}"))
}

/// An accepted SolidCraft target release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SolidCraftVersion([u64; 3]);

impl SolidCraftVersion {
    /// Release used to prove cosmetic thread face resizing from class diameters.
    pub const V0_54_1: Self = Self([0, 54, 1]);

    /// The default target when design-layer history was mapped: negative revolve angles, corner
    /// joins and blend edges named by generated faces start here.
    pub const V0_60_0: Self = Self([0, 60, 0]);

    /// First release whose CLI eval path can be avoided with a measured inspection.
    pub const V0_53_0: Self = Self([0, 53, 0]);
    /// First release whose point pick names the region beside a hole that touches the outer
    /// boundary from inside; 0.53 picks the region and the hole together.
    pub const V0_54_0: Self = Self([0, 54, 0]);

    /// Release targeted for fillets with a setback on each face.
    pub const V0_68_0: Self = Self([0, 68, 0]);
    /// SolidCraft 0.65.0.
    pub const V0_65_0: Self = Self([0, 65, 0]);
    /// The default target since 0.60 left the release window; history added after that starts
    /// here.
    pub const V0_69_0: Self = Self([0, 69, 0]);

    /// First release with Transform Face and with symmetric and independent two-sided extrusion
    /// tapers; also the release used to prove circular planar extrude face selections.
    pub const V0_52_0: Self = Self([0, 52, 0]);
    /// First release with inch Unified (UNC, UNF) thread designations.
    pub const V0_51_2: Self = Self([0, 51, 2]);
    pub const V0_50_0: Self = Self([0, 50, 0]);
    /// Oldest release in the window when 45-degree chamfers on open arcs were proven from
    /// SolidCraft's replayed faces.
    pub const V0_46_1: Self = Self([0, 46, 1]);

    /// Oldest release in the window when fixed-plane draft history and work-plane extrude ends
    /// were mapped.
    pub const V0_46_0: Self = Self([0, 46, 0]);

    /// Release used to prove profiles from resolved sketch features.
    pub const V0_45_0: Self = Self([0, 45, 0]);

    /// Release used for body-edge sweep paths.
    /// Also the first release with dimensional 3D sketch wire constraints and scoped extrude booleans.
    pub const V0_44_0: Self = Self([0, 44, 0]);

    /// Oldest release in the window when history-body and face-tool mapping was added.
    /// Also names a tapped hole's thread `hand` (earlier: `handedness`).
    pub const V0_40_0: Self = Self([0, 40, 0]);

    /// Release used to prove closed circular blend paths.
    pub const V0_44_1: Self = Self([0, 44, 1]);

    /// First release that applies a drill-point angle on counterbores and countersinks.
    pub const V0_22_1: Self = Self([0, 22, 1]);

    /// First release with the cone primitive (`solid.cone`).
    pub const V0_24_1: Self = Self([0, 24, 1]);

    /// First release with sketch-profile coils and the `.sc` design extension.
    pub const V0_25_1: Self = Self([0, 25, 1]);

    /// First release with saved component History bar visibility.
    pub const V0_30_0: Self = Self([0, 30, 0]);

    /// Stands for a release that does not exist yet: above every real version, so a gate set to
    /// it is never supported.
    pub const UNRELEASED: Self = Self([u64::MAX, 0, 0]);

    /// First release that stores a tapped hole's `thread_class`.
    pub const V0_43_0: Self = Self([0, 43, 0]);

    /// The first release of a minor.
    pub fn from_minor(major: u64, minor: u64) -> Self {
        Self([major, minor, 0])
    }

    /// The minor used in presentation; patch-sensitive writer gates keep the full version.
    pub fn minor(self) -> String {
        let Self([major, minor, _]) = self;
        format!("{major}.{minor}")
    }

    /// The default design extension this release recognizes.
    pub fn extension(self) -> &'static str {
        if self >= Self::V0_25_1 {
            "sc"
        } else {
            "solidcraft"
        }
    }

    /// The found CLI release, or the support-window floor when an installed CLI cannot answer.
    pub fn detected(verification: &Verification) -> Self {
        let detection = match verification {
            Verification::Off => &Verification::Auto,
            other => other,
        };
        let chosen = Self::found_or_default(detection);
        // An installed CLI that never answered, even after the retry, with nothing cached: write for
        // the support window's oldest release, which every supported SolidCraft opens.
        if version_timed_out(detection) {
            Self(WINDOW_OLDEST)
        } else {
            chosen
        }
    }

    /// The found CLI's supported release capped at the default, else the default.
    fn found_or_default(detection: &Verification) -> Self {
        solidcraft_version(detection)
            .and_then(|line| parse_version(&line))
            .filter(|version| *version >= OLDEST_SOLIDCRAFT)
            .map(|version| Self(version).min(Self::default()))
            .unwrap_or_default()
    }
}

impl Default for SolidCraftVersion {
    fn default() -> Self {
        let [major, minor] = DEFAULT_SOLIDCRAFT;
        Self([major, minor, 0])
    }
}

impl std::fmt::Display for SolidCraftVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self([major, minor, patch]) = self;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl std::str::FromStr for SolidCraftVersion {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let malformed = || {
            "SolidCraft version must be three whole numbers: x.y.z (for example, 0.25.1)".to_owned()
        };
        let mut parts = value.split('.');
        let mut version = [0; 3];
        for number in &mut version {
            let part = parts.next().ok_or_else(malformed)?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(malformed());
            }
            *number = part.parse().map_err(|_| malformed())?;
        }
        if parts.next().is_some() {
            return Err(malformed());
        }
        if version < OLDEST_SOLIDCRAFT {
            return Err(
                "target needs SolidCraft 0.18 patch 2 or newer; choose a supported version"
                    .to_owned(),
            );
        }
        Ok(Self(version))
    }
}

/// Why no SolidCraft CLI checks a design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoCli {
    /// None is found, or checking is turned off.
    NotFound(String),
    /// The one found is older than [`OLDEST_SOLIDCRAFT`].
    TooOld(String),
    /// macOS has not allowed the CLI to run yet.
    Blocked(String),
}

impl std::fmt::Display for NoCli {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoCli::NotFound(why) | NoCli::TooOld(why) | NoCli::Blocked(why) => f.write_str(why),
        }
    }
}

/// "SolidCraft 0.18 patch 2" when a `--version` line names a SolidCraft older than
/// [`OLDEST_SOLIDCRAFT`], the oldest that opens and checks Dutchman's designs.
fn older_than_supported(line: &str) -> Option<String> {
    match parse_version(line) {
        Some(version) if version < OLDEST_SOLIDCRAFT => {
            let [major, minor, patch] = OLDEST_SOLIDCRAFT;
            Some(format!("SolidCraft {major}.{minor} patch {patch}"))
        }
        _ => None,
    }
}

/// [`find_cli`], refused with the reason when the CLI found says it is older than
/// [`OLDEST_SOLIDCRAFT`] or macOS blocks it. One that does not say its version is used as it is.
pub fn usable_cli(verification: &Verification) -> Result<PathBuf, NoCli> {
    let cli = find_cli(verification).map_err(NoCli::NotFound)?;
    let Some(line) = version_of(&cli).map_err(NoCli::Blocked)? else {
        return Ok(cli);
    };
    match older_than_supported(&line) {
        Some(oldest) => Err(NoCli::TooOld(format!(
            "{line} at {} is older than {oldest}, the oldest that opens and checks Dutchman's \
             designs; install a newer SolidCraft",
            cli.display()
        ))),
        None => Ok(cli),
    }
}

/// The version a `--version` line gives (`solidcraft-cli 0.18.2` as `[0, 18, 2]`).
fn parse_version(line: &str) -> Option<[u64; 3]> {
    let word = line.split_whitespace().last()?.trim_start_matches('v');
    let mut parts = word.split('.').map(|part| {
        part.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u64>()
            .ok()
    });
    Some([
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ])
}

/// Where the SolidCraft installer records its install folder: key, value name. `InstallDir`
/// holds the folder the person chose; `solidcraft-cli.exe` sits directly in it.
const REG_INSTALL_DIR: [(&str, &str); 2] = [
    (r"HKLM\Software\SolidCraft", "InstallDir"),
    (r"HKCU\Software\SolidCraft", "InstallDir"),
];

/// Where the installer records the path of `solidcraft.exe` (the CLI sits beside it): key,
/// value name. The `App Paths` default value is the bare path; the open command quotes it.
const REG_APP_EXE: [(&str, &str); 2] = [
    (
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\App Paths\solidcraft.exe",
        "(Default)",
    ),
    (
        r"HKLM\Software\Classes\Applications\solidcraft.exe\shell\open\command",
        "(Default)",
    ),
];

/// The CLI in the folder the Windows installer recorded in the registry, whatever folder the
/// person chose. Read through `reg.exe`, in the 64-bit and the 32-bit view.
fn registered() -> Option<PathBuf> {
    let read = |(key, name): (&str, &str)| {
        ["/reg:64", "/reg:32"]
            .into_iter()
            .filter_map(|view| reg_value(&reg_query(key, name, view)?, name))
            .collect::<Vec<_>>()
    };
    let folders = REG_INSTALL_DIR
        .into_iter()
        .flat_map(read)
        .map(PathBuf::from);
    let beside_exe = REG_APP_EXE
        .into_iter()
        .flat_map(read)
        .filter_map(|value| exe_path(&value))
        .filter_map(|exe| Path::new(&exe).parent().map(Path::to_path_buf));
    folders
        .chain(beside_exe)
        .map(|folder| folder.join(format!("{CLI_NAME}.exe")))
        .find(|cli| cli.is_file())
}

/// What `reg.exe query key /v name` (`/ve` for the default value) prints in one registry
/// view, when it succeeds.
#[cfg_attr(not(windows), allow(dead_code))]
#[cfg(not(target_family = "wasm"))]
fn reg_query(key: &str, name: &str, view: &str) -> Option<String> {
    #[cfg(windows)]
    {
        // No console window flashing up from the desktop app.
        let reg = std::env::var_os("SystemRoot")
            .map(|root| Path::new(&root).join("System32").join("reg.exe"))
            .unwrap_or_else(|| PathBuf::from("reg"));
        let mut command = dutchman_core::background_command(reg);
        command.arg("query").arg(key);
        if name == "(Default)" {
            command.arg("/ve");
        } else {
            command.arg("/v").arg(name);
        }
        let output = command.arg(view).stdin(Stdio::null()).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = (key, name, view);
        None
    }
}

/// The value `name` in `reg query` output, with `%VAR%` expanded in a `REG_EXPAND_SZ` value;
/// `(Default)` names the key's default value. None when it is absent or empty.
#[cfg_attr(not(windows), allow(dead_code))]
fn reg_value(output: &str, name: &str) -> Option<String> {
    reg_value_with(output, name, &|var| std::env::var(var).ok())
}

/// [`reg_value`], expanding variables with `env`.
#[cfg_attr(not(windows), allow(dead_code))]
fn reg_value_with(
    output: &str,
    name: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    // A value line is `    <name>    <REG_TYPE>    <data>`, separated by four spaces
    // (older systems use tabs); the name may hold single spaces and the data any text.
    let default = |name: &str| name.eq_ignore_ascii_case("(Default)") || name == "<NO NAME>";
    output.lines().find_map(|line| {
        let line = line.replace('\t', "    ");
        let (found, rest) = line.trim_start().split_once("    REG_")?;
        let found = found.trim_end();
        if !(found.eq_ignore_ascii_case(name) || default(found) && default(name)) {
            return None;
        }
        let rest = format!("REG_{rest}");
        let (kind, data) = rest.split_once("    ").unwrap_or((&rest, ""));
        let data = data.trim();
        if data.is_empty() {
            return None;
        }
        Some(if kind == "REG_EXPAND_SZ" {
            expand_vars(data, env)
        } else {
            data.to_owned()
        })
    })
}

/// `text` with each `%VAR%` that `env` knows replaced by its value; the rest stays as written.
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_vars(text: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%') {
            Some((var, tail)) if !var.is_empty() && env(var).is_some() => {
                out.push_str(&env(var).unwrap_or_default());
                rest = tail;
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The path to `solidcraft.exe` in a registry value: the first quoted path of an open command
/// (`"C:\Apps\SolidCraft\solidcraft.exe" "%1"`), else an unquoted path, up to its `.exe`.
#[cfg_attr(not(windows), allow(dead_code))]
fn exe_path(command: &str) -> Option<String> {
    let command = command.trim();
    let path = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        let end = command.to_ascii_lowercase().find(".exe")? + ".exe".len();
        command.get(..end)?
    };
    (!path.is_empty()).then(|| path.to_owned())
}

/// The CLI in the newest `SolidCraft*.app` bundle in `folders` (`Contents/MacOS/solidcraft-cli`),
/// by the version its `Info.plist` gives, then by name.
fn in_app_bundles(folders: &[PathBuf]) -> Option<PathBuf> {
    let mut found: Vec<(Vec<u64>, PathBuf)> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|app| {
            app.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .is_some_and(|name| name.starts_with("solidcraft") && name.ends_with(".app"))
        })
        .filter_map(|app| {
            let cli = app.join("Contents/MacOS").join(CLI_NAME);
            cli.is_file().then(|| (bundle_version(&app), cli))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, cli)| cli)
}

/// The version an app bundle's `Info.plist` gives (`CFBundleShortVersionString`), as numbers
/// to compare; empty when it gives none.
fn bundle_version(app: &Path) -> Vec<u64> {
    let Ok(plist) = std::fs::read_to_string(app.join("Contents/Info.plist")) else {
        return Vec::new();
    };
    let Some(after) = plist
        .split_once("<key>CFBundleShortVersionString</key>")
        .map(|(_, after)| after)
    else {
        return Vec::new();
    };
    after
        .split_once("<string>")
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map(|(version, _)| {
            version
                .trim()
                .split(['.', '-'])
                .map_while(|part| part.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The version the SolidCraft CLI `verification` finds prints (`solidcraft-cli 0.18.2`),
/// when there is one and it answers within a few seconds.
#[cfg(not(target_family = "wasm"))]
pub fn solidcraft_version(verification: &Verification) -> Option<String> {
    version_of(&find_cli(verification).ok()?).ok().flatten()
}

/// Return a previously discovered CLI version without starting the CLI.
/// Consults both the process cache and the executable's matching disk cache entry.
/// Whether the CLI this verification finds last failed to report its version in time, even after
/// the retry. Starts nothing.
#[cfg(not(target_family = "wasm"))]
pub fn version_timed_out(verification: &Verification) -> bool {
    find_cli(verification).is_ok_and(|cli| version_cache::timed_out(&cli))
}

#[cfg(not(target_family = "wasm"))]
pub fn cached_solidcraft_version(verification: &Verification) -> Option<String> {
    version_cache::version(&find_cli(verification).ok()?, false)
        .ok()
        .flatten()
}

/// How many times to try running a CLI the system says is busy being written.
#[cfg(not(target_family = "wasm"))]
const BUSY_TRIES: u32 = 50;

/// The first line `cli --version` prints, when it answers within a few seconds.
#[cfg(not(target_family = "wasm"))]
fn version_of(cli: &Path) -> Result<Option<String>, String> {
    version_cache::version(cli, true)
}

#[cfg(not(target_family = "wasm"))]
type VersionProbe = Option<(String, bool)>;

#[cfg(not(target_family = "wasm"))]
fn probe_version_with_waits(
    cli: &Path,
    first: Duration,
    retry: Duration,
) -> Result<VersionProbe, String> {
    match probe_version_once(cli, first)? {
        (None, true) => probe_version_once(cli, retry).map(|(answer, _)| answer),
        (answer, _) => Ok(answer),
    }
}

#[cfg(not(target_family = "wasm"))]
fn probe_version_once(cli: &Path, timeout: Duration) -> Result<(VersionProbe, bool), String> {
    let mut child = match spawn(cli, "check the SolidCraft version", |command| {
        command
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
    }) {
        Ok(child) => child,
        Err(_) => return blocked_failure(cli).map_or(Ok((None, false)), Err),
    };
    let started = Instant::now();
    let successful = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    if let Some(why) = blocked_failure(cli) {
                        return Err(why);
                    }
                }
                break status.success();
            }
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return blocked_failure(cli).map_or(Ok((None, true)), Err);
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => return blocked_failure(cli).map_or(Ok((None, false)), Err),
        }
    };
    let line = (|| {
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut std::io::Read::take(child.stdout.take()?, 4096),
            &mut text,
        )
        .ok()?;
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    })();
    Ok((line.map(|line| (line, successful)), false))
}

#[cfg(any(target_os = "macos", test))]
const MACOS_BLOCKED: &str = "macOS has not yet allowed SolidCraft to run: open SolidCraft once \
    from Applications, click Done when macOS stops it, then click Open Anyway in System \
    Settings > Privacy & Security, and try again.";

#[cfg(any(target_os = "macos", test))]
fn enclosing_app(cli: &Path) -> Option<&Path> {
    cli.parent()?.ancestors().find(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
    })
}

#[cfg(any(target_os = "macos", test))]
fn quarantine_blocks(value: &str) -> bool {
    let Some((flags, _)) = value.trim().split_once(';') else {
        return false;
    };
    flags.len() == 4
        && flags.bytes().all(|byte| byte.is_ascii_hexdigit())
        && u16::from_str_radix(flags, 16).is_ok_and(|flags| flags & 0x0040 == 0)
}

#[cfg(not(target_family = "wasm"))]
fn blocked_failure(cli: &Path) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let resolved = std::fs::canonicalize(cli).ok();
        let app = enclosing_app(resolved.as_deref().unwrap_or(cli))?;
        let output = dutchman_core::background_command("/usr/bin/xattr")
            .arg("-p")
            .arg("com.apple.quarantine")
            .arg(app)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        (output.status.success()
            && std::str::from_utf8(&output.stdout).is_ok_and(quarantine_blocks))
        .then(|| MACOS_BLOCKED.to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cli;
        None
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn launch_failure(cli: &Path, err: std::io::Error) -> String {
    blocked_failure(cli).unwrap_or_else(|| format!("cannot run {}: {err}", cli.display()))
}

fn newest_cli(
    candidates: impl IntoIterator<Item = PathBuf>,
    version: &impl Fn(&Path) -> Option<[u64; 3]>,
) -> Option<PathBuf> {
    candidates.into_iter().max_by_key(|cli| version(cli))
}

/// Replays `history` and compares it with `original` (the same design with its original
/// geometry live), whose model has `solids` solid bodies. When SolidCraft opens the original
/// unsoundly (solids without a volume, bodies inside out), there is nothing sound to compare
/// with. When source solids exist, reject replacement and preserve the source geometry.
#[cfg(all(test, unix))]
pub(crate) fn compare(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
    bodies: Expected,
) -> Outcome {
    compare_with_progress(
        cli,
        timeout,
        history,
        original,
        bodies,
        None,
        "design",
        dutchman_core::progress_words::history_limit(false, false),
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn compare_with_progress(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
    bodies: Expected,
    progress: Option<&dutchman_core::Progress<'_>>,
    part: &str,
    consequence: &str,
) -> Outcome {
    compare_measurements(
        cli,
        timeout,
        history,
        original,
        bodies,
        progress,
        part,
        consequence,
        false,
        None,
    )
}

/// New inference needs every body measurement; ordinary replay retains its permissive policy.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compare_complete(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
    bodies: Expected,
    progress: Option<&dutchman_core::Progress<'_>>,
    part: &str,
    consequence: &str,
) -> Outcome {
    compare_measurements(
        cli,
        timeout,
        history,
        original,
        bodies,
        progress,
        part,
        consequence,
        true,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn compare_measurements(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
    bodies: Expected,
    progress: Option<&dutchman_core::Progress<'_>>,
    part: &str,
    consequence: &str,
    complete: bool,
    evidence: Option<&mut Value>,
) -> Outcome {
    let evaluate = |timeout: Duration, name: &str, design: &[u8]| {
        let _checking = progress.map(|p| {
            p.step(
                if name == "original" {
                    dutchman_core::StepKind::CheckingOriginal
                } else {
                    dutchman_core::StepKind::CheckingHistory
                },
                Some(part),
                Some(timeout),
                Some(consequence),
            )
        });
        let started = Instant::now();
        // A time limit is said in our own words: the error's can name a file.
        evaluate(cli, timeout, name, design)
            .map_err(|why| crate::evaluator::in_own_words(why, started.elapsed()))
    };
    // A failed source import must not prevent us from finding failed history features.
    let expected = evaluate(timeout, "original", original);
    let replayed = match evaluate(timeout, "history", history) {
        Ok(Evaluation::Done(eval)) => eval,
        Ok(Evaluation::Failed(why)) => {
            return Outcome::Unverified(format!(
                "SolidCraft could not evaluate the history: {why}"
            ));
        }
        Err(why) => return Outcome::Unverified(why),
    };
    if let Some(outcome) = timeline_outcome(&replayed) {
        return outcome;
    }
    let expected = match expected {
        Ok(Evaluation::Done(eval)) => eval,
        // Too little time shows nothing about the shape.
        Err(why) if crate::evaluator::out_of_time(&why) => {
            return Outcome::Unverified(format!("cannot evaluate the original geometry: {why}"))
        }
        Ok(Evaluation::Failed(why)) | Err(why) => {
            return unavailable_source(
                bodies,
                format!("cannot evaluate the original geometry: {why}"),
            )
        }
    };
    if expected.bodies.is_empty() && bodies.solids == 0 && bodies.sheets == 0 {
        return Outcome::Unverified(
            "no source solid or sheet is available for comparison; keeping the rebuild".to_owned(),
        );
    }
    let (expected, replayed) = match regions::normalize(expected, replayed, bodies) {
        Ok(pair) => pair,
        Err(outcome) => return outcome,
    };
    if let Some(evidence) = evidence {
        *evidence = evidence::measurements(&expected, &replayed);
        evidence::keep_split_faces(evidence, || crate::saved::splits_faces(history));
    }
    let unsound = volume_problems(&expected.volumes(), bodies);
    if !unsound.is_empty() {
        return unavailable_source(
            bodies,
            format!(
                "the original geometry cannot be compared with: {}",
                unsound.join("; ")
            ),
        );
    }
    if complete {
        match_complete_bodies(&replayed.bodies, &expected.bodies)
    } else {
        match_bodies(&replayed.bodies, &expected.bodies)
    }
}

/// Compares a replay with the `solids` solid bodies the source records at the same point, for a
/// candidate that only this comparison can admit. The bodies are compared as
/// [`compare_complete`] compares them: their count, and each one's box, center, volume, and
/// area. Unlike it, a design SolidCraft could not evaluate or measure is `Unverified` on either
/// side, never `Differs`, so a candidate is ruled out only by its measured shape.
pub(crate) fn compare_recorded(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    recorded: &[u8],
    solids: usize,
) -> Outcome {
    let measured = |name: &str, design: &[u8]| {
        let eval = match evaluate(cli, timeout, name, design) {
            Ok(Evaluation::Done(eval)) => eval,
            Ok(Evaluation::Failed(why)) | Err(why) => return Err(why),
        };
        match eval.errors.first() {
            Some(why) => Err(why.clone()),
            None => Ok(eval),
        }
    };
    let (expected, replayed) = match (measured("original", recorded), measured("history", history))
    {
        (Ok(expected), Ok(replayed)) => (expected, replayed),
        (Err(why), _) | (_, Err(why)) => return Outcome::Unverified(why),
    };
    let bodies = |solids| Expected {
        surfaced: 0,
        solids,
        sheets: 0,
        single_body_regions: 0,
    };
    let mut problems = volume_problems(&expected.volumes(), bodies(solids));
    problems.extend(volume_problems(
        &replayed.volumes(),
        bodies(replayed.bodies.len()),
    ));
    if solids == 0 || expected.bodies.len() != solids {
        problems.push(format!(
            "{} recorded bodies imported, {solids} expected",
            expected.bodies.len()
        ));
    }
    if expected
        .bodies
        .iter()
        .chain(&replayed.bodies)
        .any(|body| body.unmeasured)
    {
        problems.push("SolidCraft could not measure every body".to_owned());
    }
    if !problems.is_empty() {
        return Outcome::Unverified(problems.join("; "));
    }
    match_complete_bodies(&replayed.bodies, &expected.bodies)
}

/// Whether a comparison failed with `why` because no solid of the original opens as a closed
/// one. An inside-out body is reported first, so it is not taken for one.
pub(crate) fn original_is_open(why: &str) -> bool {
    why.starts_with("the original geometry cannot be compared with: SolidCraft gives 0 of its ")
        && why.contains("the others open as empty shells")
}

/// A successful replay is not evidence that it can replace an unmeasurable source.
fn unavailable_source(bodies: Expected, why: String) -> Outcome {
    if bodies.solids > 0 {
        Outcome::Differs(format!("{why}; keeping the original geometry"))
    } else {
        Outcome::Unverified(format!(
            "{why}; no source solid is available for comparison"
        ))
    }
}

/// Checks that retained features replay, without comparing an unfinished body to the final one.
///
/// Also says where the replay's bodies are, when it replayed.
pub(crate) fn replay(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
) -> (Outcome, Option<Vec<Placed>>) {
    let (outcome, placed, _) = replay_named(cli, timeout, design);
    (outcome, placed)
}

/// As [`replay`], also giving the names of the bodies the replay holds, in the order of the
/// placed bodies; `None` when SolidCraft did not replay, or did not name every body.
pub(crate) fn replay_named(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
) -> (Outcome, Option<Vec<Placed>>, Option<Vec<String>>) {
    match evaluate(cli, timeout, "prefix", design) {
        Ok(Evaluation::Done(eval)) => match timeline_outcome(&eval) {
            Some(outcome) => (outcome, None, None),
            None => {
                let placed = eval
                    .bodies
                    .iter()
                    .enumerate()
                    .map(|(index, body)| Placed {
                        lengths: box_lengths(body.bounds),
                        center: body.center,
                        size: body.size,
                        volume: eval
                            .raw
                            .get("bodies")
                            .and_then(Value::as_array)
                            .and_then(|rows| rows.get(index))
                            .and_then(|row| row.get("volume_mm3"))
                            .and_then(Value::as_f64)
                            .filter(|v| v.is_finite()),
                        faces: eval
                            .raw
                            .get("bodies")
                            .and_then(Value::as_array)
                            .and_then(|rows| rows.get(index))
                            .and_then(|row| row.get("faces"))
                            .and_then(Value::as_u64),
                    })
                    .collect();
                let names = eval
                    .raw
                    .get("bodies")
                    .and_then(Value::as_array)
                    .and_then(|bodies| {
                        bodies
                            .iter()
                            .map(|body| {
                                body.get("name")
                                    .and_then(Value::as_str)
                                    .filter(|name| !name.is_empty())
                                    .map(str::to_owned)
                            })
                            .collect::<Option<Vec<String>>>()
                    });
                (Outcome::Matches, Some(placed), names)
            }
        },
        Ok(Evaluation::Failed(why)) => (Outcome::Unverified(why), None, None),
        Err(why) => (Outcome::Unverified(why), None, None),
    }
}

/// A stored base body's import is source evidence, rather than a rebuilt body.
/// Only explicit errors naming that import may leave source centers unchecked.
pub(crate) fn source_checkpoint(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    names: &[Value],
    stored: &[StoredBody],
) -> (Outcome, Option<Vec<Placed>>, Vec<String>) {
    let mut value = match cli.measure(design, timeout, "prefix") {
        Ok(value) => value,
        Err(why) => return (Outcome::Unverified(why), None, Vec::new()),
    };
    let mut notes = Vec::new();
    if value
        .get("bodies")
        .and_then(Value::as_array)
        .is_some_and(|bodies| bodies.len() > 100_000)
    {
        return (
            Outcome::Unverified("Verification body count exceeds the supported limit".to_owned()),
            None,
            notes,
        );
    }
    if let Some(bodies) = value.get_mut("bodies").and_then(Value::as_array_mut) {
        bodies.retain(|body| {
            let name = body.get("name").and_then(Value::as_str);
            let error = body
                .get("error")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            if let (Some(name), Some(error)) = (name, error) {
                if names.iter().any(|n| n.as_str() == Some(name)) {
                    notes.push(format!(
                        "Source checkpoint body {name:?} is unchecked: {error}"
                    ));
                    return false;
                }
            }
            true
        });
    }
    if value.get("evaluation_failed").is_some() {
        return (
            Outcome::Unverified("checkpoint evaluation failed".to_owned()),
            None,
            notes,
        );
    }
    if value
        .get("bodies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|body| {
            body.get("error")
                .and_then(Value::as_str)
                .is_some_and(|why| !why.is_empty())
        })
    {
        return (
            Outcome::Unverified(
                "SolidCraft could not measure a replayed checkpoint body".to_owned(),
            ),
            None,
            notes,
        );
    }
    let eval = match parse(&value) {
        Ok(eval) => eval,
        Err(why) => return (Outcome::Unverified(why), None, notes),
    };
    if let Some(outcome) = timeline_outcome(&eval) {
        return (outcome, None, notes);
    }
    let placed: Vec<_> = eval
        .bodies
        .iter()
        .enumerate()
        .map(|(index, body)| Placed {
            lengths: box_lengths(body.bounds),
            center: body.center,
            size: body.size,
            volume: eval
                .raw
                .get("bodies")
                .and_then(Value::as_array)
                .and_then(|rows| rows.get(index))
                .and_then(|row| row.get("volume_mm3"))
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite()),
            faces: eval
                .raw
                .get("bodies")
                .and_then(Value::as_array)
                .and_then(|rows| rows.get(index))
                .and_then(|row| row.get("faces"))
                .and_then(Value::as_u64),
        })
        .collect();
    if !notes.is_empty() {
        // Match each measured body to a distinct stored center before allowing the
        // explicitly unmeasured source bodies to account for remaining centers.
        let mut remaining = stored.to_vec();
        for body in &placed {
            let Some(index) = remaining.iter().position(|want| {
                bodies_match(
                    Some(std::slice::from_ref(want)),
                    Some(std::slice::from_ref(body)),
                )
            }) else {
                return (
                    Outcome::Unverified(
                        "measured checkpoint body does not match the source".to_owned(),
                    ),
                    None,
                    notes,
                );
            };
            remaining.remove(index);
        }
        if remaining.len() > notes.len() {
            return (
                Outcome::Unverified("checkpoint has additional unmeasured bodies".to_owned()),
                None,
                notes,
            );
        }
    }
    (Outcome::Matches, Some(placed), notes)
}

/// One body's volume and box as SolidCraft measures it, for comparing a retained prefix with
/// the source's final shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Extent {
    pub(crate) volume: f64,
    pub(crate) bounds: ([f64; 3], [f64; 3]),
}

/// Every body of a design that SolidCraft evaluated without error, with its box. `None` when
/// the design does not evaluate or any body lacks a box: an unmeasured body proves nothing.
pub(crate) fn extents(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    label: &str,
    design: &[u8],
) -> Option<Vec<Extent>> {
    let Ok(Evaluation::Done(eval)) = evaluate(cli, timeout, label, design) else {
        return None;
    };
    if !eval.errors.is_empty() {
        return None;
    }
    eval.bodies
        .iter()
        .map(|body| {
            Some(Extent {
                volume: body.volume,
                bounds: body.bounds?,
            })
        })
        .collect()
}

/// Why the replay of a retained prefix cannot be the state before the features the source has
/// after it, when none of those can build beyond it: the source's final shape reaches past the
/// prefix's box, or, when they only remove material (`removes`), holds over 5% more material than the
/// prefix (SolidCraft measures volumes from meshes, which agree to about 1%). Those features would have to build what the prefix lacks, so the prefix is a
/// different body: a profile region chosen without proof is the usual cause.
pub(crate) fn prefix_misses_source(
    prefix: &[Extent],
    source: &[Extent],
    removes: bool,
) -> Option<String> {
    if prefix.is_empty() || source.is_empty() {
        return None;
    }
    let union = |bodies: &[Extent]| {
        let mut bounds = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for body in bodies {
            for ((low, high), (body_low, body_high)) in bounds
                .0
                .iter_mut()
                .zip(bounds.1.iter_mut())
                .zip(body.bounds.0.iter().zip(body.bounds.1.iter()))
            {
                *low = low.min(*body_low);
                *high = high.max(*body_high);
            }
        }
        bounds
    };
    let (kept_low, kept_high) = union(prefix);
    let (final_low, final_high) = union(source);
    let diagonal = final_low
        .iter()
        .zip(final_high.iter())
        .map(|(low, high)| (high - low).powi(2))
        .sum::<f64>()
        .sqrt();
    // The larger of half a millimeter and 1% of the final shape's diagonal.
    let slack = (diagonal * 0.01).max(0.5);
    let axes = kept_low
        .iter()
        .zip(kept_high.iter())
        .zip(final_low.iter().zip(final_high.iter()));
    for (((kept_low, kept_high), (final_low, final_high)), name) in axes.zip(["X", "Y", "Z"]) {
        let short = (kept_low - final_low).max(final_high - kept_high);
        if short.is_finite() && short > slack {
            return Some(format!(
                "the retained features' body ends {short:.1} mm inside the source's final \
                 shape along {name}, and no feature after them builds material"
            ));
        }
    }
    if removes {
        let kept: f64 = prefix.iter().map(|body| body.volume).sum();
        let wanted: f64 = source.iter().map(|body| body.volume).sum();
        if wanted.is_finite() && kept.is_finite() && wanted - kept > wanted.abs() * 0.05 {
            return Some(format!(
                "the retained features' bodies hold {kept:.0} mm3 where the source's final shape \
                 holds {wanted:.0} mm3, and no feature after them builds material"
            ));
        }
    }
    None
}

/// Why the replay of a retained prefix is in another place than the source's final shape: no
/// kept body shares any volume with any final body, judged by their boxes. Later features that
/// add or cut material leave some of a body where it was, so this holds even when one of them
/// was not read. Bodies that overlap only in part prove nothing and are not refused.
pub(crate) fn prefix_apart_from_source(prefix: &[Extent], source: &[Extent]) -> Option<String> {
    let apart = |kept: &Extent, last: &Extent| (0..3).any(|axis| boxes_apart(kept, last, axis));
    if prefix.is_empty()
        || source.is_empty()
        || !prefix
            .iter()
            .all(|kept| source.iter().all(|last| apart(kept, last)))
    {
        return None;
    }
    if let ([kept], [last]) = (prefix, source) {
        let gap = |axis: &usize| axis_overlap(kept, last, *axis);
        if let Some(axis) = (0..3)
            .filter(|axis| boxes_apart(kept, last, *axis))
            .min_by(|a, b| gap(a).total_cmp(&gap(b)))
        {
            let span = |body: &Extent| Some((*body.bounds.0.get(axis)?, *body.bounds.1.get(axis)?));
            let ((low, high), (last_low, last_high)) = (span(kept)?, span(last)?);
            let name = ["X", "Y", "Z"].get(axis)?;
            return Some(format!(
                "the retained features' body lies outside the source's final shape: along {name} \
                 it runs from {low:.1} to {high:.1} mm, the final shape from {last_low:.1} to \
                 {last_high:.1} mm"
            ));
        }
    }
    Some("the retained features' bodies all lie outside the source's final shape".to_owned())
}

fn axis_overlap(a: &Extent, b: &Extent, axis: usize) -> f64 {
    let side = |body: &Extent| {
        body.bounds
            .0
            .get(axis)
            .zip(body.bounds.1.get(axis))
            .map(|(low, high)| (*low, *high))
    };
    match (side(a), side(b)) {
        (Some((a_low, a_high)), Some((b_low, b_high))) => a_high.min(b_high) - a_low.max(b_low),
        _ => f64::NAN,
    }
}

/// Whether two boxes are apart along `axis` or touch there. An overlap below 1% of the thinner
/// box, and at most 0.01 mm, is a touch. A flat sheet has no thickness to share, so it must be
/// clear of the other box.
fn boxes_apart(a: &Extent, b: &Extent, axis: usize) -> bool {
    let thin = axis_overlap(a, a, axis).min(axis_overlap(b, b, axis));
    let touch = if thin > 1e-6 {
        (thin * 0.01).min(0.01)
    } else {
        -0.01
    };
    axis_overlap(a, b, axis) <= touch
}

/// The source's solid and a candidate's replay compared directly in one SolidCraft session:
/// the largest distance between their surfaces and each one's face count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Deviation {
    /// The largest distance (mm) from either surface to the other.
    pub max: f64,
    /// The diagonal (mm) of the source solid's box.
    pub size: f64,
    /// Faces of the replayed body, then of the source's.
    pub faces: Option<(usize, usize)>,
}

impl Deviation {
    /// Whether the surfaces agree within the allowance the box comparison gives a body's
    /// extremes, which are points on its surface: 0.01 mm, or two meshes' chords of its size.
    pub(crate) fn within(&self) -> bool {
        let (minimum, share) = POSITION_BOX_ALLOWANCE;
        within(self.max, (share * self.size).max(minimum))
    }
}

/// Samples per comparison, at most: SolidCraft coarsens its spacing for larger surfaces, so a
/// large body costs no more than this.
const DEVIATION_POINTS: u64 = 200_000;

/// Loads the source's solid (the Import `original`, suppressed in `design`) beside the replayed
/// history, which must hold the design's only other body, and compares the two. `None` when
/// that cannot be done: more bodies than two, a host without the command, a timeout.
pub(crate) fn deviation(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    original: u64,
) -> Option<Deviation> {
    let script = [
        serde_json::json!({"command": "timeline.suppress", "params": {"feature": original, "suppressed": false}}),
        serde_json::json!({"command": "inspect.compare", "params": {"tolerance": 0.001, "max_points": DEVIATION_POINTS}}),
    ];
    let results = cli.run(design, &script, timeout, "deviation").ok()?;
    let compared = results.get(1)?;
    parsed_deviation(compared)
}

fn parsed_deviation(compared: &Value) -> Option<Deviation> {
    let max = compared.pointer("/deviation/max_mm")?.as_f64()?;
    let corner = |end: &str| -> Option<Vec<f64>> {
        compared
            .pointer(&format!("/b/bbox/{end}"))?
            .as_array()?
            .iter()
            .map(Value::as_f64)
            .collect()
    };
    let (low, high) = (corner("min")?, corner("max")?);
    let size = low
        .iter()
        .zip(&high)
        .map(|(a, b)| (b - a) * (b - a))
        .sum::<f64>()
        .sqrt();
    let faces = |side: &str| {
        compared
            .pointer(&format!("/{side}/faces"))
            .and_then(Value::as_u64)
            .and_then(|count| usize::try_from(count).ok())
    };
    (max.is_finite() && size.is_finite() && low.len() == 3).then_some(Deviation {
        max,
        size,
        faces: faces("a").zip(faces("b")),
    })
}

/// Compare every replayed body's surface with its uniquely matching source body.
/// Names are discovered before and after enabling the source import. Colliding
/// names, duplicate geometric matches and incomplete measurements remain unknown.
pub(crate) fn body_set_deviation(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    original: u64,
) -> Option<Result<Deviation, String>> {
    let work = crate::work::Budget::calls(timeout, "body-set deviation");
    body_set_deviation_work(cli, timeout, design, original, &work)
}

fn body_set_deviation_work(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    original: u64,
    work: &crate::work::Budget,
) -> Option<Result<Deviation, String>> {
    if let Err(why) = work.charge() {
        return Some(Err(why));
    }
    let inspect = serde_json::json!({"command":"document.inspect","params":{"measure":true}});
    let replayed = cli
        .run(
            design,
            std::slice::from_ref(&inspect),
            timeout,
            "extent bodies",
        )
        .ok()?;
    let replayed = replayed.first()?;
    let evaluated = parse(replayed).ok()?;
    if !evaluated.errors.is_empty() {
        return None;
    }
    let bodies = replayed.get("bodies")?.as_array()?;
    if bodies.is_empty() || bodies.len() > 8 {
        return None;
    }
    let names: std::collections::BTreeSet<_> = bodies
        .iter()
        .map(|b| b.get("name")?.as_str())
        .collect::<Option<_>>()?;
    if names.len() != bodies.len() {
        return None;
    }
    let enable = serde_json::json!({"command":"timeline.suppress","params":{"feature":original,"suppressed":false}});
    if let Err(why) = work.charge() {
        return Some(Err(why));
    }
    let remaining = timeout;
    let combined = cli
        .run(
            design,
            &[enable.clone(), inspect],
            remaining,
            "extent source bodies",
        )
        .ok()?;
    let combined = combined.get(1)?;
    if !parse(combined).ok()?.errors.is_empty() {
        return None;
    }
    let all = combined.get("bodies")?.as_array()?;
    if all.len() != bodies.len().checked_mul(2)? {
        return None;
    }
    let all_names: std::collections::BTreeSet<_> = all
        .iter()
        .map(|b| b.get("name")?.as_str())
        .collect::<Option<_>>()?;
    if all_names.len() != all.len() || !names.is_subset(&all_names) {
        return None;
    }
    let mut sources: Vec<_> = all
        .iter()
        .filter(|b| {
            b.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| !names.contains(n))
        })
        .collect();
    if sources.len() != bodies.len() {
        return None;
    }
    let measure = |body: &Value| -> Option<Measured> {
        parse(&serde_json::json!({"bodies":[body]}))
            .ok()?
            .bodies
            .into_iter()
            .next()
    };
    for body in bodies {
        let named = all
            .iter()
            .find(|other| other.get("name") == body.get("name"))?;
        if !matches!(
            match_complete_bodies(&[measure(body)?], &[measure(named)?]),
            Outcome::Matches
        ) {
            return None;
        }
    }
    let mut script = vec![enable];
    for body in bodies {
        let measured = measure(body)?;
        let matches: Vec<_> = sources
            .iter()
            .enumerate()
            .filter_map(|(i, source)| {
                let expected = measure(source)?;
                matches!(
                    match_complete_bodies(std::slice::from_ref(&measured), &[expected]),
                    Outcome::Matches
                )
                .then_some(i)
            })
            .collect();
        let [index] = matches.as_slice() else {
            return None;
        };
        let source = sources.remove(*index);
        script.push(serde_json::json!({"command":"inspect.compare","params":{
            "a":body.get("name")?.as_str()?,"b":source.get("name")?.as_str()?,
            "tolerance":0.001,"max_points":DEVIATION_POINTS
        }}));
    }
    if let Err(why) = work.charge() {
        return Some(Err(why));
    }
    let remaining = timeout;
    let results = cli
        .run(design, &script, remaining, "extent surfaces")
        .ok()?;
    if results.len() != script.len() {
        return None;
    }
    let mut total = Deviation {
        max: 0.0,
        size: 0.0,
        faces: Some((0, 0)),
    };
    for result in results.iter().skip(1) {
        for side in ["a", "b"] {
            for end in ["min", "max"] {
                if result
                    .pointer(&format!("/{side}/bbox/{end}"))?
                    .as_array()?
                    .len()
                    != 3
                {
                    return None;
                }
            }
        }
        let deviation = parsed_deviation(result)?;
        let (a, b) = deviation.faces?;
        if a == 0 || b == 0 {
            return None;
        }
        if !deviation.within() {
            return Some(Err(
                "the replayed body's surfaces differ from the source checkpoint".to_owned(),
            ));
        }
        total.max = total.max.max(deviation.max);
        total.size = total.size.max(deviation.size);
        let (left, right) = total.faces?;
        total.faces = Some((left.checked_add(a)?, right.checked_add(b)?));
    }
    Some(Ok(total))
}

#[cfg(test)]
mod extent_surface_tests {
    use super::*;
    use serde_json::json;

    #[derive(Clone, Copy, Debug)]
    enum Fault {
        None,
        Names,
        Renamed,
        Area,
        Faces,
        Bounds,
        Surface,
    }

    #[derive(Debug)]
    struct Host(Fault);

    fn body(name: &str, side: f64, x: f64) -> Value {
        json!({"name":name,"volume_mm3":side*side*side,"area_mm2":6.0*side*side,
            "faces":6,"bbox":{"min":[x,0.0,0.0],"max":[x+side,side,side]}})
    }

    impl SolidCraftEvaluator for Host {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Err("not used by surface comparison".to_owned())
        }

        fn run(
            &self,
            _: &[u8],
            commands: &[Value],
            _: Duration,
            label: &str,
        ) -> Result<Vec<Value>, String> {
            let replayed = vec![body("R0", 1.0, 0.0), body("R1", 2.0, 5.0)];
            match label {
                "extent bodies" => Ok(vec![json!({"bodies":replayed})]),
                "extent source bodies" => {
                    let mut first = body("S0", 1.0, 0.0);
                    if matches!(self.0, Fault::Names) {
                        if let Some(fields) = first.as_object_mut() {
                            fields.insert("name".to_owned(), json!("R0"));
                        }
                    }
                    let mut second = body("S1", 2.0, 5.0);
                    if matches!(self.0, Fault::Area) {
                        if let Some(fields) = second.as_object_mut() {
                            fields.remove("area_mm2");
                        }
                    }
                    let mut all = if matches!(self.0, Fault::Renamed) {
                        vec![body("R0", 2.0, 5.0), body("R1", 1.0, 0.0)]
                    } else {
                        replayed
                    };
                    all.extend([first, second]);
                    Ok(vec![json!({}), json!({"bodies":all})])
                }
                "extent surfaces" => {
                    assert!(!matches!(self.0, Fault::Renamed));
                    let mut results = vec![json!({})];
                    for command in commands.iter().skip(1) {
                        let a = command.pointer("/params/a").and_then(Value::as_str);
                        let b = command.pointer("/params/b").and_then(Value::as_str);
                        assert_ne!(a, b);
                        let (side, x) = if a == Some("R0") {
                            (1.0, 0.0)
                        } else {
                            (2.0, 5.0)
                        };
                        let mut left = body("a", side, x);
                        if matches!(self.0, Fault::Faces) {
                            if let Some(fields) = left.as_object_mut() {
                                fields.remove("faces");
                            }
                        }
                        if matches!(self.0, Fault::Bounds) {
                            if let Some(fields) =
                                left.get_mut("bbox").and_then(Value::as_object_mut)
                            {
                                fields.insert("max".to_owned(), json!([1.0, 1.0]));
                            }
                        }
                        results.push(json!({"a":left,"b":body("b",side,x),"deviation":{"max_mm":if matches!(self.0,Fault::Surface) {1.0} else {0.0}}}));
                    }
                    Ok(results)
                }
                _ => Err("unexpected request".to_owned()),
            }
        }
    }

    #[derive(Debug)]
    struct Delayed(Duration);
    impl SolidCraftEvaluator for Delayed {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Err("unexpected request to synthetic evaluator".to_owned())
        }
        fn run(
            &self,
            design: &[u8],
            commands: &[Value],
            timeout: Duration,
            label: &str,
        ) -> Result<Vec<Value>, String> {
            std::thread::sleep(self.0);
            Host(Fault::None).run(design, commands, timeout, label)
        }
    }

    #[derive(Debug)]
    struct EmptyTopology(Duration);
    impl SolidCraftEvaluator for EmptyTopology {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Err("unexpected request to synthetic evaluator".to_owned())
        }
        fn run(
            &self,
            _: &[u8],
            _: &[Value],
            _: Duration,
            label: &str,
        ) -> Result<Vec<Value>, String> {
            std::thread::sleep(self.0);
            Ok(if label == "bodies" {
                vec![json!({}), json!({"bodies":[]})]
            } else {
                vec![json!({})]
            })
        }
    }

    #[test]
    fn blend_proof_call_exhaustion_has_the_same_reason_with_a_slow_host() {
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let work = crate::work::Budget::new(1, "blend proofs");
                let host = EmptyTopology(delay);
                let counted = crate::evaluator::Counted {
                    evaluator: &host,
                    work: &work,
                };
                let result =
                    replay_edges(&counted, Duration::from_secs(5), &[], &[1], false, false);
                assert_eq!(result.unwrap_err(), work.reason());
                let result =
                    replay_edges(&host, Duration::from_secs(5), &[], &[1], false, false).unwrap();
                assert_eq!(result.len(), 1);
                assert!(result.first().unwrap().as_ref().unwrap().bodies.is_empty());
            }
        }
    }

    #[test]
    fn body_set_work_exhaustion_is_repeatable_and_independent_of_evaluator_speed() {
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let work = crate::work::Budget::new(2, "body-set deviation");
                let result =
                    body_set_deviation_work(&Delayed(delay), Duration::from_secs(5), &[], 5, &work);
                assert_eq!(result, Some(Err(work.reason())));
                let result = body_set_deviation(&Delayed(delay), Duration::from_secs(5), &[], 5)
                    .unwrap()
                    .unwrap();
                assert!(result.within());
            }
        }
    }

    #[test]
    fn every_body_needs_unique_names_complete_measurements_and_matching_surfaces() {
        let result = body_set_deviation(&Host(Fault::None), Duration::from_secs(5), &[], 5)
            .unwrap()
            .unwrap();
        assert!(result.within());
        assert_eq!(result.faces, Some((12, 12)));
        for fault in [
            Fault::Names,
            Fault::Renamed,
            Fault::Area,
            Fault::Faces,
            Fault::Bounds,
        ] {
            assert!(
                body_set_deviation(&Host(fault), Duration::from_secs(5), &[], 5).is_none(),
                "{fault:?}"
            );
        }
        assert!(
            body_set_deviation(&Host(Fault::Surface), Duration::from_secs(5), &[], 5)
                .unwrap()
                .is_err()
        );
    }
}

/// Where a replayed body is: the center and diagonal of its box, when SolidCraft gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub lengths: Option<[f64; 3]>,
    pub center: Option<[f64; 3]>,
    pub size: Option<f64>,
    pub volume: Option<f64>,
    pub faces: Option<u64>,
}

/// A body the source stores in a history state: the center of its box, and whether that box
/// is the solid's own (`exact`) or one over points sampled on its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StoredBody {
    pub lengths: Option<[f64; 3]>,
    pub center: [f64; 3],
    pub exact: bool,
    pub volume: Option<f64>,
    pub faces: Option<u64>,
}

// (Minimum millimeters, share of the replayed box diagonal). A box over the body's own
// edge vertices, interior samples and proven arc extremes can only miss an extreme inside
// a face or between samples. For the parts this checks, that moves the center by a small
// fraction of the size, never by a large share of it.
const APPROXIMATE_BODY_CENTER_TOLERANCE: (f64, f64) = crate::tolerances::STORED_SAMPLED;

/// What to say when a replayed partial history doesn't hold the bodies the source stores at
/// the same point (`stored`): fewer bodies, or a stored body with no replayed body whose box
/// center is near enough. An exact stored box is the solid's own, so its center must be within
/// the larger of 0.5 mm and 1% of the replayed body's box diagonal. A box over edge vertices,
/// interior samples and proven arc extremes allows the larger of 1 mm and 2% of that diagonal.
/// The source's list can leave bodies out, so a replay with more bodies than it lists isn't
/// a difference.
pub(crate) fn bodies_differ(
    stored: Option<&[StoredBody]>,
    replayed: Option<&[Placed]>,
) -> Option<String> {
    stored_bodies_differ(stored, replayed, false)
}

/// Profile inference also checks each paired body's available shape measures.
pub(crate) fn profile_bodies_differ(
    stored: Option<&[StoredBody]>,
    replayed: Option<&[Placed]>,
) -> Option<String> {
    stored_bodies_differ(stored, replayed, true)
}

fn stored_bodies_differ(
    stored: Option<&[StoredBody]>,
    replayed: Option<&[Placed]>,
    measures: bool,
) -> Option<String> {
    let (stored, replayed) = (stored?, replayed?);
    let bodies = |count: usize| format!("{count} bod{}", if count == 1 { "y" } else { "ies" });
    if stored.len() > replayed.len() {
        return Some(format!(
            "the retained features give {} where the source has {} at the same point",
            bodies(replayed.len()),
            bodies(stored.len())
        ));
    }
    let mut free = Vec::new();
    for body in replayed {
        free.push((body.center?, body.size?, body));
    }
    let distance = |a: &[f64; 3], b: &[f64; 3]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y) * (x - y))
            .sum::<f64>()
            .sqrt()
    };
    for body in stored {
        let (minimum, share) = if body.exact {
            crate::tolerances::STORED_EXACT
        } else {
            APPROXIMATE_BODY_CENTER_TOLERANCE
        };
        let nearest = free
            .iter()
            .enumerate()
            .map(|(slot, (at, size, _))| {
                (
                    slot,
                    distance(&body.center, at),
                    (size * share).max(minimum),
                )
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        if nearest.1 > nearest.2 {
            return Some(format!(
                "a retained body sits {:.1} mm from where the source has it at the same point",
                nearest.1
            ));
        }
        if measures {
            let (_, _, got) = free.get(nearest.0)?;
            if let (Some(want), Some(got)) = (body.volume, got.volume) {
                if !within(
                    (want - got).abs(),
                    VOLUME_TOLERANCE * want.abs().max(got.abs()),
                ) {
                    return Some(format!("a retained body's volume is {got:.6} mm³, the source's {want:.6} mm³ at the same point"));
                }
            }
            if let (Some(want), Some(got)) = (body.faces, got.faces) {
                if want != got {
                    return Some(format!("a retained body's face count is {got}, the source's {want} at the same point"));
                }
            }
        }
        free.remove(nearest.0);
    }
    None
}

/// Whether the replay holds exactly the bodies `stored`: as many, each with a body of its own
/// that has the same box, volume and face count. Unlike [`bodies_differ`], one body more is a
/// difference, because the caller vouches for a complete list. `None` when a replayed body has
/// no measured box or volume.
pub(crate) fn same_as_stored(
    stored: &[StoredBody],
    replayed: &[Placed],
) -> Option<Result<(), String>> {
    let count = |bodies: usize| format!("{bodies} bod{}", if bodies == 1 { "y" } else { "ies" });
    if stored.len() != replayed.len() {
        return Some(Err(format!(
            "the replay has {} where the source has {} at the same point",
            count(replayed.len()),
            count(stored.len())
        )));
    }
    if replayed.iter().any(|body| {
        body.center.is_none()
            || body.size.is_none()
            || body.lengths.is_none()
            || body.volume.is_none()
    }) {
        return None;
    }
    let agrees = |want: &StoredBody, got: &Placed| -> Option<bool> {
        let (minimum, share) = crate::tolerances::STORED_EXACT;
        let allowed = (got.size? * share).max(minimum);
        // Each corner may move by the allowance, so a side may change by twice that.
        let sides = want
            .lengths?
            .iter()
            .zip(&got.lengths?)
            .all(|(a, b)| within((a - b).abs(), 2.0 * allowed));
        let (volume, measured) = (want.volume?, got.volume?);
        Some(
            within(center_distance(&want.center, &got.center?), allowed)
                && sides
                && within(
                    (volume - measured).abs(),
                    VOLUME_TOLERANCE * volume.abs().max(measured.abs()),
                )
                && want.faces.zip(got.faces).is_none_or(|(a, b)| a == b),
        )
    };
    let mut free: Vec<&Placed> = replayed.iter().collect();
    for body in stored {
        let Some(slot) = free.iter().position(|got| agrees(body, got) == Some(true)) else {
            return Some(Err(
                "no replayed body has the box, volume, and faces of a body the source has at the \
                 same point"
                    .to_owned(),
            ));
        };
        free.remove(slot);
    }
    Some(Ok(()))
}

/// Whether two designs replay to the same solids: as many bodies, each with a partner of the
/// same volume, area, box, center of mass and face count. The two holes of a mirrored pair leave
/// everything alike but the center of mass. `None` when either design fails or a measure is
/// missing.
pub(crate) fn same_solids(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    one: &[u8],
    other: &[u8],
) -> Option<bool> {
    let measured = |design: &[u8]| -> Option<Vec<SolidMeasure>> {
        let Ok(Evaluation::Done(eval)) = evaluate(cli, timeout, "same solids", design) else {
            return None;
        };
        if !eval.errors.is_empty() || eval.bodies.is_empty() {
            return None;
        }
        let rows = eval.raw.get("bodies")?.as_array()?;
        eval.bodies
            .iter()
            .zip(rows)
            .map(|(body, row)| SolidMeasure::of(body, row))
            .collect()
    };
    let (one, mut other) = (measured(one)?, measured(other)?);
    if one.len() != other.len() {
        return Some(false);
    }
    for body in &one {
        let Some(slot) = other.iter().position(|candidate| body.same(candidate)) else {
            return Some(false);
        };
        other.remove(slot);
    }
    Some(true)
}

/// Everything SolidCraft measures of one solid.
struct SolidMeasure {
    volume: f64,
    area: f64,
    size: f64,
    /// The box's two corners and the center of mass.
    points: [[f64; 3]; 3],
    faces: u64,
}

impl SolidMeasure {
    fn of(body: &Measured, row: &Value) -> Option<Self> {
        let (low, high) = body.bounds?;
        Some(Self {
            volume: row
                .get("volume_mm3")?
                .as_f64()
                .filter(|volume| volume.is_finite() && !body.unmeasured)?,
            area: body.area.filter(|area| area.is_finite())?,
            size: body.size?,
            points: [low, high, evidence::vector(row.get("center_of_mass"))?],
            faces: body.faces?,
        })
    }

    fn same(&self, other: &Self) -> bool {
        let share = crate::tolerances::SAME_SOLID_RELATIVE;
        let alike = |a: f64, b: f64| within((a - b).abs(), share * a.abs().max(b.abs()));
        self.faces == other.faces
            && alike(self.volume, other.volume)
            && alike(self.area, other.area)
            && self
                .points
                .iter()
                .zip(&other.points)
                .all(|(a, b)| within(center_distance(a, b), share * self.size.max(other.size)))
    }
}

/// Whether the replay positively matches the bodies the source stores at the same point: the
/// source stores some, every replayed body has a measured center and size, and each stored
/// center has its own replayed body within the stored-body tolerance. As in [`bodies_differ`],
/// more replayed bodies than the source lists are no difference (its list can leave bodies
/// out). Unlike it, a replayed body it cannot measure is no match. It compares centers within
/// tolerances, not shapes.
pub(crate) fn bodies_match(stored: Option<&[StoredBody]>, replayed: Option<&[Placed]>) -> bool {
    match (stored, replayed) {
        (Some(stored), Some(replayed)) => {
            !stored.is_empty()
                && replayed
                    .iter()
                    .all(|body| body.center.is_some() && body.size.is_some())
                && bodies_differ(Some(stored), Some(replayed)).is_none()
        }
        _ => false,
    }
}

/// Whether every stored and every replayed body states a volume and a face count, and the
/// replay holds exactly the stored bodies with the same measures. A step read as changing no
/// shape needs this much.
pub(crate) fn whole_shape_matches(
    stored: Option<&[StoredBody]>,
    replayed: Option<&[Placed]>,
) -> bool {
    stored.zip(replayed).is_some_and(|(stored, replayed)| {
        stored.len() == replayed.len()
            && stored
                .iter()
                .all(|body| body.volume.is_some() && body.faces.is_some())
            && replayed
                .iter()
                .all(|body| body.volume.is_some() && body.faces.is_some())
    }) && bodies_match(stored, replayed)
        && recorded_shape_matches(stored, replayed)
}

/// Whether each stored body agrees with its replayed one in every measure the source records:
/// its box lengths, volume and face count. A measure the source does not record is no
/// difference. Use it with [`bodies_match`], which requires the centers.
pub(crate) fn recorded_shape_matches(
    stored: Option<&[StoredBody]>,
    replayed: Option<&[Placed]>,
) -> bool {
    let (Some(bodies), Some(placed)) = (stored, replayed) else {
        return false;
    };
    let mut free: Vec<&Placed> = placed.iter().collect();
    for body in bodies {
        let distance = |placed: &Placed| {
            placed.center.map_or(f64::INFINITY, |at| {
                at.iter()
                    .zip(body.center)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum()
            })
        };
        let Some((slot, got)) = free
            .iter()
            .enumerate()
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map(|(slot, got)| (slot, **got))
        else {
            return false;
        };
        if let Some(want) = body.lengths {
            let (minimum, share) = if body.exact {
                crate::tolerances::STORED_EXACT
            } else {
                APPROXIMATE_BODY_CENTER_TOLERANCE
            };
            let (Some(lengths), Some(size)) = (got.lengths, got.size) else {
                return false;
            };
            let allowed = 2.0 * (size * share).max(minimum);
            if want
                .iter()
                .zip(lengths)
                .any(|(a, b)| !a.is_finite() || !b.is_finite() || (a - b).abs() > allowed)
            {
                return false;
            }
        }
        free.remove(slot);
    }
    profile_bodies_differ(stored, replayed).is_none()
}

/// How the material a step leaves differs from the bodies the source stores after it. Centers
/// alone cannot show a small cut through a second wall, so every body needs a volume on both
/// sides; `Err` when one has none.
pub(crate) fn stored_material_differs(
    stored: &[StoredBody],
    replayed: Option<&[Placed]>,
) -> Result<Option<String>, String> {
    let replayed = replayed.ok_or("no replayed result bodies are available")?;
    if stored.is_empty()
        || stored.iter().any(|body| body.volume.is_none())
        || replayed
            .iter()
            .any(|body| body.volume.is_none() || body.center.is_none() || body.size.is_none())
    {
        return Err("a result body has no measured volume at this step".to_owned());
    }
    if stored.len() != replayed.len() {
        return Ok(Some(
            "the body count differs from the recorded result at this step".to_owned(),
        ));
    }
    Ok(
        profile_bodies_differ(Some(stored), Some(replayed)).or_else(|| {
            (!recorded_shape_matches(Some(stored), Some(replayed)))
                .then(|| "a body's box differs from the recorded result at this step".to_owned())
        }),
    )
}

fn box_lengths(bounds: Option<([f64; 3], [f64; 3])>) -> Option<[f64; 3]> {
    let (low, high) = bounds?;
    let lengths = [
        high.first()? - low.first()?,
        high.get(1)? - low.get(1)?,
        high.get(2)? - low.get(2)?,
    ];
    lengths
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
        .then_some(lengths)
}

/// Outside cuts must also prove that no material remains outside the estimated region.
/// Pair once by center, then compare that same body's box lengths.
pub(crate) fn outside_bodies_match(
    stored: &[StoredBody],
    replayed: Option<&[Placed]>,
) -> Result<(), String> {
    let missing = "the recorded result has no measured size at this step";
    let replayed = replayed.ok_or(missing)?;
    if stored.is_empty() || stored.len() != replayed.len() {
        return Err(
            "the outside cut's result body count differs from the recorded result".to_owned(),
        );
    }
    let mut free: Vec<_> = replayed.iter().collect();
    for body in stored {
        let want = body.lengths.ok_or(missing)?;
        let (minimum, share) = if body.exact {
            crate::tolerances::STORED_EXACT
        } else {
            crate::tolerances::STORED_SAMPLED
        };
        let mut nearest: Option<(usize, f64, f64)> = None;
        for (slot, got) in free.iter().enumerate() {
            let center = got
                .center
                .ok_or("a replayed result body has no measured center")?;
            let size = got.size.ok_or(missing)?;
            let distance = body
                .center
                .iter()
                .zip(center)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt();
            if nearest.is_none_or(|(_, best, _)| distance < best) {
                nearest = Some((slot, distance, (size * share).max(minimum)));
            }
        }
        let (slot, distance, tolerance) = nearest.ok_or(missing)?;
        let got = free.get(slot).ok_or(missing)?.lengths.ok_or(missing)?;
        if !distance.is_finite()
            || distance > tolerance
            || want
                .iter()
                .zip(got)
                .any(|(a, b)| !a.is_finite() || !b.is_finite() || (a - b).abs() > 2.0 * tolerance)
        {
            return Err(
                "the outside cut's result box differs from the recorded result at this step"
                    .to_owned(),
            );
        }
        free.remove(slot);
    }
    Ok(())
}

/// What is wrong with a design's body `volumes` in SolidCraft, for a design with
/// `bodies.solids` solid bodies (0: not counted): bodies inside out, and solids without a volume.
///
/// A sheet body bounds no volume. SolidCraft 0.23 and newer give it none (read as zero); older
/// releases give it one, of either sign, and do not say which of its bodies are sheets. So as
/// many bodies inside out as the design has sheets are taken for them, and only the rest are
/// reported.
fn volume_problems(volumes: &[f64], bodies: Expected) -> Vec<String> {
    let solids = bodies.solids.saturating_sub(bodies.surfaced);
    let mut problems = Vec::new();
    let inside_out = volumes
        .iter()
        .filter(|v| **v < -NO_VOLUME)
        .count()
        .saturating_sub(bodies.sheets.saturating_add(bodies.surfaced));
    if inside_out > 0 {
        problems.push(format!(
            "SolidCraft reads {inside_out} bod{} inside out, with a negative volume",
            if inside_out == 1 { "y" } else { "ies" }
        ));
    }
    let with_volume = volumes.iter().filter(|v| **v > NO_VOLUME).count();
    if with_volume < solids {
        problems.push(format!(
            "SolidCraft gives {with_volume} of its {solids} solids a volume; the others open as \
             empty shells"
        ));
    }
    problems
}

/// How SolidCraft says a body it imports has a shell that is not closed.
const OPEN_BODY: &str = "imported as an open body";

/// What SolidCraft shows of geometry written as an import.
#[derive(Debug, PartialEq)]
pub(crate) enum Shown {
    /// Geometry with no measured defect or meshing warning.
    Whole,
    /// A measured defect, evaluation failure, or meshing warning; what.
    Short(String),
    /// The check could not be made; why.
    Unchecked(String),
}

/// What a design written as geometry holds, to compare with what SolidCraft shows of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Expected {
    /// Its solid bodies, each of which should have a volume; 0 when not counted.
    pub solids: usize,
    /// Its sheet bodies: open by design, so neither a volume nor an open shell is a fault.
    pub sheets: usize,
    /// Connected regions when the entire source is one solid body; zero otherwise.
    pub single_body_regions: usize,
    /// Solids written as open surfaces because SolidCraft showed nothing of them as solids;
    /// the report already says so, and they are still counted in `solids`.
    pub surfaced: usize,
}

/// A body volume, in cubic millimeters, below which SolidCraft gives the body none.
const NO_VOLUME: f64 = crate::tolerances::NO_VOLUME_MM3;

pub(crate) fn check_import(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    expected: Expected,
) -> (Shown, Option<Opened>) {
    let eval = match evaluate(cli, timeout, "import", design) {
        Ok(Evaluation::Done(eval)) => eval,
        Ok(Evaluation::Failed(why)) => {
            let why = format!("SolidCraft could not evaluate it: {why}");
            return (Shown::Unchecked(why), None);
        }
        Err(why) => return (Shown::Unchecked(why), None),
    };
    if let Some(Outcome::Unverified(why)) = timeline_outcome(&eval) {
        return (Shown::Unchecked(why), None);
    }
    (shown(&eval, expected), Some(Opened::of(&eval)))
}

/// What SolidCraft opens of a written design, without comparing it with anything; `None` when
/// it can't say.
pub(crate) fn opened(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
) -> Option<Opened> {
    // The same run as the opening check of these bytes, which reuses its answer.
    let Ok(Evaluation::Done(eval)) = evaluate(cli, timeout, "opening", design) else {
        return None;
    };
    eval.errors.is_empty().then(|| Opened::of(&eval))
}

/// How much of a design SolidCraft opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Opened {
    /// Its bodies, of any kind.
    pub bodies: u64,
    /// The bodies with a finite, positive volume.
    pub with_volume: u64,
    /// The bodies SolidCraft calls closed, but gives no valid volume.
    pub closed_without_volume: u64,
    /// The faces of all bodies; `None` when SolidCraft doesn't count them for every body.
    pub faces: Option<u64>,
    /// The faces of the bodies that are open surfaces (neither closed nor with a volume);
    /// `None` when SolidCraft doesn't count them for every such body.
    pub open_faces: Option<u64>,
    /// The valid volumes together, in cubic millimeters.
    pub volume: f64,
    /// The sides of the box around all bodies, in millimeters; `None` when SolidCraft gives no
    /// box for one of them.
    pub size: Option<[f64; 3]>,
    /// The areas of all bodies together, in square millimeters; `None` when SolidCraft gives
    /// none for one of them.
    pub area: Option<f64>,
    /// SolidCraft says that it left out or couldn't import some of the geometry.
    pub omitted: bool,
    /// The bodies SolidCraft may show nothing of ([`crate::empty_bodies::is_suspect`]).
    pub empty: u64,
    /// The bodies with a finite, positive volume, one by one.
    pub solids: Vec<Solid>,
    /// The solids SolidCraft names as not imported.
    pub refused: Vec<dutchman_core::MissingBody>,
}

/// One solid as SolidCraft opens it, in millimeters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Solid {
    pub volume: f64,
    /// How far the volume can be off, as SolidCraft measures it from a mesh.
    pub slack: f64,
    /// The sides of its box in ascending order, when SolidCraft gives the box.
    pub sides: Option<[f64; 3]>,
}

impl Solid {
    fn of(body: &Measured) -> Self {
        Self {
            volume: body.volume,
            // Only this side of the comparison is SolidCraft's mesh.
            slack: mesh_slack(body, body) * 0.5,
            sides: body.bounds.map(|([ax, ay, az], [bx, by, bz])| {
                let mut sides = [bx - ax, by - ay, bz - az];
                sides.sort_by(f64::total_cmp);
                sides
            }),
        }
    }
}

impl Opened {
    fn of(eval: &Eval) -> Self {
        let mut opened = Self {
            faces: Some(0),
            open_faces: Some(0),
            omitted: eval.warnings.iter().any(|warning| {
                ["not imported:", "left out:", "could not be meshed"]
                    .iter()
                    .any(|loss| warning.contains(loss))
            }),
            refused: eval
                .warnings
                .iter()
                .flat_map(|warning| crate::missing::refused_solids(warning))
                .collect(),
            ..Self::default()
        };
        for body in &eval.bodies {
            opened.bodies = opened.bodies.saturating_add(1);
            let extent = body
                .bounds
                .map(|(low, high)| crate::empty_bodies::has_extent(&low, &high));
            if crate::empty_bodies::is_suspect(body.faces, extent, body.unmeasured) {
                opened.empty = opened.empty.saturating_add(1);
            }
            if body.volume.is_finite() && body.volume > NO_VOLUME {
                opened.with_volume = opened.with_volume.saturating_add(1);
                opened.volume += body.volume;
                opened.solids.push(Solid::of(body));
            } else if body.closed == Some(true) {
                opened.closed_without_volume = opened.closed_without_volume.saturating_add(1);
            } else {
                opened.open_faces = opened
                    .open_faces
                    .zip(body.faces)
                    .map(|(all, faces)| all.saturating_add(faces));
            }
            opened.faces = opened
                .faces
                .zip(body.faces)
                .map(|(all, faces)| all.saturating_add(faces));
        }
        opened.area = eval
            .bodies
            .iter()
            .map(|body| body.area.filter(|area| area.is_finite()))
            .sum::<Option<f64>>()
            .filter(|_| !eval.bodies.is_empty());
        let mut boxes = eval.bodies.iter().map(|body| body.bounds);
        opened.size = boxes
            .next()
            .flatten()
            .and_then(|first| {
                boxes.try_fold(first, |(low, high), next| {
                    let (next_low, next_high) = next?;
                    let least = |axis: usize| Some(low.get(axis)?.min(*next_low.get(axis)?));
                    let most = |axis: usize| Some(high.get(axis)?.max(*next_high.get(axis)?));
                    Some((
                        [least(0)?, least(1)?, least(2)?],
                        [most(0)?, most(1)?, most(2)?],
                    ))
                })
            })
            .map(|(low, high)| [high[0] - low[0], high[1] - low[1], high[2] - low[2]]);
        opened
    }
}

fn shown(eval: &Eval, expected: Expected) -> Shown {
    let mut problems: Vec<String> = eval.errors.clone();
    problems.extend(volume_problems(&eval.volumes(), expected));
    let wanted = expected.solids.saturating_add(expected.sheets);
    if wanted > 0 && eval.bodies.len() != wanted {
        problems.push(format!(
            "SolidCraft shows {} bodies, but the decoded source requires {wanted}; \
             check the imported geometry before using it",
            eval.bodies.len()
        ));
    }
    if eval.volumes().iter().any(|volume| !volume.is_finite()) {
        problems.push(
            "SolidCraft could not measure a finite volume for every body; check the imported geometry before using it"
                .to_owned(),
        );
    }
    // SolidCraft merges faces that share a surface, so the face count is no measure. An import
    // has no original area or volume to compare, so an open shell is still a fault, except for
    // the design's sheets, which are open by design. SolidCraft may join several warnings.
    let mut sheets = expected.sheets.saturating_add(expected.surfaced);
    problems.extend(
        eval.warnings
            .iter()
            .flat_map(|warning| warning.split("; "))
            .filter_map(|part| {
                if sheets > 0 && part.contains(OPEN_BODY) && !part.contains("could not be meshed") {
                    sheets -= 1;
                    None
                } else {
                    Some(part.to_owned())
                }
            }),
    );
    if problems.is_empty() {
        Shown::Whole
    } else {
        Shown::Short(problems.join("; "))
    }
}

/// Require finite, complete measurements of every source and replayed body for new inference.
/// Keep `match_bodies` permissive for existing replay checks and the earlier two readings.
fn match_complete_bodies(replayed: &[Measured], expected: &[Measured]) -> Outcome {
    let complete = |body: &Measured| {
        body.volume.is_finite()
            && body
                .area
                .is_some_and(|area| area.is_finite() && area >= 0.0)
            && body
                .size
                .is_some_and(|size| size.is_finite() && size >= 0.0)
            && body
                .center
                .is_some_and(|at| at.iter().all(|v| v.is_finite()))
            && body.bounds.is_some_and(|(min, max)| {
                min.iter()
                    .zip(max)
                    .all(|(lo, hi)| lo.is_finite() && hi.is_finite() && *lo <= hi)
            })
    };
    if replayed.is_empty() || expected.is_empty() || !replayed.iter().chain(expected).all(complete)
    {
        return Outcome::Unverified(
            "inference requires finite volume, area, complete bounds, and placement for every body"
                .to_owned(),
        );
    }
    match_bodies(replayed, expected)
}

/// How far a comparison got before it refused with `why`: the later the check that failed,
/// the more of the candidate's measurements matched. Keep in step with [`match_bodies`].
pub(crate) fn mismatch_stage(why: &str) -> u8 {
    [
        "from the original's position",
        "box differs from the original's",
        "a body's volume is",
        "a body's area is",
    ]
    .iter()
    .zip(1..)
    .find_map(|(text, stage)| why.contains(text).then_some(stage))
    .unwrap_or(0)
}

/// The stage of a candidate whose body measures all match but whose surface does not.
pub(crate) const SURFACE_STAGE: u8 = 5;

/// Whether two sets of bodies match, regardless of body order: in position and box,
/// volume, and area, within what SolidCraft's measuring meshes can miss.
fn match_bodies(replayed: &[Measured], expected: &[Measured]) -> Outcome {
    if replayed.len() != expected.len() {
        return Outcome::Differs(format!(
            "{} bodies replayed, {} expected",
            replayed.len(),
            expected.len()
        ));
    }
    let pairs: Vec<(&Measured, &Measured)> = pair_bodies(replayed, expected)
        .into_iter()
        .filter_map(|(got, want)| replayed.get(got).zip(expected.get(want)))
        .collect();
    for (got, want) in &pairs {
        if got.unmeasured || want.unmeasured {
            continue;
        }
        // Placement evidence remains useful even when one evaluator omits bounds.
        // Requiring the complete tuple silently accepted translated rebuilt bodies.
        let (minimum, share) = POSITION_BOX_ALLOWANCE;
        let size = got.size.zip(want.size).map_or(0.0, |(a, b)| a.max(b));
        let allowed = (share * size).max(minimum);
        if let (Some(at), Some(to)) = (got.center, want.center) {
            let shift = center_distance(&at, &to);
            if !within(shift, allowed) {
                return Outcome::Differs(format!(
                    "a body sits {shift:.3} mm from the original's position"
                ));
            }
        }
        if let (Some((min_a, max_a)), Some((min_b, max_b))) = (got.bounds, want.bounds) {
            let difference = min_a
                .iter()
                .chain(&max_a)
                .zip(min_b.iter().chain(&max_b))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            if !within(difference, allowed) {
                return Outcome::Differs(format!(
                    "a body's box differs from the original's by {difference:.3} mm"
                ));
            }
        }
        let (v, w) = (got.volume, want.volume);
        let allowed = (VOLUME_TOLERANCE * v.abs().max(w.abs())).max(mesh_slack(got, want));
        if !within((v - w).abs(), allowed) {
            return Outcome::Differs(format!(
                "a body's volume is {v:.6} mm³, the original's {w:.6} mm³ (difference {:.6} mm³)",
                (v - w).abs()
            ));
        }
        if let (Some(a), Some(b)) = (got.area, want.area) {
            if !within((a - b).abs(), AREA_TOLERANCE * a.abs().max(b.abs())) {
                return Outcome::Differs(format!(
                    "a body's area is {a:.6} mm², the original's {b:.6} mm² (difference {:.6} mm²)",
                    (a - b).abs()
                ));
            }
        }
    }
    // Only an open sheet, which has no volume either, may be the body SolidCraft could not
    // measure. A solid in its place has nothing that matches it.
    let half_measured = || {
        pairs
            .iter()
            .filter(|(got, want)| got.unmeasured != want.unmeasured)
    };
    if let Some((got, want)) = half_measured().find(|(got, want)| got.is_solid() || want.is_solid())
    {
        return Outcome::Differs(if got.unmeasured {
            format!(
                "a body's volume is unknown because SolidCraft could not measure it, the original's \
                 {:.6} mm³",
                want.volume
            )
        } else {
            format!(
                "a body's volume is {:.6} mm³, the original's unknown because SolidCraft could not \
                 measure it",
                got.volume
            )
        });
    }
    if let Some((got, _)) = half_measured().next() {
        return Outcome::Unverified(format!(
            "SolidCraft could not measure every body of the {}",
            if got.unmeasured {
                "rebuild"
            } else {
                "original"
            }
        ));
    }
    Outcome::Matches
}

/// Which body of the rebuild stands for which of the original, by their places in the two lists;
/// a side with more bodies has some left over.
///
/// An unmeasured body reads as zero volume with no box, which an open sheet's measures would
/// match, so the measured bodies pair with each other first: each body of the side that has fewer
/// takes the nearest on the other. An unmeasured body then takes a measured one left over, or
/// another unmeasured one.
fn pair_bodies(replayed: &[Measured], expected: &[Measured]) -> Vec<(usize, usize)> {
    let split = |bodies: &[Measured]| -> (Vec<usize>, Vec<usize>) {
        (0..bodies.len()).partition(|&at| bodies.get(at).is_some_and(|body| !body.unmeasured))
    };
    let ((measured_replayed, lost_replayed), (measured_expected, lost_expected)) =
        (split(replayed), split(expected));
    let fewer_replayed = measured_replayed.len() < measured_expected.len();
    let (fewer, mut others, few, many) = if fewer_replayed {
        (measured_replayed, measured_expected, replayed, expected)
    } else {
        (measured_expected, measured_replayed, expected, replayed)
    };
    let mut pairs = Vec::new();
    for at in fewer {
        let rank = |other: usize| {
            few.get(at).zip(many.get(other)).map(|(one, other)| {
                (
                    one.is_solid() != other.is_solid(),
                    one.center
                        .zip(other.center)
                        .map_or(f64::INFINITY, |(a, b)| center_distance(&a, &b)),
                    (one.volume - other.volume).abs(),
                )
            })
        };
        let nearest = others.iter().enumerate().min_by(|(_, a), (_, b)| {
            rank(**a)
                .zip(rank(**b))
                .map_or(std::cmp::Ordering::Equal, |(a, b)| {
                    a.0.cmp(&b.0)
                        .then(a.1.total_cmp(&b.1))
                        .then(a.2.total_cmp(&b.2))
                })
        });
        if let Some((slot, _)) = nearest {
            pairs.push((at, others.remove(slot)));
        }
    }
    let (lost_few, lost_many) = if fewer_replayed {
        (lost_replayed, lost_expected)
    } else {
        (lost_expected, lost_replayed)
    };
    others.extend(lost_many);
    pairs.extend(lost_few.into_iter().zip(others));
    if !fewer_replayed {
        for pair in &mut pairs {
            *pair = (pair.1, pair.0);
        }
    }
    pairs
}

fn center_distance(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Whether `difference` is no more than `limit`; not when either is not a number.
fn within(difference: f64, limit: f64) -> bool {
    difference <= limit
}

/// The most two SolidCraft measurements of one shape can differ in volume: each mesh's chords
/// sag at most [`MESH_CHORD`] of the body's size from its faces, so it misses at most its area
/// times that. Zero when SolidCraft gives no area or box.
fn mesh_slack(a: &Measured, b: &Measured) -> f64 {
    match (a.area, a.size, b.area, b.size) {
        (Some(area_a), Some(size_a), Some(area_b), Some(size_b)) => {
            let chord = (MESH_CHORD * size_a.max(size_b)).max(MESH_CHORD_FLOOR);
            (area_a.abs() + area_b.abs()) * chord
        }
        _ => 0.0,
    }
}

/// One body as SolidCraft measured it, in millimeters.
#[derive(Clone, Debug, PartialEq)]
struct Measured {
    volume: f64,
    /// Whether SolidCraft names an error for it instead of measuring it ("nonpositive mass or
    /// volume"): its zero volume and missing measures are then no measurement.
    unmeasured: bool,
    /// Whether its shell is closed, when SolidCraft says.
    closed: Option<bool>,
    /// How many faces it has, when SolidCraft says.
    faces: Option<u64>,
    /// Its area, when SolidCraft gives it.
    area: Option<f64>,
    /// The diagonal of its box, when SolidCraft gives it.
    size: Option<f64>,
    /// The center of its box, when SolidCraft gives it.
    center: Option<[f64; 3]>,
    /// The minimum and maximum corners of its box, when SolidCraft gives it.
    bounds: Option<([f64; 3], [f64; 3])>,
}

impl Measured {
    /// Whether it encloses a volume: SolidCraft gives an open body none.
    fn is_solid(&self) -> bool {
        !self.unmeasured && self.closed.unwrap_or(self.volume != 0.0)
    }
}

/// One design as SolidCraft evaluated it.
struct Eval {
    raw: Value,
    bodies: Vec<Measured>,
    errors: Vec<String>,
    /// Warnings on timeline features, such as faces that could not be meshed.
    warnings: Vec<String>,
}

impl Eval {
    fn volumes(&self) -> Vec<f64> {
        self.bodies.iter().map(|body| body.volume).collect()
    }
}

/// Only a named timeline refusal establishes that a feature failed to rebuild.
fn timeline_outcome(eval: &Eval) -> Option<Outcome> {
    if let Some(why) = eval.errors.iter().find(|why| why.starts_with("feature \"")) {
        return Some(Outcome::Differs(why.clone()));
    }
    eval.errors
        .first()
        .map(|why| Outcome::Unverified(why.clone()))
}

enum Evaluation {
    Done(Eval),
    /// SolidCraft ran but did not return a usable evaluation.
    Failed(String),
}

/// Evaluates `design` with the CLI. `Err` when the CLI could not give an answer at all.
fn evaluate(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    name: &str,
    design: &[u8],
) -> Result<Evaluation, String> {
    let value = cli.measure(design, timeout, name)?;
    if let Some(why) = value.get("evaluation_failed").and_then(Value::as_str) {
        return Ok(Evaluation::Failed(why.to_owned()));
    }
    parse(&value).map(Evaluation::Done)
}

// SolidCraft 0.53 requires command scripts to have a .json extension.
// Native designs retain their existing extension, including zip containers.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn evaluator_extension(design: &[u8]) -> &'static str {
    if design.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'[') {
        "json"
    } else {
        "solidcraft"
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn evaluate_json(
    cli: &Path,
    timeout: Duration,
    dir: &Path,
    name: &str,
    design: &[u8],
) -> Result<Value, String> {
    let extension = evaluator_extension(design);
    let input = dir.join(format!("{name}.{extension}"));
    // A script design is staged as `.json` itself, so the result needs a name of its own:
    // otherwise a run that writes nothing would leave the input to be read as its result.
    let output = dir.join(format!("{name}-result.json"));
    std::fs::write(&input, design).map_err(|err| format!("cannot stage the design: {err}"))?;
    // Like every other run of the CLI, retry while the system says it is busy being written.
    let mut child = spawn(cli, "check the written design", |command| {
        command
            .arg("eval")
            .arg(&input)
            .arg("--json-out")
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    })
    .map_err(|err| launch_failure(cli, err))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    blocked_failure(cli).unwrap_or_else(|| crate::evaluator::ran_out(timeout))
                );
            }
            Ok(None) if check_must_stop() => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CHECK_STOPPED_FOR_MEMORY.to_owned());
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(err) => {
                return Err(blocked_failure(cli)
                    .unwrap_or_else(|| format!("cannot wait for {}: {err}", cli.display())))
            }
        }
    };
    if !status.success() {
        if let Some(why) = blocked_failure(cli) {
            return Err(why);
        }
        // A rebuild refusal may still write a complete result naming failed features.
        // Preserve that evidence instead of replacing it with an exit status.
        if !output.is_file() {
            return Ok(
                serde_json::json!({"evaluation_failed": format!("{CLI_NAME} exited with {status}")}),
            );
        }
    }
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(&output)
        .map_err(|err| format!("{CLI_NAME} wrote no result: {err}"))?
        .take((64 << 20) + 1)
        .read_to_string(&mut text)
        .map_err(|err| format!("{CLI_NAME} result could not be read: {err}"))?;
    if text.len() > (64 << 20) {
        return Err(format!("{CLI_NAME} result exceeds 64 MiB"));
    }

    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) if !status.success() => {
            return Ok(
                serde_json::json!({"evaluation_failed": format!("{CLI_NAME} exited with {status}")}),
            );
        }
        Err(err) => return Err(format!("{CLI_NAME} result: {err}")),
    };
    // SolidCraft 0.55 and newer also exit 1 when a body can't be measured; the result still
    // names that body's error beside the bodies it measured, as 0.54 gave it with status 0.
    let names_a_failure = |list: &str| {
        value
            .get(list)
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry
                        .get("error")
                        .and_then(Value::as_str)
                        .is_some_and(|why| !why.is_empty())
                })
            })
    };
    if !status.success() && !names_a_failure("timeline") && !names_a_failure("bodies") {
        return Ok(
            serde_json::json!({"evaluation_failed": format!("{CLI_NAME} exited with {status}")}),
        );
    }
    Ok(value)
}

/// One edge of a body SolidCraft replayed, as `model.edges` gives it: its end vertices, the
/// point halfway along it and its length, in millimeters. Circular carriers are measured
/// separately when a closed blend requests them; ordinary edge/face proofs need no carrier.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReplayedEdge {
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub mid: [f64; 3],
    pub length: f64,
    /// SolidCraft's name for it: the names of the faces it joins, separated by `|`.
    pub name: String,
    /// The index reported in this replay, used only for its carrier measurement.
    pub index: Option<usize>,
    /// Circular carrier confirmed by an additional edge measurement, when requested.
    pub circle: Option<ReplayedCircle>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReplayedCircle {
    pub center: [f64; 3],
    pub axis: [f64; 3],
    pub radius: f64,
    pub length: f64,
    /// Measure can combine several pieces into their complete circular rim.
    pub whole: bool,
}

/// One face of a body SolidCraft replayed, as `model.faces` gives it. `normal` is the
/// outward unit normal of a planar face, `None` for another surface; `cylinder` is set for a
/// circular cylinder.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReplayedFace {
    pub name: String,
    pub area: f64,
    pub normal: Option<[f64; 3]>,
    pub cylinder: Option<ReplayedCylinder>,
    pub point: [f64; 3],
}

/// The circular cylinder a replayed face lies on: a point on its axis, its unit axis and its
/// radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReplayedCylinder {
    pub origin: [f64; 3],
    pub axis: [f64; 3],
    pub radius: f64,
}

/// What SolidCraft rebuilt at one point of a replayed timeline: the bodies with their edges,
/// and when faces were asked for, each body's faces (in the order of the bodies).
#[derive(Clone, Debug, Default)]
pub(crate) struct Replay {
    pub bodies: ReplayedBodies,
    pub faces: Vec<Vec<ReplayedFace>>,
}

/// The bodies at one point of a replayed timeline, each by name with its edges.
pub(crate) type ReplayedBodies = Vec<(String, Vec<ReplayedEdge>)>;

/// How many bodies, and edges in all, one replayed step may report before it is refused.
const REPLAY_BODIES: usize = 1_000;
const REPLAY_EDGES: usize = 200_000;

/// Replays `design` in SolidCraft and reports the bodies and their edges with the timeline
/// rolled to just after each feature id in `after` (in that order): the bodies each later
/// feature starts from. Two CLI calls, however many steps: one finds the bodies at
/// every step, the next their edges. Each gets the same transport timeout. Closed circles
/// optionally request a third pass for circular carriers. Each step is `Err`
/// when a feature before it fails there; the whole is `Err` when SolidCraft gives no answer.
pub(crate) fn replay_edges(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    after: &[u64],
    faces: bool,
    circles: bool,
) -> Result<Vec<Result<Replay, String>>, String> {
    let work = crate::work::Budget::new(3, "blend topology replay");
    work.charge()?;
    let roll = |id: u64| crate::replay::roll_commands(id)[0].clone();
    let mut script = Vec::new();
    for id in after {
        script.extend(crate::replay::roll_commands(*id));
    }
    let results = cli.run(design, &script, timeout, "bodies")?;
    let mut steps = Vec::new();
    for (k, _) in after.iter().enumerate() {
        let inspect = results
            .get(k.saturating_mul(2).saturating_add(1))
            .ok_or_else(|| format!("{CLI_NAME} result is missing a step"))?;
        steps.push(step_bodies(inspect).map(|bodies| Replay {
            bodies,
            faces: Vec::new(),
        }));
    }
    let mut script = Vec::new();
    for (id, step) in after.iter().zip(&steps) {
        script.push(roll(*id));
        if let Ok(replay) = step {
            for (name, _) in &replay.bodies {
                script
                    .push(serde_json::json!({"command": "model.edges", "params": {"body": name}}));
                if faces {
                    script.push(
                        serde_json::json!({"command": "model.faces", "params": {"body": name}}),
                    );
                }
            }
        }
    }
    work.charge()?;
    let results = cli.run(design, &script, timeout, "edges")?;
    let mut at = 0usize;
    for step in &mut steps {
        at = at.saturating_add(1);
        let Ok(replay) = step else { continue };
        let mut total = 0usize;
        for (name, edges) in replay.bodies.iter_mut() {
            let result = results
                .get(at)
                .ok_or_else(|| format!("{CLI_NAME} result is missing a step"))?;
            at = at.saturating_add(1);
            if result.get("body").and_then(Value::as_str) != Some(name.as_str()) {
                return Err(format!(
                    "{CLI_NAME} reported the edges of another body than {name:?}"
                ));
            }
            let rows = result
                .get("edges")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{CLI_NAME} result has no edges for {name:?}"))?;
            total = total.saturating_add(rows.len());
            if total > REPLAY_EDGES {
                return Err(format!(
                    "the replayed bodies have more than {REPLAY_EDGES} edges"
                ));
            }
            *edges = rows.iter().map(replayed_edge).collect::<Result<_, _>>()?;
            if faces {
                let result = results
                    .get(at)
                    .ok_or_else(|| format!("{CLI_NAME} result is missing a step"))?;
                at = at.saturating_add(1);
                let rows = result
                    .get("faces")
                    .and_then(Value::as_array)
                    .ok_or_else(|| format!("{CLI_NAME} result has no faces for {name:?}"))?;
                if rows.len() > REPLAY_EDGES {
                    return Err(format!(
                        "the replayed bodies have more than {REPLAY_EDGES} faces"
                    ));
                }
                replay
                    .faces
                    .push(rows.iter().map(replayed_face).collect::<Result<_, _>>()?);
            }
        }
    }
    if circles {
        work.charge()?;
        measure_circles(cli, timeout, design, after, &mut steps);
    }
    Ok(steps)
}

/// This optional pass must not discard the existing edge/face proof when an evaluator
/// cannot measure circular carriers. Only the new closed-circle proof then refuses.
fn measure_circles(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
    after: &[u64],
    steps: &mut [Result<Replay, String>],
) {
    let mut script = Vec::new();
    let mut locations = Vec::new();
    for (s, (id, step)) in after.iter().zip(steps.iter()).enumerate() {
        let Ok(replay) = step else { continue };
        let [roll, _] = crate::replay::roll_commands(*id);
        script.push(roll);
        for (b, (name, edges)) in replay.bodies.iter().enumerate() {
            for (e, edge) in edges.iter().enumerate() {
                let Some(index) = edge.index else { continue };
                if locations.len() >= REPLAY_EDGES {
                    return;
                }
                locations.push((s, b, e, script.len()));
                script.push(serde_json::json!({"command": "inspect.measure", "params": {
                    "items": [{"type": "edge", "body": name, "index": index, "point": edge.mid}]
                }}));
            }
        }
    }
    if locations.is_empty() {
        return;
    }
    let Ok(results) = cli.run(design, &script, timeout, "circle carriers") else {
        return;
    };
    for (s, b, e, at) in locations {
        let circle = results.get(at).and_then(replayed_circle);
        if let Some(edge) = steps
            .get_mut(s)
            .and_then(|step| step.as_mut().ok())
            .and_then(|step| step.bodies.get_mut(b))
            .and_then(|(_, edges)| edges.get_mut(e))
        {
            edge.circle = circle;
        }
    }
}

fn replayed_circle(row: &Value) -> Option<ReplayedCircle> {
    let [item] = row.get("items")?.as_array()?.as_slice() else {
        return None;
    };
    if item.get("type")?.as_str()? != "edge" {
        return None;
    }
    let whole = match item.get("round")?.as_str()? {
        "circle" => true,
        "arc" => false,
        _ => return None,
    };
    let number = |key| item.get(key)?.as_f64().filter(|value| value.is_finite());
    let radius = number("radius").filter(|radius| *radius > 0.0)?;
    let length = number("length_mm").filter(|length| *length > 0.0)?;
    let analytic_length = number(if whole { "circumference" } else { "arc_length" })?;
    if length.to_bits() != analytic_length.to_bits() {
        // A fitted mesh circle reports its polygon length, whereas an exact circle's
        // length and circumference are the same radius-times-turn calculation in 0.44.1.
        return None;
    }
    let point = |key| -> Option<[f64; 3]> {
        let values = item.get(key)?.as_array()?;
        if values.len() != 3 {
            return None;
        }
        let mut out = [0.0; 3];
        for (slot, value) in out.iter_mut().zip(values) {
            *slot = value.as_f64().filter(|value| value.is_finite())?;
        }
        Some(out)
    };
    let axis = point("axis")?;
    let norm = axis.iter().map(|value| value * value).sum::<f64>().sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return None;
    }
    Some(ReplayedCircle {
        center: point("center")?,
        axis: axis.map(|value| value / norm),
        radius,
        length,
        whole,
    })
}

/// The bodies a `document.inspect` result holds, or the first feature still active that
/// failed.
fn step_bodies(inspect: &Value) -> Result<ReplayedBodies, String> {
    let timeline = inspect
        .get("timeline")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for entry in timeline {
        let active = entry.get("rolled_back").and_then(Value::as_bool) != Some(true)
            && entry.get("suppressed").and_then(Value::as_bool) != Some(true);
        if let (true, Some(error)) = (active, entry.get("error").and_then(Value::as_str)) {
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("?");
            return Err(format!("feature \"{name}\" failed there: {error}"));
        }
    }
    let bodies = inspect
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{CLI_NAME} result has no bodies"))?;
    if bodies.len() > REPLAY_BODIES {
        return Err(format!("more than {REPLAY_BODIES} bodies"));
    }
    bodies
        .iter()
        .map(|body| {
            body.get("name")
                .and_then(Value::as_str)
                .map(|name| (name.to_owned(), Vec::new()))
                .ok_or_else(|| format!("{CLI_NAME} result has a body without a name"))
        })
        .collect()
}

fn replayed_edge(row: &Value) -> Result<ReplayedEdge, String> {
    edge_fields(row).ok_or_else(|| {
        format!("{CLI_NAME} result has an edge without its ends, midpoint, or length")
    })
}

fn replayed_face(row: &Value) -> Result<ReplayedFace, String> {
    let triple = |row: &Value, key: &str| -> Option<[f64; 3]> {
        let values = row.get(key)?.as_array()?;
        if values.len() != 3 {
            return None;
        }
        let mut out = [0.0; 3];
        for (slot, value) in out.iter_mut().zip(values) {
            *slot = value.as_f64().filter(|v| v.is_finite())?;
        }
        Some(out)
    };
    let cylinder = |row: &Value| -> Option<ReplayedCylinder> {
        let cylinder = row.get("cylinder")?;
        Some(ReplayedCylinder {
            origin: triple(cylinder, "origin")?,
            axis: triple(cylinder, "axis")?,
            radius: cylinder
                .get("radius")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v > 0.0)?,
        })
    };
    (|| {
        Some(ReplayedFace {
            name: row.get("name")?.as_str()?.to_owned(),
            area: row
                .get("area")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0)?,
            normal: triple(row, "plane_normal"),
            cylinder: cylinder(row),
            point: triple(row, "point")?,
        })
    })()
    .ok_or_else(|| format!("{CLI_NAME} result has a face without its name, area, or point"))
}

fn edge_fields(row: &Value) -> Option<ReplayedEdge> {
    let point = |key: &str| -> Option<[f64; 3]> {
        let values = row.get(key)?.as_array()?;
        if values.len() != 3 {
            return None;
        }
        let mut out = [0.0; 3];
        for (slot, value) in out.iter_mut().zip(values) {
            *slot = value.as_f64().filter(|v| v.is_finite())?;
        }
        Some(out)
    };
    Some(ReplayedEdge {
        start: point("start")?,
        end: point("end")?,
        mid: point("mid")?,
        length: row
            .get("length")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)?,
        name: row
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        index: row
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|index| usize::try_from(index).ok()),
        circle: None,
    })
}

/// The warnings the CLI prints for reading the STEP file `step`; `None` when the run gave no
/// answer. They go to a file, so a long list cannot stall the run.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn step_warnings(
    cli: &Path,
    timeout: Duration,
    dir: &Path,
    name: &str,
    step: &[u8],
) -> Option<Vec<String>> {
    let input = dir.join(format!("{name}.step"));
    let output = dir.join(format!("{name}-result.json"));
    let log = dir.join(format!("{name}-warnings.txt"));
    std::fs::write(&input, step).ok()?;
    let mut child = spawn(cli, "list the import's warnings", |command| {
        command
            .arg("eval")
            .arg(&input)
            .arg("--allow-errors")
            .arg("--quiet")
            .arg("--json-out")
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).map_or_else(|_| Stdio::null(), Stdio::from));
    })
    .ok()?;
    let status = wait(&mut child, cli, Instant::now().checked_add(timeout)).ok()?;
    if !status.success() {
        return None;
    }
    use std::io::Read;
    let mut text = Vec::new();
    std::fs::File::open(&log)
        .ok()?
        .take(16 << 20)
        .read_to_end(&mut text)
        .ok()?;
    Some(
        String::from_utf8_lossy(&text)
            .lines()
            .filter_map(|line| line.split_once(": warning: "))
            .map(|(_, warning)| warning.to_owned())
            .collect(),
    )
}

/// Runs `script` on `design` with the CLI and returns its per-command results.
#[cfg(all(test, unix))]
pub(crate) fn run_script(
    cli: &Path,
    deadline: Instant,
    dir: &Path,
    name: &str,
    design: &Path,
    script: &[Value],
) -> Result<Vec<Value>, String> {
    run_script_until(cli, Some(deadline), dir, name, design, script)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn run_script_until(
    cli: &Path,
    deadline: Option<Instant>,
    dir: &Path,
    name: &str,
    design: &Path,
    script: &[Value],
) -> Result<Vec<Value>, String> {
    let path = dir.join(format!("{name}.json"));
    let output = dir.join(format!("{name}-out.json"));
    let text =
        serde_json::to_string(script).map_err(|err| format!("cannot write the script: {err}"))?;
    std::fs::write(&path, text).map_err(|err| format!("cannot stage the script: {err}"))?;
    let mut child = spawn(cli, "replay the design's history checks", |command| {
        command
            .arg("run")
            .arg(&path)
            .arg("--in")
            .arg(design)
            .arg("--results")
            .arg("--allow-errors")
            .arg("--json-out")
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    })
    .map_err(|err| launch_failure(cli, err))?;
    let status = wait(&mut child, cli, deadline)?;
    if !status.success() {
        return Err(
            blocked_failure(cli).unwrap_or_else(|| format!("{CLI_NAME} exited with {status}"))
        );
    }
    let text = std::fs::read_to_string(&output)
        .map_err(|err| format!("{CLI_NAME} wrote no result: {err}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|err| format!("{CLI_NAME} result: {err}"))?;
    match value {
        Value::Array(results) => Ok(results),
        _ => Err(format!("{CLI_NAME} result is not a list of results")),
    }
}

/// Runs `script` on `design` and saves the result to `save`, returning the raw
/// `--results` JSON: the list of results, or `{results, error}` when a step failed (nothing
/// is saved then).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn run_and_save(
    cli: &Path,
    deadline: Instant,
    dir: &Path,
    design: &Path,
    save: &Path,
    script: &[Value],
) -> Result<Value, String> {
    let path = dir.join("drawing-script.json");
    let output = dir.join("drawing-out.json");
    let text =
        serde_json::to_string(script).map_err(|err| format!("cannot write the script: {err}"))?;
    std::fs::write(&path, text).map_err(|err| format!("cannot stage the script: {err}"))?;
    let mut child = spawn(cli, "save the drawing", |command| {
        command
            .arg("run")
            .arg(&path)
            .arg("--in")
            .arg(design)
            .arg("--save")
            .arg(save)
            .arg("--results")
            .arg("--json-out")
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    })
    .map_err(|err| launch_failure(cli, err))?;
    let status = wait(&mut child, cli, Some(deadline))?;
    let text = std::fs::read_to_string(&output);
    match text {
        Ok(text) => serde_json::from_str(&text).map_err(|err| format!("{CLI_NAME} result: {err}")),
        Err(err) if status.success() => Err(format!("{CLI_NAME} wrote no result: {err}")),
        Err(_) => {
            Err(blocked_failure(cli).unwrap_or_else(|| format!("{CLI_NAME} exited with {status}")))
        }
    }
}

/// Starts the CLI, retrying while the system says it is busy being written.
/// Keeps a console program this one starts from opening a window of its own, as it does when
/// this one has no console: the desktop app, and the children it converts in. Attached to a
/// terminal it shares that one, where Ctrl+C reaches it.
#[cfg(not(target_family = "wasm"))]
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::io::IsTerminal;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if !std::io::stderr().is_terminal() {
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn spawn(
    cli: &Path,
    purpose: &str,
    configure: impl Fn(&mut Command),
) -> std::io::Result<Process> {
    let mut tries = 0;
    loop {
        let mut command = dutchman_core::background_command(cli);
        configure(&mut command);
        #[cfg(target_os = "linux")]
        check_flatpak_paths(cli, &command)?;
        match command.spawn() {
            Err(err)
                if err.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES =>
            {
                tries += 1;
                std::thread::sleep(POLL);
            }
            Ok(child) => return Ok(Process::started(child, cli, purpose)),
            Err(err) => {
                Process::start_failed(cli, purpose, &err);
                return Err(err);
            }
        }
    }
}

/// Free memory below which a SolidCraft check stops and the design is kept unverified. Above
/// the floor where a conversion itself stops, so a built design is never lost to its check.
#[cfg(not(target_family = "wasm"))]
const CHECK_MEMORY_FLOOR: u64 = 3 << 29;

/// Why a check stopped for memory.
#[cfg(not(target_family = "wasm"))]
const CHECK_STOPPED_FOR_MEMORY: &str =
    "History check stopped: the computer was running low on memory";

/// Whether checks watch memory at all: on unless memory checks are turned off for the run.
#[cfg(not(target_family = "wasm"))]
static CHECKS_WATCH_MEMORY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Turns the memory watch on running checks on or off, for this run.
#[cfg(not(target_family = "wasm"))]
pub fn watch_check_memory(on: bool) {
    CHECKS_WATCH_MEMORY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether this much free memory is too little for a check to carry on.
#[cfg(not(target_family = "wasm"))]
fn below_check_floor(available: Option<u64>) -> bool {
    available.is_some_and(|free| free < CHECK_MEMORY_FLOOR)
}

/// Whether a running check should stop for memory, measuring it now.
#[cfg(not(target_family = "wasm"))]
fn check_must_stop() -> bool {
    if constructing() {
        return false;
    }
    use std::sync::atomic::Ordering;
    #[cfg(debug_assertions)]
    {
        if std::env::var_os("DUTCHMAN_TEST_CHECK_LOW_MEMORY").is_some() {
            return CHECKS_WATCH_MEMORY.load(Ordering::Relaxed);
        }
        // A test's made-up free memory is for the decisions before a check, not during one.
        if std::env::var_os("DUTCHMAN_TEST_MEMORY").is_some() {
            return false;
        }
    }
    if !CHECKS_WATCH_MEMORY.load(Ordering::Relaxed) {
        return false;
    }
    // A previous conversion's memory pressure must never poison this one.
    below_check_floor(dutchman_core::available_memory())
}

/// Waits for `child` until `deadline`, killing it then.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn wait(
    child: &mut Process,
    cli: &Path,
    deadline: Option<Instant>,
) -> Result<std::process::ExitStatus, String> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if deadline.is_some_and(|limit| Instant::now() >= limit) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(blocked_failure(cli)
                    .unwrap_or_else(|| crate::evaluator::ran_out(started.elapsed())));
            }
            Ok(None) if check_must_stop() => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CHECK_STOPPED_FOR_MEMORY.to_owned());
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(err) => {
                return Err(blocked_failure(cli)
                    .unwrap_or_else(|| format!("cannot wait for {}: {err}", cli.display())))
            }
        }
    }
}

/// A measured inspection must provide complete geometry fields, or a named timeline
/// refusal. Incomplete command answers fall back to the full evaluation transport.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn measured_evaluation(value: &Value) -> bool {
    let Some(timeline) = value.get("timeline").and_then(Value::as_array) else {
        return false;
    };
    if timeline.iter().any(|row| {
        row.get("error")
            .is_some_and(|error| !error.is_null() && !error.is_string())
    }) || value.get("ok") == Some(&Value::Bool(false))
        || value.get("success") == Some(&Value::Bool(false))
        || value.get("error").is_some_and(|error| !error.is_null())
        || value
            .get("evaluation_failed")
            .is_some_and(|error| !error.is_null())
    {
        return false;
    }
    let Ok(eval) = parse(value) else { return false };
    if !eval.errors.is_empty() {
        return true;
    }
    // A body-free inspection cannot establish that every sketch was evaluated.
    // Keep the full evaluation path for sketch-only and empty designs.
    if eval.bodies.is_empty() {
        return false;
    }
    let Some(bodies) = value.get("bodies").and_then(Value::as_array) else {
        return false;
    };
    bodies.iter().zip(&eval.bodies).all(|(raw, body)| {
        raw.get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| !name.is_empty())
            && raw.get("volume_mm3").is_some()
            && body.volume.is_finite()
            && body.volume >= 0.0
            && body
                .area
                .is_some_and(|area| area.is_finite() && area >= 0.0)
            && body.center.is_some()
            && body.size.is_some()
            && body
                .bounds
                .is_some_and(|(min, max)| min.iter().zip(max).all(|(low, high)| *low <= high))
    })
}

/// A reusable answer must also pass the geometry reader's existing schema checks.
pub(crate) fn reusable_evaluation(value: &Value) -> bool {
    parse(value).is_ok_and(|eval| timeline_outcome(&eval).is_none())
}

/// The bodies and timeline errors and warnings in a SolidCraft `eval` result.
fn parse(value: &Value) -> Result<Eval, String> {
    let bodies = value
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{CLI_NAME} result has no bodies"))?;
    if bodies.len() > 100_000 {
        return Err("Verification body count exceeds the supported limit".to_owned());
    }
    let bodies = bodies
        .iter()
        .map(|body| {
            // SolidCraft 0.23 and newer give an open body no volume: it bounds none.
            let volume = match body.get("volume_mm3") {
                None | Some(Value::Null) => 0.0,
                Some(volume) => volume
                    .as_f64()
                    .ok_or_else(|| format!("{CLI_NAME} result has a malformed body volume"))?,
            };
            let corner = |end: &str| -> Option<[f64; 3]> {
                let corner = body.pointer(&format!("/bbox/{end}"))?.as_array()?;
                let corner: Option<Vec<f64>> = corner.iter().map(Value::as_f64).collect();
                <[f64; 3]>::try_from(corner?)
                    .ok()
                    .filter(|corner| corner.iter().all(|v| v.is_finite()))
            };
            let bounds = corner("min").zip(corner("max"));
            let size = bounds.map(|(min, max)| {
                min.iter()
                    .zip(&max)
                    .map(|(lo, hi)| (hi - lo) * (hi - lo))
                    .sum::<f64>()
                    .sqrt()
            });
            let center = bounds.and_then(|(min, max)| {
                let center: Vec<f64> = min
                    .iter()
                    .zip(&max)
                    .map(|(lo, hi)| (lo + hi) * 0.5)
                    .collect();
                <[f64; 3]>::try_from(center)
                    .ok()
                    .filter(|center| center.iter().all(|v| v.is_finite()))
            });
            Ok(Measured {
                volume,
                unmeasured: body
                    .get("error")
                    .and_then(Value::as_str)
                    .is_some_and(|why| !why.is_empty()),
                closed: body.get("closed").and_then(Value::as_bool),
                faces: body.get("faces").and_then(Value::as_u64),
                area: body.get("area_mm2").and_then(Value::as_f64),
                size: size.filter(|size| size.is_finite()),
                center,
                bounds,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let timeline = value
        .get("timeline")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let errors = timeline
        .iter()
        .filter_map(|entry| {
            let error = entry
                .get("error")
                .and_then(Value::as_str)
                .filter(|why| !why.trim().is_empty())?;
            match entry
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
            {
                Some(name) => Some(format!("feature \"{name}\" failed: {error}")),
                None => Some(format!("SolidCraft did not name a failed feature: {error}")),
            }
        })
        .collect();
    let warnings = timeline
        .iter()
        .filter_map(|entry| entry.get("warning").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    Ok(Eval {
        raw: serde_json::json!({"bodies": value.get("bodies")}),
        bodies,
        errors,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    fn cube(side: f64) -> super::Extent {
        super::Extent {
            volume: side * side * side,
            bounds: ([0.0; 3], [side; 3]),
        }
    }

    #[test]
    fn a_prefix_inside_the_final_shape_is_not_a_step_towards_it() {
        // A 6.5 mm tube centered like the 15 mm block it was taken for: only rounds follow.
        let tube = super::Extent {
            volume: 353.0,
            bounds: ([4.25, 4.25, 0.0], [10.75, 10.75, 15.0]),
        };
        let why = super::prefix_misses_source(&[tube], &[cube(15.0)], false).unwrap();
        assert!(why.contains("inside the source's final shape"), "{why}");
        // The same prefix is fine when the source's final shape is no bigger than it.
        assert_eq!(
            super::prefix_misses_source(&[cube(15.0)], &[cube(15.0)], false),
            None
        );
        // A prefix larger than the final shape is what cuts and rounds leave behind.
        assert_eq!(
            super::prefix_misses_source(&[cube(15.0)], &[cube(10.0)], false),
            None
        );
    }

    #[test]
    fn a_prefix_is_refuted_before_an_unread_feature_only_when_it_lies_apart() {
        let slab = |low: f64, high: f64| super::Extent {
            volume: 300.0 * (high - low),
            bounds: ([0.0, 0.0, low], [60.0, 5.0, high]),
        };
        let apart = super::prefix_apart_from_source;
        // Extruded to the wrong side of its sketch: the bodies touch at the sketch plane only.
        let why = apart(&[slab(0.0, 40.0)], &[slab(-40.0, 0.0)]).unwrap();
        assert!(
            why.contains("along Z it runs from 0.0 to 40.0 mm, the final shape from -40.0 to 0.0"),
            "{why}"
        );
        assert!(apart(&[slab(0.0, 40.0)], &[slab(-40.0, -1.0)]).is_some());
        // In place, extended by an unread feature, or cut down by one.
        assert_eq!(apart(&[slab(0.0, 40.0)], &[slab(0.0, 40.0)]), None);
        assert_eq!(apart(&[slab(0.0, 40.0)], &[slab(-5.0, 45.0)]), None);
        assert_eq!(apart(&[slab(0.0, 40.0)], &[slab(39.0, 40.0)]), None);
        // This check does not detect a body 2 mm off its place: an unread feature may have added
        // one side and cut the other.
        assert_eq!(apart(&[slab(2.0, 42.0)], &[slab(0.0, 40.0)]), None);
        // One body in place is enough to keep several.
        assert_eq!(
            apart(&[slab(0.0, 40.0), slab(90.0, 99.0)], &[slab(0.0, 40.0)]),
            None
        );
        assert!(apart(&[slab(50.0, 60.0), slab(90.0, 99.0)], &[slab(0.0, 40.0)]).is_some());
        // A thin plate overlaps by its whole thickness; a flat sheet inside a body is not apart.
        assert_eq!(apart(&[slab(0.0, 0.05)], &[slab(0.0, 40.0)]), None);
        assert_eq!(apart(&[slab(20.0, 20.0)], &[slab(0.0, 40.0)]), None);
        assert_eq!(apart(&[], &[slab(0.0, 40.0)]), None);
        assert_eq!(apart(&[slab(0.0, 40.0)], &[]), None);
    }

    #[test]
    fn a_prefix_short_of_material_is_refused_only_when_later_features_remove() {
        let hollow = super::Extent {
            volume: 600.0,
            bounds: ([0.0; 3], [10.0; 3]),
        };
        assert!(super::prefix_misses_source(&[hollow], &[cube(10.0)], true)
            .unwrap()
            .contains("mm3"));
        // Rounds can fill concave edges, so volume alone says nothing about them.
        assert_eq!(
            super::prefix_misses_source(&[hollow], &[cube(10.0)], false),
            None
        );
        // Nothing measured, nothing proven.
        assert_eq!(super::prefix_misses_source(&[], &[cube(10.0)], true), None);
        assert_eq!(super::prefix_misses_source(&[hollow], &[], true), None);
    }

    #[test]
    fn circular_edge_measurements_require_the_plane_and_an_analytic_length() {
        let full = 10.0 * std::f64::consts::PI;
        let mut row = serde_json::json!({"items": [{"type": "edge", "round": "circle",
            "center": [0,0,10], "axis": [0,0,1], "radius": 5.0,
            "length_mm": full, "circumference": full}]});
        let circle = super::replayed_circle(&row).unwrap();
        assert_eq!(circle.center, [0.0, 0.0, 10.0]);
        assert_eq!(circle.axis, [0.0, 0.0, 1.0]);
        assert!(circle.whole);
        // Measured in the 0.44.1 cylinder probe: a fitted mesh must not certify a circle.
        row["items"][0]["length_mm"] = serde_json::json!(31.365175761189757);
        assert!(super::replayed_circle(&row).is_none());
        row["items"][0]["length_mm"] = serde_json::json!(full);
        row["items"][0]["axis"] = serde_json::Value::Null;
        assert!(super::replayed_circle(&row).is_none());
        row["items"][0]["axis"] = serde_json::json!([0, 0, 0]);
        assert!(super::replayed_circle(&row).is_none());
        row["items"][0]["axis"] = serde_json::json!([0, 0, 1]);
        row["items"][0]["round"] = serde_json::json!("cylinder");
        assert!(super::replayed_circle(&row).is_none());
    }

    use super::*;

    #[test]
    fn stored_material_needs_equal_volumes_on_both_sides() {
        let stored = StoredBody {
            center: [0.0; 3],
            lengths: Some([10.0; 3]),
            exact: true,
            volume: Some(900.0),
            faces: None,
        };
        let right = Placed {
            center: Some([0.0; 3]),
            lengths: Some([10.0; 3]),
            size: Some(18.0),
            volume: Some(900.0),
            faces: None,
        };
        let differs = |stored: StoredBody, replayed: &[Placed]| {
            stored_material_differs(&[stored], Some(replayed))
        };
        assert_eq!(differs(stored, &[right]), Ok(None));
        // The cut also went through a second wall: same place and box, less material.
        let further = Placed {
            volume: Some(890.0),
            ..right
        };
        assert!(differs(stored, &[further]).unwrap().is_some());
        assert!(differs(stored, &[right, right]).unwrap().is_some());
        let longer = Placed {
            lengths: Some([20.0, 10.0, 10.0]),
            ..right
        };
        assert!(differs(stored, &[longer]).unwrap().is_some());
        let unmeasured = Placed {
            volume: None,
            ..right
        };
        assert!(differs(stored, &[unmeasured]).is_err());
        let placed_only = StoredBody {
            volume: None,
            ..stored
        };
        assert!(differs(placed_only, &[right]).is_err());
        assert!(stored_material_differs(&[stored], None).is_err());
    }

    #[test]
    fn outside_results_require_the_paired_box_and_body_count() {
        let stored = [StoredBody {
            center: [0.0; 3],
            lengths: Some([10.0; 3]),
            exact: true,
            volume: None,
            faces: None,
        }];
        let right = Placed {
            center: Some([0.0; 3]),
            lengths: Some([10.0; 3]),
            size: Some(18.0),
            volume: None,
            faces: None,
        };
        assert_eq!(outside_bodies_match(&stored, Some(&[right])), Ok(()));
        let leftover = Placed {
            lengths: Some([20.0, 10.0, 10.0]),
            ..right
        };
        assert!(outside_bodies_match(&stored, Some(&[leftover])).is_err());
        assert!(outside_bodies_match(&stored, Some(&[right, right])).is_err());
        for (source, replay) in [
            (
                [StoredBody {
                    lengths: None,
                    ..stored[0]
                }],
                right,
            ),
            (
                stored,
                Placed {
                    lengths: None,
                    ..right
                },
            ),
        ] {
            assert_eq!(
                outside_bodies_match(&source, Some(&[replay]))
                    .as_ref()
                    .map_err(String::as_str),
                Err("the recorded result has no measured size at this step")
            );
        }
        assert!(bodies_match(Some(&stored), Some(&[leftover, right])));
        assert_eq!(bodies_differ(Some(&stored), Some(&[leftover])), None);
    }

    #[test]
    fn a_partial_history_with_other_bodies_than_the_source_is_said_to_differ() {
        let at = |x: f64, size: f64| Placed {
            lengths: None,
            center: Some([x, 0.0, 0.0]),
            size: Some(size),
            volume: None,
            faces: None,
        };
        let approximate = |center: [f64; 3]| StoredBody {
            lengths: None,
            center,
            exact: false,
            volume: None,
            faces: None,
        };
        let one = [approximate([0.0, 12.2, 1.5])];
        assert_eq!(
            bodies_differ(
                Some(&[approximate([0.0; 3]), approximate([50.0, 0.0, 0.0])]),
                Some(&[at(0.0, 30.0)])
            )
            .as_deref(),
            Some(
                "the retained features give 1 body where the source has 2 bodies at the same point"
            )
        );
        // The source's list can leave a body out: one more in the replay is no difference.
        assert_eq!(
            bodies_differ(
                Some(&[approximate([0.0; 3])]),
                Some(&[at(0.0, 30.0), at(5.0, 6.0)])
            ),
            None
        );
        // One body each, but the replay's is the small piece the source no longer has.
        let piece = Placed {
            lengths: None,
            center: Some([0.0, 24.8, 1.5]),
            size: Some(6.6),
            volume: None,
            faces: None,
        };
        assert_eq!(
            bodies_differ(Some(&one), Some(&[piece])).as_deref(),
            Some("a retained body sits 12.6 mm from where the source has it at the same point")
        );
        // An approximate stored center must also be close to the replayed center.
        let near = Placed {
            lengths: None,
            center: Some([0.0, 26.0, 1.5]),
            size: Some(30.0),
            volume: None,
            faces: None,
        };
        assert_eq!(
            bodies_differ(Some(&one), Some(&[near])).as_deref(),
            Some("a retained body sits 13.8 mm from where the source has it at the same point")
        );
        // An exact stored box is the solid's own: the same 13.8 mm is a different body, and
        // only a center within 1% of the size (at least 0.5 mm) matches.
        let exact = [StoredBody {
            lengths: None,
            center: [0.0, 12.2, 1.5],
            exact: true,
            volume: None,
            faces: None,
        }];
        assert_eq!(
            bodies_differ(Some(&exact), Some(&[near])).as_deref(),
            Some("a retained body sits 13.8 mm from where the source has it at the same point")
        );
        let close = Placed {
            lengths: None,
            center: Some([0.0, 12.4, 1.5]),
            size: Some(30.0),
            volume: None,
            faces: None,
        };
        assert_eq!(bodies_differ(Some(&exact), Some(&[close])), None);
        // Bodies in another order still match.
        let two = [approximate([0.0, 0.0, 0.0]), approximate([50.0, 0.0, 0.0])];
        assert_eq!(
            bodies_differ(Some(&two), Some(&[at(50.0, 10.0), at(0.0, 10.0)])),
            None
        );
        // The source not saying is unknown, not none, and nothing to compare.
        assert_eq!(bodies_differ(None, Some(&[piece])), None);
        assert_eq!(bodies_differ(Some(&one), None), None);
        // Nor a body without a box.
        let unknown = Placed {
            lengths: None,
            center: None,
            size: None,
            volume: None,
            faces: None,
        };
        assert_eq!(bodies_differ(Some(&one), Some(&[unknown])), None);
        // Unmeasured or extra bodies are no difference, but they are no match either.
        let there = Placed {
            lengths: None,
            center: Some([0.0, 12.2, 1.5]),
            size: Some(30.0),
            volume: None,
            faces: None,
        };
        assert!(bodies_match(Some(&one), Some(&[there])));
        assert!(!bodies_match(Some(&one), Some(&[unknown])));
        // Extra replayed bodies are allowed, as the source's list can leave bodies out.
        assert!(bodies_match(Some(&one), Some(&[there, there])));
        assert!(!bodies_match(Some(&one), Some(&[piece])));
        assert!(!bodies_match(Some(&one), None));
        assert!(!bodies_match(Some(&[]), Some(&[])));
    }

    #[test]
    fn approximate_stored_centers_allow_small_offsets_but_not_a_large_share_of_the_body() {
        let stored = [StoredBody {
            lengths: None,
            center: [0.0; 3],
            exact: false,
            volume: None,
            faces: None,
        }];
        let replayed = |offset: f64| {
            [Placed {
                lengths: None,
                center: Some([offset, 0.0, 0.0]),
                size: Some(56.0),
                volume: None,
                faces: None,
            }]
        };
        assert_eq!(
            bodies_differ(Some(&stored), Some(&replayed(17.7))).as_deref(),
            Some("a retained body sits 17.7 mm from where the source has it at the same point")
        );
        assert_eq!(bodies_differ(Some(&stored), Some(&replayed(0.8))), None);
    }

    fn touch(folder: &Path, name: &str) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join(name);
        std::fs::write(&file, "x").unwrap();
        file
    }

    fn outcomes(found: &Discovery) -> Vec<(&'static str, &'static str)> {
        found.places.iter().map(|p| (p.label, p.outcome)).collect()
    }

    #[test]
    fn the_environment_variable_wins_over_every_other_place() {
        let dir = tempfile::tempdir().unwrap();
        let named = touch(&dir.path().join("named"), "tool");
        let on_path = touch(
            &dir.path().join("bin"),
            &format!("{CLI_NAME}{}", std::env::consts::EXE_SUFFIX),
        );
        let sources = Sources {
            env_cli: Some(named.clone().into_os_string()),
            path: Some(dir.path().join("bin").into_os_string()),
            ..Sources::default()
        };
        let found = discover_in(&sources, &|cli| (cli == on_path).then_some([9, 9, 9]));
        assert_eq!(found.cli, Some(named));
        assert_eq!(outcomes(&found), vec![(CLI_ENV, "used")]);
    }

    #[test]
    fn a_missing_environment_file_falls_through_to_the_other_places() {
        let dir = tempfile::tempdir().unwrap();
        let on_path = touch(
            &dir.path().join("bin"),
            &format!("{CLI_NAME}{}", std::env::consts::EXE_SUFFIX),
        );
        let sources = Sources {
            env_cli: Some(dir.path().join("gone").into_os_string()),
            path: Some(dir.path().join("bin").into_os_string()),
            ..Sources::default()
        };
        let found = discover_in(&sources, &|_| None);
        assert_eq!(found.cli, Some(on_path));
        assert_eq!(found.places[0].outcome, "set_but_missing");
        assert_eq!(
            found.places[1],
            Place {
                label: "PATH",
                outcome: "used",
                path: found.cli.clone()
            }
        );
    }

    #[test]
    fn install_folders_are_searched_and_the_newest_release_wins() {
        let dir = tempfile::tempdir().unwrap();
        let old = touch(&dir.path().join("pf/SolidCraft"), "solidcraft-cli.exe");
        let new = touch(
            &dir.path().join("local/Programs/SolidCraft"),
            "solidcraft-cli.exe",
        );
        let sources = Sources {
            windows_bases: vec![
                ("Program Files", dir.path().join("pf")),
                ("per-user install folder", dir.path().join("local")),
            ],
            ..Sources::default()
        };
        let found = discover_in(&sources, &|cli| {
            Some(if cli == new { [0, 30, 1] } else { [0, 26, 0] })
        });
        assert_eq!(found.cli, Some(new));
        assert_eq!(
            outcomes(&found),
            vec![
                (CLI_ENV, "unset"),
                ("PATH", "not_found"),
                ("beside Dutchman", "not_found"),
                ("Program Files", "found"),
                ("per-user install folder", "used"),
            ]
        );
        // Only Program Files holds one: it is chosen.
        let found = discover_in(
            &Sources {
                windows_bases: vec![("Program Files", dir.path().join("pf"))],
                ..Sources::default()
            },
            &|_| None,
        );
        assert_eq!(found.cli, Some(old));
    }

    /// A `flatpak` on a fresh PATH that reports exactly `installed` as installed, and runs
    /// `solidcraft-cli` of any app as `solidcraft-cli 0.60.0`.
    #[cfg(target_os = "linux")]
    fn fake_flatpak(dir: &Path, installed: &[&str]) -> Sources {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let list = installed.join(" ");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = info ]; then if [ \"$2\" = --show-permissions ]; then echo '[Context]'; exit 0; fi; case \" {list} \" in *\" $2 \"*) exit 0;; esac; exit 1; fi\n\
             if [ \"$1\" = run ]; then echo \"$@\" > \"{log}\"; echo 'solidcraft-cli 0.60.0'; exit 0; fi\nexit 2\n",
            log = dir.join("run.log").display()
        );
        let file = bin.join("flatpak");
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        Sources {
            path: Some(bin.into_os_string()),
            flatpak: Some(FlatpakSearch {
                app_ids: FLATPAK_APP_IDS.to_vec(),
                launcher_root: dir.join("cache").join(FLATPAK_LAUNCHERS),
            }),
            ..Sources::default()
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_installed_flatpak_is_found_last_and_runs_through_flatpak() {
        // Not under /tmp: the launcher never shares /tmp with the sandbox, which has its own.
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let sources = fake_flatpak(dir.path(), &["io.tangencylabs.solidcraft"]);
        let found = discover_in(&sources, &|_| None);
        let cli = found.cli.clone().unwrap();
        assert_eq!(
            flatpak_app_of(&cli).as_deref(),
            Some("io.tangencylabs.solidcraft")
        );
        assert_eq!(
            outcomes(&found),
            vec![
                (CLI_ENV, "unset"),
                ("PATH", "not_found"),
                ("beside Dutchman", "not_found"),
                ("Flatpak", "used"),
            ]
        );
        let design = dir.path().join("designs");
        std::fs::create_dir_all(&design).unwrap();
        let out = dutchman_core::background_command(&cli)
            .arg("--version")
            .arg(design.join("part.sc"))
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("0.60.0"));
        let log = std::fs::read_to_string(dir.path().join("run.log")).unwrap();
        assert!(!log.contains("--filesystem="), "{log}");
        assert!(log.contains("--command=solidcraft-cli"), "{log}");
        assert!(
            log.trim_end()
                .ends_with("io.tangencylabs.solidcraft --version")
                || log.contains("io.tangencylabs.solidcraft --version"),
            "{log}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_older_flatpak_app_id_is_found_too() {
        let dir = tempfile::tempdir().unwrap();
        let sources = fake_flatpak(dir.path(), &["ai.storyteller.solidcraft"]);
        let found = discover_in(&sources, &|_| None);
        assert_eq!(
            flatpak_app_of(&found.cli.unwrap()).as_deref(),
            Some("ai.storyteller.solidcraft")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn no_flatpak_install_is_reported_as_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let sources = fake_flatpak(dir.path(), &["org.freecad.FreeCAD"]);
        let found = discover_in(&sources, &|_| None);
        assert_eq!(found.cli, None);
        assert_eq!(outcomes(&found).last(), Some(&("Flatpak", "not_found")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_cli_on_path_wins_over_a_flatpak_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut sources = fake_flatpak(dir.path(), &["io.tangencylabs.solidcraft"]);
        let on_path = touch(&dir.path().join("bin"), CLI_NAME);
        sources.path = Some(dir.path().join("bin").into_os_string());
        let found = discover_in(&sources, &|_| None);
        assert_eq!(found.cli, Some(on_path));
        assert!(found.places.iter().all(|place| place.label != "Flatpak"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn flatpak_info_has_a_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let _sources = fake_flatpak(dir.path(), &FLATPAK_APP_IDS);
        let program = dir.path().join("bin/flatpak");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 30\n").unwrap();
        let start = Instant::now();
        assert!(flatpak_probe(&program, &["info", FLATPAK_APP_IDS[0]]).is_none());
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn flatpak_info_failure_is_not_an_install() {
        let dir = tempfile::tempdir().unwrap();
        let sources = fake_flatpak(dir.path(), &[]);
        let program = dir.path().join("bin/flatpak");
        assert!(flatpak_probe(&program, &["info", FLATPAK_APP_IDS[0]]).is_none());
        assert!(discover_in(&sources, &|_| None).cli.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn flatpak_versions_are_ranked_and_new_id_wins_ties() {
        let dir = tempfile::tempdir().unwrap();
        let sources = fake_flatpak(dir.path(), &FLATPAK_APP_IDS);
        let found = discover_in(&sources, &|path| {
            Some(
                if flatpak_app_of(path).as_deref() == Some(FLATPAK_APP_IDS[1]) {
                    [0, 60, 1]
                } else {
                    [0, 60, 0]
                },
            )
        });
        assert_eq!(
            flatpak_app_of(&found.cli.unwrap()).as_deref(),
            Some(FLATPAK_APP_IDS[1])
        );
        let found = discover_in(&sources, &|_| Some([0, 60, 0]));
        assert_eq!(
            flatpak_app_of(&found.cli.unwrap()).as_deref(),
            Some(FLATPAK_APP_IDS[0])
        );
        let explicit = touch(dir.path(), "chosen");
        let mut sources = sources;
        sources.env_cli = Some(explicit.clone().into_os_string());
        assert_eq!(
            discover_in(&sources, &|_| Some([99, 0, 0])).cli,
            Some(explicit)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn flatpak_permissions_and_unreachable_message() {
        let home = Path::new("/home/person");
        assert!(flatpak_reachable(
            &home.join("design.sc"),
            "[Context]\nfilesystems=home;",
            home
        ));
        assert!(!flatpak_reachable(
            Path::new("/tmp/design.sc"),
            "filesystems=host;",
            home
        ));
        assert!(!flatpak_reachable(
            &home.join("denied/a.sc"),
            "filesystems=home;!~/denied;",
            home
        ));
        assert!(!flatpak_reachable(
            &home.join("a.sc"),
            "filesystems=home:ro;",
            home
        ));
        let dir = tempfile::tempdir().unwrap();
        let sources = fake_flatpak(dir.path(), &FLATPAK_APP_IDS);
        let cli = discover_in(&sources, &|_| None).cli.unwrap();
        let input = dir.path().join("part.sc");
        std::fs::write(&input, "").unwrap();
        let mut command = dutchman_core::background_command(&cli);
        command.arg("eval").arg(&input);
        let message = check_flatpak_paths(&cli, &command).unwrap_err().to_string();
        assert!(message.contains("cannot reach"), "{message}");
        assert!(
            message.contains("flatpak override --user --filesystem="),
            "{message}"
        );
        assert!(message.contains(FLATPAK_APP_IDS[0]), "{message}");
    }

    #[test]
    fn nothing_found_lists_every_place_tried() {
        let dir = tempfile::tempdir().unwrap();
        let sources = Sources {
            path: Some(dir.path().as_os_str().to_owned()),
            windows_bases: vec![("Program Files", dir.path().join("pf"))],
            app_folders: vec![("Applications", dir.path().join("apps"))],
            ..Sources::default()
        };
        let found = discover_in(&sources, &|_| None);
        assert_eq!(found.cli, None);
        assert_eq!(
            outcomes(&found),
            vec![
                (CLI_ENV, "unset"),
                ("PATH", "not_found"),
                ("beside Dutchman", "not_found"),
                ("Program Files", "not_found"),
                ("Applications", "not_found"),
            ]
        );
    }

    #[test]
    fn the_desktop_and_command_line_search_through_the_same_function() {
        assert_eq!(find_cli(&Verification::Auto).ok(), discover().cli);
    }

    #[test]
    fn the_search_report_carries_paths_only_when_asked() {
        let local = search_report(&Verification::Auto, true);
        let anonymous = search_report(&Verification::Auto, false);
        assert!(anonymous["places"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("path").is_none()));
        assert!(anonymous.get("cli").is_none());
        assert_eq!(local["places"][0]["place"], CLI_ENV);
    }

    const REG_INSTALL: &str = "\r\nHKEY_LOCAL_MACHINE\\Software\\SolidCraft\r\n    InstallDir    REG_SZ    C:\\Apps\\Solid Craft\\\r\n\r\n";

    fn fake_env(var: &str) -> Option<String> {
        var.eq_ignore_ascii_case("ProgramFiles")
            .then(|| r"C:\Program Files".to_owned())
    }

    #[test]
    fn a_registry_string_value_is_read() {
        assert_eq!(
            reg_value(REG_INSTALL, "InstallDir").as_deref(),
            Some("C:\\Apps\\Solid Craft\\")
        );
        assert_eq!(reg_value(REG_INSTALL, "Other"), None);
    }

    #[test]
    fn registry_variables_are_expanded_in_expand_sz_only() {
        let expand = "HKEY_LOCAL_MACHINE\\Software\\SolidCraft\n    InstallDir    REG_EXPAND_SZ    %ProgramFiles%\\SolidCraft\n";
        assert_eq!(
            reg_value_with(expand, "InstallDir", &fake_env).as_deref(),
            Some(r"C:\Program Files\SolidCraft")
        );
        let plain = expand.replace("REG_EXPAND_SZ", "REG_SZ");
        assert_eq!(
            reg_value_with(&plain, "InstallDir", &fake_env).as_deref(),
            Some(r"%ProgramFiles%\SolidCraft")
        );
        assert_eq!(expand_vars("%NOPE%\\x 100%", &fake_env), r"%NOPE%\x 100%");
    }

    #[test]
    fn a_default_registry_value_is_read() {
        let output = "HKEY_LOCAL_MACHINE\\Software\\Classes\\Applications\\solidcraft.exe\\shell\\open\\command\n    (Default)    REG_SZ    \"C:\\Program Files\\SolidCraft\\solidcraft.exe\" \"%1\"\n";
        let value = reg_value(output, "(Default)");
        assert_eq!(
            value.as_deref(),
            Some(r#""C:\Program Files\SolidCraft\solidcraft.exe" "%1""#)
        );
        let old = "HKLM\\Software\\X\n\t<NO NAME>\tREG_SZ\tC:\\a b\\solidcraft.exe\n";
        assert_eq!(
            reg_value(old, "(Default)").as_deref(),
            Some(r"C:\a b\solidcraft.exe")
        );
    }

    #[test]
    fn an_unset_registry_value_is_none() {
        let output = "HKEY_LOCAL_MACHINE\\Software\\X\n    (Default)    REG_SZ    \n";
        assert_eq!(reg_value(output, "(Default)"), None);
        assert_eq!(reg_value("", "InstallDir"), None);
        assert_eq!(
            reg_value(
                "ERROR: The system was unable to find the specified registry key or value.",
                "InstallDir"
            ),
            None
        );
    }

    #[test]
    fn the_exe_in_an_open_command_is_found() {
        assert_eq!(
            exe_path(r#""C:\Program Files\SolidCraft\solidcraft.exe" "%1""#).as_deref(),
            Some(r"C:\Program Files\SolidCraft\solidcraft.exe")
        );
        assert_eq!(
            exe_path(r"D:\My Apps\SolidCraft\solidcraft.EXE").as_deref(),
            Some(r"D:\My Apps\SolidCraft\solidcraft.EXE")
        );
        assert_eq!(
            exe_path(r"D:\My Apps\solidcraft.exe %1").as_deref(),
            Some(r"D:\My Apps\solidcraft.exe")
        );
        assert_eq!(exe_path(r#""unterminated"#), None);
        assert_eq!(exe_path(""), None);
    }

    #[test]
    fn the_nearest_enclosing_app_is_found() {
        for bundle in ["SolidCraft.app", "SolidCraft 0.20.APP", "Solid Craft.app"] {
            let app = Path::new("Applications").join(bundle);
            let cli = app.join("Contents/MacOS/solidcraft-cli");
            assert_eq!(enclosing_app(&cli), Some(app.as_path()));
        }
        assert_eq!(enclosing_app(Path::new("bin/solidcraft-cli")), None);
        assert_eq!(enclosing_app(Path::new("solidcraft-cli")), None);
        assert_eq!(
            enclosing_app(Path::new("Apps.app/Inner.app/bin/cli")),
            Some(Path::new("Apps.app/Inner.app"))
        );
        assert_eq!(
            enclosing_app(Path::new("SolidCraft.app.backup/bin/cli")),
            None
        );
    }

    #[test]
    fn only_quarantine_without_user_approval_blocks() {
        for value in ["0081;1234;Safari;uuid", "0083;1234;Safari;uuid"] {
            assert!(quarantine_blocks(value), "{value}");
        }
        for value in [
            "00c1;1234;Safari;uuid",
            "00C3;1234;Safari;uuid\n",
            "",
            "garbage",
            "zzzz;1234;Safari;uuid",
            "081;1234;Safari;uuid",
            "00081;1234;Safari;uuid",
            "+081;1234;Safari;uuid",
        ] {
            assert!(!quarantine_blocks(value), "{value}");
        }
        assert!(MACOS_BLOCKED.contains("Open Anyway in System Settings > Privacy & Security"));
        // One sentence, so the CLI's first-sentence notes keep the steps.
        assert!(!MACOS_BLOCKED.trim_end_matches('.').contains(". "));
    }

    pub(super) fn volumes_of(volumes: &[f64]) -> Vec<Measured> {
        volumes
            .iter()
            .map(|&volume| Measured {
                volume,
                unmeasured: false,
                closed: None,
                faces: None,
                area: None,
                size: None,
                center: None,
                bounds: None,
            })
            .collect()
    }

    fn body(volume: f64, area: f64, size: f64) -> Vec<Measured> {
        vec![Measured {
            volume,
            unmeasured: false,
            closed: None,
            faces: None,
            area: Some(area),
            size: Some(size),
            center: None,
            bounds: None,
        }]
    }

    fn boxed(min: [f64; 3], max: [f64; 3]) -> Measured {
        parse(&serde_json::json!({
            "bodies": [{
                "volume_mm3": 6000.0, "area_mm2": 2200.0,
                "bbox": {"min": min, "max": max}
            }]
        }))
        .unwrap()
        .bodies
        .remove(0)
    }

    /// Answers a measurement with the recorded bodies or the replay, by its label.
    #[derive(Debug)]
    struct Recorded {
        original: Value,
        history: Value,
    }

    impl SolidCraftEvaluator for Recorded {
        fn evaluate(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
            Ok(if label == "original" {
                self.original.clone()
            } else {
                self.history.clone()
            })
        }

        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("not used by the recorded comparison".to_owned())
        }
    }

    #[test]
    fn a_recorded_comparison_rules_out_only_what_it_measured() {
        let half = |z: f64| {
            serde_json::json!({"name": "Half", "volume_mm3": 500.0, "area_mm2": 400.0,
                "bbox": {"min": [0.0, 0.0, z], "max": [10.0, 10.0, z + 5.0]}})
        };
        let lost = serde_json::json!({"name": "Lost", "error": "nonpositive mass or volume"});
        let sheet = serde_json::json!({"name": "Sheet", "volume_mm3": null, "area_mm2": 100.0,
            "bbox": {"min": [0.0, 0.0, 5.0], "max": [10.0, 10.0, 5.0]}});
        let mut failed = serde_json::json!({"bodies": [half(5.0)]});
        failed["evaluation_failed"] = serde_json::json!("synthetic failure");
        let bodies = |rows: Vec<Value>| serde_json::json!({ "bodies": rows });
        let compare = |original: Value, history: Value| {
            let host = Recorded { original, history };
            compare_recorded(&host, Duration::from_secs(1), b"", b"", 1)
        };
        let recorded = || bodies(vec![half(0.0)]);
        assert_eq!(compare(recorded(), recorded()), Outcome::Matches);
        // The other piece, and both pieces, are measured and differ.
        for history in [vec![half(5.0)], vec![half(0.0), half(5.0)]] {
            let found = compare(recorded(), bodies(history));
            assert!(matches!(found, Outcome::Differs(_)), "{found:?}");
        }
        // Nothing measured rules a reading out, even when the counts already differ.
        for history in [
            bodies(vec![lost.clone()]),
            bodies(vec![half(5.0), lost.clone()]),
            bodies(vec![half(5.0), sheet]),
            failed,
        ] {
            let found = compare(recorded(), history);
            assert!(matches!(found, Outcome::Unverified(_)), "{found:?}");
        }
        for original in [
            bodies(vec![lost]),
            bodies(vec![]),
            bodies(vec![half(0.0), half(5.0)]),
        ] {
            let found = compare(original, recorded());
            assert!(matches!(found, Outcome::Unverified(_)), "{found:?}");
        }
    }

    #[test]
    fn an_unmeasured_body_never_matches_an_open_sheet() {
        let eval = parse(&serde_json::json!({"bodies": [
            {"name": "Body", "error": "nonpositive mass or volume"},
            {"name": "Sheet", "volume_mm3": null, "area_mm2": 100.0,
                "bbox": {"min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 0.0]}},
            {"name": "Moved", "volume_mm3": null, "area_mm2": 100.0, "error": "",
                "bbox": {"min": [50.0, 0.0, 0.0], "max": [60.0, 10.0, 0.0]}}
        ]}))
        .unwrap();
        let [lost, sheet, moved] = eval.bodies.as_slice() else {
            panic!("{:?}", eval.bodies)
        };
        assert!(lost.unmeasured && !sheet.unmeasured && !moved.unmeasured);
        assert_eq!((lost.volume, sheet.volume), (0.0, 0.0));
        let outcome = |replayed: &[&Measured], expected: &[&Measured]| {
            let owned = |bodies: &[&Measured]| -> Vec<Measured> {
                bodies.iter().map(|body| (*body).clone()).collect()
            };
            match_bodies(&owned(replayed), &owned(expected))
        };
        // An unmeasured body in place of a sheet: nothing is proven, in either direction.
        for (replayed, expected, side) in [
            (vec![lost], vec![sheet], "rebuild"),
            (vec![sheet], vec![lost], "original"),
            (vec![lost, sheet], vec![moved, sheet], "rebuild"),
        ] {
            let found = outcome(&replayed, &expected);
            assert!(
                matches!(&found, Outcome::Unverified(why) if why.ends_with(side)),
                "{found:?}"
            );
        }
        // Unmeasured on both sides: the measured bodies decide, in any order.
        assert_eq!(outcome(&[lost, sheet], &[sheet, lost]), Outcome::Matches);
        // A measured difference stays one, whichever side has the unmeasured body.
        for (replayed, expected) in [
            (vec![moved, lost], vec![lost, sheet]),
            (vec![lost, moved], vec![sheet, sheet]),
            (vec![sheet, sheet], vec![lost, moved]),
        ] {
            let found = outcome(&replayed, &expected);
            assert!(
                matches!(&found, Outcome::Differs(why) if why.contains("position")),
                "{found:?}"
            );
        }
    }

    #[test]
    fn an_unmeasured_body_in_place_of_a_solid_still_differs() {
        let eval = parse(&serde_json::json!({"bodies": [
            {"name": "Body", "error": "nonpositive mass or volume"},
            {"name": "Sheet", "closed": false, "volume_mm3": null, "area_mm2": 100.0,
                "bbox": {"min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 0.0]}},
            {"name": "Solid", "closed": true, "volume_mm3": 1000.0, "area_mm2": 600.0,
                "bbox": {"min": [50.0, 0.0, 0.0], "max": [60.0, 10.0, 10.0]}}
        ]}))
        .unwrap();
        let [lost, sheet, solid] = eval.bodies.as_slice() else {
            panic!("{:?}", eval.bodies)
        };
        let old = Measured {
            closed: None,
            ..solid.clone()
        };
        let no_volume = Measured {
            volume: 0.0,
            ..solid.clone()
        };
        assert!(solid.is_solid() && old.is_solid() && no_volume.is_solid() && !sheet.is_solid());
        for (replayed, expected) in [
            (vec![lost], vec![solid]),
            (vec![lost], vec![&old]),
            (vec![lost], vec![&no_volume]),
            (vec![solid], vec![lost]),
            (vec![sheet, lost], vec![sheet, solid]),
            (vec![lost, lost], vec![sheet, solid]),
        ] {
            let owned = |bodies: &[&Measured]| -> Vec<Measured> {
                bodies.iter().map(|body| (*body).clone()).collect()
            };
            let found = match_bodies(&owned(&replayed), &owned(&expected));
            assert!(
                matches!(&found, Outcome::Differs(why)
                    if why.contains("could not measure") && mismatch_stage(why) == 3),
                "{found:?}"
            );
        }
    }

    #[test]
    fn an_unmeasured_body_leaves_the_pairs_of_the_others_alone() {
        let solid = boxed([0.0; 3], [10.0; 3]);
        let sheet = |x: f64| Measured {
            volume: 0.0,
            closed: Some(false),
            ..boxed([x, 0.0, 5.0], [x + 10.0, 10.0, 5.0])
        };
        let lost = Measured {
            unmeasured: true,
            ..volumes_of(&[0.0]).remove(0)
        };
        // The one measured rebuild fits the second original, not the first.
        assert_eq!(
            pair_bodies(&[sheet(50.0), lost.clone()], &[sheet(0.0), sheet(50.0)]),
            [(0, 1), (1, 0)]
        );
        // A sheet through the middle of a solid never takes the solid's place.
        let moved = Measured {
            center: Some([5.001, 5.0, 5.0]),
            ..solid.clone()
        };
        let middle = Measured {
            center: Some([5.001, 5.0, 5.0]),
            ..sheet(0.0)
        };
        assert_eq!(
            pair_bodies(&[moved, lost], &[middle, solid]),
            [(0, 1), (1, 0)]
        );
        // Any side may have bodies left over.
        assert_eq!(
            pair_bodies(&[sheet(0.0)], &[sheet(50.0), sheet(0.0)]),
            [(0, 1)]
        );
    }

    #[test]
    fn new_inference_requires_complete_finite_measurements_on_every_body() {
        let complete = boxed([0.0; 3], [10.0; 3]);
        assert_eq!(
            match_complete_bodies(
                std::slice::from_ref(&complete),
                std::slice::from_ref(&complete)
            ),
            Outcome::Matches
        );
        let mut missing = Vec::new();
        for field in 0..10 {
            let mut body = complete.clone();
            match field {
                0 => body.volume = f64::INFINITY,
                1 => body.area = None,
                2 => body.bounds = None,
                3 => body.center = None,
                4 => body.size = None,
                5 => body.area = Some(f64::NAN),
                6 => body.size = Some(f64::INFINITY),
                7 => body.center = Some([f64::NAN; 3]),
                8 => body.bounds = Some(([f64::NEG_INFINITY; 3], [10.0; 3])),
                _ => body.bounds = Some(([10.0; 3], [0.0; 3])),
            }
            missing.push(body);
        }
        for body in &missing {
            for (replay, source) in [(body, &complete), (&complete, body)] {
                assert!(
                    matches!(
                        match_complete_bodies(
                            std::slice::from_ref(replay),
                            std::slice::from_ref(source)
                        ),
                        Outcome::Unverified(_)
                    ),
                    "{body:?}"
                );
            }
        }
        // Complete measurements are required for every body, not just the first pair.
        assert!(matches!(
            match_complete_bodies(
                &[complete.clone(), missing[1].clone()],
                &[complete.clone(), complete.clone()]
            ),
            Outcome::Unverified(_)
        ));
        // The ordinary comparison still deliberately accepts missing box and area.
        let mut body = complete.clone();
        body.area = None;
        body.bounds = None;
        body.center = None;
        body.size = None;
        assert_eq!(
            match_bodies(std::slice::from_ref(&body), std::slice::from_ref(&complete)),
            Outcome::Matches
        );
        assert_eq!(
            match_bodies(std::slice::from_ref(&complete), std::slice::from_ref(&body)),
            Outcome::Matches
        );
    }

    #[test]
    fn a_body_shifted_with_the_same_volume_and_area_differs() {
        let original = boxed([0.0; 3], [10.0; 3]);
        let shifted = boxed([0.0, 6.0, 0.0], [10.0, 16.0, 10.0]);
        assert_eq!(
            match_bodies(&[shifted], &[original]),
            Outcome::Differs("a body sits 6.000 mm from the original's position".to_owned())
        );
    }

    #[test]
    fn translated_multi_body_replay_checks_centers_without_complete_bounds() {
        let first = boxed([40.0, 50.0, 60.0], [44.0, 56.0, 68.0]);
        let second = boxed([70.0, 80.0, 90.0], [74.0, 86.0, 98.0]);
        assert_eq!(
            match_bodies(
                &[second.clone(), first.clone()],
                &[first.clone(), second.clone()]
            ),
            Outcome::Matches
        );
        for axis in 0..3 {
            for missing in 0..3 {
                let expected = [first.clone(), second.clone()];
                let mut replayed = [second.clone(), first.clone()];
                replayed[0].center.as_mut().unwrap()[axis] += 12.0;
                let (min, max) = replayed[0].bounds.as_mut().unwrap();
                min[axis] += 12.0;
                max[axis] += 12.0;
                match missing {
                    0 => replayed[0].bounds = None,
                    1 => replayed[0].size = None,
                    _ => replayed[0].center = None,
                }
                assert!(matches!(
                    match_bodies(&replayed, &expected),
                    Outcome::Differs(_)
                ));
            }
        }
    }

    #[test]
    fn a_body_with_swapped_extents_at_the_same_center_differs() {
        let original = boxed([-5.0, -10.0, -15.0], [5.0, 10.0, 15.0]);
        let turned = boxed([-5.0, -15.0, -10.0], [5.0, 15.0, 10.0]);
        assert_eq!(
            match_bodies(&[turned], &[original]),
            Outcome::Differs("a body's box differs from the original's by 5.000 mm".to_owned())
        );
    }

    #[test]
    fn boxes_match_within_the_position_allowance_and_floor() {
        for size in [0.01, 30.0] {
            let original = boxed([-size; 3], [size; 3]);
            let (minimum, share) = POSITION_BOX_ALLOWANCE;
            let allowed = (share * original.size.unwrap()).max(minimum);
            let noise = allowed * 0.25;
            let noisy = boxed([-size + noise; 3], [size + noise; 3]);
            assert_eq!(
                match_bodies(&[noisy], std::slice::from_ref(&original)),
                Outcome::Matches
            );
            // The center is unchanged; a bound beyond the allowance still differs.
            let enlarged = boxed([-size - allowed * 1.1; 3], [size + allowed * 1.1; 3]);
            assert!(matches!(match_bodies(&[enlarged], &[original]),
                Outcome::Differs(why) if why.contains("box differs")));
        }
    }

    #[test]
    fn measured_noise_matches_but_real_position_and_box_errors_differ() {
        for (size, difference, matches) in [
            (40.0, 4.0, false),
            (38.0, 0.0022, true),
            (400.0, 0.05, true),
            (400.0, 1.0, false),
        ] {
            // These side lengths give a diagonal of exactly `size`.
            let [x, y, z] = [size * 2.0 / 3.0, size * 2.0 / 3.0, size / 3.0];
            let original = boxed([0.0; 3], [x, y, z]);
            let shifted = boxed([difference, 0.0, 0.0], [x + difference, y, z]);
            // Change the bounds without moving the center, to exercise both checks.
            let enlarged = boxed([-difference, 0.0, 0.0], [x + difference, y, z]);
            for (replayed, reason) in [(shifted, "position"), (enlarged, "box")] {
                let outcome = match_bodies(&[replayed], std::slice::from_ref(&original));
                if matches {
                    assert_eq!(
                        outcome,
                        Outcome::Matches,
                        "size {size}, difference {difference}"
                    );
                } else {
                    assert!(
                        matches!(outcome, Outcome::Differs(why) if why.contains(reason)),
                        "size {size}, difference {difference}"
                    );
                }
            }
        }
    }

    #[test]
    fn bodies_pair_by_position_even_when_volume_order_changes() {
        let left = boxed([0.0; 3], [10.0, 20.0, 30.0]);
        let mut right = boxed([50.0, 0.0, 0.0], [60.0, 20.0, 30.0]);
        right.volume += 0.01;
        let mut replayed_left = left.clone();
        replayed_left.volume += 0.02;
        assert_eq!(
            match_bodies(&[right.clone(), replayed_left], &[left, right]),
            Outcome::Matches
        );
    }

    #[test]
    fn bodies_at_the_same_position_pair_by_volume() {
        let small = boxed([0.0; 3], [10.0, 20.0, 30.0]);
        let mut large = small.clone();
        large.volume *= 2.0;
        assert_eq!(
            match_bodies(&[large.clone(), small.clone()], &[small, large]),
            Outcome::Matches
        );
    }

    #[test]
    fn a_body_without_a_box_uses_volume_and_area_only() {
        let original = boxed([0.0; 3], [10.0, 20.0, 30.0]);
        let mut no_box = original.clone();
        no_box.bounds = None;
        no_box.center = None;
        no_box.size = None;
        assert_eq!(
            match_bodies(
                std::slice::from_ref(&no_box),
                std::slice::from_ref(&original)
            ),
            Outcome::Matches
        );
        assert_eq!(
            match_bodies(
                std::slice::from_ref(&original),
                std::slice::from_ref(&no_box)
            ),
            Outcome::Matches
        );
        no_box.area = Some(2000.0);
        assert!(
            matches!(match_bodies(std::slice::from_ref(&no_box), std::slice::from_ref(&original)),
            Outcome::Differs(why) if why.contains("area"))
        );
        no_box.volume = 5000.0;
        assert!(matches!(match_bodies(&[no_box], &[original]),
            Outcome::Differs(why) if why.contains("volume")));
    }

    #[test]
    fn volumes_match_in_any_order_within_tolerance() {
        assert_eq!(
            match_bodies(&volumes_of(&[2.0, 1.0]), &volumes_of(&[1.0, 2.00001])),
            Outcome::Matches
        );
    }

    #[test]
    fn a_different_volume_or_body_count_differs() {
        assert!(matches!(
            match_bodies(&volumes_of(&[1.0]), &volumes_of(&[1.1])),
            Outcome::Differs(_)
        ));
        assert!(matches!(
            match_bodies(&volumes_of(&[1.0]), &volumes_of(&[1.0, 1.0])),
            Outcome::Differs(_)
        ));
    }

    #[test]
    fn a_curved_body_matches_within_what_the_meshes_miss() {
        // A 60 mm ring 40 mm tall around a 40 mm bore (exactly 20000π mm³), revolved in
        // SolidCraft and read from the original's surfaces: the two meshes differ by 1.6e-4.
        assert_eq!(
            match_bodies(
                &body(62835.566016, 15707.98, 93.81),
                &body(62825.683952, 15707.33, 93.81)
            ),
            Outcome::Matches
        );
        // A replay 5 % larger differs far past that.
        assert!(matches!(
            match_bodies(
                &body(13995.7, 7012.0, 85.0),
                &body(13288.7, 6823.4, 85.0)
            ),
            Outcome::Differs(why) if why.contains("volume")
        ));
    }

    #[test]
    fn a_thin_plate_missing_a_hole_differs_in_area() {
        // 100 × 100 × 1 mm: the mesh bound allows about 285 mm³, more than an 18 mm hole's
        // 254 mm³, but the hole changes the area by 2.2 %.
        let hole = std::f64::consts::PI * 9.0 * 9.0;
        let plate = 2.0 * 100.0 * 100.0 + 4.0 * 100.0;
        assert!(matches!(
            match_bodies(
                &body(10_000.0, plate, 141.4),
                &body(10_000.0 - hole, plate - 2.0 * hole + std::f64::consts::PI * 18.0, 141.4)
            ),
            Outcome::Differs(why) if why.contains("area")
        ));
    }

    #[test]
    fn unnamed_errors_are_unavailable_but_do_not_hide_named_feature_failures() {
        let mut value =
            serde_json::json!({"bodies": [], "timeline": [{"error": "Evaluation stopped"}]});
        let unnamed = super::parse(&value).unwrap();
        assert!(
            matches!(super::timeline_outcome(&unnamed), Some(super::Outcome::Unverified(why)) if why.contains("Evaluation stopped"))
        );
        value["timeline"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"name": "Edit", "error": "No face"}));
        let named = super::parse(&value).unwrap();
        assert_eq!(
            super::timeline_outcome(&named),
            Some(super::Outcome::Differs(
                "feature \"Edit\" failed: No face".to_owned()
            ))
        );
    }

    #[test]
    fn parses_an_eval_result() {
        let value = serde_json::json!({
            "bodies": [
                {"name": "Body1", "volume_mm3": 1000.0},
                {
                    "name": "Body2", "volume_mm3": 24.0, "area_mm2": 52.0,
                    "bbox": {"min": [0.0, 0.0, 0.0], "max": [2.0, 3.0, 6.0]}
                }
            ],
            "timeline": [
                {"name": "Sketch1", "error": null},
                {"name": "Extrude1", "error": "profile not closed"}
            ]
        });
        let eval = parse(&value).unwrap();
        assert_eq!(eval.volumes(), [1000.0, 24.0]);

        // An open body: SolidCraft 0.23 and newer give it no volume.
        let open = serde_json::json!({"bodies": [{"name": "Skin", "area_mm2": 314.0},
            {"name": "Other", "volume_mm3": null, "area_mm2": 10.0}], "timeline": []});
        assert_eq!(parse(&open).unwrap().volumes(), [0.0, 0.0]);
        let malformed = serde_json::json!({"bodies": [{"volume_mm3": "big"}], "timeline": []});
        assert!(parse(&malformed).is_err());
        assert_eq!(eval.bodies[0].area, None);
        assert_eq!(eval.bodies[1].area, Some(52.0));
        assert_eq!(eval.bodies[1].size, Some(7.0));
        assert_eq!(eval.bodies[0].bounds, None);
        assert_eq!(eval.bodies[1].center, Some([1.0, 1.5, 3.0]));
        assert_eq!(eval.bodies[1].bounds, Some(([0.0; 3], [2.0, 3.0, 6.0])));
        assert_eq!(
            eval.errors,
            ["feature \"Extrude1\" failed: profile not closed"]
        );
    }

    #[test]
    fn an_import_shows_whole_unless_measures_differ_or_faces_cannot_mesh() {
        let eval = |faces: u64, warning: Option<&str>| {
            parse(&serde_json::json!({
                "bodies": [{"volume_mm3": 1000.0, "area_mm2": 600.0}],
                "timeline": [{"name": "cube", "error": null, "warning": warning}],
                "total": {"faces": faces},
            }))
            .unwrap()
        };
        let six = Expected {
            solids: 1,
            sheets: 0,
            ..Expected::default()
        };
        assert_eq!(shown(&eval(6, None), six), Shown::Whole);
        let original = eval(6, None);
        for faces in [3, 6, 10] {
            let merged = eval(faces, None);
            assert_eq!(
                match_bodies(&merged.bodies, &original.bodies),
                Outcome::Matches
            );
            assert_eq!(shown(&merged, six), Shown::Whole);
        }
        let open = "solid 'cube': imported as an open body (the shell is not closed)";
        let mut merged = eval(3, Some(open));
        assert_eq!(
            match_bodies(&merged.bodies, &original.bodies),
            Outcome::Matches
        );
        // An import has nothing to compare the measures with, so an open solid is a fault.
        assert_eq!(shown(&merged, six), Shown::Short(open.to_owned()));
        // Except for as many open shells as the design has sheets.
        let one_sheet = Expected {
            solids: 1,
            sheets: 1,
            ..Expected::default()
        };
        merged.bodies.extend(body(0.0, 100.0, 10.0));
        assert_eq!(shown(&merged, one_sheet), Shown::Whole);
        for (volume, area, measure) in [(900.0, 600.0, "volume"), (1000.0, 500.0, "area")] {
            let mut missing = eval(3, Some(open));
            missing.bodies = body(volume, area, 17.32);
            assert!(matches!(
                match_bodies(&missing.bodies, &original.bodies),
                Outcome::Differs(why) if why.contains(measure)
            ));
        }
        assert_eq!(
            shown(
                &eval(3, Some("solid 'cube': 3 faces could not be meshed")),
                six
            ),
            Shown::Short("solid 'cube': 3 faces could not be meshed".to_owned())
        );
        let combined = format!("{open}; solid 'cube': 3 faces could not be meshed");
        assert_eq!(
            shown(
                &{
                    let mut value = eval(3, Some(&combined));
                    value.bodies.extend(body(0.0, 100.0, 10.0));
                    value
                },
                one_sheet
            ),
            Shown::Short("solid 'cube': 3 faces could not be meshed".to_owned())
        );
        assert_eq!(
            shown(&eval(3, Some(&combined)), six),
            Shown::Short(combined.clone())
        );
        let combined = format!("{open}, 3 faces could not be meshed");
        assert_eq!(
            shown(&eval(3, Some(&combined)), six),
            Shown::Short(combined)
        );
        assert!(matches!(shown(&eval(6, Some("odd")), six), Shown::Short(_)));
    }

    #[test]
    fn import_checks_non_finite_volumes() {
        let mut eval = parse(&serde_json::json!({
            "bodies": [{"volume_mm3": 1000.0}], "timeline": []
        }))
        .unwrap();
        eval.bodies = body(f64::NAN, 600.0, 17.32);
        assert!(matches!(shown(&eval, Expected::default()),
            Shown::Short(why) if why.contains("finite volume")));
    }

    #[test]
    fn import_checks_body_count_even_when_every_body_has_positive_volume() {
        let eval = parse(&serde_json::json!({
            "bodies": [{"volume_mm3": 1000.0}, {"volume_mm3": 1000.0}],
            "timeline": []
        }))
        .unwrap();
        for solids in [1, 3] {
            assert!(matches!(shown(&eval, Expected {
                solids, ..Expected::default()
            }), Shown::Short(why) if why.contains("bodies")));
        }
        assert_eq!(
            shown(
                &eval,
                Expected {
                    solids: 2,
                    ..Expected::default()
                }
            ),
            Shown::Whole
        );
        // Zero means the source count is unknown.
        assert_eq!(shown(&eval, Expected::default()), Shown::Whole);
    }

    #[test]
    fn solids_without_a_volume_or_inside_out_are_reported() {
        let eval = |volumes: &[f64]| Eval {
            raw: Value::Null,
            bodies: volumes_of(volumes),
            errors: Vec::new(),
            warnings: Vec::new(),
        };
        let two = Expected {
            solids: 2,
            sheets: 0,
            ..Expected::default()
        };
        assert_eq!(shown(&eval(&[1000.0, 8.0]), two), Shown::Whole);
        assert!(matches!(
            shown(&eval(&[1000.0, 0.0, 0.0]), two),
            Shown::Short(why) if why.contains("empty shells") && why.contains("3 bodies")
        ));
        assert_eq!(
            shown(&eval(&[1000.0, -65.4]), Expected::default()),
            Shown::Short("SolidCraft reads 1 body inside out, with a negative volume".to_owned())
        );
    }

    #[test]
    fn verification_off_finds_no_cli() {
        assert!(find_cli(&Verification::Off).is_err());
        let path = PathBuf::from("/opt/sc");
        assert_eq!(find_cli(&Verification::With(path.clone())), Ok(path));
    }
}

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod cli_tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn an_unblocked_probe_keeps_its_version_even_on_failure() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("solidcraft-cli");
        std::fs::write(&cli, "#!/bin/sh\necho 'solidcraft-cli 0.1.0'\nexit 3\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            version_of(&cli),
            Ok(Some("solidcraft-cli 0.1.0".to_owned()))
        );
        assert!(matches!(
            usable_cli(&Verification::With(cli)),
            Err(NoCli::TooOld(_))
        ));
    }

    /// A stand-in SolidCraft CLI: `script` runs with `$design` (the design path) and must
    /// print the eval result, which is written to the `--json-out` file.
    #[test]
    fn the_newest_solidcraft_app_carries_the_cli() {
        let dir = tempfile::tempdir().unwrap();
        for (app, version, id) in [
            (
                "SolidCraft.app",
                Some("0.44.1"),
                "ai.storyteller.solidcraft",
            ),
            (
                "SolidCraft 2.app",
                Some("0.48.0"),
                "io.tangencylabs.solidcraft",
            ),
            ("SolidCraft old.app", None, "ai.storyteller.solidcraft"),
            ("Other.app", Some("9.0"), "org.example.other"),
        ] {
            let macos = dir.path().join(app).join("Contents/MacOS");
            std::fs::create_dir_all(&macos).unwrap();
            std::fs::write(macos.join(CLI_NAME), b"").unwrap();
            if let Some(version) = version {
                std::fs::write(
                    dir.path().join(app).join("Contents/Info.plist"),
                    format!(
                        "<dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key>\n<string>{version}</string></dict>"
                    ),
                )
                .unwrap();
            }
        }
        let cli = in_app_bundles(&[dir.path().to_path_buf(), dir.path().join("missing")]).unwrap();
        assert!(
            cli.ends_with("SolidCraft 2.app/Contents/MacOS/solidcraft-cli"),
            "{cli:?}"
        );
        assert_eq!(in_app_bundles(&[dir.path().join("missing")]), None);
    }

    #[test]
    fn automatic_cli_selection_compares_versions_across_locations() {
        let path = PathBuf::from("path/solidcraft-cli");
        let app = PathBuf::from("applications/solidcraft-cli");
        let found = newest_cli([path.clone(), app.clone()], &|candidate| {
            Some(if candidate == path.as_path() {
                [0, 27, 0]
            } else {
                [0, 29, 0]
            })
        });
        assert_eq!(found, Some(app));
        assert_eq!(newest_cli([path.clone()], &|_| None), Some(path));
    }

    fn version_script(dir: &Path, name: &str, line: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\necho '{line}'\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn finds_the_cli_beside_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("dutchman");
        assert_eq!(beside(&program), None);
        let cli = version_script(dir.path(), "solidcraft-cli", "solidcraft-cli 0.48.0");
        assert_eq!(beside(&program), Some(cli));
    }

    #[test]
    fn a_chosen_cli_must_answer_as_solidcraft() {
        let dir = tempfile::tempdir().unwrap();
        let cli = version_script(dir.path(), "solidcraft-cli", "solidcraft-cli 0.48.0");
        assert_eq!(chosen_cli(&cli), Ok(cli));
        let other = version_script(dir.path(), "other-tool", "other-tool 1.2.3");
        assert!(chosen_cli(&other)
            .unwrap_err()
            .contains("did not answer as solidcraft-cli"));
    }

    #[test]
    fn a_chosen_cli_timeout_can_be_retried_immediately() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = version_script(dir.path(), "solidcraft-cli", "unused");
        std::fs::write(
            &cli,
            "#!/bin/sh\nif [ ! -f \"$0.ready\" ]; then exec sleep 30; fi\necho 'solidcraft-cli 0.48.0'\n",
        )
        .unwrap();
        struct ResetWaits;
        impl Drop for ResetWaits {
            fn drop(&mut self) {
                version_cache::TEST_WAITS.with(|waits| waits.set(None));
            }
        }
        let _reset = ResetWaits;
        version_cache::TEST_WAITS.with(|waits| {
            waits.set(Some((Duration::from_millis(30), Duration::from_millis(80))));
        });
        let why = chosen_cli(&cli).unwrap_err();
        assert!(why.contains("took too long"), "{why}");
        assert!(!why.contains("did not answer"), "{why}");
        assert!(version_cache::timed_out(&cli));
        std::fs::write(cli.with_extension("ready"), "").unwrap();
        // Automatic discovery retries as well; earlier timeouts cannot change a later design.
        version_cache::TEST_WAITS.with(|waits| {
            waits.set(Some((Duration::from_secs(2), Duration::from_secs(2))));
        });
        assert_eq!(
            version_of(&cli),
            Ok(Some("solidcraft-cli 0.48.0".to_owned()))
        );
        version_cache::TEST_WAITS.with(|waits| {
            waits.set(Some((Duration::from_secs(2), Duration::from_secs(2))));
        });
        assert_eq!(chosen_cli(&cli), Ok(cli.clone()));
        assert!(!version_cache::timed_out(&cli));
    }

    #[test]
    fn a_chosen_cli_older_than_the_oldest_supported_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cli = version_script(dir.path(), "solidcraft-cli", "solidcraft-cli 0.17.0");
        let why = chosen_cli(&cli).unwrap_err();
        assert!(why.contains("older than SolidCraft 0.18 patch 2"), "{why}");
        let floor = version_script(dir.path(), "floor", "solidcraft-cli 0.18.2");
        assert_eq!(chosen_cli(&floor), Ok(floor));
    }

    #[test]
    fn a_chosen_app_uses_the_cli_beside_it_and_is_never_started() {
        let dir = tempfile::tempdir().unwrap();
        let started = dir.path().join("started");
        let app = dir.path().join("SolidCraft-0.30.1-windows-x64");
        std::fs::write(
            &app,
            format!(
                "#!/bin/sh\ntouch '{}'\necho 'solidcraft 0.30.1'\n",
                started.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(chosen_cli(&app).unwrap_err().contains("portable ZIP"));
        let cli = version_script(dir.path(), "solidcraft-cli", "solidcraft-cli 0.48.1");
        assert_eq!(chosen_cli(&app), Ok(cli));
        assert!(!started.exists());
    }

    fn fake_cli(dir: &Path, script: &str) -> PathBuf {
        let path = dir.join("solidcraft-cli");
        let body = format!("#!/bin/sh\ndesign=\"$2\"\nout=\"$4\"\n{{\n{script}\n}} > \"$out\"\n");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn an_exit_naming_a_body_it_could_not_measure_keeps_the_measured_bodies() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let named = "echo '{\"bodies\":[{\"name\":\"Body\",\"volume_mm3\":1000},{\"name\":\"Body (2)\",\"error\":\"nonpositive mass or volume\"}],\"timeline\":[]}'; exit 1";
        let cli = fake_cli(dir.path(), named);
        let value = evaluate_json(&cli, DEFAULT_TIMEOUT, dir.path(), "design", b"design").unwrap();
        assert!(value.get("evaluation_failed").is_none(), "{value}");
        assert_eq!(value["bodies"][1]["error"], "nonpositive mass or volume");

        // No error, an empty one or a null one names no failure: the exit stands.
        for error in ["", ",\"error\":\"\"", ",\"error\":null"] {
            let unnamed = format!(
                "echo '{{\"bodies\":[{{\"name\":\"Body\",\"volume_mm3\":1000{error}}}],\"timeline\":[]}}'; exit 1"
            );
            let cli = fake_cli(dir.path(), &unnamed);
            let value =
                evaluate_json(&cli, DEFAULT_TIMEOUT, dir.path(), "design", b"design").unwrap();
            assert!(value.get("evaluation_failed").is_some(), "{value}");
        }
    }

    #[test]
    fn a_script_design_that_writes_no_result_is_not_read_back_as_its_result() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("solidcraft-cli");
        std::fs::write(&cli, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = br#"[{"cmd":"solid.box","params":{"length":1,"width":1,"height":1}}]"#;
        assert_eq!(evaluator_extension(script), "json");
        let result = evaluate_json(&cli, DEFAULT_TIMEOUT, dir.path(), "design", script);
        assert!(
            result
                .as_ref()
                .is_err_and(|why| why.contains("wrote no result")),
            "{result:?}"
        );
    }

    fn eval(volume: f64, error: &str) -> String {
        format!(
            "echo '{{\"bodies\":[{{\"volume_mm3\":{volume}}}],\"timeline\":[{{\"name\":\"Extrude1\",\"error\":{error}}}]}}'"
        )
    }

    fn by_design(original: &str, history: &str) -> String {
        format!("case \"$design\" in *original*) {original};; *) {history};; esac")
    }

    fn run(script: &str, timeout: Duration) -> Outcome {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), script);
        compare(
            &cli,
            timeout,
            b"history",
            b"original",
            Expected {
                solids: 1,
                ..Expected::default()
            },
        )
    }

    #[test]
    fn comparing_original_and_history_labels_the_two_evaluation_clocks() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), &eval(1000.0, "null"));
        let events = std::sync::Mutex::new(Vec::new());
        let callback = |event| events.lock().unwrap().push(event);
        let progress = dutchman_core::Progress::new(&callback);
        assert_eq!(
            compare_with_progress(
                &cli,
                DEFAULT_TIMEOUT,
                b"history",
                b"original",
                Expected::default(),
                Some(&progress),
                "Bracket",
                dutchman_core::progress_words::history_limit(false, false),
            ),
            Outcome::Matches
        );
        let events = events.into_inner().unwrap();
        for (kind, label) in [
            (
                dutchman_core::StepKind::CheckingOriginal,
                "original geometry",
            ),
            (dutchman_core::StepKind::CheckingHistory, "rebuilt history"),
        ] {
            assert!(events.iter().any(|event| event
                .running
                .as_ref()
                .is_some_and(|step| step.kind == kind && step.name.as_deref() == Some("Bracket"))
                && event.running_line().contains(label)));
        }
    }

    #[test]
    fn slow_solidcraft_emits_progress_while_the_child_runs() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), "exec sleep 30");
        let events = std::sync::Mutex::new(Vec::new());
        let callback = |event| events.lock().unwrap().push(event);
        let progress = dutchman_core::Progress::new(&callback);
        progress.run(|| {
            compare_with_progress(
                &cli,
                Duration::from_secs(6),
                b"history",
                b"original",
                Expected::default(),
                Some(&progress),
                "Synthetic block",
                dutchman_core::progress_words::history_limit(false, false),
            )
        });
        let events = events.into_inner().unwrap();
        let beats: Vec<_> = events
            .iter()
            .filter(|e| e.heartbeat && e.running.is_some())
            .collect();
        assert!(!beats.is_empty());
        for event in beats {
            let line = event.running_line();
            let step = event.running.as_ref().unwrap();
            if step.limit_ms.is_some_and(|limit| step.elapsed_ms >= limit) {
                assert!(line.contains("limit and stopped;"));
                assert!(!line.contains("--no-verify"));
            } else {
                assert!(line.contains("in SolidCraft:"));
                assert!(line.ends_with("(--no-verify skips this step)"));
            }
            assert!(event.running.as_ref().unwrap().elapsed_ms >= 1000);
        }
    }

    #[test]
    fn timeout_reports_the_part_and_the_unverified_outcome_before_step_ends() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), "exec sleep 2");
        let events = std::sync::Mutex::new(Vec::new());
        let callback = |event| events.lock().unwrap().push(event);
        let progress = dutchman_core::Progress::new(&callback);
        let outcome = compare_with_progress(
            &cli,
            Duration::from_millis(20),
            b"history",
            b"original",
            Expected::default(),
            Some(&progress),
            "Bracket",
            dutchman_core::progress_words::history_limit(false, true),
        );
        assert!(matches!(outcome, Outcome::Unverified(why) if why.contains("ran out of time")));
        let events = events.into_inner().unwrap();
        assert!(events.iter().any(|e| e
            .running
            .as_ref()
            .is_some_and(|s| s.name.as_deref() == Some("Bracket")
                && s.kind == dutchman_core::StepKind::CheckingOriginal
                && s.elapsed_ms >= 20)
            && e.running_line().contains(
                "the history is kept, unverified and hidden, beside the imported geometry."
            )));
        assert!(events
            .last()
            .unwrap()
            .running
            .as_ref()
            .unwrap()
            .name
            .is_none());
    }

    #[test]
    fn a_sigkill_without_unapproved_quarantine_keeps_its_failure_message() {
        assert!(matches!(
            run("kill -KILL $$", DEFAULT_TIMEOUT),
            Outcome::Unverified(why) if why.contains("signal: 9")
        ));
    }

    #[test]
    fn an_original_that_opens_unsoundly_keeps_the_source_geometry() {
        // The original opens as an empty shell; the history replays to a solid.
        let shell = by_design(&eval(0.0, "null"), &eval(1000.0, "null"));
        assert_eq!(
            run(&shell, DEFAULT_TIMEOUT),
            Outcome::Differs(
                "the original geometry cannot be compared with: SolidCraft gives 0 of its 1 \
                 solids a volume; the others open as empty shells; keeping the original geometry"
                    .to_owned()
            )
        );
        let inside_out = by_design(&eval(-65.4, "null"), &eval(1000.0, "null"));
        assert!(matches!(
            run(&inside_out, DEFAULT_TIMEOUT),
            Outcome::Differs(_)
        ));
        // A history that does not replay still differs.
        let failing = by_design(&eval(0.0, "null"), &eval(0.0, "\"profile not closed\""));
        assert!(matches!(
            run(&failing, DEFAULT_TIMEOUT),
            Outcome::Differs(_)
        ));
    }

    #[test]
    fn base_imports_need_a_volume_even_when_their_faces_and_area_are_measured() {
        // Synthetic imported box: face and area measurements survive an open import,
        // but cannot establish that it still bounds the source solid.
        let imported = |volume: Value, closed: bool| {
            format!(
                "echo '{}'",
                serde_json::json!({
                    "bodies": [{"volume_mm3": volume, "closed": closed,
                        "faces": 6, "area_mm2": 600.0,
                        "bbox": {"min": [0, 0, 0], "max": [10, 10, 10]}}],
                    "timeline": [{"name": "Base Feature", "type": "import", "error": null}]
                })
            )
        };
        let solid = imported(serde_json::json!(1000.0), true);
        assert_eq!(run(&solid, DEFAULT_TIMEOUT), Outcome::Matches);
        let open = imported(Value::Null, false);
        for history in [&open, &solid] {
            assert!(matches!(
                run(&by_design(&open, history), DEFAULT_TIMEOUT),
                Outcome::Differs(why) if why.contains("keeping the original geometry")
            ));
        }
    }

    #[test]
    fn no_source_solid_keeps_the_rebuild_explicitly_unverified() {
        assert!(matches!(
            super::unavailable_source(Expected::default(), "no measurement".to_owned()),
            Outcome::Unverified(why) if why.contains("no source solid is available")
        ));
    }

    #[test]
    fn an_absent_source_body_keeps_a_successful_rebuild_unverified() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let script = by_design("echo '{\"bodies\":[]}'", &eval(125.0, "null"));
        let cli = fake_cli(dir.path(), &script);
        assert!(matches!(
            compare(
                &cli,
                DEFAULT_TIMEOUT,
                b"history",
                b"original",
                Expected::default()
            ),
            Outcome::Unverified(why) if why == "no source solid or sheet is available for comparison; keeping the rebuild"
        ));
    }

    #[test]
    fn a_matching_replay_matches() {
        let script = by_design(&eval(1000.0, "null"), &eval(1000.0, "null"));
        assert_eq!(run(&script, DEFAULT_TIMEOUT), Outcome::Matches);
    }

    #[test]
    fn merged_faces_and_open_shells_do_not_hide_a_measured_difference() {
        let measured = |faces, volume, area, warning| {
            let value = serde_json::json!({
                "bodies": [{
                    "volume_mm3": volume, "area_mm2": area,
                    "bbox": {"min": [0, 0, 0], "max": [10, 10, 10]}
                }],
                "timeline": [{"warning": warning}],
                "total": {"faces": faces}
            });
            format!("echo '{value}'")
        };
        let original = measured(14, 1000.0, 600.0, "");
        let open = "solid #1: imported as an open body (the shell is not closed)";
        // The small measurement differences are within the existing mesh tolerances.
        let merged = measured(10, 1000.01, 600.01, open);
        assert_eq!(
            run(&by_design(&original, &merged), DEFAULT_TIMEOUT),
            Outcome::Matches
        );
        for (volume, area, measure) in [(900.0, 600.0, "volume"), (1000.0, 500.0, "area")] {
            let missing = measured(10, volume, area, open);
            assert!(matches!(
                run(&by_design(&original, &missing), DEFAULT_TIMEOUT),
                Outcome::Differs(why) if why.contains(measure)
            ));
        }
    }

    #[test]
    fn a_different_volume_differs() {
        let script = by_design(&eval(1000.0, "null"), &eval(900.0, "null"));
        assert!(matches!(run(&script, DEFAULT_TIMEOUT), Outcome::Differs(_)));
    }

    #[test]
    fn a_nonzero_eval_preserves_the_named_timeline_failure() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(
            dir.path(),
            &format!("{}; exit 1", eval(0.0, "\"Synthetic refusal\"")),
        );
        assert_eq!(
            super::replay(&cli, DEFAULT_TIMEOUT, b"design").0,
            Outcome::Differs("feature \"Extrude1\" failed: Synthetic refusal".to_owned())
        );
    }

    #[test]
    fn a_failing_feature_differs() {
        let script = by_design(&eval(1000.0, "null"), &eval(1000.0, "\"no profile\""));
        assert_eq!(
            run(&script, DEFAULT_TIMEOUT),
            Outcome::Differs("feature \"Extrude1\" failed: no profile".to_owned())
        );
    }

    #[test]
    fn a_history_evaluation_without_named_failures_is_unverified() {
        let script = by_design(&eval(1000.0, "null"), "exit 3");
        assert!(matches!(
            run(&script, DEFAULT_TIMEOUT),
            Outcome::Unverified(_)
        ));
    }

    #[test]
    fn an_original_solidcraft_cannot_read_keeps_the_source_geometry() {
        let script = by_design("exit 3", &eval(1000.0, "null"));
        assert!(matches!(run(&script, DEFAULT_TIMEOUT), Outcome::Differs(_)));
    }

    #[test]
    fn a_check_stops_above_the_floor_where_a_conversion_stops() {
        assert!(below_check_floor(Some(CHECK_MEMORY_FLOOR - 1)));
        assert!(!below_check_floor(Some(CHECK_MEMORY_FLOOR)));
        assert!(!below_check_floor(None));
        const { assert!(CHECK_MEMORY_FLOOR > 1 << 30) };
    }

    #[test]
    fn a_slow_solidcraft_leaves_it_unverified() {
        let outcome = run("sleep 5", Duration::from_millis(200));
        assert!(
            matches!(&outcome, Outcome::Unverified(why) if why.contains("ran out of time")),
            "{outcome:?}"
        );
    }

    fn import_check(script: &str) -> Shown {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), script);
        check_import(
            &cli,
            DEFAULT_TIMEOUT,
            b"design",
            Expected {
                solids: 0,
                sheets: 0,
                ..Expected::default()
            },
        )
        .0
    }

    #[test]
    fn what_solidcraft_opens_is_counted_body_by_body() {
        let eval = parse(&serde_json::json!({
            "bodies": [
                {"volume_mm3": 1000.0, "closed": true, "faces": 6},
                {"volume_mm3": null, "closed": false, "faces": 5},
                {"volume_mm3": null, "closed": true, "faces": 4},
            ],
            "timeline": [{"name": "Import", "error": null,
                "warning": "solid #12: left out: face #9: synthetic edge failure"}],
        }))
        .unwrap();
        assert_eq!(
            super::Opened::of(&eval),
            super::Opened {
                bodies: 3,
                with_volume: 1,
                closed_without_volume: 1,
                faces: Some(15),
                open_faces: Some(5),
                volume: 1000.0,
                size: None,
                area: None,
                omitted: true,
                empty: 0,
                solids: vec![super::Solid {
                    volume: 1000.0,
                    slack: 0.0,
                    sides: None,
                }],
                refused: Vec::new(),
            }
        );
        // The box goes around all bodies and the areas add up; both are unknown when one body
        // has none.
        let measured = |second: serde_json::Value| {
            let eval = parse(&serde_json::json!({"bodies": [
                {"volume_mm3": 6.0, "area_mm2": 22.0, "bbox": {"min": [0, 0, 0], "max": [1, 2, 3]}},
                second,
            ]}))
            .unwrap();
            let opened = super::Opened::of(&eval);
            (opened.size, opened.area)
        };
        assert_eq!(
            measured(serde_json::json!({"volume_mm3": 4.0, "area_mm2": 18.0,
                "bbox": {"min": [-4, 0, 0], "max": [0, 1, 1]}})),
            (Some([5.0, 2.0, 3.0]), Some(40.0))
        );
        assert_eq!(
            measured(serde_json::json!({"volume_mm3": 1.0})),
            (None, None)
        );
        // An older SolidCraft that doesn't count faces leaves the count open.
        let eval = parse(&serde_json::json!({"bodies": [{"volume_mm3": 1.0}]})).unwrap();
        assert_eq!(super::Opened::of(&eval).faces, None);
    }

    #[test]
    fn an_import_solidcraft_shows_short_is_reported() {
        let whole =
            "echo '{\"bodies\":[{\"volume_mm3\":1000}],\"timeline\":[],\"total\":{\"faces\":6}}'";
        assert_eq!(import_check(whole), Shown::Whole);
        let short = "echo '{\"bodies\":[{\"volume_mm3\":3.3}],\"timeline\":[{\"name\":\"cube\",\"error\":null,\"warning\":\"3 faces could not be meshed\"}],\"total\":{\"faces\":3}}'";
        assert_eq!(
            import_check(short),
            Shown::Short("3 faces could not be meshed".to_owned())
        );
        assert!(matches!(import_check("exit 3"), Shown::Unchecked(_)));
        assert!(matches!(import_check("echo nonsense"), Shown::Unchecked(_)));
    }

    #[test]
    fn a_missing_cli_leaves_it_unverified() {
        let outcome = compare(
            Path::new("/nonexistent/solidcraft-cli"),
            DEFAULT_TIMEOUT,
            b"h",
            b"o",
            Expected {
                solids: 1,
                ..Expected::default()
            },
        );
        assert!(matches!(outcome, Outcome::Unverified(_)));
    }
    #[test]
    fn versions_are_read_from_the_cli_line() {
        assert_eq!(parse_version("solidcraft-cli 0.19.0"), Some([0, 19, 0]));
        assert_eq!(parse_version("solidcraft-cli v0.18"), Some([0, 18, 0]));
        assert_eq!(parse_version("solidcraft-cli 1.2.3-beta"), Some([1, 2, 3]));
        assert_eq!(parse_version("no version here"), None);
    }

    #[test]
    fn target_window_bounds_and_default_are_consistent() {
        assert_eq!(WINDOW_OLDEST, [0, 61, 0]);
        assert!(OLDEST_SOLIDCRAFT <= WINDOW_OLDEST);
        assert!(SolidCraftVersion(WINDOW_OLDEST) <= SolidCraftVersion::default());
        assert!(SolidCraftVersion(OLDEST_SOLIDCRAFT) <= SolidCraftVersion::default());
        assert!(DEFAULT_SOLIDCRAFT <= NEWEST_SOLIDCRAFT);
        assert_eq!(SolidCraftVersion::default().to_string(), "0.69.0");
        let [major, minor] = DEFAULT_SOLIDCRAFT;
        assert_eq!(
            SolidCraftVersion::default(),
            SolidCraftVersion([major, minor, 0])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_cli_that_answers_without_a_version_keeps_the_default() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = fake_cli(dir.path(), "exit 0");
        let verification = Verification::With(cli);
        assert_eq!(
            SolidCraftVersion::detected(&verification),
            SolidCraftVersion::default()
        );
        assert!(!version_timed_out(&verification));
    }

    #[cfg(unix)]
    #[test]
    fn timed_out_installed_cli_without_cache_uses_the_support_window_floor() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        // A CLI that never answers `--version` (fake_cli's output redirect would end it at once).
        let cli = dir.path().join("solidcraft-cli");
        std::fs::write(&cli, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let verification = Verification::With(cli);
        assert!(cached_solidcraft_version(&verification).is_none());
        version_cache::TEST_WAITS.with(|waits| {
            waits.set(Some((
                std::time::Duration::from_millis(30),
                std::time::Duration::from_millis(80),
            )))
        });
        let started = dutchman_core::time::Instant::now();
        let detected = SolidCraftVersion::detected(&verification);
        version_cache::TEST_WAITS.with(|waits| waits.set(None));
        assert_eq!(detected, SolidCraftVersion(WINDOW_OLDEST));
        assert!(version_timed_out(&verification));
        // Finish well before the fake CLI's 30 s sleep; allow runner scheduling delays.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "{:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn target_defaults_to_the_found_cli_or_the_built_in_newest() {
        let _turn = crate::testing::scripts();
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for version in [
            "0.18.2", "0.20.0", "0.25.1", "0.27.1", "0.40.0", "0.41.0", "0.42.0", "0.43.0",
            "0.44.0", "0.44.1", "0.44.9", "0.45.0", "0.45.9", "0.46.0", "0.46.9", "0.47.0",
            "0.47.9", "0.48.0", "0.48.9", "0.49.0", "0.49.9", "0.50.0", "0.51.0", "0.51.2",
            "0.51.9", "0.52.0", "nonsense", "0.17.0",
        ] {
            let cli = dir.path().join(version);
            std::fs::write(
                &cli,
                format!("#!/bin/sh\necho 'solidcraft-cli {version}'\n"),
            )
            .unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            let verification = Verification::With(cli);
            // A CLI that answers with an unusable version keeps the built-in default; only a CLI
            // that never answers gets the support window's oldest release.
            let expected = version
                .parse::<SolidCraftVersion>()
                .unwrap_or_default()
                .min(SolidCraftVersion::default());
            assert_eq!(SolidCraftVersion::detected(&verification), expected);
            assert_eq!(
                crate::SolidCraftWriter::new()
                    .verification(verification)
                    .resolved_version(),
                expected
            );
        }
        assert_eq!(
            crate::SolidCraftWriter::new()
                .verification(Verification::Off)
                .resolved_version(),
            SolidCraftVersion::detected(&Verification::Auto)
        );
        assert_eq!(
            crate::SolidCraftWriter::new()
                .verification(Verification::With(dir.path().join("missing")))
                .resolved_version(),
            SolidCraftVersion::default()
        );
        assert_eq!(
            crate::SolidCraftWriter::new()
                .verification(Verification::Off)
                .target_version(Some(SolidCraftVersion::V0_25_1))
                .resolved_version(),
            SolidCraftVersion::V0_25_1
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_solidcraft_too_old_is_refused_with_the_reason() {
        let _turn = crate::testing::scripts();
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let cli = |name: &str, version: &str| {
            let path = dir.path().join(name);
            std::fs::write(
                &path,
                format!("#!/bin/sh\necho 'solidcraft-cli {version}'\n"),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let old = cli("old", "0.17.0");
        match usable_cli(&Verification::With(old)) {
            Err(NoCli::TooOld(why)) => assert!(
                why.starts_with("solidcraft-cli 0.17.0 at ")
                    && why.ends_with(
                        "is older than SolidCraft 0.18 patch 2, the oldest that opens \
                                      and checks Dutchman's designs; install a newer SolidCraft"
                    ),
                "{why}"
            ),
            other => panic!("{other:?}"),
        }
        let new = cli("new", "0.19.0");
        assert_eq!(usable_cli(&Verification::With(new.clone())), Ok(new));
        assert!(matches!(
            usable_cli(&Verification::Off),
            Err(NoCli::NotFound(_))
        ));
    }

    #[test]
    fn unified_threads_are_supported_from_050() {
        for (minor, patch, supported) in [
            (18, 2, false),
            (45, 0, false),
            (49, 0, false),
            (49, 1, false),
            (49, 99, false),
            (50, 0, true),
            (50, 1, true),
            (51, 0, true),
        ] {
            let target = SolidCraftVersion([0, minor, patch]);
            assert_eq!(
                VersionGate::UnifiedThread.supported(target),
                supported,
                "0.{minor}.{patch}"
            );
        }
        assert!(VersionGate::UnifiedThread.supported(SolidCraftVersion::default()));
    }

    #[test]
    fn sheets_are_not_reported_as_inside_out_or_open() {
        let eval = |volumes: &[f64], warnings: &[&str]| Eval {
            raw: Value::Null,
            bodies: super::tests::volumes_of(volumes),
            errors: Vec::new(),
            warnings: warnings.iter().map(|w| (*w).to_owned()).collect(),
        };
        let open = "solid #6704: imported as an open body (the shell is not closed)";
        // A solid and a sheet disk, which SolidCraft gives a negative volume and calls open.
        let one_sheet = Expected {
            solids: 1,
            sheets: 1,
            ..Expected::default()
        };
        assert_eq!(
            shown(&eval(&[1000.0, -2629.0], &[open]), one_sheet),
            Shown::Whole
        );
        // A solid inside out, or a second open shell, is still reported.
        assert_eq!(
            shown(&eval(&[-1000.0, -2629.0], &[open, open]), one_sheet),
            Shown::Short(format!(
                "SolidCraft reads 1 body inside out, with a negative volume; SolidCraft gives 0 \
                 of its 1 solids a volume; the others open as empty shells; {open}"
            ))
        );
        // Without sheets, both are faults.
        assert!(matches!(
            shown(&eval(&[1000.0, -2629.0], &[open]), Expected::default()),
            Shown::Short(_)
        ));
    }

    /// A stand-in CLI that runs `body`, for the activity log tests.
    fn activity_cli(dir: &Path, body: &str) -> PathBuf {
        let cli = dir.join(CLI_NAME);
        std::fs::write(&cli, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        cli
    }

    #[test]
    fn a_cli_run_records_its_start_and_exit_in_the_activity_log() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        // `run <script> --in <design> --results --allow-errors --json-out <output>`
        let cli = activity_cli(dir.path(), "printf '[]' > \"$8\"");
        let log = dir.path().join(dutchman_core::activity::FILE_NAME);
        let design = dir.path().join("design.sc");
        let deadline = Instant::now() + Duration::from_secs(30);
        let results = dutchman_core::activity::with_log(Some(log.clone()), || {
            run_script(&cli, deadline, dir.path(), "check", &design, &[])
        });
        assert_eq!(results, Ok(Vec::new()));
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines[0].contains("process start: solidcraft-cli (pid ")
                && lines[0].ends_with(") to replay the design's history checks"),
            "{text}"
        );
        assert!(
            lines[1].ends_with("to replay the design's history checks: exit code 0"),
            "{text}"
        );
        // Only the program's name and purpose: never its folder, arguments or files.
        assert!(!text.contains(&*dir.path().to_string_lossy()), "{text}");
    }

    #[test]
    fn a_cli_run_stopped_at_its_deadline_says_so_in_the_activity_log() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = activity_cli(dir.path(), "exec sleep 30");
        let log = dir.path().join(dutchman_core::activity::FILE_NAME);
        let design = dir.path().join("design.sc");
        let deadline = Instant::now() + Duration::from_millis(200);
        let results = dutchman_core::activity::with_log(Some(log.clone()), || {
            run_script(&cli, deadline, dir.path(), "check", &design, &[])
        });
        assert!(results.is_err());
        let text = std::fs::read_to_string(&log).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(
            text.ends_with("to replay the design's history checks: stopped by Dutchman\n"),
            "{text}"
        );
    }

    #[test]
    fn a_cli_that_cannot_start_is_recorded_in_the_activity_log() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join(dutchman_core::activity::FILE_NAME);
        let missing = dir.path().join("missing").join(CLI_NAME);
        let spawned = dutchman_core::activity::with_log(Some(log.clone()), || {
            spawn(&missing, "check the written design", |_| {}).map(|_| ())
        });
        assert!(spawned.is_err());
        let text = std::fs::read_to_string(&log).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(
            text.contains("process did not start: solidcraft-cli to check the written design: "),
            "{text}"
        );
    }

    #[test]
    fn a_cli_run_writes_no_activity_log_while_it_is_off() {
        let _turn = crate::testing::scripts();
        let dir = tempfile::tempdir().unwrap();
        let cli = activity_cli(dir.path(), "printf '[]' > \"$8\"");
        let design = dir.path().join("design.sc");
        let deadline = Instant::now() + Duration::from_secs(30);
        let results = dutchman_core::activity::with_log(None, || {
            run_script(&cli, deadline, dir.path(), "check", &design, &[])
        });
        assert_eq!(results, Ok(Vec::new()));
        assert!(!dir.path().join(dutchman_core::activity::FILE_NAME).exists());
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn selected_targets_warn_without_changing_supported_release_checks() {
        let target = SolidCraftVersion::default();
        for found in ["0.18.2", "0.52.0", "0.60.0", "0.68.9"] {
            assert!(target_version_notice(target, found)
                .unwrap()
                .contains("older than 0.69"));
        }
        assert!(target_version_notice(target, "0.69.0").is_none());
        assert!(target_version_notice(target, "0.69.2").is_none());
        assert!(target_version_notice(target, "0.70.0").is_none());
        assert!(target_version_notice(target, "0.18.1").is_none());
        assert!(target_version_notice("0.61.0".parse().unwrap(), "0.60")
            .unwrap()
            .contains("older than 0.61"));
    }

    #[test]
    fn new_history_paths_flatten_below_the_release_window() {
        for gate in [VersionGate::HistoryBody, VersionGate::SplitFaces] {
            assert!(!gate.supported("0.18.2".parse().unwrap()));
            assert!(!gate.supported("0.39.0".parse().unwrap()));
            assert!(gate.supported(SolidCraftVersion::V0_40_0));
        }
        assert!(target_loses_history("0.39.0".parse().unwrap()));
    }

    #[test]
    fn target_040_keeps_030_writer_capabilities() {
        let target: SolidCraftVersion = "0.40.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
        ] {
            assert_eq!(
                gate.supported(target),
                gate.supported(SolidCraftVersion::V0_30_0)
            );
        }
        assert_eq!(target.extension(), SolidCraftVersion::V0_30_0.extension());
        // Legacy capabilities stay unchanged; newer representations need 0.44.
        assert!(!VersionGate::ThinExtrude.supported(target));
        assert!(!VersionGate::SlantedFaceExtent.supported(target));
        assert!(target_loses_history(target));
    }

    #[test]
    fn target_041_keeps_040_writer_capabilities() {
        let target: SolidCraftVersion = "0.41.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.40.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        // Legacy capabilities stay unchanged; newer representations need 0.44.
        assert!(!VersionGate::ThinExtrude.supported(target));
        assert!(!VersionGate::SlantedFaceExtent.supported(target));
        assert!(target_loses_history(target));
    }

    #[test]
    fn target_042_keeps_041_writer_capabilities() {
        let target: SolidCraftVersion = "0.42.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.41.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        // Legacy capabilities stay unchanged; newer representations need 0.44.
        assert!(!VersionGate::ThinExtrude.supported(target));
        assert!(!VersionGate::SlantedFaceExtent.supported(target));
        assert!(target_loses_history(target));
    }

    #[test]
    fn target_043_keeps_042_writer_capabilities() {
        let target: SolidCraftVersion = "0.43.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.42.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        // Legacy capabilities stay unchanged; newer representations need 0.44.
        assert!(!VersionGate::ThinExtrude.supported(target));
        assert!(!VersionGate::SlantedFaceExtent.supported(target));
        assert!(target_loses_history(target));
    }

    #[test]
    fn target_044_keeps_043_writer_capabilities() {
        let target: SolidCraftVersion = "0.44.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.43.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        // 0.45 also enables the 0.44.1 closed-circle blend gate by default.
        assert!(target_loses_history(target));
        assert!(!VersionGate::ScopedBodies.supported(previous));
        assert!(VersionGate::ScopedBodies.supported(target));
        assert!(!VersionGate::ClosedCircleBlend.supported(target));
        assert!(VersionGate::ClosedCircleBlend.supported(SolidCraftVersion::V0_44_1));
    }

    #[test]
    fn target_045_keeps_044_patch_1_writer_capabilities() {
        let target: SolidCraftVersion = "0.45.0".parse().unwrap();
        let previous = SolidCraftVersion::V0_44_1;
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!VersionGate::MoveBody.supported(previous));
        assert!(VersionGate::MoveBody.supported(target));
        assert!(!VersionGate::Draft.supported(target));
        assert!(!VersionGate::Draft.supported(SolidCraftVersion::V0_46_0));
        assert!(VersionGate::Draft.supported(SolidCraftVersion::V0_46_1));
        assert!(!loses_history_before_split_faces(previous));
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn every_target_before_052_loses_only_split_face_history() {
        for v in ["0.44.1", "0.45.0", "0.48.0", "0.50.9", "0.51.0"] {
            let target: SolidCraftVersion = v.parse().unwrap();
            assert!(!VersionGate::SplitFaceHistory.supported(target), "{v}");
            assert!(target_loses_history(target), "{v}");
            assert!(!loses_history_before_split_faces(target), "{v}");
        }
        let current: SolidCraftVersion = "0.52.0".parse().unwrap();
        assert!(!target_loses_history(current));
    }

    #[test]
    fn target_046_keeps_045_writer_capabilities() {
        let target: SolidCraftVersion = "0.46.2".parse().unwrap();
        let previous: SolidCraftVersion = "0.45.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
        // Draft history starts at 0.46.1, the oldest release in the window when it was gated.
        assert!(!VersionGate::Draft.supported(previous));
        assert!(VersionGate::Draft.supported(target));
    }

    #[test]
    fn target_047_keeps_046_writer_capabilities() {
        let target: SolidCraftVersion = "0.47.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.46.2".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_048_keeps_047_writer_capabilities() {
        let target: SolidCraftVersion = "0.48.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.47.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_049_keeps_048_writer_capabilities() {
        let target: SolidCraftVersion = "0.49.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.48.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_050_keeps_049_writer_capabilities() {
        let target: SolidCraftVersion = "0.50.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.49.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_051_keeps_050_writer_capabilities() {
        let target: SolidCraftVersion = "0.51.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.50.0".parse().unwrap();
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn transform_face_starts_at_052() {
        for target in ["0.18.2", "0.51.2"] {
            assert!(!VersionGate::TransformFace.supported(target.parse().unwrap()));
        }
        assert!(VersionGate::TransformFace.supported("0.52.0".parse().unwrap()));
    }

    #[test]
    fn target_052_keeps_051_2_writer_capabilities() {
        let target: SolidCraftVersion = "0.52.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.51.2".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(!VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_053_keeps_052_writer_capabilities() {
        let target: SolidCraftVersion = "0.53.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.52.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::Draft,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_054_keeps_053_writer_capabilities() {
        let target: SolidCraftVersion = "0.54.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.53.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
        assert!(!VersionGate::PinchedRegion.supported(previous));
        assert!(VersionGate::PinchedRegion.supported(target));
    }

    #[test]
    fn target_055_keeps_054_writer_capabilities() {
        let target: SolidCraftVersion = "0.55.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.54.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
            VersionGate::PinchedRegion,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_056_keeps_055_writer_capabilities() {
        // SolidCraft 0.56 saves design format 79; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.56.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.55.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_057_keeps_056_writer_capabilities() {
        // SolidCraft 0.57 saves design format 80; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.57.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.56.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_058_keeps_057_writer_capabilities() {
        // SolidCraft 0.58 saves design format 81; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.58.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.57.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_060_keeps_057_writer_capabilities() {
        // SolidCraft 0.60 saves design format 85; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.60.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.57.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_061_keeps_060_writer_capabilities() {
        // SolidCraft 0.61 saves design format 88; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.61.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.60.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_062_keeps_061_writer_capabilities() {
        // SolidCraft 0.62 saves design format 89; our writer gates stay unchanged.
        let target: SolidCraftVersion = "0.62.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.61.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_063_keeps_062_writer_capabilities() {
        // SolidCraft 0.63 lists no design-format change; writer gates stay unchanged.
        let target: SolidCraftVersion = "0.63.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.62.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_064_keeps_063_writer_capabilities() {
        // SolidCraft 0.64 lists no design-format change; writer gates stay unchanged.
        let target: SolidCraftVersion = "0.64.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.63.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_065_keeps_064_writer_capabilities() {
        // SolidCraft 0.65 folds its format, but still opens our format 23 design.
        let target: SolidCraftVersion = "0.65.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.64.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_066_keeps_065_writer_capabilities() {
        // SolidCraft 0.66 saves format 93, but still opens our format 23 design.
        let target: SolidCraftVersion = "0.66.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.65.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_067_keeps_066_writer_capabilities() {
        // SolidCraft 0.67 saves format 95, but still opens our format 23 design.
        let target: SolidCraftVersion = "0.67.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.66.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_068_keeps_067_writer_capabilities() {
        // SolidCraft 0.68 still opens our format 23 design.
        let target: SolidCraftVersion = "0.68.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.67.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn target_069_keeps_068_writer_capabilities() {
        // SolidCraft 0.69 still opens our format 23 design.
        let target: SolidCraftVersion = "0.69.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.68.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TwoDistanceFillet,
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn history_added_after_060_left_the_window_starts_at_069() {
        let older: SolidCraftVersion = "0.68.9".parse().unwrap();
        for gate in [
            VersionGate::UnequalRevolve,
            VersionGate::CrossSketchPath,
            VersionGate::StoredBodyTargets,
            VersionGate::MeasuredSplit,
            VersionGate::StoredResultSplit,
            VersionGate::PartSplit,
            VersionGate::SheetFold,
            VersionGate::HoleBothSides,
            VersionGate::MirroredPartCopy,
            VersionGate::ThinLoft,
            VersionGate::SlantedPlaneExtent,
            VersionGate::FlangeMaterialOutside,
            VersionGate::DatumPointedHoleEnd,
        ] {
            assert!(!gate.supported(older));
            assert!(gate.supported(SolidCraftVersion::V0_69_0));
        }
    }

    #[test]
    fn target_070_keeps_069_writer_capabilities() {
        // SolidCraft 0.70 still opens our format 23 design.
        let target: SolidCraftVersion = "0.70.0".parse().unwrap();
        let previous: SolidCraftVersion = "0.69.0".parse().unwrap();
        assert!(VersionGate::MultiSideTaper.supported(target));
        assert!(VersionGate::MultiSideTaper.supported(previous));
        for gate in [
            VersionGate::TwoDistanceFillet,
            VersionGate::TransformFace,
            VersionGate::EntryRecessTip,
            VersionGate::ConePrimitive,
            VersionGate::SketchProfileCoil,
            VersionGate::MirrorChain,
            VersionGate::HistoryBody,
            VersionGate::SplitFaces,
            VersionGate::ScopedBodies,
            VersionGate::ClosedCircleBlend,
            VersionGate::MoveBody,
            VersionGate::UnifiedThread,
        ] {
            assert_eq!(gate.supported(target), gate.supported(previous));
        }
        assert_eq!(target.extension(), previous.extension());
        assert!(!loses_history_before_split_faces(target));
    }

    #[test]
    fn minor_status_preserves_patch_sensitive_writer_rules() {
        let [major, minor] = NEWEST_SOLIDCRAFT;
        let newer = format!("{major}.{}.0", minor + 1);
        for (found, status) in [
            ("0.27.0", "older_than_target"),
            ("0.27.9", "older_than_target"),
            ("0.40.0", "older_than_target"),
            ("0.41.0", "older_than_target"),
            ("0.42.0", "older_than_target"),
            ("0.43.0", "older_than_target"),
            ("0.44.0", "older_than_target"),
            ("0.44.9", "older_than_target"),
            ("0.45.0", "older_than_target"),
            ("0.45.9", "older_than_target"),
            ("0.46.0", "older_than_target"),
            ("0.46.9", "older_than_target"),
            ("0.47.0", "older_than_target"),
            ("0.47.9", "older_than_target"),
            ("0.48.0", "older_than_target"),
            ("0.48.9", "older_than_target"),
            ("0.49.0", "older_than_target"),
            ("0.49.9", "older_than_target"),
            ("0.50.0", "older_than_target"),
            ("0.50.9", "older_than_target"),
            ("0.51.0", "older_than_target"),
            ("0.51.2", "older_than_target"),
            ("0.51.9", "older_than_target"),
            ("0.52.0", "older_than_target"),
            ("0.52.9", "older_than_target"),
            ("0.53.0", "older_than_target"),
            ("0.53.9", "older_than_target"),
            ("0.54.0", "older_than_target"),
            ("0.54.1", "older_than_target"),
            ("0.54.9", "older_than_target"),
            ("0.55.0", "older_than_target"),
            ("0.55.1", "older_than_target"),
            ("0.55.9", "older_than_target"),
            ("0.56.0", "older_than_target"),
            ("0.56.1", "older_than_target"),
            ("0.56.9", "older_than_target"),
            ("0.57.0", "older_than_target"),
            ("0.57.1", "older_than_target"),
            ("0.57.9", "older_than_target"),
            ("0.58.0", "older_than_target"),
            ("0.58.1", "older_than_target"),
            ("0.58.9", "older_than_target"),
            ("0.59.0", "older_than_target"),
            ("0.59.1", "older_than_target"),
            ("0.59.9", "older_than_target"),
            ("0.60.0", "older_than_target"),
            ("0.60.1", "older_than_target"),
            ("0.60.9", "older_than_target"),
            ("0.61.0", "older_than_target"),
            ("0.61.1", "older_than_target"),
            ("0.61.9", "older_than_target"),
            ("0.62.0", "older_than_target"),
            ("0.62.1", "older_than_target"),
            ("0.62.9", "older_than_target"),
            ("0.63.0", "older_than_target"),
            ("0.63.1", "older_than_target"),
            ("0.63.9", "older_than_target"),
            ("0.64.0", "older_than_target"),
            ("0.64.1", "older_than_target"),
            ("0.64.9", "older_than_target"),
            ("0.65.0", "older_than_target"),
            ("0.65.1", "older_than_target"),
            ("0.65.9", "older_than_target"),
            ("0.66.0", "older_than_target"),
            ("0.66.1", "older_than_target"),
            ("0.66.9", "older_than_target"),
            ("0.67.0", "older_than_target"),
            ("0.67.1", "older_than_target"),
            ("0.67.9", "older_than_target"),
            ("0.68.0", "older_than_target"),
            ("0.68.1", "older_than_target"),
            ("0.68.9", "older_than_target"),
            ("0.69.0", "current"),
            ("0.69.1", "current"),
            ("0.69.9", "current"),
            ("0.70.0", "current"),
            ("0.70.1", "current"),
            ("0.70.9", "current"),
            (newer.as_str(), "newer"),
            ("0.17.99", "too_old"),
        ] {
            assert_eq!(
                solidcraft_status(SolidCraftVersion::default(), Some(found)),
                status
            );
        }
        let before: SolidCraftVersion = "0.25.0".parse().unwrap();
        let after: SolidCraftVersion = "0.25.1".parse().unwrap();
        assert_eq!(before.minor(), after.minor());
        assert!(target_loses_history(before));
        assert!(!VersionGate::SketchProfileCoil.supported(before));
        assert!(VersionGate::SketchProfileCoil.supported(after));
        assert!(!VersionGate::MirrorChain.supported(before));
        assert!(VersionGate::MirrorChain.supported(after));
        // The patch-sensitive capabilities work, while current representations
        // still require a newer target and keep the history-loss notice.
        assert!(target_loses_history(after));
        assert!(!VersionGate::ThinExtrude.supported(after));
        assert!(VersionGate::ThinExtrude.supported(SolidCraftVersion::V0_44_0));
        // The newest target also retains closed-circle blends, added in 0.44.1.
        assert!(target_loses_history(SolidCraftVersion::V0_44_0));
        assert!(!loses_history_before_split_faces(
            SolidCraftVersion::V0_44_1
        ));
        assert!(!VersionGate::EntryRecessTip.supported("0.22.0".parse().unwrap()));
        assert!(VersionGate::EntryRecessTip.supported(SolidCraftVersion::V0_22_1));
        assert!(!VersionGate::HoleThreadDepth.supported(SolidCraftVersion::V0_30_0));
        assert!(VersionGate::HoleThreadDepth.supported(SolidCraftVersion::V0_40_0));
        assert!(!VersionGate::HoleThreadClass.supported("0.42.0".parse().unwrap()));
        assert!(VersionGate::HoleThreadClass.supported(SolidCraftVersion::V0_43_0));
        assert!(!VersionGate::ClosedCircleBlend.supported("0.44.0".parse().unwrap()));
        assert!(VersionGate::ClosedCircleBlend.supported(SolidCraftVersion::V0_44_1));
        assert!("0.18.1".parse::<SolidCraftVersion>().is_err());
        assert!("0.18.2".parse::<SolidCraftVersion>().is_ok());
        assert_eq!(
            solidcraft_status(SolidCraftVersion::default(), Some("0.18.1")),
            "too_old"
        );
    }
}

#[cfg(target_family = "wasm")]
fn version_of(_: &Path) -> Result<Option<String>, String> {
    Ok(None)
}
#[cfg(target_family = "wasm")]
pub fn version_timed_out(_: &Verification) -> bool {
    false
}

#[cfg(target_family = "wasm")]
pub fn solidcraft_version(_: &Verification) -> Option<String> {
    None
}
#[cfg(target_family = "wasm")]
pub fn cached_solidcraft_version(_: &Verification) -> Option<String> {
    None
}
#[cfg(target_family = "wasm")]
fn reg_query(_: &str, _: &str, _: &str) -> Option<String> {
    None
}

pub(crate) const OUTSIDE_TOO_SMALL: &str =
    "the outside cut region is too small for a measured input body";

/// Past a meeting point inside the body, the file does not say which extension goes on.
pub(crate) const MEETS_INSIDE: &str =
    "the extensions of an open profile meet inside the body, and no stored result shows which one goes on";

/// A cut without a stated target takes material from every body its region meets.
pub(crate) const OPEN_CUT_TARGET: &str =
    "an open profile cut does not state its target body, several bodies exist before it, and no stored result shows which ones it cuts";

/// An estimated outside-cut rectangle is sufficient only when it encloses every
/// measured input box, with the same positional clearance as profile proofs.
pub(crate) fn outside_contained(
    bounds: &Value,
    targets: Option<&Value>,
    bodies: Option<&[Placed]>,
    names: Option<&[String]>,
) -> Result<(), String> {
    let refused = "the outside cut region has no finite bounds";
    let unmeasured = "the outside cut has no measured input body";
    let mismatch = "the outside cut's body names do not match its targets";
    let bodies = bodies
        .filter(|bodies| !bodies.is_empty())
        .ok_or(unmeasured)?;
    if let Some(targets) = targets {
        let targets = targets.as_array().ok_or(mismatch)?;
        let names = names
            .filter(|names| names.len() == bodies.len())
            .ok_or(mismatch)?;
        if names.iter().any(|name| {
            !targets
                .iter()
                .any(|target| target.as_str() == Some(name.as_str()))
        }) {
            return Err(mismatch.to_owned());
        }
    }
    if targets.is_none() && bodies.len() > 1 && bounds.get("open_side").is_some() {
        return Err(OPEN_CUT_TARGET.to_owned());
    }
    // A revolved region is measured around its axis.
    if let Some(axis) = bounds.get("axis") {
        return match crate::history::revolved_region_contains(axis, bodies) {
            Some(true) => Ok(()),
            Some(false) => Err(OUTSIDE_TOO_SMALL.to_owned()),
            None => Err(unmeasured.to_owned()),
        };
    }
    let vector = |key: &str| -> Result<[f64; 3], String> {
        serde_json::from_value(bounds.get(key).cloned().ok_or(refused)?)
            .map_err(|_| refused.to_owned())
    };
    let origin = vector("origin")?;
    let x = vector("x")?;
    let y = vector("y")?;
    let low: [f64; 2] = serde_json::from_value(bounds.get("low").cloned().ok_or(refused)?)
        .map_err(|_| refused.to_owned())?;
    let high: [f64; 2] = serde_json::from_value(bounds.get("high").cloned().ok_or(refused)?)
        .map_err(|_| refused.to_owned())?;
    if origin
        .iter()
        .chain(&x)
        .chain(&y)
        .chain(&low)
        .chain(&high)
        .any(|v| !v.is_finite())
    {
        return Err(refused.to_owned());
    }
    // Missing measurements outrank an undersized region on another body.
    for body in bodies {
        let center = body.center.ok_or(unmeasured)?;
        let lengths = body.lengths.ok_or(unmeasured)?;
        if center.iter().any(|v| !v.is_finite())
            || lengths.iter().any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(unmeasured.to_owned());
        }
    }
    for body in bodies {
        let center = body.center.ok_or(unmeasured)?;
        let lengths = body.lengths.ok_or(unmeasured)?;
        if center.iter().any(|v| !v.is_finite())
            || lengths.iter().any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(unmeasured.to_owned());
        }
        for sx in [-0.5, 0.5] {
            for sy in [-0.5, 0.5] {
                for sz in [-0.5, 0.5] {
                    let delta: Vec<f64> = center
                        .iter()
                        .zip(lengths)
                        .zip([sx, sy, sz])
                        .zip(origin)
                        .map(|(((c, length), sign), o)| c + sign * length - o)
                        .collect();
                    for ((axis, lo), hi) in [x, y].iter().zip(low).zip(high) {
                        let projected: f64 = delta.iter().zip(axis).map(|(d, a)| d * a).sum();
                        let margin = crate::tolerances::FACE_POSITION_MM;
                        if !projected.is_finite()
                            || !lo.is_finite()
                            || !hi.is_finite()
                            || projected <= lo
                            || projected >= hi
                            || projected - lo < margin
                            || hi - projected < margin
                        {
                            return Err(OUTSIDE_TOO_SMALL.to_owned());
                        }
                    }
                }
            }
        }
    }
    if let Some(meeting) = bounds.get("meeting") {
        let meeting: [f64; 2] =
            serde_json::from_value(meeting.clone()).map_err(|_| refused.to_owned())?;
        for body in bodies {
            let center = body.center.ok_or(unmeasured)?;
            let lengths = body.lengths.ok_or(unmeasured)?;
            // The box of the body along each sketch axis.
            let inside = [x, y].iter().zip(meeting).all(|(axis, at)| {
                let middle: f64 = center
                    .iter()
                    .zip(origin)
                    .zip(axis)
                    .map(|((c, o), a)| (c - o) * a)
                    .sum();
                let half: f64 = lengths
                    .iter()
                    .zip(axis)
                    .map(|(l, a)| (l * a).abs() / 2.0)
                    .sum();
                (at - middle).abs() <= half + crate::tolerances::FACE_POSITION_MM
            });
            if inside {
                return Err(MEETS_INSIDE.to_owned());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod recorded_shape_tests {
    use super::*;

    #[test]
    fn a_wrong_symmetric_step_keeps_the_center_but_not_the_recorded_shape() {
        let stored = |lengths, faces| StoredBody {
            lengths,
            center: [0.0; 3],
            exact: true,
            volume: None,
            faces,
        };
        let placed = Placed {
            lengths: Some([10.0; 3]),
            center: Some([0.0; 3]),
            size: Some(300.0_f64.sqrt()),
            volume: Some(1000.0),
            faces: Some(6),
        };
        for (body, matches) in [
            (stored(None, None), true),
            (stored(Some([10.0; 3]), Some(6)), true),
            (stored(Some([10.0, 10.0, 14.0]), None), false),
            (stored(None, Some(8)), false),
        ] {
            // The centers alone cannot tell these bodies apart.
            assert!(bodies_match(Some(&[body]), Some(&[placed])));
            assert_eq!(
                recorded_shape_matches(Some(&[body]), Some(&[placed])),
                matches,
                "{body:?}"
            );
        }
        assert!(!recorded_shape_matches(None, Some(&[placed])));
        assert!(!recorded_shape_matches(Some(&[stored(None, None)]), None));
    }
}

#[cfg(test)]
mod outside_containment_tests {
    use super::*;

    #[test]
    fn every_corner_and_every_body_must_be_measured_and_contained() {
        let bounds = serde_json::json!({"origin": [0,0,0], "x": [1,0,0],
            "y": [0,1,0], "low": [-5,-5], "high": [5,5]});
        let body = Placed {
            center: Some([0.0; 3]),
            lengths: Some([2.0; 3]),
            size: None,
            volume: None,
            faces: None,
        };
        assert!(outside_contained(&bounds, None, Some(&[body]), None).is_ok());
        let stored = [StoredBody {
            center: [0.0; 3],
            lengths: Some([3.0; 3]),
            exact: true,
            volume: None,
            faces: None,
        }];
        assert!(outside_bodies_match(&stored, Some(&[body])).is_err());
        let outside = Placed {
            center: Some([4.5, 0.0, 0.0]),
            ..body
        };
        assert_eq!(
            outside_contained(&bounds, None, Some(&[outside]), None),
            Err(OUTSIDE_TOO_SMALL.to_owned())
        );
        assert_eq!(
            outside_contained(&bounds, None, None, None),
            Err("the outside cut has no measured input body".to_owned())
        );
        for (meeting, proof) in [
            ([3.0, 0.0], Ok(())),
            ([0.5, 0.5], Err(MEETS_INSIDE.to_owned())),
        ] {
            let mut closed = bounds.clone();
            closed["meeting"] = serde_json::json!(meeting);
            assert_eq!(outside_contained(&closed, None, Some(&[body]), None), proof);
        }
        // An open profile cut reaches every body unless its targets are stated.
        let mut open = bounds.clone();
        open["open_side"] = serde_json::json!("left");
        assert!(outside_contained(&open, None, Some(&[body]), None).is_ok());
        assert_eq!(
            outside_contained(&open, None, Some(&[body, body]), None),
            Err(OPEN_CUT_TARGET.to_owned())
        );
        let names = ["First".to_owned(), "Second".to_owned()];
        assert!(outside_contained(
            &open,
            Some(&serde_json::json!(names)),
            Some(&[body, body]),
            Some(&names)
        )
        .is_ok());
        let unmeasured = Placed {
            lengths: None,
            ..body
        };
        assert!(outside_contained(&bounds, None, Some(&[body, unmeasured]), None).is_err());
        assert!(outside_contained(
            &bounds,
            Some(&serde_json::json!(["First"])),
            Some(&[body, body]),
            Some(&["First".to_owned(), "Second".to_owned()])
        )
        .is_err());
    }
}

thread_local! {
    static CONSTRUCTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn constructing() -> bool {
    CONSTRUCTING.with(std::cell::Cell::get)
}

pub(crate) fn construction<T>(run: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONSTRUCTING.with(|slot| slot.set(self.0));
        }
    }
    let _restore = Restore(constructing());
    CONSTRUCTING.with(|slot| slot.set(true));
    run()
}
