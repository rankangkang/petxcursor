//! GitHub Releases update checks and verified archive downloads.
//!
//! Network I/O uses the platform `curl` binary so the resident process stays free of a
//! bundled TLS stack. Downloads are accepted only from the official GitHub release URLs
//! and are verified against the published SHA-256 digest before they are kept.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;
use thiserror::Error;

/// Official GitHub repository that publishes petxcursor releases.
pub const GITHUB_OWNER: &str = "rankangkang";
pub const GITHUB_REPO: &str = "petxcursor";
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/rankangkang/petxcursor/releases/latest";
pub const LATEST_RELEASE_PAGE_URL: &str =
    "https://github.com/rankangkang/petxcursor/releases/latest";
pub const RELEASES_ATOM_URL: &str = "https://github.com/rankangkang/petxcursor/releases.atom";
pub const RELEASES_PAGE_URL: &str = "https://github.com/rankangkang/petxcursor/releases";

const MAX_RELEASE_JSON_BYTES: usize = 1024 * 1024;
const MAX_CHECKSUM_BYTES: usize = 4096;
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);

/// A newer GitHub Release that can be downloaded for this platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub asset_name: String,
    pub download_url: String,
    pub checksum_url: Option<String>,
    pub digest_sha256: Option<String>,
    pub size: u64,
}

/// Result of comparing the running build against GitHub's latest stable release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate {
        latest_version: String,
    },
    Available(AvailableUpdate),
    /// A newer release exists, but this OS/architecture has no matching archive.
    NoPlatformAsset {
        latest_version: String,
        html_url: String,
    },
}

/// A verified archive written to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedUpdate {
    pub version: String,
    pub path: PathBuf,
}

/// Background worker events delivered to the resident process or settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEvent {
    Check(Result<UpdateCheckResult, UpdateError>),
    Download(Result<DownloadedUpdate, UpdateError>),
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum UpdateError {
    #[error("{0}")]
    Message(String),
}

