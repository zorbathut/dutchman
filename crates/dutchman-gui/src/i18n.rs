//! The desktop app's translations.
//!
//! Every translated string has a stable id, listed once in [`Text`]. The English text for each
//! id is in `locales/en.json`, the source catalog. Each other language has two files:
//! `locales/<tag>.json` holds the translations, each with the English it was made from, and
//! `locales/<tag>.pending.json` lists the ids still waiting for one, with their English. The
//! app shows English for a pending id, and for a translation whose English has since changed,
//! so a reworded string never shows a stale translation.
//!
//! The language is never global state: the code that draws text is handed the [`Locale`].
//! Windows move over to the catalog one at a time; see `docs/translations.md`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

macro_rules! texts {
    ($($(#[$doc:meta])* $variant:ident => $id:literal $([$($arg:ident),+])?,)*) => {
        /// A translated string, by its stable id in the catalogs.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Text {
            $($(#[$doc])* $variant,)*
        }

        impl Text {
            /// Every string, in catalog order.
            #[cfg(test)]
            pub(crate) const ALL: &'static [Text] = &[$(Text::$variant,)*];

            /// The id the catalogs file this string under.
            pub(crate) fn id(self) -> &'static str {
                match self {
                    $(Text::$variant => $id,)*
                }
            }

            /// The `{name}` placeholders the code fills in, as listed after the id.
            #[cfg(test)]
            pub(crate) fn placeholders(self) -> &'static [&'static str] {
                match self {
                    $(Text::$variant => &[$($(stringify!($arg)),+)?],)*
                }
            }
        }
    };
}

texts! {
    PlainNote0 => "result.note_0",
    PlainNote1 => "result.note_1",
    PlainNote2 => "result.note_2",
    PlainNote3 => "result.note_3",
    PlainNote4 => "result.note_4",
    PlainNote5 => "result.note_5",
    PlainNote6 => "result.note_6",
    PlainNote7 => "result.note_7",
    PlainNote8 => "result.note_8",
    PlainNote9 => "result.note_9",
    PlainNote10 => "result.note_10",
    PlainNote11 => "result.note_11",
    PlainNote12 => "result.note_12",
    PlainNote13 => "result.note_13",
    PlainNote14 => "result.note_14",
    PlainNote15 => "result.note_15",
    PlainNote16 => "result.note_16",
    PlainNote18 => "result.note_18",
    PlainNote20 => "result.note_20",
    PlainNote21 => "result.note_21",
    PlainNote22 => "result.note_22",
    PlainNote23 => "result.note_23",
    PlainNote24 => "result.note_24",
    PlainNote25 => "result.note_25",
    PlainNote26 => "result.note_26",
    PlainNote27 => "result.note_27",
    PlainNote28 => "result.note_28",
    PlainNote29 => "result.note_29",
    PlainNote30 => "result.note_30",
    PlainNote31 => "result.note_31",
    PlainNote32 => "result.note_32",
    PlainNote33 => "result.note_33",
    PlainNote34 => "result.note_34",
    PlainNote35 => "result.note_35",
    PlainNote36 => "result.note_36",
    ResultReportFile => "result.reportfile",
    ResultJoinTitle => "result.jointitle",
    ResultJoinButton => "result.joinbutton",
    ResultJoinNote => "result.joinnote",
    ResultDmTitle => "result.dmtitle",
    ResultDmButton => "result.dmbutton",
    ResultStepTitle => "result.steptitle",
    ResultDrag => "result.drag",
    ResultGeometry => "result.geometry",
    ResultDmLink => "result.dm_link" [limit],
    ResultDmTools => "result.dm_tools" [hours],
    ResultUnsupported => "result.unsupported" [feature],
    ResultHistoryPartial => "result.history_partial" [rebuilt, total],
    ResultHistoryPartialReapplied => "result.history_partial_reapplied" [rebuilt, total, count],
    ResultHistoryPartialBare => "result.history_partial_bare",
    ResultHistoryPartialFrozen => "result.history_partial_frozen" [rebuilt, total],
    ResultConvertedIntro => "result.converted_intro",
    ResultStatusFailed => "result.status_failed",
    ResultStatusNotSupported => "result.status_not_supported",
    ResultStatusNoHistory => "result.status_no_history",
    ResultStatusSomeToolsLeftOut => "result.status_some_tools_left_out",
    ResultStatusPartly => "result.status_partly",
    ResultStatusStopped => "result.status_stopped",
    ResultStatusWaiting => "result.status_waiting",
    ResultStatusConverting => "result.status_converting",
    ResultStatusNotStarted => "result.status_not_started",
    ResultStatusSkipped => "result.status_skipped",
    FormatReadsGeometry => "format.reads_geometry",
    FormatReadsWithModule => "format.reads_with_module",
    FormatOpenDirectly => "format.open_directly",
    FormatDrawing => "format.drawing",
    FormatOpensNoGeometry => "format.opens_no_geometry",
    FormatNotReadYet => "format.not_read_yet",
    PitchPrograms => "pitch.programs" [programs, fixtures, discord],
    PitchOnshapeOnly => "pitch.onshape_only" [discord],
    PitchOnshapeAlso => "pitch.onshape_also",
    PitchWrongFile => "pitch.wrong_file",
    PitchAnyProgram => "pitch.any_program",
    HeaderThemeNight => "header.theme_night",
    HeaderThemeDay => "header.theme_day",
    HeaderThemeSystem => "header.theme_system",
    HeaderSubtitle => "header.subtitle",
    ResultRestNone => "result.rest_none" [from],
    ResultRestOne => "result.rest_one" [from],
    ResultRestMany => "result.rest_many" [count, from],
    LeftLabel2 => "left.label_2",
    LeftLabel6 => "left.label_6",
    LeftLabel9 => "left.label_9",
    LeftLabel31 => "left.label_31",
    LeftLabel32 => "left.label_32",
    LeftLabel36 => "left.label_36",
    LeftLabel37 => "left.label_37",
    LeftCounts => "left.counts" [converted, failed],
    LeftChecker => "left.checker" [path],
    LeftNoChecker => "left.no_checker" [env],
    LeftCustom => "left.custom" [preset],
    EstimateUpTo => "estimate.up_to" [value],
    EstimateRange => "estimate.range" [low, high],
    EstimateUnderMinute => "estimate.under_minute",
    EstimateAbout => "estimate.about" [value],
    EstimateUnder => "estimate.under" [value],
    EstimateRoughly => "estimate.roughly" [value],
    EstimateHistory => "estimate.history",
    CheckSummaryOne => "check.summary_one" [memory],
    CheckSummary => "check.summary" [count, memory],
    CheckUnknown => "check.unknown" [name, memory, time],
    CheckIncluded => "check.included" [memory, minutes],
    CheckFile => "check.file" [name, details],
    CheckRunning => "check.running" [target, elapsed],
    CheckStill => "check.still" [target, elapsed],
    CheckHistory => "check.history" [name],
    CheckLimit => "check.limit" [name, limit, outcome],
    CheckKept => "check.kept",
    SolidCraftTitle => "solidcraft_panel.title",
    SolidCraftMissing => "solidcraft_panel.missing",
    SolidCraftPlaces => "solidcraft_panel.places",
    SolidCraftHelp => "solidcraft_panel.help",
    SolidCraftUnset => "solidcraft_panel.unset",
    SolidCraftMissingFile => "solidcraft_panel.missing_file",
    SolidCraftNotFound => "solidcraft_panel.not_found",
    SolidCraftFound => "solidcraft_panel.found",
    SolidCraftFoundVersion => "solidcraft_panel.found_version" [version],
    SolidCraftUsing => "solidcraft_panel.using" [path, place],
    SolidCraftChosen => "solidcraft_panel.chosen",
    SolidCraftTarget => "solidcraft_panel.target" [version],
    SolidCraftAutomatic => "solidcraft_panel.automatic" [version],
    SolidCraftDefault => "solidcraft_panel.default" [version],
    SolidCraftNewest => "solidcraft_panel.newest" [version],
    SolidCraftLegacy => "solidcraft_panel.legacy",
    SolidCraftChoose => "solidcraft_panel.choose",
    SolidCraftDownload => "solidcraft_panel.download",
    SolidCraftFind => "solidcraft_panel.find",
    SolidCraftInstalled => "solidcraft_panel.installed" [version],
    SolidCraftAppOnly => "solidcraft_panel.app_only",
    SolidCraftUpdate => "solidcraft_panel.update",
    ResultLosses => "result.losses",
    ResultDetails => "result.details",
    ResultDeveloper => "result.developer",
    ResultInfo => "result.info",
    ResultDegraded => "result.degraded",
    ResultDropped => "result.dropped",

    BatchPerfect => "batch.perfect" [count],
    BatchOpen => "batch.open",
    BatchProblems => "batch.problems" [count],
    BatchNotes => "batch.notes" [count],
    BatchNotesShape => "batch.notes_shape",
    BatchSend => "batch.send" [count],
    BatchConsent => "batch.consent",
    BatchConfirm => "batch.confirm",
    BatchCancel => "batch.cancel",
    BatchPerfectActionOne => "batch.perfect_action_one",
    BatchProblemsActionOne => "batch.problems_action_one",
    BatchPerfectAction => "batch.perfect_action",
    BatchProblemsAction => "batch.problems_action",
    BatchReviewTitle => "batch.review_title",
    BatchAttachedSource => "batch.attached_source" [size, limit],
    BatchSummary => "batch.summary",
    BatchUnsent => "batch.unsent",
    BatchReady => "batch.ready",

    ExpectFusion => "expect.fusion",
    ExpectOnshape => "expect.onshape",
    ExpectFusionMore => "expect.fusion_more",
    ExpectOnshapeMore => "expect.onshape_more",
    DropZoneBoards => "drop_zone.boards" [programs],
    FormatListAnd => "formats.list_and" [programs, last],
    OnshapeLinkKeys => "onshape.link_keys",
    UpdatesPromptAppName => "updates.prompt_app_name",
    UpdatesPromptElectronicsName => "updates.prompt_electronics_name",
    UpdatesPromptFusionName => "updates.prompt_fusion_name",
    UpdatesFusionNote => "updates.fusion_note",
    UpdatesLifeboatInstalled => "updates.lifeboat_installed",
    UpdatesLifeboatUnknown => "updates.lifeboat_unknown",
    UpdatesPromptSolidCraftName => "updates.prompt_solidcraft_name",
    UpdatesSettingsAppName => "updates.settings_app_name",
    UpdatesSettingsElectronicsName => "updates.settings_electronics_name",
    UpdatesSettingsFusionName => "updates.settings_fusion_name",
    UpdatesSettingsSolidCraftName => "updates.settings_solidcraft_name",
    UpdatesProgressAppName => "updates.progress_app_name",
    UpdatesProgressElectronicsName => "updates.progress_electronics_name",
    UpdatesProgressFusionName => "updates.progress_fusion_name",
    UpdatesProgressSolidCraftName => "updates.progress_solidcraft_name",
    UpdatesPromptFallback => "updates.prompt_fallback",
    UpdatesSettingsFallback => "updates.settings_fallback",
    UpdatesPromptVersions => "updates.prompt_versions" [installed, version],
    UpdatesAutomatic => "updates.automatic",
    SettingsShowButtons => "settings.show_buttons",
    SettingsDonate => "settings.donate",
    SettingsDiscord => "settings.discord",
    SettingsDonateAccessibility => "settings.donate_accessibility",
    SettingsDiscordAccessibility => "settings.discord_accessibility",
    UpdatesRowUpdate => "updates.row_update",
    UpdatesRowSkip => "updates.row_skip",
    UpdatesRowUpdateAccessible => "updates.row_update_accessible" [name],
    UpdatesRowSkipAccessible => "updates.row_skip_accessible" [name],
    UpdatesSettingsVersions => "updates.settings_versions" [installed, version],
    UpdatesInstalling => "updates.installing" [name],
    UpdatesStopped => "updates.stopped",
    UpdatesExportBusy => "updates.exportbusy",
    UpdatesChooseModule => "updates.choosemodule",
    UpdatesModuleDownload => "updates.moduledownload",
    UpdatesModulePlatform => "updates.moduleplatform",
    UpdatesModuleFolder => "updates.modulefolder",

    UpdatesClose => "updates.close",
    UpdatesTitle => "updates.title",
    UpdatesRestart => "updates.restart",
    UpdatesSolidCraftHint => "updates.solidcrafthint",
    UpdatesUpdate => "updates.update",
    UpdatesRemind => "updates.remind",
    UpdatesSkip => "updates.skip",
    UpdatesCheck => "updates.check",
    UpdatesCurrent => "updates.current",
    UpdatesCurrentRecommended => "updates.current_recommended" [version],
    UpdatesUnchecked => "updates.unchecked",
    UpdatesSkipped => "updates.skipped" [version],
    // The update check's and the CAD Lifeboat update's own reasons; a system reason inside
    // one stays English.
    UpdatesCheckFailed => "updates.check_failed" [reason],
    UpdatesCheckTimedOut => "updates.check_timed_out",
    UpdatesCacheBusy => "updates.cache_busy",
    UpdatesCheckSuperseded => "updates.check_superseded",
    UpdatesNoCachedUpdate => "updates.no_cached_update",
    UpdatesResponseTooLarge => "updates.response_too_large",
    UpdatesStateFileUnsupported => "updates.state_file_unsupported",
    UpdatesCacheFolderUnavailable => "updates.cache_folder_unavailable",
    UpdatesCacheFolderChoose => "updates.cache_folder_choose",
    UpdatesLifeboatReleaseUnsupported => "updates.lifeboat_release_unsupported",
    UpdatesLifeboatDownloadUnsupported => "updates.lifeboat_download_unsupported",
    UpdatesLifeboatOpenFailed => "updates.lifeboat_open_failed" [reason],
    UpdatesLifeboatStartFailed => "updates.lifeboat_start_failed" [reason],
    UpdatesLifeboatUnfinished => "updates.lifeboat_unfinished",
    UpdatesLifeboatAppImageMissing => "updates.lifeboat_appimage_missing",
    UpdatesLifeboatAppImageNoFolder => "updates.lifeboat_appimage_no_folder",
    UpdatesLifeboatWriteFailed => "updates.lifeboat_write_failed" [reason],
    // Each update source's own reasons, and the SolidCraft offer's summary.
    UpdatesAppReleaseUnread => "updates.app_release_unread",
    UpdatesElectronicsPlatformUnsupported => "updates.electronics_platform_unsupported",
    UpdatesLifeboatNoInstaller => "updates.lifeboat_no_installer",
    UpdatesLifeboatChecksumMissing => "updates.lifeboat_checksum_missing",
    UpdatesSolidCraftNewer => "updates.solidcraft_newer",
    // The Dutchman update window: checking, the offered release and installing it.
    /// The update window's title bar, while it checks and once a release is offered.
    UpdateWindowTitle => "update_window.title",
    UpdateWindowChecking => "update_window.checking",
    /// The heading when the check for a new release failed; the reason follows, in English.
    UpdateWindowCheckFailed => "update_window.check_failed",
    /// Checks for a new release again after a failed check.
    UpdateWindowRetry => "update_window.retry",
    /// A link to the download page after a failed check.
    UpdateWindowDownloadPage => "update_window.download_page",
    UpdateWindowInstalled => "update_window.installed" [version],
    UpdateWindowAvailable => "update_window.available" [version],
    UpdateWindowNotesUnread => "update_window.notes_unread",
    /// A link to the release's page when its notes could not be read.
    UpdateWindowReleasePage => "update_window.release_page",
    /// The button that opens the release's download, beside Skip and Remind.
    UpdateWindowDownload => "update_window.download",
    UpdateWindowSkipVersion => "update_window.skip_version",
    UpdateWindowRemindLater => "update_window.remind_later",
    /// The tooltip of Remind me later.
    UpdateWindowRemindLaterHint => "update_window.remind_later_hint",
    UpdateWindowScoopConfirm => "update_window.scoop_confirm",
    UpdateWindowUpdateAndRestart => "update_window.update_and_restart",
    /// Leaves the Scoop confirmation without updating.
    UpdateWindowCancel => "update_window.cancel",
    UpdateWindowFinishBeforeUpdating => "update_window.finish_before_updating",
    /// While a package manager updates Dutchman.
    UpdateWindowUpdating => "update_window.updating",
    /// While Dutchman restarts after a package manager updated it.
    UpdateWindowRestarting => "update_window.restarting",
    UpdateWindowCloseWindowHint => "update_window.close_window_hint",
    /// Shown when Dutchman is asked to close while a package manager updates it.
    UpdateWindowFinishBeforeClosing => "update_window.finish_before_closing",
    UpdateWindowFinished => "update_window.finished",
    /// The folded section with the package manager's output, in English.
    UpdateWindowOutput => "update_window.output",
    UpdateWindowRestartDutchman => "update_window.restart_dutchman",
    /// Under Restart Dutchman, after a package manager's update.
    UpdateWindowFinishBeforeRestarting => "update_window.finish_before_restarting",
    /// Before the package manager's command, shown in code.
    UpdateWindowRunYourself => "update_window.run_yourself",
    UpdateWindowPowerShell => "update_window.powershell",
    UpdateWindowCopyCommand => "update_window.copy_command",
    /// What happens before the Windows installer runs.
    UpdateWindowInstallerSteps => "update_window.installer_steps",
    UpdateWindowAppImageSteps => "update_window.appimage_steps",
    UpdateWindowZipSteps => "update_window.zip_steps",
    UpdateWindowPreparing => "update_window.preparing",
    UpdateWindowFinishingFiles => "update_window.finishing_files",
    UpdateWindowInstallerVerified => "update_window.installer_verified",
    UpdateWindowCloseAndInstall => "update_window.close_and_install",
    /// Instead of Close and install while files are still converting.
    UpdateWindowFinishFilesAndInstall => "update_window.finish_files_and_install",
    UpdateWindowCancelInstall => "update_window.cancel_install",
    UpdateWindowProgramsReady => "update_window.programs_ready",
    UpdateWindowRestartNow => "update_window.restart_now",
    /// Under Restart now, once new programs are ready.
    UpdateWindowProgramsRestartWait => "update_window.programs_restart_wait",
    /// After Restart now, once new programs are ready.
    UpdateWindowProgramsRestarting => "update_window.programs_restarting",
    /// Starts a failed download and install over; the reason it failed is in English.
    UpdateWindowTryAgain => "update_window.try_again",
    UpdateWindowDownloadManually => "update_window.download_manually",
    /// The link to the release under the Windows, ZIP and AppImage steps.
    UpdateWindowDownloadLink => "update_window.download_link",
    // The Dutchman update window's install button and the reasons a package manager's update,
    // the Windows installer's hand-off or a restart stops; the package manager's output and a
    // system reason inside one stay English.
    /// The install button's label, by how this copy was installed; a direct download's
    /// button uses update_window.download.
    UpdatePackageWithHomebrew => "update_package.with_homebrew",
    UpdatePackageWithScoop => "update_package.with_scoop",
    UpdatePackageInstallCloses => "update_package.install_closes",
    /// For a portable ZIP copy and an AppImage.
    UpdatePackageUpdateNow => "update_package.update_now",
    UpdatePackageAppImageHelper => "update_package.appimage_helper",
    UpdatePackageDirectDownload => "update_package.direct_download",
    UpdatePackageMetadataTooLarge => "update_package.metadata_too_large",
    UpdatePackageMetadataTooLargeHeadline => "update_package.metadata_too_large_headline",
    UpdatePackageMetadataUnread => "update_package.metadata_unread",
    UpdatePackageMetadataUnreadHeadline => "update_package.metadata_unread_headline",
    UpdatePackageNoStableVersion => "update_package.no_stable_version",
    UpdatePackageScoopNotFound => "update_package.scoop_not_found",
    UpdatePackageScoopNotFoundHeadline => "update_package.scoop_not_found_headline",
    UpdatePackageHomebrewNotFound => "update_package.homebrew_not_found",
    UpdatePackageHomebrewNotFoundHeadline => "update_package.homebrew_not_found_headline",
    /// Names the button update_package.install_closes.
    UpdatePackageMsiNeedsClose => "update_package.msi_needs_close",
    /// Names the button update_window.update_and_restart.
    UpdatePackageScoopNeedsClose => "update_package.scoop_needs_close",
    /// Names the button update_package.update_now.
    UpdatePackageZipUpdateNow => "update_package.zip_update_now",
    UpdatePackageAppImageUpdateNow => "update_package.appimage_update_now",
    UpdatePackageUseDownload => "update_package.use_download",
    /// The reason is the system's, in English.
    UpdatePackageOutputUnread => "update_package.output_unread" [reason],
    UpdatePackageOutputUnreadHeadline => "update_package.output_unread_headline" [reason],
    UpdatePackageOutputUncaptured => "update_package.output_uncaptured" [reason],
    UpdatePackageOutputUncapturedHeadline => "update_package.output_uncaptured_headline" [reason],
    /// The program is the package manager's path.
    UpdatePackageStartFailed => "update_package.start_failed" [program, reason],
    UpdatePackageStartFailedHeadline => "update_package.start_failed_headline" [program, reason],
    UpdatePackageStdoutUncaptured => "update_package.stdout_uncaptured",
    UpdatePackageStdoutUncapturedHeadline => "update_package.stdout_uncaptured_headline",
    UpdatePackageStderrUncaptured => "update_package.stderr_uncaptured",
    UpdatePackageStderrUncapturedHeadline => "update_package.stderr_uncaptured_headline",
    UpdatePackageTimedOut => "update_package.timed_out",
    UpdatePackageTimedOutHeadline => "update_package.timed_out_headline",
    UpdatePackageOutputWorkerStopped => "update_package.output_worker_stopped",
    UpdatePackageOutputWorkerStoppedHeadline => "update_package.output_worker_stopped_headline",
    /// The status is the system's, in English, such as "exit status: 1".
    UpdatePackageExited => "update_package.exited" [program, status],
    UpdatePackageExitedHeadline => "update_package.exited_headline" [program, status],
    UpdatePackageWaitFailed => "update_package.wait_failed" [reason],
    UpdatePackageWaitFailedHeadline => "update_package.wait_failed_headline" [reason],
    UpdatePackageWorkerStopped => "update_package.worker_stopped",
    UpdatePackageWorkerStoppedHeadline => "update_package.worker_stopped_headline",
    UpdatePackageWorkerStartFailed => "update_package.worker_start_failed" [reason],
    UpdatePackageWorkerStartFailedHeadline => "update_package.worker_start_failed_headline" [reason],
    UpdatePackageDownloadWorkerStopped => "update_package.download_worker_stopped",
    UpdatePackageDownloadWorkerStoppedHeadline => "update_package.download_worker_stopped_headline",
    UpdatePackageDownloadWorkerStartFailed => "update_package.download_worker_start_failed" [reason],
    UpdatePackageDownloadWorkerStartFailedHeadline => "update_package.download_worker_start_failed_headline" [reason],
    UpdatePackageInstallerWorkerStopped => "update_package.installer_worker_stopped",
    UpdatePackageInstallerWorkerStoppedHeadline => "update_package.installer_worker_stopped_headline",
    UpdatePackageDownloadFirst => "update_package.download_first",
    UpdatePackageHelperStartFailed => "update_package.helper_start_failed" [reason],
    UpdatePackageHelperStartFailedHeadline => "update_package.helper_start_failed_headline" [reason],
    UpdatePackageRestartFailed => "update_package.restart_failed" [reason],
    UpdatePackageRestartWorkerStartFailed => "update_package.restart_worker_start_failed" [reason],
    UpdatePackageRestartWorkerStartFailedHeadline => "update_package.restart_worker_start_failed_headline" [reason],
    UpdatePackageAppImageNoVersion => "update_package.appimage_no_version",
    UpdatePackageAppImageNoProcessor => "update_package.appimage_no_processor" [arch],
    UpdatePackageAppImageNoFolder => "update_package.appimage_no_folder",
    UpdatePackageAppImageWriteFailed => "update_package.appimage_write_failed" [folder, reason],
    UpdatePackageAppImagePrepareFailed => "update_package.appimage_prepare_failed" [reason],
    UpdatePackageAppImageReplaceFailed => "update_package.appimage_replace_failed" [reason],
    UpdatePackageAppImageNotAppImage => "update_package.appimage_not_appimage",
    UpdatePackageAppImageRestartFailed => "update_package.appimage_restart_failed" [reason],
    UpdatePackageMsiNotInstaller => "update_package.msi_not_installer",
    UpdatePackageMsiPrepareFailed => "update_package.msi_prepare_failed" [reason],
    UpdatePackageMsiHelperStartFailed => "update_package.msi_helper_start_failed" [reason],
    UpdatePackageMsiNotFinished => "update_package.msi_not_finished" [log],
    UpdatePackageScoopNotScoop => "update_package.scoop_not_scoop",
    UpdatePackageScoopLogFolderFailed => "update_package.scoop_log_folder_failed" [reason],
    UpdatePackageScoopHelperWriteFailed => "update_package.scoop_helper_write_failed" [reason],
    UpdatePackageScoopLogCreateFailed => "update_package.scoop_log_create_failed" [reason],
    UpdatePackageScoopHelperStartFailed => "update_package.scoop_helper_start_failed" [reason],
    UpdatePackageScoopExited => "update_package.scoop_exited" [code],
    UpdatePackageScoopNoResult => "update_package.scoop_no_result",
    UpdatePackageScoopLogUnread => "update_package.scoop_log_unread" [reason],
    UpdatePackageDownloadWaiting => "update_package.download_waiting" [seconds],
    UpdatePackageDownloadChecking => "update_package.download_checking" [seconds],
    UpdatePackageReleaseNoVersion => "update_package.release_no_version",
    UpdatePackageReleaseUnreachable => "update_package.release_unreachable",
    UpdatePackageReleaseInterrupted => "update_package.release_interrupted" [detail],
    UpdatePackageReleaseHostNotAllowed => "update_package.release_host_not_allowed",
    UpdatePackageReleaseRefused => "update_package.release_refused" [code],
    UpdatePackageReleaseNoLocation => "update_package.release_no_location",
    UpdatePackageReleaseNotFinished => "update_package.release_not_finished",
    UpdatePackageReleaseDownloadUnread => "update_package.release_download_unread",
    UpdatePackageReleasePrepareFailed => "update_package.release_prepare_failed" [reason],
    UpdatePackageReleaseTooLarge => "update_package.release_too_large",
    UpdatePackageReleaseTooManyRedirects => "update_package.release_too_many_redirects",
    UpdatePackageReleaseChecksumEncoding => "update_package.release_checksum_encoding",
    UpdatePackageReleaseChecksumUnread => "update_package.release_checksum_unread",
    UpdatePackageReleaseNoPackage => "update_package.release_no_package",
    UpdatePackageReleaseNoFileName => "update_package.release_no_file_name",
    UpdatePackageReleaseChecksumTooLarge => "update_package.release_checksum_too_large",
    UpdatePackageReleaseVerifyTooLarge => "update_package.release_verify_too_large",
    UpdatePackageReleaseChecksumMismatch => "update_package.release_checksum_mismatch",
    UpdatePackageZipNotZip => "update_package.zip_not_zip",
    UpdatePackageZipOpenFailed => "update_package.zip_open_failed" [reason],
    UpdatePackageZipTooManyEntries => "update_package.zip_too_many_entries",
    UpdatePackageZipWriteBesideFailed => "update_package.zip_write_beside_failed" [reason],
    UpdatePackageZipFolderInUse => "update_package.zip_folder_in_use",
    UpdatePackageZipMissing => "update_package.zip_missing" [name],
    UpdatePackageZipTooBig => "update_package.zip_too_big",
    UpdatePackageZipProgramEntry => "update_package.zip_program_entry",
    UpdatePackageZipProgramSize => "update_package.zip_program_size",
    UpdatePackageZipGuideEntry => "update_package.zip_guide_entry",
    UpdatePackageZipGuideSize => "update_package.zip_guide_size",
    UpdatePackageZipGuidesIncomplete => "update_package.zip_guides_incomplete",
    UpdatePackageZipReplaceFailedRestored => "update_package.zip_replace_failed_restored" [reason],
    UpdatePackageZipReplaceFailedBackups => "update_package.zip_replace_failed_backups" [reason, backups],
    UpdatePackageZipNotPortable => "update_package.zip_not_portable",
    UpdatePackageZipRestartFailed => "update_package.zip_restart_failed" [reason],
    BoardLeftOutMany => "board_models.left_out_many",
    BoardLeftOutOne => "board_models.left_out_one",
    BoardFromFile => "board_models.from_file",
    BoardCircuitBoards => "board_models.circuit_boards",
    BoardChooseShort => "board_models.choose_short",
    BoardDialog => "board_models.dialog",
    BoardFolder => "board_models.folder",
    BoardChoose => "board_models.choose",
    BoardFileHelp => "board_models.file_help",
    BoardKicad => "board_models.kicad",
    BoardModelsOne => "board_models.models_one",
    BoardModelsMany => "board_models.models_many",
    BoardProject => "board_models.project",
    BoardEmbedded => "board_models.embedded",
    BoardUser => "board_models.user",
    BoardBoard => "board_models.board",
    BoardMissing => "board_models.missing",
    BoardStandinOne => "board_models.standin_one",
    BoardStandinMany => "board_models.standin_many",
    BoardFallback => "board_models.fallback",
    BoardNotFound => "board_models.not_found",
    BoardMore => "board_models.more" [count],
    BoardLibrary => "board_models.library",
    BoardHelp => "board_models.help",

    OnshapeAssemblyStep => "onshape.assembly_step",
    OnshapeAssemblyStepHelp => "onshape.assembly_step_help",
    OnshapeNoKeyHeading => "onshape.no_key_heading",
    OnshapeNoKeyWhy => "onshape.no_key_why",
    OnshapeNoKeyButton => "onshape.no_key_button",
    OnshapeApiHeading => "onshape.api_heading",
    OnshapeApiEstimate => "onshape.api_estimate" [calls],
    // The Connect Onshape window: the link field, the API keys form and the bearer token file.
    OnshapeWindowTitle => "onshape.window_title",
    /// Said once, before Dutchman first reads the system credential store.
    OnshapeKeychainNote => "onshape.keychain_note",
    /// The link field's label once keys are saved.
    OnshapeBatchTitle => "onshape.batch_title",
    OnshapeBatchQuestion => "onshape.batch_question" [links, calls, time],
    OnshapePaceSeconds => "onshape.pace_seconds" [count],
    OnshapePaceMinutes => "onshape.pace_minutes" [count],
    OnshapePaceSecond => "onshape.pace_second",
    OnshapePaceMinute => "onshape.pace_minute",
    OnshapeBatchContinue => "onshape.batch_continue",
    OnshapeBatchCancel => "onshape.batch_cancel",
    OnshapeMinInterval => "onshape.min_interval",
    OnshapeLinkLabelKeyed => "onshape.link_label_keyed",
    /// The same, before any keys are saved.
    OnshapeLinkLabel => "onshape.link_label",
    /// The link field's hint; `<company>` stands for an Enterprise address.
    OnshapeLinkHint => "onshape.link_hint",
    /// The title of the folder dialog for a CAD Lifeboat export with no output folder.
    OnshapeBundleFolderTitle => "onshape.bundle_folder_title",
    OnshapeBearerInUse => "onshape.bearer_in_use",
    OnshapeConnected => "onshape.connected",
    /// `{name}` is the Onshape account's own name.
    OnshapeConnectedAs => "onshape.connected_as" [name],
    /// The SolidCraft window's note that the chosen CLI runs from a Flatpak; `{id}` is its app ID.
    OnshapeChangeKeys => "onshape.change_keys",
    OnshapeDisconnect => "onshape.disconnect",
    OnshapeKeysHost => "onshape.keys_host",
    /// The API route's button that fetches the pasted link.
    OnshapeOpenLink => "onshape.open_link",
    OnshapeBearerFile => "onshape.bearer_file",
    /// The title of the file dialog for the bearer token file.
    OnshapeBearerFileTitle => "onshape.bearer_file_title",
    OnshapeClearBearerFile => "onshape.clear_bearer_file",
    /// Where to create API keys; the menu names are Onshape's own.
    OnshapeKeysWhere => "onshape.keys_where",
    OnshapeKeysPage => "onshape.keys_page",
    OnshapeCompany => "onshape.company",
    OnshapeAccessKey => "onshape.access_key",
    OnshapeSecretKey => "onshape.secret_key",
    OnshapeKeysStay => "onshape.keys_stay",
    OnshapeTestConnection => "onshape.test_connection",
    OnshapeSave => "onshape.save",
    /// After Test connection; `{user}` is the Onshape account's own name.
    OnshapeKeysWork => "onshape.keys_work" [user],
    /// After a fetch Onshape answered 404 or 403; `{user}` is the connected account's own name.
    OnshapeSignedInAs => "onshape.signed_in_as" [user],
    /// The card title of a fetch Onshape refused (404 or 403): there is no file name.
    OnshapeLinkRow => "onshape.link_row",

    OnshapeSaveStep => "onshape.save_step",
    OnshapeNoStep => "onshape.no_step",

    // The CAD Lifeboat export's lines and buttons in the Onshape window.
    OnshapeLifeboatWaitingToOpen => "onshape_lifeboat.waiting_to_open",
    OnshapeLifeboatNotStarted => "onshape_lifeboat.not_started",
    OnshapeLifeboatDownload => "onshape_lifeboat.download",
    OnshapeLifeboatQueued => "onshape_lifeboat.queued",
    OnshapeLifeboatRunningOf => "onshape_lifeboat.running_of" [done, total],
    OnshapeLifeboatRunning => "onshape_lifeboat.running" [done],
    OnshapeLifeboatPausedUntil => "onshape_lifeboat.paused_until" [wait],
    OnshapeLifeboatPaused => "onshape_lifeboat.paused",
    OnshapeLifeboatWaitUnderMinute => "onshape_lifeboat.wait_under_minute",
    OnshapeLifeboatWaitOneMinute => "onshape_lifeboat.wait_one_minute",
    OnshapeLifeboatWaitMinutes => "onshape_lifeboat.wait_minutes" [minutes],
    OnshapeLifeboatWaitOneHour => "onshape_lifeboat.wait_one_hour",
    OnshapeLifeboatWaitHours => "onshape_lifeboat.wait_hours" [hours],
    OnshapeLifeboatDone => "onshape_lifeboat.done",
    OnshapeLifeboatCanceled => "onshape_lifeboat.canceled",
    OnshapeLifeboatReasonInvalidJob => "onshape_lifeboat.reason_invalid_job",
    OnshapeLifeboatReasonUnsupportedProtocol => "onshape_lifeboat.reason_unsupported_protocol",
    OnshapeLifeboatReasonOutputUnwritable => "onshape_lifeboat.reason_output_unwritable",
    OnshapeLifeboatReasonError => "onshape_lifeboat.reason_error",
    OnshapeLifeboatReasonCanceled => "onshape_lifeboat.reason_canceled",
    OnshapeLifeboatStatusUnsupported => "onshape_lifeboat.status_unsupported",
    OnshapeLifeboatStatusUnknownState => "onshape_lifeboat.status_unknown_state",
    OnshapeLifeboatJobIdFailed => "onshape_lifeboat.job_id_failed" [reason],
    OnshapeLifeboatNoHome => "onshape_lifeboat.no_home",
    OnshapeLifeboatStop => "onshape_lifeboat.stop",
    OnshapeLifeboatMoreSaved => "onshape_lifeboat.more_saved",
    OnshapeLifeboatOpen => "onshape_lifeboat.open",

    // The Export from Fusion window.
    FusionWindowTitle => "fusion_window.title",
    FusionWindowListFailed => "fusion_window.list_failed",
    FusionWindowTryAgain => "fusion_window.try_again",
    FusionWindowReadingList => "fusion_window.reading_list",
    FusionWindowListing => "fusion_window.listing",
    FusionWindowAsking => "fusion_window.asking",
    FusionWindowStopping => "fusion_window.stopping",
    FusionWindowStop => "fusion_window.stop",
    FusionWindowStopWaiting => "fusion_window.stop_waiting",
    FusionWindowStopWaitingHelp => "fusion_window.stop_waiting_help",
    FusionWindowNoDesigns => "fusion_window.no_designs",
    FusionWindowChoose => "fusion_window.choose",
    FusionWindowSearch => "fusion_window.search",
    FusionWindowSearchHint => "fusion_window.search_hint",
    FusionWindowNoMatch => "fusion_window.no_match",
    FusionWindowSelectAllShown => "fusion_window.select_all_shown",
    FusionWindowClear => "fusion_window.clear",
    FusionWindowShown => "fusion_window.shown" [shown, total],
    FusionWindowUnreadable => "fusion_window.unreadable" [count],
    FusionWindowListStopped => "fusion_window.list_stopped",
    FusionWindowExportOne => "fusion_window.export_one",
    FusionWindowExportMany => "fusion_window.export_many" [count],
    FusionWindowListAgain => "fusion_window.list_again",
    FusionWindowAppMissingTitle => "fusion_window.app_missing_title",
    FusionWindowAppMissingBody => "fusion_window.app_missing_body",
    FusionWindowAppInstall => "fusion_window.app_install",
    FusionWindowAppInstallNote => "fusion_window.app_install_note",
    FusionWindowAppReleases => "fusion_window.app_releases",
    FusionWindowAppInstalledTitle => "fusion_window.app_installed_title",
    FusionWindowAppInstalledBody => "fusion_window.app_installed_body",
    FusionWindowAppOpen => "fusion_window.app_open",
    FusionWindowAppOpenFailed => "fusion_window.app_open_failed",
    FusionWindowAppInstalling => "fusion_window.app_installing",
    FusionWindowAppDoneOpened => "fusion_window.app_done_opened",
    FusionWindowAppDoneInstaller => "fusion_window.app_done_installer",
    FusionWindowAppDoneInstallerBody => "fusion_window.app_done_installer_body",
    FusionWindowAppWaiting => "fusion_window.app_waiting",
    FusionWindowDesignOf => "fusion_window.design_of" [number, total],
    FusionWindowDesign => "fusion_window.design" [number],
    FusionWindowDone => "fusion_window.done" [count],
    FusionWindowFailedSoFar => "fusion_window.failed_so_far" [count],
    FusionWindowWaiting => "fusion_window.waiting",
    FusionWindowWaitingHint => "fusion_window.waiting_hint",
    FusionWindowStoppingAfter => "fusion_window.stopping_after",
    FusionWindowSomeFailed => "fusion_window.some_failed" [failed, exported],
    FusionWindowTryFailedAgain => "fusion_window.try_failed_again",
    FusionWindowConvert => "fusion_window.convert",
    FusionWindowChooseOther => "fusion_window.choose_other",
    FusionWindowContinue => "fusion_window.continue",
    // The Export from Fusion window while it looks for the Fusion exporter.
    FusionWindowExporterRunning => "fusion_window.exporter_running",
    FusionWindowExporterVersion => "fusion_window.exporter_version" [version],
    FusionWindowExporterVersionIn => "fusion_window.exporter_version_in" [version, fusion],
    FusionWindowBusyTitle => "fusion_window.busy_title",
    FusionWindowBusyBody => "fusion_window.busy_body" [version],
    FusionWindowNeedsFusion => "fusion_window.needs_fusion",
    FusionWindowSwitchedOffTitle => "fusion_window.switched_off_title",
    FusionWindowSwitchedOffBody => "fusion_window.switched_off_body" [version],
    FusionWindowSwitchOnTitle => "fusion_window.switch_on_title",
    FusionWindowSwitchOnStep1 => "fusion_window.switch_on_step_1",
    FusionWindowSwitchOnStep2 => "fusion_window.switch_on_step_2",
    FusionWindowSwitchOnStep3 => "fusion_window.switch_on_step_3",
    FusionWindowSwitchOnStep4 => "fusion_window.switch_on_step_4",
    FusionWindowSwitchOnManual => "fusion_window.switch_on_manual",
    FusionWindowSwitchOnWaiting => "fusion_window.switch_on_waiting",

    PrivacyNoticeTitle => "privacy.notice_title",
    PrivacyNotice => "privacy.notice",
    PrivacyNoticeSettings => "privacy.notice_settings",
    PrivacyNoticeYes => "privacy.notice_yes",
    PrivacyNoticeNo => "privacy.notice_no",
    PrivacyHeading => "privacy.heading",
    PrivacyShare => "privacy.share",
    PrivacyExplain => "privacy.explain",
    PrivacySourceBuild => "privacy.source_build",
    PrivacyDoNotTrack => "privacy.do_not_track",
    PrivacyNoTelemetry => "privacy.no_telemetry",
    PrivacyPolicy => "privacy.policy",
    PrivacyUpdatesOff => "privacy.updates_off",
    PrivacyShowPending => "privacy.show_pending",
    PrivacyHidePending => "privacy.hide_pending",
    PrivacyPendingTitle => "privacy.pending_title",
    PrivacyPendingIntro => "privacy.pending_intro",
    PrivacyPendingDay => "privacy.pending_day" [day],
    PrivacyNothingPending => "privacy.nothing_pending",
    PrivacyResetId => "privacy.reset_id",
    PrivacyResetHelp => "privacy.reset_help",
    PrivacyReadError => "privacy.read_error" [error],
    /// The title of the diagnosis window.
    DiagnoseTitle => "diagnose.title",
    DiagnoseWorksLocally => "diagnose.works_locally",
    DiagnoseResumesFromCheckpoint => "diagnose.resumes_from_checkpoint",
    /// Shown while the diagnosis starts, before its first progress line.
    DiagnoseStarting => "diagnose.starting",
    /// The title of the file dialog for the small rebuilt file.
    DiagnoseChooseSmallFile => "diagnose.choose_small_file",
    DiagnoseResume => "diagnose.resume",
    DiagnoseCheckSmallFile => "diagnose.check_small_file",
    DiagnoseMakeReport => "diagnose.make_report",
    DiagnoseReportReady => "diagnose.report_ready",
    DiagnoseOpenFolder => "diagnose.open_folder",
    DiagnoseClose => "diagnose.close",
    /// The "Is there a problem?" panel's heading, also pinned at the top while it scrolls away.
    ReportPanelQuestion => "report_panel.question",
    /// Copy the selected file's complete text report from the heading context menu.
    ReportPanelCopyReport => "report_panel.copy_report",
    /// The file the panel is about, by name.
    ReportPanelAbout => "report_panel.about" [name],
    /// Under the heading before any file has been converted.
    ReportPanelNoFileIntro => "report_panel.no_file_intro",
    /// Under the heading while the file it is about is still converting.
    ReportPanelRunningIntro => "report_panel.running_intro",
    /// The private file or bundle the panel's steps would send.
    ReportPanelPrivateAttachment => "report_panel.private_attachment" [name],
    /// The STEP card's advice when no finished file is chosen.
    ReportPanelStepHint => "report_panel.step_hint",
    /// The DM card's hint when no finished file is chosen.
    ReportPanelDmGeneral => "report_panel.dm_general",
    /// Shown on the Discord card once its invite has opened.
    ReportPanelJoinDone => "report_panel.join_done",
    /// Shown on the DM card once its message is copied, for a file dragged into the DM.
    ReportPanelDmDoneDrag => "report_panel.dm_done_drag",
    /// Shown on the DM card once its message is copied, for a file sent by upload link.
    ReportPanelDmDoneLink => "report_panel.dm_done_link",
    /// Shown on the DM card once its message is copied, with no file to send.
    ReportPanelDmDone => "report_panel.dm_done",
    /// Shown under the GitHub link once the blank form opened.
    ReportPanelGithubOpened => "report_panel.github_opened",
    /// The muted label that starts the row of report buttons.
    ReportPanelNotOnDiscord => "report_panel.not_on_discord",
    /// The button that reviews a report, then sends it.
    ReportPanelCloudReport => "report_panel.cloud_report",
    /// Why that button is disabled while the file is still converting.
    ReportPanelCloudReportWait => "report_panel.cloud_report_wait",
    /// The folded section with the anonymous summary, the prompt and Diagnose.
    ReportPanelMore => "report_panel.more",
    /// Shown in the report review once a claim code is copied for updates on a sent report.
    ReportPanelUpdatesCopied => "report_panel.updates_copied",
    /// The heading of the folder check page.
    DoctorTitle => "doctor.title",
    /// The title of the folder dialog.
    DoctorFolderDialogTitle => "doctor.folder_dialog_title",
    DoctorIntro => "doctor.intro",
    DoctorPrivacy => "doctor.privacy",
    DoctorChooseFolder => "doctor.choose_folder",
    DoctorConcurrentDesigns => "doctor.concurrent_designs",
    DoctorTotalMemory => "doctor.total_memory",
    /// The button that adds a STEP export of the same design.
    DoctorAddMatchingStep => "doctor.add_matching_step",
    /// The title of the file dialog for the STEP export.
    DoctorStepDialogTitle => "doctor.step_dialog_title",
    /// The file type the STEP file dialog shows.
    DoctorStepFilter => "doctor.step_filter",
    DoctorMatchingStepPath => "doctor.matching_step_path" [path],
    DoctorPartToCheck => "doctor.part_to_check",
    DoctorStart => "doctor.start",
    DoctorBack => "doctor.back",
    DoctorChecking => "doctor.checking",
    DoctorProgress => "doctor.progress" [done, total],
    DoctorFinished => "doctor.finished",
    DoctorTargetPart => "doctor.target_part" [number],
    /// One checked file, with one of the three statuses below.
    DoctorFileStatus => "doctor.file_status" [number, status],
    DoctorStatusNeedsReview => "doctor.status_needs_review",
    DoctorStatusIncomplete => "doctor.status_incomplete",
    DoctorStatusConverted => "doctor.status_converted",
    DoctorPlacements => "doctor.placements" [placed, placements, placed_empty, left_out],
    /// The title over the comparison with the STEP export.
    DoctorComparisonStep => "doctor.comparison_step",
    DoctorComparisonGeometry => "doctor.comparison_geometry",
    DoctorAdvisory => "doctor.advisory",
    DoctorMeasurementsUnavailable => "doctor.measurements_unavailable",
    DoctorUnmatchedReference => "doctor.unmatched_reference",
    DoctorBody => "doctor.body" [number],
    /// One compared body, with one of the three statuses below.
    DoctorBodyStatus => "doctor.body_status" [body, status],
    DoctorReviewDifference => "doctor.review_difference",
    DoctorMeasurementsIncomplete => "doctor.measurements_incomplete",
    DoctorWithinThresholds => "doctor.within_thresholds",
    /// The volume has two decimals and the position three.
    DoctorDifferences => "doctor.differences" [volume, placement],
    /// A finding: how often it happened and its error codes.
    DoctorOccurrences => "doctor.occurrences" [count, codes],
    /// Shown in place of the error codes when a finding has none.
    DoctorConversionStopped => "doctor.conversion_stopped",
    DoctorReportDetails => "doctor.report_details",
    /// Names a preview picture's file in a folder check.
    DoctorPreviewFile => "doctor.preview_file" [number],
    /// Names a preview picture's design in a one-file check.
    DoctorPreviewDesign => "doctor.preview_design",
    DoctorPreviewCaption => "doctor.preview_caption" [label, side],
    /// The preview of the geometry stored in the original file.
    DoctorStoredSource => "doctor.stored_source",
    /// The preview of the STEP export.
    DoctorPreviewStep => "doctor.preview_step",
    /// The preview of the converted design.
    DoctorPreviewConverted => "doctor.preview_converted",
    /// The heading of the problem report review.
    ReportConsentTitle => "report_consent.title",
    ReportConsentReportId => "report_consent.report_id" [id],
    ReportConsentConvertedWrong => "report_consent.converted_wrong",
    ReportConsentNoDescriptions => "report_consent.no_descriptions",
    ReportConsentLogPrivacy => "report_consent.log_privacy",
    ReportConsentBundlePrivacy => "report_consent.bundle_privacy",
    /// The choice to send the bundle.
    ReportConsentSendBundle => "report_consent.send_bundle",
    /// The choice to send only the summary.
    ReportConsentSummaryOnly => "report_consent.summary_only",
    ReportConsentNoBundle => "report_consent.no_bundle",
    ReportConsentBundleSize => "report_consent.bundle_size" [size, limit],
    ReportConsentRequestSize => "report_consent.request_size" [size],
    ReportConsentOnshapeBundle => "report_consent.onshape_bundle",
    /// One part of the bundle and its size.
    ReportConsentPart => "report_consent.part" [role, bytes],
    /// One kind of record in the bundle.
    ReportConsentManifestEntry => "report_consent.manifest_entry" [arena, rows, bytes, description],
    /// Shown in place of a record kind's name when the bundle has none.
    ReportConsentUnnamedArena => "report_consent.unnamed_arena",
    /// Shown in place of a record kind's description when the bundle has none.
    ReportConsentRetainedRecords => "report_consent.retained_records",
    ReportConsentPublicTest => "report_consent.public_test",
    ReportConsentSummarySize => "report_consent.summary_size" [bytes],
    ReportConsentExactMetadata => "report_consent.exact_metadata",
    ReportConsentKeptLocally => "report_consent.kept_locally" [path],
    ReportConsentSend => "report_consent.send",
    /// Takes the place of Send after a send did not go through.
    ReportConsentRetry => "report_consent.retry",
    ReportConsentClose => "report_consent.close",
    ReportConsentSending => "report_consent.sending",
    ReportConsentSent => "report_consent.sent",
    ReportConsentNotSent => "report_consent.not_sent",
    ReportConsentSendFilePrivately => "report_consent.send_file_privately",
    ReportConsentSendBundlePrivately => "report_consent.send_bundle_privately",
    ReportConsentDiscordUpdates => "report_consent.discord_updates",
    // The run log line and buttons on result cards and in the problem report review.
    /// `{path}` is the log's path, shortened to fit.
    RunLogPath => "run_log.path" [path],
    RunLogShow => "run_log.show",
    /// The hover text of the disabled Show button while the run goes on.
    RunLogShowWaiting => "run_log.show_waiting",
    RunLogCopy => "run_log.copy",
    /// The hover text of the disabled Copy button while the run goes on.
    RunLogCopyWaiting => "run_log.copy_waiting",
    /// The title of the save dialog that copies the log.
    RunLogCopyDialog => "run_log.copy_dialog",
    /// The title of the message shown when the copy did not work.
    RunLogCopyErrorTitle => "run_log.copy_error_title",
    /// `{error}` is the system's reason, in English.
    RunLogReadFailed => "run_log.read_failed" [error],
    RunLogCopyFailed => "run_log.copy_failed" [error],
    // The link download errors, from paste.rs.
    DownloadCannotOpen => "download.cannot_open",
    DownloadUnreachable => "download.unreachable",
    DownloadHttpsOnly => "download.https_only",
    DownloadTooManyRedirects => "download.too_many_redirects",
    DownloadBadRedirect => "download.bad_redirect",
    DownloadHttpStatus => "download.http_status" [status],
    DownloadNotFollowed => "download.not_followed",
    DownloadTooLarge => "download.too_large",
    DownloadCannotSave => "download.cannot_save",
    DownloadStopped => "download.stopped",
    DownloadNoFolder => "download.no_folder",
    DownloadFetchStopped => "download.fetch_stopped",
    // The "These files already exist" window before a conversion that would replace files.
    ReplaceWindowHeading => "replace_window.heading",
    ReplaceWindowLateExplainMany => "replace_window.late_explain_many",
    ReplaceWindowContinue => "replace_window.continue",
    ReplaceWindowLateExplain => "replace_window.late_explain",
    ReplaceWindowExplain => "replace_window.explain",
    ReplaceWindowReplaceAll => "replace_window.replace_all",
    ReplaceWindowKeepAll => "replace_window.keep_all",
    ReplaceWindowReplace => "replace_window.replace",
    ReplaceWindowKeepBoth => "replace_window.keep_both",
    ReplaceWindowStart => "replace_window.start",
    ReplaceWindowCancel => "replace_window.cancel",
    /// The Electronics module's line in Settings when no module is found.
    ModuleUpdateNotFound => "module_update.not_found",
    ModuleUpdateIncluded => "module_update.included" [version],
    ModuleUpdateModulesFolder => "module_update.modules_folder" [version],
    // Retain main's catalog ID; the combined pass replaces this separate control.
    #[allow(dead_code)]
    ModuleUpdateCheck => "module_update.check",
    #[allow(dead_code)] // Retained catalog id for the translated module panel.
    ModuleUpdateUpToDate => "module_update.up_to_date",
    #[allow(dead_code)] // Retained catalog id for the translated module panel.
    ModuleUpdateAvailable => "module_update.available" [version],
    // Retain main's catalog ID; the combined pass replaces this separate control.
    #[allow(dead_code)]
    ModuleUpdateInstall => "module_update.install",
    #[allow(dead_code)] // Retained catalog id for the translated module panel.
    ModuleUpdateUpdated => "module_update.updated" [version],
    ModuleUpdateFailed => "module_update.failed",
    // Why an Electronics module update can't be offered or installed; a system reason, a failed
    // download or a checksum mismatch inside one stays English.
    ModuleUpdateNeedsOtherDutchman => "module_update.needs_other_dutchman",
    ModuleUpdateReleaseVersionUnsupported => "module_update.release_version_unsupported",
    ModuleUpdateInstalledVersionUnsupported => "module_update.installed_version_unsupported",
    ModuleUpdateAssetUnsupported => "module_update.asset_unsupported",
    ModuleUpdateAlreadyUpToDate => "module_update.already_up_to_date",
    ModuleUpdateInstalledNotRunnable => "module_update.installed_not_runnable",
    ModuleUpdateDownloadedNotRunnable => "module_update.downloaded_not_runnable",
    ModuleUpdateDownloadMismatch => "module_update.download_mismatch",
    ModuleUpdateDownloadEndedEarly => "module_update.download_ended_early",
    ModuleUpdateArchiveTooManyEntries => "module_update.archive_too_many_entries",
    ModuleUpdateArchiveTooLarge => "module_update.archive_too_large",
    ModuleUpdateArchiveUnreadable => "module_update.archive_unreadable",
    ModuleUpdateProgramMissing => "module_update.program_missing",
    ModuleUpdateProgramTooLarge => "module_update.program_too_large",
    ModuleUpdateProgramNotRegular => "module_update.program_not_regular",
    ModuleUpdateIncludedFolderMissing => "module_update.included_folder_missing",
    ModuleUpdateFolderNotCreated => "module_update.folder_not_created",
    ModuleUpdateFolderNotResolved => "module_update.folder_not_resolved",
    ModuleUpdateWouldReplaceIncluded => "module_update.would_replace_included",
    ModuleUpdateDownloadPrepareFailed => "module_update.download_prepare_failed",
    ModuleUpdateStageFailed => "module_update.stage_failed",
    #[cfg_attr(not(unix), allow(dead_code))] // Only Unix marks the module program as runnable.
    ModuleUpdatePrepareFailed => "module_update.prepare_failed",
    ModuleUpdateWriteFailed => "module_update.write_failed",
    ModuleUpdateReplaceFailed => "module_update.replace_failed",
    // Dutchman Sync's desktop notifications.
    SyncNotifyUpdatedTitle => "sync_notify.updated_title",
    SyncNotifyUpdatedBody => "sync_notify.updated_body" [name],
    SyncNotifyFailedTitle => "sync_notify.failed_title",
    /// `{reason}` is the converter's message, in English.
    SyncNotifyFailedBody => "sync_notify.failed_body" [name, reason],
    /// The reason when the converter gave none.
    SyncNotifyFailedNoReason => "sync_notify.failed_no_reason",
    SyncNotifyChangedTitle => "sync_notify.changed_title",
    SyncNotifyChangedBody => "sync_notify.changed_body" [name],
    SyncNotifyCannotWatchTitle => "sync_notify.cannot_watch_title",
    /// `{reason}` is the engine's message, in English.
    SyncNotifyCannotWatchBody => "sync_notify.cannot_watch_body" [folder, reason],
    /// The Sync tray menu's pause item while syncing; it names the next action.
    SyncTrayPause => "sync_tray.pause",
    SyncTrayResume => "sync_tray.resume",
    SyncTrayOpenSync => "sync_tray.open_sync",
    SyncTrayAddFolder => "sync_tray.add_folder",
    SyncTrayOpenApp => "sync_tray.open_app",
    SyncTrayQuit => "sync_tray.quit",
    /// The tray icon's tooltip, and its title on Linux.
    SyncTrayTooltip => "sync_tray.tooltip",
    // The Dutchman Sync window: its folder list and the add-folder page.
    /// The window's title bar and the name beside the mark.
    SyncWindowTitle => "sync_window.title",
    SyncWindowAddFolder => "sync_window.add_folder",
    SyncWindowAutoUpdate => "sync_window.auto_update",
    /// A folder's pause button while it syncs; it names the next action.
    SyncWindowPause => "sync_window.pause",
    SyncWindowResume => "sync_window.resume",
    /// `{when}` is one of the `sync_window.*_ago` strings or `sync_window.never`.
    SyncWindowLastChecked => "sync_window.last_checked" [when],
    SyncWindowNever => "sync_window.never",
    SyncWindowSecondsAgo => "sync_window.seconds_ago" [count],
    SyncWindowMinutesAgo => "sync_window.minutes_ago" [count],
    SyncWindowHoursAgo => "sync_window.hours_ago" [count],
    SyncWindowDaysAgo => "sync_window.days_ago" [count],
    SyncWindowUpdateAll => "sync_window.update_all",
    SyncWindowNoDesigns => "sync_window.no_designs",
    SyncWindowColumnDesign => "sync_window.column_design",
    SyncWindowColumnProgram => "sync_window.column_program",
    SyncWindowColumnStatus => "sync_window.column_status",
    SyncWindowColumnAction => "sync_window.column_action",
    SyncWindowStatusOnshape => "sync_window.status_onshape",
    SyncWindowStatusChanged => "sync_window.status_changed",
    SyncWindowStatusUpdating => "sync_window.status_updating" [percent],
    SyncWindowStatusFailed => "sync_window.status_failed",
    SyncWindowStatusMissing => "sync_window.status_missing",
    SyncWindowStatusUpToDate => "sync_window.status_up_to_date",
    SyncWindowStatusUnchecked => "sync_window.status_unchecked",
    SyncWindowFetchAgain => "sync_window.fetch_again",
    SyncWindowUpdate => "sync_window.update",
    /// Opens a failed design's report.
    SyncWindowWhy => "sync_window.why",
    /// `{reason}` is the system's message, in English.
    SyncWindowCannotOpenApp => "sync_window.cannot_open_app" [reason],
    SyncWindowBack => "sync_window.back",
    SyncWindowHeading => "sync_window.heading",
    SyncWindowSourceFolder => "sync_window.source_folder",
    /// The title of the folder dialog the source folder's button opens.
    SyncWindowSourceDialog => "sync_window.source_dialog",
    SyncWindowOutputFolder => "sync_window.output_folder",
    /// The title of the folder dialog the output folder's button opens.
    SyncWindowOutputDialog => "sync_window.output_dialog",
    SyncWindowChoose => "sync_window.choose",
    SyncWindowStart => "sync_window.start",
    SyncWindowStartAtLogin => "sync_window.start_at_login",
    /// `{reason}` is the system's message, in English.
    SyncWindowCannotSaveSetting => "sync_window.cannot_save_setting" [reason],
    SyncWindowFolders => "sync_window.folders",
    /// `{reason}` is the system's message, in English.
    SyncWindowCannotSaveSwitch => "sync_window.cannot_save_switch" [reason],
    SyncWindowChooseSource => "sync_window.choose_source",
    SyncWindowChooseOutput => "sync_window.choose_output",
    SyncWindowNotAFolder => "sync_window.not_a_folder" [folder],
    SyncWindowNested => "sync_window.nested",
    /// `{reason}` is the system's message, in English.
    SyncWindowCannotCreate => "sync_window.cannot_create" [folder, reason],
    /// The notification shown when a folder is added.
    SyncWindowStartedTitle => "sync_window.started_title",
    SyncWindowStartedBody => "sync_window.started_body" [folder],
    /// Why a Fusion export or design list stopped, by the exporter's reason code.
    FusionExportInvalidJob => "fusion_export.invalid_job",
    FusionExportUnsupportedProtocol => "fusion_export.unsupported_protocol",
    FusionExportFolderBusy => "fusion_export.folder_busy",
    FusionExportOutputUnusable => "fusion_export.output_unusable",
    FusionExportNotFound => "fusion_export.not_found",
    FusionExportNotSignedIn => "fusion_export.not_signed_in",
    FusionExportFailing => "fusion_export.failing",
    FusionExportDiskFull => "fusion_export.disk_full",
    FusionExportOutputMissing => "fusion_export.output_missing",
    FusionExportOutputUnwritable => "fusion_export.output_unwritable",
    FusionExportMemory => "fusion_export.memory",
    FusionExportAccountChanged => "fusion_export.account_changed",
    FusionExportInterrupted => "fusion_export.interrupted",
    FusionExportCanceled => "fusion_export.canceled",
    /// Found by Dutchman itself: the exporter went away during a job.
    FusionExportAgentGone => "fusion_export.agent_gone",
    /// Found by Dutchman itself: the exporter never took the job.
    FusionExportNoAnswer => "fusion_export.no_answer",
    /// A reason code this version doesn't know, with no error name from the exporter.
    FusionExportUnexpectedError => "fusion_export.unexpected_error",
    /// The same, with the error name the exporter gave (never a design or path).
    FusionExportUnexpectedErrorNamed => "fusion_export.unexpected_error_named" [message],
    // The Fusion export window's stop-waiting lines, the notices it leaves when closed, and why a
    // request can't be written or the design list can't be shown.
    /// "Stop waiting" while Fusion lists your designs.
    FusionExportStoppedWaitingList => "fusion_export.stopped_waiting_list",
    /// "Stop waiting" during an export.
    FusionExportStoppedWaitingExport => "fusion_export.stopped_waiting_export",
    FusionExportListCanceled => "fusion_export.list_canceled",
    FusionExportNoList => "fusion_export.no_list",
    /// Shown outside the window, when it was closed, as an export stops or ends.
    FusionExportClosedGone => "fusion_export.closed_gone",
    FusionExportClosedProblems => "fusion_export.closed_problems",
    /// `{reason}` is the system's message, in English. When listing designs.
    FusionExportListFolder => "fusion_export.list_folder" [reason],
    /// The same, when an export starts.
    FusionExportExportFolder => "fusion_export.export_folder" [reason],
    /// `{feature}` is the code name of the exporter feature that is missing.
    FusionExportTooOld => "fusion_export.too_old" [feature],
    FusionExportJobsFolder => "fusion_export.jobs_folder" [reason],
    FusionExportWriteJob => "fusion_export.write_job" [reason],
    FusionExportRequestGone => "fusion_export.request_gone",
    /// Why the list of designs the exporter wrote can't be shown.
    FusionExportListUnread => "fusion_export.list_unread" [reason],
    FusionExportListMissing => "fusion_export.list_missing",
    FusionExportListUnreadable => "fusion_export.list_unreadable",
    FusionExportListNewer => "fusion_export.list_newer",
    FusionExportListNoHubs => "fusion_export.list_no_hubs",
    FusionExportListTooMany => "fusion_export.list_too_many" [limit],
    FusionExportListTooDeep => "fusion_export.list_too_deep" [limit],
    // Why the Fusion exporter's agent file or another of its files can't be used, and the names
    // the design list gives a hub, project or design that has none. The system's reason inside
    // one stays English.
    FusionExportAgentUnusable => "fusion_export.agent_unusable" [reason],
    FusionExportAgentJobsOutside => "fusion_export.agent_jobs_outside",
    /// Fills in the reason of an agent file, design list or CAD Lifeboat status it can't read.
    FusionExportFileUnread => "fusion_export.file_unread" [reason],
    FusionExportFileNotPlain => "fusion_export.file_not_plain",
    FusionExportFileTooLarge => "fusion_export.file_too_large",
    FusionExportNotRunning => "fusion_export.not_running",
    FusionExportUntitledHub => "fusion_export.untitled_hub",
    FusionExportUntitledProject => "fusion_export.untitled_project",
    FusionExportUntitledDesign => "fusion_export.untitled_design",
    // The From SolidCraft dialog, shown when SolidCraft sends a design to Dutchman.
    SendToAppTitle => "send_to_app.title",
    /// The hover text of the dialog's × button.
    SendToAppCloseDialog => "send_to_app.close_dialog",
    /// The status badge of a design without a link record.
    SendToAppNotMade => "send_to_app.not_made",
    /// The status badge of a design that matches its source.
    SendToAppStatusUpToDate => "send_to_app.status_up_to_date",
    SendToAppSourceChanged => "send_to_app.source_changed",
    SendToAppInputMissing => "send_to_app.input_missing",
    SendToAppInputChanged => "send_to_app.input_changed",
    SendToAppSourceUnavailable => "send_to_app.source_unavailable",
    /// `{source}` and `{record}` are paths.
    SendToAppSourceMissing => "send_to_app.source_missing" [source, record],
    SendToAppDesignUnreadable => "send_to_app.design_unreadable",
    SendToAppDesignNotSupported => "send_to_app.design_not_supported",
    SendToAppNotMadeExplained => "send_to_app.not_made_explained",
    /// `{saved}` and `{converted}` are dates, formatted in English.
    SendToAppEvidenceChanged => "send_to_app.evidence_changed" [saved, converted],
    SendToAppEvidence => "send_to_app.evidence" [converted],
    SendToAppShowSource => "send_to_app.show_source",
    SendToAppFetchAgain => "send_to_app.fetch_again",
    /// The disabled update button of a design that matches its source.
    SendToAppUpToDateButton => "send_to_app.up_to_date_button",
    SendToAppUpdate => "send_to_app.update",
    SendToAppChecking => "send_to_app.checking",
    SendToAppConvertAgain => "send_to_app.convert_again",
    SendToAppReport => "send_to_app.report",
    SendToAppClose => "send_to_app.close",
    SendToAppAttachFailed => "send_to_app.attach_failed" [path, reason],
    SendToAppAttachmentTooLarge => "send_to_app.attachment_too_large",
    SendToAppRecordNoFolder => "send_to_app.record_no_folder",
    SendToAppRecordUnreadable => "send_to_app.record_unreadable" [reason],
    SendToAppRecordTooLarge => "send_to_app.record_too_large",
    PlatformCliOnly => "platform.cli_only" [cli],
    PlatformStartFailed => "platform.start_failed" [program, reason],
    DesktopInstancePathTooLong => "desktop_instance.path_too_long",
    InstanceNotAnswering => "instance.not_answering",
    StartupChooseDesign => "startup.choose_design",
    StartupOneDesign => "startup.one_design",
    StartupChooseLinkRecord => "startup.choose_link_record",
    StartupUnknownArgument => "startup.unknown_argument" [argument],
    StartupLocateDesign => "startup.locate_design" [reason],
    StartupLocateLinkRecord => "startup.locate_link_record" [reason],
    StartupCannotListen => "startup.cannot_listen" [reason],
    StartupCannotOpen => "startup.cannot_open" [reason],
    StartupGraphicsHelp => "startup.graphics_help",
    StartupGraphicsTimeout => "startup.graphics_timeout" [help],
    StartupCannotMonitorGraphics => "startup.cannot_monitor_graphics" [reason],
    StartupWindowFailed => "startup.window_failed" [reason, help],
    SyncStartupNoProgram => "sync_startup.no_program" [reason],
    SyncStartupNoConfigFolder => "sync_startup.no_config_folder",
    SyncStartupNoStateFolder => "sync_startup.no_state_folder",
    SyncStartupAlreadyRunning => "sync_startup.already_running" [reason],
    SyncStartupSecondLaunch => "sync_startup.second_launch" [reason],
    SyncStartupWindow => "sync_startup.window" [reason],
    SyncEngineOutputFolder => "sync_engine.output_folder" [reason],
    SyncEngineConverter => "sync_engine.converter" [reason],
    SyncLoginNoFolder => "sync_login.no_folder",
    SyncLoginCannotCreate => "sync_login.cannot_create" [path, reason],
    SyncLoginCannotWrite => "sync_login.cannot_write" [path, reason],
    SyncLoginCannotRemove => "sync_login.cannot_remove" [path, reason],
    SyncLoginRegFailed => "sync_login.reg_failed" [status],
    SyncLoginCannotRunReg => "sync_login.cannot_run_reg" [reason],
    SyncLoginNoHome => "sync_login.no_home",
    SyncArgsAddUsage => "sync_args.add_usage",
    SyncArgsCannotAdd => "sync_args.cannot_add" [folder, reason],
    SyncArgsUnknownArgument => "sync_args.unknown_argument" [argument],
    SyncControllerCannotSavePause => "sync_controller.cannot_save_pause" [reason],
    /// One sentence under the heading of Dutchman Sync's first screen.
    SyncWindowExplain => "sync_window.explain",
    /// The line under a finished conversion offering Dutchman Sync.
    SyncOfferNote => "sync_offer.note",
    /// The button beside that line; it opens Dutchman Sync with the folders filled in.
    SyncOfferButton => "sync_offer.button",
    /// `{reason}` is the system's message, in English.
    SyncOfferCannotOpen => "sync_offer.cannot_open" [reason],
    /// The link beside the keep-up-to-date switch; opens the Dutchman Sync page of the guide.
    HelpMenuAboutSync => "help_menu.about_sync",
    DownloadFile => "ui.audit_0",
    TheLastRunDidnTFinish => "ui.audit_3",
    OpenItsLogFolder => "ui.audit_4",
    Dismiss => "ui.audit_5",
    JoinTheDutchmanDiscord => "ui.audit_6",
    SupportDutchmanOpensDutchmancadXyz => "ui.audit_7",
    SolidCraftTargetAndInstalledVersion => "ui.audit_8",
    DropDesignFilesFoldersZIPsOrLink => "ui.audit_9",
    Remove => "ui.audit_10",
    AddFiles => "ui.audit_12",
    OnshapePublicFusionOrGoogleDriveFile => "ui.audit_15",
    AddLink => "ui.audit_16",
    DownloadingSharedFiles => "ui.audit_17",
    ConversionOnshapeConnected => "ui.audit_18",
    SaveYourOnshapeAPIKeysOrOpen => "ui.audit_20",
    DropOrPasteFilesOrLinksV => "ui.audit_21",
    DropOrPasteFilesOrLinksCtrl => "ui.audit_22",
    Preset => "ui.audit_23",
    Advanced => "ui.audit_24",
    PartPositions => "ui.audit_25",
    UpAxis => "ui.audit_26",
    Keep => "ui.audit_27",
    FeatureHistory => "ui.audit_28",
    Sketches => "ui.audit_29",
    Joints => "ui.audit_30",
    CopperLayers => "ui.audit_31",
    InnerCopperLayers => "ui.audit_32",
    CircuitBoardsAlsoReadEachInnerCopper => "ui.audit_33",
    AddACircuitBoardToUseThis => "ui.audit_34",
    SolderMask => "ui.audit_35",
    ConformalFollowsTheCopper => "ui.audit_36",
    FlatSheet => "ui.audit_37",
    ArtworkLayers => "ui.audit_38",
    Layers => "ui.audit_39",
    ConversionLayers => "ui.audit_40",
    Default => "ui.audit_41",
    ReadingBoardLayers => "ui.audit_42",
    ChooseABoardFileToListIts => "ui.audit_43",
    StandardRealisticPartBodies => "ui.audit_44",
    NonePlacedPartsOnly => "ui.audit_45",
    StandardGivesEveryPartARealisticPackage => "ui.audit_46",
    PlacedPartsOnlyNoPartBodiesAre => "ui.audit_47",
    InventorProject => "ui.audit_48",
    WhereAnAssemblySPartFilesAre => "ui.audit_49",
    Automatic => "ui.audit_50",
    OutputFormat => "ui.audit_51",
    FreeCADMacroExperimental => "ui.audit_53",
    FreeCADDocumentExperimental => "ui.audit_54",
    DXFConvertCommandOnly => "ui.audit_55",
    SolidWorksMacroNotSupportedYet => "ui.audit_56",
    ExistingFiles => "ui.audit_57",
    ReplaceExistingFiles => "ui.audit_58",
    YouChoosePerFileBeforeItStarts => "ui.audit_59",
    Checks => "ui.audit_60",
    CheckFeatureHistoryInSolidCraft => "ui.audit_61",
    ConvertAndCheckHistoryEvenIfMemory => "ui.audit_62",
    ForceTheConversionAndHistoryCheckDespite => "ui.audit_63",
    SolidCraftVersion => "ui.audit_64",
    OpenDiagnosticsFolder => "ui.audit_65",
    BatchReport => "ui.audit_66",
    SaveTo => "ui.audit_67",
    NotChosenYet => "ui.audit_68",
    Change => "ui.audit_69",
    Refresh => "ui.audit_70",
    LookAtTheSourcesAgain => "ui.audit_71",
    ReConvertChanged => "ui.audit_72",
    ConvertEachChangedSourceAgainADesign => "ui.audit_73",
    KeepThisFolderUpToDate => "ui.audit_75",
    DutchmanSyncConvertsADesignAgainWhen => "ui.audit_76",
    Convert => "ui.audit_77",
    Formats => "ui.audit_78",
    L0L9CadmpegSPublishedFormatSupport => "ui.audit_79",
    FusionToolLibraryToolsJson => "ui.audit_80",
    ExportFromFusion => "ui.audit_81",
    AskTheFusionExporterInYourFusion => "ui.audit_82",
    ConvertedDesignsAppearHere => "ui.audit_83",
    ConvertAVariant => "ui.audit_84",
    ContinueFetching => "ui.audit_85",
    ReplaceTheOriginal => "ui.audit_86",
    RenameConvertedFile => "ui.audit_87",
    ShowInFolder => "ui.audit_89",
    RunMacroInFreeCAD => "ui.audit_90",
    InFreeCADChooseMacroMacrosExecute => "ui.audit_91",
    OpenInSolidCraft => "ui.audit_92",
    Rename => "ui.audit_93",
    ShowBundle => "ui.audit_94",
    SendToDutchman => "ui.audit_95",
    SearchAFolder => "ui.audit_97",
    FindAFile => "ui.audit_98",
    SaveTheFullLog => "ui.audit_99",
    AskYourAIAboutThisFile => "ui.audit_100",
    CopiedPasteItIntoYourAIAssistant => "ui.audit_101",
    Copy => "ui.audit_102",
    ChooseThisFileInIsThereA => "ui.audit_104",
    AddDesigns => "ui.audit_105",
    AddAFolderOfDesigns => "ui.audit_106",
    ChooseTheOutputFolder => "ui.audit_107",
    ChooseTheProjectFolderForAssembliesPart => "ui.audit_108",
    ChooseAFolderHoldingTheMissingPart => "ui.audit_109",
    ConversionSaveTheFullLog => "ui.audit_110",
    ChooseSolidcraftCli => "ui.audit_111",
    FindAMissingPartFile => "ui.audit_112",
    DownloadFrom => "ui.formatted_0" [a0, size, a1],
    GBOfMemoryFree => "ui.formatted_1" [a0],
    ThisBoardHasVariants => "ui.formatted_2" [a0],
    OpensWithTheSystemSAppFor => "ui.formatted_3" [a0],
    JobFileOfDesignOf => "ui.formatted_4" [a0, a1, a2, a3],
    AssemblyOfParts => "ui.formatted_5" [a0, a1, a2],
    Part => "ui.formatted_6" [name, feature],
    TooLargeUseThisOriginalFileWith => "ui.formatted_7" [a0],
    SettingsTitle => "ui.SettingsTitle",
    SettingsUpdates => "ui.SettingsUpdates",
    SettingsHeader => "ui.SettingsHeader",
    UpdatesDisabled => "ui.updates_disabled" [version, reason],
    Fast => "ui.helper_0",
    Full => "ui.helper_1",
    Standard => "ui.helper_2",
    StandUpYUpToZUp => "ui.helper_3",
    KeepTheFileSAxes => "ui.helper_4",
    StandsADesignUpWhenItsSource => "ui.helper_5",
    AlwaysRotatesSoYBecomesZ => "ui.helper_6",
    NeverRotatesEvenForADesignThat => "ui.helper_7",
    Section1AddYourDesigns => "ui.helper_8",
    Section2ChooseWhereToSaveThem => "ui.helper_9",
    Section3PickHowToConvertThem => "ui.helper_10",
    ChangedSinceLastConvert => "ui.helper_11",
    Results => "ui.helper_12",
    ReportThisDesign => "ui.helper_13",
    ReportAProblem => "ui.helper_14",
    ShapeOnlyNoFeatureHistorySketchesParameters => "ui.helper_15",
    FeatureHistorySketchesParametersAndJointsThat => "ui.helper_16",
    ConversionFeatureHistorySketchesParametersAndJointsThat => "ui.helper_17",
    SizeUnknown => "ui.helper_18",
    AddinsHeading => "addins.heading",
    AddinsExplain => "addins.explain",
    AddinsFusion => "addins.fusion",
    AddinsInventor => "addins.inventor",
    AddinsNotAvailable => "addins.not_available",
    AddinsProgramNotFound => "addins.program_not_found" [program],
    AddinsNotInstalled => "addins.not_installed",
    AddinsInstalled => "addins.installed" [version],
    AddinsInstalledUnknown => "addins.installed_unknown",
    AddinsInstallFusion => "addins.install_fusion",
    AddinsInstallInventor => "addins.install_inventor",
    AddinsReinstall => "addins.reinstall",
    AddinsInstalling => "addins.installing",
    AddinsNextFusion => "addins.next_fusion",
    AddinsNextInventor => "addins.next_inventor",
    AddinsNoRelease => "addins.no_release",
    AddinsDownloadFailed => "addins.download_failed" [detail],
    AddinsChecksum => "addins.checksum",
    AddinsPackage => "addins.package" [detail],
    AddinsWriteFailed => "addins.write_failed" [detail],
    AddinsInUse => "addins.in_use" [program],
    AddinsScript => "addins.script" [detail],
    ModulesHeading => "modules.heading",
    ModulesExplain => "modules.explain",
    ModulesSearchHint => "modules.search_hint",
    ModulesSearchLabel => "modules.search_label",
    ModulesCheckAgain => "modules.check_again",
    ModulesLoading => "modules.loading",
    ModulesDownloadsOffSaved => "modules.downloads_off_saved" [variable, age],
    ModulesDownloadsOffNone => "modules.downloads_off_none" [variable],
    ModulesSavedCopy => "modules.saved_copy" [age],
    ModulesListFailed => "modules.list_failed" [detail],
    ModulesAgeLess => "modules.age_less",
    ModulesAgeMinute => "modules.age_minute" [count],
    ModulesAgeMinutes => "modules.age_minutes" [count],
    ModulesAgeHour => "modules.age_hour" [count],
    ModulesAgeHours => "modules.age_hours" [count],
    ModulesAgeDay => "modules.age_day" [count],
    ModulesAgeDays => "modules.age_days" [count],
    ModulesLeftOut => "modules.left_out" [note],
    ModulesEmpty => "modules.empty",
    ModulesNoMatch => "modules.no_match",
    ModulesByLine => "modules.by_line" [version, author],
    ModulesStandingLine => "modules.standing_line" [standing],
    ModulesStandingOfficial => "modules.standing_official",
    ModulesStandingCommunity => "modules.standing_community",
    ModulesStandingUnverified => "modules.standing_unverified",
    ModulesReads => "modules.reads" [list],
    ModulesWrites => "modules.writes" [list],
    ModulesNothing => "modules.nothing",
    ModulesRepository => "modules.repository",
    ModulesRepositoryAccessible => "modules.repository_accessible" [name],
    ModulesInstalled => "modules.installed" [version],
    ModulesInstalledNoVersion => "modules.installed_no_version",
    ModulesUpdateAvailable => "modules.update_available" [version],
    ModulesWithdrawnRow => "modules.withdrawn_row" [reason],
    ModulesWithdrawnWarning => "modules.withdrawn_warning" [name],
    ModulesWithdrawnAdvice => "modules.withdrawn_advice",
    ModulesCannotOther => "modules.cannot_other",
    ModulesCannotNoDownload => "modules.cannot_no_download",
    ModulesCannotNeedsList => "modules.cannot_needs_list",
    ModulesNotOurs => "modules.not_ours" [name],
    ModulesNotOursRemove => "modules.not_ours_remove" [name],
    ModulesInstall => "modules.install",
    ModulesInstallAccessible => "modules.install_accessible" [name],
    ModulesUpdate => "modules.update",
    ModulesUpdateAccessible => "modules.update_accessible" [name],
    ModulesRemove => "modules.remove",
    ModulesRemoveAccessible => "modules.remove_accessible" [name],
    ModulesUnlistedHeading => "modules.unlisted_heading",
    ModulesUnlistedVersion => "modules.unlisted_version" [name, version],
    ModulesUnlistedNoVersion => "modules.unlisted_no_version" [name],
    ModulesElectronicsNote => "modules.electronics_note",
    ModulesConfirmInstallTitle => "modules.confirm_install_title" [name],
    ModulesConfirmUpdateTitle => "modules.confirm_update_title" [name],
    ModulesConfirmRemoveTitle => "modules.confirm_remove_title" [name],
    ModulesFactVersion => "modules.fact_version" [value],
    ModulesFactMadeBy => "modules.fact_made_by" [value],
    ModulesFactRepository => "modules.fact_repository" [value],
    ModulesFactLicense => "modules.fact_license" [value],
    ModulesFactDownload => "modules.fact_download" [size],
    ModulesFactReplaces => "modules.fact_replaces" [version],
    ModulesBefore => "modules.before",
    ModulesWarningOfficial => "modules.warning_official",
    ModulesWarningOther => "modules.warning_other",
    ModulesRemoveBody => "modules.remove_body",
    ModulesCancel => "modules.cancel",
    ModulesChecking => "modules.checking" [name],
    ModulesInstalling => "modules.installing" [name],
    ModulesRemoving => "modules.removing" [name],
    ModulesDoneInstalled => "modules.done_installed" [name, version],
    ModulesDoneUpdated => "modules.done_updated" [name, old, version],
    ModulesNotRecorded => "modules.not_recorded" [name],
    ModulesDoneRemoved => "modules.done_removed" [name],
    ModulesDoneCurrent => "modules.done_current" [name, installed, listed],
    ModulesFailedInstall => "modules.failed_install" [name, detail],
    ModulesFailedRemove => "modules.failed_remove" [name, detail],
    ModulesStopped => "modules.stopped",
    ModulesNoFolder => "modules.no_folder",
    ModulesChangedRemove => "modules.changed_remove" [name],
    ModulesDownloadsOffInstall => "modules.downloads_off_install" [variable],
    ModulesReasonNoConnection => "modules.reason_no_connection",
    ModulesReasonListNoConnection => "modules.reason_list_no_connection",
    ModulesReasonMismatch => "modules.reason_mismatch",
    ModulesReasonChanged => "modules.reason_changed",
    ModulesDetailEnglish => "modules.detail_english" [detail],
    ModulesWaitBusy => "modules.wait_busy",
    ModulesCheckAgainOff => "modules.check_again_off" [variable],

    Activity => "activity.title",
    OpenActivityLog => "activity.open_file",
    ActivityExplain => "activity.explain",
    ShowActivity => "activity.show",
}

/// A language the app has a catalog for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Locale {
    #[default]
    En,
    /// German; board controls use the explicit app language override.
    De,
    /// Synthetic language whose entire catalog is pending; never available in the app.
    #[cfg(test)]
    Pending,
}

