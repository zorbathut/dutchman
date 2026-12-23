//! Fetch raw Onshape responses into a private, versioned bundle. No CAD decoding happens here.
mod auth;
mod derived;
mod export;
mod http;
pub mod oauth;
mod store;

const MAX_READER_MEMBERS: usize = crate::choices::MAX_ARCHIVE_MEMBERS;

use auth::Auth;
pub use auth::{BearerToken, Credentials, FetchAuth};
use http::Session;
pub use http::{
    parse_min_interval, process_last_call, FetchProgress, HttpClient, LastCall, NetworkClient,
    Paced, Request, Response, MAX_MIN_INTERVAL,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
pub use store::{Backend, FileBackend, Source, Store, SystemBackend, NOT_CONNECTED};

pub const SCHEMA: &str = "dutchman.onshape-fetch/1";
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: usize = 512 * 1024 * 1024;
const API: &str = "/api/v17";
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Url,
    Auth,
    HostMismatch,
    Budget,
    Approval,
    YearlyLimit,
    Throttle,
    Transport,
    Response,
    Io,
    Limit,
    Privacy,
    Unsupported,
    Changed,
    Export,
    Stopped,
}
impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Url => "onshape/url",
            Self::Auth => "onshape/auth",
            Self::HostMismatch => "onshape/host-mismatch",
            Self::Budget => "onshape/budget",
            Self::Approval => "onshape/approval",
            Self::YearlyLimit => "onshape/yearly-limit",
            Self::Throttle => "onshape/throttle",
            Self::Transport => "onshape/transport",
            Self::Response => "onshape/response",
            Self::Io => "onshape/io",
            Self::Limit => "onshape/limit",
            Self::Privacy => "onshape/privacy",
            Self::Unsupported => "onshape/not-supported",
            Self::Changed => "onshape/changed",
            Self::Export => "onshape/export",
            Self::Stopped => "onshape/stopped",
        }
    }
}
#[derive(Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    /// The system's own reason, when there is one (an I/O error's text; std's io errors carry no paths).
    pub detail: Option<String>,
    pub calls: u32,
    pub response: Option<(Call, Problem)>,
    /// For [`ErrorKind::Approval`]: the calls the whole fetch is estimated to need.
    pub estimate: Option<u32>,
}
impl Error {
    pub(crate) fn new(kind: ErrorKind, message: &'static str) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
            response: None,
            calls: 0,
            estimate: None,
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{} ({detail}; {} API calls)", self.message, self.calls),
            None => write!(f, "{} ({} API calls)", self.message, self.calls),
        }
    }
}
impl std::error::Error for Error {}
fn io_error(cause: impl std::fmt::Display) -> Error {
    let mut error = Error::new(
        ErrorKind::Io,
        "Could not read or write the private Onshape cache or bundle; check permissions and free disk space, then retry.",
    );
    error.detail = Some(cause.to_string());
    error
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    Sessioninfo,
    Document,
    Elements,
    Features,
    Featurescript,
    Bodydetails,
    Export,
    Translation,
    Derived,
    Assembly,
    Other,
}
impl Call {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sessioninfo => "sessioninfo",
            Self::Document => "document",
            Self::Elements => "elements",
            Self::Features => "features",
            Self::Featurescript => "featurescript",
            Self::Bodydetails => "bodydetails",
            Self::Export => "export",
            Self::Translation => "translation",
            Self::Derived => "derived",
            Self::Assembly => "assembly",
            Self::Other => "other",
        }
    }
    fn from_path(path: &str) -> Self {
        // Inspect endpoint names only, never opaque identifiers.
        if path.contains("/export/") || path.contains("/externaldata/") {
            return Self::Export;
        }
        if path.contains("/translations/") {
            return Self::Translation;
        }
        match path.rsplit('/').next() {
            Some("sessioninfo") => Self::Sessioninfo,
            Some("elements") => Self::Elements,
            Some("features") => Self::Features,
            Some("featurescript") => Self::Featurescript,
            Some("bodydetails") => Self::Bodydetails,
            _ if path.contains("/assemblies/") => Self::Assembly,
            _ if path.contains("/documents/") => Self::Document,
            _ => Self::Other,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Status(u16, Body),
    NotJson(Body),
    Shape(&'static str),
    Size,
}
/// The kind of body a reply carried, from its Content-Type header; never its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    Json,
    Html,
    Text,
    Other,
    Unlabeled,
    Cached,
}
impl Body {
    pub fn of(response: &Response) -> Self {
        let Some(kind) = response.headers.get("content-type") else {
            return Self::Unlabeled;
        };
        let kind = kind.to_ascii_lowercase();
        if kind.contains("json") {
            Self::Json
        } else if kind.contains("html") {
            Self::Html
        } else if kind.starts_with("text/") {
            Self::Text
        } else {
            Self::Other
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Html => "HTML",
            Self::Text => "text",
            Self::Other => "other",
            Self::Unlabeled => "unlabeled",
            Self::Cached => "cached",
        }
    }
    fn reply(self) -> Option<&'static str> {
        match self {
            Self::Json | Self::Cached => None,
            Self::Html => Some("HTML reply"),
            Self::Text => Some("text reply"),
            Self::Other => Some("reply of another type"),
            Self::Unlabeled => Some("reply without a content type"),
        }
    }
}
impl Problem {
    pub fn label(self) -> &'static str {
        match self {
            Self::Status(..) => "HTTP status",
            Self::NotJson(_) => "body not JSON",
            Self::Shape(label) => label,
            Self::Size => "size or overflow",
        }
    }
    pub fn body(self) -> Option<Body> {
        match self {
            Self::Status(_, body) | Self::NotJson(body) => Some(body),
            _ => None,
        }
    }
    pub fn status(self) -> Option<u16> {
        if let Self::Status(status, _) = self {
            Some(status)
        } else {
            None
        }
    }
}
/// How a 404 from Onshape starts. Onshape answers 404 alike for a wrong link, a deleted
/// document and one not shared with the account, so the message names all three.
pub const NOT_FOUND: &str = "Onshape couldn't find this document";
/// How a 403 from Onshape starts: the account is known and has no access.
pub const NO_ACCESS: &str =
    "The Onshape account you're signed in as has no access to this document";
fn response_error(call: Call, problem: Problem) -> Error {
    let detail = match problem {
        Problem::Status(status, body) => match body.reply() {
            Some(reply) => format!("HTTP {status}, {reply}"),
            None => format!("HTTP {status}"),
        },
        Problem::NotJson(Body::Cached) => "cached reply not JSON".to_owned(),
        Problem::NotJson(body) => match body.reply() {
            Some(reply) => format!("body not JSON, {reply}"),
            None => "body not JSON".to_owned(),
        },
        _ => problem.label().to_owned(),
    };
    let hint = match problem {
        Problem::Status(_, Body::Html) | Problem::NotJson(Body::Html | Body::Text | Body::Other | Body::Unlabeled) => "something between this computer and Onshape answered instead of Onshape: turn off a VPN or an antivirus or company proxy that scans HTTPS, or try another network, then retry",
        Problem::Status(400, _) => "check that the link's tab exists in this workspace or version, update Dutchman, and retry",
        Problem::Status(409, _) => "Onshape reported a conflict; stop editing the document and retry, or fetch an immutable version link (/v/) instead of the workspace link (/w/)",
        Problem::Status(500..=599, _) => "Onshape server error, retry later",
        Problem::NotJson(_) => "retry, and report it if it repeats",
        Problem::Size => "fetch a smaller element, update Dutchman, and retry",
        _ => "check document access, update Dutchman, and retry",
    };
    let mut error = Error::new(ErrorKind::Response, "");
    error.message = match problem {
        Problem::Status(404, body) if !matches!(body, Body::Html) && call != Call::Sessioninfo => format!(
            "{NOT_FOUND} ({} call, {detail}). The link may be wrong, the document or this tab may have been deleted, or it isn't shared with the Onshape account you're signed in as. Open the link in a browser to check.",
            call.label()
        ),
        _ => format!(
            "Onshape returned an unexpected response ({} call, {detail}); {hint}.",
            call.label()
        ),
    };
    error.response = Some((call, problem));
    error
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn id(value: &str) -> Result<String> {
    if value.len() != 24 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::new(ErrorKind::Url, "Use an Onshape document URL with 24-character document, workspace/version, and element IDs."));
    }
    Ok(value.into())
}

/// Guidance shared by link parsing and desktop feedback for links without an element.
pub const LINK_HELP: &str = "Dutchman needs the Part Studio’s own address or the Assembly tab’s address: open that tab in Onshape and copy the address from your browser (it contains /e/ followed by the tab’s ID).";

pub const DEFAULT_HOST: &str = "cad.onshape.com";
pub const HOST_HELP: &str = "Use cad.onshape.com or your company's <company>.onshape.com address, optionally as an https URL.";

pub fn validate_host(input: &str) -> Result<String> {
    let fail = || Error::new(ErrorKind::Url, HOST_HELP);
    let input = input.trim();
    let text = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&text).map_err(|_| fail())?;
    let authority = text
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let label = host.strip_suffix(".onshape.com").unwrap_or("");
    let accepted = (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-');
    if !accepted
        || url.scheme() != "https"
        || authority.contains([':', '@'])
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(fail());
    }
    Ok(host)
}

pub fn check_key_host(keys_host: &str, link_host: &str) -> Result<()> {
    if keys_host != link_host {
        let mut error = Error::new(ErrorKind::HostMismatch, "");
        error.message = format!("These API keys are for {keys_host}; this link is on {link_host}. Create API keys on {link_host} (My account > Developer) and connect with them.");
        return Err(error);
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct DocumentUrl {
    pub host: String,
    pub document: String,
    pub kind: String,
    pub version: String,
    pub element: String,
}
impl DocumentUrl {
    pub fn api_base(&self) -> String {
        format!("https://{}", self.host)
    }

    fn cache_scope(&self, cache: &Path, account: &str) -> PathBuf {
        let scope = cache.join(account);
        if self.host == "cad.onshape.com" {
            scope
        } else {
            scope.join(&self.host)
        }
    }

    pub fn parse(input: &str, version: Option<&str>) -> Result<Self> {
        let fail = || {
            Error::new(ErrorKind::Url, "This isn't an Onshape document link.\nUse https://cad.onshape.com/documents/… or your company's https://<company>.onshape.com/documents/…, with /w/<workspace>/e/<element> or /v/<version>/e/<element>.")
        };
        let url = url::Url::parse(input).map_err(|_| fail())?;
        // URL parsing normalizes explicit :443 away, so inspect the authority too.
        let authority = input
            .split_once("://")
            .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
            .ok_or_else(fail)?;
        let host = url.host_str().unwrap_or("").to_ascii_lowercase();
        if url.scheme() != "https"
            || validate_host(&host).is_err()
            || authority.contains([':', '@'])
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(fail());
        }
        let segments: Vec<_> = url
            .path()
            .trim_end_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let ["documents", did, kind @ ("w" | "v"), vid, "e", eid] = segments.as_slice() else {
            return Err(Error::new(ErrorKind::Url, LINK_HELP));
        };
        Ok(Self {
            host,
            document: id(did)?,
            kind: if version.is_some() {
                "v".into()
            } else {
                (*kind).into()
            },
            version: id(version.unwrap_or(vid))?,
            element: id(eid)?,
        })
    }
}

#[derive(clap::Args, Clone)]
pub struct FetchOptions {
    /// HTTPS cad.onshape.com or <company>.onshape.com document link to your Part Studio or assembly.
    #[arg(verbatim_doc_comment)]
    pub document_url: String,
    /// Bundle file (default: "<document name> - <tab name>.onshape-bundle" in the current
    /// folder, or <element-id>.onshape-bundle when no name is known).
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub out: Option<PathBuf>,
    /// Immutable Onshape version ID, overriding the URL's workspace/version.
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub version: Option<String>,
    /// Read an OAuth bearer token from a private file (or set DUTCHMAN_ONSHAPE_BEARER_TOKEN).
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub bearer_token_file: Option<PathBuf>,
    /// Maximum HTTP attempts, including metadata, polling, retries and downloads. Without it
    /// the limit grows with the document's elements and parts, up to a fixed ceiling.
    #[arg(allow_hyphen_values = true, value_parser = crate::numeric_options::max_calls, long)]
    #[arg(verbatim_doc_comment)]
    pub max_calls: Option<u32>,
    /// Fetch without asking when the estimate is above 50 calls. Onshape's Free plan
    /// allows 2,500 API calls a year.
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub yes: bool,
    /// Print the same structured report as the MCP tool.
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub json: bool,
    /// Also capture an assembly STEP (2 to 22 more API calls, depending on how long Onshape takes).
    #[arg(long)]
    #[arg(verbatim_doc_comment)]
    pub assembly_step: bool,
    /// Least seconds between Onshape API calls in a fetch, and between fetches one after
    /// another (0 to 31536000). Default 0: no added wait. A 429 still waits for Retry-After.
    #[arg(allow_hyphen_values = true, value_parser = crate::numeric_options::min_interval, long, default_value_t = 0.0, value_name = "SECONDS")]
    #[arg(verbatim_doc_comment)]
    pub min_interval: f64,
}

/// Everything a fetch needs that does not come from Onshape.
struct Setup {
    source: DocumentUrl,
    credentials: FetchAuth,
    cache: PathBuf,
    output: PathBuf,
    /// No `--out`: the bundle is renamed after the design's title once it is written.
    retitle: bool,
}

fn setup(options: &FetchOptions) -> Result<Setup> {
    parse_min_interval(options.min_interval)?;
    let source = DocumentUrl::parse(&options.document_url, options.version.as_deref())?;
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).ok_or_else(|| Error::new(ErrorKind::Io, "Set HOME or USERPROFILE so Dutchman can find its private Onshape config and cache."))?;
    let credentials = FetchAuth::find(&Store::system(), options.bearer_token_file.as_deref())?
        .ok_or_else(|| Error::new(ErrorKind::Auth, NOT_CONNECTED))?;
    let cache = dutchman_telemetry::isolated_dir("cache")
        .unwrap_or_else(|| {
            std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".cache"))
                .join("dutchman")
        })
        .join("onshape");
    let output = options.out.clone().unwrap_or_else(|| {
        PathBuf::from(format!(
            "{}{}.onshape-bundle",
            if source.host == "cad.onshape.com" {
                String::new()
            } else {
                format!("{}-", source.host)
            },
            source.element
        ))
    });
    Ok(Setup {
        source,
        credentials,
        cache,
        output,
        retitle: options.out.is_none(),
    })
}