impl UpdateError {
    fn msg(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

/// Spawns short-lived background threads for GitHub checks and downloads.
#[derive(Debug, Default)]
pub struct UpdateWorker {
    rx: Option<Receiver<UpdateEvent>>,
    checking: bool,
    downloading: bool,
}

impl UpdateWorker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_checking(&self) -> bool {
        self.checking
    }

    pub fn is_downloading(&self) -> bool {
        self.downloading
    }

    pub fn is_busy(&self) -> bool {
        self.checking || self.downloading
    }

    /// Starts a GitHub Releases check unless another check or download is already running.
    pub fn start_check(&mut self, current_version: impl Into<String>) -> bool {
        if self.is_busy() {
            return false;
        }
        let current_version = current_version.into();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.checking = true;
        let spawn = thread::Builder::new()
            .name("petxcursor-update-check".into())
            .spawn(move || {
                let result = check_for_update(&current_version);
                let _ = tx.send(UpdateEvent::Check(result));
            });
        if spawn.is_err() {
            self.checking = false;
            self.rx = None;
            return false;
        }
        true
    }

    /// Rechecks GitHub, then downloads the currently offered archive into `dest_dir`.
    pub fn start_download(
        &mut self,
        current_version: impl Into<String>,
        dest_dir: PathBuf,
    ) -> bool {
        if self.is_busy() {
            return false;
        }
        let current_version = current_version.into();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.downloading = true;
        let spawn = thread::Builder::new()
            .name("petxcursor-update-download".into())
            .spawn(move || {
                let result = recheck_and_download(&current_version, &dest_dir);
                let _ = tx.send(UpdateEvent::Download(result));
            });
        if spawn.is_err() {
            self.downloading = false;
            self.rx = None;
            return false;
        }
        true
    }

    /// Drains completed worker events without blocking the UI/runtime tick.
    pub fn poll(&mut self) -> Vec<UpdateEvent> {
        let mut events = Vec::new();
        let Some(rx) = self.rx.as_ref() else {
            return events;
        };
        loop {
            match rx.try_recv() {
                Ok(event) => {
                    match &event {
                        UpdateEvent::Check(_) => self.checking = false,
                        UpdateEvent::Download(_) => self.downloading = false,
                    }
                    events.push(event);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.checking = false;
                    self.downloading = false;
                    self.rx = None;
                    break;
                }
            }
        }
        if !self.is_busy() {
            self.rx = None;
        }
        events
    }
}

/// Queries GitHub Releases and compares the latest stable tag with `current_version`.
///
/// Uses the public `releases.atom` feed first, matching the GitHub provider flow used by
/// desktop updaters, then falls back to the `releases/latest` redirect and the Releases API.
pub fn check_for_update(current_version: &str) -> Result<UpdateCheckResult, UpdateError> {
    match check_for_update_via_atom(current_version) {
        Ok(result) => Ok(result),
        Err(atom_err) => match check_for_update_via_latest_page(current_version) {
            Ok(result) => Ok(result),
            Err(page_err) => check_for_update_via_api(current_version).map_err(|api_err| {
                UpdateError::msg(format!(
                    "{atom_err}; latest-page fallback failed: {page_err}; API fallback failed: {api_err}"
                ))
            }),
        },
    }
}

fn check_for_update_via_atom(current_version: &str) -> Result<UpdateCheckResult, UpdateError> {
    let body = http_get_bytes(RELEASES_ATOM_URL, MAX_RELEASE_JSON_BYTES, CHECK_TIMEOUT)?;
    let xml = String::from_utf8(body)
        .map_err(|_| UpdateError::msg("GitHub releases Atom feed is not valid UTF-8"))?;
    let tag_name = parse_latest_stable_tag_from_atom(&xml).ok_or_else(|| {
        UpdateError::msg("GitHub releases Atom feed did not contain a stable release tag")
    })?;
    build_check_result_from_tag(&tag_name, current_version, current_platform_asset_suffix())
}

fn check_for_update_via_api(current_version: &str) -> Result<UpdateCheckResult, UpdateError> {
    let body = http_get_bytes(
        LATEST_RELEASE_API_URL,
        MAX_RELEASE_JSON_BYTES,
        CHECK_TIMEOUT,
    )?;
    parse_latest_release(&body, current_version, current_platform_asset_suffix())
}

fn check_for_update_via_latest_page(
    current_version: &str,
) -> Result<UpdateCheckResult, UpdateError> {
    let final_url = http_effective_url(LATEST_RELEASE_PAGE_URL, CHECK_TIMEOUT)?;
    let tag_name = parse_release_tag_from_url(&final_url).ok_or_else(|| {
        UpdateError::msg(format!(
            "GitHub latest release redirect did not include a tag: {final_url}"
        ))
    })?;
    build_check_result_from_tag(&tag_name, current_version, current_platform_asset_suffix())
}

/// Rechecks GitHub so a stale offer is not downloaded, then fetches the current archive.
pub fn recheck_and_download(
    current_version: &str,
    dest_dir: &Path,
) -> Result<DownloadedUpdate, UpdateError> {
    match check_for_update(current_version)? {
        UpdateCheckResult::Available(update) => download_update(&update, dest_dir),
        UpdateCheckResult::UpToDate { latest_version } => Err(UpdateError::msg(format!(
            "GitHub no longer offers a newer release (latest v{latest_version})"
        ))),
        UpdateCheckResult::NoPlatformAsset { latest_version, .. } => Err(UpdateError::msg(
            format!("release v{latest_version} has no archive for this platform"),
        )),
    }
}

/// Downloads the matching release archive, verifies SHA-256, and returns the saved path.
pub fn download_update(
    update: &AvailableUpdate,
    dest_dir: &Path,
) -> Result<DownloadedUpdate, UpdateError> {
    if update.size > MAX_ARCHIVE_BYTES {
        return Err(UpdateError::msg(format!(
            "release archive is too large ({} bytes)",
            update.size
        )));
    }
    if !is_allowed_download_url(&update.download_url) {
        return Err(UpdateError::msg(
            "refusing to download from an unexpected URL",
        ));
    }

    fs::create_dir_all(dest_dir).map_err(|err| {
        UpdateError::msg(format!(
            "failed to create updates directory {}: {err}",
            dest_dir.display()
        ))
    })?;

    let expected = resolve_expected_sha256(update)?;
    let final_path = dest_dir.join(&update.asset_name);
    let tmp_path = dest_dir.join(format!(".{}.part", update.asset_name));
    let _ = fs::remove_file(&tmp_path);

    http_download_to_file(&update.download_url, &tmp_path, DOWNLOAD_TIMEOUT)?;

    let actual = sha256_file(&tmp_path)?;
    if actual != expected {
        let _ = fs::remove_file(&tmp_path);
        return Err(UpdateError::msg(
            "downloaded archive failed SHA-256 verification",
        ));
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        UpdateError::msg(format!(
            "failed to save update archive {}: {err}",
            final_path.display()
        ))
    })?;