impl Locale {
    /// Every language with a catalog.
    #[cfg(test)]
    pub(crate) const ALL: &'static [Locale] = &[Locale::En, Locale::De];
}

#[derive(Debug, Default, Deserialize)]
struct Entry {
    /// The English the translation was made from.
    source: String,
    text: String,
}

#[derive(Debug, Default)]
struct Translation {
    done: BTreeMap<String, Entry>,
    pending: BTreeMap<String, String>,
}

#[derive(Debug, Default)]
struct Catalogs {
    en: BTreeMap<String, String>,
    de: Translation,
}

impl Catalogs {
    fn translation(&self, locale: Locale) -> Option<&Translation> {
        match locale {
            Locale::En => None,
            Locale::De => Some(&self.de),
            #[cfg(test)]
            Locale::Pending => {
                static PENDING: OnceLock<Translation> = OnceLock::new();
                Some(PENDING.get_or_init(|| Translation {
                    done: BTreeMap::new(),
                    pending: serde_json::from_str(EN).unwrap_or_default(),
                }))
            }
        }
    }
}

const EN: &str = include_str!("../locales/en.json");
const DE: &str = include_str!("../locales/de.json");
const DE_PENDING: &str = include_str!("../locales/de.pending.json");

fn catalogs() -> &'static Catalogs {
    static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
    // The catalogs are built into the app and the tests read every one, so an empty map
    // here (showing ids) can only come from a catalog edit that skipped the tests.
    CATALOGS.get_or_init(|| Catalogs {
        en: serde_json::from_str(EN).unwrap_or_default(),
        de: Translation {
            done: serde_json::from_str(DE).unwrap_or_default(),
            pending: serde_json::from_str(DE_PENDING).unwrap_or_default(),
        },
    })
}