/// The name a bundle goes by: "Document - Tab", or just the document name when the tab
/// name is missing, empty or the same. Control and path-unsafe characters are dropped,
/// whitespace collapses, and it stops at 100 characters. `None` when nothing is left.
pub fn bundle_title(document: &str, tab: Option<&str>) -> Option<String> {
    fn clean(text: &str) -> String {
        let kept: String = text
            .chars()
            .map(|c| {
                if c.is_control() || "/\\:*?\"<>|".contains(c) {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        kept.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    let document = clean(document);
    let tab = clean(tab.unwrap_or_default());
    let full = match (document.is_empty(), tab.is_empty() || tab == document) {
        (true, true) => return None,
        (true, false) => tab,
        (false, true) => document,
        (false, false) => format!("{document} - {tab}"),
    };
    let capped: String = full.chars().take(100).collect();
    let title = capped.trim_end_matches(['.', ' ']).trim_start_matches('.');
    (!title.is_empty()).then(|| title.to_owned())
}

/// The document id and root element a bundle's manifest names; `None` for anything else.
pub fn bundle_design(path: &Path) -> Option<(String, String)> {
    let file = std::fs::File::open(path).ok()?;
    let mut zip = crate::choices::checked_archive(file, MAX_READER_MEMBERS).ok()?;
    let entry = zip.by_name("manifest.json").ok()?;
    let mut bytes = Vec::new();
    entry.take(MAX_RESPONSE).read_to_end(&mut bytes).ok()?;
    let manifest: Value = serde_json::from_slice(&bytes).ok()?;
    let document = manifest.pointer("/document/id")?.as_str()?.to_owned();
    let element = manifest.get("root_element")?.as_str()?.to_owned();
    Some((document, element))
}

/// Moves a finished bundle to `<title>.onshape-bundle` beside it. A bundle of the same
/// document and element already there is replaced, as a fetch again replaces the id-named
/// file; any other file is kept, and the name gets " (2)", " (3)" and so on. Returns the
/// final path. The replies the fetch cached live elsewhere, so a resumed fetch does not
/// depend on this name.
pub fn retitle(output: &Path, title: &str) -> Result<PathBuf> {
    let folder = output.parent().unwrap_or_else(|| Path::new(""));
    let design = bundle_design(output);
    let mut number = 1u32;
    loop {
        let name = if number == 1 {
            format!("{title}.onshape-bundle")
        } else {
            format!("{title} ({number}).onshape-bundle")
        };
        let target = folder.join(name);
        if target == output {
            return Ok(target);
        }
        if !target.exists() || (design.is_some() && bundle_design(&target) == design) {
            std::fs::rename(output, &target).map_err(io_error)?;
            return Ok(target);
        }
        number = number.saturating_add(1);
    }
}

/// Renames a default-named bundle after its title, and reports the final path. A failed
/// rename keeps the id-named bundle, which is complete.
fn finish(result: Result<FetchReport>, retitle_default: bool) -> Result<FetchReport> {
    result.map(|mut report| {
        if retitle_default {
            if let Some(title) = &report.title {
                if let Ok(path) = retitle(&report.output, title) {
                    if let Some(step) = &report.assembly_step {
                        let target = path.with_extension("step");
                        if target != *step {
                            match read_bounded(step, MAX_RESPONSE).and_then(|bytes| write_attachment(&target, &bytes)) {
                                Ok(()) => {
                                    let _ = std::fs::remove_file(step);
                                    report.assembly_step = Some(target);
                                }
                                Err(_) => {
                                    report.assembly_step_note = Some("The assembly STEP kept its earlier name because the new STEP name could not be saved. Use Save STEP to choose a location.".into());
                                }
                            }
                        }
                    }
                    report.output = path;
                }
            }
        }
        report
    })
}

/// Fetches, and asks nothing: the MCP tool and scripts get the same stop with the estimate
/// when the fetch is above [`ASK_ABOVE_CALLS`] and not allowed (see [`fetch_gated`]).
pub fn run(options: &FetchOptions) -> Value {
    run_with_progress(options, None)
}

/// [`run`], telling `progress` after each call.
pub fn run_with_progress(
    options: &FetchOptions,
    mut progress: Option<&mut dyn FetchProgress>,
) -> Value {
    let result = setup(options).and_then(|setup| {
        // Reborrow for this fetch alone; the caller's progress outlives it.
        let progress = progress
            .as_mut()
            .map(|progress| &mut **progress as &mut dyn FetchProgress);
        let mut network = NetworkClient::default();
        let mut client = Paced::new(
            &mut network,
            parse_min_interval(options.min_interval)?,
            process_last_call(),
        );
        let result = fetch_gated_watched(
            &mut client,
            &setup.credentials,
            &setup.source,
            &setup.output,
            &setup.cache,
            options.max_calls,
            options.yes,
            progress,
            options.assembly_step,
        );
        let report = finish(result, setup.retitle)?;
        dutchman_core::safe_output::write_own(
            &report.output.with_extension("onshape-source-url"),
            options.document_url.as_bytes(),
        )
        .map_err(|_| {
            Error::new(
                ErrorKind::Io,
                "Could not save the source link. Fetch again to retry.",
            )
        })?;
        Ok(report)
    });
    crate::json::onshape_fetch(&result)
}

/// Estimates the calls a fetch will need, for the command line and the app to show before
/// anything is spent. Spends only the few calls that list the document.
pub fn estimate(options: &FetchOptions) -> Result<Estimate> {
    let setup = setup(options)?;
    let mut network = NetworkClient::default();
    let mut client = Paced::new(
        &mut network,
        parse_min_interval(options.min_interval)?,
        process_last_call(),
    );
    estimate_calls(&mut client, &setup.credentials, &setup.source, &setup.cache)
}

/// Fetches after the estimate was shown and, if it was above [`ASK_ABOVE_CALLS`], allowed.
pub fn run_after(options: &FetchOptions, estimate: &Estimate) -> Value {
    run_after_with_progress(options, estimate, None)
}

/// [`run_after`], telling `progress` after each call.
pub fn run_after_with_progress(
    options: &FetchOptions,
    estimate: &Estimate,
    mut progress: Option<&mut dyn FetchProgress>,
) -> Value {
    let result = setup(options).and_then(|setup| {
        let progress = progress
            .as_mut()
            .map(|progress| &mut **progress as &mut dyn FetchProgress);
        let mut network = NetworkClient::default();
        let mut client = Paced::new(
            &mut network,
            parse_min_interval(options.min_interval)?,
            process_last_call(),
        );
        let result = fetch_auth(
            &mut client,
            setup.credentials.as_auth(),
            &setup.source,
            &setup.output,
            &setup.cache,
            http::AUTO_BASE_CALLS.max(
                estimate
                    .calls
                    .saturating_add(if options.assembly_step { 3 } else { 0 })
                    .min(http::AUTO_CEILING_CALLS),
            ),
            true,
            Some(estimate),
            progress,
            options.assembly_step,
        );
        finish(result, setup.retitle)
    });
    crate::json::onshape_fetch(&result)
}

/// A fetch above this many estimated calls needs the user's go. Onshape's Free and Standard
/// plans allow 2,500 API calls a year, so a large fetch is a real share of it.
pub const ASK_ABOVE_CALLS: u32 = 50;
/// Calls a year on Onshape's Free plan, named wherever Dutchman asks.
pub const FREE_PLAN_YEARLY_CALLS: u32 = 2500;

/// A call count with a thousands separator from 1,000 up: 2500 reads "2,500".
pub fn calls_text(calls: u32) -> String {
    let digits = calls.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// What a fetch is expected to cost, worked out from the document's own listing.
#[derive(Debug, Clone)]
pub struct Estimate {
    /// Calls the whole fetch is expected to use, including the listing already made. An
    /// estimate: bodies and referenced studios are only known once the fetch reads them.
    pub calls: u32,
    /// Real requests the estimate itself made. Cached replies are not counted.
    pub listing_calls: u32,
    /// Part Studios and assemblies the fetch is expected to read.
    pub elements: u32,
    mid: String,
}
impl Estimate {
    pub fn needs_approval(&self) -> bool {
        self.calls > ASK_ABOVE_CALLS
    }

    /// The text that asks for the user's go, without naming a command-line option.
    pub fn question(&self) -> String {
        format!(
            "This document needs about {} of your yearly Onshape API calls ({} on Free plans). Continue?",
            calls_text(self.calls),
            calls_text(FREE_PLAN_YEARLY_CALLS)
        )
    }

    /// The stop for a fetch that needs a go it did not get.
    pub fn approval_error(&self) -> Error {
        let mut error = Error::new(ErrorKind::Approval, APPROVAL_NEEDED);
        error.calls = self.listing_calls;
        error.estimate = Some(self.calls);
        error
    }
}

pub const APPROVAL_NEEDED: &str = "This Onshape document needs more of your yearly API calls than Dutchman spends without asking (Onshape's Free plan allows 2,500 a year), so it stopped before fetching. Ask the user, then allow it with --yes on the command line, or with an explicit --max-calls (MCP: max_calls) that caps the calls it may use.";
/// What a stop at the call limit says on the command line: the calls spent, what the whole
/// document needs, and the `--max-calls` that finishes it. Cached replies cost none on the
/// rerun.
pub fn budget_stop_text(calls: u32, estimate: Option<u32>) -> String {
    let spent = calls_text(calls);
    match estimate {
        Some(needed) => {
            // A limit that does not exceed the calls already spent would stop at once.
            let needed = needed.max(calls.saturating_add(1));
            format!(
                "Onshape call budget reached after {spent} API calls; this document needs about {}. Rerun with --max-calls {needed} (MCP: max_calls) to finish; replies already fetched cost no calls.",
                calls_text(needed)
            )
        }
        None => format!(
            "Onshape call budget reached after {spent} API calls. Rerun with a larger --max-calls (MCP: max_calls) to finish; replies already fetched cost no calls."
        ),
    }
}
pub const APPROVAL_DECLINED: &str = "Fetch canceled. No more Onshape API calls were used.";

/// Lists the document, which costs at most four calls and is cached, and counts what the
/// fetch will read.
pub fn estimate_calls<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    cache: &Path,
) -> Result<Estimate> {
    let credentials = credentials.as_auth();
    check_source(&credentials, source)?;
    let mut session = Session {
        assembly_step: false,
        origin: source.api_base(),
        client,
        credentials,
        calls: 0,
        max_calls: http::AUTO_CEILING_CALLS,
        auto: false,
        progress: None,
        needed: None,
    };
    let (scope, mid) = resolve(&mut session, source, cache)?;
    let content_kind = if source.kind == "v" { "v" } else { "m" };
    let content_id = if source.kind == "v" {
        source.version.clone()
    } else {
        mid.clone()
    };
    let mut fetcher = Fetcher::new(&mut session, &scope, source, &mid, content_kind);
    document_name(&mut fetcher, source)?;
    let tabs = fetcher.json(
        &format!(
            "{API}/documents/d/{}/{content_kind}/{content_id}/elements",
            source.document
        ),
        "",
    )?;
    let tabs = tabs
        .as_array()
        .ok_or_else(|| response_error(Call::Elements, Problem::Shape("tab list not an array")))?;
    let kind_of = |tab: &Value| {
        tab.get("elementType")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let linked = linked_tab(tabs, &source.element)?;
    let studios = |tabs: &[Value]| {
        tabs.iter()
            .filter(|tab| matches!(kind_of(tab).as_deref(), Some("PARTSTUDIO" | "ASSEMBLY")))
            .count()
    };
    // An assembly may use any studio of the document; a studio is read alone.
    let elements = if kind_of(linked).as_deref() == Some("ASSEMBLY") {
        studios(tabs)
    } else {
        1
    };
    let mut remaining = u32::try_from(elements)
        .unwrap_or(u32::MAX)
        .saturating_mul(http::AUTO_ELEMENT_CALLS);
    if kind_of(linked).as_deref() == Some("PARTSTUDIO") {
        // Replies already cached cost nothing.
        let base = format!(
            "{API}/partstudios/d/{}/{content_kind}/{content_id}/e/{}",
            source.document, source.element
        );
        let features = format!("{base}/features");
        let cached = [
            fetcher.is_cached(
                &features,
                "rollbackBarIndex=-1&includeGeometryIds=true&noSketchGeometry=false",
            ),
            fetcher.is_cached(&format!("{base}/sketches"), ""),
        ];
        remaining = remaining.saturating_sub(u32::from(cached[0]) + u32::from(cached[1]));
    }
    let listing_calls = session.calls;
    Ok(Estimate {
        calls: listing_calls.saturating_add(remaining),
        listing_calls,
        elements: u32::try_from(elements).unwrap_or(u32::MAX),
        mid,
    })
}

/// Fetches once the estimate was shown and any needed go was given. The call limit is the
/// automatic one, and the calls the estimate made count against it.
pub fn fetch_approved<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    estimate: &Estimate,
) -> Result<FetchReport> {
    fetch_approved_watched(client, credentials, source, output, cache, estimate, None)
}

/// [`fetch_approved`], telling `progress` after each call.
pub fn fetch_approved_watched<'a, C: HttpClient>(
    client: &'a mut C,
    credentials: &'a FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    estimate: &Estimate,
    progress: Option<&'a mut dyn FetchProgress>,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        // The limit fits the estimate the user was shown, so a document that needs a call
        // more than the starting limit is not stopped at it. It still grows as work is found.
        http::AUTO_BASE_CALLS
            .max(estimate.listing_calls)
            .max(estimate.calls.min(http::AUTO_CEILING_CALLS)),
        true,
        Some(estimate),
        progress,
        false,
    )
}

/// What a command line decides about an estimate. `answer` is asked only when `interactive`
/// and the estimate is above [`ASK_ABOVE_CALLS`] without `yes`.
pub fn approval(
    estimate: &Estimate,
    yes: bool,
    interactive: bool,
    answer: impl FnOnce(&Estimate) -> bool,
) -> Result<()> {
    if !estimate.needs_approval() || yes {
        return Ok(());
    }
    if !interactive {
        return Err(estimate.approval_error());
    }
    if answer(estimate) {
        Ok(())
    } else {
        let mut error = estimate.approval_error();
        error.message = APPROVAL_DECLINED.into();
        Err(error)
    }
}

/// The whole gated fetch. An explicit `max_calls` is the user's own ceiling and the consent
/// to spend up to it, so nothing is estimated or asked. Otherwise the document is estimated
/// first; above [`ASK_ABOVE_CALLS`] and without `yes` it stops with the estimate and spends
/// no more than the listing.
pub fn fetch_gated<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: Option<u32>,
    yes: bool,
) -> Result<FetchReport> {
    fetch_gated_watched(
        client,
        credentials,
        source,
        output,
        cache,
        max_calls,
        yes,
        None,
        false,
    )
}

/// [`fetch_gated`], telling `progress` after each call.
#[allow(clippy::too_many_arguments)]
fn fetch_gated_watched<'a, C: HttpClient>(
    client: &'a mut C,
    credentials: &'a FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: Option<u32>,
    yes: bool,
    progress: Option<&'a mut dyn FetchProgress>,
    assembly_step: bool,
) -> Result<FetchReport> {
    if let Some(limit) = max_calls {
        return fetch_auth(
            client,
            credentials.as_auth(),
            source,
            output,
            cache,
            limit,
            false,
            None,
            progress,
            assembly_step,
        );
    }
    let estimate = estimate_calls(client, credentials, source, cache)?;
    approval(&estimate, yes, false, |_| false)?;
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        http::AUTO_BASE_CALLS.max(
            estimate
                .calls
                .saturating_add(if assembly_step { 3 } else { 0 })
                .min(http::AUTO_CEILING_CALLS),
        ),
        true,
        Some(&estimate),
        progress,
        assembly_step,
    )
}