    Ok(DownloadedUpdate {
        version: update.version.clone(),
        path: final_path,
    })
}

/// Reveals a downloaded archive in Finder or File Explorer.
pub fn reveal_in_file_manager(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer");
        cmd.arg(format!("/select,{}", path.display()));
        hide_windows_console(&mut cmd);
        let _ = cmd.spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(parent) = path.parent() {
            let _ = Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

/// Opens the GitHub Releases page in the default browser.
pub fn open_releases_page() {
    open_url(RELEASES_PAGE_URL);
}

/// Opens an `https` URL in the default browser.
pub fn open_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        hide_windows_console(&mut cmd);
        let _ = cmd.spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

/// Returns the archive suffix published for the current OS and CPU architecture.
pub fn current_platform_asset_suffix() -> Option<&'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("macos-arm64.zip")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("macos-x86_64.zip")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("windows-x64.zip")
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64")
    )))]
    {
        None
    }
}

/// Returns the newest stable tag from a GitHub `releases.atom` feed.
pub fn parse_latest_stable_tag_from_atom(xml: &str) -> Option<String> {
    let mut rest = xml;
    while let Some(tag) = parse_release_tag_from_url(rest) {
        let version = normalize_version(&tag);
        if !version.is_empty() && !version.contains('-') {
            return Some(tag);
        }
        let marker = format!("/releases/tag/{tag}");
        let idx = rest.find(&marker)?;
        rest = &rest[idx + marker.len()..];
    }
    None
}

pub fn parse_release_tag_from_url(url: &str) -> Option<String> {
    let marker = "/releases/tag/";
    let idx = url.find(marker)?;
    let tag = url[idx + marker.len()..]
        .split(['?', '#', '/', '"', '\'', '<', '>', ' '])
        .next()?
        .trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

pub fn build_check_result_from_tag(
    tag_name: &str,
    current_version: &str,
    platform_suffix: Option<&str>,
) -> Result<UpdateCheckResult, UpdateError> {
    let latest_version = normalize_version(tag_name);
    if latest_version.is_empty() {
        return Err(UpdateError::msg("GitHub release is missing a version tag"));
    }
    let html_url = format!("{RELEASES_PAGE_URL}/tag/{tag_name}");
    if compare_versions(&latest_version, current_version) != Ordering::Greater {
        return Ok(UpdateCheckResult::UpToDate { latest_version });
    }
    let Some(suffix) = platform_suffix else {
        return Ok(UpdateCheckResult::NoPlatformAsset {
            latest_version,
            html_url,
        });
    };
    let asset_name = format!("petxcursor-{latest_version}-{suffix}");
    let download_url = format!(
        "https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/download/{tag_name}/{asset_name}"
    );
    if !is_allowed_download_url(&download_url) {
        return Err(UpdateError::msg(
            "constructed GitHub release asset URL is invalid",
        ));
    }
    Ok(UpdateCheckResult::Available(AvailableUpdate {
        version: latest_version,
        tag_name: tag_name.to_string(),
        html_url,
        checksum_url: Some(format!("{download_url}.sha256")),
        download_url,
        asset_name,
        digest_sha256: None,
        size: 0,
    }))
}

pub fn parse_latest_release(
    body: &[u8],
    current_version: &str,
    platform_suffix: Option<&str>,
) -> Result<UpdateCheckResult, UpdateError> {
    let release: GithubRelease = serde_json::from_slice(body)
        .map_err(|err| UpdateError::msg(format!("failed to parse GitHub release JSON: {err}")))?;
    if release.draft || release.prerelease {
        return Err(UpdateError::msg(
            "latest GitHub release is a draft or prerelease",
        ));
    }

    let latest_version = normalize_version(&release.tag_name);
    if latest_version.is_empty() {
        return Err(UpdateError::msg("GitHub release is missing a version tag"));
    }

    if compare_versions(&latest_version, current_version) != Ordering::Greater {
        return Ok(UpdateCheckResult::UpToDate { latest_version });
    }

    let html_url = if release.html_url.starts_with("https://") {
        release.html_url
    } else {
        format!("{RELEASES_PAGE_URL}/tag/{}", release.tag_name)
    };

    let Some(suffix) = platform_suffix else {
        return Ok(UpdateCheckResult::NoPlatformAsset {
            latest_version,
            html_url,
        });
    };

    let Some(asset) = release
        .assets
        .iter()
        .find(|asset| asset.name.starts_with("petxcursor-") && asset.name.ends_with(suffix))
    else {
        return Ok(UpdateCheckResult::NoPlatformAsset {
            latest_version,
            html_url,
        });
    };

    if !is_allowed_download_url(&asset.browser_download_url) {
        return Err(UpdateError::msg(
            "GitHub release asset URL is not an official download link",
        ));
    }

    let checksum_name = format!("{}.sha256", asset.name);
    let checksum_url = release
        .assets
        .iter()
        .find(|candidate| candidate.name == checksum_name)
        .map(|candidate| candidate.browser_download_url.clone())
        .filter(|url| is_allowed_download_url(url));

    Ok(UpdateCheckResult::Available(AvailableUpdate {
        version: latest_version,
        tag_name: release.tag_name,
        html_url,
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        checksum_url,
        digest_sha256: parse_github_digest(asset.digest.as_deref()),
        size: asset.size,
    }))
}

pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let left = parse_version(left);
    let right = parse_version(right);
    left.cmp(&right)
}