fn lookup<'a>(catalogs: &'a Catalogs, locale: Locale, id: &'a str) -> &'a str {
    let english = catalogs.en.get(id).map_or(id, String::as_str);
    let Some(translation) = catalogs.translation(locale) else {
        return english;
    };
    if translation.pending.contains_key(id) {
        return english;
    }
    match translation.done.get(id) {
        Some(entry) if entry.source == english => &entry.text,
        _ => english,
    }
}

/// A string in `locale`, or in English when it has no current translation.
pub(crate) fn current_text(id: Text) -> &'static str {
    text(current_locale(), id)
}

pub(crate) fn text(locale: Locale, text: Text) -> &'static str {
    lookup(catalogs(), locale, text.id())
}

/// A string in `locale` with each `{name}` placeholder filled in from `values`.
///
/// Placeholders have names, not positions, so a translation can put them in any order.
/// Numbers are formatted by the caller.
pub(crate) fn format(locale: Locale, text: Text, values: &[(&str, &str)]) -> String {
    fill(self::text(locale, text), values)
}

/// Replaces each `{name}` in `template` with its value, in one pass: a value is never searched
/// for placeholders itself, and a placeholder without a value stays as written.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, tail)) = after.split_once('}') else {
            out.push('{');
            out.push_str(after);
            return out;
        };
        match values.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => out.push_str(value),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Whole-unit pacing estimate; network and processing time are additional.
