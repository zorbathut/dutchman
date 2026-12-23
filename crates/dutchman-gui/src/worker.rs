//! Conversions, off the window's thread. A run plans its files and converts them with the
//! shared batch code `dutchman convert-all` uses, sending each step back as a message and
//! asking the window to repaint.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use dutchman::batch::{self, Event, Job};
use dutchman::choices::{self, Estimate};
use dutchman::ConvertOptions;
use dutchman_core::Writer;
use eframe::egui;
use serde_json::Value;

/// What the background work tells the window.
#[derive(Debug)]
pub enum Message {
    /// Whether the completed run has saved reports in its output folder.
    BatchReportsFound {
        key: (PathBuf, usize, bool),
        found: bool,
    },
    /// Local summary writing completed off the window thread.
    BatchReportWritten(Result<PathBuf, String>),
    /// Public downloads, owned until the window no longer needs their local files.
    Downloaded(Vec<Result<dutchman::share_links::Downloaded, String>>),
    /// Project plan and whether Inventor settings apply.
    ProjectSummary {
        generation: u64,
        text: String,
        inventor: bool,
    },
    /// Files and folders chosen in a dialog, for what it was opened for.
    Picked { pick: Pick, paths: Vec<PathBuf> },
    /// Estimates for one snapshot of the queued inputs and choices.
    Estimated {
        generation: u64,
        files: Vec<(PathBuf, Option<Estimate>)>,
        available: Option<u64>,
        sizes: Vec<(PathBuf, Option<choices::Sizes>)>,
    },
    /// A run's plan: inputs that could not be planned (as failed reports), then its jobs.
    Planned {
        problems: Vec<Value>,
        jobs: Vec<Job>,
    },
    /// A finished file, and its size when it can be read.
    Sized { input: PathBuf, size: Option<u64> },
    /// The design result is still available, but its local report could not be saved.
    ReportSaveFailed(String),
    /// A job of the run started or finished.
    Progress(Event),
    /// The run is over: every job finished, or it was stopped.
    Done,
    /// What a look at the designs with link records under `folder` found.
    SyncScanned {
        folder: PathBuf,
        entries: Vec<dutchman::sync::Entry>,
    },
}

/// The size of the file at `input`, read here so the window never waits on a slow disk.
fn sized(input: &Path) -> Message {
    Message::Sized {
        input: input.to_path_buf(),
        size: std::fs::metadata(input).ok().map(|file| file.len()),
    }
}

/// `event` with a finished report marked as it is saved (see [`dutchman::saved_report::mark`]).
fn marked(event: Event) -> Event {
    match event {
        Event::Finished(index, mut report) => {
            dutchman::saved_report::mark(&mut report);
            Event::Finished(index, report)
        }
        other => other,
    }
}

fn save_report(output: &Path, report: &Value, send: &impl Fn(Message)) {
    if let Err(message) = dutchman::saved_report::save(output, report) {
        send(Message::ReportSaveFailed(message));
    }
}

/// A run in progress.
pub struct Run {
    stop: Arc<AtomicBool>,
}

#[cfg(feature = "test-support")]
impl Run {
    /// A held run for injected progress screenshots; starts no worker.
    pub(crate) fn preview() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Set by tests, whose own program is not a converter, so they convert here instead.
static IN_PROCESS: AtomicBool = AtomicBool::new(cfg!(test));

/// Converts in this process from now on, for tests.
pub fn convert_in_process_for_tests() {
    IN_PROCESS.store(true, Ordering::Relaxed);
}

/// The program each file converts in, so running low on memory or crashing ends that file and
/// not the app.
fn converter_program() -> Option<std::path::PathBuf> {
    if IN_PROCESS.load(Ordering::Relaxed) {
        None
    } else {
        std::env::current_exe().ok()
    }
}

impl Run {
    /// Converts `inputs` into `out_dir` in the background.
    pub fn start(
        inputs: Vec<PathBuf>,
        out_dir: PathBuf,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
    ) -> Self {
        Self::start_using(
            inputs,
            out_dir,
            options,
            messages,
            ctx,
            converter_program(),
            Vec::new(),
        )
    }