/// The name of the account the keys belong to, from one cheap authenticated call. Nothing
/// else about the account is read or kept.
pub fn session_user<C: HttpClient>(client: &mut C, credentials: &Credentials) -> Result<String> {
    let mut session = Session {
        assembly_step: false,
        origin: format!("https://{}", credentials.host()),
        client,
        credentials: Auth::ApiKeys(credentials),
        calls: 0,
        max_calls: 1,
        auto: false,
        progress: None,
        needed: None,
    };
    let response = session
        .request("GET", &format!("{API}/users/sessioninfo"), "", b"")
        .map_err(|mut error| {
            if error.kind == ErrorKind::Auth {
                error.message = "Onshape did not accept these keys; copy both in full from Onshape's developer portal, with the read profile and read documents permissions, and retry.".into();
            }
            error
        })?;
    if !(200..300).contains(&response.status) {
        return Err(response_error(
            Call::Sessioninfo,
            Problem::Status(response.status, Body::of(&response)),
        ));
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| response_error(Call::Sessioninfo, Problem::NotJson(Body::of(&response))))?;
    Ok(value
        .get("name")
        .and_then(Value::as_str)
        .map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect::<String>()
        })
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "your Onshape account".into()))
}

/// What `status` found.
#[derive(Debug)]
pub enum Connection {
    NotConnected,
    Connected {
        user: String,
        source: Source,
        host: String,
    },
    /// Keys are saved, but Onshape could not confirm them now.
    Unchecked {
        source: Source,
        host: String,
        error: Error,
    },
}

/// Looks for saved keys and, when there are some, asks Onshape who they belong to.
pub fn status<C: HttpClient>(store: &Store, client: &mut C) -> Result<Connection> {
    let Some((credentials, source)) = store.find()? else {
        return Ok(Connection::NotConnected);
    };
    Ok(match session_user(client, &credentials) {
        Ok(user) => Connection::Connected {
            user,
            source,
            host: credentials.host().into(),
        },
        Err(error) => Connection::Unchecked {
            source,
            error,
            host: credentials.host().into(),
        },
    })
}

/// Checks the keys with Onshape, and only then saves them. Returns the account name and where
/// they were saved. Wrong keys are never stored.
pub fn login<C: HttpClient>(
    store: &Store,
    client: &mut C,
    access: String,
    secret: String,
    host: Option<&str>,
) -> Result<(String, Source)> {
    let credentials = Credentials::new(access, secret)?.with_host(host)?;
    let user = session_user(client, &credentials)?;
    let source = store.save(&credentials)?;
    Ok((user, source))
}

pub struct FetchReport {
    /// Non-fatal gaps in the captured references.
    pub notes: Vec<String>,
    pub assembly_step_note: Option<String>,
    /// Sidecar written by this fetch, if any.
    pub assembly_step: Option<PathBuf>,
    pub output: PathBuf,
    /// The design's title ([`bundle_title`]), when the document and tab names give one.
    pub title: Option<String>,
    pub microversion: String,
    pub calls: u32,
    pub cache_hits: u32,
}

pub fn fetch<C: HttpClient>(
    client: &mut C,
    credentials: &Credentials,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: u32,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        Auth::ApiKeys(credentials),
        source,
        output,
        cache,
        max_calls,
        false,
        None,
        None,
        false,
    )
}

/// Fetch using either API keys or an OAuth bearer token.
pub fn fetch_authenticated<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: u32,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        max_calls,
        false,
        None,
        None,
        false,
    )
}

/// Fetch with no fixed call limit. The limit starts at 50 and grows as the document's
/// elements and body-detail requests are found, so an ordinary document finishes, and it
/// stops at 2000 calls however large the document claims to be. Retries, polling and
/// refetches draw on the same limit and never raise it.
pub fn fetch_with_document_budget<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        http::AUTO_BASE_CALLS,
        true,
        None,
        None,
        false,
    )
}

/// [`fetch_authenticated`] with `Some(max_calls)`, else [`fetch_with_document_budget`],
/// telling `progress` after each call.
pub fn fetch_watched<'a, C: HttpClient>(
    client: &'a mut C,
    credentials: &'a FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: Option<u32>,
    progress: Option<&'a mut dyn FetchProgress>,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        max_calls.unwrap_or(http::AUTO_BASE_CALLS),
        max_calls.is_none(),
        None,
        progress,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn fetch_auth<'a, C: HttpClient>(
    client: &'a mut C,
    credentials: Auth<'a>,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: u32,
    auto: bool,
    after: Option<&Estimate>,
    progress: Option<&'a mut dyn FetchProgress>,
    assembly_step: bool,
) -> Result<FetchReport> {
    check_source(&credentials, source)?;
    credentials.check_bytes(output.as_os_str().to_string_lossy().as_bytes())?;
    let mut session = Session {
        assembly_step,
        origin: source.api_base(),
        client,
        credentials,
        // Calls the estimate already made count against the same limit.
        calls: after.map_or(0, |estimate| estimate.listing_calls),
        max_calls,
        auto,
        progress,
        // Until the fetch counts what is left, the estimate is what it is expected to need.
        needed: after.map(|estimate| estimate.calls),
    };
    let result = fetch_inner(
        &mut session,
        source,
        output,
        cache,
        after.map(|estimate| estimate.mid.as_str()),
    );
    result.map_err(|mut error| {
        error.calls = session.calls;
        error
    })
}

enum Capture {
    Complete(FetchReport),
    Changed(String),
}

struct Fetcher<'a, 'b, C> {
    session: &'a mut Session<'b, C>,
    cache: PathBuf,
    microversion: String,
    content_kind: &'static str,
    file_sources: BTreeMap<String, Value>,
    skew: bool,
    hits: u32,
    files: BTreeMap<String, Vec<u8>>,
    total: usize,
    notes: Vec<String>,
    /// Optional members the bundle lacks, listed in the manifest under `errors`.
    errors: Vec<Value>,
}
impl<C: HttpClient> Fetcher<'_, '_, C> {
    fn record_source(&mut self, name: &str, kind: &str) {
        self.file_sources.insert(
            name.into(),
            json!({"path_kind": kind, "microversion": self.microversion}),
        );
    }

    /// Where the reply to `path` is cached. Workspace replies (variables and the STEP export,
    /// which Onshape serves only from a workspace or version) go to a `w` folder of their
    /// own: they hold for this microversion only once a later check finds the workspace
    /// still at it, and a check that finds it changed deletes the folder.
    pub(super) fn cache_dir(&self, path: &str) -> PathBuf {
        if path.contains("/w/") {
            self.cache.join("w")
        } else {
            self.cache.clone()
        }
    }

    /// Saves each reply as it arrives, so a fetch stopped by the call limit, a network
    /// failure or a restart sends only the calls it is missing when run again.
    fn cache_response(&mut self, file: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(parent) = file.parent() {
            private_dir(parent)?;
        }
        private_write(file, bytes)
    }

    fn cache_file(&self, path: &str, query: &str) -> PathBuf {
        self.cache_dir(path)
            .join(hash(format!("{path}?{query}").as_bytes()))
    }

    /// 1 when [`Self::get`] would send this request, 0 when its reply is cached.
    fn missing(&self, path: &str, query: &str) -> u32 {
        let file = self.cache_file(path, query);
        u32::from(!file.exists() && !file.with_extension("absent").exists())
    }