pub(crate) fn pacing_time(locale: Locale, seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    let minutes = seconds >= 60.0;
    let count = if minutes {
        (seconds / 60.0).ceil()
    } else {
        seconds.ceil()
    };
    if count == 1.0 {
        return text(
            locale,
            if minutes {
                Text::OnshapePaceMinute
            } else {
                Text::OnshapePaceSecond
            },
        )
        .to_owned();
    }
    format(
        locale,
        if minutes {
            Text::OnshapePaceMinutes
        } else {
            Text::OnshapePaceSeconds
        },
        &[("count", &std::format!("{count:.0}"))],
    )
}

/// Formats a decimal with the UI's precision rules and language's decimal separator.
/// Callers pass numeric values only; this does not alter catalog or user text.
pub(crate) fn decimal(
    locale: Locale,
    value: f64,
    decimals: std::ops::RangeInclusive<usize>,
) -> String {
    let text = eframe::egui::emath::format_with_decimals_in_range(value, decimals);
    match locale {
        #[cfg(test)]
        Locale::Pending => text,
        Locale::En => text,
        Locale::De => text.replace('.', ","),
    }
}

/// Accepts the locale's decimal separator when editing a numeric control.
pub(crate) fn parse_decimal(locale: Locale, text: &str) -> Option<f64> {
    match locale {
        #[cfg(test)]
        Locale::Pending => text.trim().parse().ok(),
        Locale::En => text.trim().parse().ok(),
        Locale::De => text.trim().replace(',', ".").parse().ok(),
    }
}

