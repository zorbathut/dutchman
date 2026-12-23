//! Local, consent-gated daily counters. No transport or source-file access.
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_BYTES: u64 = 256 * 1024;
pub fn release_build() -> bool {
    !cfg!(debug_assertions) && option_env!("DUTCHMAN_RELEASE_BUILD") == Some("1")
}
/// Points every per-user folder Dutchman keeps (configuration, caches, state, logs, modules) under
/// one folder, for tests and scripts that must not read or write the machine's own.
pub const USER_DIR_ENV: &str = "DUTCHMAN_USER_DIR";

/// `<DUTCHMAN_USER_DIR>/<kind>` when the switch is set to an absolute folder.
pub fn isolated_dir(kind: &str) -> Option<PathBuf> {
    isolated_in(std::env::var_os(USER_DIR_ENV), kind)
}

fn isolated_in(value: Option<std::ffi::OsString>, kind: &str) -> Option<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join(kind))
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = isolated_dir("config") {
        return Some(dir);
    }
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library").join("Application Support")
    } else {
        var("XDG_CONFIG_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| var("HOME").map(|home| home.join(".config")))?
    };
    Some(base.join("dutchman"))
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    #[default]
    Unset,
    Accepted,
    Off,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum EntryPoint {
    App,
    Cli,
    Sync,
    FusionExport,
    Onshape,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    FullHistory,
    Partial,
    GeometryOnly,
    Refused,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub format: String,
    pub entry_point: EntryPoint,
    pub outcome: Outcome,
    pub conversions: u64,
    pub loss_codes: BTreeMap<String, u64>,
    pub size_bytes: BTreeMap<String, u64>,
    pub elapsed_ms: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(deserialize_with = "schema_v1")]
    pub v: u8,
    pub install_id: String,
    pub day: String,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub modules: BTreeMap<String, String>,
    pub solidcraft_version: Option<String>,
    pub counts: Vec<Counts>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    v: u8,
    consent: Consent,
    install_id: Option<String>,
    days: BTreeMap<String, Report>,
    #[serde(default)]
    revisions: BTreeMap<String, u64>,
    #[serde(default)]
    snapshots: BTreeMap<String, u64>,
    /// Unix seconds of the last send attempt for each report day, shared by every process.
    #[serde(default)]
    last_attempt: BTreeMap<String, u64>,
    /// Send attempts for each report day.
    #[serde(default)]
    report_sends: BTreeMap<String, u32>,
    /// Requests made on each UTC day, whatever report day they carried.
    #[serde(default)]
    requests: BTreeMap<String, u32>,
}
/// At least this long between two send attempts for one day's report.
pub const SPACING_SECS: u64 = 6 * 3600;
/// Send attempts one report day gets in total.
pub const MAX_REPORT_SENDS: u32 = 4;
/// Requests one install makes in a UTC day, catch-up included; the server's cap is the same.
pub const MAX_DAILY_REQUESTS: u32 = 6;
/// The largest request body; the server's limit is the same.
pub const MAX_BODY: usize = 32 * 1024;
/// A send the shared file allowed. The body is the exact text Settings shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub day: String,
    pub body: String,
    /// The day is over, so a successful send clears it.
    pub final_send: bool,
}
/// The one text for a report: what Settings > Privacy shows and what a send posts.
pub fn report_json(report: &Report) -> String {
    serde_json::to_string_pretty(report).unwrap_or_default()
}
/// Which control has the final say over usage statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffReason {
    SourceBuild,
    DoNotTrack,
    NoTelemetry,
    Policy,
}
/// Injected controls keep tests independent of process environment and release flags.
pub struct TelemetryEnv {
    pub enabled_build: bool,
    pub config: PathBuf,
    pub policy: PathBuf,
    pub do_not_track: Option<String>,
    pub no_telemetry: Option<String>,
    /// UTC days since Unix epoch.
    pub today: u64,
}
pub struct Conversion<'a> {
    pub format: &'a str,
    pub entry_point: EntryPoint,
    pub outcome: Outcome,
    pub loss_codes: Vec<&'a str>,
    pub size: Option<u64>,
    pub elapsed: Option<u64>,
}
pub fn switch_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0" && v != "false")
}
pub fn policy_off(path: &Path) -> bool {
    match File::open(path) {
        Err(e) => e.kind() != io::ErrorKind::NotFound,
        Ok(file) => {
            if file.metadata().map_or(true, |m| m.len() > MAX_BYTES) {
                return true;
            }
            let value: Option<serde_json::Value> =
                serde_json::from_reader(file.take(MAX_BYTES + 1)).ok();
            match value {
                Some(serde_json::Value::Object(map)) => match map.get("UsageStatistics") {
                    None => false,
                    Some(v) => v.as_u64() != Some(1),
                },
                _ => true,
            }
        }
    }
}
pub fn policy_path() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Dutchman/policy.json")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/Dutchman/policy.json")
    } else {
        PathBuf::from("/etc/dutchman/policy.json")
    }
}
pub fn size_bucket(n: u64) -> &'static str {
    bucket(
        n,
        &[
            (1 << 20, "0-1MiB"),
            (10 << 20, "1MiB-10MiB"),
            (100 << 20, "10MiB-100MiB"),
            (1 << 30, "100MiB-1GiB"),
        ],
        "1GiB+",
    )
}
pub fn time_bucket(n: u64) -> &'static str {
    bucket(
        n,
        &[
            (100, "0-100ms"),
            (1000, "100ms-1s"),
            (10000, "1s-10s"),
            (60000, "10s-1m"),
            (600000, "1m-10m"),
        ],
        "10m+",
    )
}
fn bucket(n: u64, edges: &[(u64, &'static str)], last: &'static str) -> &'static str {
    edges
        .iter()
        .find(|(edge, _)| n < *edge)
        .map_or(last, |(_, label)| *label)
}
/// Stable codes only; this catalog is deliberately literal, never a prefix match.
pub fn allowed_code(code: &str) -> bool {
    LOSS_CODES.contains(&code)
}
// Catalog of literal stable codes in the report documentation and producers.
pub const LOSS_CODES: &[&str] = &[
    "project/step-fallback",
    "dutchman/appearance.",
    "dutchman/appearance.face-pick-missed",
    "dutchman/appearance.other",
    "dutchman/appearance.redundant-face",
    "dutchman/appearance.target-absent",
    "dutchman/appearance.unwritable-body",
    "dutchman/appearance.wire",
    "dutchman/assembly.bodies-without-occurrences",
    "dutchman/configuration.inactive-bodies-left-out",
    "f3d/assembly.components-external",
    "f3d/assembly.local-occurrence-envelope-native",
    "f3d/assembly.local-occurrence-path-pose-unresolved",
    "f3d/assembly.stored-frame-occurrence",
    "f3d/configuration.active-row-unbound",
    "f3d/configuration.member-unassigned",
    "f3d/container.missing-geometry-stream",
    "f3d/design.intent-undecoded",
    "f3d/design.mesh-only-untransferred",
    "f3d/dimension.companion-untyped",
    "f3d/feature.definition-incomplete",
    "f3d/feature.extrude-profile-sketch-absent",
    "f3d/feature.profile-selection-native",
    "f3d/feature.scope-payload-uninterpreted",
    "f3d/feature.timeline-undecoded",
    "f3d/geometry.brep-blob-undecoded",
    "f3d/geometry.not-transferred",
    "f3d/geometry.nurbs-surface-carrier",
    "f3d/history.record-framing-failed",
    "f3d/material.not-transferred",
    "f3d/parameter.expression-unbound",
    "f3d/parameter.record-unparsed",
    "f3d/sketch.curve-unprojected",
    "f3d/sketch.name-composed-from-feature-ordinal",
    "f3d/source.archive-entry-unreadable",
    "f3d/source.manifest-metadata-unresolved",
    "f3d/source.unindexed-records-retained",
    "f3d/xref.placement-identity-assumed",
    "f3d/xref.placement-undecoded",
    "geometry/import-failed",
    "geometry/sheet-edges-split",
    "inventor/rse.segment-pair-untyped",
    "inventor/source.kernel-history-unclosed",
    "onshape/auth",
    "onshape/design.operation-native",
    "onshape/extrude.thin-not-supported",
    "onshape/history.not-supported",
    "onshape/history.part-not-matched",
    "onshape/history.variable-evaluated",
    "onshape/member.not-supported",
    "onshape/privacy",
    "onshape/sketch.constraint-not-supported",
    "onshape/sketch.solution-unread",
    "step/attribute.source-record-not-written",
    "step/decode.opaque-record-preserved",
    "step/export.no-exportable-solids",
    "step/geometry.procedural-definition-not-written",
    "step/native.source-record-omitted",
    "step/topology.face-no-writable-bounds",
    "step/topology.metadata-not-represented",
    "step/topology.region-solid-reduced-to-sheet",
];

fn uuid() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    if let Some(b) = bytes.get_mut(6) {
        *b = (*b & 15) | 64;
    }
    if let Some(b) = bytes.get_mut(8) {
        *b = (*b & 63) | 128;
    }
    let mut s = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        use std::fmt::Write;
        write!(s, "{b:02x}").map_err(io::Error::other)?;
    }
    Ok(s)
}
/// Gregorian UTC date, bounded to the supported release era.
pub fn day_string(day: u64) -> String {
    let z = day.min(2932896) as i64 + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    format!("{:04}-{m:02}-{d:02}", y + i64::from(m <= 2))
}
impl TelemetryEnv {
    /// Production configuration. A runtime variable cannot enable source builds.
    pub fn current() -> Option<Self> {
        if !release_build() {
            return None;
        }
        Some(Self {
            enabled_build: true,
            config: config_dir()?,
            policy: policy_path(),
            do_not_track: std::env::var_os("DO_NOT_TRACK")
                .map(|v| v.to_string_lossy().into_owned()),
            no_telemetry: std::env::var_os("DUTCHMAN_NO_TELEMETRY")
                .map(|v| v.to_string_lossy().into_owned()),
            today: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_secs() / 86400),
        })
    }

    fn enabled(&self) -> bool {
        self.enabled_build && (release_build() || cfg!(any(test, feature = "test-support")))
    }
    /// What turns usage statistics off, if anything. Consent cannot override it.
    pub fn off_reason(&self) -> Option<OffReason> {
        if !self.enabled() {
            Some(OffReason::SourceBuild)
        } else if switch_off(self.do_not_track.as_deref()) {
            Some(OffReason::DoNotTrack)
        } else if switch_off(self.no_telemetry.as_deref()) {
            Some(OffReason::NoTelemetry)
        } else if policy_off(&self.policy) {
            Some(OffReason::Policy)
        } else {
            None
        }
    }
    pub fn off_explanation(&self) -> Option<&'static str> {
        self.off_reason().map(|reason| match reason {
            OffReason::SourceBuild => "Usage statistics are disabled in source builds.",
            OffReason::DoNotTrack => "DO_NOT_TRACK disables usage statistics.",
            OffReason::NoTelemetry => "DUTCHMAN_NO_TELEMETRY disables usage statistics.",
            OffReason::Policy => "Organization policy disables usage statistics or could not be read. Ask your administrator to review policy.json.",
        })
    }
    fn off(&self) -> bool {
        switch_off(self.do_not_track.as_deref())
            || switch_off(self.no_telemetry.as_deref())
            || policy_off(&self.policy)
    }
    fn transact<T>(
        &self,
        create: bool,
        action: impl FnOnce(&mut State) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        self.update(create, false, action)
    }
    fn update<T>(
        &self,
        create: bool,
        recover: bool,
        action: impl FnOnce(&mut State) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        if !self.enabled() {
            return Ok(None);
        }
        let path = self.config.join("telemetry.json");
        if !create && !path.exists() {
            return Ok(None);
        }
        fs::create_dir_all(&self.config)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(self.config.join("telemetry.lock"))?;
        lock.lock_exclusive()?;
        let loaded = (|| -> io::Result<State> {
            let state = match File::open(&path) {
                Ok(f) if f.metadata()?.len() <= MAX_BYTES => {
                    let state: State =
                        serde_json::from_reader(f.take(MAX_BYTES + 1)).map_err(io::Error::other)?;
                    if state.v != 1 || !valid_state(&state) {
                        return Err(io::Error::other(
                            "This usage statistics state uses a schema not supported yet.",
                        ));
                    }
                    state
                }
                Ok(_) => {
                    return Err(io::Error::other(
                        "Telemetry state exceeds its size limit; reset usage statistics.",
                    ))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
                Err(e) => return Err(e),
            };
            Ok(state)
        })();
        let mut state = match loaded {
            Ok(state) => state,
            Err(_) if self.off() || recover => State::default(),
            Err(error) => return Err(error),
        };
        let initial = serde_json::to_vec(&state).map_err(io::Error::other)?;
        let oldest = day_string(self.today.saturating_sub(7));
        let today = day_string(self.today);
        state.days.retain(|day, _| day > &oldest && day <= &today);
        if self.off() {
            state.days.clear();
            state.revisions.clear();
            state.snapshots.clear();
            state.last_attempt.clear();
            state.report_sends.clear();
        }
        let oldest_send = day_string(self.today.saturating_sub(8));
        state.requests.retain(|day, _| day > &oldest_send);
        let result = action(&mut state)?;
        state
            .revisions
            .retain(|day, _| state.days.contains_key(day));
        state
            .snapshots
            .retain(|day, _| state.days.contains_key(day));
        state
            .last_attempt
            .retain(|day, _| state.days.contains_key(day));
        state
            .report_sends
            .retain(|day, _| state.days.contains_key(day));
        state.v = 1;
        let bytes = loop {
            let bytes = serde_json::to_vec(&state).map_err(io::Error::other)?;
            if bytes.len() as u64 <= MAX_BYTES {
                break bytes;
            }
            if state.days.pop_first().is_none() {
                return Err(io::Error::other(
                    "Telemetry settings exceed their size limit.",
                ));
            }
        };
        if initial == bytes {
            return Ok(Some(result));
        }
        let mut temp = tempfile::NamedTempFile::new_in(&self.config)?;
        private_file(temp.path())?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| e.error)?;
        Ok(Some(result))
    }
    /// Shared state for the future privacy UI. Off controls never grant consent.
    pub fn consent(&self) -> io::Result<Consent> {
        if !self.enabled() {
            return Ok(Consent::Off);
        }
        if self.off() {
            self.transact(false, |_| Ok(()))?;
            return Ok(Consent::Off);
        }
        Ok(self
            .transact(false, |s| Ok(s.consent))?
            .unwrap_or(Consent::Unset))
    }
    pub fn install_id(&self) -> io::Result<Option<String>> {
        Ok(self
            .transact(false, |s| Ok(s.install_id.clone()))?
            .flatten())
    }
    pub fn set_consent(&self, consent: Consent) -> io::Result<()> {
        self.update(consent != Consent::Unset, true, |s| {
            s.consent = consent;
            if consent != Consent::Accepted || self.off() {
                s.days.clear();
                s.revisions.clear();
                s.snapshots.clear();
                s.last_attempt.clear();
                s.report_sends.clear();
            }
            if consent == Consent::Accepted && !self.off() && s.install_id.is_none() {
                s.install_id = Some(uuid()?);
            }
            Ok(())
        })?;
        Ok(())
    }
    pub fn reset(&self) -> io::Result<()> {
        self.update(false, true, |s| {
            s.days.clear();
            s.revisions.clear();
            s.snapshots.clear();
            s.last_attempt.clear();
            s.report_sends.clear();
            s.install_id = if s.consent == Consent::Accepted && !self.off() {
                Some(uuid()?)
            } else {
                None
            };
            Ok(())
        })?;
        Ok(())
    }
    pub fn record(&self, event: Conversion<'_>) -> io::Result<()> {
        self.record_with_versions(event, &BTreeMap::new(), None)
    }
    pub fn record_with_versions(
        &self,
        event: Conversion<'_>,
        modules: &BTreeMap<String, String>,
        solidcraft_version: Option<&str>,
    ) -> io::Result<()> {
        self.transact(false, |s| {
            if self.off() || s.consent != Consent::Accepted {
                return Ok(());
            }
            if s.install_id.is_none() {
                s.install_id = Some(uuid()?);
            }
            let Some(id) = s.install_id.clone() else {
                return Ok(());
            };
            let day = day_string(self.today);
            let report = s.days.entry(day.clone()).or_insert_with(|| Report {
                v: 1,
                install_id: id,
                day,
                version: env!("CARGO_PKG_VERSION").into(),
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                modules: BTreeMap::new(),
                solidcraft_version: None,
                counts: Vec::new(),
            });
            report.modules = modules
                .iter()
                .filter(|(id, version)| id.as_str() == "electronics" && release_string(version))
                .map(|(id, version)| (id.clone(), version.clone()))
                .collect();
            report.solidcraft_version = solidcraft_version
                .filter(|v| release_string(v))
                .map(str::to_owned);
            let format = normalize_format(event.format);
            let entry = if format == "onshape" {
                EntryPoint::Onshape
            } else {
                event.entry_point
            };
            let pos = report.counts.iter().position(|r| {
                r.format == format && r.entry_point == entry && r.outcome == event.outcome
            });
            if pos.is_none() && report.counts.len() >= 256 {
                return Ok(());
            }
            let index = match pos {
                Some(i) => i,
                None => {
                    report.counts.push(Counts {
                        format: format.into(),
                        entry_point: entry,
                        outcome: event.outcome,
                        conversions: 0,
                        loss_codes: BTreeMap::new(),
                        size_bytes: BTreeMap::new(),
                        elapsed_ms: BTreeMap::new(),
                    });
                    report.counts.len().saturating_sub(1)
                }
            };
            let Some(row) = report.counts.get_mut(index) else {
                return Ok(());
            };
            if row.conversions >= 1_000_000 {
                return Ok(());
            }
            let revision = s.revisions.entry(day_string(self.today)).or_default();
            *revision = revision.saturating_add(1);
            row.conversions += 1;
            for code in event
                .loss_codes
                .into_iter()
                .filter(|c| allowed_code(c))
                .collect::<BTreeSet<_>>()
            {
                increment(&mut row.loss_codes, code);
            }
            if let Some(n) = event.size {
                increment(&mut row.size_bytes, size_bucket(n));
            }
            if let Some(n) = event.elapsed {
                increment(&mut row.elapsed_ms, time_bucket(n));
            }
            Ok(())
        })?;
        Ok(())
    }
    /// The days with counts waiting, oldest first. Changes nothing.
    pub fn pending_days(&self) -> io::Result<Vec<String>> {
        Ok(self
            .transact(false, |s| {
                Ok(if self.off() || s.consent != Consent::Accepted {
                    Vec::new()
                } else {
                    s.days
                        .iter()
                        .filter(|(_, r)| !r.counts.is_empty())
                        .map(|(day, _)| day.clone())
                        .collect()
                })
            })?
            .unwrap_or_default())
    }
    /// The report as it would be sent now, for display. Unlike a send, it marks nothing.
    pub fn peek_report(&self, day: &str) -> io::Result<Option<Report>> {
        Ok(self
            .transact(false, |s| {
                Ok(if self.off() || s.consent != Consent::Accepted {
                    None
                } else {
                    s.days.get(day).cloned()
                })
            })?
            .flatten())
    }
    /// Allows one send of `day`'s report at `now` (Unix seconds) and records the attempt, all
    /// under the file lock, so two processes never send the same day together and a crash or
    /// restart cannot repeat it. Returns `None` while off, unconsented, empty, too soon after
    /// the last attempt, or over the day's request budget.
    pub fn reserve_send(&self, day: &str, now: u64) -> io::Result<Option<Reservation>> {
        let send_day = day_string(now / 86400);
        let today = day_string(self.today);
        Ok(self
            .transact(false, |s| {
                if self.off() || s.consent != Consent::Accepted {
                    return Ok(None);
                }
                let Some(report) = s.days.get(day).filter(|r| !r.counts.is_empty()) else {
                    return Ok(None);
                };
                let body = report_json(report);
                if body.is_empty() || body.len() > MAX_BODY {
                    return Ok(None);
                }
                // A clock set back must not block sending for days.
                if s.last_attempt.get(day).is_some_and(|last| {
                    now < last.saturating_add(SPACING_SECS)
                        && *last <= now.saturating_add(SPACING_SECS)
                }) {
                    return Ok(None);
                }
                if s.requests.get(&send_day).copied().unwrap_or(0) >= MAX_DAILY_REQUESTS
                    || s.report_sends.get(day).copied().unwrap_or(0)
                        >= MAX_REPORT_SENDS + u32::from(day < today.as_str())
                {
                    return Ok(None);
                }
                s.last_attempt.insert(day.into(), now);
                let sends = s.report_sends.entry(day.into()).or_default();
                *sends = sends.saturating_add(1);
                let requests = s.requests.entry(send_day).or_default();
                *requests = requests.saturating_add(1);
                if let Some(revision) = s.revisions.get(day) {
                    s.snapshots.insert(day.into(), *revision);
                }
                Ok(Some(Reservation {
                    day: day.into(),
                    body,
                    final_send: day < today.as_str(),
                }))
            })?
            .flatten())
    }
    pub fn pending_report(&self, day: &str) -> io::Result<Option<Report>> {
        Ok(self
            .transact(false, |s| {
                Ok(if self.off() || s.consent != Consent::Accepted {
                    None
                } else {
                    if let Some(revision) = s.revisions.get(day) {
                        s.snapshots.entry(day.into()).or_insert(*revision);
                    }
                    s.days.get(day).cloned()
                })
            })?
            .flatten())
    }
    pub fn mark_sent(&self, day: &str, final_send: bool) -> io::Result<()> {
        self.transact(false, |s| {
            let snapshot = s.snapshots.remove(day);
            if final_send
                && day < day_string(self.today).as_str()
                && snapshot.is_some_and(|r| Some(&r) == s.revisions.get(day))
            {
                s.days.remove(day);
            }
            Ok(())
        })?;
        Ok(())
    }
}
fn increment(map: &mut BTreeMap<String, u64>, key: &str) {
    let n = map.entry(key.into()).or_default();
    *n = n.saturating_add(1).min(1_000_000);
}
fn normalize_format(format: &str) -> &str {
    if format == "onshape_bundle" {
        return "onshape";
    }
    if FORMATS.contains(&format) {
        format
    } else {
        "unknown"
    }
}
pub const FORMATS: &[&str] = &[
    "acis",
    "alibre_assembly",
    "alibre_part",
    "catia_part",
    "creo_part",
    "creo_view",
    "dwg_drawing",
    "dxf_drawing",
    "edrawings_assembly",
    "edrawings_part",
    "freecad_document",
    "fusion_archive",
    "fusion_drawing",
    "fusion_multi_document",
    "iges",
    "inventor_assembly",
    "inventor_drawing",
    "inventor_part",
    "module_board",
    "nx_part",
    "onshape",
    "onshape_bundle",
    "openscad",
    "rhino",
    "solid_edge_assembly",
    "solid_edge_drawing",
    "solid_edge_part",
    "solid_edge_sheet_metal",
    "solidworks_assembly",
    "solidworks_drawing",
    "solidworks_part",
    "step",
    "unclassified_part",
    "unknown",
];