    fn get(&mut self, path: &str, query: &str, optional: bool) -> Result<Option<Vec<u8>>> {
        let cache_file = self.cache_file(path, query);
        let absent = cache_file.with_extension("absent");
        if optional && absent.exists() {
            self.hits += 1;
            return Ok(None);
        }
        if cache_file.exists() {
            let bytes = read_bounded(&cache_file, MAX_RESPONSE)?;
            self.session.credentials.check_bytes(&bytes)?;
            let value: Value = serde_json::from_slice(&bytes).map_err(|_| {
                response_error(Call::from_path(path), Problem::NotJson(Body::Cached))
            })?;
            self.session.credentials.check_json(&value)?;
            privacy(&value)?;
            check_microversion(&value, &self.microversion)?;
            self.hits += 1;
            return Ok(Some(bytes));
        }
        let response = self.session.request("GET", path, query, &[])?;
        if optional
            && (response.status == 404 || (response.status == 400 && path.ends_with("/features")))
        {
            self.cache_response(&absent, b"")?;
            return Ok(None);
        }
        if !(200..300).contains(&response.status) {
            return Err(response_error(
                Call::from_path(path),
                Problem::Status(response.status, Body::of(&response)),
            ));
        }
        let value: Value = serde_json::from_slice(&response.body).map_err(|_| {
            response_error(Call::from_path(path), Problem::NotJson(Body::of(&response)))
        })?;
        self.session.credentials.check_json(&value)?;
        privacy(&value)?;
        if path.contains("/w/") && check_microversion(&value, &self.microversion).is_err() {
            // The workspace has moved on; this attempt ends as changed, so keep nothing.
            self.skew = true;
        } else {
            check_microversion(&value, &self.microversion)?;
            self.cache_response(&cache_file, &response.body)?;
        }
        Ok(Some(response.body))
    }
    fn json(&mut self, path: &str, query: &str) -> Result<Value> {
        let bytes = self
            .get(path, query, false)?
            .ok_or_else(|| response_error(Call::from_path(path), Problem::NotJson(Body::Cached)))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| response_error(Call::from_path(path), Problem::NotJson(Body::Cached)))
    }
    fn add(&mut self, name: String, bytes: Vec<u8>) -> Result<()> {
        self.session.credentials.check_bytes(&bytes)?;
        let total = self
            .total
            .checked_add(bytes.len())
            .ok_or_else(|| response_error(Call::Other, Problem::Size))?;
        if total > MAX_TOTAL || self.files.len() >= 10000 {
            return Err(Error::new(
                ErrorKind::Limit,
                "The Onshape bundle exceeds 512 MiB or 10,000 files; fetch a smaller element.",
            ));
        }
        self.total = total;
        self.record_source(&name, self.content_kind);
        self.files.insert(name, bytes);
        Ok(())
    }
    /// Cache by source as well as endpoint so a source revision never reuses an old result.
    fn featurescript(
        &mut self,
        base: &str,
        prefix: &str,
        features: &[Value],
    ) -> Result<Option<Value>> {
        let ids: Vec<_> = features
            .iter()
            .filter_map(|f| f.get("featureId").and_then(Value::as_str))
            .collect();
        let script = include_str!("snapshot.fs").replace(
            "__FEATURE_IDS__",
            &serde_json::to_string(&ids).map_err(|_| {
                response_error(
                    Call::Featurescript,
                    Problem::Shape("snapshot shape unexpected"),
                )
            })?,
        );
        let body = serde_json::to_vec(&serde_json::json!({"script": script})).map_err(|_| {
            response_error(
                Call::Featurescript,
                Problem::Shape("snapshot shape unexpected"),
            )
        })?;
        let path = format!("{base}/featurescript");
        let cache = self.cache_file(&path, &hash(&body));
        let bytes = if cache.exists() {
            self.hits += 1;
            read_bounded(&cache, MAX_RESPONSE)?
        } else {
            let response = match self.session.request("POST", &path, "", &body) {
                Ok(response) => response,
                Err(error) if error.kind == ErrorKind::Throttle => {
                    return Ok(self.snapshot_unavailable(Some(429)));
                }
                Err(error) => return Err(error),
            };
            self.session.credentials.check_bytes(&response.body)?;
            // Check safety and consistency even when the endpoint refuses the snapshot.
            if let Ok(value) = serde_json::from_slice::<Value>(&response.body) {
                self.session.credentials.check_json(&value)?;
                privacy(&value)?;
                check_microversion(&value, &self.microversion)?;
            }
            if response.status != 200 {
                return Ok(self.snapshot_unavailable(Some(response.status)));
            }
            response.body
        };
        self.session.credentials.check_bytes(&bytes)?;
        let reply: Value = match serde_json::from_slice(&bytes) {
            Ok(reply) => reply,
            Err(_) => return Ok(self.snapshot_unavailable(None)),
        };
        self.session.credentials.check_json(&reply)?;
        privacy(&reply)?;
        check_microversion(&reply, &self.microversion)?;
        let Some(result) = reply.get("result") else {
            return Ok(self.snapshot_unavailable(None));
        };
        let snapshot = match decode_fs_value(result, 0) {
            Ok(snapshot) => snapshot,
            Err(_) => return Ok(self.snapshot_unavailable(None)),
        };
        privacy(&snapshot)?;
        self.session.credentials.check_json(&snapshot)?;
        if snapshot.get("schemaVersion").and_then(Value::as_f64) != Some(1.0)
            || snapshot
                .get("entityIds")
                .and_then(Value::as_array)
                .is_none()
        {
            return Ok(self.snapshot_unavailable(None));
        }
        if snapshot
            .get("entityIds")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| !id.is_string()))
        {
            return Ok(self.snapshot_unavailable(None));
        }
        self.cache_response(&cache, &bytes)?;
        self.add(format!("{prefix}/featurescript.json"), bytes)?;
        Ok(Some(snapshot))
    }
    fn snapshot_unavailable(&mut self, status: Option<u16>) -> Option<Value> {
        let reason = status
            .map(|status| format!(" (HTTP {status})"))
            .unwrap_or_default();
        self.notes.push(format!("Onshape did not run the FeatureScript snapshot{reason}, so this bundle uses rollback captures and the separate variables and sketches replies instead; the design still converts."));
        None
    }
    fn raw(
        &mut self,
        path: &str,
        query: &str,
        name: String,
        optional: bool,
    ) -> Result<Option<Value>> {
        let Some(bytes) = self.get(path, query, optional)? else {
            return Ok(None);
        };
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|_| response_error(Call::from_path(path), Problem::NotJson(Body::Cached)))?;
        privacy(&value)?;
        let kind = if path.contains("/w/") {
            "w"
        } else {
            self.content_kind
        };
        self.add(name.clone(), bytes)?;
        self.record_source(&name, kind);
        Ok(Some(value))
    }
}

fn check_source(credentials: &Auth<'_>, source: &DocumentUrl) -> Result<()> {
    if let Auth::ApiKeys(keys) = credentials {
        check_key_host(keys.host(), &source.host)?;
    }
    id(&source.document)?;
    id(&source.version)?;
    id(&source.element)?;
    for identifier in [&source.document, &source.version, &source.element] {
        credentials.check_bytes(identifier.as_bytes())?;
    }
    if !matches!(source.kind.as_str(), "w" | "v") {
        return Err(Error::new(
            ErrorKind::Url,
            "Choose an Onshape workspace or version URL.",
        ));
    }
    Ok(())
}

/// The microversion to fetch, and the private folder for this account's cache. A workspace
/// must be resolved again: caching its mutable head would return stale geometry. Versions are
/// immutable, so their resolution may safely be reused without any API call.
fn resolve<C: HttpClient>(
    session: &mut Session<'_, C>,
    source: &DocumentUrl,
    cache: &Path,
) -> Result<(PathBuf, String)> {
    let scope = source.cache_scope(cache, &session.credentials.scope());
    private_dir(&scope)?;
    let resolution = scope.join(format!(
        "{}-{}-{}-resolution.json",
        source.document, source.kind, source.version
    ));
    // A workspace fetch that stopped before it finished (call limit, network, a restart)
    // carries on at the microversion it started from, so its saved replies all still apply.
    // The closing microversion check then proves the workspace never moved, or starts over.
    let unfinished = unfinished_path(&scope, source);
    let mid = if source.kind == "v" && resolution.exists() {
        String::from_utf8(read_bounded(&resolution, 128)?).map_err(|_| {
            response_error(
                Call::Features,
                Problem::Shape("cached microversion unexpected"),
            )
        })?
    } else if source.kind == "w" && unfinished.exists() {
        String::from_utf8(read_bounded(&unfinished, 128)?).map_err(|_| {
            response_error(
                Call::Features,
                Problem::Shape("cached microversion unexpected"),
            )
        })?
    } else {
        let mid = resolve_features(session, source, &scope)?;
        if source.kind == "v" {
            private_write(&resolution, mid.as_bytes())?;
        }
        mid
    };
    Ok((
        scope,
        id(&mid).map_err(|_| {
            response_error(
                Call::Features,
                Problem::Shape("cached microversion unexpected"),
            )
        })?,
    ))
}

const FEATURES_QUERY: &str = "rollbackBarIndex=-1&includeGeometryIds=true&noSketchGeometry=false";

// Resolve and save the first feature reply under its immutable identity. A workspace
// reply must never be reused as a head lookup on a later completed fetch.
fn resolve_features<C: HttpClient>(
    session: &mut Session<'_, C>,
    source: &DocumentUrl,
    scope: &Path,
) -> Result<String> {
    let path = format!(
        "{API}/partstudios/d/{}/{}/{}/e/{}/features",
        source.document, source.kind, source.version, source.element
    );
    let response = session.request("GET", &path, FEATURES_QUERY, &[])?;
    if matches!(response.status, 400 | 404) {
        let mid = current_microversion(session, source)?;
        let kind = if source.kind == "v" { "v" } else { "m" };
        let pinned = if source.kind == "v" {
            source.version.as_str()
        } else {
            &mid
        };
        let path = format!(
            "{API}/partstudios/d/{}/{kind}/{pinned}/e/{}/features",
            source.document, source.element
        );
        let mut fetcher = Fetcher::new(session, scope, source, &mid, kind);
        let absent = fetcher
            .cache_file(&path, FEATURES_QUERY)
            .with_extension("absent");
        fetcher.cache_response(&absent, b"")?;
        return Ok(mid);
    }
    if response.status != 200 {
        return Err(response_error(
            Call::Features,
            Problem::Status(response.status, Body::of(&response)),
        ));
    }
    session.credentials.check_bytes(&response.body)?;
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| response_error(Call::Features, Problem::NotJson(Body::of(&response))))?;
    session.credentials.check_json(&value)?;
    privacy(&value)?;
    let mid = value
        .get("sourceMicroversion")
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("theId").and_then(Value::as_str))
        })
        .ok_or_else(|| {
            response_error(
                Call::Features,
                Problem::Shape("source microversion missing or unexpected"),
            )
        })?;
    let mid = id(mid).map_err(|_| {
        response_error(
            Call::Features,
            Problem::Shape("source microversion missing or unexpected"),
        )
    })?;
    check_microversion(&value, &mid)?;
    let kind = if source.kind == "v" { "v" } else { "m" };
    let pinned = if source.kind == "v" {
        source.version.as_str()
    } else {
        &mid
    };
    let path = format!(
        "{API}/partstudios/d/{}/{kind}/{pinned}/e/{}/features",
        source.document, source.element
    );
    let mut fetcher = Fetcher::new(session, scope, source, &mid, kind);
    let file = fetcher.cache_file(&path, FEATURES_QUERY);
    fetcher.cache_response(&file, &response.body)?;
    Ok(mid)
}

/// Where a workspace fetch records the microversion it started from until it finishes.
fn unfinished_path(scope: &Path, source: &DocumentUrl) -> PathBuf {
    scope.join(format!(
        "{}-w-{}-{}-unfinished.json",
        source.document, source.version, source.element
    ))
}

fn fetch_inner<C: HttpClient>(
    session: &mut Session<'_, C>,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    known: Option<&str>,
) -> Result<FetchReport> {
    let (scope, mid) = match known {
        Some(mid) => {
            let scope = source.cache_scope(cache, &session.credentials.scope());
            private_dir(&scope)?;
            (scope, mid.to_owned())
        }
        None => resolve(session, source, cache)?,
    };
    let mut mid = mid;
    let unfinished = unfinished_path(&scope, source);
    let mut hits = 0;
    for attempt in 0..2 {
        if source.kind == "w" {
            private_write(&unfinished, mid.as_bytes())?;
        }
        let captured = capture(
            session,
            source,
            output,
            &scope,
            &mid,
            &mut hits,
            &BTreeSet::from([(
                source.document.clone(),
                source.version.clone(),
                source.element.clone(),
            )]),
        )?;
        match captured {
            Capture::Complete(report) => {
                remove_if_present(&unfinished)?;
                return Ok(report);
            }
            Capture::Changed(current) => {
                if attempt == 1 {
                    remove_if_present(&unfinished)?;
                    return Err(changed_error());
                }
                mid = current;
            }
        }
    }
    remove_if_present(&unfinished)?;
    Err(changed_error())
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io_error(error)),
        _ => Ok(()),
    }
}

fn changed_error() -> Error {
    Error::new(
        ErrorKind::Changed,
        "the document changed while fetching; try again, or use a version link",
    )
}

fn current_microversion<C: HttpClient>(
    session: &mut Session<'_, C>,
    source: &DocumentUrl,
) -> Result<String> {
    let path = format!(
        "{API}/documents/d/{}/{}/{}/currentmicroversion",
        source.document, source.kind, source.version
    );
    let response = session.request("GET", &path, "", &[])?;
    if response.status != 200 {
        return Err(response_error(
            Call::Document,
            Problem::Status(response.status, Body::of(&response)),
        ));
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| response_error(Call::Document, Problem::NotJson(Body::of(&response))))?;
    session.credentials.check_json(&value)?;
    id(value
        .get("microversion")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            response_error(
                Call::Document,
                Problem::Shape("microversion missing or unexpected"),
            )
        })?)
    .map_err(|_| {
        response_error(
            Call::Document,
            Problem::Shape("microversion missing or unexpected"),
        )
    })
}

fn linked_tab<'a>(tabs: &'a [Value], element: &str) -> Result<&'a Value> {
    tabs.iter()
        .find(|tab| tab.get("id").and_then(Value::as_str) == Some(element))
        .ok_or_else(|| {
            response_error(
                Call::Elements,
                Problem::Shape("element not in the document's tab list"),
            )
        })
}

fn fetch_tabs<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    source: &DocumentUrl,
    kind: &str,
    revision: &str,
) -> Result<Vec<Value>> {
    let value = fetcher.json(
        &format!(
            "{API}/documents/d/{}/{kind}/{revision}/elements",
            source.document
        ),
        "",
    )?;
    let tabs = value
        .as_array()
        .ok_or_else(|| response_error(Call::Elements, Problem::Shape("tab list not an array")))?;
    if tabs.len() > 10000 {
        return Err(Error::new(
            ErrorKind::Limit,
            "The Onshape document has too many tabs; fetch a smaller document.",
        ));
    }
    Ok(tabs.clone())
}