    pub fn start_choices(
        inputs: Vec<PathBuf>,
        out_dir: PathBuf,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
        choices: Vec<batch::Collision>,
    ) -> Self {
        if choices.is_empty() {
            return Self::start(inputs, out_dir, options, messages, ctx);
        }
        Self::start_using(
            inputs,
            out_dir,
            options,
            messages,
            ctx,
            converter_program(),
            choices,
        )
    }

    /// Use a real process stub while retaining the production planning and supervision path.
    #[cfg(feature = "test-support")]
    pub(crate) fn start_isolated_for_test(
        inputs: Vec<PathBuf>,
        out_dir: PathBuf,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
        program: PathBuf,
    ) -> Self {
        Self::start_using(
            inputs,
            out_dir,
            options,
            messages,
            ctx,
            Some(program),
            Vec::new(),
        )
    }

    fn start_using(
        inputs: Vec<PathBuf>,
        out_dir: PathBuf,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
        program: Option<PathBuf>,
        choices: Vec<batch::Collision>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut options = options.clone();
        options
            .telemetry_entry
            .get_or_insert(dutchman::telemetry::EntryPoint::App);
        let writer = options.writer();
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            let send = |message: Message| {
                let _ = messages.send(message);
                ctx.request_repaint();
            };
            // A panic here must not take the window down; it ends the run.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let batch::Plan {
                    mut jobs,
                    mut problems,
                    ..
                } = batch::plan(&inputs, &out_dir);
                // What the window shows of a report is what is saved of it.
                problems.iter_mut().for_each(dutchman::saved_report::mark);
                batch::prepare_choices(&mut jobs, &options, &choices);
                let refused: Vec<PathBuf> = problems
                    .iter()
                    .filter_map(|report| report.pointer("/input/path")?.as_str())
                    .map(PathBuf::from)
                    .collect();
                for report in &problems {
                    if let Some(name) = report
                        .pointer("/input/path")
                        .and_then(Value::as_str)
                        .and_then(|path| Path::new(path).file_name())
                    {
                        save_report(
                            &dutchman::resolve_output(
                                &out_dir.join(name).with_extension(writer.extension()),
                                options.replace,
                            ),
                            report,
                            &send,
                        );
                    }
                }
                send(Message::Planned {
                    problems,
                    jobs: jobs.clone(),
                });
                for input in &refused {
                    send(sized(input));
                }
                let on_event = |event: Event| {
                    let event = marked(event);
                    if let Event::Finished(index, report) = &event {
                        if let Some(job) = jobs.get(*index) {
                            save_report(&job.output, report, &send);
                            send(sized(&job.input));
                        }
                    }
                    send(Message::Progress(event));
                };
                match program {
                    Some(program) => batch::run_isolated(
                        &jobs,
                        &options,
                        &program,
                        batch::workers(None),
                        &flag,
                        on_event,
                    ),
                    None => batch::run_each(&jobs, &writer, batch::workers(None), &flag, on_event),
                }
            }));
            send(Message::Done);
        });
        Run { stop }
    }

    /// Converts `job`, the run's job at `index`, again in the background, as it now says.
    pub fn retry(
        job: Job,
        index: usize,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
    ) -> Self {
        // `job.replace` and `job.output` were settled by the window: the file this session wrote
        // at that name is replaced only while it is unchanged, else the job has a free name.
        let stop = Arc::new(AtomicBool::new(false));
        let mut options = options.clone();
        options
            .telemetry_entry
            .get_or_insert(dutchman::telemetry::EntryPoint::App);
        let writer = options.writer();
        let flag = Arc::clone(&stop);
        let input = job.input.clone();
        let output = job.output.clone();
        std::thread::spawn(move || {
            let send = |message: Message| {
                let _ = messages.send(message);
                ctx.request_repaint();
            };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let on_event = |event: Event| {
                    let event = marked(event);
                    if let Event::Finished(_, report) = &event {
                        save_report(&output, report, &send);
                    }
                    if matches!(&event, Event::Finished(_, _)) {
                        send(sized(&input));
                    }
                    send(Message::Progress(match event {
                        Event::Started(_) => Event::Started(index),
                        Event::Progress(_, event) => Event::Progress(index, event),
                        Event::Finished(_, report) => Event::Finished(index, report),
                    }));
                };
                match converter_program() {
                    Some(program) => {
                        batch::run_isolated(&[job], &options, &program, 1, &flag, on_event)
                    }
                    None => batch::run_each(&[job], &writer, 1, &flag, on_event),
                }
            }));
            send(Message::Done);
        });
        Run { stop }
    }

    /// Converts the designs of `entries` again, one after another, with the options their link
    /// records hold (`dutchman sync`'s update). Each is a job of the run, so the results show a
    /// card for it; one that fails keeps its previous design.
    pub fn update_changed(
        entries: Vec<dutchman::sync::Entry>,
        options: &ConvertOptions,
        messages: Sender<Message>,
        ctx: egui::Context,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let context = dutchman::sync::Context {
            program: converter_program(),
            limits: dutchman::worker::Limits {
                timeout: std::time::Duration::from_secs(u64::MAX / 4),
                max_memory: None,
                design: Some(dutchman::worker::DEFAULT_DESIGN_LIMIT),
            },
            no_verify: options.no_verify,
            solidcraft: options.solidcraft.clone(),
        };
        std::thread::spawn(move || {
            let send = |message: Message| {
                let _ = messages.send(message);
                ctx.request_repaint();
            };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let jobs = entries
                    .iter()
                    .map(|entry| Job {
                        requested: None,
                        planned_output: None,
                        checked_output: None,
                        project_files: None,
                        fallback: None,
                        input: entry.source.clone(),
                        output: entry.output.clone(),
                        replace: true,
                        search: dutchman::PartSearch::default(),
                    })
                    .collect();
                send(Message::Planned {
                    problems: Vec::new(),
                    jobs,
                });
                for (index, entry) in entries.iter().enumerate() {
                    if flag.load(Ordering::Relaxed) {
                        break;
                    }
                    send(Message::Progress(Event::Started(index)));
                    let result = dutchman::sync::update(entry, &context, Some(&flag), &|event| {
                        send(Message::Progress(Event::Progress(index, event)));
                    });
                    let report = match result {
                        Ok(report) => report,
                        Err((_, Some(report)))
                            if report.get("ok").and_then(Value::as_bool) == Some(false) =>
                        {
                            report
                        }
                        Err((message, _)) => dutchman::json::failure(
                            dutchman::json::CONVERT,
                            dutchman::json::input(&entry.source),
                            &message,
                        ),
                    };
                    save_report(&entry.output, &report, &send);
                    send(sized(&entry.source));
                    send(Message::Progress(Event::Finished(index, report)));
                }
            }));
            send(Message::Done);
        });
        Run { stop }
    }

    /// Starts no further file and terminates the isolated converters and their children.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Looks at the designs with link records under `folder` without blocking a frame: reading a