/// Explicit app language override; LANG does not select Dutchman's UI language.
pub(crate) fn current_locale() -> Locale {
    if std::env::var("DUTCHMAN_LANGUAGE").is_ok_and(|v| v == "de" || v == "de-DE") {
        Locale::De
    } else {
        Locale::En
    }
}

/// Match the shared core's complete templates without translating file or design names.
pub(crate) fn check_text(source: &str) -> String {
    check_text_in(current_locale(), source)
}

/// Ends an estimate whose history can need far more memory than the figure in it.
pub(crate) const HISTORY_MEMORY_SENTENCE: &str = " The design history can need much more memory.";

fn check_text_in(locale: Locale, source: &str) -> String {
    if source.contains('\n') {
        return source
            .lines()
            .map(|line| check_text_in(locale, line))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(estimate) = source.strip_suffix(HISTORY_MEMORY_SENTENCE) {
        return std::format!(
            "{} {}",
            check_text_in(locale, estimate),
            text(locale, Text::EstimateHistory)
        );
    }
    for id in [
        Text::EstimateUpTo,
        Text::EstimateRange,
        Text::EstimateUnderMinute,
        Text::EstimateAbout,
        Text::EstimateUnder,
        Text::EstimateRoughly,
        Text::CheckSummaryOne,
        Text::CheckSummary,
        Text::CheckUnknown,
        Text::CheckIncluded,
        Text::CheckFile,
        Text::CheckRunning,
        Text::CheckStill,
        Text::CheckHistory,
        Text::CheckLimit,
        Text::CheckKept,
    ] {
        // The core keeps CLI guidance; the app renders its own catalog wording.
        let template = match id {
            Text::CheckRunning => {
                "Checking {target} in SolidCraft: {elapsed} (--no-verify skips this step)"
            }
            Text::CheckStill => {
                "Still checking {target} in SolidCraft: {elapsed} (--no-verify skips this step)"
            }
            _ if locale == Locale::En => continue,
            _ => text(Locale::En, id),
        };
        let mut pattern = template;
        let mut rest = source;
        let mut values = Vec::new();
        let mut matched = true;
        while let Some((literal, tail)) = pattern.split_once('{') {
            let Some(after_literal) = rest.strip_prefix(literal) else {
                matched = false;
                break;
            };
            let Some((key, tail)) = tail.split_once('}') else {
                matched = false;
                break;
            };
            let delimiter = tail.split('{').next().unwrap_or(tail);
            let end = if delimiter.is_empty() {
                Some(after_literal.len())
            } else {
                after_literal.find(delimiter)
            };
            let Some(end) = end else {
                matched = false;
                break;
            };
            let Some(value) = after_literal.get(..end) else {
                matched = false;
                break;
            };
            let value = if key == "details" {
                check_text_in(locale, &value.replacen(" of memory and ", ", ", 1)).replacen(
                    ", ",
                    " Arbeitsspeicher und ",
                    1,
                )
            } else if key == "memory" || key == "time" {
                check_text_in(locale, value)
            } else if matches!(key, "value" | "low" | "high") {
                // Reject sentence and name matches before localizing decimal punctuation.
                let number = value.split_whitespace().next().unwrap_or_default();
                let suffix = value.strip_prefix(number).unwrap_or_default().trim();
                if number.is_empty()
                    || !number.chars().all(|c| c.is_ascii_digit() || c == '.')
                    || number.parse::<f64>().is_err()
                    || !matches!(suffix, "" | "GB" | "MB" | "min")
                {
                    matched = false;
                    break;
                }
                value.replace('.', ",")
            } else if matches!(key, "target" | "outcome") {
                check_text_in(locale, value)
            } else {
                value.to_owned()
            };
            values.push((key, value));
            rest = after_literal.get(end..).unwrap_or_default();
            pattern = tail;
        }
        if matched && rest == pattern {
            let values: Vec<_> = values
                .iter()
                .map(|(key, value)| (*key, value.as_str()))
                .collect();
            return format(locale, id, &values);
        }
    }
    source.to_owned()
}

pub(crate) fn result_text(source: &str) -> String {
    result_text_in(current_locale(), source)
}

fn result_text_in(locale: Locale, source: &str) -> String {
    for (prefix, suffix, id, arg) in [
        (
            "Paste the message. Dutchy replies with a private upload link (up to ",
            ").",
            Text::ResultDmLink,
            "limit",
        ),
        (
            "Paste the message. Dutchy replies with a private upload link for the tool library (",
            " hours).",
            Text::ResultDmTools,
            "hours",
        ),
    ] {
        if let Some(value) = source
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
        {
            return format(locale, id, &[(arg, value)]);
        }
    }
    if let Some(subject) = source.strip_suffix(": geometry not supported yet") {
        return std::format!("{subject}: {}", text(locale, Text::ResultGeometry));
    }
    if let Some(translated) = history_summary_in(locale, source) {
        return translated;
    }
    if let Some(translated) = rest_imported_in(locale, source) {
        return translated;
    }
    // Dutchman's own "<subject>: <Feature> is not supported yet." note; the feature name
    // and the subject code are kept as written.
    if let Some((subject, feature)) = source
        .split_once(": ")
        .and_then(|(subject, rest)| Some((subject, rest.strip_suffix(" is not supported yet.")?)))
    {
        if !subject.is_empty() && !feature.is_empty() && !feature.contains(". ") {
            return std::format!(
                "{subject}: {}",
                format(locale, Text::ResultUnsupported, &[("feature", feature)])
            );
        }
    }
    board_text_in(locale, source)
}

/// Matches `source` against the start of an English catalog template, returning the values its
/// `{name}` placeholders stood for and what follows the match. A placeholder used twice must
/// have the same value both times.
fn take_template<'a>(template: &str, source: &'a str) -> Option<(Vec<(String, &'a str)>, &'a str)> {
    let mut values: Vec<(String, &'a str)> = Vec::new();
    let mut rest = source;
    let mut pattern = template;
    loop {
        let Some((literal, tail)) = pattern.split_once('{') else {
            return Some((values, rest.strip_prefix(pattern)?));
        };
        rest = rest.strip_prefix(literal)?;
        let (key, tail) = tail.split_once('}')?;
        let delimiter = tail.split('{').next().unwrap_or(tail);
        if delimiter.is_empty() {
            return None;
        }
        let end = rest.find(delimiter)?;
        let value = rest.get(..end)?;
        match values.iter().find(|(name, _)| name == key) {
            Some((_, seen)) if *seen != value => return None,
            Some(_) => {}
            None => values.push((key.to_owned(), value)),
        }
        rest = rest.get(end..)?;
        pattern = tail;
    }
}

fn filled(locale: Locale, id: Text, values: &[(String, &str)]) -> String {
    let values: Vec<_> = values
        .iter()
        .map(|(key, value)| (key.as_str(), *value))
        .collect();
    format(locale, id, &values)
}

/// The shared presenter's result word ("Partly converted", "Failed", …) in the app's language.
pub(crate) fn status_word(source: &str) -> String {
    status_word_in(current_locale(), source)
}

fn status_word_in(locale: Locale, source: &str) -> String {
    [
        Text::DoctorStatusConverted,
        Text::DoctorStatusIncomplete,
        Text::ResultStatusFailed,
        Text::ResultStatusNotSupported,
        Text::ResultStatusNoHistory,
        Text::ResultStatusSomeToolsLeftOut,
        Text::ResultStatusPartly,
        Text::ResultStatusStopped,
        Text::ResultStatusWaiting,
        Text::ResultStatusConverting,
        Text::ResultStatusNotStarted,
        Text::ResultStatusSkipped,
    ]
    .into_iter()
    .find(|id| text(Locale::En, *id) == source)
    .map_or_else(|| source.to_owned(), |id| text(locale, id).to_owned())
}

const FORMAT_WORDS: [Text; 6] = [
    Text::FormatReadsGeometry,
    Text::FormatReadsWithModule,
    Text::FormatOpenDirectly,
    Text::FormatDrawing,
    Text::FormatOpensNoGeometry,
    Text::FormatNotReadYet,
];

/// What Dutchman can do with a format, as `Format::words` words it, in the app's language.
pub(crate) fn format_words(source: &str) -> String {
    format_words_in(current_locale(), source)
}

fn format_words_in(locale: Locale, source: &str) -> String {
    FORMAT_WORDS
        .into_iter()
        .find(|id| text(Locale::En, *id) == source)
        .map_or_else(|| source.to_owned(), |id| text(locale, id).to_owned())
}

/// A format line ("Fusion .f3d: reads geometry"): the program and suffix stay as they are, and
/// the words after them are translated.
pub(crate) fn format_line(source: &str) -> String {
    format_line_in(current_locale(), source)
}

fn format_line_in(locale: Locale, source: &str) -> String {
    for id in FORMAT_WORDS {
        if let Some(head) = source
            .strip_suffix(text(Locale::En, id))
            .filter(|head| head.ends_with(": "))
        {
            return std::format!("{head}{}", text(locale, id));
        }
    }
    source.to_owned()
}

/// The invitation to help (`dutchman::json::fixtures_pitch`) in the app's language. The links
/// in it are kept as written.
pub(crate) fn pitch_text(source: &str) -> String {
    pitch_text_in(current_locale(), source)
}

fn pitch_text_in(locale: Locale, source: &str) -> String {
    let en = |id| text(Locale::En, id);
    let Some(mut rest) = source.strip_suffix(en(Text::PitchWrongFile)) else {
        return source.to_owned();
    };
    let mut out = String::new();
    for id in [Text::PitchOnshapeOnly, Text::PitchPrograms] {
        if let Some((values, after)) = take_template(en(id), rest) {
            // A report that names no program says "CAD programs": a phrase to translate, not a name.
            let (any_en, any) = (
                en(Text::PitchAnyProgram),
                text(locale, Text::PitchAnyProgram),
            );
            let owned: Vec<(String, String)> = values
                .into_iter()
                .map(|(key, value)| {
                    let value = if key == "programs" {
                        value.replace(any_en, any)
                    } else {
                        value.to_owned()
                    };
                    (key, value)
                })
                .collect();
            let values: Vec<(String, &str)> = owned
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str()))
                .collect();
            out.push_str(&filled(locale, id, &values));
            rest = after;
            break;
        }
    }
    if let Some(after) = rest.strip_prefix(en(Text::PitchOnshapeAlso)) {
        out.push_str(text(locale, Text::PitchOnshapeAlso));
        rest = after;
    }
    if !rest.is_empty() {
        return source.to_owned();
    }
    out.push_str(text(locale, Text::PitchWrongFile));
    out
}