#[allow(clippy::too_many_arguments)]
fn capture<C: HttpClient>(
    session: &mut Session<'_, C>,
    source: &DocumentUrl,
    output: &Path,
    scope: &Path,
    mid: &str,
    hits: &mut u32,
    ancestry: &BTreeSet<(String, String, String)>,
) -> Result<Capture> {
    let content_kind = if source.kind == "v" { "v" } else { "m" };
    let content_id = if source.kind == "v" {
        source.version.as_str()
    } else {
        mid
    };
    let mut fetcher = Fetcher::new(session, scope, source, mid, content_kind);
    let root_path = format!(
        "{API}/partstudios/d/{}/{content_kind}/{content_id}/e/{}/features",
        source.document, source.element
    );
    let root_is_studio = fetcher.get(&root_path, FEATURES_QUERY, true)?.is_some();
    let name = document_name(&mut fetcher, source)?;
    let mut tabs = if root_is_studio {
        vec![json!({"id":source.element,"elementType":"PARTSTUDIO","name":""})]
    } else {
        fetch_tabs(&mut fetcher, source, content_kind, content_id)?
    };
    let mut queue = VecDeque::from([source.element.clone()]);
    let mut queued = BTreeSet::from([source.element.clone()]);
    let mut title = None;
    let mut assembly_step_note = None;
    let mut root_is_assembly = false;
    let mut visited = BTreeSet::new();
    let mut elements = Vec::new();
    let mut external = BTreeSet::new();
    while let Some(eid) = queue.pop_front() {
        if !visited.insert(eid.clone()) {
            continue;
        }
        if visited.len() > MAX_ELEMENTS {
            return Err(Error::new(
                ErrorKind::Limit,
                "The Onshape assembly references too many elements; fetch a smaller assembly.",
            ));
        }
        if !tabs
            .iter()
            .any(|t| t.get("id").and_then(Value::as_str) == Some(&eid))
        {
            tabs = fetch_tabs(&mut fetcher, source, content_kind, content_id)?;
        }
        let tab = linked_tab(&tabs, &eid)?;
        let kind = tab
            .get("elementType")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                response_error(
                    Call::Elements,
                    Problem::Shape("tab fields missing or unexpected"),
                )
            })?;
        fetcher.session.allow(http::AUTO_ELEMENT_CALLS);
        let tab_name = tab.get("name").and_then(Value::as_str).ok_or_else(|| {
            response_error(
                Call::Assembly,
                Problem::Shape("tab fields missing or unexpected"),
            )
        })?;
        if visited.len() == 1 {
            title = bundle_title(&name, Some(tab_name));
            if let (Some(title), Some(progress)) = (&title, fetcher.session.progress.as_mut()) {
                progress.named(title);
            }
        }
        let mut paths = BTreeMap::new();
        match kind {
            "PARTSTUDIO" => {
                let base = format!(
                    "{API}/partstudios/d/{}/{content_kind}/{content_id}/e/{eid}",
                    source.document
                );
                let prefix = format!("partstudios/{eid}");
                let file = format!("{prefix}/features.json");
                let features = fetcher
                    .raw(
                        &format!("{base}/features"),
                        FEATURES_QUERY,
                        file.clone(),
                        false,
                    )?
                    .ok_or_else(|| {
                        response_error(
                            Call::Assembly,
                            Problem::Shape("tab fields missing or unexpected"),
                        )
                    })?;
                paths.insert("features", file);
                let list = features
                    .get("features")
                    .and_then(Value::as_array)
                    .ok_or_else(|| {
                        response_error(
                            Call::Assembly,
                            Problem::Shape("tab fields missing or unexpected"),
                        )
                    })?;
                if list.len() > 10000 {
                    return Err(Error::new(
                        ErrorKind::Limit,
                        "The Onshape Part Studio has too many features; fetch a smaller element.",
                    ));
                }
                derived::capture_references(&mut fetcher, list, scope, ancestry)?;
                let snapshot = fetcher.featurescript(&base, &prefix, list)?;
                let final_ids: Option<BTreeSet<String>> = snapshot.as_ref().map(|snapshot| {
                    paths.insert("featurescript", format!("{prefix}/featurescript.json"));
                    snapshot
                        .get("entityIds")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                });
                let mut wanted = BTreeSet::new();
                for (i, feature) in list.iter().enumerate() {
                    if feature.get("suppressed").and_then(Value::as_bool) != Some(true)
                        && match &final_ids {
                            Some(ids) => missing_selection(feature, ids, 0)?,
                            None => needs_topology(feature, 0)?,
                        }
                    {
                        wanted.insert(i);
                    }
                }
                if final_ids.is_none() {
                    // Before/after parts identify the part made by each feature.
                    for i in part_creators(list) {
                        wanted.insert(i);
                        wanted.insert(i.saturating_add(1));
                    }
                    if ancestry.len() > 1 {
                        wanted.insert(list.len());
                    }
                }
                let configuration_path = format!(
                    "{API}/elements/d/{}/{content_kind}/{content_id}/e/{eid}/configuration",
                    source.document
                );
                let variables_path = format!(
                    "{API}/variables/d/{}/{}/{}/e/{eid}/variables",
                    source.document, source.kind, source.version
                );
                const VARIABLES_QUERY: &str = "includeValuesAndReferencedVariables=true";
                fetcher.session.allow(
                    u32::try_from(wanted.len())
                        .unwrap_or(u32::MAX)
                        .saturating_add(if final_ids.is_none() { 3 } else { 0 }),
                );
                // Count only requests still missing from this pinned capture. Export job
                // state survives a stop, so its remaining poll/download calls count once.
                let mut remaining = 0u32;
                for i in &wanted {
                    remaining = remaining.saturating_add(fetcher.missing(
                        &format!("{base}/bodydetails"),
                        &bodydetails_query(*i, list.len()),
                    ));
                }
                if final_ids.is_none() {
                    remaining = remaining.saturating_add(fetcher.missing(&configuration_path, ""));
                    remaining =
                        remaining.saturating_add(fetcher.missing(&variables_path, VARIABLES_QUERY));
                    remaining =
                        remaining.saturating_add(fetcher.missing(&format!("{base}/sketches"), ""));
                }
                if !sketch_only(list) {
                    remaining = remaining.saturating_add(fetcher.step_calls_missing(source, &eid)?);
                }
                remaining = remaining.saturating_add(u32::from(source.kind == "w"));
                fetcher.session.needed = Some(fetcher.session.calls.saturating_add(remaining));
                let mut indices = Vec::new();
                for i in wanted {
                    let file = format!("{prefix}/bodydetails/{i}.json");
                    fetcher.raw(
                        &format!("{base}/bodydetails"),
                        &bodydetails_query(i, list.len()),
                        file,
                        false,
                    )?;
                    indices.push(i);
                }
                let index = format!("{prefix}/bodydetails/index.json");
                fetcher.add(
                    index.clone(),
                    serde_json::to_vec(&indices).map_err(|_| {
                        response_error(
                            Call::Assembly,
                            Problem::Shape("tab fields missing or unexpected"),
                        )
                    })?,
                )?;
                paths.insert("bodydetails", index);
                if final_ids.is_none() {
                    let config = format!("{prefix}/configuration.json");
                    if fetcher
                        .raw(&configuration_path, "", config.clone(), true)?
                        .is_some()
                    {
                        paths.insert("configuration", config);
                    }
                    let variables = format!("{prefix}/variables.json");
                    if fetcher
                        .raw(&variables_path, VARIABLES_QUERY, variables.clone(), true)?
                        .is_some()
                    {
                        paths.insert("variables", variables);
                    }
                }
                if !sketch_only(list) {
                    let step = format!("{prefix}/export.step");
                    fetcher.export_step(source, &eid, &step)?;
                    paths.insert("step", step);
                }
                if final_ids.is_none() {
                    let sketches = format!("{prefix}/sketches.json");
                    fetcher.raw(&format!("{base}/sketches"), "", sketches.clone(), false)?;
                    paths.insert("sketches", sketches);
                }
            }
            "ASSEMBLY" => {
                root_is_assembly |= eid == source.element;
                let base = format!(
                    "{API}/assemblies/d/{}/{content_kind}/{content_id}/e/{eid}",
                    source.document
                );
                let definition = format!("assemblies/{eid}/definition.json");
                let data = fetcher
                    .raw(
                        &base,
                        "includeMateFeatures=true&includeMateConnectors=true",
                        definition.clone(),
                        false,
                    )?
                    .ok_or_else(|| {
                        response_error(
                            Call::Assembly,
                            Problem::Shape("tab fields missing or unexpected"),
                        )
                    })?;
                paths.insert("definition", definition);
                let file = format!("assemblies/{eid}/features.json");
                fetcher.raw(&format!("{base}/features"), "", file.clone(), false)?;
                paths.insert("features", file);
                let mut targets = Targets {
                    queue: &mut queue,
                    queued: &mut queued,
                };
                references(&data, &source.document, mid, &mut targets, &mut external, 0)?;
            }
            _ => return Err(Error::new(
                ErrorKind::Unsupported,
                "This Onshape tab is not supported yet; choose a Part Studio or assembly element.",
            )),
        }
        elements.push(json!({"id": eid, "name": tab_name, "type": kind, "files": paths}));
    }
    if root_is_assembly && fetcher.session.assembly_step {
        // Preserve the final workspace consistency check even when optional polling
        // reaches the call ceiling.
        let ceiling = fetcher.session.max_calls;
        if source.kind == "w" {
            fetcher.session.max_calls = ceiling.saturating_sub(1);
        }
        if let Err(error) = fetcher.export_assembly_step(source, &source.element, "assembly.step") {
            assembly_step_note = Some(format!(
                "The assembly STEP could not be fetched: {}. Bundle conversion is still available.",
                error.message
            ));
        }
        fetcher.session.max_calls = ceiling;
    }
    // Keep the final workspace consistency check's call.
    let reserve = u32::from(source.kind == "w");
    fetcher.session.max_calls = fetcher.session.max_calls.saturating_sub(reserve);
    let fetched = fetch_external(&mut fetcher, source, &external);
    fetcher.session.max_calls = fetcher.session.max_calls.saturating_add(reserve);
    let fetched = fetched?;
    if source.kind == "w" {
        let final_mid = current_microversion(fetcher.session, source)?;
        let workspace = fetcher.cache.join("w");
        if final_mid != mid || fetcher.skew {
            // Some workspace replies may postdate the change; none of them can be trusted.
            if workspace.exists() {
                std::fs::remove_dir_all(&workspace).map_err(io_error)?;
            }
            return Ok(Capture::Changed(final_mid));
        }
    }
    *hits += fetcher.hits;
    fetcher.record_source("manifest.json", content_kind);
    let mut notes = external_notes(&external.difference(&fetched).cloned().collect());
    notes.extend(fetcher.notes.iter().cloned());
    let external_rows: Vec<_> = external
        .iter()
        .cloned()
        .enumerate()
        .map(|(n, entry)| {
            let present = fetched.contains(&entry);
            let mut row = external_row(entry);
            if present {
                if let Some(map) = row.as_object_mut() {
                    map.insert("fetched".into(), json!(format!("external/{n}")));
                }
            }
            row
        })
        .collect();
    let mut manifest = json!({"schema": "dutchman.onshape-bundle/1", "fetched_at": timestamp(fetcher.session.client.now()), "fetcher": format!("dutchman {}", crate::BUILD_VERSION), "api_version": "v17", "document": {"id": source.document, "name": name, "workspace_or_version": source.kind, "wvid": source.version, "microversion": mid}, "root_element": source.element, "elements": elements, "external": external_rows, "calls": fetcher.session.calls, "consistent": true, "file_sources": fetcher.file_sources});
    if !fetched.is_empty() {
        if let Some(map) = manifest.as_object_mut() {
            map.insert("external_format".into(), json!(1));
        }
    }
    if !fetcher.errors.is_empty() {
        if let Some(map) = manifest.as_object_mut() {
            map.insert("errors".into(), Value::Array(fetcher.errors.clone()));
        }
    }
    privacy(&manifest)?;
    fetcher.add(
        "manifest.json".into(),
        serde_json::to_vec_pretty(&manifest).map_err(|_| {
            response_error(
                Call::Assembly,
                Problem::Shape("tab fields missing or unexpected"),
            )
        })?,
    )?;
    write_bundle(output, &fetcher.files)?;
    let mut assembly_step = None;
    if let Some(bytes) = fetcher.files.get("assembly.step") {
        let target = output.with_extension("step");
        if target.exists() {
            assembly_step_note = Some("The assembly STEP was kept in the bundle; the STEP beside it already exists. Use Save STEP to choose where to save it.".into());
        } else if let Err(error) = write_attachment(&target, bytes) {
            assembly_step_note = Some(format!(
                "The assembly STEP was kept in the bundle but could not be saved beside it: {}.",
                error.message
            ));
        } else {
            assembly_step = Some(target);
        }
    }
    Ok(Capture::Complete(FetchReport {
        notes,
        assembly_step_note,
        assembly_step,
        output: output.into(),
        title,
        microversion: mid.into(),
        calls: fetcher.session.calls,
        cache_hits: *hits,
    }))
}

impl<'a, 'b, C: HttpClient> Fetcher<'a, 'b, C> {
    fn new(
        session: &'a mut Session<'b, C>,
        scope: &Path,
        source: &DocumentUrl,
        mid: &str,
        content_kind: &'static str,
    ) -> Self {
        Self {
            session,
            cache: scope.join(&source.document).join(mid),
            microversion: mid.into(),
            content_kind,
            file_sources: BTreeMap::new(),
            skew: false,
            hits: 0,
            files: BTreeMap::new(),
            total: 0,
            notes: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Whether a reply is already cached, so reading it costs no call.
    fn is_cached(&self, path: &str, query: &str) -> bool {
        self.missing(path, query) == 0
    }
}

/// The document's name, from the cache when it is there and otherwise from one call.
fn document_name<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    source: &DocumentUrl,
) -> Result<String> {
    private_dir(&fetcher.cache)?;
    let document_path = fetcher.cache.join("document-name.json");
    if document_path.exists() {
        return serde_json::from_slice(&read_bounded(&document_path, MAX_RESPONSE)?).map_err(
            |_| {
                response_error(
                    Call::Document,
                    Problem::Shape("document name missing or unexpected"),
                )
            },
        );
    }
    let response = fetcher.session.request(
        "GET",
        &format!("{API}/documents/{}", source.document),
        "",
        &[],
    )?;
    if response.status != 200 {
        return Err(response_error(
            Call::Document,
            Problem::Status(response.status, Body::of(&response)),
        ));
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| response_error(Call::Document, Problem::NotJson(Body::of(&response))))?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            response_error(
                Call::Document,
                Problem::Shape("document name missing or unexpected"),
            )
        })?
        .to_owned();
    fetcher.session.credentials.check_bytes(name.as_bytes())?;
    let bytes = serde_json::to_vec(&name).map_err(|_| {
        response_error(
            Call::Document,
            Problem::Shape("document name missing or unexpected"),
        )
    })?;
    fetcher.session.credentials.check_bytes(&bytes)?;
    private_write(&document_path, &bytes)?;
    Ok(name)
}