/// large source to compare it can take a while.
pub fn scan_sync(folder: PathBuf, messages: Sender<Message>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let entries = dutchman::sync::scan(&folder);
        let _ = messages.send(Message::SyncScanned { folder, entries });
        ctx.request_repaint();
    });
}

/// Plans folders and estimates their files without blocking a frame.
pub fn estimates(
    inputs: Vec<PathBuf>,
    options: ConvertOptions,
    checker_found: bool,
    generation: u64,
    messages: Sender<Message>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let plan = batch::plan(&inputs, std::path::Path::new(""));
        let _ = messages.send(Message::ProjectSummary {
            generation,
            text: plan.description,
            inventor: plan
                .jobs
                .iter()
                .any(|job| matches!(batch::extension_of(&job.input).as_str(), "ipt" | "iam")),
        });
        let available = choices::available_memory();
        let mut sizes = Vec::new();
        let files = plan
            .jobs
            .into_iter()
            .map(|job| {
                let size = choices::read_sizes(&job.input);
                let estimate = size
                    .and_then(|sizes| choices::desktop_estimate(sizes, &options, checker_found));
                sizes.push((job.input.clone(), size));
                (job.input, estimate)
            })
            .collect();
        let _ = messages.send(Message::Estimated {
            generation,
            files,
            available,
            sizes,
        });
        ctx.request_repaint();
    });
}