/// "Features 1–7 are editable; from Hole 1 on, the part is one imported body." and its
/// variants, with the part's name in front and the reason behind, in the app's language. The
/// feature and part names and the reason are kept as written.
fn rest_imported_in(locale: Locale, source: &str) -> Option<String> {
    if locale == Locale::En {
        return None;
    }
    for id in [
        Text::ResultRestNone,
        Text::ResultRestOne,
        Text::ResultRestMany,
    ] {
        let capital = text(Locale::En, id);
        let mut chars = capital.chars();
        let small: String = chars
            .next()
            .map(|first| first.to_lowercase().chain(chars).collect())?;
        // Alone, the sentence starts with a capital; after a part's name it does not.
        let split = source.split_once(": ");
        let attempts = [
            (None, Some(source), capital),
            (
                split.map(|(part, _)| part),
                split.map(|(_, body)| body),
                small.as_str(),
            ),
        ];
        for (part, body, template) in attempts {
            let Some((values, tail)) = body.and_then(|body| take_template(template, body)) else {
                continue;
            };
            let from = values.iter().find(|(key, _)| key == "from")?.1;
            let numeric = values
                .iter()
                .all(|(key, value)| key != "count" || value.bytes().all(|b| b.is_ascii_digit()));
            let reason_ok = tail.is_empty()
                || tail
                    .strip_prefix(&std::format!(" {from}: "))
                    .is_some_and(|reason| reason.ends_with('.'));
            if !numeric || from.is_empty() || !reason_ok {
                continue;
            }
            let sentence = filled(locale, id, &values);
            return Some(match part {
                Some(part) => std::format!("{part}: {sentence}{tail}"),
                None => std::format!("{sentence}{tail}"),
            });
        }
    }
    None
}

/// The partial-history outcome line the shared presenter builds, in the app's language.
fn history_summary_in(locale: Locale, source: &str) -> Option<String> {
    if source == text(Locale::En, Text::ResultHistoryPartialBare) {
        return Some(text(locale, Text::ResultHistoryPartialBare).to_owned());
    }
    let counts = source.strip_prefix("Partial editable history, ")?;
    let numeric = |value: &str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    if let Some(counts) = counts.strip_suffix("; one step is a frozen shape.") {
        let (rebuilt, total) = counts
            .strip_suffix(" features rebuilt")?
            .split_once(" of ")?;
        return (numeric(rebuilt) && numeric(total)).then(|| {
            format(
                locale,
                Text::ResultHistoryPartialFrozen,
                &[("rebuilt", rebuilt), ("total", total)],
            )
        });
    }
    let counts = counts.strip_suffix("; the rest is one imported body.")?;
    let (counts, reapplied) = match counts.split_once(", ") {
        Some((counts, tail)) => (
            counts,
            Some(tail.strip_suffix(" kept and re-applied to the final body")?),
        ),
        None => (counts, None),
    };
    let (rebuilt, total) = counts
        .strip_suffix(" features rebuilt")?
        .split_once(" of ")?;
    if !numeric(rebuilt) || !numeric(total) {
        return None;
    }
    Some(match reapplied {
        Some(count) if numeric(count) => format(
            locale,
            Text::ResultHistoryPartialReapplied,
            &[("rebuilt", rebuilt), ("total", total), ("count", count)],
        ),
        Some(_) => return None,
        None => format(
            locale,
            Text::ResultHistoryPartial,
            &[("rebuilt", rebuilt), ("total", total)],
        ),
    })
}

pub(crate) fn board_text(source: &str) -> String {
    board_text_in(current_locale(), source)
}