pub fn normalize_version(raw: &str) -> String {
    raw.trim().trim_start_matches(['v', 'V']).trim().to_string()
}

pub fn parse_sha256_text(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    let hex = token.trim().trim_start_matches("sha256:");
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn resolve_expected_sha256(update: &AvailableUpdate) -> Result<String, UpdateError> {
    if let Some(digest) = update.digest_sha256.as_deref() {
        return Ok(digest.to_string());
    }
    let Some(url) = update.checksum_url.as_deref() else {
        return Err(UpdateError::msg(
            "release is missing a SHA-256 checksum; download aborted",
        ));
    };
    let body = http_get_bytes(url, MAX_CHECKSUM_BYTES, CHECK_TIMEOUT)?;
    let text = String::from_utf8(body)
        .map_err(|_| UpdateError::msg("SHA-256 checksum file is not valid UTF-8"))?;
    parse_sha256_text(&text).ok_or_else(|| UpdateError::msg("SHA-256 checksum file is malformed"))
}

fn parse_github_digest(digest: Option<&str>) -> Option<String> {
    parse_sha256_text(digest.unwrap_or(""))
}

fn is_allowed_download_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    rest.starts_with(&format!("{GITHUB_OWNER}/{GITHUB_REPO}/releases/download/"))
}

fn is_allowed_release_page_url(url: &str) -> bool {
    url == LATEST_RELEASE_PAGE_URL
        || url == RELEASES_ATOM_URL
        || url.starts_with(&format!(
            "https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/"
        ))
}

fn http_get_bytes(url: &str, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, UpdateError> {
    if !(url.starts_with("https://api.github.com/")
        || is_allowed_download_url(url)
        || is_allowed_release_page_url(url))
    {
        return Err(UpdateError::msg("refusing to fetch an unexpected URL"));
    }
    let output = curl_command(timeout)
        .args(["-H", "Accept: application/vnd.github+json"])
        .args(["-H", "X-GitHub-Api-Version: 2022-11-28"])
        .arg(url)
        .output()
        .map_err(|err| UpdateError::msg(format!("failed to start curl: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(UpdateError::msg(format!(
            "GitHub request failed: {}",
            stderr.trim()
        )));
    }
    if output.stdout.len() > max_bytes {
        return Err(UpdateError::msg("GitHub response exceeded the size limit"));
    }
    Ok(output.stdout)
}

fn http_effective_url(url: &str, timeout: Duration) -> Result<String, UpdateError> {
    if !is_allowed_release_page_url(url) {
        return Err(UpdateError::msg("refusing to fetch an unexpected URL"));
    }
    let tmp = std::env::temp_dir().join(format!(
        "petxcursor-update-latest-{}.html",
        std::process::id()
    ));
    let output = curl_command(timeout)
        .arg("-o")
        .arg(&tmp)
        .args(["-w", "%{url_effective}"])
        .arg(url)
        .output()
        .map_err(|err| UpdateError::msg(format!("failed to start curl: {err}")))?;
    let _ = fs::remove_file(&tmp);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(UpdateError::msg(format!(
            "GitHub release page request failed: {}",
            stderr.trim()
        )));
    }
    let effective = String::from_utf8(output.stdout)
        .map_err(|_| UpdateError::msg("GitHub release redirect URL is not valid UTF-8"))?;
    let effective = effective.trim().to_string();
    if !is_allowed_release_page_url(&effective) {
        return Err(UpdateError::msg(
            "GitHub latest release redirected to an unexpected URL",
        ));
    }
    Ok(effective)
}