/// Calls a STEP export usually takes: the request, one poll, and the download.
const STEP_CALLS: u32 = 3;

/// The body-detail query for the state before feature `index`; past the last feature is
/// the final state, which -1 asks for.
fn bodydetails_query(index: usize, features: usize) -> String {
    let bar = if index >= features {
        "-1".to_owned()
    } else {
        index.to_string()
    };
    format!("rollbackBarIndex={bar}&includeGeometricData=true")
}

fn check_microversion(value: &Value, expected: &str) -> Result<()> {
    if value.get("microversionSkew").and_then(Value::as_bool) == Some(true)
        || value.get("isComplete").and_then(Value::as_bool) == Some(false)
    {
        return Err(response_error(
            Call::Other,
            Problem::Shape("microversion shape unexpected"),
        ));
    }
    for field in ["sourceMicroversion", "microversionId"] {
        if let Some(version) = value.get(field) {
            let actual = version
                .as_str()
                .or_else(|| version.get("theId").and_then(Value::as_str));
            if actual != Some(expected) {
                return Err(response_error(
                    Call::Other,
                    Problem::Shape("microversion shape unexpected"),
                ));
            }
        }
    }
    Ok(())
}

// Known non-body features can be captured without asking the export service
// to translate a Part Studio with no bodies. Unknown features still need STEP.
fn sketch_only(features: &[Value]) -> bool {
    !features.is_empty()
        && features.iter().all(|feature| {
            feature.get("suppressed").and_then(Value::as_bool) == Some(true)
                || feature.get("parentSuppressed").and_then(Value::as_bool) == Some(true)
                || matches!(
                    feature.get("featureType").and_then(Value::as_str),
                    Some("newSketch" | "assignVariable")
                )
        })
}

/// The ordinals of the unsuppressed features that make new parts.
fn part_creators(features: &[Value]) -> Vec<usize> {
    features
        .iter()
        .enumerate()
        .filter(|(_, feature)| {
            feature.get("suppressed").and_then(Value::as_bool) != Some(true)
                && matches!(
                    feature.get("featureType").and_then(Value::as_str),
                    Some("extrude" | "revolve" | "derived" | "importDerived")
                )
                && (matches!(
                    feature.get("featureType").and_then(Value::as_str),
                    Some("derived" | "importDerived")
                ) || feature
                    .get("parameters")
                    .and_then(Value::as_array)
                    .is_some_and(|parameters| {
                        parameters.iter().any(|p| {
                            p.get("parameterId").and_then(Value::as_str) == Some("operationType")
                                && p.get("value").and_then(Value::as_str) == Some("NEW")
                        })
                    }))
        })
        .map(|(i, _)| i)
        .collect()
}

/// FeatureScript REST values carry typed maps as key/value entries.
fn decode_fs_value(value: &Value, depth: usize) -> Result<Value> {
    if depth > 100 {
        return Err(response_error(
            Call::Featurescript,
            Problem::Shape("snapshot value shape unexpected"),
        ));
    }
    let kind = value
        .get("typeName")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            response_error(
                Call::Featurescript,
                Problem::Shape("snapshot value shape unexpected"),
            )
        })?;
    if kind == "undefined" {
        return Ok(Value::Null);
    }
    let inner = value.get("value").ok_or_else(|| {
        response_error(
            Call::Featurescript,
            Problem::Shape("snapshot value shape unexpected"),
        )
    })?;
    match kind {
        "Map" => {
            let mut map = serde_json::Map::new();
            for entry in inner.as_array().ok_or_else(|| {
                response_error(
                    Call::Featurescript,
                    Problem::Shape("snapshot value shape unexpected"),
                )
            })? {
                let key = decode_fs_value(
                    entry.get("key").ok_or_else(|| {
                        response_error(
                            Call::Featurescript,
                            Problem::Shape("snapshot value shape unexpected"),
                        )
                    })?,
                    depth + 1,
                )?;
                map.insert(
                    key.as_str()
                        .ok_or_else(|| {
                            response_error(
                                Call::Featurescript,
                                Problem::Shape("snapshot value shape unexpected"),
                            )
                        })?
                        .to_owned(),
                    decode_fs_value(
                        entry.get("value").ok_or_else(|| {
                            response_error(
                                Call::Featurescript,
                                Problem::Shape("snapshot value shape unexpected"),
                            )
                        })?,
                        depth + 1,
                    )?,
                );
            }
            Ok(Value::Object(map))
        }
        "Array" => inner
            .as_array()
            .ok_or_else(|| {
                response_error(
                    Call::Featurescript,
                    Problem::Shape("snapshot value shape unexpected"),
                )
            })?
            .iter()
            .map(|v| decode_fs_value(v, depth + 1))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array),
        // Geometry and unit-bearing values stay typed in the raw bundle member.
        _ => Ok(inner.clone()),
    }
}

fn needs_topology(value: &Value, depth: usize) -> Result<bool> {
    if depth > 100 {
        return Err(response_error(
            Call::Other,
            Problem::Shape("selection shape unexpected"),
        ));
    }
    match value {
        Value::Object(map) => {
            let query = map
                .get("btType")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if query.contains("Query") && !query.contains("Parameter") && !query.contains("Sketch")
            {
                return Ok(true);
            }
            for child in map.values() {
                if needs_topology(child, depth + 1)? {
                    return Ok(true);
                }
            }
        }
        Value::Array(list) => {
            for child in list {
                if needs_topology(child, depth + 1)? {
                    return Ok(true);
                }
            }
        }
        _ => {}
    }
    Ok(false)
}

