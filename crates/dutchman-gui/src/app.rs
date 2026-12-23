//! The window: designs in, an output folder, Convert, and what became of each file.

use dutchman_core::module::layer_role_label;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::i18n::HISTORY_MEMORY_SENTENCE;
use dutchman::batch::{Event, Job};
use dutchman::choices::{estimate_text, Choices, Estimate, Preset, HISTORY_MEMORY_NOTE};
use dutchman::present::FileView;
use dutchman::report_policy::MessageFacts;
use dutchman::{json, present, ConvertOptions};
use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Stroke, TextStyle,
    ThemePreference,
};
use serde_json::Value;

use crate::platform;
use crate::report_panel::{self, Step};
use crate::theme::{self, Palette};
use crate::worker::{self, Message, Pick, Run};

pub use dutchman::present::Progress as Status;

/// Finds the installed helper beside the app, in the macOS sibling bundle, or on PATH.
pub fn sync_helper_installed(app: &std::path::Path, search: Option<&std::ffi::OsStr>) -> bool {
    sync_helper_program(app, search).is_some()
}

/// Resolves the same installed program used by the switch and activation.
pub fn sync_helper_program(app: &Path, search: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "dutchman-sync.exe"
    } else {
        "dutchman-sync"
    };
    let mut candidates = Vec::new();
    if let Some(dir) = app.parent() {
        candidates.push(dir.join(name));
        candidates.push(dir.join("../../../Dutchman Sync.app/Contents/MacOS/DutchmanSync"));
    }
    if let Some(paths) = search {
        candidates.extend(std::env::split_paths(paths).map(|dir| dir.join(name)));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// A product name, the same in every language.
const FUSION_NAME: &str = "Fusion";

/// Launches through the helper's single-instance entry point.
fn activate_sync(
    app: &Path,
    search: Option<&std::ffi::OsStr>,
    spawn: impl FnOnce(&Path, &[&str]) -> Result<(), String>,
) -> Result<(), String> {
    let program =
        sync_helper_program(app, search).ok_or("the installed helper could not be found")?;
    spawn(&program, &["--background"])
}

fn launch_sync() -> Result<(), String> {
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    activate_sync(
        &app,
        std::env::var_os("PATH").as_deref(),
        |program, args| {
            let mut command = dutchman_core::background_command(program);
            command
                .args(args)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    )
}

/// The command that opens Dutchman Sync watching `source` and converting into `output`.
fn sync_add_command(program: &Path, source: &Path, output: &Path) -> std::process::Command {
    // visible: Open the app, file, folder or installer requested by the user.
    let mut command = dutchman_launcher::visible_command(program);
    command.args(crate::sync_helper::app::add_arguments(source, output));
    command
}

/// Opens Dutchman Sync with a folder to keep up to date; it shows its window.
fn launch_sync_adding(source: &Path, output: &Path) -> Result<(), String> {
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = sync_helper_program(&app, std::env::var_os("PATH").as_deref())
        .ok_or("the installed helper could not be found")?;
    let mut command = sync_add_command(&program, source, output);
    dutchman_core::activity::launch(&mut command, "open Dutchman Sync").map_err(|e| e.to_string())
}

/// The "Changed since last convert" list of the output folder.
#[derive(Default)]
struct SyncList {
    shared: Option<dutchman::sync_state::State>,
    /// The folder the list is about.
    folder: Option<PathBuf>,
    /// Its designs that have a link record.
    entries: Vec<dutchman::sync::Entry>,
    /// A look at the folder is running.
    checking: bool,
    /// A look is wanted as soon as nothing else is running.
    wanted: bool,
    /// Whether the folder is kept up to date, as the state file says.
    keep: bool,
}

impl SyncList {
    fn observe_shared(&mut self, state: dutchman::sync_state::State) {
        if self.shared.as_ref() != Some(&state) {
            self.shared = Some(state);
            self.wanted = true;
        }
    }
}

/// One file of a run.
pub struct Row {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub status: Status,
    pub progress: Option<dutchman_core::ProgressEvent>,
    /// Its `dutchman.convert/1` report, once it has one.
    pub report: Option<Value>,
    /// The job that converts it; none for an input that could not be planned.
    pub job: Option<Job>,
    /// The file's size once it has finished, for the steps to send it privately.
    pub size: Option<u64>,
}

/// Select by whole-file elapsed time, independently of each part's current clock.
fn running_file_line(rows: &[Row]) -> Option<String> {
    let active: Vec<_> = rows
        .iter()
        .filter(|row| row.status == Status::Converting)
        .collect();
    let row = active
        .iter()
        .enumerate()
        .max_by_key(|(index, row)| {
            (
                row.progress.as_ref().map_or(0, |event| event.elapsed_ms),
                std::cmp::Reverse(*index),
            )
        })?
        .1;
    let opening = dutchman_core::ProgressEvent {
        stage: dutchman_core::Stage::Input,
        elapsed_ms: 0,
        designs_read: 0,
        designs_total: None,
        job: None,
        assembly: None,
        heartbeat: false,
        running: None,
    };
    let name = row
        .input
        .file_name()
        .unwrap_or(row.input.as_os_str())
        .to_string_lossy();
    Some(dutchman_core::progress_words::running_file(
        &name,
        row.progress.as_ref().unwrap_or(&opening),
        active.len() - 1,
    ))
}

/// Whether `path` is a file Dutchman converts by itself: a design in a known format, or a Fusion
/// tool library (written as CamCraft's `.camtools`).
fn is_known_file(path: &Path) -> bool {
    dutchman_core::Format::from_path(path).is_some() || dutchman::tool_library::is_library(path)
}

/// The reader's status line for `path`, whichever kind of file it is.
fn status_line(path: &Path) -> Option<String> {
    dutchman_core::Format::from_path(path)
        .map(|format| format.status_for(path))
        .or_else(|| dutchman::tool_library::status(path))
}

/// The "last shown" Part positions choice, naming the program when every queued design comes from one.
fn last_shown_label(inputs: &[PathBuf]) -> String {
    let mut families = inputs
        .iter()
        .map(|input| dutchman_core::Format::from_path(input).map(|format| format.family()));
    if let Some(Some(first @ ("Fusion" | "Inventor" | "SolidWorks" | "FreeCAD"))) = families.next()
    {
        if families.all(|family| family == Some(first)) {
            return format!("As {first} last showed them");
        }
    }
    "As last shown in the original program".to_owned()
}

impl Row {
    fn view(&self) -> FileView {
        let mut view = FileView::new(
            &self.input,
            self.output.as_deref(),
            self.status,
            self.report.as_ref(),
        );
        if view.capability.is_none() {
            view.capability = status_line(&self.input);
        }
        view
    }
}

/// The selected attachment, measured once when it is chosen for private sharing.
#[derive(Clone)]
struct PrivateAttachment {
    path: PathBuf,
    size: Option<u64>,
    bundle: bool,
}

/// Dutchman Convert's window.
pub struct App {
    activity_open: bool,
    sent_report_bundle: Option<tempfile::TempDir>,
    design_inbox: Option<std::sync::mpsc::Receiver<PathBuf>>,
    sent_design: Option<crate::send_to_app::Design>,
    onshape_locale: crate::i18n::Locale,
    onshape_note: Option<String>,
    board_mask_capability: Option<bool>,
    layer_dialog: bool,
    /// Where the Layers… button was drawn, to open the table beside the form.
    layer_button: Option<egui::Rect>,
    layer_list: Option<Result<serde_json::Value, String>>,
    layer_file: Option<PathBuf>,
    layer_query: Option<std::sync::mpsc::Receiver<Result<serde_json::Value, String>>>,

    consent: crate::report_consent::Consent,
    /// The row whose file the DM step sends privately, and the saved bundle to send instead of
    /// the original, once "Send the whole file privately" was chosen in the review.
    private_send: Option<(usize, PrivateAttachment)>,
    batch_confirm: bool,
    batch_private_results: crate::report_consent::Batch,
    /// The row the "Is there a problem?" panel is about, once chosen; else the first that needs
    /// attention.
    report_row: Option<usize>,
    /// The step last taken in that panel and what it says on its card.
    report_done: Option<(Step, &'static str)>,
    /// The language of the "Is there a problem?" panel's own text.
    report_locale: crate::i18n::Locale,
    /// Bring the panel into view on the next frame.
    reveal_report: bool,
    /// Whether the page's own report heading was on screen last frame; the narrow pinned bar
    /// then shows only its button, so the question isn't shown twice.
    report_heading_visible: bool,
    /// Bring the AI prompt into view on the next frame.
    reveal_ai: bool,
    pub updater: crate::update::Updater,
    diagnosis: Option<crate::diagnose::Wizard>,
    inputs: Vec<PathBuf>,
    share_link: String,
    pending_links: Vec<String>,
    downloading: bool,
    downloads: Vec<dutchman::share_links::Downloaded>,
    /// Owned on the window thread so closing the app removes active partial downloads.
    download_root: Option<tempfile::TempDir>,
    doctor: Option<crate::doctor::Page>,
    onshape: crate::onshape::Panel,
    fusion_export: crate::fusion_export::Panel,
    intake: crate::paste::Inbox,
    output_picker: Box<dyn Fn(Sender<Message>, egui::Context)>,
    files_picker: Box<dyn Fn(Sender<Message>, egui::Context)>,
    clipboard: Box<dyn Fn() -> (Vec<PathBuf>, String)>,
    project_summary: String,
    has_inventor: bool,
    custom: bool,
    estimate_key: Option<EstimateKey>,
    size_inputs: Option<Vec<PathBuf>>,
    sizes: Vec<(PathBuf, Option<dutchman::choices::Sizes>)>,
    estimate_generation: u64,
    estimates: Vec<(PathBuf, Option<Estimate>)>,
    available: Option<u64>,
    pending: Option<PendingRun>,
    out_dir: Option<PathBuf>,
    batch_report_key: Option<(PathBuf, usize, bool)>,
    batch_report_ready: bool,
    batch_report_finished: bool,
    batch_report_saved: Option<PathBuf>,
    /// Reopen output settings after a result has collapsed them.
    output_expanded: bool,
    options: ConvertOptions,
    diagnostic_path: Option<PathBuf>,
    diagnostic_stopped: bool,
    diagnostic_automatic: bool,
    row_logs: std::collections::BTreeMap<usize, PathBuf>,
    /// The AI prompts shown on result cards, by row.
    ai_prompts: std::collections::BTreeMap<usize, AiPrompt>,
    /// Where run logs go instead of the platform's diagnostics folder (tests only).
    diagnostics_folder: Option<PathBuf>,
    unfinished_diagnostic: Option<PathBuf>,
    /// The log of the unfinished run last dismissed, so its notice does not come back.
    dismissed_unfinished: Option<PathBuf>,
    rows: Vec<Row>,
    /// Rows before the run's first job: inputs that could not be planned.
    offset: usize,
    run: Option<Run>,
    messages: Receiver<Message>,
    sender: Sender<Message>,
    /// A one-line notice, such as an app that could not be opened.
    notice: Option<String>,
    /// A neutral one-line note, such as files dropped during a conversion; cleared on Convert.
    note: Option<String>,
    has_app: bool,
    /// The SolidCraft CLI that checks histories when nothing else is chosen, if one is found.
    checker: Result<PathBuf, dutchman_solidcraft::NoCli>,
    solidcraft_open: bool,
    /// What this session wrote at each output path: its size and modified time then. A design is
    /// converted again over its own file only while the file is still exactly that.
    written: std::collections::BTreeMap<PathBuf, (u64, std::time::SystemTime)>,
    /// The files already in the output folder that Dutchman did not make from the files being
    /// converted, while the window asks whether to replace them.
    replace_confirm: Option<Vec<dutchman::batch::Collision>>,
    collision_rows: Vec<usize>,
    collision_retries: Vec<(Job, usize)>,
    /// The answer to that question for the run about to start.
    replace_choice: Option<Vec<dutchman::batch::Collision>>,
    /// The language of that window's own text; each file's reason stays English for now.
    replace_locale: crate::i18n::Locale,
    /// Keep an explicit UI preview independent of the installed CLI.
    solidcraft_preview: bool,
    /// Where the `solidcraft-cli` in use lives and where the search looked.
    search_note: String,
    /// Where the header ends, so its windows open below its controls.
    header_bottom: f32,
    /// Why the file last chosen as the `solidcraft-cli` cannot be used.
    solidcraft_cli_error: Option<String>,
    found_version: Option<String>,
    detected_version: dutchman_solidcraft::SolidCraftVersion,
    automatic_target: bool,
    /// What to scroll into view on the next frame, so the results are seen without looking
    /// for them.
    reveal: Option<Reveal>,
    /// Where a failed file can be sent privately.
    report_policy: crate::report_policy::Refresher,
    /// The salt of the results shown: their diagnostic log and anonymous reports share it,
    /// so every report of a file gives it the one id.
    salt: Option<dutchman::anon::Salt>,
    /// Shows a file in the system's file manager.
    file_manager: fn(&Path) -> Result<(), String>,
    /// Frames left to size and center the window once the monitor is known; none once done or
    /// when a saved window was restored.
    fit_frames: Option<u8>,
    /// Whether the main screen's page needed to scroll in the last frame.
    page_scrolls: bool,
    left_scroll_clip: egui::Rect,
    sync: SyncList,
    /// Whether the "Keep this folder up to date" switch is shown.
    keep_switch: bool,
    sync_launch: fn() -> Result<(), String>,
    /// Opens Dutchman Sync with a source folder and an output folder to keep up to date.
    sync_add: fn(&Path, &Path) -> Result<(), String>,
    /// The state file that switch writes.
    sync_state_path: Option<PathBuf>,
}

#[derive(PartialEq)]
struct EstimateKey {
    inputs: Vec<PathBuf>,
    choices: Choices,
    check: bool,
    no_memory_check: bool,
    to: dutchman::OutputFormat,
    threads: usize,
    available: Option<u64>,
}

struct PendingRun {
    options: ConvertOptions,
    kind: RunKind,
}

/// The size and modified time of the file at `path`.
fn file_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

enum RunKind {
    Batch {
        inputs: Vec<PathBuf>,
        out_dir: PathBuf,
    },
    Retry {
        job: Box<Job>,
        index: usize,
    },
}

const SETTINGS_KEY: &str = "settings";

/// The website's donate page, opened by the header's Donate button.
const DONATE_URL: &str = "https://dutchmancad.xyz/donate/";
/// The page of the guide that explains Dutchman Sync, opened by "About Dutchman Sync" beside the keep-up-to-date switch.
pub const SYNC_GUIDE_URL: &str =
    "https://github.com/dutchman-cad/dutchman/blob/main/docs/keep-up-to-date.md";
/// Shown when only links are dropped while a conversion runs: they start on their own after it.
const LINK_DROPPED_WHILE_RUNNING: &str = "The link starts when this conversion finishes.";

/// The note for files dropped while a conversion runs: they joined the list.
fn dropped_while_running(dropped: &[PathBuf]) -> String {
    let what = match dropped {
        [one] => one.file_name().map_or_else(
            || one.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        ),
        many => format!("{} files", many.len()),
    };
    format!("Added {what}. Press Convert when this conversion finishes.")
}

/// Whether a dropped path can be converted: a file in a known format, a link shortcut or a
/// project archive, or a folder that holds at least one design. A path that cannot be looked
/// at is kept, as it always was, so the run reports it.
fn drop_is_supported(path: &Path) -> bool {
    if dutchman::share_links::is_url(&path.to_string_lossy()) || worker::is_link_file(path) {
        return true;
    }
    if path.is_dir() {
        let plan = dutchman::batch::plan(&[path.to_path_buf()], Path::new("."));
        return !plan.jobs.is_empty() || !plan.problems.is_empty();
    }
    if path.is_file() {
        return dutchman_core::Format::from_path(path).is_some()
            || dutchman::tool_library::is_library(path)
            || dutchman::batch::extension_of(path) == "zip";
    }
    true
}

/// The line for dropped files and folders that were left out of the list.
fn unsupported_drop_notice(skipped: &[PathBuf]) -> String {
    let name = |path: &Path| {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    match skipped {
        [one] if one.is_dir() => {
            format!(
                "{} has no supported designs, so it was not added.",
                name(one)
            )
        }
        [one] => format!(
            "{} is not a supported design, so it was not added.",
            name(one)
        ),
        [first, rest @ ..] => format!(
            "{} and {} more are not supported designs, so they were not added.",
            name(first),
            rest.len()
        ),
        [] => String::new(),
    }
}

fn preset_label(preset: Preset) -> &'static str {
    match preset {
        Preset::Fast => crate::i18n::current_text(crate::i18n::Text::Fast),
        Preset::Standard => crate::i18n::current_text(crate::i18n::Text::Standard),
        Preset::Full => crate::i18n::current_text(crate::i18n::Text::Full),
    }
}

/// Selecting a preset clears the narrowing switches from the previous selection.
fn select_preset(options: &mut ConvertOptions, preset: Preset) {
    options.preset = preset;
    options.import_only = false;
    options.no_sketches = false;
    options.no_joints = false;
}

/// What the options say about standing a design up.
fn orientation_of(options: &ConvertOptions) -> dutchman_core::Orientation {
    match options.stand_up_choice() {
        Some(true) => dutchman_core::Orientation::StandUp,
        Some(false) => dutchman_core::Orientation::KeepAxes,
        None => dutchman_core::Orientation::Auto,
    }
}

fn set_orientation(options: &mut ConvertOptions, orientation: dutchman_core::Orientation) {
    options.stand_up = orientation == dutchman_core::Orientation::StandUp;
    options.no_stand_up = orientation == dutchman_core::Orientation::KeepAxes;
}

fn orientation_label(orientation: dutchman_core::Orientation) -> &'static str {
    match orientation {
        dutchman_core::Orientation::Auto => "Automatic",
        dutchman_core::Orientation::StandUp => {
            crate::i18n::current_text(crate::i18n::Text::StandUpYUpToZUp)
        }
        dutchman_core::Orientation::KeepAxes => {
            crate::i18n::current_text(crate::i18n::Text::KeepTheFileSAxes)
        }
    }
}

fn orientation_help(orientation: dutchman_core::Orientation) -> &'static str {
    match orientation {
        dutchman_core::Orientation::Auto => {
            crate::i18n::current_text(crate::i18n::Text::StandsADesignUpWhenItsSource)
        }
        dutchman_core::Orientation::StandUp => {
            crate::i18n::current_text(crate::i18n::Text::AlwaysRotatesSoYBecomesZ)
        }
        dutchman_core::Orientation::KeepAxes => {
            crate::i18n::current_text(crate::i18n::Text::NeverRotatesEvenForADesignThat)
        }
    }
}

fn set_choices(options: &mut ConvertOptions, history: bool, sketches: bool, joints: bool) {
    options.import_only = !history;
    options.no_sketches = !sketches;
    options.no_joints = !joints;
}

/// Older settings only held import_only; keep its meaning under Standard.
fn restore_choices(options: &mut ConvertOptions, settings: &Value) -> bool {
    options.models_dir = settings
        .get("models_dir")
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let preset = match settings.get("preset").and_then(Value::as_str) {
        Some("fast") => Preset::Fast,
        Some("full") => Preset::Full,
        _ => Preset::Standard,
    };
    select_preset(options, preset);
    // Every run keeps its log; an older saved "save_diagnostics" choice is ignored.
    options.diagnostics_default = true;
    options.import_only = settings
        .get("import_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    options.no_sketches = settings
        .get("no_sketches")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    options.no_verify = settings
        .get("no_verify")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    options.part_positions = settings
        .get("part_positions")
        .and_then(Value::as_str)
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            if settings.get("stored_placements").and_then(Value::as_bool) == Some(true) {
                dutchman_core::PartPositions::FirstPlaced
            } else {
                dutchman_core::PartPositions::Smart
            }
        });
    options.board_mask = settings
        .get("board_mask")
        .and_then(Value::as_str)
        .and_then(|v| v.parse().ok())
        .unwrap_or_default();
    options.board_bodies_explicit = settings
        .get("board_bodies")
        .and_then(Value::as_str)
        .is_some_and(|s| matches!(s, "file" | "standard" | "none"));
    options.board_bodies = settings
        .get("board_bodies")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .unwrap_or_default();
    options.copper = settings
        .get("copper")
        .and_then(Value::as_str)
        .and_then(|value| value.parse().ok())
        .unwrap_or_default();
    options.stored_placements = false;
    options.no_joints = settings
        .get("no_joints")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    set_orientation(
        options,
        settings
            .get("up_axis")
            .and_then(Value::as_str)
            .and_then(dutchman_core::Orientation::from_name)
            .unwrap_or_default(),
    );
    settings
        .get("custom")
        .and_then(Value::as_bool)
        .unwrap_or(options.import_only || options.no_sketches || options.no_joints)
}

/// Where the settings keep the `solidcraft-cli` a person chose.
const SOLIDCRAFT_CLI_KEY: &str = "solidcraft_cli";

/// How to find the CLI: the one a person chose, else the automatic search.
fn checking_with(chosen: Option<&PathBuf>) -> dutchman_solidcraft::Verification {
    chosen.map_or(dutchman_solidcraft::Verification::Auto, |cli| {
        dutchman_solidcraft::Verification::With(cli.clone())
    })
}

/// The release `checking` finds, and the target it means, capped at the newest known.
fn found_solidcraft(
    checking: &dutchman_solidcraft::Verification,
) -> (Option<String>, dutchman_solidcraft::SolidCraftVersion) {
    let found = dutchman_solidcraft::solidcraft_version(checking)
        .and_then(|line| dutchman::json::solidcraft_release(&line));
    let detected = found
        .as_deref()
        .and_then(|version| {
            version
                .parse::<dutchman_solidcraft::SolidCraftVersion>()
                .ok()
        })
        .unwrap_or_default()
        .min(Default::default());
    (found, detected)
}

/// The synthetic path UI previews show for a found CLI.
const PREVIEW_SOLIDCRAFT_CLI: &str = "/opt/solidcraft/bin/solidcraft-cli";

/// Where the `solidcraft-cli` in use lives and, when it helps, where the search looked, in plain
/// words; empty when SolidCraft checks are off.
fn search_note(checking: &dutchman_solidcraft::Verification, found: Option<&str>) -> String {
    if *checking == dutchman_solidcraft::Verification::Off {
        return String::new();
    }
    places_note(&dutchman_solidcraft::search_report(checking, true), found)
}

/// The "Using" and "Looked in" text for a search report. `found` is the version of the CLI in
/// use. The list of places is kept when nothing was found or the version is outside the
/// supported range, and marks the place the CLI came from with its version.
fn places_note(report: &Value, found: Option<&str>) -> String {
    use crate::i18n::{self, Text};
    let locale = i18n::current_locale();
    let outside = found.is_some_and(|version| {
        matches!(
            dutchman::json::solidcraft_values(None, Some(version.to_owned()))
                .get("status")
                .and_then(Value::as_str),
            Some("too_old" | "newer")
        )
    });
    let using = found
        .and(report["cli"].as_str())
        .map(|cli| {
            let place = report["places"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|place| place["outcome"].as_str() == Some("found"))
                .and_then(|place| place["place"].as_str())
                .map_or_else(
                    || i18n::text(locale, Text::SolidCraftChosen).to_owned(),
                    str::to_owned,
                );
            // A Flatpak copy runs through a launcher Dutchman keeps in its cache: name the app it
            // runs, not the launcher's path.
            let shown = dutchman_solidcraft::flatpak_app_of(std::path::Path::new(cli))
                .map_or_else(|| cli.to_owned(), |id| format!("flatpak run {id}"));
            i18n::format(
                locale,
                Text::SolidCraftUsing,
                &[("path", &shown), ("place", &place)],
            )
        })
        .unwrap_or_default();
    let show_places = found.is_none() || outside;
    let places = if show_places {
        report["places"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|place| {
                let outcome = match (place["outcome"].as_str(), found) {
                    (Some("unset"), _) => i18n::text(locale, Text::SolidCraftUnset).to_owned(),
                    (Some("set_but_missing"), _) => {
                        i18n::text(locale, Text::SolidCraftMissingFile).to_owned()
                    }
                    (Some("not_found"), _) => {
                        i18n::text(locale, Text::SolidCraftNotFound).to_owned()
                    }
                    (_, Some(version)) => i18n::format(
                        locale,
                        Text::SolidCraftFoundVersion,
                        &[("version", version)],
                    ),
                    _ => i18n::text(locale, Text::SolidCraftFound).to_owned(),
                };
                format!(
                    "• {}: {outcome}",
                    place["place"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };
    let help = i18n::text(locale, Text::SolidCraftHelp);
    let mut lines = Vec::new();
    if !using.is_empty() {
        lines.push(using);
    }
    if show_places {
        if !places.is_empty() {
            lines.push(i18n::text(locale, Text::SolidCraftPlaces).to_owned());
            lines.push(places);
        }
        lines.push(help.to_owned());
    }
    lines.join("\n")
}

fn saved_choices(options: &ConvertOptions, custom: bool) -> Value {
    let mut saved = serde_json::json!({
        "preset": options.preset.name(), "custom": custom,
        "import_only": options.import_only,
        "no_sketches": options.no_sketches, "no_joints": options.no_joints,
        "no_verify": options.no_verify,
        "part_positions": options.effective_part_positions().name(),
        "copper": options.copper.name(),
        "board_bodies": options.board_bodies.name(),
        "board_mask": options.board_mask.name(),
        "models_dir": options.models_dir.as_deref().and_then(Path::to_str),
        "up_axis": orientation_of(options).name(),
    });
    if !options.board_bodies_explicit {
        if let Some(object) = saved.as_object_mut() {
            object.remove("board_bodies");
        }
    }
    saved
}

/// What a large estimate means, on hover.
const LARGE_ESTIMATE: &str = "A large conversion: it can take a while and use much of this \
     computer's memory. If it seems stuck, tell us in \"Is there a problem? Is something missing?\"";

/// An estimate shown in the warning color: five minutes or more, or more than half the free
/// memory (or 8 GB when the free memory is not known).
fn large_estimate(estimate: &Estimate, available: Option<u64>) -> bool {
    let memory = available
        .filter(|bytes| *bytes > 0)
        .map_or(8_000_000_000, |bytes| bytes / 2);
    estimate.seconds >= 300 || estimate.peak_bytes > memory
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000_000.0
}

/// How many frames to wait for the monitor's size before leaving the window as it opened.
const FIT_FRAMES: u8 = 30;

/// The most of the Designs list shown before it scrolls, in a wide window.
const INPUT_LIST_HEIGHT: f32 = 140.0;

/// What to scroll into view.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reveal {
    /// The results' heading, as a run starts.
    Results,
    /// The first file that needs attention, as a run ends.
    FirstIssue,
}

impl App {
    pub fn set_design_inbox(&mut self, inbox: std::sync::mpsc::Receiver<PathBuf>) {
        self.design_inbox = Some(inbox);
    }

    pub fn open_sent_design(&mut self, path: PathBuf) {
        self.sent_design = Some(crate::send_to_app::Design::open(path));
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        if let Some(path) = dutchman::sync_state::path() {
            if let Some(folder) = path.parent() {
                dutchman_core::activity::set_default(folder.join("activity.log"));
            }
        }
        cc.egui_ctx.request_repaint();
        cc.egui_ctx
            .request_repaint_after(std::time::Duration::from_millis(100));
        theme::install(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let (sender, messages) = channel();
        let diagnostics_folder = test_diagnostics_folder();
        let stored = cc
            .storage
            .and_then(|storage| storage.get_string(SETTINGS_KEY))
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let dismissed_unfinished = stored
            .as_ref()
            .and_then(|settings| settings.get(DISMISSED_UNFINISHED_KEY))
            .and_then(Value::as_str)
            .map(PathBuf::from);
        // A chosen CLI that has since moved falls back to the automatic search.
        let chosen_cli = stored
            .as_ref()
            .and_then(|settings| settings.get(SOLIDCRAFT_CLI_KEY))
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|cli| cli.is_file());
        // A remembered file that no longer answers as a SolidCraft CLI (an uninstalled or
        // replaced copy) must not hide the one the automatic search finds.
        let chosen_cli = chosen_cli.filter(|cli| {
            dutchman_solidcraft::solidcraft_version(&checking_with(Some(cli))).is_some()
        });
        let checking_with = checking_with(chosen_cli.as_ref());
        let (found_version, detected_version) = found_solidcraft(&checking_with);
        let search_note = search_note(&checking_with, found_version.as_deref());
        let mut options = ConvertOptions {
            solidcraft: chosen_cli,
            solidcraft_version: Some(detected_version),
            ..ConvertOptions::default()
        };
        let custom = stored
            .as_ref()
            .is_some_and(|settings| restore_choices(&mut options, settings));
        App {
            updater: crate::update::Updater::new_with_policy(
                stored.as_ref().and_then(|v| v.get("update")),
                stored.as_ref().and_then(|v| v.get("report_policy")),
            ),
            activity_open: false,
            sent_report_bundle: None,
            design_inbox: None,
            sent_design: None,
            onshape_locale: crate::i18n::current_locale(),
            onshape_note: None,
            board_mask_capability: None,
            layer_dialog: false,
            layer_button: None,
            layer_list: None,
            layer_file: None,
            layer_query: None,

            inputs: Vec::new(),
            share_link: String::new(),
            pending_links: Vec::new(),
            downloading: false,
            downloads: Vec::new(),
            download_root: None,
            doctor: None,
            onshape: crate::onshape::Panel::new(&cc.egui_ctx).restore_settings(stored.as_ref()),
            fusion_export: crate::fusion_export::Panel::new(),
            intake: crate::paste::Inbox::new(),
            output_picker: Box::new(|sender, ctx| worker::pick(Pick::Output, sender, ctx)),
            files_picker: Box::new(|sender, ctx| worker::pick(Pick::Files, sender, ctx)),
            clipboard: Box::new(crate::paste::clipboard),
            project_summary: String::new(),
            has_inventor: false,
            custom,
            estimate_key: None,
            size_inputs: None,
            sizes: Vec::new(),
            estimate_generation: 0,
            estimates: Vec::new(),
            available: None,
            pending: None,
            out_dir: None,
            batch_report_key: None,
            batch_report_ready: false,
            batch_report_finished: false,
            batch_report_saved: None,
            output_expanded: false,
            options,
            diagnosis: None,
            diagnostic_path: None,
            diagnostic_stopped: false,
            diagnostic_automatic: false,
            row_logs: Default::default(),
            ai_prompts: Default::default(),
            diagnostics_folder: diagnostics_folder.clone(),
            unfinished_diagnostic: undismissed(
                unfinished_diagnostic(diagnostics_folder.as_deref()),
                dismissed_unfinished.as_deref(),
            ),
            dismissed_unfinished,
            rows: Vec::new(),
            offset: 0,
            run: None,
            messages,
            sender,
            notice: None,
            note: None,
            has_app: platform::has_solidcraft_app(),
            checker: dutchman_solidcraft::usable_cli(&checking_with),
            solidcraft_open: false,
            written: std::collections::BTreeMap::new(),
            replace_confirm: None,
            collision_rows: Vec::new(),
            collision_retries: Vec::new(),
            replace_choice: None,
            replace_locale: crate::i18n::Locale::default(),
            solidcraft_preview: false,
            search_note,
            header_bottom: 72.0,
            solidcraft_cli_error: None,
            found_version,
            detected_version,
            automatic_target: true,
            reveal: None,
            report_policy: crate::report_policy::Refresher::new(
                stored.as_ref().and_then(|v| v.get("report_policy")),
            ),
            private_send: None,
            batch_confirm: false,
            batch_private_results: Default::default(),
            report_row: None,
            report_done: None,
            report_locale: crate::i18n::current_locale(),
            reveal_report: false,
            report_heading_visible: false,
            reveal_ai: false,
            consent: crate::report_consent::Consent {
                ids: stored
                    .as_ref()
                    .and_then(|v| v.get("report_ids"))
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default(),
                card: None,
                #[cfg(feature = "test-support")]
                test_transport: None,
            },
            salt: None,
            file_manager: platform::reveal,
            fit_frames: cc
                .storage
                .is_some_and(|storage| storage.get_string("window").is_none())
                .then_some(FIT_FRAMES),
            page_scrolls: false,
            left_scroll_clip: egui::Rect::NOTHING,
            sync: SyncList::default(),
            keep_switch: std::env::current_exe().ok().is_some_and(|app| {
                sync_helper_installed(&app, std::env::var_os("PATH").as_deref())
            }),
            sync_state_path: {
                #[cfg(any(test, feature = "test-support"))]
                {
                    None
                }
                #[cfg(not(any(test, feature = "test-support")))]
                {
                    dutchman::sync_state::default_path().ok()
                }
            },
            sync_launch: launch_sync,
            sync_add: launch_sync_adding,
        }
    }

    /// Visible bounds of the desktop choices column, for layout checks.
    pub fn left_scroll_clip_for_test(&self) -> egui::Rect {
        self.left_scroll_clip
    }

    /// Current folder switch value, for headless UI checks.
    pub fn keep_up_to_date(&self) -> bool {
        self.sync.keep
    }

    /// Hides the switch for an installation without the helper.
    pub fn hide_keep_switch_for_test(&mut self) {
        self.keep_switch = false;
    }

    /// Keeps UI tests independent of shared settings saved by other windows.
    #[doc(hidden)]
    pub fn ignore_shared_settings_for_test(&mut self) {
        self.sync_state_path = None;
    }

    /// Shows the "Keep this folder up to date" switch, writing to `state_file`.
    #[cfg(feature = "test-support")]
    pub fn show_keep_switch_for_test(&mut self, state_file: PathBuf) {
        self.keep_switch = true;
        self.sync_launch = || Ok(());
        self.sync_state_path = Some(state_file);
        self.sync.folder = None;
    }

    /// Offers Dutchman Sync after a conversion as if it were installed, and replaces what opens it
    /// with `add`, so a test sees which folders it would be given.
    #[cfg(feature = "test-support")]
    pub fn offer_sync_for_test(&mut self, add: fn(&Path, &Path) -> Result<(), String>) {
        self.keep_switch = true;
        self.sync_add = add;
    }

    /// Replaces the system's file manager, so a test sees what would be shown.
    pub fn set_file_manager(&mut self, reveal: fn(&Path) -> Result<(), String>) {
        self.file_manager = reveal;
    }

    /// Writes the diagnostic log of the next runs to `path`.
    pub fn set_diagnostic_log(&mut self, path: PathBuf) {
        self.options.diagnostics = Some(path);
    }

    /// Supplies a result row's size without a file of that size, for UI previews.
    pub fn preview_size(&mut self, index: usize, size: u64) {
        if let Some(row) = self.rows.get_mut(index) {
            row.size = Some(size);
        }
    }

    /// Supplies an installed release without requiring SolidCraft for UI previews.
    /// Opening the status panel keeps this preview until a real CLI is chosen or searched for.
    pub fn preview_solidcraft(&mut self, found: Option<&str>) {
        self.solidcraft_preview = true;
        self.found_version = found.map(str::to_owned);
        self.search_note = found.map_or_else(String::new, |version| {
            places_note(
                &serde_json::json!({"outcome": "found", "cli": PREVIEW_SOLIDCRAFT_CLI, "places": [
                    {"place": "SOLIDCRAFT_CLI", "outcome": "unset"},
                    {"place": "PATH", "outcome": "found", "path": PREVIEW_SOLIDCRAFT_CLI},
                    {"place": "beside Dutchman", "outcome": "not_found"},
                    {"place": "Flatpak", "outcome": "not_found"},
                ]}),
                Some(version),
            )
        });
        self.detected_version = found.and_then(|v| v.parse().ok()).unwrap_or_default();
        self.detected_version = self.detected_version.min(Default::default());
        self.options.solidcraft_version = Some(self.detected_version);
        self.automatic_target = true;
    }

    /// Supplies a search that found nothing, with these `(place, outcome)` pairs (outcomes as in
    /// the search report), for UI previews.
    #[cfg(feature = "test-support")]
    pub fn preview_search_for_test(&mut self, places: &[(&str, &str)]) {
        let places: Vec<Value> = places
            .iter()
            .map(|(place, outcome)| serde_json::json!({"place": place, "outcome": outcome}))
            .collect();
        self.checker = Err(dutchman_solidcraft::NoCli::NotFound("Not found".into()));
        self.found_version = None;
        self.search_note = places_note(&serde_json::json!({"places": places}), None);
    }

    /// Shows the notice for a run that didn't finish, with its log at `path`, for UI previews.
    pub fn preview_unfinished_run(&mut self, path: PathBuf) {
        self.unfinished_diagnostic = Some(path);
    }

    /// Supplies a SolidCraft app without its CLI, whatever this machine has, for UI previews.
    pub fn preview_solidcraft_app(&mut self, found: bool) {
        self.has_app = found;
    }

    /// Checks histories with the `solidcraft-cli` a person chose, or searches for one again.
    /// A target left on Automatic follows the release this finds.
    pub fn set_solidcraft_cli(&mut self, cli: Option<PathBuf>) {
        self.solidcraft_preview = false;
        let automatic = self.automatic_target;
        let checking = checking_with(cli.as_ref());
        self.options.solidcraft = cli;
        self.checker = dutchman_solidcraft::usable_cli(&checking);
        (self.found_version, self.detected_version) = found_solidcraft(&checking);
        if automatic {
            self.options.solidcraft_version = Some(self.detected_version);
        }
        self.solidcraft_cli_error = None;
        self.search_note = search_note(&checking, self.found_version.as_deref());
    }

    /// Takes the file a person chose as the `solidcraft-cli`, or says why it cannot be used.
    pub fn choose_solidcraft_cli(&mut self, chosen: &Path) {
        match dutchman_solidcraft::chosen_cli(chosen) {
            Ok(cli) => self.set_solidcraft_cli(Some(cli)),
            Err(why) => self.solidcraft_cli_error = Some(why),
        }
    }

    /// Adds design files and folders to convert, each once.
    pub fn add_inputs(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if dutchman::share_links::is_url(&path.to_string_lossy()) || worker::is_link_file(&path)
            {
                self.queue_links(&path.to_string_lossy());
                continue;
            }
            if self.out_dir.is_none() {
                self.out_dir = Some(dutchman::batch::default_output(&path));
            }
            if !self.inputs.contains(&path) {
                self.inputs.push(path);
            }
        }
    }

    /// Shows the Export from Fusion window in a given state, for tests and screenshots.
    #[doc(hidden)]
    pub fn preview_fusion(
        &mut self,
        offered: bool,
        presence: crate::fusion_export::agent::Presence,
        installed: Option<&str>,
        app: bool,
        step: crate::fusion_export::installer::Install,
    ) {
        self.fusion_export
            .preview_install(offered, presence, installed, app, step);
    }

    /// Opens Settings with the export add-in rows in fixed states (UI tests and screenshots only).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn preview_addins(
        &mut self,
        states: Vec<(dutchman::addins::Program, dutchman::addins::State)>,
        running: Option<dutchman::addins::Program>,
        outcomes: Vec<(dutchman::addins::Program, crate::addins_panel::Outcome)>,
    ) {
        self.updater.addins = crate::addins_panel::Panel::preview(states, running, outcomes);
        self.updater.combined.locale = crate::i18n::current_locale();
        self.updater.open_settings_for_test();
    }

    /// Opens Settings with the Community modules section open on invented modules in a fixed
    /// state (UI tests and screenshots only). Nothing is read, fetched, or installed.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn preview_modules(&mut self, scene: crate::modules_panel::Scene) {
        self.updater.modules = crate::modules_panel::Panel::preview(scene);
        self.updater.combined.locale = crate::i18n::current_locale();
        self.updater.open_settings_for_test();
    }

    /// Opens the Onshape panel without keys on `link`, with CAD Lifeboat's files under `cad` (UI
    /// tests and screenshots only).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn preview_onshape_lifeboat(&mut self, link: &str, cad: PathBuf) {
        self.onshape.preview_lifeboat(link, cad);
    }

    /// Replaces the function that starts CAD Lifeboat (UI tests only).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn set_onshape_lifeboat_starter(&mut self, starter: fn() -> std::io::Result<()>) {
        self.onshape.set_lifeboat_starter(starter);
    }

    /// Supplies a saved account for UI previews without contacting Onshape.
    #[doc(hidden)]
    pub fn preview_onshape(&mut self, user: Option<&str>) {
        self.onshape.preview(user);
    }

    /// Holds synthetic Onshape pacing or batch approval state without fetching (UI screenshots).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn preview_onshape_pacing_for_test(&mut self, batch: bool) {
        let locale = crate::i18n::current_locale();
        self.sync_state_path = None;
        self.preview_onshape(Some("Synthetic designer"));
        self.onshape_locale = locale;
        self.onshape.locale = locale;
        self.onshape.min_interval = 2.5;
        self.onshape.link.clear();
        self.onshape.open = !batch;
        if batch {
            self.intake.active = true; // Hold the queue; never fetch synthetic links.
            self.intake.min_interval = 2.5;
            self.intake
                .queue
                .push_back(crate::paste::Source::Onshape("Synthetic plate".into()));
            self.intake.approval = Some(crate::paste::Approval {
                link: "Synthetic bracket".into(),
                estimate: Some(24),
                resume: false,
            });
        }
    }

    /// Shows Enterprise link and API key states without using saved credentials.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn preview_onshape_enterprise(&mut self, link: Option<&str>, company: &str) {
        self.onshape.preview_enterprise(link, company);
    }

    /// Points "Export from Fusion" at a test home and offers it on any system (UI tests and
    /// screenshots only).
    #[doc(hidden)]
    pub fn preview_fusion_export(&mut self, env: crate::fusion_export::Env) {
        self.fusion_export.preview(env);
    }

    /// Offers "Export from Fusion…" on any system (UI tests only).
    #[doc(hidden)]
    pub fn offer_everywhere_for_tests(&mut self) {
        self.fusion_export.offer();
    }

    /// The designs and folders added to convert, for UI tests.
    #[doc(hidden)]
    pub fn inputs_for_test(&self) -> &[PathBuf] {
        &self.inputs
    }

    /// Where the "Export from Fusion" window is, for UI tests.
    #[doc(hidden)]
    pub fn fusion_export_stage(&self) -> crate::fusion_export::Stage {
        self.fusion_export.stage()
    }

    /// Converts the folder an export from Fusion wrote, like a folder dropped on the window:
    /// it becomes an input and the conversion starts unless one is already running. The
    /// manifest reader will replace the body of this function.
    pub fn convert_export_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        self.options.telemetry_fusion_inputs.push(dir.clone());
        self.add_inputs([dir]);
        if self.running() {
            self.notice = Some(
                "The folder exported from Fusion is queued. Press Convert when the current conversion ends."
                    .into(),
            );
        } else {
            self.start(ctx);
        }
    }

    /// Completes a connection save for headless UI tests without storing real keys.
    #[doc(hidden)]
    pub fn preview_onshape_saved(&mut self, user: &str) {
        self.onshape.preview_saved(user);
    }

    /// Replaces download transport and Onshape fetching for headless UI tests.
    #[doc(hidden)]
    pub fn set_link_transport_for_test(
        &mut self,
        transport: std::sync::Arc<dyn crate::paste::Transport>,
        fetch: crate::paste::Fetch,
    ) {
        self.intake.transport = transport;
        self.intake.fetch = fetch;
        self.intake.continue_fetch = fetch;
        // No estimate, so no question: the fetch runs as before.
        self.intake.estimate = |_, _, _| Ok(0);
    }

    /// Replaces the call estimate for headless UI tests.
    #[doc(hidden)]
    pub fn set_estimate_for_test(
        &mut self,
        estimate: fn(String, Option<PathBuf>, f64) -> Result<u32, String>,
    ) {
        self.intake.estimate = estimate;
    }

    /// The message a fetch that stopped at the request limit ends with, for UI tests.
    #[doc(hidden)]
    pub fn budget_stop_message_for_test() -> String {
        crate::onshape::budget_stop_text(50, Some(1500))
    }

    fn accept_paste(&mut self, files: Vec<PathBuf>, text: &str, ctx: &egui::Context) {
        use crate::paste::{Input, Source};
        let public_share = url::Url::parse(text.trim()).ok().is_some_and(|url| {
            url.host_str().is_some_and(|host| {
                host == "drive.google.com"
                    || host == "a360.co"
                    || host == "autodesk360.com"
                    || host.ends_with(".autodesk360.com")
            })
        });
        if files.is_empty() && public_share {
            self.queue_links(text);
            return;
        }
        match crate::paste::classify(files, text) {
            Input::Files(paths) => self.add_inputs(paths),
            Input::Onshape(link) => self.queue_link(Source::Onshape(link), ctx),
            Input::Download(link) => self.queue_link(Source::Download(link), ctx),
            Input::Other => self.notice = Some(crate::paste::CANNOT_OPEN.into()),
        }
    }

    fn queue_link(&mut self, source: crate::paste::Source, ctx: &egui::Context) {
        if let crate::paste::Source::Onshape(link) = &source {
            // The panel shows why the link can't be used, under its link field.
            if dutchman::onshape::DocumentUrl::parse(link, None).is_err() {
                self.onshape.link = link.clone();
                self.onshape.open = true;
                return;
            }
            if !self.onshape.connected() {
                self.notice = Some(
                    crate::i18n::text(self.onshape_locale, crate::i18n::Text::OnshapeLinkKeys)
                        .into(),
                );
                self.onshape.keep_link(link.clone(), ctx);
                return;
            }
            // Saved keys: the fetch reads the credential store, which may ask the system.
            if let Some(note) = self.onshape.keychain_note() {
                self.notice = Some(note.into());
            }
        }
        if !self.intake.queue.contains(&source) {
            self.intake.queue.push_back(source);
        }
        self.next_link(ctx);
    }

    /// Refreshes a saved Onshape source through the normal estimate and approval flow.
    pub fn fetch_again(&mut self, record: &Path, ctx: &egui::Context) {
        if self.out_dir.is_none() {
            if let Some(folder) = record.parent() {
                self.set_out_dir(folder.to_path_buf());
            }
        }
        if let Some(link) = dutchman::sync::fetch_link(record) {
            self.queue_link(crate::paste::Source::Onshape(link), ctx);
        } else {
            self.onshape.open = true;
            self.notice = Some(
                "Paste the original Onshape link to fetch this older snapshot again.".to_owned(),
            );
        }
    }

    fn next_link(&mut self, ctx: &egui::Context) {
        if self.running()
            || self.intake.prompt.is_some()
            || self.intake.approval.is_some()
            || self.intake.choosing_output.is_some()
            || self.updater.blocks_conversions()
        {
            return;
        }
        let Some(source) = self.intake.queue.pop_front() else {
            return;
        };
        match source {
            crate::paste::Source::Download(link) => self.intake.probe(link, ctx),
            source @ crate::paste::Source::Onshape(_) => self.open_source(source, ctx),
        }
    }

    fn open_source(&mut self, source: crate::paste::Source, ctx: &egui::Context) {
        self.intake.assembly_step = self.onshape.assembly_step;
        self.intake.min_interval = self.onshape.min_interval;
        self.intake.onshape_user = self.onshape.user().map(str::to_owned);
        if self.out_dir.is_none() {
            // Local inputs already supply their normal default. Online inputs have no
            // source folder, so use the existing output picker before starting work.
            self.intake.choosing_output = Some(source);
            (self.output_picker)(self.sender.clone(), ctx.clone());
            return;
        }
        let (name, caption) = match &source {
            crate::paste::Source::Onshape(link) => {
                let element = dutchman::onshape::DocumentUrl::parse(link, None)
                    .map(|url| url.element)
                    .unwrap_or_default();
                (
                    format!("{element}.onshape-bundle"),
                    "Fetching from Onshape…".to_owned(),
                )
            }
            crate::paste::Source::Download(link) => (link.name.clone(), "Downloading…".to_owned()),
        };
        self.onshape_note = None;
        self.intake.progress = None;
        self.batch_report_finished = false;
        self.batch_report_saved = None;
        self.rows.clear();
        self.rows.push(Row {
            input: PathBuf::from(name),
            output: None,
            status: Status::Converting,
            report: None,
            job: None,
            size: None,
            progress: None,
        });
        self.notice = None;
        // Show transfer progress inside the ordinary result card.
        self.set_transfer_caption(caption);
        self.reveal = Some(Reveal::Results);
        if let Some(output) = self.out_dir.clone() {
            self.intake.start(source, output, 0, ctx);
        }
    }

    fn set_transfer_caption(&mut self, caption: String) {
        self.intake.caption = caption;
    }

    /// Supplies the ordinary output picker for UI tests without opening a native dialog.
    #[doc(hidden)]
    pub fn set_output_picker_for_test(
        &mut self,
        picker: impl Fn(Sender<Message>, egui::Context) + 'static,
    ) {
        self.output_picker = Box::new(picker);
    }

    /// Supplies the file picker for UI tests without opening a native dialog.
    #[doc(hidden)]
    pub fn set_files_picker_for_test(
        &mut self,
        picker: impl Fn(Sender<Message>, egui::Context) + 'static,
    ) {
        self.files_picker = Box::new(picker);
    }

    /// Supplies native clipboard contents for UI tests.
    #[doc(hidden)]
    pub fn set_clipboard_for_test(
        &mut self,
        clipboard: impl Fn() -> (Vec<PathBuf>, String) + 'static,
    ) {
        self.clipboard = Box::new(clipboard);
    }

    fn receive_links(&mut self, ctx: &egui::Context) {
        use crate::paste::Message;
        while let Ok(message) = self.intake.receiver.try_recv() {
            match message {
                Message::Probed(link, result) => {
                    self.intake.active = false;
                    match result {
                        Ok(size) => self.intake.prompt = Some((link, size)),
                        Err(why) => self.notice = Some(why),
                    }
                }
                Message::Note(note) => {
                    self.onshape_note = Some(note);
                }
                Message::Estimated(calls) => {
                    let calls = dutchman::onshape::calls_text(calls);
                    self.set_transfer_caption(crate::i18n::format(
                        self.onshape_locale,
                        crate::i18n::Text::OnshapeApiEstimate,
                        &[("calls", &calls)],
                    ));
                }
                Message::Calls(sent, needed) => {
                    self.set_transfer_caption(match needed {
                        Some(needed) if needed >= sent => {
                            format!("Fetching from Onshape: {sent} of about {needed} API calls…")
                        }
                        _ => format!("Fetching from Onshape: {sent} API calls…"),
                    });
                }
                Message::Named(title) => {
                    // The running row goes by the design's name instead of the link's id.
                    if let Some(row) = self.intake.row.and_then(|index| self.rows.get_mut(index)) {
                        row.input = PathBuf::from(format!("{title}.onshape-bundle"));
                    }
                }
                Message::Progress(bytes, size) => {
                    self.intake.progress = Some((bytes, size));
                    let total = size.map_or_else(
                        || crate::i18n::current_text(crate::i18n::Text::SizeUnknown).into(),
                        |size| format!("{:.1} MB", size as f64 / 1_000_000.0),
                    );
                    self.set_transfer_caption(format!(
                        "Downloading: {:.1} MB of {total}",
                        bytes as f64 / 1_000_000.0
                    ));
                }
                Message::NeedsApproval(link, calls) => {
                    // Nothing was fetched: take the placeholder row back and ask first.
                    self.intake.active = false;
                    self.intake.row = None;
                    self.rows.clear();
                    self.intake.approval = Some(crate::paste::Approval {
                        link,
                        estimate: Some(calls),
                        resume: false,
                    });
                }
                Message::Finished(result) => {
                    self.intake.active = false;
                    let row = self.intake.row.take();
                    match result {
                        Ok((path, folder)) => {
                            if let Some(folder) = folder {
                                self.intake.folders.push(folder);
                            }
                            self.add_inputs([path]);
                            self.start(ctx);
                        }
                        Err(why) => {
                            // A stop at the request limit can be continued, so it is not a
                            // failure: no red, no problem report, no notice line.
                            let stop = crate::onshape::parse_budget_stop(&why);
                            if let Some((_, remaining)) = stop {
                                self.intake.resumable = self.intake.last_onshape.clone();
                                self.intake.stop_remaining = remaining;
                            }
                            // Onshape refused the document itself (404 or 403): no file was
                            // fetched, so the card names the link and offers nothing to report.
                            let refused = stop.is_none()
                                && (why.contains(dutchman::onshape::NOT_FOUND)
                                    || why.contains(dutchman::onshape::NO_ACCESS));
                            if let Some(row) = row.and_then(|index| self.rows.get_mut(index)) {
                                if refused {
                                    row.input = PathBuf::from(crate::i18n::text(
                                        self.onshape_locale,
                                        crate::i18n::Text::OnshapeLinkRow,
                                    ));
                                }
                                row.status = if stop.is_some() {
                                    Status::Stopped
                                } else {
                                    Status::Failed
                                };
                                row.progress = None;
                                let code = if stop.is_some() {
                                    "onshape/budget"
                                } else {
                                    "desktop/download"
                                };
                                row.report = Some(serde_json::json!({ "ok": false,
                                    "refused_fetch": refused,
                                    "error": { "code": code, "message": why } }));
                            }
                            if stop.is_none() {
                                self.notice = Some(why);
                            }
                        }
                    }
                }
            }
        }
        self.next_link(ctx);
    }

    /// Asks before a fetch spends a share of the account's yearly Onshape API calls.
    fn approval_window(&mut self, ctx: &egui::Context) {
        let Some(approval) = self.intake.approval.clone() else {
            return;
        };
        let mut go = false;
        let mut cancel = false;
        use crate::i18n::{self, Text};
        let locale = self.onshape_locale;
        let batch = !approval.resume && !self.intake.queue.is_empty();
        // Centered on the app window and fixed there, like a dialog.
        egui::Window::new(i18n::text(locale, Text::OnshapeBatchTitle))
            .default_width(580.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .show(ctx, |ui| {
                if let Some(calls) = approval.estimate.filter(|_| batch) {
                    let links = self
                        .intake
                        .queue
                        .iter()
                        .filter(|source| matches!(source, crate::paste::Source::Onshape(_)))
                        .count()
                        .saturating_add(1);
                    let calls_text = dutchman::onshape::calls_text(calls);
                    let calls_text = if locale == i18n::Locale::De {
                        calls_text.replace(',', ".")
                    } else {
                        calls_text
                    };
                    ui.label(i18n::format(
                        locale,
                        Text::OnshapeBatchQuestion,
                        &[
                            ("links", &links.to_string()),
                            ("calls", &calls_text),
                            (
                                "time",
                                &i18n::pacing_time(
                                    locale,
                                    f64::from(calls.saturating_sub(1)) * self.intake.min_interval,
                                ),
                            ),
                        ],
                    ));
                } else {
                    let (before, number, after) =
                        crate::onshape::approval_parts(approval.estimate, approval.resume);
                    let mut text = egui::text::LayoutJob::default();
                    let plain = egui::TextStyle::Body.resolve(ui.style());
                    let bold = egui::FontId::new(
                        plain.size,
                        egui::FontFamily::Name(theme::SEMIBOLD.into()),
                    );
                    let colour = ui.visuals().text_color();
                    for (part, font) in [(before, &plain), (number, &bold), (after, &plain)] {
                        text.append(&part, 0.0, egui::TextFormat::simple(font.clone(), colour));
                    }
                    ui.label(text);
                }
                ui.horizontal(|ui| {
                    go = ui
                        .button(i18n::text(locale, Text::OnshapeBatchContinue))
                        .clicked();
                    cancel = ui
                        .button(i18n::text(locale, Text::OnshapeBatchCancel))
                        .clicked();
                });
            });
        if cancel {
            self.intake.approval = None;
            if !approval.resume {
                self.notice =
                    Some("Fetch canceled. No more Onshape API calls were used.".to_owned());
            }
        }
        if go {
            self.intake.approval = None;
            if !approval.resume {
                self.intake.approved = true;
            } else {
                self.intake.resumable = None;
                self.intake.continuing = true;
            }
            self.open_source(crate::paste::Source::Onshape(approval.link), ctx);
        }
    }

    fn download_window(&mut self, ctx: &egui::Context) {
        let Some((link, size)) = self.intake.prompt.clone() else {
            return;
        };
        let mut open = true;
        let mut download = false;
        let mut cancel = false;
        egui::Window::new(crate::i18n::current_text(crate::i18n::Text::DownloadFile))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let size = size.map_or_else(
                    || crate::i18n::current_text(crate::i18n::Text::SizeUnknown).to_owned(),
                    |size| format!("{:.1} MB", size as f64 / 1_000_000.0),
                );
                ui.label(crate::i18n::format(
                    crate::i18n::current_locale(),
                    crate::i18n::Text::DownloadFrom,
                    &[("a0", &link.name), ("size", &size), ("a1", &link.host)],
                ));
                ui.horizontal(|ui| {
                    download = ui
                        .button(crate::i18n::current_text(
                            crate::i18n::Text::UpdateWindowDownload,
                        ))
                        .clicked();
                    cancel = ui
                        .button(crate::i18n::current_text(crate::i18n::Text::BatchCancel))
                        .clicked();
                });
            });
        if !open || cancel || download {
            self.intake.prompt = None;
        }
        if download {
            self.open_source(crate::paste::Source::Download(link), ctx);
        }
    }

    fn queue_links(&mut self, text: &str) {
        for link in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            if crate::onshape::looks_like_link(link) {
                self.onshape.link = link.to_owned();
                self.onshape.open = true;
                match dutchman::onshape::DocumentUrl::parse(link, None) {
                    // The panel shows why, under its link field.
                    Err(_) => {}
                    Ok(_) if !self.onshape.connected() => {
                        self.notice = Some(
                            crate::i18n::text(
                                self.onshape_locale,
                                crate::i18n::Text::OnshapeLinkKeys,
                            )
                            .into(),
                        );
                    }
                    Ok(_) => {
                        let source = crate::paste::Source::Onshape(link.to_owned());
                        if !self.intake.queue.contains(&source) {
                            self.intake.queue.push_back(source);
                        }
                    }
                }
                continue;
            }
            if self.pending_links.len() >= 16 {
                self.notice = Some("Add at most 16 share links at a time.".into());
                break;
            }
            if !self.pending_links.iter().any(|old| old == link) {
                self.pending_links.push(link.to_owned());
            }
        }
    }

    fn keep_used_downloads(&mut self) {
        self.downloads.retain(|file| {
            self.inputs.iter().any(|path| file.contains(path))
                || self.rows.iter().any(|row| file.contains(&row.input))
        });
    }

    /// Sets the folder designs are written to.
    pub fn set_out_dir(&mut self, dir: PathBuf) {
        self.batch_report_key = None;
        self.batch_report_finished = false;
        self.batch_report_saved = None;
        self.out_dir = Some(dir);
    }

    /// Whether written histories are checked in SolidCraft.
    pub fn set_verify(&mut self, verify: bool) {
        self.options.no_verify = !verify;
    }

    /// Injects report transport and an optional synthetic signature for UI tests only.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn set_report_transport_for_test(&mut self, endpoint: String, signature: Option<String>) {
        self.consent.test_transport = Some((endpoint, signature));
    }

    /// Supplies a design's read sizes and the free memory, so that its estimate is shown
    /// without allocating a huge design.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn set_sizes_for_test(
        &mut self,
        input: PathBuf,
        sizes: dutchman::choices::Sizes,
        available: u64,
    ) {
        self.sizes.retain(|(path, _)| *path != input);
        self.sizes.push((input, Some(sizes)));
        self.size_inputs = Some(self.inputs.clone());
        self.available = Some(available);
        self.estimate_key = None;
    }

    /// Shows `text` as the Designs summary and drops any plan still being made, for screenshots
    /// of files that do not exist on this machine.
    #[cfg(feature = "test-support")]
    pub fn set_project_summary_for_test(&mut self, text: &str) {
        self.estimate_generation += 1;
        self.project_summary = text.to_owned();
    }

    #[cfg(feature = "test-support")]
    pub fn set_checker_for_test(&mut self, found: bool) {
        self.checker = if found {
            Ok(PathBuf::from("solidcraft-cli"))
        } else {
            Err(dutchman_solidcraft::NoCli::NotFound("Not found".into()))
        };
    }

    /// Supplies a synthetic layer list for UI review.
    #[doc(hidden)]
    pub fn offer_layers_for_test(&mut self, value: serde_json::Value) {
        self.layer_dialog = true;
        self.layer_query = None;
        self.layer_file = self.inputs.first().cloned();
        self.layer_list = Some(Ok(value));
    }

    #[cfg(feature = "test-support")]
    pub fn offer_board_mask_for_test(&mut self, supported: bool) {
        self.board_mask_capability = Some(supported);
    }

    /// Supplies a synthetic result without decoding a design for UI review.
    #[cfg(feature = "test-support")]
    pub fn preview_batch_for_test(&mut self, rows: Vec<Row>) {
        self.rows = rows;
    }

    #[cfg(feature = "test-support")]
    pub fn preview_result_for_test(&mut self, row: Row) {
        self.rows = vec![row];
    }

    /// Starts a real isolated worker executable for cancellation tests.
    #[cfg(feature = "test-support")]
    pub fn start_isolated_for_test(&mut self, program: PathBuf, ctx: &egui::Context) {
        let Some(out_dir) = self.out_dir.clone() else {
            return;
        };
        self.run = Some(Run::start_isolated_for_test(
            self.inputs.clone(),
            out_dir,
            &self.options,
            self.sender.clone(),
            ctx.clone(),
            program,
        ));
    }

    /// Supplies a held conversion through the normal card renderer, without a worker.
    #[cfg(feature = "test-support")]
    pub fn preview_running_for_test(&mut self, row: Row) {
        self.inputs = vec![row.input.clone()];
        self.out_dir = Some(PathBuf::from("converted"));
        self.rows = vec![row];
        self.run = Some(Run::preview());
    }

    /// Supplies a folder run with multiple files through the normal results and bottom bar.
    #[cfg(feature = "test-support")]
    pub fn preview_folder_running_for_test(&mut self, folder: PathBuf, rows: Vec<Row>) {
        self.inputs = vec![folder];
        self.project_summary = format!("{} files", rows.len());
        self.size_inputs = Some(self.inputs.clone());
        self.estimate_key = Some(self.current_estimate_key());
        self.out_dir = Some(PathBuf::from("converted"));
        self.rows = rows;
        self.run = Some(Run::preview());
    }

    /// The folder this app keeps its run logs in under test.
    #[cfg(feature = "test-support")]
    pub fn diagnostics_folder_for_test(&self) -> Option<&Path> {
        self.diagnostics_folder.as_deref()
    }

    /// The rows of the current or last run.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Sets the project folder assemblies' part files are searched in; `None` finds it.
    pub fn set_project(&mut self, project: Option<PathBuf>) {
        self.options.project = project;
    }

    /// Converts the row at `index` again, searching `folder` too for its assemblies' part
    /// files.
    pub fn search_for_row(&mut self, index: usize, folder: PathBuf, ctx: &egui::Context) {
        if self.running() || self.updater.blocks_conversions() {
            return;
        }
        let Some(job_index) = index.checked_sub(self.offset) else {
            return;
        };
        let Some(row) = self.rows.get_mut(index) else {
            return;
        };
        let Some(job) = row.job.as_mut() else {
            return;
        };
        if !job.search.also.contains(&folder) {
            job.search.also.push(folder);
        }
        let job = job.clone();
        let job = self.retry_job(job);
        self.pending = Some(PendingRun {
            options: self.run_options(),
            kind: RunKind::Retry {
                job: Box::new(job),
                index: job_index,
            },
        });
        self.start_checked(ctx);
    }

    /// `job` set to convert again: over the file this session wrote at its output name when that
    /// file is still exactly as written, else to the next free name, so a file the user changed or
    /// put there since is never replaced.
    fn retry_job(&self, mut job: Job) -> Job {
        job.replace = false;
        if job.output.try_exists().unwrap_or(true) {
            if file_stamp(&job.output)
                .is_some_and(|now| self.written.get(&job.output) == Some(&now))
                || dutchman::mark::made_from(&job.output, &job.input)
            {
                job.checked_output =
                    dutchman_core::safe_output::CheckedOutput::capture(&job.output);
                job.replace = job.checked_output.is_some();
            } else {
                job.output = dutchman_core::safe_output::free_slot(&job.output);
            }
        }
        job
    }

    /// The anonymous report of the file of the row at `index`, its id in it, and its convert
    /// report.
    fn anonymous(&self, index: usize) -> Result<Option<(Value, String, &Value)>, String> {
        let Some(report) = self.rows.get(index).and_then(|row| row.report.as_ref()) else {
            return Ok(None);
        };
        let salt = match &self.salt {
            Some(salt) => salt.clone(),
            None => dutchman::anon::Salt::random()?,
        };
        let out_dir = self.out_dir.clone().unwrap_or_default();
        let solidcraft = report
            .pointer("/solidcraft/found")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let run = dutchman::anon::Run {
            verify: solidcraft.is_some()
                && report
                    .pointer("/verification/status")
                    .and_then(Value::as_str)
                    .is_some_and(|status| status != "none"),
            solidcraft,
            import_only: self.options.import_only,
            jobs: 1,
            ..dutchman::anon::Run::default()
        };
        let (anonymous, id) = present::anonymous_report(report, &out_dir, &salt, &run);
        Ok(Some((anonymous, id, report)))
    }

    fn open_consent(&mut self, index: usize) -> Result<(), String> {
        self.prepare_consent(index, false)
    }

    fn prepare_consent(&mut self, index: usize, attach_source: bool) -> Result<(), String> {
        if self.salt.is_none() {
            self.salt = Some(dutchman::anon::Salt::random()?);
        }
        let Some((anonymous, id, report)) = self.anonymous(index)? else {
            return Ok(());
        };
        let converted = report.get("ok").and_then(Value::as_bool) == Some(true);
        let error = anonymous.pointer("/errors/0");
        let field = |key| {
            error
                .and_then(|e| e.get(key))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let signature = dutchman::diagnose::signature::Signature::new(
            dutchman::diagnose::signature::ErrorCode {
                outcome: "failed".into(),
                stage: field("stage"),
                kind: field("code"),
                codes: Vec::new(),
            },
            None,
        );
        let format = report
            .pointer("/input/path")
            .and_then(Value::as_str)
            .and_then(|p| Path::new(p).extension())
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_ascii_lowercase();
        let mut folder = dutchman::report_send::local_folder(
            &self.out_dir.clone().unwrap_or_else(std::env::temp_dir),
            &id,
        );
        let signature = if converted {
            dutchman::report_send::converted_problem_signature(report)
        } else {
            signature.hash
        };
        // A later successful conversion must not reuse a previous failure's bundle.
        if converted {
            folder = folder.join("converted");
        }
        #[cfg(feature = "test-support")]
        let signature = self
            .consent
            .test_transport
            .as_ref()
            .and_then(|(_, signature)| signature.clone())
            .unwrap_or(signature);
        if let Some(row) = self.rows.get(index).filter(|_| !converted) {
            let name = row.input.file_name().unwrap_or_default().to_string_lossy();
            let saved = row
                .input
                .with_file_name(format!("{name}.diagnosis"))
                .join("diagnose")
                .join("repro");
            if saved.join("prepared.json").exists() {
                folder = saved;
            }
        }
        let bundle_path =
            self.rows.get(index).map(|row| &row.input).filter(|path| {
                attach_source || (crate::onshape::is_bundle(path) && path.is_file())
            });
        let bundle = bundle_path
            .map(|path| {
                if attach_source {
                    crate::report_consent::Source::read(path)
                } else {
                    crate::onshape::ReportBundle::read(path).map(|bundle| {
                        bundle.map(|bundle| crate::report_consent::Source::onshape(bundle.0))
                    })
                }
            })
            .transpose()?
            .flatten();
        if let Some(bundle) = &bundle {
            // Keep each fetched revision separate from earlier report attachments.
            folder = folder
                .join(if attach_source { "source" } else { "onshape" })
                .join(dutchman::report_send::hash(&bundle.0));
        }
        let prepared = if folder.join("prepared.json").exists() {
            dutchman::report_send::Prepared::load(&folder)?
        } else {
            dutchman::report_send::Prepared::new(
                &id,
                &format,
                &signature,
                bundle
                    .as_ref()
                    .map(|bundle| bundle as &dyn dutchman::report_send::BundleSource),
                &folder,
            )?
        };
        let mut card = crate::report_consent::Card::new(index, prepared, folder);
        card.file = bundle_path.cloned();
        card.log = self.row_logs.get(&index).cloned();
        card.log_ready = !self.running();
        self.consent.card = Some(card);
        Ok(())
    }

    /// Opens the GitHub issue form about the file of the row at `index`, filled in from its
    /// report. When its anonymous report is too long for the link, it is copied for the
    /// reporter to paste, and the panel says so on the GitHub line.
    pub fn report_on_github(&mut self, index: usize, ctx: &egui::Context) -> Result<(), String> {
        let Some((anonymous, _, report)) = self.anonymous(index)? else {
            return self.github_form(ctx);
        };
        let link = present::report_link(report, &anonymous);
        let issue = link.issue;
        ctx.copy_text(issue.anonymous_report.clone());
        self.report_done = Some((Step::Github, link.copy_notice));
        ctx.open_url(egui::OpenUrl::new_tab(issue.url));
        Ok(())
    }

    /// Opens the empty GitHub issue form, for a problem with no finished file.
    fn github_form(&mut self, ctx: &egui::Context) -> Result<(), String> {
        ctx.open_url(egui::OpenUrl::new_tab(crate::REPORT_PROBLEM_URL));
        self.report_done = Some((
            Step::Github,
            crate::i18n::text(
                self.report_locale,
                crate::i18n::Text::ReportPanelGithubOpened,
            ),
        ));
        Ok(())
    }

    /// Copies the AI prompt for the row at `index` and keeps it shown on its card.
    fn ask_ai(&mut self, index: usize, ctx: &egui::Context) -> Result<(), String> {
        let Some(row) = self.rows.get(index) else {
            return Ok(());
        };
        let Some(output) = row.output.as_deref() else {
            return Ok(());
        };
        let converted = row.status == Status::Converted;
        let text = ai_prompt(
            &row.input,
            output,
            converted,
            self.row_logs.get(&index).map(PathBuf::as_path),
        )?;
        ctx.copy_text(text.clone());
        self.ai_prompts.insert(
            index,
            AiPrompt {
                text,
                copied: ctx.input(|input| input.time),
            },
        );
        Ok(())
    }

    /// Copies the message about the file of the row at `index` and opens Dutchy's
    /// DM. A file small enough to drag in has its folder shown too.
    pub fn dm_dutchy(&mut self, index: usize, ctx: &egui::Context) -> Result<(), String> {
        let Some(attachment) = self.private_attachment(index) else {
            return Ok(());
        };
        self.dm_private(index, &attachment, ctx)
    }

    fn private_attachment(&self, index: usize) -> Option<PrivateAttachment> {
        if let Some((_, attachment)) = self.private_send.as_ref().filter(|(row, _)| *row == index) {
            return Some(attachment.clone());
        }
        let row = self.rows.get(index)?;
        Some(PrivateAttachment {
            path: row.input.clone(),
            size: row.size,
            bundle: false,
        })
    }

    fn dm_private(
        &mut self,
        index: usize,
        attachment: &PrivateAttachment,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let Some((_, id, report)) = self.anonymous(index)? else {
            return self.dm_general(Some(index), ctx);
        };
        let policy = self.report_policy.policy();
        let size = attachment.size;
        let steps = present::SendSteps::new(policy, size, report, present::Surface::Desktop);
        let facts = MessageFacts {
            code: present::error_code(report),
            report_id: &id,
            size_bytes: size,
            step: if captured_step(ctx, &attachment.path) {
                Some(true)
            } else {
                present::step_known(report)
            },
        };
        let converted = report.get("ok").and_then(Value::as_bool) == Some(true);
        let log = self.row_logs.get(&index).map(|log| {
            log.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        let message = report_panel::dm_message(policy, &facts, converted, log.as_deref());
        ctx.copy_text(message);
        ctx.open_url(egui::OpenUrl::new_tab(policy.dm_url()));
        let shown = if steps.drag {
            (self.file_manager)(&attachment.path)
        } else {
            Ok(())
        };
        let done = crate::i18n::text(
            self.report_locale,
            if steps.drag {
                crate::i18n::Text::ReportPanelDmDoneDrag
            } else {
                crate::i18n::Text::ReportPanelDmDoneLink
            },
        );
        self.report_done = Some((Step::Dm, done));
        shown
    }

    /// Copies a message with no file's details and opens Dutchy's DM: for a problem before
    /// any file has finished, or a file still converting.
    fn dm_general(&mut self, index: Option<usize>, ctx: &egui::Context) -> Result<(), String> {
        let elapsed = index
            .and_then(|index| self.rows.get(index))
            .filter(|row| row.status == Status::Converting)
            .map(|row| row.progress.as_ref().map_or(0, |event| event.elapsed_ms));
        ctx.copy_text(report_panel::general_message(elapsed));
        ctx.open_url(egui::OpenUrl::new_tab(self.report_policy.policy().dm_url()));
        self.report_done = Some((
            Step::Dm,
            crate::i18n::text(self.report_locale, crate::i18n::Text::ReportPanelDmDone),
        ));
        Ok(())
    }

    /// Whether a run is in progress.
    pub fn running(&self) -> bool {
        self.run.is_some() || self.pending.is_some() || self.intake.active || self.downloading
    }

    fn refresh_blocked_checker(&mut self) {
        if matches!(self.checker, Err(dutchman_solidcraft::NoCli::Blocked(_))) {
            self.checker =
                dutchman_solidcraft::usable_cli(&checking_with(self.options.solidcraft.as_ref()));
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.updater.blocks_conversions() {
            return;
        }
        self.note = None;
        self.refresh_blocked_checker();
        let Some(out_dir) = self.out_dir.clone() else {
            return;
        };
        let options = self.run_options();
        if self.replace_choice.is_none() {
            let files = dutchman::batch::collisions(&self.inputs, &out_dir, &options);
            if !files.is_empty() {
                self.replace_confirm = Some(files);
                return;
            }
        }
        self.batch_report_key = None;
        self.batch_report_finished = false;
        self.batch_report_saved = None;
        self.pending = Some(PendingRun {
            options,
            kind: RunKind::Batch {
                inputs: self.inputs.clone(),
                out_dir,
            },
        });
        self.start_checked(ctx);
    }

    fn start_checked(&mut self, ctx: &egui::Context) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        self.refresh_blocked_checker();
        self.batch_report_saved = None;
        self.notice = None;
        self.diagnostic_stopped = false;
        self.diagnostic_path = None;
        // A retry keeps its run's salt: the other rows' ids stay as they were given.
        let salt = match (&pending.kind, &self.salt) {
            (RunKind::Retry { .. }, Some(salt)) => salt.clone(),
            _ => match dutchman::anon::Salt::random() {
                Ok(salt) => salt,
                Err(message) => {
                    self.notice = Some(message);
                    return;
                }
            },
        };
        pending.options.diagnostics_salt = Some(salt.clone());
        self.salt = Some(salt);
        // Every run keeps a local log in the diagnostics folder, so that the AI prompt and a
        // report can name it.
        pending.options.diagnostics_default = true;
        self.diagnostic_automatic = pending.options.diagnostics.is_none();
        if let (Some(folder), None) = (&self.diagnostics_folder, &pending.options.diagnostics) {
            match dutchman::diagnostics::new_log_in(folder) {
                Ok(path) => pending.options.diagnostics = Some(path),
                Err(message) => {
                    self.notice = Some(message);
                    return;
                }
            }
        }
        if pending.options.diagnostics_default || pending.options.diagnostics.is_some() {
            let threads = match &pending.kind {
                RunKind::Batch { .. } => dutchman::batch::workers(None),
                RunKind::Retry { .. } => 1,
            };
            if let Err(message) = dutchman::diagnostics::prepare(&mut pending.options, threads) {
                self.notice = Some(message);
                return;
            }
            self.diagnostic_path = pending.options.diagnostics.clone();
            self.notice = self
                .diagnostic_path
                .as_deref()
                .and_then(dutchman::diagnostics::version_notice);
        }
        self.run = Some(match pending.kind {
            RunKind::Batch { inputs, out_dir } => {
                self.row_logs.clear();
                self.ai_prompts.clear();
                self.report_row = None;
                self.report_done = None;
                self.private_send = None;
                self.batch_confirm = false;
                self.batch_private_results = Default::default();
                self.consent.card = None;
                // Queued retries refer to the rows of the previous batch.
                self.collision_retries.clear();
                self.collision_rows.clear();
                self.rows.clear();
                self.offset = 0;
                Run::start_choices(
                    inputs,
                    out_dir,
                    &pending.options,
                    self.sender.clone(),
                    ctx.clone(),
                    self.replace_choice.take().unwrap_or_default(),
                )
            }
            RunKind::Retry { job, index } => {
                self.row_logs.remove(&(self.offset + index));
                self.ai_prompts.remove(&(self.offset + index));
                if let Some(path) = &self.diagnostic_path {
                    self.row_logs.insert(self.offset + index, path.clone());
                }
                if let Some(row) = self.rows.get_mut(self.offset + index) {
                    row.status = Status::Waiting;
                    row.report = None;
                }
                Run::retry(
                    *job,
                    index,
                    &pending.options,
                    self.sender.clone(),
                    ctx.clone(),
                )
            }
        });
    }

    fn estimate_available(&self) -> Option<u64> {
        self.available
    }

    fn current_estimate_key(&self) -> EstimateKey {
        EstimateKey {
            inputs: self.inputs.clone(),
            choices: self.options.choices(),
            check: !self.options.no_verify && self.checker.is_ok(),
            no_memory_check: self.options.no_memory_check,
            to: self.options.to,
            threads: self.options.threads,
            available: self.estimate_available(),
        }
    }

    fn refresh_estimates(&mut self, ctx: &egui::Context) {
        let key = self.current_estimate_key();
        if self.estimate_key.as_ref() == Some(&key) {
            return;
        }
        if self.size_inputs.as_ref() != Some(&self.inputs) {
            self.estimate_generation = self.estimate_generation.wrapping_add(1);
            self.estimates.clear();
            self.sizes.clear();
            self.size_inputs = Some(self.inputs.clone());
            worker::estimates(
                key.inputs.clone(),
                self.options.clone(),
                self.checker.is_ok(),
                self.estimate_generation,
                self.sender.clone(),
                ctx.clone(),
            );
        } else if !self.sizes.is_empty() {
            self.estimates = self
                .sizes
                .iter()
                .map(|(path, sizes)| {
                    (
                        path.clone(),
                        sizes.and_then(|sizes| self.desktop_parts(sizes).map(|parts| parts.total)),
                    )
                })
                .collect();
        }
        self.estimate_key = Some(key);
    }

    fn desktop_parts(
        &self,
        sizes: dutchman::choices::Sizes,
    ) -> Option<dutchman::choices::DesktopEstimate> {
        dutchman::choices::desktop_estimate_parts(sizes, &self.options, self.checker.is_ok())
    }

    fn file_estimate_text(&self, path: &Path, estimate: Estimate) -> String {
        self.sizes
            .iter()
            .find(|(input, _)| input == path)
            .and_then(|(_, sizes)| *sizes)
            .and_then(|sizes| self.desktop_parts(sizes))
            .map_or_else(
                || estimate_text(estimate),
                dutchman::choices::desktop_estimate_text,
            )
    }

    /// One complete estimate for the selection, with individual sentences on hover.
    fn selection_estimate(&self) -> Option<(String, String, bool)> {
        let estimates: Vec<_> = self
            .estimates
            .iter()
            .filter_map(|(path, estimate)| {
                estimate
                    .as_ref()
                    .filter(|_| {
                        self.inputs
                            .iter()
                            .any(|input| path == input || path.starts_with(input))
                    })
                    .map(|estimate| (path, *estimate))
            })
            .collect();
        let (_, first) = estimates.first()?;
        let mut total = *first;
        total.seconds = 0;
        let mut minutes = 0_u64;
        let mut under = false;
        let mut history_uncertain = false;
        let mut sentences = Vec::new();
        for (path, estimate) in &estimates {
            total.peak_bytes = total.peak_bytes.max(estimate.peak_bytes);
            total.seconds = total.seconds.saturating_add(estimate.seconds);
            if estimate.time_band.is_none() {
                total.time_band = None;
            }
            let parts = self
                .sizes
                .iter()
                .find(|(input, _)| input == *path)
                .and_then(|(_, sizes)| *sizes)
                .and_then(|sizes| self.desktop_parts(sizes));
            let stages = parts.map_or([Some(*estimate), None, None], |parts| match parts.split {
                Some(split) => [Some(split.read), Some(split.convert), parts.check],
                None => [Some(parts.conversion), None, parts.check],
            });
            for stage in stages.into_iter().flatten() {
                minutes = minutes.saturating_add(stage.seconds.div_ceil(60).max(1));
                under |= stage.seconds < 60;
            }
            // The command line puts this beside the figure; here it is a sentence of its own.
            let details = self.file_estimate_text(path, *estimate);
            let noted = details.contains(HISTORY_MEMORY_NOTE);
            history_uncertain |= noted;
            let details = details.replacen(HISTORY_MEMORY_NOTE, "", 1);
            let note = if noted { HISTORY_MEMORY_SENTENCE } else { "" };
            if let Some(details) =
                details.strip_suffix("; SolidCraft check duration cannot be estimated")
            {
                if let Some((memory, time)) = details.split_once(", conversion ") {
                    sentences.push(format!("{} needs {memory} of memory; converting takes {time}. The SolidCraft check runs afterward; its elapsed time appears while it runs.{note}", file_name(path)));
                }
            } else {
                let details = details.replacen(", ", " of memory and ", 1);
                sentences.push(format!(
                    "{} needs {details} to convert.{note}",
                    file_name(path)
                ));
            }
        }
        let single_file = self.inputs.len() == 1
            && self
                .inputs
                .first()
                .is_some_and(|input| is_known_file(input));
        let text = if single_file {
            sentences.first()?.clone()
        } else {
            let rounded = estimate_text(Estimate {
                seconds: minutes.saturating_mul(60),
                history_memory_uncertain: false,
                ..total
            });
            let (memory, time) = rounded.split_once(", ")?;
            let time = if under {
                if minutes == 1 {
                    "under a minute".to_owned()
                } else {
                    format!("under {minutes} min")
                }
            } else {
                time.to_owned()
            };
            let count = estimates.len();
            let subject = if count == 1 {
                "1 design needs".to_owned()
            } else {
                format!("{count} designs need")
            };
            let subject = if estimates.len() < self.estimates.len() {
                format!("For {count} designs with available estimates, conversion needs")
            } else {
                subject
            };
            let note = if history_uncertain {
                HISTORY_MEMORY_SENTENCE
            } else {
                ""
            };
            if estimates.iter().any(|(path, _)| {
                self.sizes
                    .iter()
                    .find(|(input, _)| input == *path)
                    .and_then(|(_, sizes)| *sizes)
                    .and_then(|sizes| self.desktop_parts(sizes))
                    .is_some_and(|parts| parts.check.is_some())
            }) {
                format!("{subject} {memory} of memory at peak.{note}")
            } else {
                format!(
                    "{subject} {memory} of memory at peak and {time} in total to convert.{note}"
                )
            }
        };
        let mut hover = "Memory is the highest per-file estimate; total time is the sum of the per-file estimates. Files without estimates are excluded.".to_owned();
        for sentence in sentences {
            hover.push('\n');
            hover.push_str(&sentence);
        }
        let large = large_estimate(&total, self.available);
        if large {
            hover.push('\n');
            hover.push_str(LARGE_ESTIMATE);
        }
        Some((
            crate::i18n::check_text(&text),
            crate::i18n::check_text(&hover),
            large,
        ))
    }

    fn models_retry(&mut self, index: usize, folder: PathBuf) -> Option<PendingRun> {
        if self.running() || self.updater.blocks_conversions() {
            return None;
        }
        let job_index = index.checked_sub(self.offset)?;
        let job = self.rows.get_mut(index)?.job.as_mut()?;
        job.search.models_dir = Some(folder);
        let job = job.clone();
        Some(PendingRun {
            options: self.run_options(),
            kind: RunKind::Retry {
                job: Box::new(self.retry_job(job)),
                index: job_index,
            },
        })
    }

    fn picked(&mut self, pick: Pick, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let Some(first) = paths.first().cloned() else {
            if pick == Pick::Output {
                self.intake.choosing_output = None;
            }
            return;
        };
        match pick {
            Pick::Files | Pick::Folder => self.add_inputs(paths),
            Pick::Output => {
                self.set_out_dir(first);
                if let Some(source) = self.intake.choosing_output.take() {
                    self.open_source(source, ctx);
                }
            }
            Pick::Models(row) => {
                self.options.models_dir = Some(first.clone());
                if let Some(index) = row {
                    self.pending = self.models_retry(index, first);
                    if self.pending.is_some() {
                        self.start_checked(ctx);
                    }
                }
            }
            Pick::Project => self.options.project = Some(first),
            Pick::SolidCraftCli => self.choose_solidcraft_cli(&first),
            Pick::SearchFolder(row) => self.search_for_row(row, first, ctx),
            Pick::SearchFile(row) => {
                if let Some(folder) = first.parent() {
                    self.search_for_row(row, folder.to_path_buf(), ctx);
                }
            }
            Pick::SaveLog(row) => {
                if let Some(report) = self.rows.get(row).and_then(|row| row.report.as_ref()) {
                    let text = format!(
                        "{}\nActivity\n{}",
                        dutchman::json::full_log(report, &dutchman::batch::line(report)),
                        dutchman_core::activity::text()
                    );
                    if let Err(err) = std::fs::write(&first, text) {
                        self.notice = Some(format!("Cannot save {}: {err}", display(&first)));
                    }
                }
            }
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::BatchReportsFound { key, found } => {
                    if self.batch_report_key.as_ref() == Some(&key) {
                        self.batch_report_ready = found;
                    }
                }
                Message::BatchReportWritten(result) => {
                    self.batch_report_key = None;
                    match result {
                        Ok(folder) => {
                            if self.out_dir.as_ref() == Some(&folder) {
                                self.batch_report_saved = Some(folder);
                                self.notice = None;
                            }
                        }
                        Err(error) => {
                            self.batch_report_saved = None;
                            self.notice = Some(error);
                        }
                    }
                }

                Message::Downloaded(results) => {
                    self.downloading = false;
                    for result in results {
                        match result {
                            Ok(file) => {
                                if self.out_dir.is_none() {
                                    // A download's output must survive removal of its scratch folder.
                                    self.out_dir = Some(dutchman::batch::default_output(
                                        Path::new(file.path().file_name().unwrap_or_default()),
                                    ));
                                }
                                self.add_inputs([file.path().to_path_buf()]);
                                self.downloads.push(file);
                            }
                            Err(message) => self.notice = Some(message),
                        }
                    }
                    self.keep_used_downloads();
                }
                Message::ProjectSummary {
                    generation,
                    text,
                    inventor,
                } => {
                    if generation == self.estimate_generation {
                        self.project_summary = text;
                        self.has_inventor = inventor;
                    }
                }
                Message::Estimated {
                    generation,
                    files,
                    available,
                    sizes,
                } => {
                    if generation == self.estimate_generation {
                        self.estimates = files;
                        self.available = available;
                        if !sizes.is_empty() {
                            self.sizes = sizes;
                            self.estimate_key = None;
                        }
                    }
                }
                Message::Picked { pick, paths } => self.picked(pick, paths, ctx),
                Message::Planned { problems, jobs } => {
                    self.reveal = Some(Reveal::Results);
                    self.offset = problems.len();
                    self.rows = problems
                        .into_iter()
                        .map(|report| Row {
                            input: report
                                .pointer("/input/path")
                                .and_then(Value::as_str)
                                .map(PathBuf::from)
                                .unwrap_or_default(),
                            output: None,
                            status: Status::Failed,
                            report: Some(report),
                            progress: None,
                            job: None,
                            size: None,
                        })
                        .chain(jobs.into_iter().map(|job| Row {
                            input: job.input.clone(),
                            output: Some(job.output.clone()),
                            status: Status::Waiting,
                            progress: None,
                            report: None,
                            job: Some(job),
                            size: None,
                        }))
                        .collect();
                    self.keep_used_downloads();
                    if let Some(path) = &self.diagnostic_path {
                        self.row_logs = (0..self.rows.len())
                            .map(|index| (index, path.clone()))
                            .collect();
                    }
                }
                Message::Sized { input, size } => {
                    if let Some(row) = self.rows.iter_mut().find(|row| row.input == input) {
                        row.size = size;
                    }
                }
                Message::ReportSaveFailed(message) => self.notice = Some(message),
                Message::Progress(Event::Started(index)) => {
                    if let Some(row) = self.rows.get_mut(self.offset + index) {
                        row.status = Status::Converting;
                        row.progress = None;
                    }
                }
                Message::Progress(Event::Progress(index, event)) => {
                    if let Some(row) = self.rows.get_mut(self.offset + index) {
                        row.progress = Some(event);
                    }
                }
                Message::Progress(Event::Finished(index, report)) => {
                    if present::error_code(&report) == Some("output_exists") {
                        if let Some(row) = self.rows.get_mut(self.offset + index) {
                            row.status = Status::NotStarted;
                            row.report = None;
                            if self.diagnostic_stopped {
                                continue;
                            }
                            if let Some(job) = &row.job {
                                let own = file_stamp(&job.output).is_some_and(|stamp| {
                                    self.written.get(&job.output) == Some(&stamp)
                                }) || dutchman::mark::made_from(&job.output, &job.input);
                                if own {
                                    let mut retry = job.clone();
                                    retry.replace = true;
                                    retry.checked_output =
                                        dutchman_core::safe_output::CheckedOutput::capture(
                                            &job.output,
                                        );
                                    retry.replace = retry.checked_output.is_some();
                                    self.collision_retries.push((retry, index));
                                    continue;
                                }
                                self.collision_rows.push(index);
                                self.replace_confirm.get_or_insert_with(Vec::new).push(
                                    dutchman::batch::Collision {
                                        output: job.output.clone(),
                                        reason: "created while conversion was running",
                                        replace: false,
                                    },
                                );
                            }
                        }
                        continue;
                    }
                    if let Some(notice) = dutchman::json::solidcraft_notice_for(
                        &report,
                        dutchman::json::Reader::Desktop,
                    ) {
                        self.notice = Some(notice);
                    }
                    self.ai_prompts.remove(&(self.offset + index));
                    // A file ended by Stop did not fail: it was not finished.
                    let stopped = self.diagnostic_stopped
                        && report
                            .pointer("/error/message")
                            .and_then(Value::as_str)
                            .is_some_and(|message| {
                                message.contains(dutchman::worker::SHUTDOWN_STOPPED)
                                    || message.contains(dutchman::worker::CANCELLED)
                            });
                    if let Some(row) = self.rows.get_mut(self.offset + index) {
                        if stopped {
                            row.status = Status::NotStarted;
                            row.report = None;
                        } else {
                            if let Some((path, stamp)) = report
                                .get("ok")
                                .filter(|ok| **ok == Value::Bool(true))
                                .and_then(|_| report.pointer("/output/path"))
                                .and_then(Value::as_str)
                                .map(PathBuf::from)
                                .and_then(|path| file_stamp(&path).map(|stamp| (path, stamp)))
                            {
                                self.written.insert(path, stamp);
                            }
                            row.status = if report.get("ok") == Some(&Value::Bool(true)) {
                                Status::Converted
                            } else {
                                Status::Failed
                            };
                            row.report = Some(report);
                        }
                    }
                }
                Message::SyncScanned { folder, entries } => {
                    self.sync.checking = false;
                    if self.sync.folder.as_ref() == Some(&folder) {
                        self.sync.entries = entries;
                    }
                }
                Message::Done => {
                    self.sync.wanted = true;
                    self.run = None;
                    self.updater.telemetry_batch_finished();
                    self.batch_report_key = None;
                    self.batch_report_finished = self.inputs.iter().any(|path| path.is_dir())
                        && self.rows.iter().any(|row| row.report.is_some());
                    if let Some(path) = self.diagnostic_path.clone() {
                        let failed = self.row_logs.iter().any(|(index, log)| {
                            log == &path
                                && self
                                    .rows
                                    .get(*index)
                                    .is_some_and(|r| r.status != Status::Converted)
                        });
                        let result = if self.diagnostic_stopped {
                            "stopped"
                        } else if failed {
                            "failed"
                        } else {
                            "converted"
                        };
                        let final_path = if self.diagnostic_automatic {
                            dutchman::diagnostics::finish_default_log(&path, result)
                        } else {
                            path.clone()
                        };
                        for log in self.row_logs.values_mut().filter(|log| **log == path) {
                            *log = final_path.clone();
                        }
                        if let Some(card) = &mut self.consent.card {
                            if card.log.as_ref() == Some(&path) {
                                card.log = Some(final_path.clone());
                                card.log_ready = true;
                            }
                        }
                        self.diagnostic_path = Some(final_path);
                    }
                    self.reveal = Some(Reveal::FirstIssue);
                    for row in &mut self.rows {
                        if matches!(row.status, Status::Waiting | Status::Converting) {
                            row.status = Status::NotStarted;
                        }
                    }
                }
            }
        }
    }

    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        self.take_paste(ctx);
        let (dropped, links) = ctx.input(|i| {
            let paths: Vec<_> = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .filter(|path| !dutchman::share_links::is_url(&path.to_string_lossy()))
                .collect();
            let mut links = Vec::new();
            for file in &i.raw.dropped_files {
                if let Some(path) = &file.path {
                    if dutchman::share_links::is_url(&path.to_string_lossy()) {
                        links.push(path.to_string_lossy().into_owned());
                    }
                }
                if let Some(bytes) = file.bytes.as_ref().filter(|bytes| bytes.len() <= 8192) {
                    if let Ok(text) = std::str::from_utf8(bytes) {
                        links.extend(
                            text.lines()
                                .map(str::trim)
                                .filter(|line| dutchman::share_links::is_url(line))
                                .map(str::to_owned),
                        );
                    }
                } else if dutchman::share_links::is_url(&file.name) {
                    links.push(file.name.clone());
                }
            }
            (paths, links)
        });
        let (dropped, unsupported): (Vec<_>, Vec<_>) = dropped
            .into_iter()
            .partition(|path| drop_is_supported(path));
        if !unsupported.is_empty() {
            self.notice = Some(unsupported_drop_notice(&unsupported));
        }
        // A drop during a conversion is kept, never lost: files join the list and links wait in
        // the queue until the current conversion ends.
        if self.running() && !dropped.is_empty() {
            self.note = Some(dropped_while_running(&dropped));
        } else if self.running() && !links.is_empty() {
            self.note = Some(LINK_DROPPED_WHILE_RUNNING.into());
        }
        self.add_inputs(dropped);
        if !links.is_empty() {
            ctx.input_mut(|input| {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Paste(_)));
            });
        }
        for link in links {
            if link.starts_with("https://") {
                self.accept_paste(Vec::new(), &link, ctx);
            } else {
                self.queue_links(&link);
            }
        }
        if !self.running() && !self.pending_links.is_empty() {
            let links = std::mem::take(&mut self.pending_links);
            let root = match &self.download_root {
                Some(folder) => folder.path().to_path_buf(),
                None => match tempfile::Builder::new()
                    .prefix("dutchman-shares-")
                    .tempdir()
                {
                    Ok(folder) => {
                        let path = folder.path().to_path_buf();
                        self.download_root = Some(folder);
                        path
                    }
                    Err(_) => {
                        self.notice = Some(
                            "Cannot create a temporary download folder. Check free disk space."
                                .into(),
                        );
                        return;
                    }
                },
            };
            self.downloading = true;
            self.notice = None;
            worker::download_links(links, root, self.sender.clone(), ctx.clone());
        }
    }

    fn take_paste(&mut self, ctx: &egui::Context) {
        let native = crate::native_paste::take(ctx);
        if crate::native_paste::editing(ctx) {
            return;
        }
        let (paste, shortcut) = ctx.input(|input| (
            input.events.iter().find_map(|event| match event { egui::Event::Paste(text) => Some(text.clone()), _ => None }),
            input.events.iter().any(|event| matches!(event, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command || modifiers.ctrl)),
        ));
        if paste.is_none() && !shortcut && !native {
            return;
        }
        let (files, clipboard) = (self.clipboard)();
        let text = paste.as_deref().unwrap_or(&clipboard);
        self.accept_paste(files, text, ctx);
        ctx.input_mut(|input| {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Paste(_)))
        });
    }

    /// Whether the main screen needs to scroll as it is: false when everything is in view.
    /// Results that do not fit scroll inside their own column and do not count.
    pub fn page_scrolls(&self) -> bool {
        self.page_scrolls
    }

    /// On the first frames of a window with no saved size, sizes it to fit the main screen and
    /// centers it on its monitor, once the monitor's size is known.
    fn fit_window(&mut self, ctx: &egui::Context) {
        let Some(left) = self.fit_frames else {
            return;
        };
        let (monitor, maximized) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.monitor_size,
                viewport.maximized.unwrap_or(false) || viewport.fullscreen.unwrap_or(false),
            )
        });
        match monitor {
            Some(monitor) if monitor.x > 0.0 && monitor.y > 0.0 => {
                self.fit_frames = None;
                if !maximized {
                    let monitor = [monitor.x, monitor.y];
                    let size = crate::fit_size(monitor);
                    let at = crate::centred_position(monitor, size);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size.into()));
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at.into()));
                }
            }
            _ if left > 0 => {
                self.fit_frames = Some(left - 1);
                ctx.request_repaint();
            }
            _ => self.fit_frames = None,
        }
    }

    /// Draws the window, for eframe and for tests.
    pub fn ui(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| {
            input.pointer.any_pressed()
                || input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::AccessKitActionRequest(_)
                    )
                })
        }) {
            self.notice = None;
        }
        if ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(true)))
        }) {
            self.refresh_blocked_checker();
        }
        if self.updater.stopping_for_install() {
            self.pending = None;
            if let Some(run) = &self.run {
                run.stop();
                self.diagnostic_stopped = true;
                self.collision_retries.clear();
                self.collision_rows.clear();
                self.replace_confirm = None;
            }
        }
        self.updater.activity =
            self.running() || self.diagnosis.is_some() || self.fusion_export.update_busy();
        self.updater
            .combined
            .scheduler
            .snapshot
            .offers
            .remove("solidcraft");
        if let Some(version) = self.found_version.as_ref() {
            self.updater
                .combined
                .scheduler
                .snapshot
                .installed
                .insert("solidcraft".into(), version.clone());
            let mut parts = version.trim_start_matches('v').split('.');
            if let (Some(major), Some(minor)) = (
                parts.next().and_then(|v| v.parse().ok()),
                parts.next().and_then(|v| v.parse().ok()),
            ) {
                use crate::updates::source::{Checked, Source};
                let source = crate::updates::sources::solidcraft::SolidCraft {
                    installed: Some([major, minor]),
                };
                if let Ok(Checked::Offer(offer)) = source.check(&self.updater.combined.context()) {
                    self.updater
                        .combined
                        .scheduler
                        .snapshot
                        .offers
                        .insert("solidcraft".into(), offer);
                }
            }
        }
        self.updater.tick(ctx);
        if let Some(policy) = self
            .updater
            .combined
            .scheduler
            .snapshot
            .silent
            .get("policy")
        {
            self.report_policy.accept(policy);
        }
        self.receive(ctx);
        self.sync_tick(ctx);
        if self.diagnosis.as_mut().is_some_and(|wizard| wizard.ui(ctx)) {
            self.diagnosis = None;
        }
        self.onshape.output_dir = self.out_dir.clone();
        self.onshape.lifeboat.poll();
        if let Some(path) = self.onshape.lifeboat.pending.take() {
            self.add_inputs([path]);
        }
        let onshape_link = self.onshape.poll();
        self.intake.bearer_token_file = self.onshape.bearer_token_file.clone();
        if let Some(link) = onshape_link {
            self.queue_link(crate::paste::Source::Onshape(link), ctx);
        }
        if std::mem::take(&mut self.onshape.saved) && !self.running() {
            let (_, clipboard) = (self.clipboard)();
            self.onshape.offer_link(&clipboard);
        }
        if let Some(folder) = self.fusion_export.poll(ctx) {
            self.convert_export_folder(folder, ctx);
        }
        if let Some(notice) = self.fusion_export.take_notice() {
            self.notice = Some(notice);
        }
        self.receive_links(ctx);
        self.take_dropped_files(ctx);
        self.refresh_estimates(ctx);
        let view = self.view();

        let header = egui::TopBottomPanel::top("title")
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin::symmetric(
                        theme::SPACE_8 as i8,
                        theme::BAR_PADDING as i8,
                    )),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.title(ui));
        self.header_bottom = header.response.rect.bottom();

        if let Some(page) = &mut self.doctor {
            if page.ui(ctx) {
                self.doctor = None;
            }
            return;
        }

        egui::TopBottomPanel::bottom("as-is-footer")
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin {
                        left: theme::SPACE_8 as i8,
                        right: theme::SPACE_8 as i8,
                        top: 0,
                        bottom: theme::SPACE_1 as i8,
                    }),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.as_is_footer(ui, ctx));

        egui::TopBottomPanel::bottom("conversion")
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin::symmetric(
                        theme::SPACE_8 as i8,
                        theme::BAR_PADDING as i8,
                    )),
            )
            .show(ctx, |ui| self.actions_ui(ui, ctx, view.summary.as_deref()));

        if ctx.available_rect().width() < crate::WIDE_BREAKPOINT && !self.only_refused_fetches() {
            egui::TopBottomPanel::bottom("narrow-report")
                .frame(
                    Frame::new()
                        .fill(ctx.style().visuals.panel_fill)
                        .inner_margin(Margin::symmetric(
                            theme::SPACE_8 as i8,
                            theme::SPACE_2 as i8,
                        )),
                )
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let p = *theme::palette(ui);
                        // While the page's own report heading is on screen, the bar keeps only
                        // its button, so the question is not shown twice.
                        if !self.report_heading_visible {
                            let question = crate::i18n::text(
                                self.report_locale,
                                crate::i18n::Text::ReportPanelQuestion,
                            );
                            let heading = ui.label(RichText::new(question).heading().color(p.ink));
                            heading.ctx.accesskit_node_builder(heading.id, |node| {
                                node.set_role(egui::accesskit::Role::Heading);
                                node.set_label(format!("Report options: {question}"));
                            });
                        }
                        let label = if self.report_index(&view).is_some() {
                            crate::i18n::current_text(crate::i18n::Text::ReportThisDesign)
                        } else {
                            crate::i18n::current_text(crate::i18n::Text::ReportAProblem)
                        };
                        if ui.button(label).clicked() {
                            self.reveal_report = true;
                        }
                    });
                });
        }

        let content = egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin {
                        left: theme::SPACE_8 as i8,
                        right: theme::SPACE_8 as i8,
                        top: 0,
                        bottom: theme::SPACE_2 as i8,
                    }),
            )
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
                if ui.available_width() + 2.0 * theme::SPACE_8 >= crate::WIDE_BREAKPOINT {
                    self.wide_page(ui, ctx, &view);
                } else {
                    self.narrow_page(ui, ctx, &view);
                }
                rect
            });

        // Match the Results column, keeping the input controls clear on first open.
        let rect = content.inner;
        let left_width = ((rect.width() - theme::SPACE_8) * 0.54).round();
        let activity_pos = egui::pos2(rect.left() + left_width + theme::SPACE_8, rect.top());
        let activity_width = (rect.right() - activity_pos.x - 32.0).max(160.0);
        egui::Window::new(crate::i18n::current_text(crate::i18n::Text::Activity))
            .default_pos(activity_pos)
            .default_width(activity_width)
            .open(&mut self.activity_open)
            .show(ctx, |ui| {
                if ui
                    .button(crate::i18n::current_text(
                        crate::i18n::Text::OpenActivityLog,
                    ))
                    .clicked()
                {
                    if let Some(path) = dutchman_core::activity::destination() {
                        let _ = crate::platform::open(&path);
                    }
                }
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.monospace(dutchman_core::activity::text());
                    });
            });
        self.consent.poll();
        self.updater.report_ids = self.consent.ids.clone();
        self.solidcraft_window(ctx);
        self.replace_window(ctx);
        if let Some(link) = self
            .onshape
            .window(ctx, self.header_bottom, !self.running())
        {
            self.queue_link(crate::paste::Source::Onshape(link), ctx);
        }
        if let Some(folder) = (!self.updater.blocks_conversions())
            .then(|| self.fusion_export.window(ctx, self.header_bottom))
            .flatten()
        {
            self.convert_export_folder(folder, ctx);
        }
        self.download_window(ctx);
        self.approval_window(ctx);
        let can_restart = !self.running()
            && self.diagnosis.is_none()
            && !self.fusion_export.update_busy()
            && !self.updater.combined.installing();
        if self.updater.windows(ctx, can_restart, self.header_bottom) {
            self.activity_open = true;
        }
        // Usage statistics go out only while every kind of work is idle.
        let idle = !self.running()
            && self.diagnosis.is_none()
            && !self.sync.checking
            && !matches!(
                self.fusion_export.stage(),
                crate::fusion_export::Stage::Listing | crate::fusion_export::Stage::Exporting
            );
        self.updater.telemetry_poll(idle);
        self.refresh_estimates(ctx);
    }

    /// The notice about a run that did not finish, above the main screen.
    /// After a run that didn't finish: one compact line, with the log's place on hover, so it
    /// never pushes the main screen into scrolling. Wide windows show it above the results.
    fn unfinished_notice(&mut self, ui: &mut egui::Ui) {
        if let Some(path) = self.unfinished_diagnostic.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::i18n::current_text(
                    crate::i18n::Text::TheLastRunDidnTFinish,
                ))
                .on_hover_text(platform::display_path(&path));
                if ui
                    .button(crate::i18n::current_text(
                        crate::i18n::Text::OpenItsLogFolder,
                    ))
                    .on_hover_text(platform::display_path(&path))
                    .clicked()
                {
                    if let Err(message) = platform::reveal(&path) {
                        self.notice = Some(message);
                    }
                }
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::Dismiss))
                    .clicked()
                {
                    self.dismissed_unfinished = self.unfinished_diagnostic.take();
                }
            });
            ui.add_space(theme::SPACE_4);
        }
    }

    /// A narrow window: one column, Designs, Output folder, then Results, scrolling as one page.
    fn narrow_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, view: &present::RunView) {
        let area = ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.unfinished_notice(ui);
                self.inputs_panel(ui);
                ui.add_space(theme::SPACE_4);
                self.output_panel(ui, ctx);
                self.sync_panel(ui, ctx);
                if !self.rows.is_empty() {
                    ui.add_space(theme::SPACE_8);
                    self.results(ui, view, false);
                }
                ui.add_space(theme::SPACE_8);
                self.report_panel(ui, view);
            });
        self.page_scrolls = area.content_size.y > area.inner_rect.height() + 1.0;
    }

    /// A wide window: choices and the report panel scroll as one column; results scroll separately.
    fn wide_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, view: &present::RunView) {
        let rect = ui.available_rect_before_wrap();
        let gap = theme::SPACE_8;
        let left_width = ((rect.width() - gap) * 0.54).round();
        let left = egui::Rect::from_min_size(rect.min, egui::vec2(left_width, rect.height()));
        let right = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + left_width + gap, rect.min.y),
            rect.max,
        );
        // One scroll area for the whole left column: Designs, Output folder, then the report
        // panel, each at its natural height, so no card is squeezed or clipped.
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            // A child UI's max_rect is a layout hint, not a clipping boundary. Keep
            // taller font metrics and expanded panels inside the space above the footer.
            ui.set_clip_rect(ui.clip_rect().intersect(left));
            ScrollArea::vertical()
                .id_salt("main-left")
                .max_height(left.height())
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.inputs_panel(ui);
                    ui.add_space(theme::SPACE_2);
                    self.output_panel(ui, ctx);
                    self.sync_panel(ui, ctx);
                    ui.add_space(theme::SPACE_4);
                    self.left_scroll_clip = ui.clip_rect();
                    self.report_panel(ui, view);
                });
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(right));
            self.unfinished_notice(ui);
            self.results(ui, view, true);
        });
        ui.advance_cursor_after_rect(rect);
        self.page_scrolls = false;
    }

    fn title(&mut self, ui: &mut egui::Ui) {
        let narrow = ui.available_width() < 850.0;
        let compact = ui.available_width() < 1200.0;
        // Donate and Discord join the controls row, so it needs more room; when it does not fit
        // the whole row goes below the title as one block.
        let width = ui.available_width();
        let update_room = if self.updater.pill_shown() {
            130.0
        } else {
            0.0
        };
        let needed = if compact { 1100.0 } else { 1216.0 } + update_room;
        let two_rows = width < 1000.0 || width < needed;
        // The wide title includes a subtitle, so it needs more room than the compact title.
        if two_rows {
            // Below 1000 points the controls row has no room for the buttons, so they stand on
            // the title's row.
            let links_up = width < 1000.0;
            ui.horizontal(|ui| {
                self.title_brand(ui, compact);
                if links_up {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().interact_size.y = theme::HEADER_HEIGHT;
                        self.title_links(ui);
                    });
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.title_controls(ui, narrow, !links_up);
            });
        } else {
            ui.horizontal(|ui| {
                self.title_brand(ui, compact);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.title_controls(ui, narrow, true);
                });
            });
        }
    }

    fn title_brand(&self, ui: &mut egui::Ui, compact: bool) {
        let p = theme::palette(ui);
        let mark = if ui.visuals().dark_mode {
            egui::include_image!("../assets/dutchman-mark-night.svg")
        } else {
            egui::include_image!("../assets/dutchman-mark.svg")
        };
        let title_style = if compact {
            egui::TextStyle::Heading
        } else {
            theme::title()
        };
        let title_font = title_style.resolve(ui.style());
        let title_size = ui
            .fonts_mut(|fonts| fonts.layout_no_wrap(crate::APP_NAME.into(), title_font, p.ink))
            .size();
        let version = crate::version_label();
        let version_font = egui::TextStyle::Small.resolve(ui.style());
        let version_size = ui
            .fonts_mut(|fonts| fonts.layout_no_wrap(version.clone(), version_font, p.tide))
            .size();
        let lift = theme::baseline_lift(ui, &title_style, &egui::TextStyle::Small);
        // The mark shares its vertical center with the title's line, not with the whole brand
        // column: a centered or bottom-aligned column lets the wide header's subtitle pull the
        // title off the mark's line. Both columns start at the row's top; the text drops by what
        // centers its first line inside the mark's 40 points.
        let drop = 20.0 - title_size.y / 2.0;
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            ui.vertical(|ui| {
                if drop < 0.0 {
                    ui.add_space(-drop);
                }
                let mark = ui.add(egui::Image::new(mark).fit_to_exact_size(egui::vec2(40.0, 40.0)));
                mark.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Dutchman mark")
                });
            });
            ui.add_space(theme::SPACE_2);
            ui.vertical(|ui| {
                if drop > 0.0 {
                    ui.add_space(drop);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                // A row no taller than the title's line, so its bottom edge is that line's: the
                // smaller text can then sit on the title's baseline without riding the row out.
                let row = egui::vec2(
                    title_size.x + theme::SPACE_2 + version_size.x + 2.0,
                    title_size.y,
                );
                ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Max), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_2;
                    ui.label(RichText::new(crate::APP_NAME).text_style(title_style));
                    // Both texts end at the row's bottom edge; the smaller one has a different
                    // descent, so lift it until the two baselines are the same line.
                    let size = version_size + egui::vec2(1.0, lift);
                    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                        ui.label(RichText::new(version).small().color(p.tide));
                    });
                });
                if !compact {
                    #[allow(unused_mut)]
                    let mut subtitle =
                        crate::i18n::current_text(crate::i18n::Text::HeaderSubtitle).to_owned();
                    #[cfg(feature = "test-support")]
                    if let Some(text) = crate::SUBTITLE_FOR_TEST.lock().ok().and_then(|t| t.clone())
                    {
                        subtitle = text;
                    }
                    ui.label(RichText::new(subtitle).small().color(p.tide));
                }
            });
        });
    }

    /// One quiet line at the bottom of the window: the as-is notice and a link to its details.
    fn as_is_footer(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = *theme::palette(ui);
        let text = (
            crate::i18n::current_text(crate::i18n::Text::LeftLabel37),
            crate::i18n::current_text(crate::i18n::Text::ReportPanelMore),
        );
        // The panel spans the whole window below both columns. A row is as tall as a button by
        // default; the footer's is as tall as its small text, so it never costs the controls room.
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_2;
            ui.label(RichText::new(text.0).small().color(p.tide));
            let more = ui.add(egui::Link::new(RichText::new(text.1).small()));
            // Another "More" button lives on result cards; give this one its own name.
            more.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Link,
                    true,
                    crate::i18n::current_text(crate::i18n::Text::LeftLabel36),
                )
            });
            if more.clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(footer_docs_url(
                    dutchman::BUILD_VERSION,
                )));
            }
        });
    }

    fn title_controls(&mut self, ui: &mut egui::Ui, narrow: bool, links: bool) {
        // The same panel as every result's: Discord first, GitHub as the backup.
        let p = *theme::palette(ui);
        // Every control in the row is as tall as a header button, so none sits off the line.
        ui.spacing_mut().interact_size.y = theme::HEADER_HEIGHT;
        if report_panel::link(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::SendToAppReport),
        )
        .on_hover_text(report_panel::QUESTION)
        .clicked()
        {
            self.reveal_report = true;
        }
        ui.add_space(theme::SPACE_2);
        let current = ui.ctx().options(|o| o.theme_preference);
        let night = crate::i18n::current_text(crate::i18n::Text::HeaderThemeNight);
        let day = crate::i18n::current_text(crate::i18n::Text::HeaderThemeDay);
        let system = crate::i18n::current_text(crate::i18n::Text::HeaderThemeSystem);
        let themes = [
            (ThemePreference::Dark, night),
            (ThemePreference::Light, day),
            (ThemePreference::System, system),
        ];
        if narrow {
            let label = match current {
                ThemePreference::Dark => night,
                ThemePreference::Light => day,
                ThemePreference::System => system,
            };
            ui.menu_button(label, |ui| {
                for (preference, name) in themes {
                    if ui.selectable_label(current == preference, name).clicked() {
                        ui.ctx().set_theme(preference);
                        theme::save_shared(preference);
                        ui.close();
                    }
                }
            });
        } else {
            for (preference, name) in themes {
                let choice = egui::Button::selectable(current == preference, name)
                    .min_size(egui::vec2(0.0, theme::HEADER_HEIGHT));
                if ui.add(choice).clicked() {
                    ui.ctx().set_theme(preference);
                    theme::save_shared(preference);
                }
            }
        }
        self.solidcraft_pill(ui, narrow);
        self.updater.header(ui, narrow);
        if links {
            self.title_links(ui);
        }
    }

    /// Just left of Settings, each hidable there. They only open a page in the browser.
    fn title_links(&mut self, ui: &mut egui::Ui) {
        if self.updater.show_discord
            && theme::header_button(
                ui,
                crate::i18n::current_text(crate::i18n::Text::SettingsDiscord),
            )
            .on_hover_text(crate::i18n::current_text(
                crate::i18n::Text::JoinTheDutchmanDiscord,
            ))
            .clicked()
        {
            let invite = self.report_policy.policy().invite_url.clone();
            ui.ctx().open_url(egui::OpenUrl::new_tab(invite));
        }
        // Right to left: adding Discord first puts Donate on its left.
        if self.updater.show_donate
            && theme::header_button(
                ui,
                crate::i18n::current_text(crate::i18n::Text::SettingsDonate),
            )
            .on_hover_text(crate::i18n::current_text(
                crate::i18n::Text::SupportDutchmanOpensDutchmancadXyz,
            ))
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(DONATE_URL));
        }
    }

    /// The options a run converts with. With the target on Automatic and no SolidCraft found,
    /// no release is passed on: nobody picked one, and the report says which one the file takes.
    fn run_options(&self) -> ConvertOptions {
        let mut options = self.options.clone();
        if self.automatic_target
            && self.found_version.is_none()
            && !dutchman_solidcraft::version_timed_out(&checking_with(options.solidcraft.as_ref()))
        {
            options.solidcraft_version = None;
        }
        options
    }

    fn solidcraft_report(&self) -> Value {
        serde_json::json!({"solidcraft": dutchman::json::solidcraft_values(
            self.options.solidcraft_version, self.found_version.clone())})
    }

    fn solidcraft_pill(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let report = self.solidcraft_report();
        let status = report
            .pointer("/solidcraft/status")
            .and_then(Value::as_str)
            .unwrap_or("none_found");
        let p = theme::palette(ui);
        let color = match status {
            "too_old" | "older_than_target" | "none_found" => p.lantern_text,
            "newer" => p.spectre,
            // The same text color as the other header buttons: it is a button, not a note.
            _ => ui.visuals().text_color(),
        };
        let label = match (&self.found_version, narrow) {
            (Some(version), true) => {
                dutchman_solidcraft::solidcraft_minor(version).unwrap_or_default()
            }
            (Some(version), false) => format!(
                "SolidCraft {}",
                dutchman_solidcraft::solidcraft_minor(version).unwrap_or_default()
            ),
            (None, true) => "not found".into(),
            (None, false) => "SolidCraft not found".into(),
        };
        let notice =
            dutchman::json::solidcraft_notice_for(&report, dutchman::json::Reader::Desktop);
        if theme::header_button_with(ui, egui::Button::new(RichText::new(label).color(color)))
            .on_hover_text(notice.unwrap_or_else(|| {
                crate::i18n::current_text(crate::i18n::Text::SolidCraftTargetAndInstalledVersion)
                    .into()
            }))
            .clicked()
        {
            self.solidcraft_open = !self.solidcraft_open;
            if self.solidcraft_open && self.found_version.is_none() && !self.solidcraft_preview {
                // Search again: SolidCraft may have been installed, or been slow to start.
                self.set_solidcraft_cli(self.options.solidcraft.clone());
            }
        }
    }

    /// The one question before replacing: which of the files already there Dutchman did not make
    /// from the files being converted. Canceling keeps them and saves under numbered names.
    fn move_result(&mut self, index: usize, target: PathBuf, replace: bool) -> Result<(), String> {
        let row = self
            .rows
            .get_mut(index)
            .ok_or("The result is no longer available.")?;
        let source = row.output.as_ref().ok_or("The result has no saved file.")?;
        move_result_file(source, &target, replace)?;
        row.output = Some(target.clone());
        if let Some(job) = row.job.as_mut() {
            job.output = target;
            job.requested = None;
        }
        Ok(())
    }

    fn replace_window(&mut self, ctx: &egui::Context) {
        self.start_collision_retry(ctx);
        let Some(files) = self.replace_confirm.as_mut() else {
            return;
        };
        let locale = self.replace_locale;
        let t = |text| crate::i18n::text(locale, text);
        let mut answer = None;
        egui::Modal::new(egui::Id::new("existing-outputs")).show(ctx, |ui| {
            ui.set_width(560.0_f32.min(ctx.content_rect().width() - 48.0));
            ui.heading(t(crate::i18n::Text::ReplaceWindowHeading));
            ui.label(t(if self.collision_rows.is_empty() {
                crate::i18n::Text::ReplaceWindowExplain
            } else if files.len() == 1 {
                crate::i18n::Text::ReplaceWindowLateExplain
            } else {
                crate::i18n::Text::ReplaceWindowLateExplainMany
            }));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .button(t(crate::i18n::Text::ReplaceWindowReplaceAll))
                    .clicked()
                {
                    for file in files.iter_mut() {
                        file.replace = true;
                    }
                }
                if ui
                    .button(t(crate::i18n::Text::ReplaceWindowKeepAll))
                    .clicked()
                {
                    for file in files.iter_mut() {
                        file.replace = false;
                    }
                }
            });
            egui::ScrollArea::vertical()
                .max_height(256.0)
                .show(ui, |ui| {
                    for file in files.iter_mut() {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [125.0, 24.0],
                                egui::Label::new(
                                    file.output.file_name().map_or_else(String::new, |name| {
                                        name.to_string_lossy().into_owned()
                                    }),
                                )
                                .truncate(),
                            );
                            ui.add_sized(
                                [240.0, 24.0],
                                egui::Label::new(egui::RichText::new(file.reason).weak())
                                    .truncate(),
                            );
                            ui.radio_value(
                                &mut file.replace,
                                true,
                                t(crate::i18n::Text::ReplaceWindowReplace),
                            );
                            ui.radio_value(
                                &mut file.replace,
                                false,
                                t(crate::i18n::Text::ReplaceWindowKeepBoth),
                            );
                        });
                    }
                });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(t(if self.collision_rows.is_empty() {
                            crate::i18n::Text::ReplaceWindowStart
                        } else {
                            crate::i18n::Text::ReplaceWindowContinue
                        }))
                        .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked()
                {
                    answer = Some(true);
                }
                if ui
                    .button(t(crate::i18n::Text::ReplaceWindowCancel))
                    .clicked()
                {
                    answer = Some(false);
                }
            });
        });
        if let Some(start) = answer {
            let choices = self.replace_confirm.take();
            if !self.collision_rows.is_empty() {
                let indices = std::mem::take(&mut self.collision_rows);
                if start {
                    for index in indices.into_iter().rev() {
                        if let Some(mut job) = self
                            .rows
                            .get(self.offset + index)
                            .and_then(|r| r.job.clone())
                        {
                            if let Some(choice) = choices
                                .as_ref()
                                .and_then(|cs| cs.iter().find(|c| c.output == job.output))
                            {
                                job.replace = choice.replace;
                                if !choice.replace {
                                    let original = job.output.clone();
                                    job.output = self.collision_output(&original, index);
                                    job.requested = Some(original);
                                }
                            }
                            self.collision_retries.push((job, index));
                        }
                    }
                    self.start_collision_retry(ctx);
                }
            } else if start {
                self.replace_choice = choices;
                self.start(ctx);
            }
        }
    }

    fn collision_output(&self, original: &Path, index: usize) -> PathBuf {
        let key = dutchman_core::safe_output::portable_path_key;
        dutchman_core::safe_output::next_free(original, &|path| {
            dutchman_core::safe_output::slot_taken(path)
                || self.rows.iter().enumerate().any(|(other, row)| {
                    other != self.offset + index
                        && row
                            .job
                            .as_ref()
                            .is_some_and(|job| key(&job.output) == key(path))
                })
                || self
                    .collision_retries
                    .iter()
                    .any(|(job, _)| key(&job.output) == key(path))
        })
    }

    fn start_collision_retry(&mut self, ctx: &egui::Context) {
        if self.run.is_some() || self.updater.blocks_conversions() {
            return;
        }
        if let Some((job, index)) = self.collision_retries.pop() {
            if let Some(row) = self.rows.get_mut(self.offset + index) {
                row.output = Some(job.output.clone());
                row.job = Some(job.clone());
            }
            self.pending = Some(PendingRun {
                options: self.run_options(),
                kind: RunKind::Retry {
                    job: Box::new(job),
                    index,
                },
            });
            self.start_checked(ctx);
        }
    }

    fn solidcraft_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::{self, Text};
        let locale = i18n::current_locale();
        let mut open = self.solidcraft_open;
        egui::Window::new(i18n::text(locale, Text::SolidCraftTitle))
            .id(egui::Id::new("SolidCraft version"))
            .anchor(
                egui::Align2::RIGHT_TOP,
                egui::vec2(-24.0, self.header_bottom + 8.0),
            )
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                let report = self.solidcraft_report();
                if let Some(notice) =
                    dutchman::json::solidcraft_notice_for(&report, dutchman::json::Reader::Desktop)
                {
                    ui.add(egui::Label::new(notice).wrap());
                } else if self.found_version.is_none() && self.solidcraft_cli_error.is_some() {
                    // The error below says what is missing and which downloads have it.
                } else if self.found_version.is_none() && self.has_app {
                    ui.label(i18n::text(locale, Text::SolidCraftAppOnly));
                } else if self.found_version.is_none() {
                    ui.label(i18n::text(locale, Text::SolidCraftMissing));
                } else if let Some(found) = &self.found_version {
                    if let Some(minor) = dutchman_solidcraft::solidcraft_minor(found) {
                        ui.label(i18n::format(
                            locale,
                            Text::SolidCraftInstalled,
                            &[("version", &minor.to_string())],
                        ));
                    }
                }
                if !self.search_note.is_empty() {
                    ui.label(&self.search_note);
                }
                self.solidcraft_picker(ui);
                self.solidcraft_cli_chooser(ui, ctx);
                if report.pointer("/solidcraft/status").and_then(Value::as_str) == Some("newer")
                    && self.updater.newer_known()
                    && ui
                        .button(i18n::text(locale, Text::SolidCraftUpdate))
                        .clicked()
                {
                    self.updater.show_offers();
                }
                if matches!(
                    report.pointer("/solidcraft/status").and_then(Value::as_str),
                    Some("too_old" | "older_than_target" | "none_found")
                ) {
                    ui.hyperlink_to(
                        i18n::text(locale, Text::SolidCraftDownload),
                        dutchman::json::SOLIDCRAFT_DOWNLOAD,
                    );
                }
            });
        self.solidcraft_open = open;
    }

    fn solidcraft_cli_chooser(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use crate::i18n::{self, Text};
        let locale = i18n::current_locale();
        ui.horizontal(|ui| {
            if ui
                .button(i18n::text(locale, Text::SolidCraftChoose))
                .clicked()
            {
                worker::pick(Pick::SolidCraftCli, self.sender.clone(), ctx.clone());
            }
            if self.options.solidcraft.is_some()
                && ui
                    .button(i18n::text(locale, Text::SolidCraftFind))
                    .clicked()
            {
                self.set_solidcraft_cli(None);
            }
        });
        if let Some(why) = &self.solidcraft_cli_error {
            let danger = theme::palette(ui).danger;
            ui.label(RichText::new(why).color(danger));
        }
    }

    fn solidcraft_picker(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::{self, Text};
        let locale = i18n::current_locale();
        let label = i18n::format(
            locale,
            Text::SolidCraftTarget,
            &[(
                "version",
                &self
                    .options
                    .solidcraft_version
                    .unwrap_or(self.detected_version)
                    .minor()
                    .to_string(),
            )],
        );
        // Keep the resolved version in conversion options even with history checking off.
        // The mode must be separate: an explicit default can equal the detected release.
        let mut selected = if self.automatic_target {
            None
        } else {
            self.options.solidcraft_version
        };
        let response = egui::ComboBox::from_id_salt("solidcraft_version")
            .selected_text(&label)
            .show_ui(ui, |ui| {
                let [major, minor] = dutchman_solidcraft::NEWEST_SOLIDCRAFT;
                let newest = dutchman_solidcraft::SolidCraftVersion::from_minor(major, minor);
                let version_label = |text, version: dutchman_solidcraft::SolidCraftVersion| {
                    i18n::format(locale, text, &[("version", &version.minor().to_string())])
                };
                let mut choices = vec![(
                    None,
                    version_label(Text::SolidCraftAutomatic, Default::default()),
                )];
                if newest != dutchman_solidcraft::SolidCraftVersion::default() {
                    choices.push((Some(newest), version_label(Text::SolidCraftNewest, newest)));
                }
                choices.push((
                    Some(Default::default()),
                    version_label(Text::SolidCraftDefault, Default::default()),
                ));
                choices.push((
                    Some(dutchman_solidcraft::SolidCraftVersion::V0_25_1),
                    i18n::text(locale, Text::SolidCraftLegacy).to_owned(),
                ));
                for (version, label) in choices {
                    ui.selectable_value(&mut selected, version, label);
                }
            });
        self.automatic_target = selected.is_none();
        self.options.solidcraft_version = Some(selected.unwrap_or(self.detected_version));
        response.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), &label)
        });
    }

    fn inputs_panel(&mut self, ui: &mut egui::Ui) {
        let p = *theme::palette(ui);
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        section_label(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::Section1AddYourDesigns),
        );
        let padding = Margin::symmetric(
            theme::CARD_PADDING as i8,
            if self.inputs.is_empty() {
                theme::CARD_PADDING as i8
            } else {
                theme::SPACE_1 as i8
            },
        );
        framed(ui, &p, p.surface_2, hovering, padding, |ui| {
            // Keep acquisition controls compact vertically; they share the left column
            // with the folder status and report actions at the default desktop size.
            ui.spacing_mut().item_spacing = egui::vec2(theme::SPACE_2, theme::SPACE_1);
            if self.inputs.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(theme::SPACE_4);
                    ui.label(
                        RichText::new(crate::i18n::current_text(
                            crate::i18n::Text::DropDesignFilesFoldersZIPsOrLink,
                        ))
                        .heading(),
                    );
                    ui.label(
                        RichText::new(crate::file_filters::drop_zone_formats())
                            .small()
                            .color(p.tide),
                    );
                    if let Some(programs) = crate::file_filters::board_programs(ui.ctx()) {
                        ui.label(
                            RichText::new(crate::file_filters::board_line(
                                crate::i18n::current_locale(),
                                &programs,
                            ))
                            .small()
                            .color(p.tide),
                        );
                    }
                    ui.add_space(theme::SPACE_4);
                });
            } else {
                let mut remove = None;
                let running = self.running();
                let estimate = self.selection_estimate();
                // A long list scrolls inside the card when the columns stand side by side.
                let height = if is_wide(ui) {
                    INPUT_LIST_HEIGHT
                } else {
                    f32::INFINITY
                };
                ScrollArea::vertical()
                    .id_salt("main-designs")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, input) in self.inputs.iter().enumerate() {
                            egui::Sides::new().shrink_left().wrap().show(
                                ui,
                                |ui| {
                                    ui.vertical(|ui| {
                                        // Each entry shows its name, not its path; the full path is
                                        // in the tooltip. A folder or link has no separate name
                                        // line, so its name leads the paragraph with the estimate.
                                        let known = is_known_file(input);
                                        let mut line = egui::text::LayoutJob::default();
                                        let mut tooltip = display(input);
                                        if !known {
                                            RichText::new(file_name(input)).append_to(
                                                &mut line,
                                                ui.style(),
                                                egui::FontSelection::Default,
                                                Align::Center,
                                            );
                                        }
                                        if let Some((text, hover, large)) =
                                            estimate.as_ref().filter(|_| index == 0)
                                        {
                                            let prefix = if known { "" } else { " — " };
                                            RichText::new(format!("{prefix}{text}"))
                                                .small()
                                                .color(if *large { p.lantern_text } else { p.tide })
                                                .append_to(
                                                    &mut line,
                                                    ui.style(),
                                                    egui::FontSelection::Default,
                                                    Align::Center,
                                                );
                                            tooltip.push('\n');
                                            tooltip.push_str(hover);
                                        }
                                        if !line.text.is_empty() {
                                            ui.add(egui::Label::new(line).wrap())
                                                .on_hover_text(tooltip.clone());
                                        }
                                        if known && (self.inputs.len() > 1 || estimate.is_none()) {
                                            ui.add(egui::Label::new(file_name(input)).wrap())
                                                .on_hover_text(display(input));
                                        }
                                        if let Some(status) = status_line(input) {
                                            ui.add(
                                                egui::Label::new(crate::i18n::format_line(&status))
                                                    .wrap(),
                                            );
                                        }
                                    });
                                },
                                |ui| {
                                    let button = egui::Button::new(
                                        RichText::new(crate::i18n::current_text(
                                            crate::i18n::Text::Remove,
                                        ))
                                        .small(),
                                    );
                                    if ui.add_enabled(!running, button).clicked() {
                                        remove = Some(index);
                                    }
                                },
                            );
                        }
                    });
                if let Some(index) = remove {
                    self.inputs.remove(index);
                    self.keep_used_downloads();
                }
            }
            let summary = |ui: &mut egui::Ui| {
                if !self.inputs.is_empty() && !self.project_summary.is_empty() {
                    ui.label(RichText::new(&self.project_summary).small().color(p.tide));
                }
                if let Some(available) = self.estimate_available().filter(|bytes| *bytes > 0) {
                    ui.label(
                        RichText::new(crate::i18n::format(
                            crate::i18n::current_locale(),
                            crate::i18n::Text::GBOfMemoryFree,
                            &[(
                                "a0",
                                &crate::i18n::decimal(
                                    crate::i18n::current_locale(),
                                    gigabytes(available),
                                    1..=1,
                                ),
                            )],
                        ))
                        .small()
                        .color(p.tide),
                    );
                }
            };
            // One fixed scope, whatever it holds: the free-memory line arrives from a background
            // estimate, and widgets added here must not shift the ids of the controls below. A
            // shifted id drops a click or the share-link field's keyboard focus in that frame.
            let mut clear = false;
            ui.push_id("input-summary", |ui| {
                if self.inputs.is_empty() {
                    summary(ui);
                } else {
                    // Clear belongs to the list it empties: a quiet text button at its foot.
                    egui::Sides::new().shrink_left().wrap().show(
                        ui,
                        |ui| {
                            ui.horizontal_wrapped(summary);
                        },
                        |ui| {
                            let button = egui::Button::new(
                                RichText::new(crate::i18n::current_text(
                                    crate::i18n::Text::FusionWindowClear,
                                ))
                                .small(),
                            )
                            .frame(false);
                            clear = ui.add_enabled(!self.running(), button).clicked();
                        },
                    );
                }
            });
            if clear {
                self.inputs.clear();
                self.rows.clear();
                self.batch_report_finished = false;
                self.batch_report_saved = None;
                self.report_row = None;
                self.report_done = None;
                self.private_send = None;
                self.batch_confirm = false;
                self.batch_private_results = Default::default();
                self.consent.card = None;
                self.output_expanded = false;
                self.keep_used_downloads();
            }
            if self.inputs.is_empty() {
                ui.add_space(theme::SPACE_2);
            }
            // The ways to add a design, grouped by where it comes from.
            group_row(
                ui,
                &p,
                crate::i18n::current_text(crate::i18n::Text::LeftLabel2),
                |ui| {
                    let enabled = !self.running() && !self.updater.blocks_conversions();
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(crate::i18n::current_text(
                                crate::i18n::Text::AddFiles,
                            )),
                        )
                        .clicked()
                    {
                        (self.files_picker)(self.sender.clone(), ui.ctx().clone());
                    }
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(crate::i18n::current_text(
                                crate::i18n::Text::SyncTrayAddFolder,
                            )),
                        )
                        .clicked()
                    {
                        worker::pick(Pick::Folder, self.sender.clone(), ui.ctx().clone());
                    }
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(crate::i18n::current_text(
                                crate::i18n::Text::DoctorTitle,
                            )),
                        )
                        .clicked()
                    {
                        self.notice = None;
                        self.doctor = Some(crate::doctor::Page::new(None));
                    }
                },
            );
            group_row_labelled(
                ui,
                &p,
                crate::i18n::current_text(crate::i18n::Text::LeftLabel6),
                |ui, label_id| {
                    let enabled = !self.running();
                    let height = theme::control_height(ui);
                    // The field takes what the button leaves, so field and button share one row.
                    let button_room = 80.0;
                    let field = ui
                        .add_enabled(
                            enabled,
                            egui::TextEdit::singleline(&mut self.share_link)
                                .hint_text(crate::i18n::current_text(
                                    crate::i18n::Text::OnshapePublicFusionOrGoogleDriveFile,
                                ))
                                .char_limit(8192)
                                .desired_width(
                                    (ui.available_width() - button_room).clamp(120.0, 360.0),
                                )
                                .min_size(egui::vec2(0.0, height))
                                .vertical_align(Align::Center),
                        )
                        .labelled_by(label_id);
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(crate::i18n::current_text(
                                crate::i18n::Text::AddLink,
                            )),
                        )
                        .clicked()
                        || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let link = std::mem::take(&mut self.share_link);
                        self.queue_links(&link);
                    }
                },
            );
            if self.downloading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(crate::i18n::current_text(
                        crate::i18n::Text::DownloadingSharedFiles,
                    ));
                });
            }
            group_row(
                ui,
                &p,
                crate::i18n::current_text(crate::i18n::Text::LeftLabel9),
                |ui| {
                    if ui
                        .button(if self.onshape.connected() {
                            crate::i18n::current_text(crate::i18n::Text::ConversionOnshapeConnected)
                        } else {
                            crate::i18n::current_text(crate::i18n::Text::OnshapeWindowTitle)
                        })
                        .on_hover_text(crate::i18n::current_text(
                            crate::i18n::Text::SaveYourOnshapeAPIKeysOrOpen,
                        ))
                        .clicked()
                    {
                        let (_, clipboard) = (self.clipboard)();
                        self.onshape.toggle(ui.ctx(), &clipboard);
                    }
                },
            );
            // Match the control-row gap before the drop hint, even with compact card spacing.
            ui.add_space(theme::SPACE_2 - theme::SPACE_1);
            ui.label(
                RichText::new(if cfg!(target_os = "macos") {
                    crate::i18n::current_text(crate::i18n::Text::DropOrPasteFilesOrLinksV)
                } else {
                    crate::i18n::current_text(crate::i18n::Text::DropOrPasteFilesOrLinksCtrl)
                })
                .small()
                .color(p.tide),
            );
        });
    }

    /// One row of the options grid: the label, then the Preset choice.
    fn preset_ui(&mut self, ui: &mut egui::Ui) {
        let label = if self.custom {
            crate::i18n::format(
                crate::i18n::current_locale(),
                crate::i18n::Text::LeftCustom,
                &[("preset", preset_label(self.options.preset))],
            )
        } else {
            preset_label(self.options.preset).to_owned()
        };
        let name = ui.label(crate::i18n::current_text(crate::i18n::Text::Preset));
        let response = egui::ComboBox::from_id_salt("preset")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 80.0).clamp(260.0, 480.0));
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                for preset in [Preset::Fast, Preset::Standard, Preset::Full] {
                    let description = preset_description(preset);
                    let response = ui.selectable_label(
                        !self.custom && self.options.preset == preset,
                        preset_label(preset),
                    );
                    preset_help(&response, description);
                    if response.clicked() {
                        select_preset(&mut self.options, preset);
                        self.custom = false;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(name.id);
        preset_help(&response, preset_description(self.options.preset));
        ui.end_row();
    }

    /// Query board layers without blocking the window.
    fn request_layer_list(&mut self, ctx: &egui::Context) {
        self.layer_list = None;
        self.layer_query = None;
        let Some(path) = self.layer_file.clone() else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        self.layer_query = Some(receiver);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = dutchman_core::module::find()
                .ok_or_else(dutchman_core::module::missing_message)
                .and_then(|program| {
                    dutchman_core::module::layers(&program, &path, None, &Default::default())
                        .map_err(|e| e.to_string())
                });
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    /// The per-file layer choices, for UI review.
    #[doc(hidden)]
    pub fn layer_choices_for_test(&self, path: &Path) -> &[dutchman_core::module::LayerMapping] {
        self.options
            .file_layers
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The options everything is converted with: Preset, then Advanced, then the output format,
    /// replacing and the checks. Labels stand in one column, before their controls, and the
    /// same rows serve a mechanical design and a circuit board.
    fn options_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // Rows of choices are a little tighter than buttons, so the whole step fits in view.
        ui.spacing_mut().button_padding.y = 2.0;
        egui::Grid::new("options-preset")
            .spacing([theme::SPACE_2, theme::SPACE_1])
            .num_columns(2)
            .min_col_width(LABEL_COLUMN)
            .show(ui, |ui| self.preset_ui(ui));
        egui::CollapsingHeader::new(crate::i18n::current_text(crate::i18n::Text::Advanced)).show(
            ui,
            |ui| {
                // Indented one step under Advanced; the label column keeps its right edge.
                let indent = ui.spacing().indent;
                egui::Grid::new("options-advanced")
                    .spacing([theme::SPACE_2, theme::SPACE_1])
                    .num_columns(2)
                    .min_col_width(LABEL_COLUMN - indent)
                    .show(ui, |ui| self.advanced_rows(ui, p));
            },
        );
        egui::Grid::new("options-output")
            .spacing([theme::SPACE_2, theme::SPACE_1])
            .num_columns(2)
            .min_col_width(LABEL_COLUMN)
            .show(ui, |ui| self.output_rows(ui, p));
    }

    fn advanced_rows(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let last_shown = last_shown_label(&self.inputs);
        let label = |mode| match mode {
            dutchman_core::PartPositions::Smart => "Smart".to_owned(),
            dutchman_core::PartPositions::LastShown => last_shown.clone(),
            dutchman_core::PartPositions::FirstPlaced => "As first placed".to_owned(),
        };
        let name = ui.label(crate::i18n::current_text(crate::i18n::Text::PartPositions));
        egui::ComboBox::from_id_salt("part-positions")
            .selected_text(label(self.options.part_positions))
            .show_ui(ui, |ui| {
                for mode in [
                    dutchman_core::PartPositions::Smart,
                    dutchman_core::PartPositions::LastShown,
                    dutchman_core::PartPositions::FirstPlaced,
                ] {
                    ui.selectable_value(&mut self.options.part_positions, mode, label(mode));
                }
            })
            .response
            .labelled_by(name.id);
        ui.end_row();
        let current = orientation_of(&self.options);
        let name = ui.label(crate::i18n::current_text(crate::i18n::Text::UpAxis));
        let response = egui::ComboBox::from_id_salt("up-axis")
            .selected_text(orientation_label(current))
            .show_ui(ui, |ui| {
                for choice in [
                    dutchman_core::Orientation::Auto,
                    dutchman_core::Orientation::StandUp,
                    dutchman_core::Orientation::KeepAxes,
                ] {
                    let response =
                        ui.selectable_label(current == choice, orientation_label(choice));
                    preset_help(&response, orientation_help(choice));
                    if response.clicked() {
                        set_orientation(&mut self.options, choice);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(name.id);
        preset_help(&response, orientation_help(current));
        ui.end_row();
        let choices = self.options.choices();
        let (mut history, mut sketches, mut joints) =
            (choices.history, choices.sketches, choices.joints);
        // Switches narrow the selected base; Fast has nothing further to leave out.
        let narrowing = self.options.preset != Preset::Fast;
        let hint = "Choose Standard or Full to keep history, sketches, or joints.";
        ui.label(crate::i18n::current_text(crate::i18n::Text::Keep));
        let changed = ui
            .horizontal_wrapped(|ui| {
                ui.add_enabled(
                    narrowing,
                    egui::Checkbox::new(
                        &mut history,
                        crate::i18n::current_text(crate::i18n::Text::FeatureHistory),
                    ),
                )
                .on_disabled_hover_text(hint)
                .changed()
                    | ui.add_enabled(
                        narrowing,
                        egui::Checkbox::new(
                            &mut sketches,
                            crate::i18n::current_text(crate::i18n::Text::Sketches),
                        ),
                    )
                    .on_disabled_hover_text(hint)
                    .changed()
                    | ui.add_enabled(
                        narrowing,
                        egui::Checkbox::new(
                            &mut joints,
                            crate::i18n::current_text(crate::i18n::Text::Joints),
                        ),
                    )
                    .on_disabled_hover_text(hint)
                    .changed()
            })
            .inner;
        ui.end_row();
        if changed {
            set_choices(&mut self.options, history, sketches, joints);
            self.custom = true;
        }
        // The circuit board choice has its own place in every layout; it only applies to a
        // board, so it is off, with a hint, until one is in the list.
        let board = self.may_hold_board();
        let mut inner = self.options.copper == dutchman_core::CopperLayers::All;
        ui.label(crate::i18n::board_text("Circuit boards"));
        ui.horizontal(|ui| {
            let label = ui.label(crate::i18n::board_text("3D models folder"));
            if ui
                .button(crate::i18n::board_text("Choose…"))
                .labelled_by(label.id)
                .on_hover_text(crate::i18n::board_text(present::BOARD_MODELS_HELP))
                .clicked()
            {
                worker::pick(Pick::Models(None), self.sender.clone(), ui.ctx().clone());
            }
            if let Some(path) = &self.options.models_dir {
                ui.add(egui::Label::new(path.display().to_string()).truncate())
                    .on_hover_text(path.display().to_string());
            }
        });
        ui.end_row();
        ui.label(crate::i18n::current_text(crate::i18n::Text::CopperLayers));
        ui.horizontal_wrapped(|ui| {
            let response = ui
                .add_enabled(
                    board,
                    egui::Checkbox::new(
                        &mut inner,
                        crate::i18n::current_text(crate::i18n::Text::InnerCopperLayers),
                    ),
                )
                .on_hover_text(crate::i18n::current_text(
                    crate::i18n::Text::CircuitBoardsAlsoReadEachInnerCopper,
                ));
            if !board {
                ui.label(
                    RichText::new(crate::i18n::current_text(
                        crate::i18n::Text::AddACircuitBoardToUseThis,
                    ))
                    .small()
                    .color(p.tide),
                );
            }
            if response.changed() {
                self.options.copper = if inner {
                    dutchman_core::CopperLayers::All
                } else {
                    dutchman_core::CopperLayers::Outer
                };
            }
        });
        ui.end_row();
        if self
            .board_mask_capability
            .unwrap_or_else(board_mask_supported)
        {
            let label = ui.label(crate::i18n::current_text(crate::i18n::Text::SolderMask));
            ui.add_enabled_ui(board, |ui| {
                egui::ComboBox::from_id_salt("board_mask")
                    .selected_text(match self.options.board_mask {
                        dutchman_core::BoardMask::Conformal => {
                            crate::i18n::current_text(crate::i18n::Text::ConformalFollowsTheCopper)
                        }
                        dutchman_core::BoardMask::Flat => {
                            crate::i18n::current_text(crate::i18n::Text::FlatSheet)
                        }
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.options.board_mask,
                            dutchman_core::BoardMask::Conformal,
                            crate::i18n::current_text(crate::i18n::Text::ConformalFollowsTheCopper),
                        );
                        ui.selectable_value(
                            &mut self.options.board_mask,
                            dutchman_core::BoardMask::Flat,
                            crate::i18n::current_text(crate::i18n::Text::FlatSheet),
                        );
                    })
                    .response
                    .labelled_by(label.id);
            });
            ui.end_row();
        }
        ui.label(crate::i18n::current_text(crate::i18n::Text::ArtworkLayers));
        let layers_button = ui.add_enabled(
            board,
            egui::Button::new(crate::i18n::current_text(crate::i18n::Text::Layers)),
        );
        self.layer_button = Some(layers_button.rect);
        if layers_button.clicked() {
            self.layer_dialog = true;
            self.layer_file = self.inputs.first().cloned();
            self.request_layer_list(ui.ctx());
        }
        ui.end_row();
        if let Some(result) = self
            .layer_query
            .as_ref()
            .and_then(|query| query.try_recv().ok())
        {
            self.layer_list = Some(result);
            self.layer_query = None;
        }
        let mut query_requested = false;
        if self.layer_dialog {
            // Beside the form, level with its button: the left edge just right of the
            // window's middle, where the results column is, so the form stays visible.
            let screen = ui.ctx().content_rect();
            let level = self
                .layer_button
                .map_or(screen.center().y, |b| b.center().y);
            egui::Window::new(crate::i18n::current_text(
                crate::i18n::Text::ConversionLayers,
            ))
            .pivot(egui::Align2::LEFT_CENTER)
            .default_pos(egui::pos2(screen.center().x + 24.0, level))
            // A board can have dozens of layers: the table scrolls inside a window that
            // stays below the header and above the Convert bar.
            .max_height((screen.height() - 280.0).max(200.0))
            .constrain(true)
            .open(&mut self.layer_dialog)
            .show(ui.ctx(), |ui| {
                if self.inputs.len() > 1 {
                    let before = self.layer_file.clone();
                    egui::ComboBox::from_id_salt("layer_file")
                        .selected_text(
                            self.layer_file
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        )
                        .show_ui(ui, |ui| {
                            for path in &self.inputs {
                                ui.selectable_value(
                                    &mut self.layer_file,
                                    Some(path.clone()),
                                    path.display().to_string(),
                                );
                            }
                        });
                    if before != self.layer_file {
                        query_requested = true;
                    }
                }
                // A solid scroll bar takes its own width, beside the Draw as column,
                // where a floating one would cover the choices' right edge.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical().show(ui, |ui| match &self.layer_list {
                    Some(Ok(value)) => {
                        if let Some(rows) =
                            value.get("layers").and_then(serde_json::Value::as_array)
                        {
                            egui::Grid::new("layer_table")
                                .striped(true)
                                // A long file name keeps a clear gap before the next column.
                                .spacing(egui::vec2(20.0, ui.spacing().item_spacing.y))
                                .show(ui, |ui| {
                                    for header in ["Layer", "Default drawing", "Draw as"] {
                                        ui.label(header);
                                    }
                                    ui.end_row();
                                    for row in rows {
                                        let name = row
                                            .get("name")
                                            .and_then(serde_json::Value::as_str)
                                            .unwrap_or("");
                                        // The layer's type, when it has one, sits under its name
                                        // in small text, which keeps the table beside the form.
                                        let name_label = ui
                                            .vertical(|ui| {
                                                let label = ui.add(egui::Label::new(name).extend());
                                                let mut subtitle = Vec::new();
                                                if row
                                                    .get("kind")
                                                    .and_then(serde_json::Value::as_str)
                                                    .is_some_and(|k| !k.is_empty())
                                                {
                                                    subtitle.push(
                                                        dutchman_core::module::layer_row_kind_label(
                                                            row,
                                                        ),
                                                    );
                                                }
                                                if let Some(holds) =
                                                    dutchman_core::module::layer_counts_label(row)
                                                {
                                                    subtitle.push(holds);
                                                }
                                                if !subtitle.is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(
                                                                subtitle.join(" · "),
                                                            )
                                                            .small()
                                                            .weak(),
                                                        )
                                                        .extend(),
                                                    );
                                                }
                                                label
                                            })
                                            .inner;
                                        ui.label(dutchman_core::module::layer_drawing_label(row));
                                        let mut role = self
                                            .layer_file
                                            .as_ref()
                                            .and_then(|path| self.options.file_layers.get(path))
                                            .into_iter()
                                            .flatten()
                                            .find(|m| m.source == name)
                                            .map(|m| m.role.clone())
                                            .unwrap_or_default();
                                        let before = role.clone();
                                        egui::ComboBox::from_id_salt(("layer_role", name))
                                            // One width for every choice, so the table does not
                                            // grow when a longer one is picked.
                                            .width(160.0)
                                            .selected_text(if role.is_empty() {
                                                crate::i18n::current_text(
                                                    crate::i18n::Text::Default,
                                                )
                                                .to_owned()
                                            } else {
                                                layer_role_label(&role)
                                            })
                                            .show_ui(ui, |ui| {
                                                // A drill file takes only the hole roles, and an
                                                // artwork layer never does.
                                                let drill =
                                                    dutchman_core::module::layer_is_drill(row);
                                                let choices: &[&str] = if drill {
                                                    &["", "plated-holes", "unplated-holes", "none"]
                                                } else {
                                                    &[
                                                        "",
                                                        "silkscreen-top",
                                                        "silkscreen-bottom",
                                                        "mask-top",
                                                        "mask-bottom",
                                                        "paste-top",
                                                        "paste-bottom",
                                                        "mechanical",
                                                        "none",
                                                    ]
                                                };
                                                for &choice in choices {
                                                    ui.selectable_value(
                                                        &mut role,
                                                        choice.to_owned(),
                                                        if choice.is_empty() {
                                                            crate::i18n::current_text(
                                                                crate::i18n::Text::Default,
                                                            )
                                                            .to_owned()
                                                        } else {
                                                            layer_role_label(choice)
                                                        },
                                                    );
                                                }
                                                for copper in rows
                                                    .iter()
                                                    .filter(|_| !drill)
                                                    .filter(|r| {
                                                        r.get("drawn_as")
                                                            .and_then(serde_json::Value::as_str)
                                                            .is_some_and(|s| {
                                                                s.starts_with("copper")
                                                            })
                                                    })
                                                    .filter_map(|r| {
                                                        r.get("name")
                                                            .and_then(serde_json::Value::as_str)
                                                    })
                                                {
                                                    let choice = format!("copper-{copper}");
                                                    let text = layer_role_label(&choice);
                                                    ui.selectable_value(&mut role, choice, text);
                                                }
                                            })
                                            .response
                                            .labelled_by(name_label.id);
                                        if before != role {
                                            if let Some(path) = &self.layer_file {
                                                let mappings = self
                                                    .options
                                                    .file_layers
                                                    .entry(path.clone())
                                                    .or_default();
                                                mappings.retain(|m| m.source != name);
                                                if !role.is_empty() {
                                                    mappings.push(
                                                        dutchman_core::module::LayerMapping {
                                                            source: name.to_owned(),
                                                            role,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                        ui.end_row();
                                    }
                                });
                        }
                    }
                    Some(Err(message)) => {
                        ui.label(message);
                    }
                    None => {
                        ui.label(if self.layer_query.is_some() {
                            crate::i18n::current_text(crate::i18n::Text::ReadingBoardLayers)
                        } else {
                            crate::i18n::current_text(crate::i18n::Text::ChooseABoardFileToListIts)
                        });
                    }
                });
            });
        }
        if query_requested {
            self.request_layer_list(ui.ctx());
        }
        let bodies_text = ui.fonts_mut(|fonts| {
            fonts.layout(
                "Part bodies".to_owned(),
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
                LABEL_COLUMN - ui.spacing().indent,
            )
        });
        let bodies_label = ui.label(bodies_text);
        ui.add_enabled_ui(board, |ui| {
            ui.vertical(|ui| {
                egui::ComboBox::from_id_salt("board_bodies")
                    .selected_text(match self.options.board_bodies {
                        dutchman_core::BoardBodies::Standard => {
                            crate::i18n::current_text(crate::i18n::Text::StandardRealisticPartBodies).to_owned()
                        }
                        dutchman_core::BoardBodies::File => crate::i18n::board_text("From file"),
                        dutchman_core::BoardBodies::None => crate::i18n::current_text(crate::i18n::Text::NonePlacedPartsOnly).to_owned(),
                    })
                    .show_ui(ui, |ui| {
                        if board_no_bodies_supported()
                            && ui
                                .selectable_value(
                                    &mut self.options.board_bodies,
                                    dutchman_core::BoardBodies::None,
                                    crate::i18n::current_text(crate::i18n::Text::NonePlacedPartsOnly),
                                )
                                .changed()
                        {
                            self.options.board_bodies_explicit = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.options.board_bodies,
                                dutchman_core::BoardBodies::Standard,
                                crate::i18n::current_text(crate::i18n::Text::StandardRealisticPartBodies),
                            )
                            .changed()
                        {
                            self.options.board_bodies_explicit = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.options.board_bodies,
                                dutchman_core::BoardBodies::File,
                                crate::i18n::board_text("From file"),
                            )
                            .changed()
                        {
                            self.options.board_bodies_explicit = true;
                        }
                    })
                    .response
                    .labelled_by(bodies_label.id);
                ui.small(match self.options.board_bodies {
                    dutchman_core::BoardBodies::File => crate::i18n::board_text(
                        "From file keeps the board’s models; only missing models get stand-in bodies.",
                    ),
                    dutchman_core::BoardBodies::Standard => {
                        crate::i18n::current_text(crate::i18n::Text::StandardGivesEveryPartARealisticPackage).to_owned()
                    }
                    dutchman_core::BoardBodies::None => {
                        crate::i18n::current_text(crate::i18n::Text::PlacedPartsOnlyNoPartBodiesAre).to_owned()
                    }
                });
            });
        });
        ui.end_row();
        // Where an assembly's part files are searched for: an input setting, so it is here.
        if !self.inputs.is_empty() && self.has_inventor {
            ui.label(crate::i18n::current_text(
                crate::i18n::Text::InventorProject,
            ));
            let chosen = self.options.project.clone();
            let mut find = false;
            ui.horizontal(|ui| {
                let project = match &chosen {
                    Some(dir) => display(dir),
                    None => "found from each assembly".to_owned(),
                };
                let room = (ui.available_width() - 150.0).max(80.0);
                ui.scope(|ui| {
                    ui.set_max_width(room);
                    ui.add(
                        egui::Label::new(RichText::new(project).small().color(p.tide)).truncate(),
                    )
                    .on_hover_text(crate::i18n::current_text(
                        crate::i18n::Text::WhereAnAssemblySPartFilesAre,
                    ));
                });
                if chosen.is_some()
                    && ui
                        .small_button(crate::i18n::current_text(crate::i18n::Text::Automatic))
                        .clicked()
                {
                    find = true;
                }
                if ui
                    .small_button(crate::i18n::board_text("Choose…"))
                    .clicked()
                {
                    worker::pick(Pick::Project, self.sender.clone(), ui.ctx().clone());
                }
            });
            ui.end_row();
            if find {
                self.options.project = None;
            }
        }
    }

    /// Whether the list may hold a circuit board: a board file, or a folder or ZIP that could
    /// hold one. Inner copper only matters for these.
    fn may_hold_board(&self) -> bool {
        self.inputs.iter().any(|path| {
            path.is_dir()
                || path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        ["pcbdoc", "schdoc", "kicad_pcb", "brd", "zip"]
                            .iter()
                            .any(|known| ext.eq_ignore_ascii_case(known))
                    })
        })
    }

    fn output_rows(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let name = ui.label(crate::i18n::current_text(crate::i18n::Text::OutputFormat));
        egui::ComboBox::from_id_salt("output-format")
            .selected_text(match self.options.to {
                dutchman::OutputFormat::Solidcraft => {
                    crate::i18n::current_text(crate::i18n::Text::UpdatesPromptSolidCraftName)
                }
                dutchman::OutputFormat::Freecad => {
                    crate::i18n::current_text(crate::i18n::Text::FreeCADMacroExperimental)
                }
                dutchman::OutputFormat::Fcstd => {
                    crate::i18n::current_text(crate::i18n::Text::FreeCADDocumentExperimental)
                }
                dutchman::OutputFormat::Dxf => {
                    crate::i18n::current_text(crate::i18n::Text::DXFConvertCommandOnly)
                }
                dutchman::OutputFormat::Solidworks => {
                    crate::i18n::current_text(crate::i18n::Text::SolidWorksMacroNotSupportedYet)
                }
                // Not offered in the list below while the writer is off.
                dutchman::OutputFormat::Fusion => FUSION_NAME,
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.options.to,
                    dutchman::OutputFormat::Solidcraft,
                    crate::i18n::current_text(crate::i18n::Text::UpdatesPromptSolidCraftName),
                );
                ui.selectable_value(
                    &mut self.options.to,
                    dutchman::OutputFormat::Freecad,
                    crate::i18n::current_text(crate::i18n::Text::FreeCADMacroExperimental),
                );
                ui.selectable_value(
                    &mut self.options.to,
                    dutchman::OutputFormat::Fcstd,
                    crate::i18n::current_text(crate::i18n::Text::FreeCADDocumentExperimental),
                );
            })
            .response
            .labelled_by(name.id);
        ui.end_row();
        ui.label(crate::i18n::current_text(crate::i18n::Text::ExistingFiles));
        ui.checkbox(
            &mut self.options.replace,
            crate::i18n::current_text(crate::i18n::Text::ReplaceExistingFiles),
        )
        .on_hover_text(crate::i18n::current_text(
            crate::i18n::Text::YouChoosePerFileBeforeItStarts,
        ));
        ui.end_row();
        ui.label(crate::i18n::current_text(crate::i18n::Text::Checks));
        {
            let mut verify = !self.options.no_verify;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut verify,
                        crate::i18n::current_text(
                            crate::i18n::Text::CheckFeatureHistoryInSolidCraft,
                        ),
                    )
                    .changed()
                {
                    self.options.no_verify = !verify;
                }
            });
            ui.end_row();
            ui.label("");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.options.no_memory_check,
                    crate::i18n::current_text(
                        crate::i18n::Text::ConvertAndCheckHistoryEvenIfMemory,
                    ),
                )
                .on_hover_text(crate::i18n::current_text(
                    crate::i18n::Text::ForceTheConversionAndHistoryCheckDespite,
                ));
            });
            ui.end_row();
            ui.label("");
            let checker = match &self.checker {
                Ok(cli) => crate::i18n::format(
                    crate::i18n::current_locale(),
                    crate::i18n::Text::LeftChecker,
                    &[("path", &display(cli))],
                ),
                Err(dutchman_solidcraft::NoCli::Blocked(why)) => why.clone(),
                Err(dutchman_solidcraft::NoCli::TooOld(why)) => {
                    format!("History is written unchecked: {why}.")
                }
                Err(dutchman_solidcraft::NoCli::NotFound(_)) => crate::i18n::format(
                    crate::i18n::current_locale(),
                    crate::i18n::Text::LeftNoChecker,
                    &[("env", dutchman_solidcraft::CLI_ENV)],
                ),
            };
            let label = egui::Label::new(RichText::new(&checker).small().color(p.tide));
            if matches!(self.checker, Err(dutchman_solidcraft::NoCli::Blocked(_))) {
                ui.add(label.wrap());
            } else {
                // Keep paths on one line; the whole path is on hover.
                ui.add(label.truncate()).on_hover_text(checker);
            }
            ui.end_row();
            ui.label("");
            // Quiet buttons at the foot of the checks: the checker, and where the run logs are.
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(crate::i18n::current_text(
                        crate::i18n::Text::SolidCraftVersion,
                    ))
                    .clicked()
                {
                    self.solidcraft_open = true;
                }
                if ui
                    .small_button(crate::i18n::current_text(
                        crate::i18n::Text::OpenDiagnosticsFolder,
                    ))
                    .clicked()
                {
                    let result = dutchman::diagnostics::default_folder().and_then(|folder| {
                        std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
                        platform::open(&folder)
                    });
                    if let Err(message) = result {
                        self.notice = Some(message);
                    }
                }
            });
        }
        ui.end_row();
    }

    fn batch_report_button(&mut self, ui: &mut egui::Ui) {
        if !self.batch_report_finished {
            return;
        }
        let Some(folder) = self.out_dir.clone() else {
            return;
        };
        let running = self.running();
        let key = (
            folder.clone(),
            self.rows.iter().filter(|row| row.report.is_some()).count(),
            running,
        );
        if self.batch_report_key.as_ref() != Some(&key) {
            self.batch_report_ready = false;
            self.batch_report_key = Some(key.clone());
            if !running {
                let sender = self.sender.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let found = dutchman::batch_report::report_paths(&folder)
                        .is_ok_and(|paths| !paths.is_empty());
                    let _ = sender.send(Message::BatchReportsFound { key, found });
                    ctx.request_repaint();
                });
            }
        }
        if self.batch_report_ready
            && !running
            && ui
                .button(crate::i18n::current_text(crate::i18n::Text::BatchReport))
                .clicked()
        {
            self.batch_report_ready = false;
            let folder = self.out_dir.clone().unwrap_or_default();
            let sender = self.sender.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = dutchman::batch_report::write_folder(&folder).map(|_| folder);
                let _ = sender.send(Message::BatchReportWritten(result));
                ctx.request_repaint();
            });
        }
    }

    /// "Save to", the path (cut in the middle when long) and the button that changes it. Once
    /// there are results the path itself opens the choices again.
    fn save_to_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &Palette,
        collapsed: bool,
    ) -> bool {
        let running = self.running();
        let clicked = std::cell::Cell::new(false);
        theme::control_row(ui, |ui| {
            let height = theme::control_height(ui);
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(LABEL_COLUMN, height),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.label(crate::i18n::current_text(crate::i18n::Text::SaveTo));
                        },
                    );
                    match self.out_dir.as_deref().map(display_home) {
                        Some(path) => {
                            let width = ui.available_width();
                            let shown = middle_ellipsis(ui, &path, width - 12.0);
                            if collapsed {
                                let response = ui
                                    .add(
                                        egui::Button::new(RichText::new(shown).monospace())
                                            .frame(false),
                                    )
                                    .on_hover_text(&path);
                                // The name is the whole path, not the cut one on screen.
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        path.clone(),
                                    )
                                });
                                clicked.set(clicked.get() | response.clicked());
                            } else {
                                ui.label(RichText::new(shown).monospace())
                                    .on_hover_text(&path);
                            }
                        }
                        None => {
                            ui.label(
                                RichText::new(crate::i18n::current_text(
                                    crate::i18n::Text::NotChosenYet,
                                ))
                                .color(p.tide),
                            );
                        }
                    }
                },
                |ui| {
                    if collapsed {
                        if ui
                            .button(crate::i18n::current_text(crate::i18n::Text::Change))
                            .clicked()
                        {
                            clicked.set(true);
                        }
                    } else if ui
                        .add_enabled(
                            !running,
                            egui::Button::new(crate::i18n::board_text("Choose…")),
                        )
                        .clicked()
                    {
                        worker::pick(Pick::Output, self.sender.clone(), ctx.clone());
                    }
                },
            );
        });
        clicked.get()
    }

    fn output_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = *theme::palette(ui);
        section_label(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::Section2ChooseWhereToSaveThem),
        );
        let has_results = self.rows.iter().any(|row| row.report.is_some());
        if !has_results {
            self.output_expanded = false;
        }
        if has_results && !self.output_expanded {
            let mut opened = false;
            panel(ui, &p, false, |ui| {
                opened = self.save_to_row(ui, ctx, &p, true);
            });
            self.output_expanded = opened;
            return;
        }
        panel(ui, &p, false, |ui| {
            self.save_to_row(ui, ctx, &p, false);
        });
        ui.add_space(theme::SPACE_2);
        section_label(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::Section3PickHowToConvertThem),
        );
        panel(ui, &p, false, |ui| {
            ui.add_enabled_ui(!self.running(), |ui| self.options_ui(ui, &p));
        });
    }

    /// Looks at the output folder when it changed or a look was asked for, and nothing else is
    /// running.
    fn sync_tick(&mut self, ctx: &egui::Context) {
        if self.out_dir != self.sync.folder {
            self.sync.folder.clone_from(&self.out_dir);
            self.sync.entries.clear();
            self.sync.wanted = true;
        }
        // Schedule a frame even while idle so helper Quit is reflected within a second.
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        if let Some(path) = &self.sync_state_path {
            let state = dutchman::sync_state::read_from(path);
            // An unchanged publication must not undo an explicit local choice.
            let changed = self
                .sync
                .shared
                .as_ref()
                .is_some_and(|old| old.theme != state.theme);
            let initial_system = self.sync.shared.is_none()
                && ctx.options(|options| options.theme_preference) == egui::ThemePreference::System;
            if changed || initial_system {
                theme::apply_shared(ctx, &state);
            }
            self.sync.keep = self
                .out_dir
                .as_ref()
                .is_some_and(|dir| state.is_enabled(dir));
            self.sync.observe_shared(state);
        }
        if !self.sync.wanted || self.running() || self.sync.checking {
            return;
        }
        self.sync.wanted = false;
        if let Some(folder) = self.sync.folder.clone() {
            self.sync.checking = true;
            worker::scan_sync(folder, self.sender.clone(), ctx.clone());
        }
    }

    /// Converts the designs whose source changed again, as a run: a card for each.
    fn reconvert_changed(&mut self, ctx: &egui::Context) {
        if self.updater.blocks_conversions() || self.running() {
            return;
        }
        let changed: Vec<_> = self
            .sync
            .entries
            .iter()
            .filter(|entry| entry.status == dutchman::sync::ScanStatus::Changed)
            .cloned()
            .collect();
        if changed.is_empty() {
            return;
        }
        self.refresh_blocked_checker();
        self.notice = None;
        self.diagnostic_path = None;
        self.diagnostic_stopped = false;
        self.row_logs.clear();
        self.ai_prompts.clear();
        self.report_row = None;
        self.report_done = None;
        self.private_send = None;
        self.batch_confirm = false;
        self.batch_private_results = Default::default();
        self.consent.card = None;
        self.rows.clear();
        self.offset = 0;
        self.salt = dutchman::anon::Salt::random().ok();
        self.run = Some(Run::update_changed(
            changed,
            &self.options,
            self.sender.clone(),
            ctx.clone(),
        ));
    }

    /// "Changed since last convert": the designs of the output folder whose source is not what
    /// it was, looked at only when asked, and "Keep this folder up to date".
    fn sync_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use dutchman::sync::ScanStatus as Standing;
        if self.sync.entries.is_empty() {
            return;
        }
        let p = *theme::palette(ui);
        ui.add_space(theme::SPACE_2);
        section_label(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::ChangedSinceLastConvert),
        );
        let changed = self
            .sync
            .entries
            .iter()
            .filter(|entry| entry.status == Standing::Changed)
            .count();
        let others = self
            .sync
            .entries
            .iter()
            .filter(|entry| !matches!(entry.status, Standing::Current | Standing::Changed))
            .count();
        let running = self.running();
        let mut refresh = false;
        let mut reconvert = false;
        let mut fetch = None;
        let mut keep = self.sync.keep;
        card(ui, &p, |ui| {
            let summary = match (changed, others) {
                _ if self.sync.checking => "Checking…".to_owned(),
                (0, 0) => "Every design here matches its source.".to_owned(),
                (changed, 0) => format!("{changed} to convert again."),
                (0, others) => format!("{others} to look at."),
                (changed, others) => format!("{changed} to convert again, {others} to look at."),
            };
            theme::control_row(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(&summary).color(p.ink)).truncate());
                    },
                    |ui| {
                        if ui
                            .add_enabled(
                                !running && !self.sync.checking,
                                egui::Button::new(crate::i18n::current_text(
                                    crate::i18n::Text::Refresh,
                                )),
                            )
                            .on_hover_text(crate::i18n::current_text(
                                crate::i18n::Text::LookAtTheSourcesAgain,
                            ))
                            .clicked()
                        {
                            refresh = true;
                        }
                        if ui
                            .add_enabled(
                                !running && !self.sync.checking && changed > 0,
                                egui::Button::new(crate::i18n::current_text(
                                    crate::i18n::Text::ReConvertChanged,
                                )),
                            )
                            .on_hover_text(crate::i18n::current_text(
                                crate::i18n::Text::ConvertEachChangedSourceAgainADesign,
                            ))
                            .clicked()
                        {
                            reconvert = true;
                        }
                    },
                );
            });
            let listed: Vec<_> = self
                .sync
                .entries
                .iter()
                .filter(|entry| entry.status != Standing::Current)
                .collect();
            if !listed.is_empty() {
                ui.add_space(theme::SPACE_2);
                ScrollArea::vertical()
                    .id_salt("sync-list")
                    .max_height(180.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in listed {
                            let (word, colour) = match &entry.status {
                                Standing::Onshape => (dutchman::sync::ONSHAPE_STATUS, p.tide),
                                Standing::Changed => (
                                    match &entry.input_change {
                                        Some(change) if change.missing => "Input file missing",
                                        Some(_) => "Input file changed",
                                        None => "Source changed",
                                    },
                                    p.lantern_text,
                                ),
                                Standing::Missing => ("Source missing", p.danger),
                                _ => ("Cannot check", p.danger),
                            };
                            let hover = match &entry.status {
                                Standing::Unreadable(why) => why.clone(),
                                _ => match &entry.input_change {
                                    Some(change) => {
                                        format!("{change} ({})", display(&entry.source))
                                    }
                                    None => display(&entry.source),
                                },
                            };
                            egui::Sides::new().shrink_left().truncate().show(
                                ui,
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(file_name(&entry.output))
                                                .color(p.ink)
                                                .strong(),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&hover);
                                    if !entry.program.is_empty() {
                                        ui.label(RichText::new(&entry.program).color(p.tide));
                                    }
                                },
                                |ui| {
                                    if entry.status == Standing::Onshape
                                        && ui
                                            .add_enabled(
                                                !running,
                                                egui::Button::new(crate::i18n::current_text(
                                                    crate::i18n::Text::SyncWindowFetchAgain,
                                                )),
                                            )
                                            .clicked()
                                    {
                                        fetch = Some(entry.record.clone());
                                    }
                                    ui.label(RichText::new(word).color(colour))
                                        .on_hover_text(&hover);
                                },
                            );
                        }
                    });
            }
            if self.keep_switch {
                ui.add_space(theme::SPACE_2);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut keep,
                        crate::i18n::current_text(crate::i18n::Text::KeepThisFolderUpToDate),
                    )
                    .on_hover_text(crate::i18n::current_text(
                        crate::i18n::Text::DutchmanSyncConvertsADesignAgainWhen,
                    ));
                    let locale = self.onshape_locale;
                    if ui
                        .link(crate::i18n::text(
                            locale,
                            crate::i18n::Text::HelpMenuAboutSync,
                        ))
                        .on_hover_text(SYNC_GUIDE_URL)
                        .clicked()
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(SYNC_GUIDE_URL));
                    }
                });
            }
        });
        if refresh {
            self.sync.wanted = true;
        }
        if let Some(record) = fetch {
            self.fetch_again(&record, ctx);
        }
        if reconvert {
            self.reconvert_changed(ctx);
        }
        if keep != self.sync.keep {
            self.sync.keep = keep;
            self.remember_keep(keep);
        }
    }

    /// Writes the switch to the state file the helper reads.
    fn remember_keep(&mut self, keep: bool) {
        let (Some(dir), Some(path)) = (self.out_dir.clone(), self.sync_state_path.clone()) else {
            return;
        };
        if let Err(message) = dutchman::sync_state::update_at(&path, |state| {
            state.set_enabled(&dir, keep);
        }) {
            self.notice = Some(message);
            return;
        }
        if keep {
            let result = (self.sync_launch)();
            if let Err(message) = result {
                self.notice = Some(format!("Cannot start Dutchman Sync: {message}"));
            }
        }
    }

    fn actions_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, summary: Option<&str>) {
        let p = *theme::palette(ui);
        ui.horizontal(|ui| {
            if self.running() {
                let fetching = self.run.is_none() && self.intake.active && self.intake.stop_onshape;
                let fetch_stopping = self.intake.stop.load(std::sync::atomic::Ordering::SeqCst);
                let stopping = self.diagnostic_stopped || (fetching && fetch_stopping);
                let label = if stopping {
                    report_panel::STOPPING_BUTTON
                } else {
                    "Stop"
                };
                if ui
                    .add_enabled(
                        (self.run.is_some() || fetching) && !stopping,
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    if let Some(run) = &self.run {
                        run.stop();
                        self.diagnostic_stopped = true;
                        self.collision_retries.clear();
                        self.collision_rows.clear();
                        self.replace_confirm = None;
                    } else if fetching {
                        // The fetch ends before its next call and keeps what it fetched.
                        self.intake
                            .stop
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            } else {
                let ready = !self.updater.blocks_conversions()
                    && !self.inputs.is_empty()
                    && self.out_dir.is_some();
                let convert = egui::Button::new(
                    RichText::new(crate::i18n::current_text(crate::i18n::Text::Convert))
                        .color(if ready { p.on_spectre } else { p.tide })
                        .text_style(TextStyle::Button),
                )
                .fill(if ready { p.spectre } else { p.surface_2 })
                .stroke(Stroke::NONE)
                .min_size(egui::vec2(120.0, 34.0));
                if ui.add_enabled(ready, convert).clicked() {
                    self.start(ctx);
                }
                if !ready {
                    let why = if self.updater.telemetry_uploading() {
                        "Sharing usage statistics; this takes a moment."
                    } else if self.updater.blocks_conversions() {
                        "Finish updating before starting another conversion."
                    } else if self.inputs.is_empty() {
                        crate::i18n::current_text(crate::i18n::Text::LeftLabel31)
                    } else {
                        crate::i18n::current_text(crate::i18n::Text::LeftLabel32)
                    };
                    ui.label(RichText::new(why).small().color(p.tide));
                }
            }
            if let Some(folder) = &self.batch_report_saved {
                let saved = format!("Report saved to {}/", file_name(folder));
                let status = match summary.filter(|_| !self.rows.is_empty()) {
                    Some(summary) => format!("{} · {saved}", crate::i18n::left_summary(summary)),
                    None => saved,
                };
                ui.label(RichText::new(status).color(p.tide));
            } else if let Some(summary) = summary.filter(|_| !self.rows.is_empty()) {
                ui.label(RichText::new(crate::i18n::left_summary(summary)).color(p.tide));
            }
            self.batch_report_button(ui);
            ui.menu_button(
                crate::i18n::current_text(crate::i18n::Text::Formats),
                |ui| {
                    ui.label(crate::i18n::current_text(
                        crate::i18n::Text::L0L9CadmpegSPublishedFormatSupport,
                    ));
                    for format in dutchman_core::Format::ALL {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format.name());
                            ui.label(crate::i18n::format_words(format.words()));
                            if let Some(level) = format.headline_level() {
                                ui.label(level);
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::i18n::current_text(
                            crate::i18n::Text::FusionToolLibraryToolsJson,
                        ));
                        ui.label(dutchman::tool_library::WORDS);
                    });
                },
            );
            if self.fusion_export.offered()
                && ui
                    .add_enabled(
                        !self.running() && !self.updater.blocks_conversions(),
                        egui::Button::new(crate::i18n::current_text(
                            crate::i18n::Text::ExportFromFusion,
                        )),
                    )
                    .on_hover_text(crate::i18n::current_text(
                        crate::i18n::Text::AskTheFusionExporterInYourFusion,
                    ))
                    .clicked()
            {
                self.fusion_export.toggle();
            }
        });
        self.format_expectation_ui(ui);
        if self.running() && self.diagnostic_stopped {
            ui.label(RichText::new(report_panel::STOPPING).color(p.lantern_text));
        } else if self.running() && self.rows.len() > 1 {
            if let Some(line) = running_file_line(&self.rows) {
                ui.label(crate::i18n::check_text(&line));
            }
        }
        // What a copy button did is said on its own card in the report panel, not here.
        if let Some(note) = &self.note {
            ui.label(RichText::new(note).color(p.ink));
        }
        if let Some(notice) = &self.notice {
            ui.label(RichText::new(notice).color(p.danger));
        }
    }

    fn view(&self) -> present::RunView {
        present::RunView::from_files(
            self.rows.iter().map(Row::view).collect(),
            self.rows.iter().filter_map(|row| row.report.as_ref()),
            self.running(),
        )
    }

    /// The results. With `own_scroll` they fill the rest of the column and scroll inside it,
    /// and a placeholder shows until there are any.
    fn batch_problem_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                (row.status == Status::Failed
                    || row.report.as_ref().is_some_and(|report| {
                        crate::batch_summary::classify(report)
                            == crate::batch_summary::Kind::Problem
                    }))
                .then_some(index)
            })
            .collect()
    }

    fn batch_summary(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::{format, text, Text};
        let locale = self.report_locale;
        let perfect: Vec<_> = self
            .rows
            .iter()
            .filter(|row| {
                row.status == Status::Converted
                    && row.report.as_ref().is_some_and(|report| {
                        crate::batch_summary::classify(report)
                            == crate::batch_summary::Kind::Perfect
                    })
            })
            .collect();
        ui.heading(format(
            locale,
            Text::BatchPerfect,
            &[("count", &perfect.len().to_string())],
        ));
        ui.label(crate::batch_summary::action(locale, perfect.len(), false));
        let mut open = None;
        for row in perfect {
            ui.horizontal(|ui| {
                ui.label(file_name(&row.input));
                if let Some(output) = &row.output {
                    if ui.button(text(locale, Text::BatchOpen)).clicked() {
                        open = Some(output.clone());
                    }
                }
            });
        }
        if let Some(output) = open {
            if let Err(error) = self.act(Action::Open(output), ui.ctx()) {
                self.notice = Some(error);
            }
        }
        let problems = self.batch_problem_indices();
        let count = problems.len().to_string();
        ui.heading(format(locale, Text::BatchProblems, &[("count", &count)]));
        ui.label(crate::batch_summary::action(locale, problems.len(), true));
        for index in &problems {
            if let Some(row) = self.rows.get(*index) {
                ui.label(file_name(&row.input));
            }
        }
        if !problems.is_empty()
            && ui
                .add_enabled(
                    !self.batch_confirm,
                    egui::Button::new(format(locale, Text::BatchSend, &[("count", &count)])),
                )
                .clicked()
        {
            self.batch_private_results = Default::default();
            for index in problems {
                let result = self.prepare_consent(index, true);
                let card = if result.is_ok() {
                    self.consent.card.take()
                } else {
                    None
                };
                if let Some(row) = self.rows.get(index) {
                    self.batch_private_results.entries.push(
                        crate::report_consent::BatchEntry::new(
                            row.input.clone(),
                            card,
                            result.err(),
                        ),
                    );
                }
            }
            self.batch_confirm = true;
        }
        if self.batch_confirm {
            let endpoint = dutchman::report_send::endpoint();
            #[cfg(feature = "test-support")]
            let endpoint = self
                .consent
                .test_transport
                .as_ref()
                .map(|(url, _)| url.clone())
                .or(endpoint);
            if self
                .batch_private_results
                .ui(ui, locale, endpoint, &mut self.consent.ids)
            {
                self.batch_confirm = false;
            }
        }
        let notes: Vec<_> = self
            .rows
            .iter()
            .filter(|row| {
                row.report.as_ref().is_some_and(|report| {
                    crate::batch_summary::classify(report) == crate::batch_summary::Kind::Notes
                })
            })
            .collect();
        if !notes.is_empty() {
            egui::CollapsingHeader::new(format(
                locale,
                Text::BatchNotes,
                &[("count", &notes.len().to_string())],
            ))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(text(locale, Text::BatchNotesShape));
                for row in notes {
                    ui.label(file_name(&row.input));
                }
            });
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, view: &present::RunView, own_scroll: bool) {
        if own_scroll {
            // Scroll the summary and private review along with the cards. Leaving them
            // above the scroll area can push Send/Cancel below the conversion bar.
            let mut area = ScrollArea::vertical()
                .id_salt("main-results")
                .max_height(ui.available_height())
                .auto_shrink([false, false]);
            if self.reveal == Some(Reveal::Results) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show(ui, |ui| self.results_content(ui, view, true));
        } else {
            self.results_content(ui, view, false);
        }
    }

    fn results_content(&mut self, ui: &mut egui::Ui, view: &present::RunView, own_scroll: bool) {
        let p = *theme::palette(ui);
        let heading = section_label(
            ui,
            &p,
            crate::i18n::current_text(crate::i18n::Text::Results),
        );
        let reveal = self.reveal.take();
        if reveal == Some(Reveal::Results) {
            heading.scroll_to_me(Some(Align::Min));
        }
        let log_ready = !self.running();
        if log_ready && self.rows.len() > 1 {
            self.batch_summary(ui);
        }
        let first = (reveal == Some(Reveal::FirstIssue)).then_some(view.first_to_show);
        let mut action = None;
        let running = !log_ready || self.diagnosis.is_some() || self.updater.blocks_conversions();
        if own_scroll && self.rows.is_empty() {
            panel(ui, &p, false, |ui| {
                ui.set_min_height(theme::SPACE_8 * 3.0);
                ui.label(
                    RichText::new(crate::i18n::current_text(
                        crate::i18n::Text::ConvertedDesignsAppearHere,
                    ))
                    .color(p.tide),
                );
            });
        }
        let mut cards = |ui: &mut egui::Ui| {
            let mut files: Vec<_> = view.files.iter().collect();
            files.sort_by_key(|(index, _)| *index);
            for (index, file) in files {
                let index = *index;
                let Some(row) = self.rows.get(index) else {
                    continue;
                };
                let shown = card(ui, &p, |ui| {
                    let log = self
                        .row_logs
                        .get(&index)
                        .map(|path| (path.as_path(), log_ready));
                    let chosen = row_ui(
                        ui,
                        &p,
                        index,
                        row,
                        file,
                        self.has_app,
                        running,
                        log,
                        self.rows.len(),
                        self.onshape_locale,
                    );
                    if let Some(report) = &row.report {
                        if let Some(variants) =
                            report.get("board_variants").and_then(Value::as_array)
                        {
                            let names: Vec<_> = variants.iter().filter_map(Value::as_str).collect();
                            if !names.is_empty() && !running {
                                ui.label(crate::i18n::format(
                                    crate::i18n::current_locale(),
                                    crate::i18n::Text::ThisBoardHasVariants,
                                    &[("a0", &names.join(", "))],
                                ));
                                ui.menu_button(
                                    crate::i18n::current_text(crate::i18n::Text::ConvertAVariant),
                                    |ui| {
                                        for name in names {
                                            if ui.button(name).clicked() {
                                                action =
                                                    Some(Action::Variant(index, name.to_owned()));
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                            }
                        }
                    }
                    if crate::onshape::is_bundle(&row.input) {
                        if let Some(note) = &self.onshape_note {
                            ui.label(note);
                        }
                    }
                    if self.intake.row == Some(index) {
                        ui.label(&self.intake.caption);
                        if let Some((bytes, Some(size))) = self.intake.progress {
                            if size > 0 {
                                ui.add(egui::ProgressBar::new(
                                    (bytes as f32 / size as f32).clamp(0.0, 1.0),
                                ));
                            }
                        }
                    }
                    if let Some(chosen) = chosen {
                        action = Some(chosen);
                    }
                    if !running {
                        if let Some((source, folder)) = self.sync_offer(row) {
                            let locale = self.onshape_locale;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(crate::i18n::text(
                                    locale,
                                    crate::i18n::Text::SyncOfferNote,
                                ));
                                if ui
                                    .button(crate::i18n::text(
                                        locale,
                                        crate::i18n::Text::SyncOfferButton,
                                    ))
                                    .clicked()
                                {
                                    action = Some(Action::KeepUpToDate(source, folder));
                                }
                            });
                        }
                    }
                    if index == 0
                        && !running
                        && self.intake.resumable.is_some()
                        && self.intake.approval.is_none()
                        && ui
                            .button(crate::i18n::current_text(
                                crate::i18n::Text::ContinueFetching,
                            ))
                            .clicked()
                    {
                        action = Some(Action::ContinueFetch);
                    }
                });
                if first == Some(index) {
                    shown.scroll_to_me(Some(Align::Min));
                }
                ui.add_space(theme::SPACE_2);
            }
        };
        cards(ui);
        if let Some(action) = action {
            self.notice = None;
            if let Err(err) = self.act(action, ui.ctx()) {
                self.notice = Some(err);
            }
        }
        if !running {
            if let Some(pitch) = view.invitation.as_deref().map(crate::i18n::pitch_text) {
                ui.horizontal_wrapped(|ui| {
                    // The text carries its own spaces; the layout's gap between a label and a
                    // link would show as "( https://... )".
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for part in invitation_parts(&pitch) {
                        match part {
                            InvitationPart::Text(text) => {
                                ui.label(text);
                            }
                            InvitationPart::Link(url) => {
                                ui.hyperlink_to(url, url);
                            }
                        }
                    }
                });
            }
        }
    }

    /// The source folder and output folder Dutchman Sync would keep up to date after this
    /// conversion: only for one file that converted to a design, with Sync installed.
    fn sync_offer(&self, row: &Row) -> Option<(PathBuf, PathBuf)> {
        if !self.keep_switch || self.rows.len() != 1 || row.status != Status::Converted {
            return None;
        }
        let output = row.output.as_ref()?;
        if !output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sc"))
            || !row.input.is_file()
            || crate::onshape::is_bundle(&row.input)
        {
            return None;
        }
        let source = row.input.parent()?.to_path_buf();
        let folder = output.parent()?.to_path_buf();
        // Sync refuses folders inside each other, so there is nothing to offer.
        if source.as_os_str().is_empty()
            || folder.as_os_str().is_empty()
            || folder.starts_with(&source)
            || source.starts_with(&folder)
        {
            return None;
        }
        Some((source, folder))
    }

    /// Does what a button on a result card or in the report panel asked for.
    fn act(&mut self, action: Action, ctx: &egui::Context) -> Result<(), String> {
        match action {
            Action::Variant(index, name) => {
                if self.running() || self.updater.blocks_conversions() {
                    return Ok(());
                }
                let job_index = index
                    .checked_sub(self.offset)
                    .ok_or("The board is no longer available.")?;
                let mut job = self
                    .rows
                    .get(index)
                    .and_then(|row| row.job.clone())
                    .ok_or("Add the board again to convert a variant.")?;
                job.search.board_variant = Some(name.clone());
                let job = self.retry_job(job);
                let mut options = self.run_options();
                options.board_variant = Some(name);
                self.pending = Some(PendingRun {
                    options,
                    kind: RunKind::Retry {
                        job: Box::new(job),
                        index: job_index,
                    },
                });
                self.start_checked(ctx);
                Ok(())
            }
            Action::Open(path) => {
                let chosen = self.options.solidcraft.clone();
                let how = platform::open_in_solidcraft(&path, chosen.as_deref())?;
                if how == platform::Opened::SystemDefault {
                    self.notice = Some(
                        "No SolidCraft is chosen, so the design opened with the system's default app for it, which may be another SolidCraft release. Choose a solidcraft-cli in the SolidCraft version window to open it in that release.".into(),
                    );
                }
                Ok(())
            }
            Action::ReplaceResult(index, original) => {
                if self.running() {
                    return Ok(());
                }
                let confirmed = rfd::MessageDialog::new()
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ReplaceTheOriginal,
                    ))
                    .set_description(format!("Replace {}?", display(&original)))
                    .set_buttons(rfd::MessageButtons::OkCancel)
                    .show();
                if confirmed == rfd::MessageDialogResult::Ok {
                    self.move_result(index, original, true)?;
                }
                Ok(())
            }
            Action::RenameResult(index) => {
                if self.running() {
                    return Ok(());
                }
                if let Some(path) = self.rows.get(index).and_then(|r| r.output.as_ref()) {
                    let mut dialog = rfd::FileDialog::new().set_title(crate::i18n::current_text(
                        crate::i18n::Text::RenameConvertedFile,
                    ));
                    if let Some(parent) = path.parent() {
                        dialog = dialog.set_directory(parent);
                    }
                    if let Some(name) = path.file_name() {
                        dialog = dialog.set_file_name(name.to_string_lossy());
                    }
                    if let Some(target) = dialog.save_file() {
                        self.move_result(index, target, false)?;
                    }
                }
                Ok(())
            }
            Action::Reveal(path) => (self.file_manager)(&path),
            Action::KeepUpToDate(source, output) => {
                (self.sync_add)(&source, &output).map_err(|reason| {
                    crate::i18n::format(
                        self.onshape_locale,
                        crate::i18n::Text::SyncOfferCannotOpen,
                        &[("reason", &reason)],
                    )
                })
            }
            Action::SaveStep(path) => {
                let bytes = crate::onshape::step_bytes(&path)?.ok_or_else(|| {
                    crate::i18n::text(self.onshape_locale, crate::i18n::Text::OnshapeNoStep)
                        .to_owned()
                })?;
                let target = path.with_extension("step");
                if let Some(chosen) = rfd::FileDialog::new()
                    .set_title(crate::i18n::text(
                        self.onshape_locale,
                        crate::i18n::Text::OnshapeSaveStep,
                    ))
                    .set_directory(path.parent().unwrap_or_else(|| Path::new(".")))
                    .set_file_name(target.file_name().unwrap_or_default().to_string_lossy())
                    .add_filter("STEP", &["step", "stp"])
                    .save_file()
                {
                    crate::onshape::write_step(&chosen, &bytes)?;
                }
                Ok(())
            }
            Action::Check(index) => {
                if let Some(row) = self.rows.get(index) {
                    self.doctor = Some(crate::doctor::Page::new(Some(row.input.clone())));
                }
                Ok(())
            }
            Action::Notice(message) => {
                self.notice = Some(message);
                Ok(())
            }
            Action::ContinueFetch => {
                // Ask first: it may spend a large share of the yearly calls.
                if let Some(link) = self.intake.resumable.clone() {
                    self.intake.approval = Some(crate::paste::Approval {
                        link,
                        estimate: self.intake.stop_remaining,
                        resume: true,
                    });
                }
                Ok(())
            }
            Action::Pick(pick) => {
                worker::pick(pick, self.sender.clone(), ctx.clone());
                Ok(())
            }
            Action::Diagnose(index) => {
                self.report_done = None;
                if self.diagnosis.is_some() {
                    return Ok(());
                }
                if let Some(row) = self.rows.get(index) {
                    let mut wizard =
                        crate::diagnose::Wizard::new(row.input.clone(), self.options.clone());
                    wizard.top = self.header_bottom + theme::SPACE_2;
                    wizard.start(ctx);
                    self.diagnosis = Some(wizard);
                }
                Ok(())
            }
            Action::Consent(index) => {
                self.report_done = None;
                self.open_consent(index)
            }
            Action::Private(index, file) => {
                // Back to the steps: the DM step now sends this file, or its saved bundle.
                let attachment = match file {
                    Some(path) => PrivateAttachment {
                        size: std::fs::metadata(&path).ok().map(|meta| meta.len()),
                        path,
                        bundle: true,
                    },
                    None => {
                        let Some(row) = self.rows.get(index) else {
                            return Ok(());
                        };
                        PrivateAttachment {
                            path: row.input.clone(),
                            size: row.size,
                            bundle: false,
                        }
                    }
                };
                self.private_send = Some((index, attachment));
                self.report_row = Some(index);
                self.report_done = None;
                self.reveal_report = true;
                Ok(())
            }
            Action::Report(index) => match index {
                Some(index) => self.report_on_github(index, ctx),
                None => self.github_form(ctx),
            },
            Action::Join => {
                let invite = self.report_policy.policy().invite_url.clone();
                ctx.open_url(egui::OpenUrl::new_tab(invite));
                self.report_done = Some((
                    Step::Join,
                    crate::i18n::text(self.report_locale, crate::i18n::Text::ReportPanelJoinDone),
                ));
                Ok(())
            }
            Action::Dm(index) => match index {
                Some(index) => self.dm_dutchy(index, ctx),
                None => self.dm_general(None, ctx),
            },
            Action::AskAi(index) => {
                self.reveal_ai = true;
                self.ask_ai(index, ctx)
            }
            Action::OpenReport(index) => {
                self.select_report(index);
                self.reveal_report = true;
                ctx.request_repaint();
                Ok(())
            }
            Action::SelectReport(index) => {
                self.select_report(index);
                Ok(())
            }
            Action::CloseAi(index) => {
                self.ai_prompts.remove(&index);
                Ok(())
            }
        }
    }

    /// Makes the report panel about the row at `index`.
    fn select_report(&mut self, index: usize) {
        if self.report_row != Some(index) {
            self.report_done = None;
        }
        self.report_row = Some(index);
    }

    /// The row the report panel is about: the one chosen, else the first that needs attention.
    fn report_index(&self, view: &present::RunView) -> Option<usize> {
        // A stop at the request limit is resumable, not a problem to report.
        let reportable = |index: &usize| {
            self.rows
                .get(*index)
                .is_some_and(|row| row.status != Status::Stopped && !refused_fetch(row))
        };
        self.report_row
            .filter(reportable)
            .or_else(|| Some(view.first_to_show).filter(reportable))
    }

    /// The full report panel in the narrow page, reached by scrolling or the pinned bar.
    /// Numbered steps lead to Discord, with GitHub as the backup and rarer tools under More.
    /// Every row is a fetch Onshape refused (404 or 403): no file came, so nothing to report.
    fn only_refused_fetches(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(refused_fetch)
    }

    fn report_panel(&mut self, ui: &mut egui::Ui, view: &present::RunView) {
        if self.only_refused_fetches() {
            return;
        }
        self.report_heading(ui, view);
        self.report_panel_body(ui, view);
    }

    fn report_heading(&mut self, ui: &mut egui::Ui, view: &present::RunView) {
        let p = *theme::palette(ui);
        let question =
            crate::i18n::text(self.report_locale, crate::i18n::Text::ReportPanelQuestion);
        let heading = ui.label(RichText::new(question).heading().color(p.ink));
        let report = self
            .report_index(view)
            .and_then(|index| self.rows.get(index))
            .and_then(|row| row.report.as_ref());
        heading.context_menu(|ui| {
            if ui
                .add_enabled(
                    report.is_some(),
                    egui::Button::new(crate::i18n::text(
                        self.report_locale,
                        crate::i18n::Text::ReportPanelCopyReport,
                    )),
                )
                .clicked()
            {
                if let Some(report) = report {
                    ui.ctx().copy_text(dutchman::json::full_log(
                        report,
                        &dutchman::batch::line(report),
                    ));
                }
                ui.close();
            }
        });
        self.report_heading_visible = ui.clip_rect().intersects(heading.rect);
        if std::mem::take(&mut self.reveal_report) {
            heading.scroll_to_me(Some(Align::Min));
        }
    }

    fn report_panel_body(&mut self, ui: &mut egui::Ui, view: &present::RunView) {
        use crate::i18n::Text;
        let locale = self.report_locale;
        let t = |text| crate::i18n::text(locale, text);
        let p = *theme::palette(ui);
        let selected = self.report_index(view);
        let attachment = selected.and_then(|index| self.private_attachment(index));
        let busy = self.running() || self.diagnosis.is_some() || self.updater.blocks_conversions();
        let reveal_ai = std::mem::take(&mut self.reveal_ai);
        let mut action = None;
        {
            let row = selected.and_then(|index| self.rows.get(index).map(|row| (index, row)));
            let file = selected
                .and_then(|index| view.files.iter().find(|(at, _)| *at == index))
                .map(|(_, file)| file);
            match row {
                Some((index, row)) if self.rows.len() > 1 => {
                    let mut chosen = index;
                    egui::ComboBox::from_id_salt("report-file")
                        .selected_text(crate::i18n::format(
                            locale,
                            Text::ReportPanelAbout,
                            &[("name", &file_name(&row.input))],
                        ))
                        .show_ui(ui, |ui| {
                            for (at, other) in self.rows.iter().enumerate() {
                                ui.selectable_value(&mut chosen, at, file_name(&other.input));
                            }
                        });
                    if chosen != index {
                        action = Some(Action::SelectReport(chosen));
                    }
                }
                Some((_, row)) => {
                    ui.label(
                        RichText::new(crate::i18n::format(
                            locale,
                            Text::ReportPanelAbout,
                            &[("name", &file_name(&row.input))],
                        ))
                        .small()
                        .color(p.tide),
                    );
                }
                None => {
                    ui.label(
                        RichText::new(t(Text::ReportPanelNoFileIntro))
                            .small()
                            .color(p.tide),
                    );
                }
            }
            if let Some(attachment) = attachment.as_ref().filter(|file| file.bundle) {
                ui.label(
                    RichText::new(crate::i18n::format(
                        locale,
                        Text::ReportPanelPrivateAttachment,
                        &[("name", &file_name(&attachment.path))],
                    ))
                    .small()
                    .color(p.tide),
                );
            }
            let policy = self.report_policy.policy();
            let report = row.and_then(|(_, row)| row.report.as_ref());
            let steps = row.and_then(|(_, row)| {
                let report = row.report.as_ref()?;
                Some(present::SendSteps::new(
                    policy,
                    attachment.as_ref().and_then(|file| file.size),
                    report,
                    present::Surface::Desktop,
                ))
            });
            let unfinished = row
                .is_some_and(|(_, row)| matches!(row.status, Status::Waiting | Status::Converting));
            let intro = match &steps {
                Some(steps) => Some(crate::i18n::result_text(&steps.intro)),
                None if unfinished => Some(t(Text::ReportPanelRunningIntro).to_owned()),
                None => None,
            };
            if let Some(intro) = intro {
                ui.label(RichText::new(intro).color(p.ink));
            }
            let done = |step: Step| {
                self.report_done
                    .filter(|(taken, _)| *taken == step)
                    .map(|(_, text)| text)
            };
            let step_card = !row.is_some_and(|(_, row)| captured_step(ui.ctx(), &row.input))
                && match (&steps, row) {
                    (Some(steps), _) => steps.step_card,
                    (None, Some((_, row))) => !is_step(&row.input),
                    (None, None) => true,
                };
            let mut cards = vec![
                report_panel::Card {
                    title: present::SEND_JOIN_TITLE,
                    button: Some((present::SEND_JOIN_BUTTON, Step::Join)),
                    hint: present::SEND_JOIN_NOTE,
                    done: done(Step::Join),
                },
                report_panel::Card {
                    title: present::SEND_DM_TITLE,
                    button: Some((present::SEND_DM_BUTTON, Step::Dm)),
                    hint: steps
                        .as_ref()
                        .map_or(t(Text::ReportPanelDmGeneral), |steps| {
                            steps.dm_text.as_str()
                        }),
                    done: done(Step::Dm),
                },
            ];
            if step_card {
                cards.push(report_panel::Card {
                    title: steps
                        .as_ref()
                        .map_or(present::SEND_STEP_TITLE, |steps| steps.step_title.as_str()),
                    button: None,
                    hint: steps
                        .as_ref()
                        .and_then(|steps| steps.step_note)
                        .unwrap_or(t(Text::ReportPanelStepHint)),
                    done: None,
                });
            }
            match report_panel::cards(ui, &p, selected, &cards) {
                Some(Step::Join) => action = Some(Action::Join),
                Some(Step::Dm) => action = Some(Action::Dm(selected)),
                Some(Step::Github) | None => {}
            }
            let mut show_wait_hint = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(t(Text::ReportPanelNotOnDiscord))
                        .small()
                        .color(p.tide),
                );
                if ui
                    .button(present::REPORT_BUTTON)
                    .on_hover_text(present::REPORT_HELP)
                    .clicked()
                {
                    action = Some(Action::Report(selected.filter(|_| report.is_some())));
                }
                if let Some((index, _)) = row {
                    let ready = report.is_some() && file.is_some_and(|file| file.can_report);
                    let button = ui.add_enabled(
                        ready && !busy,
                        egui::Button::new(t(Text::ReportPanelCloudReport)),
                    );
                    if !ready || busy {
                        button.on_disabled_hover_text(t(Text::ReportPanelCloudReportWait));
                        show_wait_hint = !ready;
                    } else if button.clicked() {
                        action = Some(Action::Consent(index));
                    }
                }
            });
            if show_wait_hint {
                // Its own line under the buttons, so it never wraps beside them.
                ui.add(
                    egui::Label::new(
                        RichText::new(t(Text::ReportPanelCloudReportWait))
                            .small()
                            .color(p.tide),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend),
                );
            }
            if let Some(text) = done(Step::Github) {
                ui.label(RichText::new(text).small().strong().color(p.ink));
            }
            if let (Some((index, row)), Some(file)) = (row, file) {
                if row.report.is_some() {
                    egui::CollapsingHeader::new(t(Text::ReportPanelMore))
                        .id_salt(("report-more", index, &row.input))
                        .show(ui, |ui| {
                            if row.output.is_some() {
                                if let Some(chosen) =
                                    ask_ai_ui(ui, index, self.ai_prompts.get(&index), reveal_ai)
                                {
                                    action = Some(chosen);
                                }
                            }
                            if file.error.is_some()
                                && ui
                                    .add_enabled(
                                        !busy,
                                        egui::Button::new(crate::i18n::current_text(
                                            crate::i18n::Text::DiagnoseTitle,
                                        )),
                                    )
                                    .clicked()
                            {
                                action = Some(Action::Diagnose(index));
                            }
                        });
                }
            }
        }
        // The anonymous review opens in the panel, under its steps, never in another window.
        if self
            .consent
            .card
            .as_ref()
            .is_some_and(|card| Some(card.row) == selected)
        {
            ui.separator();
            if let Some(chosen) = self.consent.ui(ui) {
                action = Some(match chosen {
                    crate::report_consent::Action::Private(index, file) => {
                        Action::Private(index, file)
                    }
                    crate::report_consent::Action::Github(index) => Action::Report(Some(index)),
                });
            }
        }
        if let Some(action) = action {
            self.notice = None;
            if let Err(err) = self.act(action, ui.ctx()) {
                self.notice = Some(err);
            }
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let mut settings = saved_choices(&self.options, self.custom);
        if let Some(object) = settings.as_object_mut() {
            object.insert(
                "onshape_min_interval".into(),
                serde_json::json!(self.onshape.min_interval),
            );
            object.insert(
                "onshape_assembly_step".into(),
                serde_json::json!(self.onshape.assembly_step),
            );
            object.insert(
                crate::onshape::KEYS_SAVED_KEY.into(),
                serde_json::json!(self.onshape.keys_marker()),
            );
            object.insert("report_ids".into(), serde_json::json!(self.consent.ids));
            object.insert("update".into(), self.updater.saved());
            object.insert("report_policy".into(), self.report_policy.saved());
            if let Some(log) = &self.dismissed_unfinished {
                object.insert(
                    DISMISSED_UNFINISHED_KEY.into(),
                    serde_json::json!(log.display().to_string()),
                );
            }
            if let Some(cli) = &self.options.solidcraft {
                object.insert(
                    SOLIDCRAFT_CLI_KEY.into(),
                    serde_json::json!(cli.display().to_string()),
                );
            }
        }
        storage.set_string(SETTINGS_KEY, settings.to_string());
        // From now on a saved window size is kept as it is (see `forget_one_column_window`).
        storage.set_string(crate::WINDOW_LAYOUT_KEY, crate::WINDOW_LAYOUT.into());
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let paths = self
            .design_inbox
            .as_ref()
            .map(|inbox| inbox.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for path in paths {
            if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".link.json"))
            {
                self.fetch_again(&path, ctx);
            } else if !path.as_os_str().is_empty() {
                self.open_sent_design(path);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.design_inbox.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.fit_window(ctx);
        self.ui(ctx);
        let action = self.sent_design.as_mut().and_then(|design| design.ui(ctx));
        if let Some(action) = action {
            if let Some(design) = self.sent_design.take() {
                match action {
                    crate::send_to_app::Action::Close => {}
                    crate::send_to_app::Action::FetchAgain => {
                        if let Some(entry) = design.entry {
                            self.fetch_again(&entry.record, ctx);
                        }
                    }
                    crate::send_to_app::Action::Options => {
                        if let Some(entry) = design.entry {
                            match crate::send_to_app::original_options(&entry) {
                                Ok(options) => {
                                    self.options = options;
                                    self.custom = true;
                                    self.inputs = vec![entry.source];
                                    self.out_dir = entry.output.parent().map(Path::to_path_buf);
                                    self.output_expanded = true;
                                }
                                Err(why) => self.notice = Some(why),
                            }
                        }
                    }
                    crate::send_to_app::Action::Report => {
                        let source = design.entry.as_ref().map(|e| e.source.clone());
                        let index = self.rows.len();
                        self.rows.push(Row {
                            input: source.clone().unwrap_or_else(|| design.path.clone()),
                            output: Some(design.path.clone()), status: Status::Converted,
                            progress: None, job: None, size: None,
                            report: Some(serde_json::json!({"schema": "dutchman.convert/1", "ok": true, "mode": "import", "input": {"path": source.as_ref().unwrap_or(&design.path)}, "output": {"path": design.path}, "losses": []})),
                        });
                        self.select_report(index);
                        match crate::send_to_app::report_bundle(&design.path, source.as_deref()) {
                            Ok((folder, path)) => {
                                self.private_send = Some((
                                    index,
                                    PrivateAttachment {
                                        size: std::fs::metadata(&path).ok().map(|m| m.len()),
                                        path,
                                        bundle: true,
                                    },
                                ));
                                self.sent_report_bundle = Some(folder);
                            }
                            Err(why) => {
                                self.notice = Some(why);
                            }
                        }
                        self.reveal_report = true;
                    }
                }
            }
        }
    }
}

enum Action {
    Variant(usize, String),
    /// Show this message.
    Notice(String),
    Diagnose(usize),
    Check(usize),
    Open(PathBuf),
    Reveal(PathBuf),
    /// Open Dutchman Sync, keeping the first folder converted into the second.
    KeepUpToDate(PathBuf, PathBuf),
    ReplaceResult(usize, PathBuf),
    RenameResult(usize),
    Pick(Pick),
    Consent(usize),
    /// Send the row's file privately on Discord, or the saved bundle given.
    Private(usize, Option<PathBuf>),
    /// Open the GitHub issue form about the row's file, filled in; the empty form without one.
    Report(Option<usize>),
    /// Open the Discord invite.
    Join,
    /// Copy the message about the row's file, or a general one, and open Dutchy's DM.
    Dm(Option<usize>),
    /// Copy the AI prompt for the row and show it in the report panel.
    AskAi(usize),
    /// Close the row's AI prompt.
    CloseAi(usize),
    /// Choose the row's file in the report panel and bring the panel into view.
    OpenReport(usize),
    /// Choose the row's file in the report panel.
    SelectReport(usize),
    /// Carry on an Onshape fetch that stopped at the request limit.
    ContinueFetch,
    SaveStep(PathBuf),
}

/// Completed designs with missing history or degraded content need review.
fn result_colour(p: &Palette, report: Option<&Value>, view: &FileView) -> egui::Color32 {
    let needs_review = report.is_some_and(|report| {
        !dutchman::tool_library::is_report(report)
            && !present::is_board_report(report)
            && report.get("mode").and_then(Value::as_str) != Some("history")
    }) || view
        .losses
        .iter()
        .any(|group| matches!(group.level.as_str(), "Degraded" | "Dropped"))
        || view
            .components
            .iter()
            .any(|component| component.severity_rank < 2);
    match view.status {
        present::Status::Incomplete | present::Status::Flattened => p.lantern_text,
        present::Status::Converted | present::Status::ConvertedWithLosses if needs_review => {
            p.lantern_text
        }
        present::Status::Converted | present::Status::ConvertedWithLosses => p.spectre,
        present::Status::Stopped | present::Status::NotSupported => p.lantern_text,
        present::Status::Failed => p.danger,
        _ => p.tide,
    }
}

fn captured_step(ctx: &egui::Context, input: &Path) -> bool {
    if !crate::onshape::is_bundle(input) {
        return false;
    }
    let key = egui::Id::new((
        "captured-step",
        input,
        std::fs::metadata(input).and_then(|m| m.modified()).ok(),
    ));
    ctx.data_mut(|data| {
        if let Some(found) = data.get_temp::<bool>(key) {
            return found;
        }
        let found = crate::onshape::step_bytes(input).is_ok_and(|bytes| bytes.is_some());
        data.insert_temp(key, found);
        found
    })
}

/// One file's result: its status, what was written, and its losses.
#[allow(clippy::too_many_arguments)]
fn row_ui(
    ui: &mut egui::Ui,
    p: &Palette,
    index: usize,
    row: &Row,
    view: &FileView,
    has_app: bool,
    running: bool,
    log: Option<(&Path, bool)>,
    files_total: usize,
    locale: crate::i18n::Locale,
) -> Option<Action> {
    ui.spacing_mut().item_spacing = egui::Vec2::splat(theme::SPACE_2);
    let mut action = None;
    let colour = result_colour(p, row.report.as_ref(), view);
    let word = crate::i18n::status_word(view.status_word);
    let word = word.as_str();
    let output = row
        .output
        .as_ref()
        .filter(|_| row.status == Status::Converted);
    let is_macro = output.is_some_and(|output| {
        output
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("FCMacro"))
    });
    // The title has its own full-width line and wraps rather than elides.
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(word).heading().color(colour));
        ui.add(egui::Label::new(RichText::new(&view.name).heading()).wrap())
            .on_hover_text(display(&row.input));
    });
    if let Some(headline) = row
        .report
        .as_ref()
        .and_then(present::linked_components_headline)
    {
        ui.label(RichText::new(headline).strong().color(p.ink));
    }
    let stopped = row.status == Status::Stopped;
    let tool_library = row
        .report
        .as_ref()
        .is_some_and(dutchman::tool_library::is_report);
    // A tool library has no design to open and no STEP to match, and nor does a drawing.
    let drawing = view.status == present::Status::NotSupported;
    let captured_step = captured_step(ui.ctx(), &row.input);
    let step_button = !captured_step
        && !running
        && row.report.is_some()
        && !stopped
        && !tool_library
        && !drawing
        && !refused_fetch(row)
        && !row.report.as_ref().is_some_and(present::is_board_report);
    let bundle =
        crate::onshape::is_bundle(&row.input) && row.input.is_file() && row.report.is_some();
    if output.is_some() || step_button || bundle {
        // One row of buttons under it.
        theme::control_row(ui, |ui| {
            if let Some(output) = output {
                if is_macro || tool_library {
                    if ui
                        .button(crate::i18n::current_text(crate::i18n::Text::ShowInFolder))
                        .clicked()
                    {
                        action = Some(Action::Reveal(output.clone()));
                    }
                    if is_macro {
                        ui.label(crate::i18n::current_text(
                            crate::i18n::Text::RunMacroInFreeCAD,
                        ))
                        .on_hover_text(crate::i18n::current_text(
                            crate::i18n::Text::InFreeCADChooseMacroMacrosExecute,
                        ));
                    }
                } else {
                    let open = ui.button(crate::i18n::current_text(
                        crate::i18n::Text::OpenInSolidCraft,
                    ));
                    let open = if has_app {
                        open
                    } else {
                        open.on_hover_text(crate::i18n::format(
                            crate::i18n::current_locale(),
                            crate::i18n::Text::OpensWithTheSystemSAppFor,
                            &[("a0", platform::APP_ENV)],
                        ))
                    };
                    if open.clicked() {
                        action = Some(Action::Open(output.clone()));
                    }
                    if ui
                        .button(crate::i18n::current_text(crate::i18n::Text::ShowInFolder))
                        .clicked()
                    {
                        action = Some(Action::Reveal(output.clone()));
                    }
                }
            }
            if !running {
                if let Some(original) = row.job.as_ref().and_then(|job| job.requested.as_ref()) {
                    if ui
                        .button(crate::i18n::current_text(
                            crate::i18n::Text::ReplaceTheOriginal,
                        ))
                        .clicked()
                    {
                        action = Some(Action::ReplaceResult(index, original.clone()));
                    }
                    if ui
                        .button(crate::i18n::current_text(crate::i18n::Text::Rename))
                        .clicked()
                    {
                        action = Some(Action::RenameResult(index));
                    }
                }
            }
            if bundle {
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::ShowBundle))
                    .clicked()
                {
                    action = Some(Action::Reveal(row.input.clone()));
                }
                // Cache availability, not the potentially large attachment, between frames.
                let key = egui::Id::new((
                    "onshape-step",
                    &row.input,
                    std::fs::metadata(&row.input)
                        .and_then(|m| m.modified())
                        .ok(),
                ));
                let available = ui.ctx().data_mut(|data| {
                    if let Some(value) = data.get_temp::<Result<bool, String>>(key) {
                        return value;
                    }
                    let value = crate::onshape::step_bytes(&row.input).map(|bytes| bytes.is_some());
                    data.insert_temp(key, value.clone());
                    value
                });
                match available {
                    Ok(true) => {
                        if ui
                            .add_enabled(
                                !running,
                                egui::Button::new(crate::i18n::text(
                                    locale,
                                    crate::i18n::Text::OnshapeSaveStep,
                                )),
                            )
                            .clicked()
                        {
                            action = Some(Action::SaveStep(row.input.clone()));
                        }
                    }
                    Ok(false) => {
                        ui.add_enabled(
                            false,
                            egui::Button::new(crate::i18n::text(
                                locale,
                                crate::i18n::Text::OnshapeSaveStep,
                            )),
                        )
                        .on_disabled_hover_text(crate::i18n::text(
                            locale,
                            crate::i18n::Text::OnshapeNoStep,
                        ));
                    }
                    Err(reason) => {
                        ui.add_enabled(
                            false,
                            egui::Button::new(crate::i18n::text(
                                locale,
                                crate::i18n::Text::OnshapeSaveStep,
                            )),
                        )
                        .on_disabled_hover_text(reason);
                    }
                }
                if ui
                    .add_enabled(
                        !running,
                        egui::Button::new(crate::i18n::current_text(
                            crate::i18n::Text::SendToDutchman,
                        )),
                    )
                    .clicked()
                {
                    action = Some(Action::Consent(index));
                }
            }
            if step_button
                && ui
                    .button(crate::i18n::current_text(
                        crate::i18n::Text::DoctorAddMatchingStep,
                    ))
                    .clicked()
            {
                action = Some(Action::Check(index));
            }
        });
    }
    if row.status == Status::Converting {
        if let Some(event) = &row.progress {
            ui.horizontal_wrapped(|ui| {
                if event.assembly.is_none() {
                    ui.label(dutchman_core::progress_words::counts(
                        event.designs_read,
                        event.designs_total,
                    ));
                }
                ui.label(
                    RichText::new(dutchman_core::progress_words::total_elapsed(
                        event.elapsed_ms,
                    ))
                    .small()
                    .color(p.tide),
                );
            });
            ui.scope(|ui| {
                ui.visuals_mut().extreme_bg_color = p.surface_2;
                if let Some(job) = event.job.as_ref().filter(|_| event.assembly.is_some()) {
                    ui.label(crate::i18n::format(
                        crate::i18n::current_locale(),
                        crate::i18n::Text::JobFileOfDesignOf,
                        &[
                            ("a0", &(index.saturating_add(1)).to_string()),
                            ("a1", &(files_total).to_string()),
                            ("a2", &(job.done).to_string()),
                            ("a3", &(job.total).to_string()),
                        ],
                    ));
                    ui.add(
                        egui::ProgressBar::new(
                            (if job.work_total == 0 {
                                1.0
                            } else {
                                job.work_done as f32 / job.work_total as f32
                            })
                            .clamp(0.0, 0.95),
                        )
                        .desired_width(ui.available_width()),
                    );
                }
                if let Some(a) = &event.assembly {
                    ui.label(crate::i18n::format(
                        crate::i18n::current_locale(),
                        crate::i18n::Text::AssemblyOfParts,
                        &[
                            ("a0", &a.name),
                            ("a1", &(a.done).to_string()),
                            ("a2", &(a.total).to_string()),
                        ],
                    ));
                    ui.add(
                        egui::ProgressBar::new(
                            (if a.total == 0 {
                                1.0
                            } else {
                                a.done as f32 / a.total as f32
                            })
                            .clamp(0.0, 0.95),
                        )
                        .desired_width(ui.available_width()),
                    );
                }
            });
            if let Some(feature) = event.feature_line() {
                if event.assembly.is_some() {
                    let name = event
                        .running
                        .as_ref()
                        .and_then(|s| s.name.as_deref())
                        .unwrap_or("Part");
                    ui.label(crate::i18n::format(
                        crate::i18n::current_locale(),
                        crate::i18n::Text::Part,
                        &[("name", name), ("feature", &(feature).to_string())],
                    ));
                } else {
                    ui.label(feature);
                }
            }
            if let Some(note) = event.measured_note() {
                ui.label(RichText::new(note).small().color(p.tide));
            }
            let progress = event
                .running
                .as_ref()
                .and_then(|step| step.feature.as_ref())
                .filter(|feature| feature.total > 0)
                .map(|feature| (feature.index, feature.total))
                .or_else(|| {
                    event
                        .designs_total
                        .filter(|total| *total > 0)
                        .map(|total| (event.designs_read, total))
                });
            if let Some((current, total)) = progress {
                ui.scope(|ui| {
                    ui.visuals_mut().extreme_bg_color = p.surface_2;
                    ui.add(
                        egui::ProgressBar::new((current as f32 / total as f32).clamp(0.0, 0.95))
                            .desired_width(ui.available_width()),
                    );
                });
            } else {
                ui.add(egui::Spinner::new().size(14.0).color(p.lantern));
            }
            if event.assembly.is_some() && event.feature_line().is_some() {
                if let Some(step) = &event.running {
                    ui.label(crate::i18n::check_text(
                        &dutchman_core::progress_words::running_without_name(step),
                    ));
                } else {
                    ui.label(crate::i18n::check_text(&event.running_line()));
                }
            } else {
                ui.label(crate::i18n::check_text(&event.running_line()));
            }
        } else {
            ui.add(egui::Spinner::new().size(14.0).color(p.lantern));
        }
    }
    if row.status != Status::Converting && !refused_fetch(row) {
        if let Some(status) = &view.capability {
            ui.label(crate::i18n::format_line(status));
        }
    }
    if let Some(text) = &view.missing_summary {
        missing_ui(ui, p, text);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!running && row.job.is_some(), |ui| {
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::SearchAFolder))
                    .clicked()
                {
                    action = Some(Action::Pick(Pick::SearchFolder(index)));
                }
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::FindAFile))
                    .clicked()
                {
                    action = Some(Action::Pick(Pick::SearchFile(index)));
                }
            });
        });
    }
    if let Some(message) = view.error.as_ref().filter(|_| stopped) {
        // Resumable, so only the plain explanation: no log, no problem report.
        text_with_links(ui, message, p.lantern_text);
        return action;
    }
    if let Some(message) = &view.error {
        // A drawing that is not read yet is not a failure: its note is in the warning color.
        let color = if view.status == present::Status::NotSupported {
            p.lantern_text
        } else {
            p.danger
        };
        text_with_links(ui, &crate::i18n::result_text(message), color);
        if let Some((path, ready)) = log {
            if let Err(message) = platform::log_controls(ui, path, ready) {
                action = Some(Action::Notice(message));
            }
        }
        if row.report.is_some() && !refused_fetch(row) && report_this_file(ui) {
            action = Some(Action::OpenReport(index));
        }
        return action;
    }
    if let Some((path, ready)) = log {
        if let Err(message) = platform::log_controls(ui, path, ready) {
            action = Some(Action::Notice(message));
        }
    }
    if row.status == Status::Converted && row.report.is_some() {
        if let Some(output) = row.output.as_deref().map(display) {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("→ {output}"))
                        .monospace()
                        .color(p.tide),
                )
                .truncate(),
            )
            .on_hover_text(output);
        }
        let outcome_text = row
            .report
            .as_ref()
            .filter(|r| present::linked_components_headline(r).is_some())
            .and_then(dutchman::json::missing_links_message)
            .map(|message| view.outcome.replace(&message, ""))
            .unwrap_or_else(|| view.outcome.clone());
        let (outcome, history) = outcome_and_history(&outcome_text, row.report.as_ref());
        if let Some(outcome) = row
            .report
            .as_ref()
            .and_then(|r| present::board_model_text_with(r, &crate::i18n::board_text))
        {
            for (line_index, line) in outcome.lines().enumerate() {
                if let Some(part) = line.strip_prefix("    ") {
                    ui.indent(("board_model_part", index, line_index), |ui| {
                        ui.label(RichText::new(part).color(p.ink));
                    });
                } else {
                    ui.label(RichText::new(line).color(p.ink));
                }
            }
        } else {
            ui.label(RichText::new(crate::i18n::result_text(&outcome)).color(p.ink));
        }
        if row
            .report
            .as_ref()
            .is_some_and(present::board_models_need_folder)
            && ui
                .add_enabled(
                    !running,
                    egui::Button::new(crate::i18n::board_text("Choose a 3D models folder…")),
                )
                .clicked()
        {
            action = Some(Action::Pick(Pick::Models(Some(index))));
        }
        if let Some(meaning) = &view.unverified_note {
            ui.label(RichText::new(meaning.as_str()).small().color(p.tide));
        }
        for loss in history {
            ui.label(RichText::new(loss).color(p.tide));
        }
        if let Some(summary) = &view.assembly {
            let colour = if view.incomplete { p.danger } else { p.tide };
            ui.label(RichText::new(summary).color(colour));
            for cause in &view.assembly_causes {
                ui.label(RichText::new(cause).small().color(p.ink));
            }
        }
        if !view.components.is_empty() {
            let components = &view.components;
            egui::CollapsingHeader::new(
                RichText::new(crate::i18n::result_summary(&view.loss_summary)).color(p.tide),
            )
            .id_salt(("losses", index))
            .show(ui, |ui| {
                // One component: its losses. Several: each in its own section, most that
                // matters first.
                if let [only] = components.as_slice() {
                    for loss in &only.lines {
                        loss_line(ui, p, loss);
                    }
                    return;
                }
                for (n, component) in components.iter().enumerate() {
                    let colour = match component.severity_rank {
                        0 => p.danger,
                        1 => p.lantern_text,
                        _ => p.tide,
                    };
                    egui::CollapsingHeader::new(wrapped_heading(ui, &component.heading, colour))
                        .id_salt(("component", index, n))
                        .show(ui, |ui| {
                            for loss in &component.lines {
                                loss_line(ui, p, loss);
                            }
                        });
                }
            });
        }
        if !view.details.is_empty() {
            // The raw subject, code and message of the notes above that lead with a plain
            // sentence. Notes that change nothing are only in the saved full log.
            egui::CollapsingHeader::new(
                RichText::new(crate::i18n::board_text("Details")).color(p.tide),
            )
            .id_salt(("details", index))
            .show(ui, |ui| {
                for loss in &view.details {
                    loss_line(ui, p, loss);
                }
            });
        }
        if !view.developer_details.is_empty() {
            egui::CollapsingHeader::new(format!(
                "{} ({})",
                crate::i18n::board_text("Developer details"),
                view.developer_details.len()
            ))
            .id_salt(("developer-details", index))
            .default_open(false)
            .show(ui, |ui| {
                for loss in &view.developer_details {
                    loss_line(ui, p, loss);
                }
            });
        }
        theme::control_row(ui, |ui| {
            if view.has_log
                && ui
                    .button(crate::i18n::current_text(crate::i18n::Text::SaveTheFullLog))
                    .clicked()
            {
                action = Some(Action::Pick(Pick::SaveLog(index)));
            }
            // Every finished file has the way to report it, whatever the card says: Dutchman
            // never decides for you that a result has no problem.
            if !refused_fetch(row) && report_this_file(ui) {
                action = Some(Action::OpenReport(index));
            }
        });
    }
    action
}

/// The short, fill-in-the-blanks prompt for the user's AI assistant. Everything else it needs is
/// in the saved report, the run's log and the guidance bundled beside the app.
fn ai_prompt(
    input: &Path,
    output: &Path,
    converted: bool,
    log: Option<&Path>,
) -> Result<String, String> {
    let input = std::path::absolute(input).map_err(|err| err.to_string())?;
    let output = std::path::absolute(output).map_err(|err| err.to_string())?;
    let report = dutchman::saved_report::path(&output, converted);
    let executable = std::env::current_exe().map_err(|err| {
        format!(
            "Could not locate dutchman beside the app: {err}. Check where Dutchman is installed."
        )
    })?;
    let app_folder = executable
        .parent()
        .ok_or("Could not locate the app's folder. Check where Dutchman is installed.")?;
    // A macOS app bundle keeps its guidance in Resources.
    let agents = [
        app_folder.join("AGENTS.md"),
        app_folder.join("..").join("Resources").join("AGENTS.md"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .map_or_else(
        || agents_url(dutchman::BUILD_VERSION),
        |path| path.display().to_string(),
    );
    let mut text = String::from("Help me with a Dutchman conversion.");
    text.push_str(&format!(" Original file: {}.", input.display()));
    if converted {
        text.push_str(&format!(" Converted design: {}.", output.display()));
    }
    text.push_str(&format!(
        " Dutchman saved the full conversion report at {}",
        report.display()
    ));
    match log {
        Some(log) => text.push_str(&format!(
            " and its log at {}.",
            std::path::absolute(log)
                .unwrap_or_else(|_| log.to_path_buf())
                .display()
        )),
        None => text.push('.'),
    }
    text.push_str(&format!(
        " Start by running `dutchman investigate` on the original file, as {agents} explains, then explain its summary.md to me. Don't send any files anywhere without asking me."
    ));
    Ok(text)
}

/// Where the installed guide is read when it is not beside the app, as in a source build: the
/// copy at this build's own version, so the instructions match the app. A release links its
/// tag (`v0.2.7`); a nightly (`0.2.8-nightly.abc1234`) links the commit it was built from.
pub fn agents_url(version: &str) -> String {
    let rev = match version.split_once("-nightly.") {
        Some((_, commit)) if !commit.is_empty() => commit.to_owned(),
        _ => format!("v{version}"),
    };
    format!("https://github.com/dutchman-cad/dutchman/blob/{rev}/assets/install/AGENTS.md")
}

/// The docs section the footer's **More** link opens, at this build's own version.
pub fn footer_docs_url(version: &str) -> String {
    let rev = match version.split_once("-nightly.") {
        Some((_, commit)) if !commit.is_empty() => commit.to_owned(),
        _ => format!("v{version}"),
    };
    format!("https://github.com/dutchman-cad/dutchman/blob/{rev}/docs/desktop.md#provided-as-is-and-your-files")
}

/// How long "Copied" shows before the button looks as it did.
const COPIED_FOR: std::time::Duration = std::time::Duration::from_secs(2);

/// The prompt shown on a result card after **Ask your AI about this file**.
struct AiPrompt {
    text: String,
    /// Egui time when it was last copied, shared with the repaint/animation clock.
    copied: f64,
}

/// **Ask your AI about this file**: always copies, and the prompt it copied stays open under the
/// button, with a Copy button, until closed or the card is replaced.
fn ask_ai_ui(
    ui: &mut egui::Ui,
    index: usize,
    ai: Option<&AiPrompt>,
    reveal: bool,
) -> Option<Action> {
    // Status labels elsewhere in the panel can disappear between an AccessKit action
    // being queued and delivered. Keep these targets independent of those automatic IDs.
    ui.scope_builder(egui::UiBuilder::new().id(("ask-ai-actions", index)), |ui| {
        let mut action = None;
        if ui
            .button(crate::i18n::current_text(
                crate::i18n::Text::AskYourAIAboutThisFile,
            ))
            .clicked()
        {
            action = Some(Action::AskAi(index));
        }
        ai_prompt_ui(ui, index, ai, reveal).or(action)
    })
    .inner
}

/// Lines of the prompt box shown at once; the rest scrolls inside it.
const AI_PROMPT_LINES: f32 = 5.0;

/// The copied prompt under the button, with "Copied" for a moment after a copy.
fn ai_prompt_ui(
    ui: &mut egui::Ui,
    index: usize,
    ai: Option<&AiPrompt>,
    reveal: bool,
) -> Option<Action> {
    let mut action = None;
    let Some(ai) = ai else {
        return action;
    };
    let elapsed = ui.input(|input| input.time) - ai.copied;
    if let Ok(left) = std::time::Duration::try_from_secs_f64(COPIED_FOR.as_secs_f64() - elapsed) {
        ui.label(crate::i18n::current_text(
            crate::i18n::Text::CopiedPasteItIntoYourAIAssistant,
        ));
        ui.ctx().request_repaint_after(left);
    }
    let mut text = ai.text.as_str();
    // At most about five lines tall, scrolling inside, so the card still fits the window.
    let line = ui.text_style_height(&egui::TextStyle::Monospace);
    ScrollArea::vertical()
        .id_salt(("ask-ai-scroll", index))
        .max_height(line * AI_PROMPT_LINES + 8.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .id_salt(("ask-ai-text", index)),
            );
        });
    // The temporary Copied label above must not change the Copy and Close targets.
    let buttons = ui.scope_builder(
        egui::UiBuilder::new().id(("ask-ai-prompt-actions", index)),
        |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::Copy))
                    .clicked()
                {
                    action = Some(Action::AskAi(index));
                }
                if ui
                    .button(crate::i18n::current_text(crate::i18n::Text::UpdatesClose))
                    .clicked()
                {
                    action = Some(Action::CloseAi(index));
                }
            });
        },
    );
    // Just copied: bring the prompt and its buttons into view.
    if reveal {
        buttons.response.scroll_to_me(None);
    }
    action
}

/// Whether the file at `path` is a STEP file, which needs no STEP export beside it.
fn is_step(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
}

/// A folder that replaces the platform diagnostics folder for every app created after it is
/// set, for tests (which must neither fill, prune nor read the real folder) and embedding.
static DIAGNOSTICS_FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keeps run logs under `folder` instead of the platform diagnostics folder, for every app
/// created afterwards, and reads unfinished runs from there. Only the first call counts.
pub fn set_diagnostics_folder(folder: PathBuf) {
    let _ = DIAGNOSTICS_FOLDER.set(folder);
}

/// The unfinished run log the launch notice offers, from this process's diagnostics folder.
/// Where the log of the unfinished run last dismissed is remembered in the settings.
const DISMISSED_UNFINISHED_KEY: &str = "dismissed_unfinished";

/// The unfinished run's log, unless that is the one already dismissed: a later unfinished run
/// has its own log, and shows its notice.
fn undismissed(found: Option<PathBuf>, dismissed: Option<&Path>) -> Option<PathBuf> {
    found.filter(|log| Some(log.as_path()) != dismissed)
}

fn unfinished_diagnostic(folder: Option<&Path>) -> Option<PathBuf> {
    match folder {
        Some(folder) => dutchman::diagnostics::unfinished_log_in(folder),
        None => dutchman::diagnostics::unfinished_default_log(),
    }
}

/// Tests keep their run logs in a folder of their own, so that they neither fill nor prune
/// the real diagnostics folder.
fn test_diagnostics_folder() -> Option<PathBuf> {
    if let Some(folder) = DIAGNOSTICS_FOLDER.get() {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return Some(folder.join(format!("app-{n}")));
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return Some(std::env::temp_dir().join(format!(
            "dutchman-gui-test-diagnostics-{}-{n}",
            std::process::id()
        )));
    }
    #[allow(unreachable_code)]
    None
}

/// Whether Onshape refused the linked document (404 or 403), so no file was fetched.
fn refused_fetch(row: &Row) -> bool {
    row.report
        .as_ref()
        .and_then(|report| report.get("refused_fetch"))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}

/// The card's way into the "Is there a problem?" panel for its file.
fn report_this_file(ui: &mut egui::Ui) -> bool {
    let p = *theme::palette(ui);
    ui.add(
        egui::Button::new(
            RichText::new(crate::i18n::result_text(REPORT_THIS_FILE))
                .strong()
                .color(p.spectre),
        )
        .fill(p.surface_2)
        .stroke(Stroke::new(1.0_f32, p.spectre))
        .min_size(egui::vec2(0.0, theme::control_height(ui))),
    )
    .on_hover_text(crate::i18n::current_text(
        crate::i18n::Text::ChooseThisFileInIsThereA,
    ))
    .clicked()
}

/// The button on every finished card that chooses its file in the report panel.
pub const REPORT_THIS_FILE: &str = "Report this file…";

/// `text` in `color`, with each web address in it as a link that opens it.
fn text_with_links(ui: &mut egui::Ui, text: &str, colour: egui::Color32) {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("https://") {
        let before = rest.get(..at).unwrap_or_default();
        let from = rest.get(at..).unwrap_or_default();
        let end = from.find(char::is_whitespace).unwrap_or(from.len());
        // A sentence's closing punctuation is not part of the address.
        let url = from
            .get(..end)
            .unwrap_or_default()
            .trim_end_matches(['.', ',', ';', ':', ')']);
        parts.push((before, None));
        parts.push(("", Some(url)));
        rest = from.get(url.len()..).unwrap_or_default();
    }
    if parts.is_empty() {
        ui.label(RichText::new(text).color(colour));
        return;
    }
    parts.push((rest, None));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (words, url) in parts {
            match url {
                Some(url) => {
                    ui.hyperlink_to(url, url);
                }
                None if !words.is_empty() => {
                    ui.label(RichText::new(words).color(colour));
                }
                None => {}
            }
        }
    });
}

/// A collapsing header's title that wraps within the card instead of running past its edge.
fn wrapped_heading(ui: &egui::Ui, text: &str, colour: egui::Color32) -> egui::WidgetText {
    let width = (ui.available_width() - ui.spacing().indent - theme::SPACE_2).max(40.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout(text.to_owned(), font, colour, width);
    egui::WidgetText::Galley(galley)
}

/// History decisions must be visible even while the full loss log is collapsed.
/// Whether the window is wide enough for the main screen's two columns.
fn is_wide(ui: &egui::Ui) -> bool {
    ui.ctx().content_rect().width() >= crate::WIDE_BREAKPOINT
}

/// The outcome line and the history notes under it, saying each thing once: a design
/// without history names why in the outcome line, not again in a note under it.
fn outcome_and_history<'a>(outcome: &str, report: Option<&'a Value>) -> (String, Vec<&'a str>) {
    let mut notes = history_info(report);
    let Some(rest) = outcome.strip_prefix("Geometry without history") else {
        return (outcome.to_owned(), notes);
    };
    let reason = notes
        .iter()
        .position(|note| note.starts_with("flattened: "))
        .map(|at| notes.remove(at)["flattened: ".len()..].to_owned());
    notes.retain(|note| !note.starts_with("flattened: "));
    let outcome = match (rest.strip_prefix('.'), reason) {
        (Some(after), Some(reason)) => format!("Geometry without history: {reason}.{after}"),
        _ => outcome.to_owned(),
    };
    (outcome, notes)
}

fn history_info(report: Option<&Value>) -> Vec<&str> {
    report
        .and_then(|report| report.get("losses"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|loss| {
            loss.get("level").and_then(Value::as_str) == Some("Info")
                && loss.get("subject").and_then(Value::as_str) == Some("history")
        })
        .filter_map(|loss| loss.get("message").and_then(Value::as_str))
        .collect()
}

/// The missing-part summary and recovery instructions.
fn missing_ui(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.danger));
    ui.label(RichText::new(present::MISSING_HELP).small().color(p.tide));
}

/// One loss: its level word, colored, then its subject and message.
fn loss_line(ui: &mut egui::Ui, p: &Palette, loss: &present::LossLine) {
    let level = loss.level.as_str();
    let colour = match level {
        "Degraded" => p.lantern_text,
        "Dropped" => p.danger,
        _ => p.tide,
    };
    // One paragraph keeps the label within the card. egui prefers word boundaries and
    // falls back to splitting oversized ids; break_anywhere would also split normal words.
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    job.append(&crate::i18n::result_text(level), 0.0, format(colour));
    job.append(
        &crate::i18n::result_text(&loss.text),
        theme::SPACE_1,
        format(p.ink),
    );
    job.wrap.max_width = ui.available_width();
    ui.add(egui::Label::new(job).wrap());
}

/// `chars` reduced to `keep` characters around an ellipsis in the middle.
fn cut_middle(chars: &[char], keep: usize) -> String {
    let head: String = chars.iter().take(keep / 2).collect();
    let tail: String = chars
        .iter()
        .skip(chars.len().saturating_sub(keep - keep / 2))
        .collect();
    format!("{head}…{tail}")
}

/// `text` cut in the middle with an ellipsis until it fits `max_width` in the monospace font, so
/// the start of a path and its last folder both stay visible.
fn middle_ellipsis(ui: &egui::Ui, text: &str, max_width: f32) -> String {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let width = |s: &str| {
        ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| cut_middle(&chars, keep);
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        if width(&cut(mid)) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    cut(low)
}

/// One group of controls inside a panel, under a small heading. Where the window is wide the
/// heading stands in the label column, left of its controls, to save a line.
fn group_row(ui: &mut egui::Ui, p: &Palette, heading: &str, body: impl FnOnce(&mut egui::Ui)) {
    group_row_labelled(ui, p, heading, |ui, _| body(ui));
}

fn group_row_labelled(
    ui: &mut egui::Ui,
    p: &Palette,
    heading: &str,
    body: impl FnOnce(&mut egui::Ui, egui::Id),
) {
    let text = RichText::new(heading).small().strong().color(p.tide);
    if is_wide(ui) {
        theme::control_row(ui, |ui| {
            let height = theme::control_height(ui);
            let label = ui.allocate_ui_with_layout(
                egui::vec2(LABEL_COLUMN, height),
                Layout::left_to_right(Align::Center),
                |ui| ui.label(text).id,
            );
            body(ui, label.inner);
        });
    } else {
        let label = ui.label(text);
        theme::control_row(ui, |ui| body(ui, label.id));
    }
}

/// The width of the label column in the Output and Conversion options sections.
const LABEL_COLUMN: f32 = 132.0;

fn section_label(ui: &mut egui::Ui, p: &Palette, text: &str) -> egui::Response {
    ui.label(
        RichText::new(text.to_uppercase())
            .text_style(theme::label())
            .color(p.tide),
    )
}

/// A raised panel on `surface-2` with a hairline border (spectre while files hover over it).
/// It holds ink and tide text only: by day, spectre and danger text need `surface`.
fn panel(ui: &mut egui::Ui, p: &Palette, highlight: bool, body: impl FnOnce(&mut egui::Ui)) {
    framed(
        ui,
        p,
        p.surface_2,
        highlight,
        Margin::same(theme::CARD_PADDING as i8),
        body,
    );
}

/// A result card: `surface` with a hairline border, so status and loss colors read on it.
fn card(ui: &mut egui::Ui, p: &Palette, body: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    framed(
        ui,
        p,
        p.surface,
        false,
        Margin::same(theme::CARD_PADDING as i8),
        body,
    )
}

fn framed(
    ui: &mut egui::Ui,
    p: &Palette,
    fill: egui::Color32,
    highlight: bool,
    padding: Margin,
    body: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let stroke = if highlight {
        Stroke::new(1.5_f32, p.spectre)
    } else {
        Stroke::new(1.0_f32, p.hairline)
    };
    Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(theme::RADIUS_LG))
        .inner_margin(padding)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::compact_rows(ui);
            body(ui);
        })
        .response
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| display(path))
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

/// The path with the home folder written as `~`.
fn display_home(path: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|h| !h.as_os_str().is_empty());
    match home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()).replace('\\', "/"),
        None => display(path),
    }
}

fn preset_description(preset: Preset) -> &'static str {
    match preset {
        Preset::Fast => crate::i18n::current_text(
            crate::i18n::Text::ShapeOnlyNoFeatureHistorySketchesParameters,
        ),
        Preset::Standard => crate::i18n::current_text(
            crate::i18n::Text::FeatureHistorySketchesParametersAndJointsThat,
        ),
        Preset::Full => crate::i18n::current_text(
            crate::i18n::Text::ConversionFeatureHistorySketchesParametersAndJointsThat,
        ),
    }
}

fn preset_help(response: &egui::Response, description: &str) {
    if response.has_focus() || response.hovered() {
        egui::Tooltip::always_open(
            response.ctx.clone(),
            response.layer_id,
            response.id.with("preset_help"),
            response.rect,
        )
        .show(|ui| {
            ui.label(description);
        });
    }
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_description(description);
    });
}

fn board_no_bodies_supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        dutchman_core::module::find()
            .and_then(|p| dutchman_core::module::info(&p, &Default::default()).ok())
            .is_some_and(|info| {
                dutchman_core::module::read_option_accepts(
                    info.read_options.as_ref(),
                    "bodies",
                    "none",
                )
            })
    })
}

fn board_mask_supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        dutchman_core::module::find()
            .and_then(|p| dutchman_core::module::info(&p, &Default::default()).ok())
            .and_then(|info| info.read_options)
            .is_some_and(|v| v.get("mask").is_some())
    })
}

/// One piece of the invitation to help: plain text, or a link shown as its own address.
#[derive(Debug, PartialEq)]
enum InvitationPart<'a> {
    Text(&'a str),
    Link(&'static str),
}

/// Cuts the invitation at its two links, keeping every character of the text.
fn invitation_parts(pitch: &str) -> Vec<InvitationPart<'_>> {
    let mut parts = Vec::new();
    for (index, part) in pitch.split(json::FIXTURES_URL).enumerate() {
        if index > 0 {
            parts.push(InvitationPart::Link(json::FIXTURES_URL));
        }
        for (index, text) in part.split(json::DISCORD_URL).enumerate() {
            if index > 0 {
                parts.push(InvitationPart::Link(json::DISCORD_URL));
            }
            if !text.is_empty() {
                parts.push(InvitationPart::Text(text));
            }
        }
    }
    parts
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    /// Inspect the save path, including fields omitted from a fresh app's settings.
    #[test]
    fn serialized_settings_are_documented() {
        #[derive(Default)]
        struct Storage(std::collections::HashMap<String, String>);
        impl eframe::Storage for Storage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn flush(&mut self) {}
        }
        fn check(value: &Value, prefix: &str, docs: &str) {
            if let Some(object) = value.as_object() {
                for (key, value) in object {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    assert!(
                        docs.contains(&format!("`{path}`")),
                        "Document saved setting {path}, its purpose, and its default in docs/guide.md"
                    );
                    check(value, &path, docs);
                }
            }
        }
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        h.state_mut().options.board_bodies_explicit = true;
        h.state_mut().options.solidcraft = Some(PathBuf::from("synthetic-solidcraft-cli"));
        h.state_mut().dismissed_unfinished = Some(PathBuf::from("synthetic-run.log"));
        let mut storage = Storage::default();
        eframe::App::save(h.state_mut(), &mut storage);
        let saved: Value =
            serde_json::from_str(&eframe::Storage::get_string(&storage, SETTINGS_KEY).unwrap())
                .unwrap();
        check(&saved, "", include_str!("../../../docs/guide.md"));
    }

    #[test]
    fn batch_send_selects_only_problem_files_after_confirmation() {
        use egui_kittest::kittest::Queryable;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|cc| App::new(cc));
        h.state_mut().file_manager = |_| Ok(());
        h.state_mut().rows = [
            serde_json::json!({"ok": true, "mode": "history", "verification": {"status": "verified"}}),
            serde_json::json!({"ok": true, "verification": {"status": "differs"}}),
            serde_json::json!({"ok": true, "losses": [{"level": "Info", "subject": "geometry"}]}),
        ].into_iter().enumerate().map(|(index, report)| Row {
            input: PathBuf::from(format!("synthetic-{index}.f3d")), output: None,
            status: Status::Converted, progress: None, report: Some(report), job: None, size: None,
        }).collect();
        h.run_steps(4);
        assert_eq!(h.state().batch_problem_indices(), vec![1]);
        assert!(h.state().batch_private_results.entries.is_empty());
        h.get_by_label("Send privately: 1").click();
        h.run_steps(4);
        assert_eq!(h.state().batch_private_results.entries.len(), 1);
        assert_eq!(
            h.state().batch_private_results.entries[0].file,
            PathBuf::from("synthetic-1.f3d")
        );
        // Missing sources are shown as failures; opening review never submits a summary alone.
        assert!(h.state().batch_private_results.entries[0].card.is_none());
        assert!(h.state().consent.ids.is_empty());
    }

    use serde_json::json;

    use super::*;

    #[test]
    fn selected_target_warns_in_desktop_solidcraft_report() {
        let harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1120.0, 680.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.preview_solidcraft(Some("0.52.0"));
                app.options.solidcraft_version = Some(Default::default());
                app
            });
        let report = harness.state().solidcraft_report();
        assert_eq!(report["solidcraft"]["status"], "older_than_target");
        assert!(dutchman::json::solidcraft_notice(&report)
            .unwrap()
            .contains("older than 0.69"));
    }

    #[test]
    fn an_automatic_target_without_solidcraft_is_not_passed_to_a_run_as_picked() {
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let mut target = |found: Option<&str>, picked: bool| {
            let app = harness.state_mut();
            app.preview_solidcraft(found);
            app.automatic_target = !picked;
            app.run_options().solidcraft_version
        };
        assert_eq!(target(None, false), None);
        assert!(target(None, true).is_some());
        assert!(target(Some("0.69.0"), false).is_some());
    }

    #[test]
    fn no_bodies_choice_survives_saved_settings() {
        let mut restored = ConvertOptions::default();
        restore_choices(&mut restored, &serde_json::json!({"board_bodies":"none"}));
        assert_eq!(restored.board_bodies, dutchman_core::BoardBodies::None);
        assert!(restored.board_bodies_explicit);
        assert_eq!(saved_choices(&restored, false)["board_bodies"], "none");
    }

    #[test]
    fn ai_buttons_keep_their_targets_when_labels_expire() {
        use egui_kittest::kittest::Queryable;
        for label in ["Ask your AI about this file", "Copy", "Close"] {
            let mut h = egui_kittest::Harness::builder().build_ui_state(
                |ui, (expired, action): &mut (bool, Option<Action>)| {
                    // A transient status earlier in the panel also changes automatic IDs.
                    if !*expired {
                        ui.label("Temporary status");
                    }
                    let ai = AiPrompt {
                        text: "Synthetic prompt".into(),
                        copied: ui.input(|input| input.time)
                            - if *expired {
                                COPIED_FOR.as_secs_f64() + 1.0
                            } else {
                                0.0
                            },
                    };
                    if let Some(chosen) = ask_ai_ui(ui, 0, Some(&ai), false) {
                        *action = Some(chosen);
                    }
                },
                (false, None),
            );
            h.run_steps(2);
            h.get_by_label(label).click_accesskit();
            // Expire between locating the button and delivering its action, without sleeping.
            h.state_mut().0 = true;
            h.step();
            assert!(
                matches!(
                    (&h.state().1, label),
                    (Some(Action::CloseAi(0)), "Close")
                        | (
                            Some(Action::AskAi(0)),
                            "Copy" | "Ask your AI about this file"
                        )
                ),
                "lost {label} action when a label expired"
            );
        }
    }

    #[test]
    fn cutting_a_path_in_the_middle_keeps_both_ends_and_never_panics() {
        let chars: Vec<char> = "/home/a/designs".chars().collect();
        assert_eq!(cut_middle(&chars, 7), "/ho…igns");
        assert_eq!(cut_middle(&chars, chars.len()), "/home/a…/designs");
        assert_eq!(cut_middle(&chars, 0), "…");
        assert_eq!(cut_middle(&chars, 1), "…s");
        assert_eq!(cut_middle(&[], 4), "…");
        let short: Vec<char> = "ab".chars().collect();
        assert_eq!(cut_middle(&short, 10), "ab…ab");
    }

    #[test]
    fn input_row_shows_plain_capability_and_only_meaningful_folders() {
        use egui_kittest::kittest::Queryable;
        let absolute = std::env::current_dir().unwrap().join("synthetic.f3d");
        for input in [
            PathBuf::from("synthetic.f3d"),
            PathBuf::from("./synthetic.f3d"),
            PathBuf::from("designs/synthetic.f3d"),
            absolute,
        ] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1000.0, 1400.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.inputs = vec![input.clone()];
                    app.size_inputs = Some(app.inputs.clone());
                    app.estimate_key = Some(app.current_estimate_key());
                    app
                });
            harness.run_steps(8);
            assert!(harness
                .query_by_label("Fusion .f3d: reads geometry")
                .is_some());
            assert!(harness.query_by_label_contains("L5").is_none());
            assert!(harness.query_by_label(".").is_none());
            assert!(harness.query_by_label("synthetic.f3d").is_some());
            if let Some(parent) = input
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty() && *parent != Path::new("."))
            {
                // Entries show their name; the folder is only in the tooltip.
                assert!(harness.query_by_label(&display(parent)).is_none());
            }
        }
    }

    #[test]
    fn batch_report_button_requires_a_finished_folder_run_and_says_where_saved() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("synthetic.sc");
        let report = json!({
            "schema": "dutchman.convert/1", "ok": true, "mode": "history",
            "input": {"path": "synthetic.f3d"}, "losses": []
        });
        dutchman::saved_report::save(&output, &report).unwrap();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1180.0, 800.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.set_out_dir(folder.path().to_path_buf());
                app.inputs = vec![folder.path().to_path_buf()];
                app
            });
        harness.run_steps(8);
        assert!(harness.query_by_label("Batch report").is_none());
        {
            let app = harness.state_mut();
            app.intake.active = true;
            app.rows = vec![Row {
                input: PathBuf::from("synthetic.f3d"),
                output: Some(output),
                status: Status::Converted,
                report: Some(report),
                size: None,
                progress: None,
                job: None,
            }];
        }
        harness.run_steps(8);
        assert!(harness.query_by_label("Batch report").is_none());
        harness.state_mut().intake.active = false;
        harness.state().sender.send(Message::Done).unwrap();
        for _ in 0..500 {
            harness.run_steps(2);
            if harness.query_by_label("Batch report").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let button = harness.get_by_label("Batch report").rect();
        let summary = harness.get_by_label("1 converted, 0 failed").rect();
        assert!(button.left() >= summary.right());
        assert!((button.center().y - summary.center().y).abs() < 10.0);
        harness.get_by_label("Batch report").click_accesskit();
        let status = format!(
            "1 converted, 0 failed · Report saved to {}/",
            file_name(folder.path())
        );
        for _ in 0..500 {
            harness.run_steps(2);
            if harness.query_by_label(&status).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        harness.get_by_label(&status);
        assert!(folder.path().join("dutchman-batch-report.md").is_file());
        assert!(folder.path().join("dutchman-batch-report.csv").is_file());
        harness.state_mut().intake.active = true;
        harness.run_steps(8);
        assert!(harness.query_by_label("Batch report").is_none());
        harness.state_mut().intake.active = false;
        harness
            .state_mut()
            .set_out_dir(folder.path().join("another-output"));
        harness.run_steps(8);
        assert!(harness.query_by_label("Batch report").is_none());
        assert!(harness.query_by_label(&status).is_none());
    }

    #[test]
    fn paste_keeps_onshape_public_shares_and_local_files_in_their_intakes() {
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.preview_onshape(None);
        let onshape = "https://cad.onshape.com/documents/aaaaaaaaaaaaaaaaaaaaaaaa/w/bbbbbbbbbbbbbbbbbbbbbbbb/e/cccccccccccccccccccccccc";
        app.accept_paste(Vec::new(), onshape, &ctx);
        assert_eq!(app.onshape.link, onshape);
        assert!(app.pending_links.is_empty());

        let share = "https://drive.google.com/file/d/synthetic/view";
        app.accept_paste(Vec::new(), share, &ctx);
        assert_eq!(app.pending_links, vec![share]);
        assert!(app.inputs.is_empty());

        app.accept_paste(vec![PathBuf::from("cube.f3d")], share, &ctx);
        assert_eq!(app.inputs, vec![PathBuf::from("cube.f3d")]);
        assert_eq!(app.pending_links, vec![share]);
    }

    #[test]
    fn app_start_and_paint_do_not_read_the_credential_store_and_settings_keep_the_marker() {
        use std::sync::atomic::Ordering;
        #[derive(Default)]
        struct Storage(std::collections::HashMap<String, String>);
        impl eframe::Storage for Storage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn flush(&mut self) {}
        }
        let (factory, count) = crate::onshape::tests::counting_store();
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        harness.state_mut().onshape.set_store(factory);
        harness.run_steps(6);
        assert_eq!(count.load(Ordering::SeqCst), 0);
        // Nothing saved: the marker is off.
        let mut storage = Storage::default();
        eframe::App::save(harness.state_mut(), &mut storage);
        let stored: Value =
            serde_json::from_str(&eframe::Storage::get_string(&storage, SETTINGS_KEY).unwrap())
                .unwrap();
        assert_eq!(stored[crate::onshape::KEYS_SAVED_KEY], Value::Bool(false));
        // Saved keys: the marker is on, and the next start shows connected without a read.
        harness.state_mut().preview_onshape(Some("Test designer"));
        harness.state_mut().onshape.min_interval = 1.25;
        let mut storage = Storage::default();
        eframe::App::save(harness.state_mut(), &mut storage);
        let stored: Value =
            serde_json::from_str(&eframe::Storage::get_string(&storage, SETTINGS_KEY).unwrap())
                .unwrap();
        assert_eq!(stored[crate::onshape::KEYS_SAVED_KEY], Value::Bool(true));
        let restored = crate::onshape::Panel::new(&harness.ctx).restore_settings(Some(&stored));
        assert!(restored.connected());
        assert_eq!(restored.min_interval, 1.25);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn pasting_while_running_keeps_an_onshape_link_for_connection() {
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = harness.state_mut();
        app.preview_onshape(None);
        app.intake.active = true;
        app.set_clipboard_for_test(|| (Vec::new(), String::new()));
        let link = "https://cad.onshape.com/documents/aaaaaaaaaaaaaaaaaaaaaaaa/w/bbbbbbbbbbbbbbbbbbbbbbbb/e/cccccccccccccccccccccccc";
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Paste(link.into()));
        let _ = ctx.run(input, |ctx| app.take_dropped_files(ctx));
        assert!(app.running());
        assert_eq!(app.onshape.link, link);
        assert!(app.pending_links.is_empty());
    }

    #[test]
    fn share_links_queue_separately_from_local_files() {
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = harness.state_mut();
        app.add_inputs([
            PathBuf::from("https://a360.co/synthetic"),
            PathBuf::from("cube.f3d"),
        ]);
        assert_eq!(app.inputs, vec![PathBuf::from("cube.f3d")]);
        assert_eq!(app.pending_links, vec!["https://a360.co/synthetic"]);
        assert_eq!(app.out_dir, Some(PathBuf::from("cube (SolidCraft)")));
        app.queue_links("https://a360.co/synthetic");
        assert_eq!(app.pending_links.len(), 1);
    }

    #[test]
    fn models_bodies_default_changes_only_implicit_choices() {
        // Owner decision: From file replaces the old implicit Standard default.
        let defaults = ConvertOptions::default();
        assert_eq!(defaults.board_bodies, dutchman_core::BoardBodies::File);
        assert!(saved_choices(&defaults, false)
            .get("board_bodies")
            .is_none());
        let mut restored = ConvertOptions::default();
        restore_choices(
            &mut restored,
            &serde_json::json!({"board_bodies":"standard"}),
        );
        assert_eq!(restored.board_bodies, dutchman_core::BoardBodies::Standard);
        assert_eq!(saved_choices(&restored, false)["board_bodies"], "standard");
    }

    #[test]
    fn models_missing_card_button_requests_a_folder() {
        use egui_kittest::kittest::Queryable;
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/board-models.json")).unwrap();
        for kicad in [0, 3] {
            let mut row = Row {
                input: "/tmp/demo/board.kicad_pcb".into(),
                output: Some("/tmp/demo/board.solidcraft".into()),
                status: Status::Converted,
                progress: None,
                job: None,
                size: None,
                report: Some(
                    serde_json::json!({"ok":true,"input":{"format":"module_board"},"board_model_sources":fixture["model_sources"],"board_missing_models":fixture["missing_models"],"kicad_install_found":false}),
                ),
            };
            row.report.as_mut().unwrap()["board_model_sources"]["kicad"] = serde_json::json!(kicad);
            let picked = std::rc::Rc::new(std::cell::Cell::new(false));
            let observed = picked.clone();
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1000.0, 800.0))
                .build_ui(move |ui| {
                    theme::install(ui.ctx());
                    let p = *theme::palette(ui);
                    if matches!(
                        row_ui(
                            ui,
                            &p,
                            0,
                            &row,
                            &row.view(),
                            true,
                            false,
                            None,
                            1,
                            crate::i18n::Locale::default(),
                        ),
                        Some(Action::Pick(Pick::Models(Some(0))))
                    ) {
                        picked.set(true);
                    }
                });
            h.run_steps(8);
            let label = crate::i18n::board_text("Choose a 3D models folder…");
            if kicad == 0 {
                h.get_by_label(&label).click_accesskit();
                h.run_steps(4);
                assert!(observed.get());
            } else {
                assert!(h.query_by_label(&label).is_none());
                assert!(!observed.get());
            }
        }
    }

    fn output_collision_report(path: &Path) -> Value {
        dutchman::json::error(
            dutchman::json::CONVERT,
            serde_json::json!({}),
            &dutchman_core::Error::OutputExists {
                path: path.to_path_buf(),
            },
        )
    }

    #[test]
    fn collision_keep_both_reserves_other_rows_and_queued_retries() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        std::fs::write(&output, b"user output").unwrap();
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = h.state_mut();
        let job = Job {
            input: dir.path().join("synthetic.f3z"),
            output: dir.path().join("synthetic (2).sc"),
            replace: false,
            requested: None,
            planned_output: None,
            fallback: None,
            checked_output: None,
            project_files: None,
            search: Default::default(),
        };
        app.rows = vec![Row {
            input: job.input.clone(),
            output: Some(job.output.clone()),
            status: Status::Waiting,
            progress: None,
            size: None,
            report: None,
            job: Some(job.clone()),
        }];
        assert_eq!(
            app.collision_output(&output, 1),
            dir.path().join("synthetic (3).sc")
        );
        let mut queued = job;
        queued.output = dir.path().join("synthetic (3).sc");
        app.collision_retries.push((queued, 2));
        assert_eq!(
            app.collision_output(&output, 1),
            dir.path().join("synthetic (4).sc")
        );
    }

    #[test]
    fn retries_replace_only_the_unchanged_session_output() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        std::fs::write(&output, b"session output").unwrap();
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = h.state_mut();
        app.written
            .insert(output.clone(), file_stamp(&output).unwrap());
        let job = Job {
            input: dir.path().join("synthetic.f3z"),
            output: output.clone(),
            replace: false,
            requested: None,
            planned_output: None,
            fallback: None,
            checked_output: None,
            project_files: None,
            search: Default::default(),
        };
        let own = app.retry_job(job.clone());
        assert!(own.replace);
        assert_eq!(own.output, output);
        std::fs::write(&output, b"user edited the session output").unwrap();
        let edited = app.retry_job(job);
        assert!(!edited.replace);
        assert_eq!(edited.output, dir.path().join("synthetic (2).sc"));
        assert_eq!(
            std::fs::read(output).unwrap(),
            b"user edited the session output"
        );
    }

    #[test]
    fn late_collision_with_unchanged_session_output_retries_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("synthetic.sc");
        std::fs::write(&output, b"session output").unwrap();
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = h.state_mut();
        app.written
            .insert(output.clone(), file_stamp(&output).unwrap());
        let input = dir.path().join("synthetic.f3z");
        app.rows = vec![Row {
            input: input.clone(),
            output: Some(output.clone()),
            status: Status::Converting,
            progress: None,
            size: None,
            report: None,
            job: Some(Job {
                input,
                output: output.clone(),
                replace: false,
                requested: None,
                planned_output: None,
                fallback: None,
                checked_output: None,
                project_files: None,
                search: Default::default(),
            }),
        }];
        app.sender
            .send(Message::Progress(Event::Finished(
                0,
                output_collision_report(&output),
            )))
            .unwrap();
        app.receive(&egui::Context::default());
        assert!(app.replace_confirm.is_none());
        assert_eq!(app.collision_retries.len(), 1);
        assert!(app.collision_retries[0].0.replace);
        assert_eq!(app.collision_retries[0].0.output, output);
        assert_eq!(app.rows[0].status, Status::NotStarted);
        let retry = &app.collision_retries[0].0;
        let checked = retry.checked_output.as_ref().unwrap();
        for swap in [false, true] {
            if swap {
                let foreign = dir.path().join("foreign.sc");
                std::fs::write(&foreign, b"foreign").unwrap();
                std::fs::rename(foreign, &output).unwrap();
            } else {
                std::fs::write(&output, b"edited").unwrap();
            }
            let before = std::fs::read(&output).unwrap();
            let result = dutchman_core::safe_output::with_checked(&output, Some(checked), || {
                dutchman_core::safe_output::write(&output, b"retry", true)
            });
            assert_eq!(
                result.unwrap_err().kind(),
                std::io::ErrorKind::AlreadyExists
            );
            assert_eq!(std::fs::read(&output).unwrap(), before);
        }
    }

    #[test]
    fn late_output_collision_asks_instead_of_showing_a_failure() {
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let app = h.state_mut();
        let input = PathBuf::from("synthetic.f3z");
        let output = PathBuf::from("synthetic.sc");
        app.rows = vec![Row {
            input: input.clone(),
            output: Some(output.clone()),
            status: Status::Converting,
            progress: None,
            size: None,
            report: None,
            job: Some(Job {
                input,
                output: output.clone(),
                replace: false,
                requested: None,
                planned_output: None,
                fallback: None,
                checked_output: None,
                project_files: None,
                search: Default::default(),
            }),
        }];
        app.sender
            .send(Message::Progress(Event::Finished(
                0,
                output_collision_report(&output),
            )))
            .unwrap();
        app.receive(&egui::Context::default());
        assert_eq!(app.rows[0].status, Status::NotStarted);
        assert!(app.rows[0].report.is_none());
        assert_eq!(app.replace_confirm.as_ref().unwrap()[0].output, output);
        assert_eq!(app.collision_rows, vec![0]);
        app.diagnostic_stopped = true;
        app.replace_confirm = None;
        app.collision_rows.clear();
        app.sender
            .send(Message::Progress(Event::Finished(
                0,
                output_collision_report(&output),
            )))
            .unwrap();
        app.receive(&egui::Context::default());
        assert!(app.replace_confirm.is_none());
        assert!(app.collision_retries.is_empty());
    }

    #[test]
    fn models_folder_retries_only_the_selected_board() {
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let input = PathBuf::from("/tmp/demo/board.kicad_pcb");
        let job = Job {
            checked_output: None,
            project_files: None,
            fallback: None,
            input: input.clone(),
            output: input.with_extension("solidcraft"),
            replace: false,
            requested: None,
            planned_output: None,
            search: Default::default(),
        };
        h.state_mut().rows = vec![Row {
            input: input.clone(),
            output: None,
            status: Status::Converted,
            progress: None,
            job: Some(job),
            size: None,
            report: None,
        }];
        let folder = PathBuf::from("/tmp/demo/3dmodels");
        let pending = h.state_mut().models_retry(0, folder.clone()).unwrap();
        let RunKind::Retry { job, index } = pending.kind else {
            panic!("expected one retry");
        };
        assert_eq!(index, 0);
        assert_eq!(job.input, input);
        assert_eq!(job.search.models_dir, Some(folder));
        assert!(job.search.also.is_empty());
    }

    #[test]
    fn models_folder_choice_is_remembered() {
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
        let path = PathBuf::from("/tmp/demo/KiCad models");
        h.state_mut().picked(
            Pick::Models(None),
            vec![path.clone()],
            &egui::Context::default(),
        );
        assert_eq!(h.state().options.models_dir, Some(path.clone()));
        let saved = saved_choices(&h.state().options, false);
        let mut restored = ConvertOptions::default();
        restore_choices(&mut restored, &saved);
        assert_eq!(restored.models_dir, Some(path));
    }

    #[test]
    fn share_links_accept_pasted_and_dropped_uri_text_without_network() {
        for dropped in [false, true] {
            let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| App::new(cc));
            let app = harness.state_mut();
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            // HTTP is refused before any connection, including when entered through the UI.
            if dropped {
                input.dropped_files.push(egui::DroppedFile {
                    mime: "text/uri-list".into(),
                    bytes: Some(std::sync::Arc::from(
                        b"# public link\r\nhttp://a360.co/synthetic\r\n".as_slice(),
                    )),
                    ..Default::default()
                });
            } else {
                input
                    .events
                    .push(egui::Event::Paste("http://a360.co/synthetic".into()));
            }
            let _ = ctx.run(input, |ctx| app.take_dropped_files(ctx));
            assert!(app.running());
            assert!(app.inputs.is_empty());
            assert!(app.out_dir.is_none());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while app.downloading && std::time::Instant::now() < deadline {
                app.receive(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!app.running());
            assert_eq!(
                app.notice.as_deref(),
                Some(
                    "The share link leads to a host or network address that is not allowed. Download the file yourself and drop it into Dutchman."
                )
            );
            assert!(!app.notice.as_ref().unwrap().contains("synthetic"));
            let scratch = app.download_root.as_ref().unwrap().path().to_path_buf();
            assert!(scratch.exists());
            drop(harness);
            assert!(!scratch.exists());
        }
    }

    #[test]
    fn onshape_root_in_share_field_explains_the_browser_address() {
        use egui_kittest::kittest::Queryable;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|cc| App::new(cc));
        h.run_steps(4);
        h.get_by_label(crate::i18n::current_text(crate::i18n::Text::LeftLabel6))
            .click();
        h.get_by_label(crate::i18n::current_text(crate::i18n::Text::LeftLabel6))
            .type_text("https://cad.onshape.com/documents/aaaaaaaaaaaaaaaaaaaaaaaa");
        h.run_steps(2);
        h.get_by_label("Add link").click();
        h.run_steps(4);
        assert!(h.state().pending_links.is_empty());
        assert!(h.state().onshape.open);
        // Shown once, in the panel under its link field; no footer notice repeats it.
        assert_eq!(h.state().notice, None);
        h.get_by_label(dutchman::onshape::LINK_HELP);
    }

    #[test]
    fn share_links_field_adds_a_link_and_reports_download_errors() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 1000.0))
            .build_eframe(|cc| App::new(cc));
        harness.state_mut().share_link = "http://a360.co/synthetic".into();
        harness.run_steps(2);
        harness.get_by_label("Add link").click();
        harness.run_steps(4);
        assert!(harness.state().share_link.is_empty());
        assert!(harness.state().inputs.is_empty());
        assert!(harness.state().pending_links.is_empty());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while harness.state().downloading && std::time::Instant::now() < deadline {
            let ctx = harness.ctx.clone();
            harness.state_mut().receive(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!harness.state().running());
        assert_eq!(
            harness.state().notice.as_deref(),
            Some(
                "The share link leads to a host or network address that is not allowed. Download the file yourself and drop it into Dutchman."
            )
        );
    }

    #[test]
    fn anonymous_versions_describe_the_conversion_instead_of_current_settings() {
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
            let mut app = App::new(cc);
            app.options.no_verify = true;
            app.found_version = Some("0.50.0".into());
            app.rows.push(Row {
                input: PathBuf::from("synthetic.f3d"),
                output: Some(PathBuf::from("synthetic.sc")),
                status: Status::Converted,
                progress: None,
                job: None,
                size: Some(100),
                report: Some(json!({
                    "ok": true,
                    "solidcraft": {"found": "0.44.1"},
                    "verification": {"status": "verified"}
                })),
            });
            app
        });
        let (anonymous, _, _) = harness.state().anonymous(0).unwrap().unwrap();
        assert_eq!(anonymous["versions"]["solidcraft"], "0.44.1");
        assert_eq!(anonymous["run"]["verify"], true);
        harness.state_mut().rows[0].report = Some(json!({"ok": false}));
        let (anonymous, _, _) = harness.state().anonymous(0).unwrap().unwrap();
        assert!(anonymous["versions"]["solidcraft"].is_null());
        assert_eq!(anonymous["run"]["verify"], false);
    }

    fn narrow_report_harness(
        width: f32,
        theme: egui::ThemePreference,
    ) -> egui_kittest::Harness<'static, App> {
        let harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(width, 800.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.preview_solidcraft(Some("0.44.9"));
                app.out_dir = Some(PathBuf::from("converted"));
                for index in 0..3 {
                    let input = PathBuf::from(format!("synthetic-{index}.f3d"));
                    app.inputs.push(input.clone());
                    app.rows.push(Row {
                        input,
                        output: Some(PathBuf::from(format!("converted/synthetic-{index}.sc"))),
                        status: Status::Converted,
                        progress: None,
                        job: None,
                        size: Some(100),
                        report: Some(json!({"ok": true, "input": {"format": "fusion_archive"}})),
                    });
                }
                app
            });
        harness.ctx.set_theme(theme);
        harness
    }

    #[test]
    fn narrow_report_bar_reveals_the_first_card() {
        use egui_kittest::kittest::Queryable;
        for width in [900.0, 760.0] {
            let mut harness = narrow_report_harness(width, egui::ThemePreference::Light);
            harness.run_steps(8);
            assert!(harness.state().page_scrolls());
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0));
            let button = harness.get_by_label("Report this design…").rect();
            assert!(window.contains_rect(button), "{width}: {button:?}");
            assert!(button.bottom() < harness.get_by_label("Convert").rect().top());
            harness.get_by_label("Report this design…").click();
            harness.run_steps(20);
            let card = harness.get_by_label(present::SEND_JOIN_BUTTON).rect();
            assert!(window.contains_rect(card), "{width}: {card:?}");
            assert!(card.bottom() < harness.get_by_label("Report this design…").rect().top());
            assert!(window.contains_rect(harness.get_by_label(present::SEND_JOIN_TITLE).rect()));
            // With the full panel on screen, the pinned bar keeps only its button.
            assert_eq!(
                harness
                    .query_all_by_label_contains(report_panel::QUESTION)
                    .count(),
                1,
                "{width}"
            );
            assert!(window.contains_rect(harness.get_by_label("Report this design…").rect()));
            harness.get_by_value("About synthetic-0.f3d");
        }
    }

    #[test]
    fn up_axis_choice_is_saved_and_restored() {
        use dutchman_core::Orientation;
        let mut options = ConvertOptions::default();
        assert_eq!(orientation_of(&options), Orientation::Auto);
        for choice in [
            Orientation::StandUp,
            Orientation::KeepAxes,
            Orientation::Auto,
        ] {
            set_orientation(&mut options, choice);
            assert_eq!(orientation_of(&options), choice);
            assert_eq!(
                options.stand_up_choice(),
                match choice {
                    Orientation::Auto => None,
                    Orientation::StandUp => Some(true),
                    Orientation::KeepAxes => Some(false),
                }
            );
            let mut restored = ConvertOptions::default();
            restore_choices(&mut restored, &saved_choices(&options, false));
            assert_eq!(orientation_of(&restored), choice);
        }
        // Older settings say nothing: automatic.
        let mut restored = ConvertOptions::default();
        restore_choices(&mut restored, &json!({}));
        assert_eq!(orientation_of(&restored), Orientation::Auto);
    }

    #[test]
    fn narrow_report_bar_is_available_before_conversion() {
        use egui_kittest::kittest::Queryable;
        for width in [900.0, 760.0] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 800.0))
                .build_eframe(|cc| App::new(cc));
            harness.run_steps(8);
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0));
            assert!(window.contains_rect(harness.get_by_label("Report a problem…").rect()));
            harness.get_by_label("Report a problem…").click();
            harness.run_steps(20);
            assert!(window.contains_rect(harness.get_by_label(present::SEND_JOIN_BUTTON).rect()));
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn solidcraft_range_notice_screenshots() {
        use egui_kittest::kittest::Queryable;
        let Some(dir) = std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").map(PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let [major, minor] = dutchman_solidcraft::NEWEST_SOLIDCRAFT;
        let [floor_major, floor_minor, floor_patch] = dutchman_solidcraft::OLDEST_SOLIDCRAFT;
        let range = format!("{floor_major}.{floor_minor}.{floor_patch} through {major}.{minor}.x");
        let newer = format!("{major}.{}.0", minor + 1);
        let older = if floor_patch > 0 {
            format!("{floor_major}.{floor_minor}.{}", floor_patch - 1)
        } else if floor_minor > 0 {
            format!("{floor_major}.{}.0", floor_minor - 1)
        } else {
            format!("{}.0.0", floor_major.checked_sub(1).unwrap())
        };
        for (case, found, relation, width, theme, name) in [
            (
                "newer",
                &newer,
                "newer",
                1280.0,
                egui::ThemePreference::Light,
                "light",
            ),
            (
                "newer",
                &newer,
                "newer",
                1280.0,
                egui::ThemePreference::Dark,
                "dark",
            ),
            (
                "older",
                &older,
                "older",
                1280.0,
                egui::ThemePreference::Light,
                "light",
            ),
            (
                "older",
                &older,
                "older",
                1280.0,
                egui::ThemePreference::Dark,
                "dark",
            ),
            (
                "narrow",
                &newer,
                "newer",
                760.0,
                egui::ThemePreference::Light,
                "light",
            ),
        ] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 800.0))
                .build_eframe(|cc| App::new(cc));
            harness.ctx.set_theme(theme);
            harness.state_mut().preview_solidcraft(Some(found));
            harness.run_steps(8);
            let minor = dutchman_solidcraft::solidcraft_minor(found).unwrap();
            let label = if width < 850.0 {
                minor
            } else {
                format!("SolidCraft {minor}")
            };
            harness.get_by_label(&label).click_accesskit();
            harness.run_steps(8);
            let notice =
                format!("Found SolidCraft {found}, {relation} than the supported range {range}");
            let rect = harness.get_by_label_contains(&notice).rect();
            harness.get_by_label_contains("Using: /opt/solidcraft/bin/solidcraft-cli (from PATH)");
            harness.get_by_label_contains(&format!("PATH: found {found}"));
            assert!(harness.query_by_label_contains("PATH: not found").is_none());
            if case == "narrow" {
                assert!(rect.height() > 40.0, "The notice must wrap: {rect:?}");
                assert!(rect.left() >= 0.0 && rect.right() <= width);
            }
            harness
                .render()
                .unwrap()
                .save(dir.join(format!("version-notice-{case}-{name}.png")))
                .unwrap();
        }
    }

    #[test]
    fn search_note_shows_where_the_cli_in_use_lives() {
        let report = serde_json::json!({"outcome": "found", "cli": "/home/me/sc/solidcraft-cli",
        "places": [
            {"place": "SOLIDCRAFT_CLI", "outcome": "unset"},
            {"place": "PATH", "outcome": "found", "path": "/home/me/sc/solidcraft-cli"},
            {"place": "Flatpak", "outcome": "not_found"},
        ]});
        let outside = places_note(&report, Some("0.99.0"));
        assert!(outside.contains("Using: /home/me/sc/solidcraft-cli (from PATH)"));
        assert!(outside.contains("• PATH: found 0.99.0"));
        assert!(!outside.contains("PATH: not found"));
        assert!(outside.contains("• Flatpak: not found"));
        let inside = places_note(&report, Some("0.60.0"));
        assert!(inside.contains("Using: /home/me/sc/solidcraft-cli (from PATH)"));
        assert!(!inside.contains("Looked in"));
        let chosen =
            serde_json::json!({"outcome": "chosen", "cli": "/x/solidcraft-cli", "places": []});
        assert!(places_note(&chosen, Some("0.60.0")).contains("(from chosen)"));
        assert!(places_note(&serde_json::json!({"places": []}), None).contains("SOLIDCRAFT_CLI"));
    }

    #[test]
    fn narrow_report_screenshots() {
        use egui_kittest::kittest::Queryable;
        let Some(dir) = std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").map(PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        for width in [900.0, 760.0] {
            for (theme, name) in [
                (egui::ThemePreference::Light, "light"),
                (egui::ThemePreference::Dark, "dark"),
            ] {
                let mut harness = narrow_report_harness(width, theme);
                harness.run_steps(8);
                harness
                    .render()
                    .unwrap()
                    .save(dir.join(format!("{width}x800-{name}.png")))
                    .unwrap();
                if let Some(button) = harness.query_by_label("Report this design…") {
                    button.click();
                    harness.run_steps(20);
                    harness
                        .render()
                        .unwrap()
                        .save(dir.join(format!("{width}x800-{name}-opened.png")))
                        .unwrap();
                }
            }
        }
    }

    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn result_row_german_screenshots() {
        use egui_kittest::kittest::Queryable;
        let Some(dir) = std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").map(PathBuf::from) else {
            return;
        };
        // Isolate the process language from other tests, as the de-DE batch shots do.
        if std::env::var_os("DUTCHMAN_RESULT_ROW_DE_CHILD").is_none() {
            let status = dutchman_core::background_command(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "--ignored",
                    "app::tests::result_row_german_screenshots",
                ])
                .env("DUTCHMAN_RESULT_ROW_DE_CHILD", "1")
                .env("DUTCHMAN_LANGUAGE", "de-DE")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        std::fs::create_dir_all(&dir).unwrap();
        for (theme, name) in [
            (egui::ThemePreference::Light, "light"),
            (egui::ThemePreference::Dark, "dark"),
        ] {
            let report = json!({
                "ok": true,
                "input": {"path": "synthetic-2.f3d", "format": "fusion_archive"},
                "mode": "partial_history",
                "history": {"mapped": 2, "total": 3},
                "losses": [{"level": "Degraded", "message": "Chamfer is not supported yet.", "subject": "history"}]
            });
            let summary = crate::i18n::result_summary(&FileView::from_report(&report).loss_summary);
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(move |cc| {
                    let mut app = App::new(cc);
                    app.sync_state_path = None;
                    app.inputs = vec![PathBuf::from("synthetic-2.f3d")];
                    app.size_inputs = Some(app.inputs.clone());
                    app.out_dir = Some(PathBuf::from("converted"));
                    app.found_version = Some("0.44.1".into());
                    app.checker = Ok(PathBuf::from("solidcraft-cli"));
                    app.rows = vec![Row {
                        input: PathBuf::from("synthetic-2.f3d"),
                        output: Some(PathBuf::from("converted/synthetic-2.sc")),
                        status: Status::Converted,
                        progress: None,
                        job: None,
                        size: Some(100_000),
                        report: Some(report),
                    }];
                    app.estimate_key = Some(app.current_estimate_key());
                    app
                });
            h.ctx.set_theme(theme);
            h.run_steps(16);
            h.get_by_label(&summary).click_accesskit();
            h.run_steps(16);
            h.get_by_label(crate::i18n::text(
                crate::i18n::Locale::De,
                crate::i18n::Text::ReportPanelQuestion,
            ));
            // The loss row, the history summary and the help intro are German too.
            let de = |text| crate::i18n::text(crate::i18n::Locale::De, text);
            assert!(h.query_all_by_label_contains("Beeinträchtigt").count() > 0);
            h.get_by_label_contains("history: Chamfer wird noch nicht unterstützt.");
            assert!(h.query_by_label_contains("Degraded").is_none());
            assert!(h.query_by_label_contains("is not supported yet").is_none());
            h.get_by_label(&crate::i18n::format(
                crate::i18n::Locale::De,
                crate::i18n::Text::ResultHistoryPartial,
                &[("rebuilt", "2"), ("total", "3")],
            ));
            h.get_by_label(de(crate::i18n::Text::ResultConvertedIntro));
            // So are the status word, the format lines, the invitation to help and the header.
            h.get_by_label(de(crate::i18n::Text::ResultStatusPartly));
            assert!(
                h.query_all_by_label_contains(de(crate::i18n::Text::FormatReadsGeometry))
                    .count()
                    >= 2
            );
            // This synthetic report names no program, so the invitation asks about CAD programs.
            h.get_by_label_contains(
                "Möchtest du helfen, dass Dutchman CAD-Programme besser liest?",
            );
            assert!(h
                .query_by_label_contains("Want to help Dutchman read")
                .is_none());
            h.get_by_label(de(crate::i18n::Text::SendToAppReport));
            h.get_by_label(de(crate::i18n::Text::HeaderThemeNight));
            h.get_by_label(de(crate::i18n::Text::HeaderThemeDay));
            h.get_by_label(de(crate::i18n::Text::HeaderSubtitle));
            for english in [
                "Partly converted",
                "reads geometry",
                "Want to help Dutchman",
                "exact same design",
                "Got a file that converts wrong",
                "Report a problem",
                "Converts native CAD designs",
            ] {
                assert_eq!(
                    h.query_all_by_label_contains(english).count(),
                    0,
                    "English left in the German window: {english}"
                );
            }
            for english in ["Night", "Day"] {
                assert!(h.query_by_label(english).is_none(), "{english}");
            }
            h.render()
                .unwrap()
                .save(dir.join(format!("result-row-de-{name}.png")))
                .unwrap();
        }
    }

    #[test]
    fn a_card_brings_the_report_panel_to_its_file() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 680.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                for index in 0..6 {
                    app.rows.push(Row {
                        input: PathBuf::from(format!("synthetic-{index}.f3d")),
                        output: None, status: Status::Failed, progress: None, job: None,
                        size: Some(100),
                        report: Some(json!({"ok": false, "error": {"message": "Conversion stopped.", "stage": "decode", "kind": "decode"}})),
                    });
                }
                app
            });
        harness.run_steps(8);
        // One panel for all of them, about the first until another is chosen.
        assert_eq!(
            harness.query_all_by_label(present::SEND_DM_BUTTON).count(),
            1
        );
        harness.get_by_value("About synthetic-0.f3d");
        harness
            .query_all_by_label(REPORT_THIS_FILE)
            .last()
            .unwrap()
            .click_accesskit();
        harness.run_steps(12);
        assert_eq!(harness.state().report_row, Some(5));
        harness.get_by_value("About synthetic-5.f3d");
        let button = harness.get_by_label(present::SEND_DM_BUTTON).rect();
        assert!(button.top() > 80.0, "{button:?}");
        assert!(button.bottom() < 620.0, "{button:?}");
    }

    #[test]
    fn failed_card_offers_diagnosis_under_more_after_a_click() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1100.0, 1000.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.rows.push(Row {
                    input: PathBuf::from("synthetic.f3d"),
                    output: None,
                    status: Status::Failed,
                    progress: None,
                    job: None,
                    size: None,
                    report: Some(json!({"ok": false, "error": {"message": "Conversion stopped."}})),
                });
                app
            });
        harness.run_steps(4);
        assert!(harness.query_by_label("Diagnose this file").is_none());
        harness.get_by_label(report_panel::MORE).click_accesskit();
        harness.run_steps(4);
        assert!(harness.state().diagnosis.is_none());
        harness.get_by_label("Diagnose this file").click_accesskit();
        harness.run_steps(2);
        assert!(harness.state().diagnosis.is_some());
    }

    #[test]
    fn converted_card_shows_the_steps_at_once_and_reviews_exact_metadata() {
        use egui_kittest::kittest::Queryable;
        for width in [1100.0, 520.0] {
            let dir = tempfile::tempdir().unwrap();
            // Seed an earlier failed report: a converted card must never reuse its bundle.
            let input = dir.path().join("synthetic.f3d");
            let salt = dutchman::anon::Salt::random().unwrap();
            let id = salt.file_id(&input);
            let old_folder = dutchman::report_send::local_folder(dir.path(), &id);
            let mut old =
                dutchman::report_send::Prepared::new(&id, "f3d", "old-failure", None, &old_folder)
                    .unwrap();
            old.bundle_sha256 = Some("old-bundle".into());
            std::fs::write(
                old_folder.join("prepared.json"),
                serde_json::to_vec(&old).unwrap(),
            )
            .unwrap();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 1500.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.out_dir = Some(dir.path().to_path_buf());
                    app.salt = Some(salt);
                    app.rows.push(Row {
                        input: input.clone(), output: Some(dir.path().join("synthetic.sc")),
                        status: Status::Converted, progress: None, job: None, size: Some(100),
                        report: Some(json!({"ok": true, "input": {"path": input, "format": "fusion_archive"}})),
                    });
                    app
                });
            harness.run_steps(8);
            // The question, its steps and the cloud button show at once.
            harness.get_by_label(report_panel::QUESTION);
            harness.get_by_label(report_panel::CLOUD_REPORT_BUTTON);
            let join = harness.get_by_label(present::SEND_JOIN_BUTTON).rect();
            let dm = harness.get_by_label(present::SEND_DM_BUTTON).rect();
            harness.get_by_label(report_panel::MORE).click_accesskit();
            harness.run_steps(8);
            assert!(harness.query_by_label("Diagnose this file").is_none());
            let review = harness
                .get_by_label(report_panel::CLOUD_REPORT_BUTTON)
                .rect();
            // Discord first: the invite's card stands left of the DM's, both above More.
            assert!(join.right() <= dm.left());
            assert!(join.bottom() < review.top() && dm.bottom() < review.top());
            for rect in [review, join, dm] {
                assert!(rect.left() >= 0.0 && rect.right() <= width);
            }
            harness
                .get_by_label(report_panel::CLOUD_REPORT_BUTTON)
                .click_accesskit();
            harness.run_steps(8);
            harness.get_by_label("This file converted, but the result is wrong.");
            harness.get_by_label("Anonymous summary only");
            assert!(harness.query_by_label("Send the bundle").is_none());
            let card = harness.state().consent.card.as_ref().unwrap();
            assert_eq!(card.prepared.report_id, id);
            assert_eq!(
                card.prepared.signature,
                dutchman::report_send::CONVERTED_PROBLEM_SIGNATURE
            );
            assert!(card.prepared.bundle_sha256.is_none());
            assert_eq!(card.folder, old_folder.join("converted"));
            let metadata = card.prepared.metadata("summary", false);
            let text = serde_json::to_string_pretty(&metadata).unwrap();
            harness.get_by_label(&text);
            assert!(!text.contains("synthetic"));
            assert!(!text.contains("old-failure"));
            assert!(!text.contains("claim_secret"));
            assert!(metadata.get("description").is_none());
            assert!(!card.folder.join("submission.json").exists());
        }
    }

    #[test]
    fn onshape_result_reviews_the_source_bundle_and_keeps_private_send_attached() {
        use dutchman::report_send::BundleSource;
        use egui_kittest::kittest::Queryable;
        for converted in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join("synthetic.onshape-bundle");
            let bytes = b"synthetic offline archive";
            std::fs::write(&input, bytes).unwrap();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1180.0, 1500.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.out_dir = Some(dir.path().to_path_buf());
                    app.rows.push(Row {
                        input: input.clone(), output: Some(input.with_extension("sc")),
                        status: if converted { Status::Converted } else { Status::Failed },
                        progress: None, job: None, size: Some(bytes.len() as u64),
                        report: Some(json!({"ok": converted, "input": {"path": input, "format": "onshape_bundle"}})),
                    });
                    app
                });
            harness.run_steps(8);
            harness.get_by_label("Show bundle");
            harness.get_by_label("Send to Dutchman").click_accesskit();
            harness.run_steps(8);
            harness.get_by_label("Send the bundle");
            let card = harness.state().consent.card.as_ref().unwrap();
            assert_eq!(card.file.as_ref(), Some(&input));
            assert_eq!(card.prepared.source_format, "onshape-bundle");
            assert_eq!(card.prepared.parts[0].role, "Onshape bundle");
            assert_eq!(card.prepared.parts[0].bytes, bytes.len());
            assert!(card.prepared.bundle_sha256.is_some());
            assert!(card.folder.join("bundle.json.gz").is_file());
            assert!(!card.folder.join("submission.json").exists());
            let source = crate::onshape::ReportBundle::read(&input).unwrap().unwrap();
            assert_eq!(source.parts().unwrap()[0].bytes, bytes);
            harness
                .get_by_label("Send this bundle privately")
                .click_accesskit();
            harness.run_steps(8);
            let attachment = &harness.state().private_send.as_ref().unwrap().1;
            assert_eq!(attachment.path, input);
            assert!(attachment.bundle);
            assert_eq!(attachment.size, Some(bytes.len() as u64));
            harness.get_by_label("Private attachment: synthetic.onshape-bundle (bundle)");
        }
    }

    #[test]
    fn private_attachment_drives_the_panel_and_dm_on_both_sides_of_the_limit() {
        use egui_kittest::kittest::Queryable;
        static SHOWN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
        for (original_mb, bundle_mb) in [(60, 2), (2, 60)] {
            let dir = tempfile::tempdir().unwrap();
            let original = dir.path().join("original.f3d");
            let bundle = dir.path().join("selected-bundle.zip");
            std::fs::File::create(&original)
                .unwrap()
                .set_len(original_mb << 20)
                .unwrap();
            std::fs::File::create(&bundle)
                .unwrap()
                .set_len(bundle_mb << 20)
                .unwrap();
            let shown = &SHOWN;
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1600.0, 1000.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.file_manager = |path| {
                        SHOWN.lock().unwrap().push(path.to_path_buf());
                        Ok(())
                    };
                    app.rows.push(Row {
                        input: original.clone(),
                        output: None,
                        status: Status::Failed,
                        progress: None,
                        report: Some(json!({"ok": false,
                        "input": {"path": original, "format": "fusion_archive"},
                        "error": {"stage": "decode", "kind": "decode"}})),
                        job: None,
                        size: Some(original_mb << 20),
                    });
                    app
                });
            for file in [None, Some(bundle.clone())] {
                let ctx = h.ctx.clone();
                h.state_mut()
                    .act(Action::Private(0, file.clone()), &ctx)
                    .unwrap();
                h.run_steps(12);
                let mb = if file.is_some() {
                    bundle_mb
                } else {
                    original_mb
                };
                let path = file.as_ref().unwrap_or(&original);
                let steps = present::SendSteps::new(
                    h.state().report_policy.policy(),
                    Some(mb << 20),
                    h.state().rows[0].report.as_ref().unwrap(),
                    present::Surface::Desktop,
                );
                h.get_by_label(&steps.dm_text);
                if file.is_some() {
                    h.get_by_label("Private attachment: selected-bundle.zip (bundle)");
                } else {
                    assert!(h.query_by_label_contains("Private attachment:").is_none());
                }
                shown.lock().unwrap().clear();
                h.get_by_label(present::SEND_DM_BUTTON).click_accesskit();
                h.step();
                let text = h
                    .output()
                    .platform_output
                    .commands
                    .iter()
                    .find_map(|command| match command {
                        egui::OutputCommand::CopyText(text) => Some(text),
                        _ => None,
                    })
                    .unwrap();
                assert!(text.contains(&format!("Size: {mb} MB.")), "{text}");
                assert_eq!(
                    *shown.lock().unwrap(),
                    if steps.drag {
                        vec![path.clone()]
                    } else {
                        vec![]
                    }
                );
                h.run_steps(8);
                h.get_by_label(crate::i18n::text(
                    crate::i18n::Locale::En,
                    if steps.drag {
                        crate::i18n::Text::ReportPanelDmDoneDrag
                    } else {
                        crate::i18n::Text::ReportPanelDmDoneLink
                    },
                ));
            }
        }
    }

    #[test]
    fn whole_file_choice_opens_private_steps_without_sending() {
        use egui_kittest::kittest::Queryable;
        let dir = tempfile::tempdir().unwrap();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1100.0, 1500.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.out_dir = Some(dir.path().to_path_buf());
                app.rows.push(Row { input: PathBuf::from("synthetic.f3d"), output: None, status: Status::Failed,
                    progress: None, report: Some(json!({"ok": false, "input": {"path": "synthetic.f3d", "format_name": "Fusion"}, "error": {"stage": "decode", "kind": "decode"}})), job: None, size: Some(100) });
                app.open_consent(0).unwrap();
                app
            });
        harness.run_steps(8);
        let folder = harness
            .state()
            .consent
            .card
            .as_ref()
            .unwrap()
            .folder
            .clone();
        harness
            .get_by_label("Send the whole file privately")
            .click_accesskit();
        harness.step();
        assert!(harness.state().private_send.is_some());
        assert!(harness.state().consent.card.is_none());
        assert!(!folder.join("submission.json").exists());
    }

    #[test]
    fn a_dismissed_unfinished_run_stays_dismissed_until_another_one() {
        let (first, second) = (PathBuf::from("first.jsonl"), PathBuf::from("second.jsonl"));
        assert_eq!(undismissed(Some(first.clone()), Some(&first)), None);
        assert_eq!(
            undismissed(Some(second.clone()), Some(&first)),
            Some(second)
        );
        assert_eq!(undismissed(Some(first.clone()), None), Some(first));
        assert_eq!(undismissed(None, None), None);
    }

    #[test]
    fn part_positions_and_history_choices_default_and_roundtrip() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1200.0, 1800.0))
            .build_eframe(|cc| App::new(cc));
        harness.run_steps(8);
        assert!(!harness.state().options.no_verify);
        assert!(!harness.state().options.stored_placements);
        assert!(!harness.state().options.no_memory_check);
        harness.get_by_label("Advanced").click_accesskit();
        harness.run_steps(8);
        harness.get_by_label("Part positions").click_accesskit();
        harness.run_steps(8);
        harness.get_by_label("As first placed").click_accesskit();
        harness.run_steps(8);
        assert_eq!(
            harness.state().options.part_positions,
            dutchman_core::PartPositions::FirstPlaced
        );
        harness
            .get_by_label("Check feature history in SolidCraft")
            .click_accesskit();
        harness.run_steps(8);
        assert!(harness.state().options.no_verify);
        harness
            .get_by_label("Convert and check history even if memory is low")
            .click_accesskit();
        harness.run_steps(8);
        assert!(harness.state().options.no_memory_check);
        assert!(harness.state().options.no_verify);
    }

    #[test]
    fn preset_and_advanced_choices_map_to_shared_options() {
        let mut options = ConvertOptions::default();
        assert_eq!(options.preset, Preset::Standard);
        assert_eq!(options.choices(), Choices::of(Preset::Standard));
        for preset in [Preset::Fast, Preset::Standard, Preset::Full] {
            select_preset(&mut options, preset);
            assert_eq!(options.choices(), Choices::of(preset));
            for history in [true, false] {
                for sketches in [true, false] {
                    for joints in [true, false] {
                        set_choices(&mut options, history, sketches, joints);
                        assert_eq!(options.preset, preset);
                        assert_eq!(options.import_only, !history);
                        assert_eq!(options.no_sketches, !sketches);
                        assert_eq!(options.no_joints, !joints);
                        let base = Choices::of(preset);
                        assert_eq!(
                            options.choices(),
                            Choices {
                                history: base.history && history,
                                sketches: base.sketches && sketches,
                                joints: base.joints && joints,
                                history_within_budget: base.history_within_budget,
                            }
                        );
                    }
                }
            }
        }
        select_preset(&mut options, Preset::Standard);
        assert_eq!(options.choices(), Choices::of(Preset::Standard));
    }

    #[test]
    fn part_positions_restore_legacy_settings_and_remember_choices() {
        for import_only in [false, true] {
            let mut options = ConvertOptions::default();
            let custom = restore_choices(&mut options, &json!({"import_only": import_only}));
            assert_eq!(options.preset, Preset::Standard);
            assert_eq!(options.choices().history, !import_only);
            assert!(options.choices().sketches);
            assert!(options.choices().joints);
            assert_eq!(custom, import_only);
        }
        let mut options = ConvertOptions::default();
        assert!(!restore_choices(&mut options, &json!({})));
        select_preset(&mut options, Preset::Full);
        set_choices(&mut options, true, false, true);
        options.no_memory_check = true;
        options.no_verify = true;
        options.diagnostics_default = false;
        options.stored_placements = true;
        let saved = saved_choices(&options, true);
        let mut restored = ConvertOptions::default();
        assert!(restore_choices(&mut restored, &saved));
        assert_eq!(restored.preset, Preset::Full);
        assert_eq!(restored.choices(), options.choices());
        assert!(!restored.no_memory_check);
        assert!(restored.no_verify);
        // An older saved "save_diagnostics" choice changes nothing: every run keeps its log.
        assert!(restored.diagnostics_default);
        let mut older = ConvertOptions::default();
        restore_choices(
            &mut older,
            &json!({"preset": "full", "save_diagnostics": false}),
        );
        assert!(older.diagnostics_default);
        assert_eq!(
            restored.effective_part_positions(),
            dutchman_core::PartPositions::FirstPlaced
        );
        assert!(restored.diagnostics.is_none());
        for mode in [
            dutchman_core::PartPositions::Smart,
            dutchman_core::PartPositions::LastShown,
            dutchman_core::PartPositions::FirstPlaced,
        ] {
            options.stored_placements = false;
            options.part_positions = mode;
            let mut restored = ConvertOptions::default();
            restore_choices(&mut restored, &saved_choices(&options, true));
            assert_eq!(restored.effective_part_positions(), mode);
        }
        let mut legacy = ConvertOptions::default();
        restore_choices(&mut legacy, &json!({"stored_placements":true}));
        assert_eq!(
            legacy.effective_part_positions(),
            dutchman_core::PartPositions::FirstPlaced
        );
    }

    #[test]
    fn run_log_completion_renames_only_its_rows_and_marks_stopped() {
        for stopped in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let running = dir
                .path()
                .join("2026-11-02_163710_dutchman-0.2.6_running.jsonl");
            let prior = dir
                .path()
                .join("2026-11-02_150000_dutchman-0.2.6_failed.jsonl");
            std::fs::write(&running, "").unwrap();
            let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
                let mut app = App::new(cc);
                app.diagnostic_path = Some(running.clone());
                app.diagnostic_automatic = true;
                app.diagnostic_stopped = stopped;
                app.row_logs.insert(0, prior.clone());
                app.row_logs.insert(1, running.clone());
                app.rows = (0..2)
                    .map(|_| Row {
                        input: PathBuf::from("synthetic.f3d"),
                        output: None,
                        status: Status::Failed,
                        report: Some(json!({"ok": false})),
                        progress: None,
                        job: None,
                        size: None,
                    })
                    .collect();
                let prepared = dutchman::report_send::Prepared::new(
                    "0123456789abcdef",
                    "f3d",
                    "decode",
                    None,
                    dir.path(),
                )
                .unwrap();
                let mut card =
                    crate::report_consent::Card::new(1, prepared, dir.path().to_path_buf());
                card.log = Some(running.clone());
                card.log_ready = false;
                app.consent.card = Some(card);
                app.sender.send(Message::Done).unwrap();
                app
            });
            harness.run_steps(2);
            let app = harness.state();
            assert_eq!(app.row_logs.get(&0), Some(&prior));
            let finished = app.row_logs.get(&1).unwrap();
            assert_eq!(Some(finished), app.diagnostic_path.as_ref());
            assert!(finished.is_file());
            let card = app.consent.card.as_ref().unwrap();
            assert_eq!(card.log.as_ref(), Some(finished));
            assert!(card.log_ready);
            assert!(finished.to_str().unwrap().ends_with(if stopped {
                "_stopped.jsonl"
            } else {
                "_failed.jsonl"
            }));
            assert!(!running.exists());
        }
    }

    #[test]
    fn diagnostics_setting_and_unfinished_notice_are_available_and_dismissable() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1200.0, 1600.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.unfinished_diagnostic =
                    Some(PathBuf::from("diagnostics/2026-10-29_201500.jsonl"));
                app
            });
        harness.run_steps(8);
        harness.get_by_label("Open diagnostics folder");
        harness.get_by_label("Open its log folder");
        harness.get_by_label("The last run didn't finish.");
        // Toggle through accessibility rather than a pointer position, which depends on how
        // the platform's fonts lay the form out.
        // Every run keeps its log: there is no checkbox to turn that off.
        assert!(harness
            .query_by_label("Save a diagnostic log (no names or contents from your file)")
            .is_none());
        harness.get_by_label("Dismiss").click_accesskit();
        harness.run_steps(8);
        assert!(harness.state().unfinished_diagnostic.is_none());
    }

    #[test]
    fn changing_a_checkbox_marks_custom_and_selecting_a_preset_resets_it() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 1400.0))
            .build_eframe(|cc| App::new(cc));
        harness.run_steps(8);
        harness.get_by_label("Advanced").click_accesskit();
        harness.run_steps(8);
        harness.get_by_label("Feature history").click_accesskit();
        harness.run_steps(8);
        assert!(harness.state().custom);
        assert!(harness.state().options.import_only);
        assert_eq!(harness.state().options.preset, Preset::Standard);
        harness
            .get_by_value("Custom (based on Standard)")
            .click_accesskit();
        // The preset menu can take more than one frame to open on a slow runner.
        for _ in 0..60 {
            harness.step();
            if harness.query_by_label("Full").is_some() {
                break;
            }
        }
        harness.get_by_label("Full").click_accesskit();
        // The menu's closing animation can outlast `run`'s step limit on a slow runner.
        harness.run_steps(8);
        assert!(!harness.state().custom);
        assert_eq!(harness.state().options.choices(), Choices::of(Preset::Full));
    }

    #[test]
    fn designs_header_keeps_the_full_estimate_and_path() {
        use egui_kittest::kittest::Queryable;
        let folder = PathBuf::from(
            "/synthetic/designs/a-long-folder-for-mechanical-projects/another-long-folder-for-working-copies/current-designs",
        );
        for (count, sentence) in [
            (
                1,
                "1 design needs under 0.1 GB of memory at peak and under a minute in total to convert.",
            ),
            (
                3,
                "3 designs need under 0.1 GB of memory at peak and under 3 min in total to convert.",
            ),
        ] {
            for size in [crate::FIT_SIZE, [900.0, 800.0]] {
                let mut h = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(size[0], size[1]))
                    .build_eframe(|cc| {
                        let mut app = App::new(cc);
                        app.inputs = vec![folder.clone()];
                        app.size_inputs = Some(app.inputs.clone());
                        app.estimate_key = Some(app.current_estimate_key());
                        app.estimates = (0..count)
                            .map(|index| {
                                (
                                    folder.join(format!("synthetic-{index}.f3d")),
                                    Some(Estimate {
                                        peak_bytes: 1,
                                        seconds: 1,
                                        seconds_exact: 1.0,
                                        band: 0.3,
                                        memory_band: 0.3,
                                        time_band: None,
                                        history_memory_uncertain: false,
                                    }),
                                )
                            })
                            .collect();
                        app
                    });
                h.run_steps(8);
                // The entry shows its name, with the full path in the tooltip.
                let paragraph = format!("{} — {sentence}", file_name(&folder));
                let text_rect = h.get_by_label(&paragraph).rect();
                let remove = h.get_by_label("Remove").rect();
                assert!(text_rect.right() < remove.left());
                assert!(remove.top() >= h.get_by_label("1. ADD YOUR DESIGNS").rect().bottom());
                let mut found = 0;
                let mut hover = None;
                for shape in &h.output().shapes {
                    if let egui::Shape::Text(text) = &shape.shape {
                        if text.galley.text() == paragraph {
                            assert!(!text.galley.elided);
                            assert!(!text.galley.text().ends_with('…'));
                            assert_eq!(text.galley.job.sections.len(), 2);
                            for (section, style) in text
                                .galley
                                .job
                                .sections
                                .iter()
                                .zip([TextStyle::Body, TextStyle::Small])
                            {
                                assert_eq!(section.format.font_id, style.resolve(&h.ctx.style()));
                            }
                            found += 1;
                            let last_row = text.galley.rows.last().unwrap();
                            hover = Some(
                                text.pos + last_row.rect_without_leading_space().center().to_vec2(),
                            );
                        }
                    }
                }
                assert_eq!(found, 1);
                h.ctx
                    .style_mut(|style| style.interaction.tooltip_delay = 0.0);
                // Hover painted text; a wrapped paragraph's center may be blank.
                h.hover_at(hover.unwrap());
                h.run_steps(8);
                let mut tooltip = "Memory is the highest per-file estimate; total time is the sum of the per-file estimates. Files without estimates are excluded.".to_owned();
                for index in 0..count {
                    tooltip.push_str(&format!("\nsynthetic-{index}.f3d needs under 0.1 GB of memory and under a minute to convert."));
                }
                h.get_by_label(&format!("{}\n{tooltip}", display(&folder)));
            }
        }
    }

    #[test]
    fn several_files_use_peak_memory_and_sum_displayed_times() {
        let mut h = egui_kittest::Harness::builder().build_eframe(|cc| {
            let mut app = App::new(cc);
            let first = PathBuf::from("first.f3d");
            let second = PathBuf::from("second.f3d");
            app.inputs = vec![first.clone(), second.clone()];
            let estimate = Estimate {
                peak_bytes: 400_000_000,
                seconds: 61,
                seconds_exact: 61.0,
                band: 0.3,
                memory_band: 0.3,
                time_band: Some(0.3),
                history_memory_uncertain: false,
            };
            app.estimates = vec![
                (first, Some(estimate)),
                (
                    second,
                    Some(Estimate {
                        peak_bytes: 200_000_000,
                        seconds: 1,
                        seconds_exact: 1.0,
                        ..estimate
                    }),
                ),
            ];
            app.size_inputs = Some(app.inputs.clone());
            app.estimate_key = Some(app.current_estimate_key());
            app
        });
        h.run_steps(8);
        let (text, hover, _) = h.state().selection_estimate().unwrap();
        assert_eq!(
            text,
            "2 designs need about 0.4 GB of memory at peak and under 3 min in total to convert."
        );
        assert!(
            hover.contains("first.f3d needs about 0.4 GB of memory and about 2 min to convert.")
        );
        assert!(hover
            .contains("second.f3d needs about 0.2 GB of memory and under a minute to convert."));
    }

    #[test]
    fn a_solidworks_history_adds_a_sentence_and_other_files_do_not() {
        let folder = tempfile::tempdir().unwrap();
        let part = folder.path().join("part.sldprt");
        let fusion = folder.path().join("part.f3d");
        let sizes = |format| dutchman::choices::Sizes {
            format,
            bytes: 4 << 20,
            members: 1,
        };
        let files = [
            (part, sizes(dutchman_core::Format::SolidWorksPart)),
            (fusion, sizes(dutchman_core::Format::FusionArchive)),
        ];
        for (count, import_only, no_verify, noted) in [
            (1, false, false, true),
            (1, false, true, true),
            (1, true, false, false),
            (2, false, false, true),
            (2, false, true, true),
            (2, true, true, false),
        ] {
            let mut h = egui_kittest::Harness::builder().build_eframe(|cc| {
                let mut app = App::new(cc);
                app.options.import_only = import_only;
                app.options.no_verify = no_verify;
                app
            });
            let app = h.state_mut();
            let files = &files[..count];
            app.inputs = files.iter().map(|(path, _)| path.clone()).collect();
            app.sizes = files
                .iter()
                .map(|(path, sizes)| (path.clone(), Some(*sizes)))
                .collect();
            app.estimates = files
                .iter()
                .map(|(path, sizes)| (path.clone(), app.desktop_parts(*sizes).map(|p| p.total)))
                .collect();
            let (text, hover, _) = app.selection_estimate().unwrap();
            assert_eq!(text.ends_with(HISTORY_MEMORY_SENTENCE), noted, "{text}");
            assert!(!text.contains(HISTORY_MEMORY_NOTE), "{text}");
            assert!(!hover.contains(HISTORY_MEMORY_NOTE), "{hover}");
            for line in hover.lines().filter(|line| line.starts_with("part.f3d")) {
                assert!(!line.contains(HISTORY_MEMORY_SENTENCE), "{line}");
            }
        }
    }

    #[test]
    fn tiny_estimates_use_lower_bounds() {
        use egui_kittest::kittest::Queryable;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 1400.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                let input = PathBuf::from("synthetic.f3d");
                app.inputs = vec![input.clone()];
                app.size_inputs = Some(app.inputs.clone());
                app.estimate_key = Some(app.current_estimate_key());
                app.estimates = vec![(
                    input,
                    Some(Estimate {
                        peak_bytes: 1,
                        seconds: 1,
                        seconds_exact: 1.0,
                        band: 0.3,
                        memory_band: 0.3,
                        time_band: None,
                        history_memory_uncertain: false,
                    }),
                )];
                app
            });
        harness.run_steps(8);
        assert!(harness
            .query_by_label(
                "synthetic.f3d needs under 0.1 GB of memory and under a minute to convert."
            )
            .is_some());
    }

    #[test]
    fn queued_estimates_ignore_old_choices_and_show_current_numbers() {
        use egui_kittest::kittest::Queryable;
        let input = PathBuf::from("synthetic.f3d");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 1400.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.inputs = vec![input.clone()];
                app.size_inputs = Some(app.inputs.clone());
                app.estimate_key = Some(app.current_estimate_key());
                app.estimate_generation = 2;
                app.sender
                    .send(Message::Estimated {
                        sizes: Vec::new(),
                        generation: 1,
                        files: vec![(
                            input.clone(),
                            Some(Estimate {
                                peak_bytes: 90_000_000_000,
                                seconds: 60,
                                seconds_exact: 60.0,
                                band: 0.3,
                                memory_band: 0.3,
                                time_band: Some(0.3),
                                history_memory_uncertain: false,
                            }),
                        )],
                        available: Some(1_000_000_000),
                    })
                    .unwrap();
                app.sender
                    .send(Message::Estimated {
                        sizes: Vec::new(),
                        generation: 2,
                        files: vec![(
                            input.clone(),
                            Some(Estimate {
                                peak_bytes: 2_500_000_000,
                                seconds: 121,
                                seconds_exact: 121.0,
                                band: 0.3,
                                memory_band: 0.3,
                                time_band: Some(0.3),
                                history_memory_uncertain: false,
                            }),
                        )],
                        available: Some(4_000_000_000),
                    })
                    .unwrap();
                app
            });
        harness.run_steps(8);
        assert!(harness
            .query_by_label(
                "synthetic.f3d needs about 2.5 GB of memory and about 3 min to convert."
            )
            .is_some());
        assert!(harness.query_by_label("4.0 GB of memory free").is_some());
        assert!(harness
            .query_by_label(
                "synthetic.f3d needs about 90.0 GB of memory and about 1 min to convert."
            )
            .is_none());
    }

    #[test]
    fn unknown_or_zero_memory_has_no_free_memory_label() {
        use egui_kittest::kittest::Queryable;
        for available in [None, Some(0)] {
            let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
                let mut app = App::new(cc);
                app.available = available;
                app.size_inputs = Some(app.inputs.clone());
                app.estimate_key = Some(app.current_estimate_key());
                app
            });
            harness.run_steps(8);
            assert_eq!(
                harness
                    .query_all_by_label_contains("GB of memory free")
                    .count(),
                0
            );
        }
    }

    mod loss_fixture {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/losses.rs"
        ));
    }

    #[test]
    fn expanded_loss_labels_stay_inside_the_card() {
        use egui_kittest::kittest::Queryable;
        let row = Row {
            input: PathBuf::from("synthetic.f3d"),
            output: Some(PathBuf::from("converted/synthetic.sc")),
            status: Status::Converted,
            progress: None,
            job: None,
            size: None,
            report: Some(loss_fixture::report()),
        };
        let view = row.view();
        let lines = &view.components[0].lines;
        assert_eq!(lines.len(), 2);
        assert_eq!(view.developer_details.len(), 1);
        for width in [520.0, 1000.0] {
            let mut installed = false;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 900.0))
                .build_state(
                    |ctx, card_rect| {
                        // Font definitions take effect on the following frame.
                        if !installed {
                            theme::install(ctx);
                            installed = true;
                            return;
                        }
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let p = *theme::palette(ui);
                            *card_rect = card(ui, &p, |ui| {
                                row_ui(
                                    ui,
                                    &p,
                                    0,
                                    &row,
                                    &view,
                                    true,
                                    false,
                                    None,
                                    1,
                                    crate::i18n::Locale::default(),
                                );
                            })
                            .rect;
                        });
                    },
                    egui::Rect::NOTHING,
                );
            harness.run_steps(8);
            harness.get_by_label(&view.loss_summary).click_accesskit();
            harness.run_steps(8);
            let card_rect = *harness.state();
            assert!(card_rect.left() >= 0.0 && card_rect.right() <= width);
            for loss in lines {
                let label = format!("{}{}", loss.level, loss.text);
                let rect = harness.get_by_label(&label).rect();
                assert!(
                    rect.left() >= card_rect.left() && rect.right() <= card_rect.right(),
                    "{width}px: loss {label} at {rect:?} exceeds card {card_rect:?}"
                );
            }
        }
    }

    #[test]
    fn loss_prose_wraps_at_spaces() {
        let mut installed = false;
        let mut harness = egui_kittest::Harness::builder().build_ui(|ui| {
            if !installed {
                theme::install(ui.ctx());
                installed = true;
                return;
            }
            let p = *theme::palette(ui);
            ui.set_width(240.0);
            loss_line(
                ui,
                &p,
                &present::LossLine {
                    level: "Info".into(),
                    text: "ordinary words should wrap at spaces whenever they fit on a line".into(),
                    full_text: String::new(),
                },
            );
        });
        harness.run_steps(2);
        // Inspect the actual rendered paragraph, including the colored severity prefix.
        let output = harness.output();
        let galley = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(&text.galley),
                _ => None,
            })
            .unwrap();
        assert!(galley.rows.len() > 1);
        for row in galley.rows.iter().take(galley.rows.len() - 1) {
            assert!(row.glyphs.last().unwrap().chr.is_whitespace());
        }
    }

    #[test]
    fn history_budget_note_is_visible_with_losses_collapsed() {
        use egui_kittest::kittest::Queryable;
        let message = "feature history left out: this assembly needs about 8 GB with history and 4 GB are free; use the full preset to keep it";
        let row = Row {
            input: PathBuf::from("synthetic.f3z"),
            output: Some(PathBuf::from("out.solidcraft")),
            status: Status::Converted,
            progress: None,
            job: None,
            size: None,
            report: Some(json!({"ok": true, "mode": "import", "losses": [
                {"level": "Info", "subject": "history", "message": message}
            ]})),
        };
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 600.0))
            .build_ui(|ui| {
                theme::install(ui.ctx());
                let p = *theme::palette(ui);
                row_ui(
                    ui,
                    &p,
                    0,
                    &row,
                    &row.view(),
                    true,
                    false,
                    None,
                    1,
                    crate::i18n::Locale::default(),
                );
            });
        harness.run_steps(8);
        assert!(harness.query_by_label(message).is_some());
    }

    #[test]
    fn a_design_without_history_says_why_once() {
        let report = json!({"ok": true, "losses": [
            {"level": "Info", "subject": "history", "message": "flattened: the design carries no feature history"},
            {"level": "Info", "subject": "history", "message": "sketches kept as geometry"}]});
        let (outcome, notes) = outcome_and_history("Geometry without history.", Some(&report));
        assert_eq!(
            outcome,
            "Geometry without history: the design carries no feature history."
        );
        assert_eq!(notes, ["sketches kept as geometry"]);
        // A reason already in the outcome line is not repeated under it.
        let (outcome, notes) = outcome_and_history(
            "Geometry without history (flattened: fillet is not mapped yet).",
            Some(&report),
        );
        assert_eq!(
            outcome,
            "Geometry without history (flattened: fillet is not mapped yet)."
        );
        assert_eq!(notes, ["sketches kept as geometry"]);
        // Editable history keeps its notes as they are.
        let (outcome, notes) = outcome_and_history("Editable history; unverified.", Some(&report));
        assert_eq!(outcome, "Editable history; unverified.");
        assert_eq!(notes.len(), 2);
    }

    #[test]
    fn result_labels_keep_their_history_colors() {
        for palette in [&theme::DAY, &theme::NIGHT] {
            for (report, label, colour) in [
                (
                    json!({"ok": true, "mode": "import", "input": {"format": "module_board"}}),
                    "Converted",
                    palette.spectre,
                ),
                (
                    json!({"ok": true, "mode": "partial_history"}),
                    "Partly converted",
                    palette.lantern_text,
                ),
                (
                    json!({"ok": true, "mode": "import"}),
                    "Converted, no history",
                    palette.lantern_text,
                ),
                (
                    json!({"ok": true}),
                    "Converted, no history",
                    palette.lantern_text,
                ),
                (
                    json!({"ok": true, "mode": "history", "verification": {"status": "flattened"}}),
                    "Converted, no history",
                    palette.lantern_text,
                ),
                (
                    json!({"ok": true, "mode": "history"}),
                    "Converted",
                    palette.spectre,
                ),
                (json!({"ok": false}), "Failed", palette.danger),
            ] {
                let view = FileView::from_report(&report);
                assert_eq!(view.status_word, label);
                assert_eq!(result_colour(palette, Some(&report), &view), colour);
            }
        }
    }

    #[test]
    fn result_list_uses_shared_strings() {
        use egui_kittest::kittest::Queryable;
        let reports = [
            json!({"ok": true, "mode": "history", "history": {"mapped": 3, "total": 3},
                "verification": {"status": "verified"}, "losses": []}),
            json!({"ok": true, "mode": "import", "verification": {"status": "flattened", "reason": "fillet is not mapped yet"},
                "losses": [{"level": "Degraded", "subject": "history", "message": "flattened: fillet is not mapped yet"}]}),
            json!({"ok": true, "completeness": {"placed": 1, "placed_empty": 1, "placements": 3, "left_out": [{"file": "pin.ipt", "count": 1, "reason": "not found", "stage": "input"}]},
                "losses": [{"level": "Dropped", "subject": "occurrence", "message": "pin.ipt: not found at its stored path"}]}),
            json!({"ok": false, "error": {"message": "cannot read this design: no geometry could be read", "stage": "decode", "upstream": "cadmpeg"}}),
        ];
        let rows: Vec<Row> = reports
            .into_iter()
            .enumerate()
            .map(|(n, report)| Row {
                input: PathBuf::from(format!("design-{n}.f3d")),
                output: Some(PathBuf::from(format!("converted/design-{n}.solidcraft"))),
                status: if report.get("ok") == Some(&Value::Bool(true)) {
                    Status::Converted
                } else {
                    Status::Failed
                },
                report: Some(report),
                progress: None,
                job: None,
                size: None,
            })
            .collect();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 1200.0))
            .build_ui(|ui| {
                theme::install(ui.ctx());
                let p = *theme::palette(ui);
                for (index, row) in rows.iter().enumerate() {
                    card(ui, &p, |ui| {
                        row_ui(
                            ui,
                            &p,
                            index,
                            row,
                            &row.view(),
                            true,
                            false,
                            None,
                            1,
                            crate::i18n::Locale::default(),
                        );
                    });
                    ui.add_space(theme::SPACE_2);
                }
            });
        harness.run_steps(8);
        for label in [
            "Editable history, 3 of 3 features rebuilt; verified in SolidCraft.",
            "Geometry without history (flattened: fillet is not mapped yet).",
            "Incomplete",
            "1 of 3 components placed; 1 placed empty, no joints",
            "1 part file was not found: pin.ipt",
            "Losses: 1 Degraded",
            "Losses: 1 Dropped",
            "cannot read this design: no geometry could be read",
        ] {
            assert!(harness.query_by_label(label).is_some(), "missing {label}");
        }
        // Every finished card, clean or not, has the way to report it.
        assert_eq!(harness.query_all_by_label(REPORT_THIS_FILE).count(), 4);
        use egui_kittest::kittest::NodeT;
        let labels = harness
            .query_all_by(|node| node.label().is_some())
            .filter_map(|node| node.accesskit_node().label())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(dir) = std::env::var_os("DUTCHMAN_PRESENT_SCREENSHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(&dir).join("synthetic-results.txt"), &labels).unwrap();

            harness
                .render()
                .unwrap()
                .save(PathBuf::from(&dir).join("synthetic-results.png"))
                .unwrap();
            if let Some(before) = std::env::var_os("DUTCHMAN_PRESENT_COMPARE") {
                assert_eq!(
                    std::fs::read_to_string(PathBuf::from(&before).join("synthetic-results.txt"))
                        .unwrap(),
                    labels
                );
                let before = image::open(PathBuf::from(before).join("synthetic-results.png"))
                    .unwrap()
                    .to_rgba8();
                let after = image::open(PathBuf::from(dir).join("synthetic-results.png"))
                    .unwrap()
                    .to_rgba8();
                assert_eq!(before.dimensions(), after.dimensions());
                let changed = before
                    .pixels()
                    .zip(after.pixels())
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(changed, 0, "result list pixels changed");
            }
        }
    }

    #[test]
    fn folder_progress_selects_the_oldest_file_and_counts_only_active_others() {
        let row = |name: &str, status, elapsed_ms, step_ms| Row {
            input: PathBuf::from(name),
            output: None,
            status,
            report: None,
            job: None,
            size: None,
            progress: Some(dutchman_core::ProgressEvent {
                stage: dutchman_core::Stage::Map,
                elapsed_ms,
                designs_read: 261,
                designs_total: Some(264),
                job: None,
                assembly: None,
                heartbeat: true,
                running: Some(dutchman_core::RunningStep {
                    kind: dutchman_core::StepKind::CheckingHistory,
                    name: Some("Bracket".into()),
                    elapsed_ms: step_ms,
                    usual_ms: 60_000,
                    limit_ms: None,
                    consequence: None,
                    feature: None,
                }),
            }),
        };
        let mut rows = vec![
            row("finished.iam", Status::Converted, 999_000, 999_000),
            row("newer.iam", Status::Converting, 120_000, 90_000),
            row("Assembly.iam", Status::Converting, 151_000, 61_000),
            row("waiting.iam", Status::Waiting, 999_000, 999_000),
        ];
        assert_eq!(
            running_file_line(&rows).unwrap(),
            "Assembly.iam: building history (1 other file running)\nStill checking Bracket (rebuilt history) in SolidCraft: 1 min 1 s (--no-verify skips this step)"
        );
        rows.push(row("another.iam", Status::Converting, 10_000, 10_000));
        assert!(running_file_line(&rows)
            .unwrap()
            .contains(" (2 other files running)\n"));
        rows[2].status = Status::Converted;
        assert!(running_file_line(&rows)
            .unwrap()
            .starts_with("newer.iam: building history ("));
        rows[1].status = Status::Converted;
        rows[4].progress = None;
        assert_eq!(
            running_file_line(&rows).unwrap(),
            "another.iam: reading\nReading the file: 0 s"
        );
        rows[4].status = Status::Converted;
        assert!(running_file_line(&rows).is_none());
    }

    #[test]
    fn converting_cards_show_stage_counts_and_elapsed_time() {
        use egui_kittest::kittest::Queryable;
        for total in [Some(4), None] {
            let event = dutchman_core::ProgressEvent {
                stage: dutchman_core::Stage::Decode,
                elapsed_ms: 61_000,
                designs_read: 2,
                designs_total: total,
                job: None,
                assembly: None,
                heartbeat: true,
                running: None,
            };
            let row = Row {
                input: PathBuf::from("assembly.f3z"),
                output: None,
                status: Status::Converting,
                progress: Some(event.clone()),
                report: None,
                job: None,
                size: None,
            };
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1200.0, 400.0))
                .build_ui(|ui| {
                    theme::install(ui.ctx());
                    let p = *theme::palette(ui);
                    row_ui(
                        ui,
                        &p,
                        0,
                        &row,
                        &row.view(),
                        true,
                        false,
                        None,
                        1,
                        crate::i18n::Locale::default(),
                    );
                });
            harness.run_steps(2);
            assert!(harness.query_by_label(&event.running_line()).is_some());
            assert!(harness.query_by_label("1 min 1 s elapsed").is_some());
        }
    }

    #[test]
    fn a_blocked_checker_shows_the_recovery_message() {
        use egui_kittest::kittest::Queryable;
        let message =
            "macOS has not yet allowed SolidCraft to run: open SolidCraft once from Applications.";
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 680.0))
            .build_eframe(move |cc| {
                let mut app = App::new(cc);
                app.checker = Err(dutchman_solidcraft::NoCli::Blocked(message.to_owned()));
                app
            });
        harness.run_steps(8);
        assert!(harness.query_by_label(message).is_some());
    }
    #[test]
    fn onshape_captured_step_controls_and_report() {
        use egui_kittest::kittest::Queryable;
        use std::io::Write;
        for present in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("Sketch.onshape-bundle");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&source).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(br#"{"root_element":"studio"}"#).unwrap();
            if present {
                zip.start_file("partstudios/studio/export.step", options)
                    .unwrap();
                zip.write_all(b"synthetic STEP").unwrap();
            }
            zip.finish().unwrap();
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.rows.push(Row {
                        input: source.clone(),
                        output: None,
                        status: Status::Converted,
                        progress: None,
                        job: None,
                        size: None,
                        report: Some(json!({"ok":true,"input":{"format":"onshape_bundle"}})),
                    });
                    app
                });
            h.run_steps(8);
            assert_eq!(h.query_by_label("Add matching STEP").is_some(), !present);
            assert!(h.query_by_label("→ ").is_none());
            assert_eq!(
                h.query_by_label(present::SEND_STEP_TITLE).is_some(),
                !present
            );
        }
    }

    #[test]
    fn onshape_assembly_preference_persists_and_reaches_fetch_options() {
        use egui_kittest::kittest::Queryable;
        #[derive(Default)]
        struct Storage(std::collections::HashMap<String, String>);
        impl eframe::Storage for Storage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn flush(&mut self) {}
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|cc| {
                let mut app = App::new(cc);
                app.preview_onshape(Some("Test designer"));
                app.onshape.open = true;
                app.set_output_picker_for_test(|_, _| {});
                app
            });
        h.run_steps(8);
        assert!(!h.state().onshape.assembly_step);
        h.get_by_label(crate::i18n::text(
            crate::i18n::Locale::En,
            crate::i18n::Text::OnshapeAssemblyStep,
        ))
        .click_accesskit();
        h.run_steps(3);
        assert!(h.state().onshape.assembly_step);
        let mut storage = Storage::default();
        eframe::App::save(h.state_mut(), &mut storage);
        let stored: Value =
            serde_json::from_str(&eframe::Storage::get_string(&storage, SETTINGS_KEY).unwrap())
                .unwrap();
        let restored = crate::onshape::Panel::new(&h.ctx).restore_settings(Some(&stored));
        assert!(restored.assembly_step);
        h.state_mut().onshape = restored;
        let link = "https://cad.onshape.com/documents/111111111111111111111111/v/222222222222222222222222/e/333333333333333333333333";
        let ctx = h.ctx.clone();
        h.state_mut()
            .open_source(crate::paste::Source::Onshape(link.into()), &ctx);
        let options = crate::onshape::step_fetch_options(
            link.into(),
            std::path::Path::new("/tmp/demo"),
            None,
            None,
            h.state().intake.assembly_step,
        )
        .unwrap();
        assert!(options.assembly_step);
        assert!(h.state().intake.choosing_output.is_some());
    }

    #[test]
    fn onshape_step_screenshots() {
        use egui_kittest::kittest::Queryable;
        use std::io::Write;
        let Some(dir) = std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").map(PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let source = PathBuf::from("/tmp/demo/Bracket.onshape-bundle");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&source).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(br#"{"root_element":"studio"}"#).unwrap();
        zip.start_file("partstudios/studio/export.step", options)
            .unwrap();
        zip.write_all(b"synthetic STEP attachment").unwrap();
        zip.finish().unwrap();
        for (locale, tag) in [
            (crate::i18n::Locale::En, "en"),
            (crate::i18n::Locale::De, "de"),
        ] {
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.onshape_locale = locale;
                    app.preview_solidcraft(Some("0.57.0"));
                    app.checker = Ok(PathBuf::from("/tmp/demo/solidcraft-cli"));
                    app.out_dir = Some(PathBuf::from("/tmp/demo"));
                    app.rows.push(Row {
                        input: source.clone(),
                        output: None,
                        status: Status::Converted,
                        progress: None,
                        job: None,
                        size: None,
                        report: Some(json!({"ok":true,"input":{"format":"onshape_bundle"}})),
                    });
                    app
                });
            h.run_steps(8);
            h.get_by_label(crate::i18n::text(
                locale,
                crate::i18n::Text::OnshapeSaveStep,
            ));
            if std::env::var_os("DUTCHMAN_GUI_OPTION_ONLY").is_none() {
                h.render()
                    .unwrap()
                    .save(dir.join(format!("onshape-save-step-{tag}.png")))
                    .unwrap();
            }
            assert!(h.query_by_label("Add matching STEP").is_none());
            assert!(h.query_by_label("→ ").is_none());
            if std::env::var_os("DUTCHMAN_GUI_OPTION_ONLY").is_none() {
                h.get_by_label(REPORT_THIS_FILE).click_accesskit();
                h.run_steps(8);
                assert!(h.query_by_label(present::SEND_STEP_TITLE).is_none());
                h.render()
                    .unwrap()
                    .save(dir.join(format!("onshape-captured-step-{tag}.png")))
                    .unwrap();
            }
            h.state_mut().preview_onshape(Some("Test designer"));
            h.state_mut().onshape.open = true;
            h.state_mut().onshape.locale = locale;
            h.state_mut().onshape.link = "https://cad.onshape.com/documents/111111111111111111111111/v/222222222222222222222222/e/333333333333333333333333".into();
            h.run_steps(8);
            h.get_by_label(crate::i18n::text(
                locale,
                crate::i18n::Text::OnshapeAssemblyStep,
            ));
            h.render()
                .unwrap()
                .save(dir.join(format!("onshape-assembly-option-{tag}.png")))
                .unwrap();
        }
    }

    /// Each string of the "These files already exist" window with the English it had before it
    /// moved to the catalogs.
    const REPLACE_WINDOW_PLAIN: &[(crate::i18n::Text, &str)] = &[
        (crate::i18n::Text::ReplaceWindowHeading, "These files already exist"),
        (
            crate::i18n::Text::ReplaceWindowExplain,
            "Choose what happens to each before the conversion starts. Nothing will be asked while it runs.",
        ),
        (crate::i18n::Text::ReplaceWindowReplaceAll, "Replace all"),
        (crate::i18n::Text::ReplaceWindowKeepAll, "Keep all"),
        (crate::i18n::Text::ReplaceWindowReplace, "Replace"),
        (crate::i18n::Text::ReplaceWindowKeepBoth, "Keep both"),
        (crate::i18n::Text::ReplaceWindowStart, "Start"),
        (crate::i18n::Text::ReplaceWindowCancel, "Cancel"),
    ];

    #[test]
    fn the_replace_window_reads_as_before_in_a_language_with_every_string_pending() {
        for locale in [crate::i18n::Locale::En, crate::i18n::Locale::Pending] {
            for (text, english) in REPLACE_WINDOW_PLAIN {
                assert_eq!(crate::i18n::text(locale, *text), *english, "{text:?}");
            }
        }
    }

    #[test]
    fn the_replace_window_draws_its_text_from_the_catalog() {
        use egui_kittest::kittest::Queryable;
        for (locale, one, many, continue_label) in [
            (crate::i18n::Locale::En, "A design appeared while converting. Replace it, or keep both?", "These designs appeared while converting. Replace them, or keep both?", "Continue"),
            (crate::i18n::Locale::De, "Während der Konvertierung ist eine Konstruktion hinzugekommen. Ersetzen oder beide behalten?", "Während der Konvertierung sind diese Konstruktionen hinzugekommen. Ersetzen oder beide behalten?", "Weiter"),
        ] {
            for late in [false, true] {
                for count in [1, 3] {
                    let mut h = egui_kittest::Harness::builder()
                        .with_size(egui::vec2(1280.0, 800.0))
                        .build_eframe(move |cc| {
                            let mut app = App::new(cc);
                            app.sync_state_path = None;
                            app.replace_locale = locale;
                            app.replace_confirm = Some((0..count).map(|n| dutchman::batch::Collision {
                                output: PathBuf::from(format!("/tmp/demo/Converted/part-{n}.sc")),
                                reason: "not made by Dutchman",
                                replace: false,
                            }).collect());
                            if late { app.collision_rows.push(0); }
                            app
                        });
                    h.run_steps(4);
                    if late {
                        h.get_by_label(if count == 1 { one } else { many });
                        h.get_by_label(continue_label);
                        assert!(h.query_all_by_label("Start").next().is_none());
                    } else {
                        for (text, _) in REPLACE_WINDOW_PLAIN {
                            assert!(h.query_all_by_label(crate::i18n::text(locale, *text)).next().is_some(), "{text:?}");
                        }
                        assert!(h.query_all_by_label(continue_label).next().is_none());
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
#[path = "report_flow_tests.rs"]
mod report_flow_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod sync_activation_tests {
    use super::*;

    #[test]
    fn stopped_helper_uses_discovered_program_and_background_entry_point() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) {
            "dutchman-sync.exe"
        } else {
            "dutchman-sync"
        };
        let helper = dir.path().join(name);
        std::fs::write(&helper, []).unwrap();
        let app = dir.path().join("dutchman-gui");
        assert!(sync_helper_installed(&app, None));
        activate_sync(&app, None, |program, args| {
            assert_eq!(program, helper);
            assert_eq!(args, ["--background"]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn the_keep_up_to_date_button_starts_sync_with_both_folders() {
        let command = sync_add_command(
            Path::new("/apps/dutchman-sync"),
            Path::new("/cad/Parts"),
            Path::new("/cad/Parts (SolidCraft)"),
        );
        assert_eq!(command.get_program(), "/apps/dutchman-sync");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--add", "/cad/Parts", "/cad/Parts (SolidCraft)"]);
    }
}

#[cfg(test)]
mod sync_refresh_tests {
    use super::*;
    #[test]
    fn sync_publication_requests_a_new_scan() {
        let mut list = SyncList::default();
        let mut state = dutchman::sync_state::State::default();
        list.observe_shared(state.clone());
        list.wanted = false;
        list.observe_shared(state.clone());
        assert!(!list.wanted);
        state.add_folder("/demo/Converted".into(), None);
        list.observe_shared(state);
        assert!(list.wanted);
    }
}

/// Move a completed design. Rename refuses an occupied destination.
fn move_result_file(source: &Path, target: &Path, replace: bool) -> Result<(), String> {
    if source == target {
        return Ok(());
    }
    if !replace && target.exists() {
        return Err("That name already exists. Choose another name.".into());
    }
    std::fs::rename(source, target)
        .map_err(|e| format!("Could not move the converted file: {e}. Choose another location."))
}

#[cfg(test)]
mod result_file_tests {
    use super::*;
    #[test]
    fn rename_keeps_existing_and_replace_moves_design() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("bracket.sc");
        let new = dir.path().join("bracket (2).sc");
        std::fs::write(&original, b"original").unwrap();
        std::fs::write(&new, b"converted").unwrap();
        assert!(move_result_file(&new, &original, false).is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"original");
        move_result_file(&new, &original, true).unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"converted");
        let renamed = dir.path().join("renamed.sc");
        move_result_file(&original, &renamed, false).unwrap();
        assert!(!original.exists());
        assert!(renamed.exists());
    }
}

#[cfg(all(test, feature = "test-support"))]
mod replace_screenshots {
    use super::*;

    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn solidcraft_flatpak_screenshots() {
        use egui_kittest::kittest::Queryable;

        let directory = PathBuf::from(std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").unwrap());
        let directory = if directory.is_absolute() {
            directory
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(directory)
        };
        std::fs::create_dir_all(&directory).unwrap();
        let temp = tempfile::tempdir_in(&directory).unwrap();
        let cli = temp
            .path()
            .join("cache/solidcraft-flatpak/io.tangencylabs.solidcraft/solidcraft-cli");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(&cli, "").unwrap();
        assert_eq!(
            dutchman_solidcraft::flatpak_app_of(&cli).as_deref(),
            Some("io.tangencylabs.solidcraft")
        );
        for (found, theme, name) in [
            (true, egui::Theme::Light, "solidcraft-flatpak-light.png"),
            (true, egui::Theme::Dark, "solidcraft-flatpak-dark.png"),
            (
                false,
                egui::Theme::Light,
                "solidcraft-flatpak-missing-light.png",
            ),
            (
                false,
                egui::Theme::Dark,
                "solidcraft-flatpak-missing-dark.png",
            ),
        ] {
            let cli = cli.clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(move |cc| {
                    crate::worker::convert_in_process_for_tests();
                    crate::set_diagnostics_folder(PathBuf::from("/tmp/demo/diagnostics"));
                    let mut app = App::new(cc);
                    app.sync_state_path = None;
                    app.preview_search_for_test(&[
                        ("SOLIDCRAFT_CLI", "unset"),
                        ("PATH", "not_found"),
                        ("beside Dutchman", "not_found"),
                        ("Flatpak", "not_found"),
                    ]);
                    assert!(!app.search_note.is_empty());
                    if found {
                        app.preview_solidcraft(Some("0.60.0"));
                        // The window says where the copy in use was found: the Flatpak.
                        // A neutral home folder in the picture, not the CI runner's temporary one.
                        let shown = "/home/you/.cache/solidcraft-flatpak/io.tangencylabs.solidcraft/solidcraft-cli";
                        app.search_note = super::places_note(
                            &serde_json::json!({"outcome": "found", "cli": shown, "places": [
                                {"place": "SOLIDCRAFT_CLI", "outcome": "unset"},
                                {"place": "PATH", "outcome": "not_found"},
                                {"place": "beside Dutchman", "outcome": "not_found"},
                                {"place": "Flatpak", "outcome": "found", "path": shown},
                            ]}),
                            Some("0.60.0"),
                        );
                        assert!(!app.search_note.is_empty());
                        app.checker = Ok(cli);
                    }
                    app.solidcraft_open = true;
                    app
                });
            harness.ctx.set_theme(theme);
            harness.run_steps(16);
            if found {
                harness
                    .get_by_label_contains("flatpak run io.tangencylabs.solidcraft (from Flatpak)");
            }
            let image = harness.render().unwrap();
            assert_eq!(image.dimensions(), (1280, 800));
            image.save(directory.join(name)).unwrap();
        }
    }

    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn replace_upfront_screenshots() {
        let directory = PathBuf::from(std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").unwrap());
        let directory = if directory.is_absolute() {
            directory
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(directory)
        };
        std::fs::create_dir_all(&directory).unwrap();
        for case in 0..4 {
            let finished = case == 1;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .build_eframe(move |cc| {
                    crate::worker::convert_in_process_for_tests();
                    crate::set_diagnostics_folder(PathBuf::from("/tmp/demo/diagnostics"));
                    let mut app = App::new(cc);
                    app.sync_state_path = None;
                    app.preview_solidcraft(Some("0.57.0"));
                    app.checker = Ok(PathBuf::from("/tmp/demo/solidcraft-cli"));
                    app.inputs = ["bracket", "plate", "pin"].map(|name| PathBuf::from(format!("/tmp/demo/{name}.step"))).to_vec();
                    app.size_inputs = Some(app.inputs.clone());
                    app.out_dir = Some(PathBuf::from("/tmp/demo/Converted"));
                    app.estimate_key = Some(app.current_estimate_key());
                    if finished {
                        let input = PathBuf::from("/tmp/demo/bracket.step");
                        let output = PathBuf::from("/tmp/demo/Converted/bracket (2).sc");
                        app.rows = vec![Row {
                            input: input.clone(), output: Some(output.clone()), status: Status::Converted,
                            progress: None, size: Some(4096),
                            report: Some(serde_json::json!({"ok":true,"mode":"import","losses":[],"input":{"path":"/tmp/demo/bracket.step","format":"step"}})),
                            job: Some(Job { checked_output: None, project_files: None, fallback: None, input, output, replace: false,
                                requested: Some(PathBuf::from("/tmp/demo/Converted/bracket.sc")), planned_output: None, search: Default::default() }),
                        }];
                    } else {
                        app.replace_confirm = Some([
                            ("bracket", "not made by Dutchman", false),
                            ("plate", "made by Dutchman from this file", true),
                            ("pin", "edited since Dutchman made it", false),
                        ].map(|(name, reason, replace)| dutchman::batch::Collision {
                            output: PathBuf::from(format!("/tmp/demo/Converted/{name}.sc")), reason, replace,
                        }).to_vec());
                    }
                    if case == 3 { app.collision_rows.push(0); }
                    if case == 2 {
                        app.replace_confirm = Some((1..=12).map(|n| dutchman::batch::Collision {
                            output: PathBuf::from(format!("/tmp/demo/Converted/part-{n:02}.sc")),
                            reason: "not made by Dutchman", replace: false,
                        }).collect());
                    }
                    app
                });
            harness.ctx.set_theme(egui::Theme::Light);
            harness.run_steps(16);
            let image = harness.render().unwrap();
            assert_eq!(image.dimensions(), (1280, 800));
            image
                .save(directory.join(if finished {
                    "result.png"
                } else if case == 3 {
                    "late-collision.png"
                } else if case == 2 {
                    "many.png"
                } else {
                    "upfront.png"
                }))
                .unwrap();
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
mod activity_screenshots {
    use super::*;
    use dutchman_core::activity::{self, Event};
    use egui_kittest::kittest::Queryable;

    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn activity_window_screenshots() {
        let directory = PathBuf::from(std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").unwrap());
        let directory = if directory.is_absolute() {
            directory
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(directory)
        };
        std::fs::create_dir_all(&directory).unwrap();
        let scratch = tempfile::tempdir_in(&directory).unwrap();
        let log = scratch.path().join("activity.log");
        activity::with_log(Some(log.clone()), || {
            activity::record(&Event::Start {
                program: "solidcraft-cli",
                purpose: "convert an example design",
                pid: 1234,
            });
            activity::record(&Event::Write {
                path: Path::new("~/Documents/example.sc"),
            });
            activity::request("https://example.com", "download an example design");
            // Recording uses the wall clock. Keep the real recorded details, but fix
            // the time before any frame reads the log.
            let recorded = activity::text();
            let fixed: String = recorded
                .lines()
                .map(|line| {
                    let (_, details) = line.split_once(' ').unwrap();
                    format!("2026-01-01T12:00:00Z {details}\n")
                })
                .collect();
            assert_eq!(fixed.lines().count(), 3);
            std::fs::write(&log, &fixed).unwrap();
            for (name, theme) in [("light", egui::Theme::Light), ("dark", egui::Theme::Dark)] {
                let mut settings = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(1280.0, 800.0))
                    .build_eframe(|cc| {
                        let mut app = App::new(cc);
                        app.sync_state_path = None;
                        app.preview_solidcraft(Some("0.57.0"));
                        app.updater.preview_settings();
                        app
                    });
                settings.ctx.set_theme(theme);
                settings.run_steps(16);
                settings.get_by_label("Activity");
                settings.get_by_label("What Dutchman ran, wrote, and downloaded on this computer.");
                settings
                    .render()
                    .unwrap()
                    .save(directory.join(format!("activity-settings-{name}.png")))
                    .unwrap();
                settings.get_by_label("Show activity").click_accesskit();
                settings.run_steps(8);
                assert!(settings.state().activity_open);

                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(1280.0, 800.0))
                    .build_eframe(|cc| {
                        let mut app = App::new(cc);
                        app.sync_state_path = None;
                        app.preview_solidcraft(Some("0.57.0"));
                        app.activity_open = true;
                        app
                    });
                harness.ctx.set_theme(theme);
                harness.run_steps(16);
                assert!(harness.state().activity_open);
                assert_eq!(activity::text(), fixed);
                let image = harness.render().unwrap();
                assert_eq!(image.dimensions(), (1280, 800));
                image
                    .save(directory.join(format!("activity-{name}.png")))
                    .unwrap();
            }
        });
    }

    /// The main window's header row at the widths where its buttons must stay on the title row.
    #[test]
    #[ignore = "renders GPU screenshots; set DUTCHMAN_GUI_SCREENSHOTS"]
    fn activity_header_screenshots() {
        let directory = PathBuf::from(std::env::var_os("DUTCHMAN_GUI_SCREENSHOTS").unwrap());
        let directory = if directory.is_absolute() {
            directory
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(directory)
        };
        std::fs::create_dir_all(&directory).unwrap();
        for (width, name) in [(1280.0, "1280"), (760.0, "narrow")] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 800.0))
                .build_eframe(|cc| {
                    let mut app = App::new(cc);
                    app.sync_state_path = None;
                    app.preview_solidcraft(Some("0.57.0"));
                    app
                });
            harness.ctx.set_theme(egui::Theme::Light);
            harness.run_steps(16);
            harness
                .render()
                .unwrap()
                .save(directory.join(format!("activity-header-{name}-light.png")))
                .unwrap();
        }
    }
}

mod format_expectations;

#[cfg(test)]
mod invitation_tests {
    use super::*;

    /// The links sit inside parentheses; no gap may open next to them, in text or layout.
    #[test]
    fn invitation_has_no_space_inside_parentheses() {
        let pitch = format!(
            "Want to help? If you have Fusion: {} or type /volunteer in our Discord ({}). Thanks.",
            json::FIXTURES_URL,
            json::DISCORD_URL
        );
        let parts = invitation_parts(&pitch);
        assert!(parts.contains(&InvitationPart::Link(json::DISCORD_URL)));
        assert!(parts.contains(&InvitationPart::Link(json::FIXTURES_URL)));
        let shown: String = parts
            .iter()
            .map(|part| match part {
                InvitationPart::Text(text) => *text,
                InvitationPart::Link(url) => url,
            })
            .collect();
        assert_eq!(shown, pitch);
        assert!(!shown.contains("( ") && !shown.contains(" )"));
        assert!(shown.contains(&format!("({})", json::DISCORD_URL)));
    }

    /// The real invitation, which is the same text in every language.
    #[test]
    fn real_invitation_has_no_space_inside_parentheses() {
        let report = serde_json::json!({"ok": false, "input": {"program": "Fusion"}});
        let pitch = json::fixtures_pitch([&report]).unwrap();
        let shown: String = invitation_parts(&pitch)
            .iter()
            .map(|part| match part {
                InvitationPart::Text(text) => *text,
                InvitationPart::Link(url) => url,
            })
            .collect();
        assert!(!shown.contains("( ") && !shown.contains(" )"));
        assert!(shown.contains(&format!("({})", json::DISCORD_URL)));
    }
}