/// Opens a file dialog in the background and sends what was picked.
pub fn pick(kind: Pick, messages: Sender<Message>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let dialog = rfd::AsyncFileDialog::new();
        let paths: Vec<PathBuf> = pollster::block_on(async {
            match kind {
                Pick::Files => dialog
                    .set_title(crate::i18n::current_text(crate::i18n::Text::AddDesigns))
                    .add_filter("CAD designs", &crate::file_filters::cad_designs())
                    .add_filter("Drawings", &crate::file_filters::drawings())
                    .add_filter("Fusion tool libraries", &["tools", "json"])
                    .pick_files()
                    .await
                    .unwrap_or_default(),
                Pick::Folder => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::AddAFolderOfDesigns,
                    ))
                    .pick_folders()
                    .await
                    .unwrap_or_default(),
                Pick::Output => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ChooseTheOutputFolder,
                    ))
                    .pick_folder()
                    .await
                    .into_iter()
                    .collect(),
                Pick::Models(_) => dialog
                    .set_title(crate::i18n::board_text("Choose a 3D models folder"))
                    .pick_folder()
                    .await
                    .into_iter()
                    .collect(),
                Pick::Project => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ChooseTheProjectFolderForAssembliesPart,
                    ))
                    .pick_folder()
                    .await
                    .into_iter()
                    .collect(),
                Pick::SearchFolder(_) => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ChooseAFolderHoldingTheMissingPart,
                    ))
                    .pick_folder()
                    .await
                    .into_iter()
                    .collect(),
                Pick::SaveLog(_) => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ConversionSaveTheFullLog,
                    ))
                    .set_file_name("dutchman.log")
                    .add_filter("Log", &["log", "txt"])
                    .save_file()
                    .await
                    .into_iter()
                    .collect(),
                Pick::SolidCraftCli => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::ChooseSolidcraftCli,
                    ))
                    .pick_file()
                    .await
                    .into_iter()
                    .collect(),
                Pick::SearchFile(_) => dialog
                    .set_title(crate::i18n::current_text(
                        crate::i18n::Text::FindAMissingPartFile,
                    ))
                    .add_filter(
                        "Inventor parts and assemblies",
                        &crate::file_filters::extensions([
                            dutchman_core::Format::InventorPart,
                            dutchman_core::Format::InventorAssembly,
                        ]),
                    )
                    .pick_file()
                    .await
                    .into_iter()
                    .collect(),
            }
            .into_iter()
            .map(|handle| handle.path().to_path_buf())
            .collect()
        });
        let _ = messages.send(Message::Picked { pick: kind, paths });
        ctx.request_repaint();
    });
}

/// What a file dialog picks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Designs to convert.
    Files,
    Folder,
    /// The folder designs are written to.
    Output,
    /// The project folder an assembly's part files are searched in.
    Project,
    Models(Option<usize>),
    /// The `solidcraft-cli` that checks histories.
    SolidCraftCli,
    /// A folder to search for the part files the result row at this index is missing.
    SearchFolder(usize),
    /// One of those files, whose folder is then searched.
    SearchFile(usize),
    /// Where to save the full log of the result row at this index.
    SaveLog(usize),
}

/// Native window backends can deliver saved web shortcuts as file drops.
pub fn is_link_file(path: &Path) -> bool {
    matches!(batch::extension_of(path).as_str(), "url" | "webloc")
}