fn http_download_to_file(url: &str, dest: &Path, timeout: Duration) -> Result<(), UpdateError> {
    let status = curl_command(timeout)
        .arg("-o")
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|err| UpdateError::msg(format!("failed to start curl: {err}")))?;
    if !status.success() {
        let _ = fs::remove_file(dest);
        return Err(UpdateError::msg("failed to download the release archive"));
    }
    let meta = fs::metadata(dest).map_err(|err| {
        UpdateError::msg(format!(
            "downloaded archive is missing {}: {err}",
            dest.display()
        ))
    })?;
    if meta.len() == 0 || meta.len() > MAX_ARCHIVE_BYTES {
        let _ = fs::remove_file(dest);
        return Err(UpdateError::msg(
            "downloaded archive is empty or exceeds the size limit",
        ));
    }
    Ok(())
}

fn curl_command(timeout: Duration) -> Command {
    let mut cmd = Command::new(curl_bin());
    cmd.args([
        "-fsSL",
        "--max-redirs",
        "8",
        "--connect-timeout",
        "10",
        "--max-time",
        &timeout.as_secs().to_string(),
        "-A",
        &user_agent(),
    ]);
    hide_windows_console(&mut cmd);
    cmd
}

fn curl_bin() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(root) = std::env::var("SystemRoot") {
            let candidate = PathBuf::from(root).join("System32").join("curl.exe");
            if candidate.exists() {
                return candidate;
            }
        }
        PathBuf::from("curl.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let candidate = PathBuf::from("/usr/bin/curl");
        if candidate.exists() {
            candidate
        } else {
            PathBuf::from("curl")
        }
    }
}

fn user_agent() -> String {
    format!("petxcursor/{}", env!("CARGO_PKG_VERSION"))
}

fn hide_windows_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let file = File::open(path)
        .map_err(|err| UpdateError::msg(format!("failed to read {}: {err}", path.display())))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|err| UpdateError::msg(format!("failed to hash {}: {err}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Ord for ParsedVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => left.cmp(right),
            })
    }
}