fn board_text_in(locale: Locale, source: &str) -> String {
    let ids = [
        Text::PlainNote0,
        Text::PlainNote1,
        Text::PlainNote2,
        Text::PlainNote3,
        Text::PlainNote4,
        Text::PlainNote5,
        Text::PlainNote6,
        Text::PlainNote7,
        Text::PlainNote8,
        Text::PlainNote9,
        Text::PlainNote10,
        Text::PlainNote11,
        Text::PlainNote12,
        Text::PlainNote13,
        Text::PlainNote14,
        Text::PlainNote15,
        Text::PlainNote16,
        Text::PlainNote18,
        Text::PlainNote20,
        Text::PlainNote21,
        Text::PlainNote22,
        Text::PlainNote23,
        Text::PlainNote24,
        Text::PlainNote25,
        Text::PlainNote26,
        Text::PlainNote27,
        Text::PlainNote28,
        Text::PlainNote29,
        Text::PlainNote30,
        Text::PlainNote31,
        Text::PlainNote32,
        Text::PlainNote33,
        Text::PlainNote34,
        Text::PlainNote35,
        Text::PlainNote36,
        Text::ResultReportFile,
        Text::ResultJoinTitle,
        Text::ResultJoinButton,
        Text::ResultJoinNote,
        Text::ResultDmTitle,
        Text::ResultDmButton,
        Text::ResultStepTitle,
        Text::ResultDrag,
        Text::ResultGeometry,
        Text::SaveTheFullLog,
        Text::ResultLosses,
        Text::ResultDetails,
        Text::ResultDeveloper,
        Text::ResultInfo,
        Text::ResultDegraded,
        Text::ResultDropped,
        Text::ResultConvertedIntro,
        Text::BoardLeftOutMany,
        Text::BoardLeftOutOne,
        Text::BoardFromFile,
        Text::BoardCircuitBoards,
        Text::BoardChooseShort,
        Text::BoardDialog,
        Text::BoardFolder,
        Text::BoardChoose,
        Text::BoardFileHelp,
        Text::BoardKicad,
        Text::BoardModelsOne,
        Text::BoardModelsMany,
        Text::BoardProject,
        Text::BoardEmbedded,
        Text::BoardUser,
        Text::BoardBoard,
        Text::BoardMissing,
        Text::BoardStandinOne,
        Text::BoardStandinMany,
        Text::BoardFallback,
        Text::BoardNotFound,
        Text::BoardMore,
        Text::BoardLibrary,
        Text::BoardHelp,
    ];
    ids.iter()
        .find_map(|id| (text(Locale::En, *id) == source).then(|| text(locale, *id).to_owned()))
        .unwrap_or_else(|| source.to_owned())
}