/// Classifies the final structured conversion report; never reads message text.
pub fn outcome(report: &serde_json::Value) -> Outcome {
    if report.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        if ["/error/code", "/error/kind"].iter().any(|path| {
            matches!(
                report.pointer(path).and_then(serde_json::Value::as_str),
                Some(
                    "memory_budget"
                        | "memory_limit"
                        | "policy_refused"
                        | "admission_refused"
                        | "too_large"
                        | "not_a_file"
                        | "unknown_format"
                        | "not_supported_yet"
                        | "output_exists"
                        | "wrong_output_extension"
                )
            )
        }) {
            return Outcome::Refused;
        }
        if report.get("output").is_some() && report.get("error").is_none() {
            return Outcome::Partial;
        }
        return Outcome::Failed;
    }
    if ["unplaced", "placed_empty"].iter().any(|key| {
        report
            .get("completeness")
            .and_then(|c| c.get(key))
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|n| n > 0)
    }) || report
        .pointer("/completeness/left_out")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|a| !a.is_empty())
        || report
            .pointer("/history/mapped")
            .and_then(serde_json::Value::as_u64)
            .zip(
                report
                    .pointer("/history/total")
                    .and_then(serde_json::Value::as_u64),
            )
            .is_some_and(|(mapped, total)| mapped > 0 && mapped < total)
    {
        return Outcome::Partial;
    }
    if report
        .pointer("/verification/status")
        .and_then(serde_json::Value::as_str)
        == Some("partial")
        || report.get("mode").and_then(serde_json::Value::as_str) == Some("partial_history")
    {
        return Outcome::Partial;
    }
    if report
        .pointer("/verification/status")
        .and_then(serde_json::Value::as_str)
        == Some("flattened")
    {
        return Outcome::GeometryOnly;
    }
    if report.get("mode").and_then(serde_json::Value::as_str) == Some("history") {
        Outcome::FullHistory
    } else {
        Outcome::GeometryOnly
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    #[test]
    fn the_user_dir_switch_takes_only_an_absolute_folder() {
        let root = std::env::temp_dir();
        assert_eq!(
            isolated_in(Some(root.clone().into_os_string()), "config"),
            Some(root.join("config"))
        );
        assert_eq!(isolated_in(Some("relative".into()), "config"), None);
        assert_eq!(isolated_in(None, "config"), None);
    }
    fn env(dir: &Path) -> TelemetryEnv {
        TelemetryEnv {
            enabled_build: true,
            config: dir.join("config"),
            policy: dir.join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        }
    }
    fn event() -> Conversion<'static> {
        Conversion {
            format: "onshape",
            entry_point: EntryPoint::App,
            outcome: Outcome::Partial,
            loss_codes: vec![
                "dutchman/appearance.other",
                "dutchman/appearance.other",
                "private-name",
            ],
            size: Some(1 << 20),
            elapsed: Some(1000),
        }
    }
    #[test]
    fn consent_release_reset_and_off() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = env(dir.path());
        e.record(event()).unwrap();
        assert!(!e.config.exists());
        e.enabled_build = false;
        e.set_consent(Consent::Accepted).unwrap();
        assert!(!e.config.exists());
        e.enabled_build = true;
        e.set_consent(Consent::Accepted).unwrap();
        e.record(event()).unwrap();
        let day = day_string(e.today);
        let r = e.pending_report(&day).unwrap().unwrap();
        assert_eq!(r.counts[0].entry_point, EntryPoint::Onshape);
        assert_eq!(r.counts[0].loss_codes.len(), 1);
        assert_eq!(r.counts[0].loss_codes["dutchman/appearance.other"], 1);
        e.reset().unwrap();
        assert!(e.pending_report(&day).unwrap().is_none());
        e.record(event()).unwrap();
        assert_ne!(
            r.install_id,
            e.pending_report(&day).unwrap().unwrap().install_id
        );
        e.no_telemetry = Some("yes".into());
        assert!(e.pending_report(&day).unwrap().is_none());
        e.no_telemetry = None;
        assert!(e.pending_report(&day).unwrap().is_none());
        e.set_consent(Consent::Off).unwrap();
        e.record(event()).unwrap();
        assert!(e.pending_report(&day).unwrap().is_none());
    }
    #[test]
    fn switches_and_policy() {
        for value in [None, Some(""), Some("0"), Some("false")] {
            assert!(!switch_off(value));
        }
        for value in ["1", "true", "FALSE", " ", "no"] {
            assert!(switch_off(Some(value)));
        }
        let dir = tempfile::tempdir().unwrap();
        let mut e = env(dir.path());
        assert!(!policy_off(&e.policy));
        for (text, off) in [
            (r#"{"UsageStatistics":0}"#, true),
            (r#"{"UsageStatistics":1}"#, false),
            ("{}", false),
            ("{", true),
            ("[]", true),
            (r#"{"UsageStatistics":"1"}"#, true),
        ] {
            fs::write(&e.policy, text).unwrap();
            assert_eq!(policy_off(&e.policy), off);
        }
        fs::write(
            &e.policy,
            format!(
                "{{\"UsageStatistics\":1}}{}!",
                " ".repeat(MAX_BYTES as usize)
            ),
        )
        .unwrap();
        assert!(policy_off(&e.policy));
        fs::remove_file(&e.policy).unwrap();
        for switch in 0..2 {
            e.set_consent(Consent::Accepted).unwrap();
            e.record(event()).unwrap();
            if switch == 0 {
                e.do_not_track = Some("1".into());
            } else {
                e.no_telemetry = Some("1".into());
            }
            assert!(e.pending_report(&day_string(e.today)).unwrap().is_none());
            e.do_not_track = None;
            e.no_telemetry = None;
        }
    }
    #[test]
    fn edges() {
        for (edge, before, after) in [
            (1 << 20, "0-1MiB", "1MiB-10MiB"),
            (10 << 20, "1MiB-10MiB", "10MiB-100MiB"),
            (100 << 20, "10MiB-100MiB", "100MiB-1GiB"),
            (1 << 30, "100MiB-1GiB", "1GiB+"),
        ] {
            assert_eq!(size_bucket(edge - 1), before);
            assert_eq!(size_bucket(edge), after);
        }
        for (edge, before, after) in [
            (100, "0-100ms", "100ms-1s"),
            (1000, "100ms-1s", "1s-10s"),
            (10000, "1s-10s", "10s-1m"),
            (60000, "10s-1m", "1m-10m"),
            (600000, "1m-10m", "10m+"),
        ] {
            assert_eq!(time_bucket(edge - 1), before);
            assert_eq!(time_bucket(edge), after);
        }
        assert_eq!(size_bucket(0), "0-1MiB");
        assert_eq!(time_bucket(0), "0-100ms");
        assert_eq!(day_string(0), "1970-01-01");
        assert_eq!(day_string(20000), "2024-10-04");
    }
    #[test]
    fn expiry_and_final_send() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = env(dir.path());
        e.set_consent(Consent::Accepted).unwrap();
        e.record(event()).unwrap();
        let day = day_string(e.today);
        e.mark_sent(&day, true).unwrap();
        assert!(e.pending_report(&day).unwrap().is_some());
        e.today += 6;
        assert!(e.pending_report(&day).unwrap().is_some());
        e.mark_sent(&day, false).unwrap();
        assert!(e.pending_report(&day).unwrap().is_some());
        e.mark_sent(&day, true).unwrap();
        assert!(e.pending_report(&day).unwrap().is_none());
        e.record(event()).unwrap();
        let day = day_string(e.today);
        e.today += 7;
        assert!(e.pending_report(&day).unwrap().is_none());
    }
    #[test]
    fn threads_do_not_lose_increments() {
        let dir = tempfile::tempdir().unwrap();
        env(dir.path()).set_consent(Consent::Accepted).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let path = dir.path();
                scope.spawn(move || {
                    let e = env(path);
                    for _ in 0..20 {
                        e.record(event()).unwrap();
                    }
                });
            }
        });
        assert_eq!(
            env(dir.path())
                .pending_report(&day_string(20000))
                .unwrap()
                .unwrap()
                .counts[0]
                .conversions,
            160
        );
    }
    #[test]
    fn classification_and_exact_shape() {
        use serde_json::json;
        for (r, want) in [
            (json!({"ok":false,"mode":"history"}), Outcome::Failed),
            (
                json!({"ok":false,"error":{"code":"policy_refused"}}),
                Outcome::Refused,
            ),
            (json!({"ok":true,"mode":"history"}), Outcome::FullHistory),
            (
                json!({"ok":true,"mode":"partial_history"}),
                Outcome::Partial,
            ),
            (json!({"ok":true,"mode":"import"}), Outcome::GeometryOnly),
            (
                json!({"ok":true,"mode":"history","verification":{"status":"partial"}}),
                Outcome::Partial,
            ),
        ] {
            assert_eq!(outcome(&r), want);
        }
        let r = Report {
            v: 1,
            install_id: "1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed".into(),
            day: "2026-11-20".into(),
            version: "0.4.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            modules: BTreeMap::from([("electronics".into(), "0.1.0".into())]),
            solidcraft_version: Some("0.52.0".into()),
            counts: vec![Counts {
                format: "onshape".into(),
                entry_point: EntryPoint::Onshape,
                outcome: Outcome::Partial,
                conversions: 2,
                loss_codes: BTreeMap::from([("dutchman/appearance.other".into(), 2)]),
                size_bytes: BTreeMap::from([("1MiB-10MiB".into(), 2)]),
                elapsed_ms: BTreeMap::from([("1s-10s".into(), 2)]),
            }],
        };
        let golden = r#"{"v":1,"install_id":"1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed","day":"2026-11-20","version":"0.4.0","os":"linux","arch":"x86_64","modules":{"electronics":"0.1.0"},"solidcraft_version":"0.52.0","counts":[{"format":"onshape","entry_point":"onshape","outcome":"partial","conversions":2,"loss_codes":{"dutchman/appearance.other":2},"size_bytes":{"1MiB-10MiB":2},"elapsed_ms":{"1s-10s":2}}]}"#;
        assert_eq!(serde_json::to_string(&r).unwrap(), golden);
        assert!(serde_json::from_str::<Report>(&golden.replace("\"v\":1", "\"v\":2")).is_err());
        assert!(
            serde_json::from_str::<Report>(&golden.replace("\"v\":1", "\"extra\":0,\"v\":1"))
                .is_err()
        );
    }
    #[test]
    fn reservations_space_attempts_cap_requests_and_share_the_body() {
        let dir = tempfile::tempdir().unwrap();
        let e = env(dir.path());
        let day = day_string(e.today);
        let noon = e.today * 86400 + 43200;
        assert!(e.reserve_send(&day, noon).unwrap().is_none());
        e.set_consent(Consent::Accepted).unwrap();
        assert!(
            e.reserve_send(&day, noon).unwrap().is_none(),
            "nothing counted yet"
        );
        e.record(event()).unwrap();
        let shown = report_json(&e.peek_report(&day).unwrap().unwrap());
        let first = e.reserve_send(&day, noon).unwrap().unwrap();
        assert_eq!(first.body, shown);
        assert!(!first.final_send);
        assert!(e
            .reserve_send(&day, noon + SPACING_SECS - 1)
            .unwrap()
            .is_none());
        assert!(e.reserve_send(&day, noon + SPACING_SECS).unwrap().is_some());
        assert!(e
            .reserve_send(&day, noon + 2 * SPACING_SECS)
            .unwrap()
            .is_some());
        // A fourth attempt is the last one for a day that is not over.
        assert!(e
            .reserve_send(&day, noon + 3 * SPACING_SECS)
            .unwrap()
            .is_some());
        assert!(e
            .reserve_send(&day, noon + 4 * SPACING_SECS)
            .unwrap()
            .is_none());
    }
    #[test]
    fn the_daily_request_budget_covers_catch_up_and_a_clock_set_back_does_not_block() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = env(dir.path());
        e.set_consent(Consent::Accepted).unwrap();
        for back in (1..=3u64).rev() {
            e.today = 20000 - back;
            e.record(event()).unwrap();
        }
        e.today = 20000;
        e.record(event()).unwrap();
        let now = 20000 * 86400 + 100;
        let mut granted = 0;
        for back in 0..=3u64 {
            let day = day_string(20000 - back);
            if let Some(r) = e.reserve_send(&day, now).unwrap() {
                granted += 1;
                assert_eq!(r.final_send, back > 0);
            }
        }
        assert_eq!(granted, 4);
        // The clock was moved a week back after an attempt: sending is not blocked for days.
        let day = day_string(20000);
        assert!(e.reserve_send(&day, now - 7 * 86400).unwrap().is_some());
    }
    #[test]
    fn off_and_reset_clear_attempts_and_pending_days() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = env(dir.path());
        e.set_consent(Consent::Accepted).unwrap();
        e.record(event()).unwrap();
        let day = day_string(e.today);
        assert_eq!(e.pending_days().unwrap(), vec![day.clone()]);
        assert!(e.reserve_send(&day, 20000 * 86400).unwrap().is_some());
        e.reset().unwrap();
        assert!(e.pending_days().unwrap().is_empty());
        e.record(event()).unwrap();
        assert!(e.reserve_send(&day, 20000 * 86400 + 1).unwrap().is_some());
        e.do_not_track = Some("1".into());
        assert!(e.pending_days().unwrap().is_empty());
        assert!(e
            .reserve_send(&day, 20000 * 86400 + 99999)
            .unwrap()
            .is_none());
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod storage_tests {
    use super::*;
    fn env(dir: &Path) -> TelemetryEnv {
        TelemetryEnv {
            enabled_build: true,
            config: dir.join("config"),
            policy: dir.join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        }
    }
    fn event() -> Conversion<'static> {
        Conversion {
            format: "step",
            entry_point: EntryPoint::Cli,
            outcome: Outcome::GeometryOnly,
            loss_codes: vec![],
            size: None,
            elapsed: None,
        }
    }
    #[test]
    fn process_child() {
        let Some(path) = std::env::var_os("DUTCHMAN_TELEMETRY_TEST_DIR") else {
            return;
        };
        let e = env(Path::new(&path));
        for _ in 0..15 {
            e.record(event()).unwrap();
        }
    }
    #[test]
    fn processes_do_not_lose_increments() {
        let dir = tempfile::tempdir().unwrap();
        let e = env(dir.path());
        e.set_consent(Consent::Accepted).unwrap();
        let mut children = Vec::new();
        for _ in 0..4 {
            children.push(
                dutchman_launcher::background_command(std::env::current_exe().unwrap())
                    .args(["--exact", "storage_tests::process_child"])
                    .env("DUTCHMAN_TELEMETRY_TEST_DIR", dir.path())
                    .spawn()
                    .unwrap(),
            );
        }
        for mut child in children {
            assert!(child.wait().unwrap().success());
        }
        assert_eq!(
            e.pending_report(&day_string(e.today))
                .unwrap()
                .unwrap()
                .counts[0]
                .conversions,
            60
        );
    }
    #[test]
    fn cap_drops_oldest_and_files_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let e = env(dir.path());
        e.set_consent(Consent::Accepted).unwrap();
        e.transact(false, |s| {
            for day in 19994..=20000 {
                s.days.insert(
                    day_string(day),
                    Report {
                        v: 1,
                        install_id: s.install_id.clone().unwrap(),
                        day: day_string(day),
                        version: "0.4.0".into(),
                        os: "linux".into(),
                        arch: "x86_64".into(),
                        modules: BTreeMap::new(),
                        solidcraft_version: None,
                        counts: (0..256)
                            .map(|_| Counts {
                                format: "step".into(),
                                entry_point: EntryPoint::Cli,
                                outcome: Outcome::GeometryOnly,
                                conversions: 1,
                                loss_codes: BTreeMap::from([(
                                    "dutchman/appearance.other".into(),
                                    1,
                                )]),
                                size_bytes: BTreeMap::new(),
                                elapsed_ms: BTreeMap::new(),
                            })
                            .collect(),
                    },
                );
            }
            Ok(())
        })
        .unwrap();
        assert!(fs::metadata(e.config.join("telemetry.json")).unwrap().len() <= MAX_BYTES);
        assert!(e.pending_report(&day_string(19994)).unwrap().is_none());
        assert!(e.pending_report(&day_string(20000)).unwrap().is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(e.config.join("telemetry.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
}

#[cfg(not(windows))]
fn private_file(_path: &Path) -> io::Result<()> {
    Ok(())
}
#[cfg(windows)]
fn private_file(path: &Path) -> io::Result<()> {
    use std::process::Stdio;
    let user = dutchman_launcher::background_command("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    if !user.status.success() {
        return Err(io::Error::other(
            "Could not determine the owner for private usage statistics.",
        ));
    }
    let sid = owner_sid(&user.stdout).ok_or_else(|| {
        io::Error::other("Could not determine the owner for private usage statistics.")
    })?;
    let status = dutchman_launcher::background_command("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r", &format!("*{sid}:(F)")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            "Could not restrict usage statistics to their owner.",
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod race_tests {
    use super::*;
    #[test]
    fn final_send_preserves_changes_after_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = TelemetryEnv {
            enabled_build: true,
            config: dir.path().join("config"),
            policy: dir.path().join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        };
        let record = |e: &TelemetryEnv| {
            e.record(Conversion {
                format: "step",
                entry_point: EntryPoint::Cli,
                outcome: Outcome::GeometryOnly,
                loss_codes: vec![],
                size: None,
                elapsed: None,
            })
            .unwrap()
        };
        e.set_consent(Consent::Accepted).unwrap();
        record(&e);
        let day = day_string(e.today);
        e.pending_report(&day).unwrap();
        record(&e);
        e.today += 1;
        e.mark_sent(&day, true).unwrap();
        assert_eq!(
            e.pending_report(&day).unwrap().unwrap().counts[0].conversions,
            2
        );
        e.mark_sent(&day, true).unwrap();
        assert!(e.pending_report(&day).unwrap().is_none());
    }
    #[test]
    fn unknown_values_and_controls_do_not_enter_reports() {
        let dir = tempfile::tempdir().unwrap();
        let e = TelemetryEnv {
            enabled_build: true,
            config: dir.path().join("config"),
            policy: dir.path().join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        };
        e.set_consent(Consent::Accepted).unwrap();
        e.record(Conversion {
            format: "customer-design",
            entry_point: EntryPoint::Cli,
            outcome: Outcome::Failed,
            loss_codes: vec!["private-name", "dutchman/appearance.other.suffix"],
            size: None,
            elapsed: None,
        })
        .unwrap();
        let r = e.pending_report(&day_string(e.today)).unwrap().unwrap();
        assert_eq!(r.counts[0].format, "unknown");
        assert!(r.counts[0].loss_codes.is_empty());
        assert!(r.counts[0].size_bytes.is_empty());
        assert!(r.counts[0].elapsed_ms.is_empty());
        fs::write(&e.policy, "{").unwrap();
        assert!(e.pending_report(&day_string(e.today)).unwrap().is_none());
        fs::remove_file(&e.policy).unwrap();
        assert!(e.pending_report(&day_string(e.today)).unwrap().is_none());
    }
}

fn release_string(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.starts_with(|c: char| c.is_ascii_digit())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod metadata_tests {
    use super::*;
    #[test]
    fn versions_use_fixed_module_ids_and_release_strings() {
        let dir = tempfile::tempdir().unwrap();
        let e = TelemetryEnv {
            enabled_build: true,
            config: dir.path().join("config"),
            policy: dir.path().join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        };
        assert_eq!(e.consent().unwrap(), Consent::Unset);
        assert!(e.install_id().unwrap().is_none());
        assert!(!e.config.exists());
        e.set_consent(Consent::Accepted).unwrap();
        let event = Conversion {
            format: "step",
            entry_point: EntryPoint::Cli,
            outcome: Outcome::FullHistory,
            loss_codes: vec![],
            size: None,
            elapsed: None,
        };
        e.record_with_versions(
            event,
            &BTreeMap::from([
                ("electronics".into(), "0.1.0".into()),
                ("private-module".into(), "private-value".into()),
            ]),
            Some("0.52.0"),
        )
        .unwrap();
        let r = e.pending_report(&day_string(e.today)).unwrap().unwrap();
        assert_eq!(
            r.modules,
            BTreeMap::from([("electronics".into(), "0.1.0".into())])
        );
        assert_eq!(r.solidcraft_version.as_deref(), Some("0.52.0"));
        assert!(!release_string("/home/private"));
        assert!(!release_string("1.0 name"));
        let id = e.install_id().unwrap().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
    }
}

fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else if i == 14 {
                c == b'4'
            } else if i == 19 {
                matches!(c, b'8' | b'9' | b'a' | b'b')
            } else {
                c.is_ascii_digit() || (b'a'..=b'f').contains(&c)
            }
        })
}
fn valid_state(state: &State) -> bool {
    if state
        .install_id
        .as_deref()
        .is_some_and(|id| !valid_uuid(id))
    {
        return false;
    }
    state.days.iter().all(|(day, r)| {
        r.v == 1
            && r.day == *day
            && day.len() == 10
            && day.bytes().enumerate().all(|(i, c)| {
                if matches!(i, 4 | 7) {
                    c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            })
            && state.install_id.as_deref() == Some(r.install_id.as_str())
            && release_string(&r.version)
            && [
                "linux",
                "windows",
                "macos",
                "freebsd",
                "openbsd",
                "netbsd",
                "dragonfly",
                "android",
                "ios",
                "unknown",
            ]
            .contains(&r.os.as_str())
            && [
                "x86_64",
                "aarch64",
                "x86",
                "arm",
                "riscv64",
                "wasm32",
                "powerpc64",
                "s390x",
                "unknown",
            ]
            .contains(&r.arch.as_str())
            && r.modules
                .iter()
                .all(|(id, v)| id == "electronics" && release_string(v))
            && r.solidcraft_version.as_deref().is_none_or(release_string)
            && r.counts.len() <= 256
            && r.counts.iter().all(|row| {
                FORMATS.contains(&row.format.as_str())
                    && row.conversions <= 1_000_000
                    && row.loss_codes.len() <= 128
                    && row
                        .loss_codes
                        .iter()
                        .all(|(code, n)| allowed_code(code) && *n <= row.conversions)
                    && valid_buckets(
                        &row.size_bytes,
                        row.conversions,
                        &[
                            "0-1MiB",
                            "1MiB-10MiB",
                            "10MiB-100MiB",
                            "100MiB-1GiB",
                            "1GiB+",
                        ],
                    )
                    && valid_buckets(
                        &row.elapsed_ms,
                        row.conversions,
                        &["0-100ms", "100ms-1s", "1s-10s", "10s-1m", "1m-10m", "10m+"],
                    )
            })
    })
}
fn valid_buckets(map: &BTreeMap<String, u64>, conversions: u64, labels: &[&str]) -> bool {
    map.iter()
        .all(|(key, n)| labels.contains(&key.as_str()) && *n <= conversions)
        && map
            .values()
            .try_fold(0u64, |sum, n| sum.checked_add(*n))
            .is_some_and(|sum| sum <= conversions)
}

#[cfg(test)]
mod precedence_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn final_structured_output_and_refusal_take_precedence() {
        assert_eq!(
            outcome(
                &json!({"ok":false,"mode":"history","output":{},"error":{"code":"unknown","kind":"memory_budget"}})
            ),
            Outcome::Refused
        );
        assert_eq!(
            outcome(&json!({"ok":false,"output":{},"reason":{"kind":"incomplete"}})),
            Outcome::Partial
        );
        assert_eq!(
            outcome(&json!({"ok":true,"mode":"history","verification":{"status":"flattened"}})),
            Outcome::GeometryOnly
        );
        assert_eq!(
            outcome(&json!({"ok":true,"mode":"history","completeness":{"unplaced":1}})),
            Outcome::Partial
        );
        assert_eq!(
            outcome(&json!({"ok":true,"mode":"history","history":{"mapped":1,"total":2}})),
            Outcome::Partial
        );
    }
}

fn schema_v1<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let version = u8::deserialize(deserializer)?;
    if version == 1 {
        Ok(version)
    } else {
        Err(serde::de::Error::custom(
            "This telemetry schema version is not supported yet.",
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod recovery_tests {
    use super::*;
    #[test]
    fn reset_recovers_unreadable_state_without_granting_consent() {
        let dir = tempfile::tempdir().unwrap();
        let e = TelemetryEnv {
            enabled_build: true,
            config: dir.path().join("config"),
            policy: dir.path().join("policy"),
            do_not_track: None,
            no_telemetry: None,
            today: 20000,
        };
        fs::create_dir_all(&e.config).unwrap();
        fs::write(e.config.join("telemetry.json"), "{").unwrap();
        e.reset().unwrap();
        assert_eq!(e.consent().unwrap(), Consent::Unset);
        assert!(e.install_id().unwrap().is_none());
        fs::write(
            e.config.join("telemetry.json"),
            vec![b' '; MAX_BYTES as usize + 1],
        )
        .unwrap();
        e.set_consent(Consent::Accepted).unwrap();
        assert!(e.install_id().unwrap().is_some());
    }
}

// whoami uses the local console encoding for account names; only its ASCII SID is needed.
#[cfg(any(windows, test))]
fn owner_sid(csv: &[u8]) -> Option<&str> {
    csv.split(|byte| *byte == b'"')
        .nth(3)
        .and_then(|value| std::str::from_utf8(value).ok())
        .filter(|sid| {
            sid.starts_with("S-1-")
                && sid.bytes().skip(4).all(|b| b.is_ascii_digit() || b == b'-')
                && sid.ends_with(|c: char| c.is_ascii_digit())
        })
}
#[cfg(test)]
mod owner_tests {
    #[test]
    fn owner_sid_does_not_depend_on_the_account_name_encoding() {
        assert_eq!(
            super::owner_sid(b"\"domain\\name\xff\",\"S-1-5-21-123-1001\""),
            Some("S-1-5-21-123-1001")
        );
        assert_eq!(super::owner_sid(b"\"name\",\"not-a-sid\""), None);
        assert_eq!(super::owner_sid(b"\"name\",\"S-1-\""), None);
    }
}