/// Unknown query forms keep their rollback snapshot; only proven final IDs skip it.
fn missing_selection(value: &Value, final_ids: &BTreeSet<String>, depth: usize) -> Result<bool> {
    if depth > 100 {
        return Err(response_error(
            Call::Other,
            Problem::Shape("selection IDs shape unexpected"),
        ));
    }
    match value {
        Value::Object(map) => {
            if let Some(ids) = map.get("deterministicIds") {
                let ids = ids.as_array().ok_or_else(|| {
                    response_error(
                        Call::Other,
                        Problem::Shape("selection IDs shape unexpected"),
                    )
                })?;
                for id in ids {
                    if !final_ids.contains(id.as_str().ok_or_else(|| {
                        response_error(
                            Call::Other,
                            Problem::Shape("selection IDs shape unexpected"),
                        )
                    })?) {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            let kind = map
                .get("btType")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if kind.contains("Query") && !kind.contains("Parameter") && !kind.contains("Sketch") {
                return Ok(true);
            }
            for child in map.values() {
                if missing_selection(child, final_ids, depth + 1)? {
                    return Ok(true);
                }
            }
        }
        Value::Array(values) => {
            for child in values {
                if missing_selection(child, final_ids, depth + 1)? {
                    return Ok(true);
                }
            }
        }
        _ => {}
    }
    Ok(false)
}

#[cfg(test)]
mod external_configuration_tests {
    use super::*;
    #[test]
    fn external_geometry_reads_exports_and_caps() {
        #[derive(Clone, Copy, PartialEq)]
        enum Fault {
            None,
            Missing,
            Denied,
            ExportRefused,
            TranslationFailed,
        }
        struct Mock {
            fault: Fault,
            calls: usize,
        }
        impl HttpClient for Mock {
            fn send(&mut self, request: &Request) -> Result<Response> {
                self.calls += 1;
                let mut status = 200;
                let body = if request.path.ends_with("/sketches") {
                    assert_eq!(request.query, "configuration=configured");
                    b"{\"sketches\":[]}".to_vec()
                } else if request.path.ends_with("/features") {
                    assert!(request.query.starts_with("configuration="));
                    match self.fault {
                        Fault::Missing => status = 404,
                        Fault::Denied => status = 403,
                        _ => {}
                    }
                    b"{\"features\":[]}".to_vec()
                } else if request.path.ends_with("/bodydetails") {
                    b"{\"bodies\":[]}".to_vec()
                } else if request.method == "POST" {
                    let body: Value = serde_json::from_slice(&request.body).unwrap();
                    assert_eq!(body["configuration"], "configured");
                    assert!(request.path.contains("/v/"));
                    match self.fault {
                        Fault::ExportRefused => {
                            status = 403;
                            b"{}".to_vec()
                        }
                        Fault::TranslationFailed => b"{\"requestState\":\"FAILED\"}".to_vec(),
                        _ => {
                            b"{\"requestState\":\"DONE\",\"resultExternalDataIds\":[\"synthetic\"]}"
                                .to_vec()
                        }
                    }
                } else {
                    b"ISO-10303-21;".to_vec()
                };
                Ok(Response {
                    status,
                    headers: BTreeMap::new(),
                    body,
                })
            }
        }
        for fault in [
            Fault::None,
            Fault::Missing,
            Fault::Denied,
            Fault::ExportRefused,
            Fault::TranslationFailed,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let credentials =
                Credentials::new("testACCESS123456".into(), "testSECRET567890".into()).unwrap();
            let mut client = Mock { fault, calls: 0 };
            let source = DocumentUrl {
                host: DEFAULT_HOST.into(),
                document: "1".repeat(24),
                kind: "v".into(),
                version: "2".repeat(24),
                element: "3".repeat(24),
            };
            let mut session = Session {
                assembly_step: false,
                origin: source.api_base(),
                client: &mut client,
                credentials: Auth::ApiKeys(&credentials),
                calls: 0,
                max_calls: 1000,
                auto: false,
                progress: None,
                needed: None,
            };
            let mut fetcher =
                Fetcher::new(&mut session, directory.path(), &source, "synthetic", "v");
            let entries: BTreeSet<_> = (0..101)
                .map(|n| {
                    (
                        "4".repeat(24),
                        format!("{n:024x}"),
                        None,
                        Some("5".repeat(24)),
                        "configured".into(),
                    )
                })
                .collect();
            let fetched = fetch_external(&mut fetcher, &source, &entries).unwrap();
            assert_eq!(fetched.len(), if fault == Fault::None { 100 } else { 0 });
            assert_eq!(fetcher.files.len(), fetched.len() * 4);
            assert_eq!(
                external_notes(&entries.difference(&fetched).cloned().collect()).len(),
                1
            );
        }
    }

    /// Answers the calls for invented external parts; `refused` names a configuration
    /// whose sketches are denied.
    struct Linked {
        refused: &'static str,
        sent: Vec<(String, String)>,
    }
    impl HttpClient for Linked {
        fn send(&mut self, request: &Request) -> Result<Response> {
            self.sent
                .push((request.path.clone(), request.query.clone()));
            let mut status = 200;
            let body = if request.path.ends_with("/sketches") {
                if request.query == self.refused {
                    status = 403;
                }
                if self.refused == "allowance" {
                    status = 402;
                }
                b"{\"sketches\":[]}".to_vec()
            } else if request.path.ends_with("/features") {
                b"{\"features\":[]}".to_vec()
            } else if request.path.ends_with("/bodydetails") {
                b"{\"bodies\":[]}".to_vec()
            } else if request.method == "POST" {
                b"{\"requestState\":\"DONE\",\"resultExternalDataIds\":[\"synthetic\"]}".to_vec()
            } else {
                b"ISO-10303-21;".to_vec()
            };
            Ok(Response {
                status,
                headers: BTreeMap::new(),
                body,
            })
        }
    }

    struct LinkedFetch {
        sketches: Vec<String>,
        errors: Vec<Value>,
        notes: Vec<String>,
        /// The sketch requests sent, as (path, query).
        sent: Vec<(String, String)>,
    }

    /// Fetches entries of one part given as (microversion, configuration).
    fn fetch_linked(
        entries: &[(Option<&str>, &str)],
        refused: &'static str,
        max_calls: u32,
    ) -> LinkedFetch {
        let directory = tempfile::tempdir().unwrap();
        let credentials =
            Credentials::new("testACCESS123456".into(), "testSECRET567890".into()).unwrap();
        let mut client = Linked {
            refused,
            sent: Vec::new(),
        };
        let source = DocumentUrl {
            host: DEFAULT_HOST.into(),
            document: "1".repeat(24),
            kind: "v".into(),
            version: "2".repeat(24),
            element: "3".repeat(24),
        };
        let mut session = Session {
            assembly_step: false,
            origin: source.api_base(),
            client: &mut client,
            credentials: Auth::ApiKeys(&credentials),
            calls: 0,
            max_calls,
            auto: false,
            progress: None,
            needed: None,
        };
        let mut fetcher = Fetcher::new(&mut session, directory.path(), &source, "synthetic", "v");
        let entries: BTreeSet<ExternalReference> = entries
            .iter()
            .map(|(microversion, configuration)| {
                (
                    "4".repeat(24),
                    "6".repeat(24),
                    microversion.map(str::to_owned),
                    Some("5".repeat(24)),
                    (*configuration).to_owned(),
                )
            })
            .collect();
        let fetched = fetch_external(&mut fetcher, &source, &entries).unwrap();
        assert_eq!(fetched.len(), entries.len());
        let sketches = fetcher
            .files
            .keys()
            .filter(|name| name.ends_with("/sketches.json"))
            .cloned()
            .collect();
        let (errors, notes) = (fetcher.errors.clone(), fetcher.notes.clone());
        let sent = client
            .sent
            .into_iter()
            .filter(|(path, _)| path.ends_with("/sketches"))
            .collect();
        LinkedFetch {
            sketches,
            errors,
            notes,
            sent,
        }
    }

    #[test]
    fn a_configured_link_has_its_sketches_at_its_version_and_configuration() {
        let got = fetch_linked(&[(None, "Size=big")], "none", 100);
        assert_eq!(got.sketches, ["external/0/sketches.json"]);
        assert!(got.errors.is_empty() && got.notes.is_empty());
        let path = format!(
            "{API}/partstudios/d/{}/v/{}/e/{}/sketches",
            "4".repeat(24),
            "5".repeat(24),
            "6".repeat(24)
        );
        assert_eq!(got.sent, [(path, "configuration=Size%3Dbig".to_owned())]);
    }

    #[test]
    fn two_links_to_one_part_and_configuration_ask_for_its_sketches_once() {
        let got = fetch_linked(&[(None, "one"), (Some("m"), "one")], "none", 100);
        assert_eq!(
            got.sketches,
            ["external/0/sketches.json", "external/1/sketches.json"]
        );
        assert!(got.errors.is_empty());
        assert_eq!(got.sent.len(), 1);
    }

    #[test]
    fn a_refused_sketch_call_is_listed_and_the_other_parts_keep_theirs() {
        let got = fetch_linked(&[(None, "one"), (None, "two")], "configuration=one", 100);
        assert_eq!(got.sketches, ["external/1/sketches.json"]);
        assert_eq!(got.sent.len(), 2);
        assert_eq!(got.errors.len(), 1);
        assert_eq!(got.errors[0]["member"], "external/0/sketches.json");
        assert!(got.errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("HTTP 403"));
        assert_eq!(got.notes.len(), 1);
        assert!(got.notes[0].contains("1 part from other Onshape documents"));
    }

    #[test]
    fn a_call_limit_keeps_the_geometry_and_lists_the_missing_sketches() {
        // Each entry's geometry takes four calls here, and an entry starts only with more
        // than EXTERNAL_CALLS to spare: the eighth leaves six calls for eight sketches.
        let configurations = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let entries = configurations.map(|configuration| (None, configuration));
        let got = fetch_linked(&entries, "none", 7 * 4 + EXTERNAL_CALLS + 1);
        assert_eq!((got.sketches.len(), got.sent.len()), (6, 6));
        assert_eq!(got.errors.len(), 2);
        assert_eq!(got.errors[1]["member"], "external/7/sketches.json");
        assert!(got.errors[1]["message"]
            .as_str()
            .unwrap()
            .contains("call budget reached"));
        assert!(got.notes[0].contains("2 parts from other Onshape documents"));
    }

    #[test]
    fn a_used_up_yearly_allowance_is_asked_once_and_listed_for_every_part() {
        let got = fetch_linked(&[(None, "one"), (None, "two")], "allowance", 100);
        assert!(got.sketches.is_empty());
        assert_eq!((got.sent.len(), got.errors.len()), (1, 2));
    }

    #[test]
    fn configuration_is_part_of_the_external_key() {
        let entry: ExternalReference =
            ("a".into(), "b".into(), None, Some("c".into()), "one".into());
        let mut entries = BTreeSet::from([entry.clone()]);
        entries.insert(entry.clone());
        assert_eq!(entries.len(), 1);
        let mut different = entry;
        different.4 = "two".into();
        entries.insert(different);
        assert_eq!(entries.len(), 2);
        assert_eq!(MAX_EXTERNAL, 100);
    }
}

fn query_component(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn fetch_external<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    source: &DocumentUrl,
    external: &BTreeSet<ExternalReference>,
) -> Result<BTreeSet<ExternalReference>> {
    let mut fetched = BTreeSet::new();
    let mut stored = Vec::new();
    for (n, entry) in external.iter().enumerate() {
        if fetched.len() >= MAX_EXTERNAL {
            break;
        }
        let (document, element, _, version, configuration) = entry;
        let Some(version) = version else {
            continue;
        };
        fetcher
            .session
            .allow(EXTERNAL_CALLS + EXTERNAL_SKETCH_CALLS);
        if fetcher.session.calls.saturating_add(EXTERNAL_CALLS) >= fetcher.session.max_calls {
            break;
        }
        let base = format!("{API}/partstudios/d/{document}/v/{version}/e/{element}");
        let query = format!("configuration={}", query_component(configuration));
        let external_source = DocumentUrl {
            document: document.clone(),
            element: element.clone(),
            kind: "v".into(),
            version: version.clone(),
            host: source.host.clone(),
        };
        let members = match read_external(fetcher, &base, &query, n).and_then(|members| {
            fetcher.export_external_step(
                &external_source,
                &format!("external/{n}/export.step"),
                configuration,
            )?;
            Ok(members)
        }) {
            Ok(members) => members,
            Err(error) if skips_external(error.kind) => continue,
            Err(error) if error.kind == ErrorKind::Budget => break,
            Err(error) => return Err(error),
        };
        for (name, bytes) in members {
            fetcher.add(name.clone(), bytes)?;
            fetcher.record_source(&name, "v");
        }
        fetched.insert(entry.clone());
        stored.push((n, entry));
    }
    // After every entry's geometry, so a call limit costs sketches before bodies.
    fetch_external_sketches(fetcher, &stored)?;
    Ok(fetched)
}

/// The solved sketches of each fetched external entry, at its version and configuration.
/// A reply that cannot be had is listed in the bundle's errors; only a stop fails the fetch.
fn fetch_external_sketches<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    entries: &[(usize, &ExternalReference)],
) -> Result<()> {
    use std::collections::btree_map::Entry;
    let mut replies = BTreeMap::new();
    let mut missing = 0usize;
    // Set once Onshape turns every further call away, so none is spent on the rest.
    let mut closed: Option<String> = None;
    for &(n, (document, element, _, version, configuration)) in entries {
        let Some(version) = version else {
            continue;
        };
        let key = (document, element, version, configuration);
        if let Entry::Vacant(slot) = replies.entry(key) {
            let path = format!("{API}/partstudios/d/{document}/v/{version}/e/{element}/sketches");
            let query = format!("configuration={}", query_component(configuration));
            let reply = match &closed {
                Some(message) => Err(message.clone()),
                None => match read_reply(fetcher, &path, &query) {
                    Ok(bytes) => Ok(bytes),
                    Err(error) if error.kind == ErrorKind::Stopped => return Err(error),
                    Err(error) => {
                        if matches!(error.kind, ErrorKind::YearlyLimit | ErrorKind::Throttle) {
                            closed = Some(error.message.clone());
                        }
                        Err(error.message)
                    }
                },
            };
            slot.insert(reply);
        }
        let name = format!("external/{n}/sketches.json");
        let added = match replies.get(&key) {
            Some(Ok(bytes)) => fetcher
                .add(name.clone(), bytes.clone())
                .map_err(|error| error.message),
            Some(Err(message)) => Err(message.clone()),
            None => continue,
        };
        match added {
            Ok(()) => fetcher.record_source(&name, "v"),
            Err(message) => {
                missing += 1;
                fetcher
                    .errors
                    .push(json!({"member": name, "message": message}));
            }
        }
    }
    if missing > 0 {
        fetcher.notes.push(format!(
            "The solved sketches of {missing} {} from other Onshape documents could not be fetched; the bundle manifest lists why under errors.",
            if missing == 1 { "part" } else { "parts" }
        ));
    }
    Ok(())
}

/// The final features and body details of one external entry, not yet in the bundle.
fn read_external<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    base: &str,
    query: &str,
    n: usize,
) -> Result<Vec<(String, Vec<u8>)>> {
    let mut members = Vec::new();
    for endpoint in ["features", "bodydetails"] {
        let bytes = read_reply(fetcher, &format!("{base}/{endpoint}"), query)?;
        members.push((format!("external/{n}/{endpoint}.json"), bytes));
    }
    Ok(members)
}

/// One checked JSON reply about an external entry, not yet in the bundle.
fn read_reply<C: HttpClient>(
    fetcher: &mut Fetcher<'_, '_, C>,
    path: &str,
    query: &str,
) -> Result<Vec<u8>> {
    let call = Call::from_path(path);
    let response = fetcher.session.request("GET", path, query, &[])?;
    if response.status != 200 {
        return Err(response_error(
            call,
            Problem::Status(response.status, Body::of(&response)),
        ));
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| response_error(call, Problem::NotJson(Body::of(&response))))?;
    fetcher.session.credentials.check_json(&value)?;
    privacy(&value)?;
    Ok(response.body)
}

/// Errors that concern one external entry only: it stays listed without geometry.
fn skips_external(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Auth
            | ErrorKind::Response
            | ErrorKind::Export
            | ErrorKind::Transport
            | ErrorKind::Unsupported
    )
}

type ExternalReference = (String, String, Option<String>, Option<String>, String);
const MAX_EXTERNAL: usize = 100;
/// Calls one external entry usually takes: features, body details, and a STEP export
/// with up to five status polls.
const EXTERNAL_CALLS: u32 = 9;
/// The solved sketches of one external entry, fetched after the geometry of all of them.
const EXTERNAL_SKETCH_CALLS: u32 = 1;

fn external_row(
    (document, element, microversion, version, configuration): ExternalReference,
) -> Value {
    let mut row = serde_json::Map::from_iter([
        ("documentId".into(), json!(document)),
        ("elementId".into(), json!(element)),
    ]);
    if let Some(microversion) = microversion {
        row.insert("microversionId".into(), json!(microversion));
    }
    if let Some(version) = version {
        row.insert("versionId".into(), json!(version));
    }
    if !configuration.is_empty() {
        row.insert("configuration".into(), json!(configuration));
    }
    Value::Object(row)
}

fn external_notes(external: &BTreeSet<ExternalReference>) -> Vec<String> {
    match external.len() {
        0 => Vec::new(),
        1 => vec!["1 part or subassembly from another Onshape document (for example standard content) is listed in the bundle without its geometry.".to_owned()],
        count => vec![format!("{count} parts or subassemblies from other Onshape documents (for example standard content) are listed in the bundle without their geometry.")],
    }
}

const MAX_ELEMENTS: usize = 1000;

/// Elements of the fetched document still to fetch; each is queued once, however often
/// the assembly definitions refer to it.
struct Targets<'a> {
    queue: &'a mut VecDeque<String>,
    queued: &'a mut BTreeSet<String>,
}

impl Targets<'_> {
    fn push(&mut self, element: String) -> Result<()> {
        if !self.queued.insert(element.clone()) {
            return Ok(());
        }
        if self.queued.len() > MAX_ELEMENTS {
            return Err(Error::new(
                ErrorKind::Limit,
                "The Onshape assembly uses more than 1,000 elements of its document; fetch a smaller assembly.",
            ));
        }
        self.queue.push_back(element);
        Ok(())
    }
}