fn share_link(input: &str) -> Result<String, String> {
    let path = Path::new(input);
    if dutchman::share_links::is_url(input) || !is_link_file(path) {
        return Ok(input.to_owned());
    }
    use std::io::Read;
    const MESSAGE: &str =
        "Cannot read this link shortcut. Copy its public share link and paste it into Dutchman.";
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|_| MESSAGE.to_owned())?
        .take(8193)
        .read_to_string(&mut text)
        .map_err(|_| MESSAGE.to_owned())?;
    if text.len() > 8192 {
        return Err(MESSAGE.into());
    }
    let link = if batch::extension_of(path) == "url" {
        text.trim_start_matches('\u{feff}')
            .lines()
            .find_map(|line| {
                let (key, value) = line.trim().split_once('=')?;
                key.eq_ignore_ascii_case("URL")
                    .then(|| value.trim().to_owned())
            })
    } else {
        // Standard .webloc files name Apple's external DTD. It is never fetched, and
        // custom entity declarations are refused before parsing the bounded XML.
        if text.contains("<!ENTITY") {
            return Err(MESSAGE.into());
        }
        roxmltree::Document::parse_with_options(
            &text,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                nodes_limit: 128,
                ..Default::default()
            },
        )
        .ok()
        .and_then(|doc| {
            doc.descendants()
                .filter(|node| node.has_tag_name("key") && node.text() == Some("URL"))
                .find_map(|key| {
                    key.next_sibling_element()
                        .filter(|node| node.has_tag_name("string"))?
                        .text()
                        .map(str::to_owned)
                })
        })
    };
    link.filter(|url| dutchman::share_links::is_url(url))
        .ok_or_else(|| MESSAGE.to_owned())
}