/// Translate the shared report's count summary at the desktop boundary.
pub(crate) fn result_summary(source: &str) -> String {
    source
        .split(' ')
        .map(|word| {
            let bare = word.trim_end_matches([',', ':']);
            format!("{}{}", board_text(bare), &word[bare.len()..])
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Localize the completed conversion count without changing the shared report text.
pub(crate) fn left_summary(source: &str) -> String {
    if let Some((converted, failed)) = source.split_once(" converted, ") {
        if let Some(failed) = failed.strip_suffix(" failed") {
            return format(
                current_locale(),
                Text::LeftCounts,
                &[("converted", converted), ("failed", failed)],
            );
        }
    }
    source.to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    #[test]
    fn result_notes_translate_owned_sentences_and_preserve_external_text() {
        for note in dutchman_core::PLAIN_NOTES {
            assert_eq!(
                super::result_text_in(super::Locale::En, note.sentence),
                note.sentence
            );
            assert_ne!(
                super::result_text_in(super::Locale::De, note.sentence),
                note.sentence
            );
        }
        let external = "body: a message from SolidCraft";
        for source in ["part.step", "unknown result sentence", "{file}.sldprt"] {
            assert_eq!(result_text_in(Locale::De, source), source);
            assert_eq!(result_text_in(Locale::En, source), source);
        }
        assert_eq!(super::result_text_in(super::Locale::De, external), external);
        assert_eq!(
            super::result_text_in(super::Locale::De, "body: geometry not supported yet"),
            "body: Geometrie wird noch nicht unterstützt"
        );
        assert_eq!(
            super::result_text_in(
                super::Locale::De,
                "Paste the message. Dutchy replies with a private upload link (up to 300 MB)."
            ),
            format(Locale::De, Text::ResultDmLink, &[("limit", "300 MB")])
        );
    }

    #[test]
    fn loss_note_history_summary_and_help_intro_have_german_text() {
        assert_eq!(
            result_text_in(Locale::De, "history: Chamfer is not supported yet."),
            "history: Chamfer wird noch nicht unterstützt."
        );
        assert_eq!(
            result_text_in(Locale::De, "Degraded"),
            text(Locale::De, Text::ResultDegraded)
        );
        for source in [
            "history: Chamfer is not supported yet.",
            "Partial editable history, 2 of 3 features rebuilt; the rest is one imported body.",
            "Partial editable history, 43 of 235 features rebuilt, 76 kept and re-applied to the final body; the rest is one imported body.",
            "Partial editable history; the rest is one imported body.",
            "Partial editable history, 2 of 3 features rebuilt; one step is a frozen shape.",
            dutchman::present::SEND_CONVERTED_INTRO,
        ] {
            assert_eq!(result_text_in(Locale::En, source), source);
            assert_ne!(result_text_in(Locale::De, source), source, "{source}");
        }
        assert_eq!(
            result_text_in(
                Locale::De,
                "Partial editable history, 2 of 3 features rebuilt; the rest is one imported body."
            ),
            "Teilweise bearbeitbarer Verlauf: 2 von 3 Features neu aufgebaut; der Rest ist ein importierter Körper."
        );
        // Text from the converter that only resembles these shapes stays as supplied.
        for source in [
            "body: Thing is not supported yet. Try again.",
            "Partial editable history, x of y features rebuilt; the rest is one imported body.",
        ] {
            assert_eq!(result_text_in(Locale::De, source), source);
        }
    }

    #[test]
    fn status_words_format_lines_and_the_invitation_have_german_text() {
        use serde_json::json;
        for (word, german) in [
            ("Converted", "Konvertiert"),
            ("Partly converted", "Teilweise konvertiert"),
            ("Converted, no history", "Konvertiert, ohne Verlauf"),
            (
                "Converted, some tools left out",
                "Konvertiert, einige Werkzeuge ausgelassen",
            ),
            ("Failed", "Fehlgeschlagen"),
            ("Incomplete", "Unvollständig"),
            ("Not supported yet", "Noch nicht unterstützt"),
            ("Stopped", "Angehalten"),
            ("Waiting", "Wartet"),
            ("Converting", "Wird konvertiert"),
            ("Not started", "Nicht gestartet"),
            ("Skipped", "Übersprungen"),
        ] {
            assert_eq!(status_word_in(Locale::De, word), german);
            assert_eq!(status_word_in(Locale::En, word), word);
        }
        // Every reader status the core words has a German line, whatever its program and suffix.
        for format in dutchman_core::Format::ALL {
            let source = format.status();
            let german = format_line_in(Locale::De, &source);
            assert_ne!(german, source, "{source}");
            assert!(german.starts_with(&source[..source.find(": ").unwrap() + 2]));
            assert_ne!(format_words_in(Locale::De, format.words()), format.words());
            assert_eq!(format_line_in(Locale::En, &source), source);
        }
        assert_eq!(
            format_line_in(Locale::De, "Fusion .f3d: reads geometry"),
            "Fusion .f3d: liest Geometrie"
        );
        let failing = |program: &str| json!({"ok": false, "input": {"program": program, "format": "fusion_archive"}});
        let fusion = failing("Fusion");
        let onshape = failing("Onshape");
        let both = failing("Inventor");
        for reports in [
            vec![&fusion],
            vec![&onshape],
            vec![&fusion, &onshape],
            vec![&both, &fusion, &onshape],
        ] {
            let pitch = dutchman::json::fixtures_pitch(reports).unwrap();
            let german = pitch_text_in(Locale::De, &pitch);
            assert_ne!(german, pitch);
            assert!(!german.contains("Want to help") && !german.contains("exact same design"));
            // The links are kept, in the same number.
            for url in [dutchman::json::FIXTURES_URL, dutchman::json::DISCORD_URL] {
                assert_eq!(
                    german.matches(url).count(),
                    pitch.matches(url).count(),
                    "{url}"
                );
            }
            assert_eq!(pitch_text_in(Locale::En, &pitch), pitch);
        }
        assert_eq!(
            pitch_text_in(Locale::De, "Something else."),
            "Something else."
        );
        // A report that names no program asks about "CAD programs", in German too.
        let unnamed = json!({"ok": false, "input": {"format": "fusion_archive"}});
        let pitch = dutchman::json::fixtures_pitch([&unnamed]).unwrap();
        assert!(
            pitch.contains(text(Locale::En, Text::PitchAnyProgram)),
            "{pitch}"
        );
        let german = pitch_text_in(Locale::De, &pitch);
        assert!(
            german.contains("dass Dutchman CAD-Programme besser liest?"),
            "{german}"
        );
        assert!(!german.contains("CAD programs"), "{german}");
    }

    #[test]
    fn the_restored_imports_sentence_has_german_text() {
        use dutchman_core::{FeatureStatus, RestImported};
        let rows = |names: &[&'static str], reason: Option<&'static str>| {
            let mut rows: Vec<_> = names
                .iter()
                .map(|name| (FeatureStatus::Mapped, Some(*name), None))
                .collect();
            rows.push((FeatureStatus::Blocked, Some("Hole 1"), reason));
            rows
        };
        for (rows, german) in [
            (
                rows(&[], None),
                "Kein Feature ist bearbeitbar; ab Hole 1 ist das Teil ein importierter Körper.",
            ),
            (
                rows(&["Extrude 1"], None),
                "Feature 1 ist bearbeitbar; ab Hole 1 ist das Teil ein importierter Körper.",
            ),
            (
                rows(&["Extrude 1", "Fillet 1"], Some("Hole is not supported yet.")),
                "Features 1\u{2013}2 sind bearbeitbar; ab Hole 1 ist das Teil ein importierter Körper. Hole 1: Hole is not supported yet.",
            ),
        ] {
            let source = RestImported::find(rows).unwrap().sentence();
            assert_eq!(result_text_in(Locale::De, &source), german);
            assert_eq!(result_text_in(Locale::En, &source), source);
        }
        let assembly = RestImported::find([
            (FeatureStatus::Mapped, Some("Arm: Extrude 1"), None),
            (FeatureStatus::Blocked, Some("Arm: Hole 1"), None),
        ])
        .unwrap()
        .sentence();
        assert_eq!(
            result_text_in(Locale::De, &assembly),
            "Arm: Feature 1 ist bearbeitbar; ab Hole 1 ist das Teil ein importierter Körper."
        );
        // Not this sentence: left as written.
        let other =
            "Features x\u{2013}y are editable; from Hole 1 on, the part is one imported body.";
        assert_eq!(result_text_in(Locale::De, other), other);
    }

    #[test]
    fn the_header_subtitle_is_the_catalog_text() {
        assert_eq!(text(Locale::En, Text::HeaderSubtitle), crate::SUBTITLE);
    }

    #[test]
    fn result_row_actions_and_help_cards_have_german_text() {
        for source in [
            "Losses",
            "Details",
            "Developer details",
            "Dropped",
            "Degraded",
            "Info",
            "Save the full log…",
            "Report this file…",
            "Join our Discord",
            "Open invite",
            "Already in? Skip this step.",
            "DM Dutchy",
            "Copy and open DM",
            "Please add a STEP export",
            "Drag the file in (its folder is open).",
        ] {
            assert_eq!(result_text_in(Locale::En, source), source);
            assert_ne!(result_text_in(Locale::De, source), source, "{source}");
        }
        assert_eq!(
            result_text_in(Locale::De, "Paste the message. Dutchy replies with a private upload link for the tool library (24 hours)."),
            format(Locale::De, Text::ResultDmTools, &[("hours", "24")])
        );
    }

    #[test]
    fn check_wording_preserves_design_names_and_translates_details() {
        let source = "Checking Still checking (rebuilt history) in SolidCraft: 1 min (--no-verify skips this step)";
        let translated = super::check_text_in(super::Locale::De, source);
        assert!(translated.contains("Still checking (rekonstruierter Verlauf)"));
        assert_eq!(translated, "Prüfung von Still checking (rekonstruierter Verlauf) in SolidCraft: 1 min. Deaktivieren Sie „Feature-Verlauf in SolidCraft prüfen“, um diesen Schritt zu überspringen.");
        assert_eq!(super::check_text_in(super::Locale::En, source), "Checking Still checking (rebuilt history) in SolidCraft: 1 min. Turn off \"Check feature history in SolidCraft\" to skip this step.");
        let file = "Bracket.ipt needs 0.5 to 2 GB of memory; converting takes under a minute. The SolidCraft check runs afterward; its elapsed time appears while it runs.";
        let translated = super::check_text_in(super::Locale::De, file);
        assert_eq!(translated, "Bracket.ipt benötigt 0,5 bis 2 GB Arbeitsspeicher; die Konvertierung dauert unter einer Minute. Die SolidCraft-Prüfung läuft anschließend; ihre verstrichene Zeit wird währenddessen angezeigt.");
        assert_eq!(super::check_text_in(super::Locale::En, file), file);
        for name in [
            "Bracket.ipt",
            "Bracket.0.5.ipt",
            "0.5.ipt",
            "Bracket to 2.ipt",
        ] {
            let source = format!("{name} needs up to 1.8 GB of memory; converting takes under a minute. The SolidCraft check runs afterward; its elapsed time appears while it runs.");
            let translated = super::check_text_in(super::Locale::De, &source);
            assert!(translated.starts_with(&format!("{name} benötigt bis zu 1,8 GB")));
        }
        for (source, expected) in [
            ("1 to 3 min", "1 bis 3 min"),
            ("up to 1.8 GB", "bis zu 1,8 GB"),
            ("under 0.1 GB", "unter 0,1 GB"),
            ("under 3 min", "unter 3 min"),
            ("roughly 2 min", "ungefähr 2 min"),
        ] {
            assert_eq!(super::check_text_in(super::Locale::De, source), expected);
        }
        assert_eq!(
            super::check_text_in(
                super::Locale::De,
                "2 designs need about 0.9 GB of memory at peak."
            ),
            "2 Konstruktionen benötigen etwa 0,9 GB Arbeitsspeicher in der Spitze."
        );
        let noted = "part.sldprt needs about 0.4 GB of memory; converting takes under a minute. The SolidCraft check runs afterward; its elapsed time appears while it runs. The design history can need much more memory.";
        assert_eq!(super::check_text_in(super::Locale::En, noted), noted);
        assert_eq!(
            super::check_text_in(super::Locale::De, noted),
            "part.sldprt benötigt etwa 0,4 GB Arbeitsspeicher; die Konvertierung dauert unter einer Minute. Die SolidCraft-Prüfung läuft anschließend; ihre verstrichene Zeit wird währenddessen angezeigt. Der Feature-Verlauf kann deutlich mehr Arbeitsspeicher benötigen."
        );
        assert!(super::check_text_in(
            super::Locale::De,
            "100 MB, about 3 minutes, including the SolidCraft check"
        )
        .contains("etwa 3 Minuten"));
    }

    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn batch_file_label_shows_size_and_limit_in_both_languages() {
        for (locale, expected) in [
            (Locale::En, "File: 47 B (limit 25 MiB)"),
            (Locale::De, "Datei: 47 B (Limit 25 MiB)"),
        ] {
            assert_eq!(
                format(
                    locale,
                    Text::BatchAttachedSource,
                    &[("size", "47 B"), ("limit", "25 MiB")]
                ),
                expected
            );
        }
    }

    #[test]
    fn onshape_pacing_decimals_follow_the_language() {
        for (locale, seconds, interval) in
            [(Locale::En, "57.5", "2.5"), (Locale::De, "57,5", "2,5")]
        {
            assert_eq!(decimal(locale, 57.5, 1..=1), seconds);
            assert_eq!(decimal(locale, 2.5, 0..=3), interval);
            assert_eq!(parse_decimal(locale, interval), Some(2.5));
        }
        assert_eq!(decimal(Locale::De, 0.0, 1..=1), "0,0");
        assert_eq!(decimal(Locale::De, 600.0, 0..=3), "600");
        assert_eq!(parse_decimal(Locale::De, "2.5"), Some(2.5));
        assert_eq!(parse_decimal(Locale::De, "keine Zahl"), None);
    }

    #[test]
    fn batch_pacing_uses_whole_seconds_or_minutes() {
        for (seconds, en, de) in [
            (0.0, "0 seconds", "0 Sekunden"),
            (1.0, "1 second", "1 Sekunde"),
            (45.0, "45 seconds", "45 Sekunden"),
            (57.5, "58 seconds", "58 Sekunden"),
            (60.0, "1 minute", "1 Minute"),
            (61.0, "2 minutes", "2 Minuten"),
        ] {
            assert_eq!(pacing_time(Locale::En, seconds), en);
            assert_eq!(pacing_time(Locale::De, seconds), de);
        }
        for locale in [Locale::En, Locale::De] {
            let question = format(
                locale,
                Text::OnshapeBatchQuestion,
                &[
                    ("links", "3"),
                    ("calls", "24"),
                    ("time", &pacing_time(locale, 45.0)),
                ],
            );
            assert!(question.contains("3"));
            assert!(question.contains("24"));
            assert!(question.contains("45"));
            assert!(!question.contains('{'));
        }
    }

    // Keep this inventory in sync with buttons (including conditional labels) and
    // column headers. See CONTRIBUTING.md, "Desktop control text".
    #[test]
    fn button_and_column_header_strings_stay_within_length_budget() {
        const MAX_CHARS: usize = 43;
        let controls = [
            Text::BatchCancel,
            Text::BatchConfirm,
            Text::BatchOpen,
            Text::BatchSend,
            Text::DiagnoseCheckSmallFile,
            Text::DiagnoseClose,
            Text::DiagnoseMakeReport,
            Text::DiagnoseOpenFolder,
            Text::DiagnoseResume,
            Text::DoctorAddMatchingStep,
            Text::DoctorBack,
            Text::DoctorChooseFolder,
            Text::DoctorStart,
            Text::FusionWindowAppInstall,
            Text::FusionWindowAppOpen,
            Text::FusionWindowChooseOther,
            Text::FusionWindowClear,
            Text::FusionWindowContinue,
            Text::FusionWindowConvert,
            Text::FusionWindowExportMany,
            Text::FusionWindowExportOne,
            Text::FusionWindowListAgain,
            Text::FusionWindowSelectAllShown,
            Text::FusionWindowStop,
            Text::FusionWindowStopWaiting,
            Text::FusionWindowTryAgain,
            Text::OnshapeBatchCancel,
            Text::OnshapeBatchContinue,
            Text::OnshapeBearerFile,
            Text::OnshapeChangeKeys,
            Text::OnshapeClearBearerFile,
            Text::OnshapeDisconnect,
            Text::OnshapeLifeboatOpen,
            Text::OnshapeLifeboatStop,
            Text::OnshapeNoKeyButton,
            Text::OnshapeOpenLink,
            Text::OnshapeSave,
            Text::OnshapeSaveStep,
            Text::OnshapeTestConnection,
            Text::PrivacyHidePending,
            Text::PrivacyNoticeNo,
            Text::PrivacyNoticeSettings,
            Text::PrivacyNoticeYes,
            Text::PrivacyResetId,
            Text::PrivacyShowPending,
            Text::ReplaceWindowCancel,
            Text::ReplaceWindowContinue,
            Text::ReplaceWindowKeepAll,
            Text::ReplaceWindowKeepBoth,
            Text::ReplaceWindowReplace,
            Text::ReplaceWindowReplaceAll,
            Text::ReplaceWindowStart,
            Text::ReportConsentClose,
            Text::ReportConsentDiscordUpdates,
            Text::ReportConsentSendBundlePrivately,
            Text::ReportConsentSendFilePrivately,
            Text::ReportPanelCloudReport,
            Text::ReportPanelCopyReport,
            Text::RunLogCopy,
            Text::RunLogShow,
            Text::SendToAppClose,
            Text::SendToAppConvertAgain,
            Text::SendToAppFetchAgain,
            Text::SendToAppReport,
            Text::SendToAppUpToDateButton,
            Text::SendToAppUpdate,
            Text::SolidCraftChoose,
            Text::SolidCraftFind,
            Text::SolidCraftUpdate,
            Text::SyncOfferButton,
            Text::SyncWindowAddFolder,
            Text::SyncWindowBack,
            Text::SyncWindowChoose,
            Text::SyncWindowColumnAction,
            Text::SyncWindowColumnDesign,
            Text::SyncWindowColumnProgram,
            Text::SyncWindowColumnStatus,
            Text::SyncWindowFetchAgain,
            Text::SyncWindowPause,
            Text::SyncWindowResume,
            Text::SyncWindowStart,
            Text::SyncWindowUpdate,
            Text::SyncWindowUpdateAll,
            Text::SyncWindowWhy,
            Text::UpdatePackageInstallCloses,
            Text::UpdatePackageUpdateNow,
            Text::UpdatePackageWithHomebrew,
            Text::UpdatePackageWithScoop,
            Text::UpdateWindowCancel,
            Text::UpdateWindowCancelInstall,
            Text::UpdateWindowCloseAndInstall,
            Text::UpdateWindowCopyCommand,
            Text::UpdateWindowDownload,
            Text::UpdateWindowFinishFilesAndInstall,
            Text::UpdateWindowRemindLater,
            Text::UpdateWindowRestartDutchman,
            Text::UpdateWindowRestartNow,
            Text::UpdateWindowRetry,
            Text::UpdateWindowSkipVersion,
            Text::UpdateWindowTryAgain,
            Text::UpdateWindowUpdateAndRestart,
            Text::UpdatesCheck,
            Text::UpdatesRemind,
            Text::UpdatesRowSkip,
            Text::UpdatesRowUpdate,
            Text::UpdatesSkip,
            Text::UpdatesUpdate,
            Text::AddFiles,
            Text::SyncTrayAddFolder,
            Text::Change,
            Text::DoctorTitle,
            Text::OnshapeWindowTitle,
            Text::ContinueFetching,
            Text::ConvertAVariant,
            Text::SettingsDiscord,
            Text::SettingsDonate,
            Text::FindAFile,
            Text::Formats,
            Text::FusionToolLibraryToolsJson,
            Text::Layers,
            Text::ConversionOnshapeConnected,
            Text::OpenInSolidCraft,
            Text::ReConvertChanged,
            Text::Refresh,
            Text::Rename,
            Text::ReplaceTheOriginal,
            Text::SaveTheFullLog,
            Text::SearchAFolder,
            Text::SettingsTitle,
            Text::ShowInFolder,
            Text::SolidCraftVersion,
            Text::AddFiles,
            Text::SyncTrayAddFolder,
            Text::Change,
            Text::DoctorTitle,
            Text::OnshapeWindowTitle,
            Text::ContinueFetching,
            Text::ConvertAVariant,
            Text::SettingsDiscord,
            Text::SettingsDonate,
            Text::FindAFile,
            Text::Formats,
            Text::FusionToolLibraryToolsJson,
            Text::Layers,
            Text::ConversionOnshapeConnected,
            Text::OpenInSolidCraft,
            Text::ReConvertChanged,
            Text::Refresh,
            Text::Rename,
            Text::ReplaceTheOriginal,
            Text::SaveTheFullLog,
            Text::SearchAFolder,
            Text::SettingsTitle,
            Text::ShowInFolder,
            Text::SolidCraftVersion,
        ];
        // These controls still use English literals in both locales. Check their
        // source spellings too, so edits require updating this inventory.
        let sources = [
            include_str!("app.rs"),
            include_str!("update.rs"),
            include_str!("send_to_app.rs"),
        ];
        let english_controls = [
            "Add link",
            "Add matching STEP",
            "Ask your AI about this file",
            "Automatic",
            "Batch report",
            "Cancel",
            "Choose a 3D models folder…",
            "Choose…",
            "Close",
            "Convert",
            "Copy",
            "Diagnose this file",
            "Dismiss",
            "Export from Fusion…",
            "Fetch again",
            "Open diagnostics folder",
            "Open its log folder",
            "Report a problem…",
            "Report this design…",
            "Send to Dutchman",
            "Show bundle",
            "Stop",
            "×",
        ];
        for label in english_controls {
            let quoted = std::format!("{label:?}");
            assert!(
                sources.iter().any(|source| source.contains(&quoted)),
                "refresh the literal control inventory for {label:?}"
            );
            assert!(
                label.chars().count() <= MAX_CHARS,
                "English control exceeds {MAX_CHARS} characters: {label:?}"
            );
        }
        for label in [
            dutchman::present::REPORT_BUTTON,
            dutchman::present::SEND_JOIN_BUTTON,
            dutchman::present::SEND_DM_BUTTON,
            crate::report_panel::STOPPING_BUTTON,
        ] {
            assert!(
                label.chars().count() <= MAX_CHARS,
                "shared control exceeds {MAX_CHARS} characters: {label:?}"
            );
        }
        for locale in [Locale::En, Locale::De] {
            for control in controls {
                let label = text(locale, control);
                let length = label.chars().count();
                assert!(
                    length <= MAX_CHARS,
                    "{locale:?}: {} has {length} characters (limit {MAX_CHARS}): {label:?}; shorten the control text and review its rendered fit",
                    control.id()
                );
            }
        }
    }

    fn en() -> BTreeMap<String, String> {
        serde_json::from_str(EN).unwrap()
    }

    /// Each language other than English, with its translations and its pending file.
    fn translations() -> Vec<(Locale, &'static str, &'static str)> {
        vec![(Locale::De, DE, DE_PENDING)]
    }

    #[test]
    fn german_model_source_summary_has_a_subject_for_every_mix() {
        for (sources, expected) in [
            (
                serde_json::json!({"project":2,"embedded":1,"user":1}),
                "4 Bauteile haben 3D-Modelle: 2 aus Ihrem Projekt, 1 aus der Platinendatei, 1 aus Ihrem Modellordner.",
            ),
            (
                serde_json::json!({"kicad":2}),
                "2 Bauteile haben 3D-Modelle: 2 aus KiCads eigener Bibliothek.",
            ),
            (
                serde_json::json!({"kicad":2,"project":2,"file":1,"user":1}),
                "6 Bauteile haben 3D-Modelle: 2 aus KiCads eigener Bibliothek, 2 aus Ihrem Projekt, 1 aus der Platinendatei, 1 aus Ihrem Modellordner.",
            ),
            (
                serde_json::json!({"user":1}),
                "1 Bauteil hat ein 3D-Modell: 1 aus Ihrem Modellordner.",
            ),
        ] {
            let report = serde_json::json!({"board_model_sources":sources});
            assert_eq!(
                dutchman::present::board_model_text_with(&report, &|source| board_text_in(
                    Locale::De,
                    source
                ))
                .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn german_board_card_translates_messages_and_preserves_model_paths() {
        let report = serde_json::json!({
            "board_model_sources": {"standard": 2, "missing": 2},
            "board_missing_models": [{"designator":"U1", "footprint":"QFN", "link":"${KIPRJMOD}/3dmodels/chip.step", "fallback":"standard"}]
        });
        let card = dutchman::present::board_model_text_with(&report, &|source| {
            board_text_in(Locale::De, source)
        })
        .unwrap();
        assert!(card.starts_with("2 Bauteile verwenden Ersatzkörper"));
        assert!(card.contains("\n    U1 (QFN): Ersatzkörper; KiCad-Modell nicht gefunden unter ${KIPRJMOD}/3dmodels/chip.step"));
        assert!(card
            .contains("2 Bauteile wurden weggelassen, weil ihre 3D-Modelle nicht gefunden wurden"));
        let singular = serde_json::json!({"board_model_sources":{"missing":1}});
        assert_eq!(
            dutchman::present::board_model_text_with(&singular, &|source| board_text_in(
                Locale::De,
                source
            ))
            .unwrap(),
            "1 Bauteil wurde weggelassen, weil sein 3D-Modell nicht gefunden wurde"
        );
        assert!(!card.contains("stand-in"));
    }

    #[test]
    fn every_language_but_english_has_its_two_files() {
        let tested: BTreeSet<_> = translations()
            .iter()
            .map(|(locale, ..)| format!("{locale:?}"))
            .collect();
        let all: BTreeSet<_> = Locale::ALL
            .iter()
            .filter(|locale| **locale != Locale::En)
            .map(|locale| format!("{locale:?}"))
            .collect();
        assert_eq!(tested, all);
    }

    #[test]
    fn every_id_in_code_has_english_and_the_english_catalog_has_no_others() {
        let en = en();
        let code: BTreeSet<&str> = Text::ALL.iter().map(|text| text.id()).collect();
        assert_eq!(code.len(), Text::ALL.len(), "an id is used twice");
        let catalog: BTreeSet<&str> = en.keys().map(String::as_str).collect();
        assert_eq!(code, catalog);
        for value in en.values() {
            assert!(!value.trim().is_empty());
        }
    }

    #[test]
    fn every_text_key_has_a_current_german_translation() {
        let catalogs = catalogs();
        assert!(catalogs.de.pending.is_empty());
        for key in Text::ALL {
            let entry = catalogs.de.done.get(key.id()).unwrap();
            assert_eq!(entry.source, text(Locale::En, *key));
            assert!(!entry.text.trim().is_empty(), "{}", key.id());
            assert_eq!(text(Locale::De, *key), entry.text);
        }
    }

    #[test]
    fn each_language_translates_or_lists_as_pending_every_english_id() {
        let en = en();
        for (locale, done, pending) in translations() {
            let done: BTreeMap<String, Entry> = serde_json::from_str(done).unwrap();
            let pending: BTreeMap<String, String> = serde_json::from_str(pending).unwrap();
            for id in done.keys() {
                assert!(
                    !pending.contains_key(id),
                    "{locale:?}: {id} is both done and pending"
                );
            }
            let covered: BTreeSet<&String> = done.keys().chain(pending.keys()).collect();
            let english: BTreeSet<&String> = en.keys().collect();
            assert_eq!(
                covered, english,
                "{locale:?} does not cover the English ids"
            );
            for (id, entry) in &done {
                assert_eq!(
                    &entry.source, &en[id],
                    "{locale:?}: {id} was translated from older English; translate it again"
                );
                assert!(!entry.text.trim().is_empty(), "{locale:?}: {id} is empty");
            }
            for (id, english) in &pending {
                assert_eq!(
                    english, &en[id],
                    "{locale:?}: pending {id} is not the current English"
                );
            }
        }
    }

    #[test]
    fn the_built_in_catalogs_load() {
        let catalogs = catalogs();
        assert_eq!(catalogs.en.len(), Text::ALL.len());
        assert_eq!(
            catalogs.de.done.len() + catalogs.de.pending.len(),
            Text::ALL.len()
        );
    }

    #[test]
    fn english_is_the_english_catalog_word_for_word() {
        let en = en();
        for &id in Text::ALL {
            assert_eq!(text(Locale::En, id), en[id.id()]);
        }
        assert_eq!(text(Locale::En, Text::DiagnoseTitle), "Diagnose this file");
    }

    #[test]
    fn a_language_shows_english_for_every_pending_id() {
        let pending: BTreeMap<String, String> = serde_json::from_str(DE_PENDING).unwrap();
        for &id in Text::ALL {
            if pending.contains_key(id.id()) {
                assert_eq!(text(Locale::De, id), text(Locale::En, id));
            }
        }
    }

    /// The `{name}` placeholders in a catalog string.
    fn placeholders_in(template: &str) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        let mut rest = template;
        while let Some((_, after)) = rest.split_once('{') {
            let Some((name, tail)) = after.split_once('}') else {
                break;
            };
            names.insert(name);
            rest = tail;
        }
        names
    }

    #[test]
    fn english_has_exactly_the_placeholders_the_code_fills_in() {
        let en = en();
        for &id in Text::ALL {
            let declared: BTreeSet<&str> = id.placeholders().iter().copied().collect();
            assert_eq!(
                placeholders_in(&en[id.id()]),
                declared,
                "{} has other placeholders than the code fills in",
                id.id()
            );
        }
    }

    #[test]
    fn each_translation_keeps_the_placeholders_of_its_english() {
        for (locale, done, _) in translations() {
            let done: BTreeMap<String, Entry> = serde_json::from_str(done).unwrap();
            for (id, entry) in &done {
                assert_eq!(
                    placeholders_in(&entry.text),
                    placeholders_in(&entry.source),
                    "{locale:?}: {id} must keep every {{name}} of its English, unchanged"
                );
            }
        }
    }

    #[test]
    fn fill_replaces_named_placeholders_once_in_any_order() {
        let values = [("done", "3"), ("total", "{done}")];
        assert_eq!(
            fill("Checked {done} of {total}", &values),
            "Checked 3 of {done}"
        );
        assert_eq!(fill("{total} / {done}", &values), "{done} / 3");
        assert_eq!(fill("{other} and {", &values), "{other} and {");
        assert_eq!(fill("No placeholders", &values), "No placeholders");
        assert_eq!(fill("", &values), "");
    }

    #[test]
    fn english_placeholders_read_as_before() {
        assert_eq!(
            format(
                Locale::En,
                Text::DoctorPlacements,
                &[
                    ("placed", "67"),
                    ("placements", "88"),
                    ("placed_empty", "13"),
                    ("left_out", "8"),
                ],
            ),
            "67 of 88 placements placed; 13 placed empty; 8 left out"
        );
        assert_eq!(
            format(
                Locale::Pending,
                Text::DoctorDifferences,
                &[("volume", "1.25"), ("placement", "0.040")],
            ),
            "Volume difference 1.25%; position difference 0.040 mm"
        );
    }

    #[test]
    fn lookup_falls_back_to_english_for_pending_stale_and_missing_strings() {
        let english = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(id, text)| ((*id).to_owned(), (*text).to_owned()))
                .collect::<BTreeMap<_, _>>()
        };
        let entry = |source: &str, text: &str| Entry {
            source: source.to_owned(),
            text: text.to_owned(),
        };
        // Synthetic catalog entries: placeholder translations, not app text.
        let catalogs = Catalogs {
            en: english(&[
                ("a.done", "Save"),
                ("a.pending", "Open"),
                ("a.stale", "Close the window"),
                ("a.untranslated", "Help"),
            ]),
            de: Translation {
                done: [
                    ("a.done".to_owned(), entry("Save", "[Save]")),
                    ("a.stale".to_owned(), entry("Close", "[Close]")),
                    ("a.pending".to_owned(), entry("Open", "[Open]")),
                ]
                .into_iter()
                .collect(),
                pending: english(&[("a.pending", "Open")]),
            },
        };
        assert_eq!(lookup(&catalogs, Locale::De, "a.done"), "[Save]");
        assert_eq!(lookup(&catalogs, Locale::En, "a.done"), "Save");
        // Pending wins over a leftover translation.
        assert_eq!(lookup(&catalogs, Locale::De, "a.pending"), "Open");
        // The English changed after the translation was made.
        assert_eq!(lookup(&catalogs, Locale::De, "a.stale"), "Close the window");
        assert_eq!(lookup(&catalogs, Locale::De, "a.untranslated"), "Help");
        // No English at all shows the id, never an empty label.
        assert_eq!(lookup(&catalogs, Locale::De, "a.missing"), "a.missing");
        assert_eq!(lookup(&Catalogs::default(), Locale::En, "a.done"), "a.done");
    }
}