fn references(
    value: &Value,
    did: &str,
    mid: &str,
    queue: &mut Targets<'_>,
    external: &mut BTreeSet<ExternalReference>,
    depth: usize,
) -> Result<()> {
    if depth > 100 {
        return Err(response_error(
            Call::Other,
            Problem::Shape("assembly reference shape unexpected"),
        ));
    }
    match value {
        Value::Object(map) => {
            if let (Some(d), Some(e)) = (
                map.get("documentId").and_then(Value::as_str),
                map.get("elementId").and_then(Value::as_str),
            ) {
                let d = id(d).map_err(|_| {
                    response_error(
                        Call::Other,
                        Problem::Shape("assembly reference shape unexpected"),
                    )
                })?;
                let e = id(e).map_err(|_| {
                    response_error(
                        Call::Other,
                        Problem::Shape("assembly reference shape unexpected"),
                    )
                })?;
                let m = map
                    .get("documentMicroversion")
                    .or_else(|| map.get("microversionId"))
                    .and_then(Value::as_str)
                    .unwrap_or(mid);
                if d == did {
                    if m != mid {
                        return Err(Error::new(ErrorKind::Unsupported, "An assembly reference uses a different microversion; a single-microversion bundle is not supported yet for this assembly."));
                    }
                    queue.push(e)?;
                } else {
                    let shape = || {
                        response_error(
                            Call::Other,
                            Problem::Shape("assembly reference shape unexpected"),
                        )
                    };
                    // Check every supplied spelling, even if another spelling wins.
                    for key in [
                        "documentMicroversion",
                        "microversionId",
                        "documentVersion",
                        "versionId",
                    ] {
                        if let Some(value) = map.get(key) {
                            id(value.as_str().ok_or_else(shape)?).map_err(|_| shape())?;
                        }
                    }
                    let optional_id = |primary, alternate| {
                        map.get(primary)
                            .or_else(|| map.get(alternate))
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    };
                    external.insert((
                        d,
                        e,
                        optional_id("documentMicroversion", "microversionId"),
                        optional_id("documentVersion", "versionId"),
                        map.get("configuration")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    ));
                }
            }
            for child in map.values() {
                references(child, did, mid, queue, external, depth + 1)?;
            }
        }
        Value::Array(list) => {
            for child in list {
                references(child, did, mid, queue, external, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn privacy(value: &Value) -> Result<()> {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if [
                    "accesskey",
                    "secretkey",
                    "access_key",
                    "secret_key",
                    "authorization",
                    "token",
                    "accesstoken",
                    "accountid",
                    "account_id",
                    "account",
                    "user_id",
                    "userid",
                    "user",
                    "username",
                    "user_name",
                    "email",
                    "emailaddress",
                    "useremail",
                    "owner",
                    "creator",
                    "createdby",
                    "modifiedby",
                    "lastmodifyinguser",
                    "refresh_token",
                    "refreshtoken",
                    "access_token",
                ]
                .contains(&key.to_ascii_lowercase().as_str())
                {
                    return Err(Error::new(ErrorKind::Privacy, "Onshape returned account or credential fields; this response cannot be stored verbatim in a bundle. Nothing from this response was bundled."));
                }
                privacy(value)?;
            }
        }
        Value::Array(list) => {
            for value in list {
                privacy(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn read_bounded(path: &Path, cap: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > cap {
        return Err(Error::new(
            ErrorKind::Limit,
            "The Onshape cache file exceeds its size limit; remove it and retry.",
        ));
    }
    Ok(bytes)
}
fn private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).map_err(io_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(io_error)?;
    }
    Ok(())
}
fn private_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.persist(path).map_err(io_error)?;
    Ok(())
}
fn write_bundle(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    {
        let mut zip = zip::ZipWriter::new(file.as_file_mut());
        for (name, bytes) in files {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .map_err(io_error)?;
            zip.write_all(bytes).map_err(io_error)?;
        }
        zip.finish().map_err(io_error)?;
    }
    file.persist(path).map_err(io_error)?;
    Ok(())
}
fn timestamp(now: std::time::SystemTime) -> String {
    // HTTP-date already supplies a checked calendar conversion; rearrange its fields to RFC 3339.
    let date = httpdate::fmt_http_date(now);
    let fields: Vec<_> = date.split_whitespace().collect();
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| Some(m) == fields.get(2))
    .map_or(1, |m| m + 1);
    format!(
        "{}-{month:02}-{}T{}Z",
        fields.get(3).unwrap_or(&"1970"),
        fields.get(1).unwrap_or(&"01"),
        fields.get(4).unwrap_or(&"00:00:00")
    )
}

fn write_attachment(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))
        .map_err(io_error)?;
    temp.write_all(bytes).map_err(io_error)?;
    temp.as_file().sync_all().map_err(io_error)?;
    temp.persist_noclobber(path)
        .map_err(|e| io_error(e.error))?;
    Ok(())
}

/// Fetch with an explicit optional assembly STEP and the same hard call ceiling.
#[allow(clippy::too_many_arguments)]
pub fn fetch_authenticated_with_assembly_step<C: HttpClient>(
    client: &mut C,
    credentials: &FetchAuth,
    source: &DocumentUrl,
    output: &Path,
    cache: &Path,
    max_calls: u32,
    assembly_step: bool,
) -> Result<FetchReport> {
    fetch_auth(
        client,
        credentials.as_auth(),
        source,
        output,
        cache,
        max_calls,
        false,
        None,
        None,
        assembly_step,
    )
}

#[cfg(test)]
mod optional_step_tests {
    use super::*;

    #[test]
    fn response_details_identify_calls_without_request_ids() {
        struct Mock(Response);
        impl HttpClient for Mock {
            fn send(&mut self, _: &Request) -> Result<Response> {
                Ok(self.0.clone())
            }
            fn sleep(&mut self, _: std::time::Duration) {}
        }
        let credentials =
            Credentials::new("testACCESS123456".into(), "testSECRET567890".into()).unwrap();
        let source = DocumentUrl {
            host: DEFAULT_HOST.into(),
            document: "1".repeat(24),
            kind: "v".into(),
            version: "2".repeat(24),
            element: "3".repeat(24),
        };
        let json = "application/json;charset=UTF-8";
        let gone = "The link may be wrong, the document or this tab may have been deleted, or it isn't shared with the Onshape account you're signed in as. Open the link in a browser to check.";
        let proxy = "something between this computer and Onshape answered instead of Onshape: turn off a VPN or an antivirus or company proxy that scans HTTPS, or try another network, then retry.";
        for (endpoint, status, content_type, body, call, problem, message) in [
            ("features", 404, json, "{}", Call::Features, Problem::Status(404, Body::Json), format!("Onshape couldn't find this document (features call, HTTP 404). {gone}")),
            ("elements", 404, json, "{}", Call::Elements, Problem::Status(404, Body::Json), format!("Onshape couldn't find this document (elements call, HTTP 404). {gone}")),
            ("features", 200, json, "not JSON: private response", Call::Features, Problem::NotJson(Body::Json), "Onshape returned an unexpected response (features call, body not JSON); retry, and report it if it repeats.".to_owned()),
            ("features", 200, "text/html; charset=utf-8", "<html>private response</html>", Call::Features, Problem::NotJson(Body::Html), format!("Onshape returned an unexpected response (features call, body not JSON, HTML reply); {proxy}")),
            ("features", 200, "", "private response", Call::Features, Problem::NotJson(Body::Unlabeled), format!("Onshape returned an unexpected response (features call, body not JSON, reply without a content type); {proxy}")),
            ("features", 502, "text/html", "<html>private response</html>", Call::Features, Problem::Status(502, Body::Html), format!("Onshape returned an unexpected response (features call, HTTP 502, HTML reply); {proxy}")),
            ("elements", 200, json, "[]", Call::Elements, Problem::Shape("element not in the document's tab list"), "Onshape returned an unexpected response (elements call, element not in the document's tab list); check document access, update Dutchman, and retry.".to_owned()),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let headers = if content_type.is_empty() {
                BTreeMap::new()
            } else {
                BTreeMap::from([("content-type".to_owned(), content_type.to_owned())])
            };
            let mut client = Mock(Response { status, headers, body: body.as_bytes().to_vec() });
            let mut session = Session {
                origin: format!("https://{DEFAULT_HOST}"), assembly_step: false, client: &mut client,
                credentials: Auth::ApiKeys(&credentials), calls: 0, max_calls: 20,
                auto: false, progress: None, needed: None,
            };
            let mid = "4".repeat(24);
            let mut fetcher = Fetcher::new(&mut session, directory.path(), &source, &mid, "v");
            let base = format!("{API}/partstudios/d/{}/v/{}/e/{}", source.document, source.version, source.element);
            let result = if endpoint == "featurescript" {
                fetcher.featurescript(&base, "", &[]).map(|value| value.unwrap_or(Value::Null))
            } else {
                fetcher.json(&format!("{base}/{endpoint}"), "").and_then(|value| {
                    if endpoint == "elements" {
                        linked_tab(value.as_array().unwrap(), &source.element).cloned()
                    } else { Ok(value) }
                })
            };
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Response);
            assert_eq!(error.response, Some((call, problem)));
            assert_eq!(error.response.unwrap().1.status(), problem.status());
            assert_eq!(error.message, message);
            for private in [&source.document, &source.version, &source.element, &mid] {
                assert!(!error.message.contains(private));
            }
            assert!(!error.message.contains("private response"));
            let report = crate::json::onshape_fetch(&Err(error));
            assert_eq!(report.pointer("/error/code").unwrap(), "onshape/response");
            assert_eq!(report.pointer("/error/call").unwrap(), call.label());
            assert_eq!(report.pointer("/error/status").unwrap(), &json!(problem.status()));
            assert_eq!(report.pointer("/error/problem").unwrap(), problem.label());
        }
    }
    #[test]
    fn rejected_optional_attachment_leaves_capacity_for_the_bundle_manifest() {
        let credentials =
            Credentials::new("testACCESS123456".into(), "testSECRET567890".into()).unwrap();
        let mut client = NetworkClient::default();
        let mut session = Session {
            origin: format!("https://{DEFAULT_HOST}"),
            assembly_step: false,
            client: &mut client,
            credentials: Auth::ApiKeys(&credentials),
            calls: 0,
            max_calls: 0,
            auto: false,
            progress: None,
            needed: None,
        };
        let source = DocumentUrl {
            host: DEFAULT_HOST.into(),
            document: "1".repeat(24),
            kind: "v".into(),
            version: "2".repeat(24),
            element: "3".repeat(24),
        };
        let mut fetcher = Fetcher::new(&mut session, Path::new("."), &source, "synthetic", "v");
        // Model a nearly full bundle without allocating its contents.
        fetcher.total = MAX_TOTAL - 32;
        assert!(fetcher.add("assembly.step".into(), vec![0; 33]).is_err());
        assert_eq!(fetcher.total, MAX_TOTAL - 32);
        assert!(!fetcher.files.contains_key("assembly.step"));
        fetcher.add("manifest.json".into(), b"{}".to_vec()).unwrap();
        assert_eq!(fetcher.total, MAX_TOTAL - 30);
    }
}

#[cfg(test)]
mod external_reference_tests {
    use super::*;

    #[test]
    fn mixed_references_preserve_pins_versions_and_local_queue() {
        let did = "1".repeat(24);
        let mid = "2".repeat(24);
        let eid = "3".repeat(24);
        let other = "4".repeat(24);
        let pinned = "5".repeat(24);
        let version = "6".repeat(24);
        let definition = json!({"rootAssembly": {"instances": [
            {"documentId": did, "elementId": eid},
            {"documentId": other, "elementId": eid, "documentMicroversion": pinned},
            {"documentId": other, "elementId": eid, "documentVersion": version, "partId": "standard"},
            {"documentId": other, "elementId": eid, "partId": "unversioned"}
        ]}});
        let mut queue = VecDeque::new();
        let mut queued = BTreeSet::new();
        let mut external = BTreeSet::new();
        let mut targets = Targets {
            queue: &mut queue,
            queued: &mut queued,
        };
        references(&definition, &did, &mid, &mut targets, &mut external, 0).unwrap();
        assert_eq!(queue, VecDeque::from([eid.clone()]));
        assert_eq!(
            external,
            BTreeSet::from([
                (
                    other.clone(),
                    eid.clone(),
                    Some(pinned.clone()),
                    None,
                    String::new()
                ),
                (
                    other.clone(),
                    eid.clone(),
                    None,
                    Some(version.clone()),
                    String::new()
                ),
                (other.clone(), eid.clone(), None, None, String::new()),
            ])
        );
        let rows: Vec<_> = external.iter().cloned().map(external_row).collect();
        assert!(rows
            .contains(&json!({"documentId": other, "elementId": eid, "microversionId": pinned})));
        assert!(
            rows.contains(&json!({"documentId": other, "elementId": eid, "versionId": version}))
        );
        assert!(rows.contains(&json!({"documentId": other, "elementId": eid})));
        assert_eq!(external_notes(&external), vec!["3 parts or subassemblies from other Onshape documents (for example standard content) are listed in the bundle without their geometry."]);
        assert!(external_notes(&BTreeSet::new()).is_empty());

        for key in [
            "documentId",
            "elementId",
            "documentMicroversion",
            "microversionId",
            "documentVersion",
            "versionId",
        ] {
            let mut bad = json!({"documentId": other, "elementId": eid});
            bad[key] = json!("malformed");
            assert_eq!(
                references(
                    &bad,
                    &did,
                    &mid,
                    &mut Targets {
                        queue: &mut VecDeque::new(),
                        queued: &mut BTreeSet::new(),
                    },
                    &mut BTreeSet::new(),
                    0
                )
                .unwrap_err()
                .kind,
                ErrorKind::Response
            );
        }
        let alternate = json!({"documentId": other, "elementId": eid, "microversionId": pinned, "versionId": version});
        let mut external = BTreeSet::new();
        references(
            &alternate,
            &did,
            &mid,
            &mut Targets {
                queue: &mut VecDeque::new(),
                queued: &mut BTreeSet::new(),
            },
            &mut external,
            0,
        )
        .unwrap();
        assert!(external.contains(&(
            other,
            eid.clone(),
            Some(pinned.clone()),
            Some(version),
            String::new()
        )));
        let different =
            json!({"documentId": did, "elementId": eid, "documentMicroversion": pinned});
        assert_eq!(
            references(
                &different,
                &did,
                &mid,
                &mut Targets {
                    queue: &mut VecDeque::new(),
                    queued: &mut BTreeSet::new(),
                },
                &mut external,
                0
            )
            .unwrap_err()
            .kind,
            ErrorKind::Unsupported
        );
    }
}

#[cfg(test)]
mod reference_queue_tests {
    use super::*;

    fn hex(n: usize) -> String {
        format!("{n:024x}")
    }

    fn walk(definition: &Value) -> (Result<()>, Vec<String>) {
        let root = hex(1);
        let mut queue = VecDeque::new();
        let mut queued = BTreeSet::from([root]);
        let mut external = BTreeSet::new();
        let result = references(
            definition,
            &hex(0xd0c),
            &hex(0x111),
            &mut Targets {
                queue: &mut queue,
                queued: &mut queued,
            },
            &mut external,
            0,
        );
        (result, queue.into_iter().collect())
    }

    fn part(element: usize) -> Value {
        json!({"documentId": hex(0xd0c), "elementId": hex(element), "documentMicroversion": hex(0x111), "partId": "JHD"})
    }

    #[test]
    fn repeated_references_queue_each_element_once() {
        let parts: Vec<Value> = (0..20_000).map(|i| part(2 + i % 3)).collect();
        let definition = json!({"rootAssembly": {"documentId": hex(0xd0c), "elementId": hex(1), "documentMicroversion": hex(0x111)}, "parts": parts});
        let (result, queue) = walk(&definition);
        assert!(result.is_ok());
        assert_eq!(queue, vec![hex(2), hex(3), hex(4)]);
    }

    #[test]
    fn more_distinct_elements_than_the_cap_is_a_limit_error() {
        let parts: Vec<Value> = (0..MAX_ELEMENTS).map(|i| part(2 + i)).collect();
        let (result, queue) = walk(&json!({ "parts": parts }));
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Limit);
        assert_eq!(
            error.message,
            "The Onshape assembly uses more than 1,000 elements of its document; fetch a smaller assembly."
        );
        assert_eq!(queue.len(), MAX_ELEMENTS - 1);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod directory_limit_tests {
    use super::*;

    #[test]
    fn refuses_huge_directory_count() {
        let bytes = crate::choices::huge_directory_count();
        let folder = tempfile::tempdir().unwrap();
        let input = folder.path().join("project.onshape-bundle");
        std::fs::write(&input, bytes).unwrap();
        assert!(bundle_design(&input).is_none());
    }
}