impl PartialOrd for ParsedVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_version(raw: &str) -> ParsedVersion {
    let normalized = normalize_version(raw);
    let (core, pre) = match normalized.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (normalized.as_str(), None),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut parts = core.split('.');
    ParsedVersion {
        major: parts.next().and_then(|p| p.parse().ok()).unwrap_or(0),
        minor: parts.next().and_then(|p| p.parse().ok()).unwrap_or(0),
        patch: parts.next().and_then(|p| p.parse().ok()).unwrap_or(0),
        pre,
    }
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RELEASE: &str = r#"{
        "tag_name": "v0.2.0",
        "html_url": "https://github.com/rankangkang/petxcursor/releases/tag/v0.2.0",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "petxcursor-0.2.0-macos-arm64.zip",
                "browser_download_url": "https://github.com/rankangkang/petxcursor/releases/download/v0.2.0/petxcursor-0.2.0-macos-arm64.zip",
                "size": 4965754,
                "digest": "sha256:3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f"
            },
            {
                "name": "petxcursor-0.2.0-macos-arm64.zip.sha256",
                "browser_download_url": "https://github.com/rankangkang/petxcursor/releases/download/v0.2.0/petxcursor-0.2.0-macos-arm64.zip.sha256",
                "size": 99
            },
            {
                "name": "petxcursor-0.2.0-macos-x86_64.zip",
                "browser_download_url": "https://github.com/rankangkang/petxcursor/releases/download/v0.2.0/petxcursor-0.2.0-macos-x86_64.zip",
                "size": 5553804
            },
            {
                "name": "petxcursor-0.2.0-windows-x64.zip",
                "browser_download_url": "https://github.com/rankangkang/petxcursor/releases/download/v0.2.0/petxcursor-0.2.0-windows-x64.zip",
                "size": 5545587
            }
        ]
    }"#;

    #[test]
    fn compares_semver_including_prerelease_suffixes() {
        assert_eq!(compare_versions("0.2.0", "0.1.1"), Ordering::Greater);
        assert_eq!(compare_versions("v0.1.1", "0.1.1"), Ordering::Equal);
        assert_eq!(compare_versions("0.1.1", "0.1.2"), Ordering::Less);
        assert_eq!(compare_versions("0.2.0", "0.2.0-beta.1"), Ordering::Greater);
        assert_eq!(compare_versions("0.2.0-beta.1", "0.2.0"), Ordering::Less);
    }

    #[test]
    fn parses_github_release_and_selects_platform_asset() {
        let result =
            parse_latest_release(SAMPLE_RELEASE.as_bytes(), "0.1.1", Some("macos-arm64.zip"))
                .expect("parse");
        match result {
            UpdateCheckResult::Available(update) => {
                assert_eq!(update.version, "0.2.0");
                assert_eq!(update.asset_name, "petxcursor-0.2.0-macos-arm64.zip");
                assert_eq!(
                    update.digest_sha256.as_deref(),
                    Some("3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f")
                );
                assert!(update
                    .checksum_url
                    .as_deref()
                    .unwrap()
                    .ends_with(".zip.sha256"));
            }
            other => panic!("expected available update, got {other:?}"),
        }
    }

    #[test]
    fn reports_up_to_date_when_current_is_latest_or_newer() {
        let result =
            parse_latest_release(SAMPLE_RELEASE.as_bytes(), "0.2.0", Some("windows-x64.zip"))
                .expect("parse");
        assert_eq!(
            result,
            UpdateCheckResult::UpToDate {
                latest_version: "0.2.0".to_string()
            }
        );

        let newer_local =
            parse_latest_release(SAMPLE_RELEASE.as_bytes(), "0.3.0", Some("windows-x64.zip"))
                .expect("parse");
        assert!(matches!(newer_local, UpdateCheckResult::UpToDate { .. }));
    }

    #[test]
    fn reports_missing_platform_asset() {
        let result = parse_latest_release(SAMPLE_RELEASE.as_bytes(), "0.1.1", None).expect("parse");
        assert!(matches!(
            result,
            UpdateCheckResult::NoPlatformAsset { latest_version, .. } if latest_version == "0.2.0"
        ));
    }

    #[test]
    fn rejects_unofficial_download_urls() {
        assert!(is_allowed_download_url(
            "https://github.com/rankangkang/petxcursor/releases/download/v0.1.1/petxcursor-0.1.1-macos-arm64.zip"
        ));
        assert!(!is_allowed_download_url(
            "https://evil.example/petxcursor-0.1.1-macos-arm64.zip"
        ));
        assert!(!is_allowed_download_url(
            "http://github.com/rankangkang/petxcursor/releases/download/v0.1.1/app.zip"
        ));
    }

    #[test]
    fn parses_latest_stable_tag_from_atom_and_skips_prereleases() {
        let xml = r#"
          <feed>
            <entry>
              <link rel="alternate" type="text/html" href="https://github.com/rankangkang/petxcursor/releases/tag/v0.3.0-beta.1"/>
            </entry>
            <entry>
              <link rel="alternate" type="text/html" href="https://github.com/rankangkang/petxcursor/releases/tag/v0.2.0"/>
            </entry>
          </feed>
        "#;
        assert_eq!(
            parse_latest_stable_tag_from_atom(xml).as_deref(),
            Some("v0.2.0")
        );
    }

    #[test]
    fn builds_download_from_latest_release_tag_url() {
        assert_eq!(
            parse_release_tag_from_url(
                "https://github.com/rankangkang/petxcursor/releases/tag/v0.2.0"
            )
            .as_deref(),
            Some("v0.2.0")
        );
        let result =
            build_check_result_from_tag("v0.2.0", "0.1.1", Some("macos-arm64.zip")).expect("build");
        match result {
            UpdateCheckResult::Available(update) => {
                assert_eq!(update.asset_name, "petxcursor-0.2.0-macos-arm64.zip");
                assert!(update
                    .download_url
                    .ends_with("/petxcursor-0.2.0-macos-arm64.zip"));
                assert!(update
                    .checksum_url
                    .as_deref()
                    .unwrap()
                    .ends_with(".zip.sha256"));
            }
            other => panic!("expected available update, got {other:?}"),
        }
    }

    #[test]
    fn parses_sha256_sidecar_and_github_digest() {
        assert_eq!(
            parse_sha256_text(
                "3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f  petxcursor-0.1.1-macos-arm64.zip\n"
            )
            .as_deref(),
            Some("3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f")
        );
        assert_eq!(
            parse_github_digest(Some(
                "sha256:3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f"
            ))
            .as_deref(),
            Some("3b54228d6c2c064a20a7484c655440ebb020b5f2a4de55bb3b55b33a50acd55f")
        );
        assert!(parse_sha256_text("not-a-hash").is_none());
    }
}