/// Resolves links without blocking the window. The result owns every temporary file.
pub fn download_links(
    links: Vec<String>,
    root: PathBuf,
    messages: Sender<Message>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let results = links
            .iter()
            .map(|input| {
                share_link(input).and_then(|link| dutchman::share_links::download_in(&link, &root))
            })
            .collect();
        let _ = messages.send(Message::Downloaded(results));
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_links_read_bounded_synthetic_shortcuts_without_network() {
        let folder = tempfile::tempdir().unwrap();
        for (name, contents) in [
            (
                "share.url",
                "[InternetShortcut]\nURL=https://a360.co/synthetic\n",
            ),
            (
                "share.webloc",
                "<?xml version=\"1.0\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist><dict><key>URL</key><string>https://a360.co/synthetic</string></dict></plist>",
            ),
        ] {
            let path = folder.path().join(name);
            std::fs::write(&path, contents).unwrap();
            assert_eq!(
                share_link(path.to_str().unwrap()).unwrap(),
                "https://a360.co/synthetic"
            );
        }
        let path = folder.path().join("large.url");
        std::fs::write(&path, "x".repeat(8193)).unwrap();
        assert!(share_link(path.to_str().unwrap()).is_err());
        std::fs::write(&path, "[InternetShortcut]\nURL=file:///private/file.f3d").unwrap();
        assert_eq!(
            share_link(path.to_str().unwrap()).unwrap(),
            "file:///private/file.f3d"
        );
        // The shared downloader then rejects this scheme before any request.
        assert!(
            dutchman::share_links::download(&share_link(path.to_str().unwrap()).unwrap()).is_err()
        );
        assert!(is_link_file(Path::new("SHARE.URL")));
        let path = folder.path().join("entity.webloc");
        std::fs::write(&path, "<!DOCTYPE plist [<!ENTITY external SYSTEM 'file:///private/file'>]><plist><dict><key>URL</key><string>&external;</string></dict></plist>").unwrap();
        assert!(share_link(path.to_str().unwrap()).is_err());
    }

    #[test]
    fn estimates_plan_files_in_queued_folders_off_thread() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("synthetic.f3d");
        std::fs::write(&input, b"not a design").unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        estimates(
            vec![dir.path().to_path_buf()],
            ConvertOptions::default(),
            false,
            7,
            send,
            egui::Context::default(),
        );
        let _ = receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        match receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
        {
            Message::Estimated {
                generation, files, ..
            } => {
                assert_eq!(generation, 7);
                assert_eq!(files.len(), 1);
                assert_eq!(files.first().unwrap().0, input);
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn folder_run_keeps_nested_duplicate_designs_and_reports_together() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in");
        let output = dir.path().join("out");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        let folders = ["ProjectA", "ProjectB/nested"];
        for folder in folders {
            std::fs::create_dir_all(input.join(folder)).unwrap();
            std::fs::copy(&fixture, input.join(folder).join("part.f3d")).unwrap();
            std::fs::copy(
                fixture.with_file_name("onshape-derived.onshape-bundle"),
                input.join(folder).join("linked.onshape-bundle"),
            )
            .unwrap();
        }
        let options = ConvertOptions {
            verify: false,
            replace: true,
            solidcraft_version: Some("0.44.1".parse().unwrap()),
            ..ConvertOptions::default()
        };
        for _ in 0..2 {
            let (send, receive) = std::sync::mpsc::channel();
            let _run = Run::start(
                vec![input.clone()],
                output.clone(),
                &options,
                send,
                egui::Context::default(),
            );
            let mut reports = Vec::new();
            loop {
                match receive
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .unwrap()
                {
                    Message::Progress(Event::Finished(_, report)) => reports.push(report),
                    Message::ReportSaveFailed(message) => panic!("{message}"),
                    Message::Done => break,
                    _ => {}
                }
            }
            assert_eq!(reports.len(), 4);
            for report in &reports {
                assert_eq!(report["ok"], true, "{report}");
            }
            for folder in folders {
                // Folders are written with '/'; join each part so Windows paths compare equal.
                let nested = |root: &std::path::Path| {
                    folder
                        .split('/')
                        .fold(root.to_path_buf(), |path, part| path.join(part))
                };
                let design = nested(&output).join("part.sc");
                assert!(design.is_file());
                let saved = dutchman::saved_report::read(&design).unwrap();
                assert_eq!(saved["ok"], true);
                let expected = nested(&input).join("part.f3d");
                assert_eq!(saved["input"]["path"], expected.to_str().unwrap());
                assert_eq!(saved["output"]["path"], design.to_str().unwrap());
                assert!(!design.with_file_name("part-2.sc").exists());
                let linked = nested(&output).join("linked.sc");
                assert!(linked.is_file());
                assert_eq!(dutchman::saved_report::read(&linked).unwrap()["ok"], true);
                let companions: Vec<_> = std::fs::read_dir(nested(&output))
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| {
                        path.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("derived-")
                    })
                    .collect();
                assert!(!companions.is_empty(), "{folder}");
                for companion in companions {
                    assert!(zip::ZipArchive::new(std::fs::File::open(companion).unwrap()).is_ok());
                }
            }
            assert!(!output.join("part.sc").exists());
            assert!(!output.join("part.report.json").exists());
        }
    }

    #[test]
    fn conversion_worker_forwards_counts_before_the_final_report() {
        let dir = tempfile::tempdir().unwrap();
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        let (send, receive) = std::sync::mpsc::channel();
        let options = ConvertOptions {
            verify: false,
            ..ConvertOptions::default()
        };
        let _run = Run::start(
            vec![input],
            dir.path().to_path_buf(),
            &options,
            send,
            egui::Context::default(),
        );
        let mut events = Vec::new();
        let mut finished = false;
        let mut size_received = false;
        loop {
            match receive
                .recv_timeout(std::time::Duration::from_secs(20))
                .unwrap()
            {
                Message::Progress(Event::Progress(index, event)) => {
                    assert_eq!(index, 0);
                    assert!(!finished);
                    events.push(event);
                }
                Message::Sized { size, .. } => {
                    assert!(size.is_some_and(|bytes| bytes > 0));
                    size_received = true;
                }
                Message::Progress(Event::Finished(index, report)) => {
                    assert!(size_received);
                    assert_eq!(index, 0);
                    assert_eq!(report["ok"], true);
                    let output = PathBuf::from(report["output"]["path"].as_str().unwrap());
                    assert!(output.is_file());
                    let saved: Value = serde_json::from_slice(
                        &std::fs::read(dutchman::saved_report::path(&output, true)).unwrap(),
                    )
                    .unwrap();
                    assert_eq!(saved, report);
                    finished = true;
                }
                Message::Done => break,
                _ => {}
            }
        }
        assert!(finished);
        let last = events.last().unwrap();
        assert_eq!(last.designs_read, 1);
        assert_eq!(last.designs_total, Some(1));
        assert_eq!(last.stage, dutchman_core::Stage::Write);
    }

    #[test]
    fn a_run_keeps_a_design_already_in_the_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in");
        let output = dir.path().join("out");
        std::fs::create_dir_all(&input).unwrap();
        std::fs::create_dir_all(&output).unwrap();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        std::fs::copy(&fixture, input.join("part.f3d")).unwrap();
        std::fs::write(output.join("part.sc"), b"MY OWN DESIGN").unwrap();
        std::fs::write(output.join("part.report.json"), b"MY OWN REPORT").unwrap();
        let options = ConvertOptions {
            verify: false,
            ..ConvertOptions::default()
        };
        let (send, receive) = std::sync::mpsc::channel();
        let _run = Run::start(
            vec![input.clone()],
            output.clone(),
            &options,
            send,
            egui::Context::default(),
        );
        let mut reports = Vec::new();
        loop {
            match receive
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap()
            {
                Message::Progress(Event::Finished(_, report)) => reports.push(report),
                Message::ReportSaveFailed(message) => panic!("{message}"),
                Message::Done => break,
                _ => {}
            }
        }
        assert_eq!(reports.len(), 1);
        let numbered = output.join("part (2).sc");
        assert_eq!(
            reports.first().unwrap().pointer("/output/path"),
            Some(&serde_json::json!(numbered.to_str().unwrap()))
        );
        assert!(numbered.is_file());
        assert_eq!(
            std::fs::read(output.join("part.sc")).unwrap(),
            b"MY OWN DESIGN"
        );
        assert_eq!(
            std::fs::read(output.join("part.report.json")).unwrap(),
            b"MY OWN REPORT"
        );
        assert_eq!(dutchman::saved_report::read(&numbered).unwrap()["ok"], true);
    }

    #[test]
    fn iges_in_a_folder_returns_the_shared_refusal_to_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = dir.path().join("inputs");
        let outputs = dir.path().join("outputs");
        std::fs::create_dir_all(&inputs).unwrap();
        std::fs::write(inputs.join("design.igs"), b"not IGES data").unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let _run = Run::start(
            vec![inputs],
            outputs.clone(),
            &ConvertOptions::default(),
            send,
            egui::Context::default(),
        );
        let mut reports = Vec::new();
        loop {
            match receive
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
            {
                Message::Progress(Event::Finished(_, report)) => reports.push(report),
                Message::Done => break,
                _ => {}
            }
        }
        assert_eq!(reports.len(), 1);
        let report = reports.first().unwrap();
        assert_eq!(report.pointer("/ok"), Some(&serde_json::json!(false)));
        assert_eq!(
            report.pointer("/error/message").and_then(Value::as_str),
            Some(
                "Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import)."
            )
        );
        assert!(dutchman::json::fixtures_pitch(&reports).is_none());
        assert!(!outputs.join("design.solidcraft").exists());
        let saved: Value =
            serde_json::from_slice(&std::fs::read(outputs.join("design.failed.json")).unwrap())
                .unwrap();
        assert_eq!(&saved, report);
    }
}
