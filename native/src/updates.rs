//! Update downloads for the two release channels.
//! A static feed advertises versioned Preview releases and packaged Canary
//! pushes. Canary compares commits even when the package version is unchanged.

use crate::update_task::UpdateTask;
use crate::https;
use crate::settings::UpdateSource as Source;
use crate::update_install::{PackageKind, PreparedUpdate};
use serde_json::Value;
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use url::Url;
use uuid::Uuid;
use windows::{
    core::PCWSTR,
    Win32::{
        Security::Cryptography::{
            BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
            BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
        },
    },
};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const COMMIT: Option<&str> = option_env!("ROVE_CANARY_COMMIT");
const CANARY_RUN: Option<&str> = option_env!("ROVE_CANARY_RUN");
const UPDATE_FEED: &str = "https://raw.githubusercontent.com/zeroformai/rove/refs/heads/update-feed/updates.json";
const GITLAB_PROJECT: &str = "https://git.fuckanthropic.today/api/v4/projects/2";
const GITLAB_HOST: &str = "git.fuckanthropic.today";
const JSON_LIMIT: u64 = 1024 * 1024;
const SUM_LIMIT: u64 = 64 * 1024;
const PACKAGE_LIMIT: u64 = 256 * 1024 * 1024;
const METADATA_TIMEOUTS: [i32; 4] = [8_000, 8_000, 15_000, 20_000];
const DOWNLOAD_TIMEOUTS: [i32; 4] = [10_000, 10_000, 30_000, 60_000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Preview,
    Canary,
}
impl Channel {
    pub fn parse(value: &str) -> Self {
        if value == "canary" { Self::Canary } else { Self::Preview }
    }
    pub fn as_str(self) -> &'static str {
        match self { Self::Preview => "preview", Self::Canary => "canary" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Preview => "Preview", Self::Canary => "Canary" }
    }
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self { Self::Github => "github", Self::GoogleDrive => "googleDrive", Self::Gitlab => "gitlab" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<Id>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Id {
    Num(u64),
    Text(String),
}
impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                _ => cmp_pre(&self.pre, &other.pre),
            })
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}
fn cmp_pre(left: &[Id], right: &[Id]) -> Ordering {
    for (a, b) in left.iter().zip(right) {
        let order = match (a, b) {
            (Id::Num(a), Id::Num(b)) => a.cmp(b),
            (Id::Num(_), Id::Text(_)) => Ordering::Less,
            (Id::Text(_), Id::Num(_)) => Ordering::Greater,
            (Id::Text(a), Id::Text(b)) => a.cmp(b),
        };
        if order != Ordering::Equal { return order; }
    }
    left.len().cmp(&right.len())
}
fn ident(raw: &str) -> Option<Id> {
    if raw.is_empty() || !raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return None; }
    if raw.chars().all(|c| c.is_ascii_digit()) { return raw.parse().ok().map(Id::Num); }
    Some(Id::Text(raw.to_string()))
}
fn parse_version(tag: &str) -> Option<(Version, String)> {
    let trimmed = tag.trim();
    let bare = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
    let bare = bare.split_once('+').map(|(version, _)| version).unwrap_or(bare);
    if bare.is_empty() || bare.len() > 80 { return None; }
    let (core, pre) = bare.split_once('-').map(|(core, pre)| (core, Some(pre))).unwrap_or((bare, None));
    let mut numbers = core.split('.');
    let major = numbers.next()?.parse().ok()?;
    let minor = numbers.next()?.parse().ok()?;
    let patch = numbers.next()?.parse().ok()?;
    if numbers.next().is_some() { return None; }
    let pre = match pre {
        Some(pre) => pre.split('.').map(ident).collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    Some((Version { major, minor, patch, pre }, bare.to_string()))
}

#[derive(Clone, Debug)]
struct Release {
    version: Version,
    version_text: String,
    tag: String,
    notes: String,
    asset_name: String,
    asset_url: String,
    checksum_url: Option<String>,
    checksum: Option<String>,
    canary: Option<CanaryBuild>,
    drive_url: Option<String>,
}
#[derive(Clone, Debug)]
struct CanaryBuild {
    commit: String,
    run: u64,
}
impl CanaryBuild {
    fn already_installed(&self, commit: Option<&str>, run: Option<u64>) -> bool {
        commit.is_some_and(|sha| sha.eq_ignore_ascii_case(&self.commit))
            || run.is_some_and(|run| run > self.run)
    }
}
#[derive(Clone, Debug)]
enum Outcome {
    Current,
    Ahead { remote: String },
    Available(Release),
}
#[derive(Clone, Debug)]
pub struct Report {
    pub phase: &'static str,
    pub channel: &'static str,
    pub version: String,
    pub message: String,
}

impl Report {
    pub fn new(channel: Channel, phase: &'static str, message: impl Into<String>) -> Self {
        Self { phase, channel: channel.as_str(), version: String::new(), message: message.into() }
    }
}

#[derive(Clone, Debug)]
pub struct Offer {
    pub id: String,
    pub channel: Channel,
    pub source: Source,
    pub report: Report,
    target: PathBuf,
    kind: PackageKind,
    release: Release,
}

pub fn check(channel: Channel, source: Source, task: &UpdateTask) -> Result<Offer, Report> {
    if channel == Channel::Canary && source == Source::Github {
        return Err(Report::new(channel, "error", "Canary 不支持从 GitHub 下载更新。"));
    }
    let target = std::env::current_exe()
        .map_err(|_| Report::new(channel, "error", "无法定位当前的 Rove 程序。"))?;
    let kind = PackageKind::for_executable(&target);
    let outcome = lookup(channel, kind, source, task);
    let report = report(channel, outcome.as_ref().map_err(String::as_str));
    match outcome {
        Ok(Outcome::Available(release)) => Ok(Offer {
            id: Uuid::new_v4().to_string(),
            channel,
            source,
            report,
            target,
            kind,
            release,
        }),
        _ => Err(report),
    }
}

impl Offer {
    pub fn drive_url(&self) -> Option<&str> {
        self.release.drive_url.as_deref()
    }

    pub fn download(self, task: &UpdateTask, progress: impl Fn(Report)) -> Result<DownloadedUpdate, Report> {
        let Self { mut report, target, kind, release, channel, source, .. } = self;
        report.phase = "downloading";
        report.message = "正在下载并校验更新包。".into();
        progress(report.clone());
        let result = (|| {
            let release = match (channel, source) {
                (Channel::Canary, Source::Github) => return Err("Canary 不支持从 GitHub 下载更新。".into()),
                (Channel::Preview, Source::Gitlab) => gitlab_package(release, channel, kind, task)?,
                _ => release,
            };
            let update = PreparedUpdate::new(target, kind)?;
            let checksum = download(task, &release, source, &update.package(), &mut |received, total| {
                let Some(message) = download_progress(received, total) else { return };
                if message == report.message { return; }
                report.message = message;
                progress(report.clone());
            })?;
            Ok((update, checksum))
        })();
        match result {
            Ok((update, checksum)) => {
                report.phase = "ready";
                report.message = "更新已下载并校验，确认后重启安装。".into();
                Ok(DownloadedUpdate { update, checksum, kind, report })
            }
            Err(message) => {
                report.phase = "error";
                report.message = message;
                Err(report)
            }
        }
    }
}

/// Verified download held by the running browser. No installer files are staged
/// and no helper is launched until the user confirms this particular offer.
#[derive(Debug)]
pub struct DownloadedUpdate {
    update: PreparedUpdate,
    checksum: String,
    kind: PackageKind,
    pub report: Report,
}

impl DownloadedUpdate {
    pub fn prepare(self, progress: impl Fn(Report)) -> Result<(PreparedUpdate, Report), Report> {
        let Self { update, checksum, kind, mut report } = self;
        let result = (|| {
            // The package may have been waiting for approval for a long time.
            if !sha256_file(&update.package())?.eq_ignore_ascii_case(&checksum) {
                return Err("更新包校验失败，已取消安装。".into());
            }
            if kind == PackageKind::Portable {
                report.phase = "extracting";
                report.message = "正在解压更新包。".into();
                progress(report.clone());
            }
            update.stage()
        })();
        match result {
            Ok(()) => {
                report.phase = "installing";
                report.message = "正在安装更新，Rove 即将重启。".into();
                Ok((update, report))
            }
            Err(message) => {
                report.phase = "error";
                report.message = message;
                Err(report)
            }
        }
    }
}

fn report(channel: Channel, outcome: Result<&Outcome, &str>) -> Report {
    if channel == Channel::Canary {
        return canary_report(outcome);
    }
    match outcome {
        Ok(Outcome::Current) => Report {
            phase: "current",
            channel: channel.as_str(),
            version: CURRENT.into(),
            message: format!("{} 通道已是最新版本 {CURRENT}。", channel.label()),
        },
        Ok(Outcome::Ahead { remote }) => Report {
            phase: "ahead",
            channel: channel.as_str(),
            version: remote.clone(),
            message: format!("当前版本 {CURRENT} 比 {} 通道的 {remote} 更新。", channel.label()),
        },
        Ok(Outcome::Available(release)) => {
            let notes = brief(&release.notes);
            let message = if notes.is_empty() {
                format!("发现新版本 {}。", release.version_text)
            } else {
                format!("发现新版本 {}。{notes}", release.version_text)
            };
            Report { phase: "available", channel: channel.as_str(), version: release.version_text.clone(), message }
        }
        Err(message) => Report::new(channel, "error", message),
    }
}
fn canary_report(outcome: Result<&Outcome, &str>) -> Report {
    match outcome {
        Ok(Outcome::Current) => {
            let sha = running_commit().map(short_sha).unwrap_or_else(|| "未知".into());
            Report { phase: "current", channel: "canary", version: sha.clone(), message: format!("Canary 已是最新构建 {sha}。") }
        }
        Ok(Outcome::Available(release)) => {
            let sha = release.canary.as_ref().map(|build| short_sha(&build.commit)).unwrap_or_else(|| "未知".into());
            Report {
                phase: "available",
                channel: "canary",
                version: sha.clone(),
                message: format!("发现新的 Canary 构建 {sha}（{}）。", release.version_text),
            }
        }
        Ok(Outcome::Ahead { remote }) => Report {
            phase: "ahead",
            channel: "canary",
            version: remote.clone(),
            message: "Canary 构建还没有新的安装包。".into(),
        },
        Err(message) => Report::new(Channel::Canary, "error", message),
    }
}
fn lookup(channel: Channel, kind: PackageKind, source: Source, task: &UpdateTask) -> Result<Outcome, String> {
    match channel {
        Channel::Preview => {
            let body = get_text(task, UPDATE_FEED, allowed_feed, "application/json", JSON_LIMIT)?;
            let release = parse_feed(&body, kind)?;
            let current = parse_version(CURRENT).map(|(version, _)| version).ok_or("无法识别当前版本。")?;
            Ok(judge(&current, release))
        }
        Channel::Canary => lookup_canary(kind, source, task),
    }
}
fn judge(current: &Version, release: Release) -> Outcome {
    match release.version.cmp(current) {
        Ordering::Greater => Outcome::Available(release),
        Ordering::Equal => Outcome::Current,
        Ordering::Less => Outcome::Ahead { remote: release.version_text },
    }
}

fn parse_feed(body: &str, kind: PackageKind) -> Result<Release, String> {
    let feed: Value = serde_json::from_str(body).map_err(|_| "无法读取更新清单。")?;
    let entry = feed.get("preview").ok_or("更新清单缺少该通道的信息。")?;
    if entry.is_null() {
        return Err("这个通道还没有发布。".into());
    }
    parse_preview(entry, kind)
}

fn parse_preview(value: &Value, kind: PackageKind) -> Result<Release, String> {
    value.as_array().ok_or("无法读取 Preview 发布信息。")?.iter()
        .filter(|item| item["draft"].as_bool() != Some(true))
        .filter_map(|item| release_from_github(item, kind).ok())
        .filter(|release| release.checksum.is_some() || release.checksum_url.is_some())
        .max_by(|a, b| a.version.cmp(&b.version))
        .ok_or_else(|| "Preview 通道还没有适用于当前 Rove 的更新包。".into())
}
pub fn running_commit() -> Option<&'static str> {
    COMMIT.map(str::trim).filter(|sha| is_commit(sha))
}
fn is_commit(sha: &str) -> bool {
    sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit())
}
fn short_sha(sha: &str) -> String {
    if is_commit(sha) { sha[..8].to_ascii_lowercase() } else { "未知".into() }
}
fn drive_file_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if !trusted_https(&url) || url.host_str() != Some("drive.google.com") || url.path() != "/open" {
        return None;
    }
    let mut params = url.query_pairs();
    let (key, id) = params.next()?;
    if key != "id" || params.next().is_some() || !valid_drive_id(&id) || url.fragment().is_some() {
        return None;
    }
    Some(format!("https://drive.google.com/open?id={id}"))
}

fn valid_drive_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn release_from_github(item: &Value, kind: PackageKind) -> Result<Release, String> {
    let tag = item.get("tag_name").and_then(Value::as_str).ok_or("无法识别发布版本。")?;
    let (version, version_text) = parse_version(tag).ok_or("无法识别发布版本。")?;
    let notes = item.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    let assets = item.get("assets").and_then(Value::as_array).ok_or("这个版本没有 Windows 安装包。")?;
    let mut package = None;
    let mut checksum_url = None;
    for asset in assets {
        let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        let raw = asset.get("browser_download_url").and_then(Value::as_str).unwrap_or("");
        if name == "SHA256SUMS.txt" {
            checksum_url = Some(github_asset_url(raw, tag, name)?);
            continue;
        }
        if package_version(name, kind) != Some(version_text.as_str()) { continue; }
        let url = github_asset_url(raw, tag, name)?;
        let digest = github_asset_digest(asset);
        let drive_url = asset["drive_url"].as_str().and_then(drive_file_url);
        package = Some((name.to_owned(), url, digest, drive_url));
    }
    let Some((asset_name, asset_url, checksum, drive_url)) = package else { return Err("这个版本没有适用于当前 Rove 的更新包。".into()); };
    Ok(Release { version, version_text, tag: tag.into(), notes, asset_name, asset_url, checksum_url, checksum, canary: None, drive_url })
}
fn github_asset_digest(asset: &Value) -> Option<String> {
    let digest = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    sha256_digest(digest).then(|| digest.to_ascii_lowercase())
}
fn package_version(name: &str, kind: PackageKind) -> Option<&str> {
    let version = name.strip_prefix("Rove-")?.strip_suffix(kind.suffix())?;
    (!version.is_empty()
        && version.len() <= 80
        && !version.contains("..")
        && version.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')))
        .then_some(version)
}
fn github_asset_url(raw: &str, tag: &str, name: &str) -> Result<String, String> {
    let url = Url::parse(raw).map_err(|_| "发布文件地址无效。")?;
    // The shared feed still advertises the original path for older clients.
    // Validate both paths exactly, then download from the current repository.
    let expected = format!("/zeroformai/rove/releases/download/{tag}/{name}");
    let legacy = format!("/haitang000/RoveBrowser/releases/download/{tag}/{name}");
    let path = request_target(&url)?;
    if !trusted_https(&url) || url.host_str() != Some("github.com") || url.fragment().is_some()
        || (path != expected && path != legacy)
    {
        return Err("发布文件不在该版本的发布页上。".into());
    }
    Ok(format!("https://github.com{expected}"))
}
fn trusted_https(url: &Url) -> bool {
    url.scheme() == "https" && matches!(url.port(), None | Some(443)) && url.username().is_empty() && url.password().is_none()
}
fn allowed_feed(url: &Url) -> bool {
    url.as_str() == UPDATE_FEED
}
fn allowed_download(url: &Url) -> bool {
    trusted_https(url)
        && url.host_str().is_some_and(|host| host == "github.com" || host.ends_with(".githubusercontent.com"))
}
fn brief(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch == ' ' && out.ends_with(' ') { continue; }
        out.push(ch);
        if out.chars().count() == 160 { break; }
    }
    let trimmed = out.trim().to_string();
    if text.chars().count() > 160 && !trimmed.is_empty() { format!("{trimmed}…") } else { trimmed }
}

fn drive_download_url(share: &str) -> Option<Url> {
    let share = Url::parse(&drive_file_url(share)?).ok()?;
    let (_, id) = share.query_pairs().next()?;
    let mut url = Url::parse("https://drive.usercontent.google.com/download").ok()?;
    url.query_pairs_mut().append_pair("id", &id).append_pair("export", "download").append_pair("confirm", "t");
    Some(url)
}

fn allowed_drive_download(url: &Url) -> bool {
    trusted_https(url) && url.fragment().is_none() && url.host_str() == Some("drive.usercontent.google.com")
        && url.path() == "/download"
}

fn gitlab_json(task: &UpdateTask, path: &str) -> Result<Value, String> {
    let raw = format!("{GITLAB_PROJECT}/{path}");
    let body = get_text(task, &raw, |url| url.as_str() == raw, "application/json", JSON_LIMIT)?;
    serde_json::from_str(&body).map_err(|_| "无法读取 GitLab 构建信息。".into())
}

fn gitlab_pipelines(data: &Value, reference: &str, expected_sha: Option<&str>) -> Vec<(u64, String)> {
    let mut pipelines: Vec<_> = data.as_array().into_iter().flatten()
        .filter(|p| p["ref"].as_str() == Some(reference) && p["status"] == "success")
        .filter(|p| p["sha"].as_str().filter(|sha| is_commit(sha))
            .is_some_and(|sha| expected_sha.is_none_or(|expected| sha.eq_ignore_ascii_case(expected))))
        .filter_map(|p| p["id"].as_u64().filter(|id| *id > 0)
            .zip(p["sha"].as_str().map(str::to_ascii_lowercase)))
        .collect();
    pipelines.sort_by(|a, b| b.0.cmp(&a.0));
    pipelines.truncate(5);
    pipelines
}

fn gitlab_pipeline_ids(data: &Value, reference: &str, expected_sha: Option<&str>) -> Vec<u64> {
    gitlab_pipelines(data, reference, expected_sha).into_iter().map(|(id, _)| id).collect()
}

fn gitlab_job_id(data: &Value, reference: &str) -> Option<u64> {
    data.as_array()?.iter()
        .find(|job| job["name"] == "windows-installer" && job["status"] == "success"
            && job["ref"].as_str() == Some(reference) && job["artifacts_file"]["filename"].as_str().is_some_and(|name| !name.is_empty()))
        .and_then(|job| job["id"].as_u64()).filter(|id| *id > 0)
}

fn allowed_gitlab_download(url: &Url) -> bool {
    trusted_https(url) && url.host_str() == Some(GITLAB_HOST) && url.fragment().is_none()
        && url.query().is_none()
        && url.path().starts_with("/api/v4/projects/2/jobs/")
        && url.path().contains("/artifacts/release/")
}

fn canary_package_from_sums(sums: &str, kind: PackageKind) -> Option<(Version, String, String, String)> {
    let mut best = None;
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(file)) = (parts.next(), parts.next()) else { continue; };
        if parts.next().is_some() || !sha256_digest(hash) { continue; }
        let Some(version_text) = package_version(file, kind) else { continue; };
        let Some((version, _)) = parse_version(version_text) else { continue; };
        let replace = best.as_ref().is_none_or(|(current, _, _, _)| version > *current);
        if replace {
            best = Some((version, version_text.to_owned(), file.to_owned(), hash.to_ascii_lowercase()));
        }
    }
    best
}

fn canary_drive_url(task: &UpdateTask, commit: &str, kind: PackageKind) -> Option<String> {
    let body = get_text(task, UPDATE_FEED, allowed_feed, "application/json", JSON_LIMIT).ok()?;
    let feed: Value = serde_json::from_str(&body).ok()?;
    let item = feed.get("canary")?;
    if item["tag_name"] != "canary" || item["draft"] != false || item["prerelease"] != true {
        return None;
    }
    let manifest = item["body"].as_str()?.lines().find_map(|line| {
        line.strip_prefix("<!-- rove-canary: ")?.strip_suffix(" -->")
    })?;
    let build: Value = serde_json::from_str(manifest).ok()?;
    if !build["commit"].as_str()?.eq_ignore_ascii_case(commit) {
        return None;
    }
    let drive_key = match kind { PackageKind::Setup => "setupDrive", PackageKind::Portable => "portableDrive" };
    build[drive_key].as_str().and_then(drive_file_url)
}

fn lookup_canary(kind: PackageKind, source: Source, task: &UpdateTask) -> Result<Outcome, String> {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("ref", "main").append_pair("status", "success")
        .append_pair("order_by", "id").append_pair("sort", "desc").append_pair("per_page", "5");
    let data = gitlab_json(task, &format!("pipelines?{}", query.finish()))?;
    let pipelines = gitlab_pipelines(&data, "main", None);
    if pipelines.is_empty() { return Err("Canary 通道还没有构建。".into()); }
    let running = running_commit();
    let running_run = CANARY_RUN.and_then(|run| run.parse().ok());
    let mut last_error = None;
    for (pipeline, sha) in pipelines {
        if running_run.is_some_and(|run| run > pipeline) {
            return Ok(Outcome::Current);
        }
        let jobs = match gitlab_json(task, &format!("pipelines/{pipeline}/jobs?per_page=50")) {
            Ok(jobs) => jobs,
            Err(error) => { last_error = Some(error); continue; }
        };
        let Some(job) = gitlab_job_id(&jobs, "main") else { continue; };
        let base = format!("{GITLAB_PROJECT}/jobs/{job}/artifacts/release");
        let marker = format!("{base}/ROVE-CANARY-COMMIT.txt");
        let build = match get_text(task, &marker, |url| allowed_gitlab_download(url) && url.as_str() == marker, "text/plain", 256) {
            Ok(build) => build,
            Err(error) => { last_error = Some(error); continue; }
        };
        if !build.trim().eq_ignore_ascii_case(&sha) { continue; }
        let sums = format!("{base}/SHA256SUMS.txt");
        let sums = match get_text(task, &sums, |url| allowed_gitlab_download(url) && url.as_str() == sums, "text/plain", SUM_LIMIT) {
            Ok(sums) => sums,
            Err(error) => { last_error = Some(error); continue; }
        };
        let Some((version, version_text, asset_name, checksum)) = canary_package_from_sums(&sums, kind) else { continue; };
        let asset_url = format!("{base}/{asset_name}");
        let drive_url = if source == Source::GoogleDrive { canary_drive_url(task, &sha, kind) } else { None };
        let release = Release {
            version, version_text, tag: "canary".into(), notes: String::new(), asset_name,
            asset_url,
            checksum_url: None, checksum: Some(checksum), canary: Some(CanaryBuild { commit: sha.clone(), run: pipeline }), drive_url,
        };
        if release.canary.as_ref().is_some_and(|build| build.already_installed(running, running_run)) {
            return Ok(Outcome::Current);
        }
        return Ok(Outcome::Available(release));
    }
    Err(last_error.unwrap_or_else(|| "Canary 通道还没有适用于当前 Rove 的更新包。".into()))
}

fn gitlab_package(mut release: Release, channel: Channel, kind: PackageKind, task: &UpdateTask) -> Result<Release, String> {
    // Use the same release chosen from the canonical manifest. Never silently
    // substitute an older Canary if its GitLab mirror is still building.
    let reference = if channel == Channel::Canary { "main" } else { &release.tag };
    let expected_sha = release.canary.as_ref().map(|build| build.commit.as_str());
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("ref", reference).append_pair("status", "success").append_pair("per_page", "5");
    if let Some(sha) = expected_sha { query.append_pair("sha", sha); }
    let data = gitlab_json(task, &format!("pipelines?{}", query.finish()))?;
    for id in gitlab_pipeline_ids(&data, reference, expected_sha) {
        let jobs = gitlab_json(task, &format!("pipelines/{id}/jobs?per_page=50"))?;
        let Some(job) = gitlab_job_id(&jobs, reference) else { continue; };
        let base = format!("{GITLAB_PROJECT}/jobs/{job}/artifacts/release");
        if let Some(sha) = expected_sha {
            let marker = format!("{base}/ROVE-CANARY-COMMIT.txt");
            let Ok(build) = get_text(task, &marker, |url| url.as_str() == marker, "text/plain", 256) else { continue; };
            if !build.trim().eq_ignore_ascii_case(sha) { continue; }
        }
        let sums = format!("{base}/SHA256SUMS.txt");
        let sums = get_text(task, &sums, |url| allowed_gitlab_download(url) && url.as_str() == sums, "text/plain", SUM_LIMIT)?;
        let name = format!("Rove-{}{}", release.version_text, kind.suffix());
        let Some(checksum) = checksum_for(&sums, &name) else { continue; };
        release.asset_url = format!("{base}/{name}");
        release.asset_name = name;
        release.checksum = Some(checksum);
        release.checksum_url = None;
        return Ok(release);
    }
    Err("该版本的 GitLab 更新包暂不可用，请稍后重试或切换来源。".into())
}

fn download(
    task: &UpdateTask,
    release: &Release,
    source: Source,
    path: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<String, String> {
    let url = match source {
        Source::GoogleDrive => release.drive_url.as_deref().and_then(drive_download_url)
            .ok_or("该版本的 Google Drive 更新包暂不可用，请稍后重试或切换来源。")?,
        _ => Url::parse(&release.asset_url).map_err(|_| "发布文件地址无效。")?,
    };
    let allowed = match source {
        Source::Github => allowed_download as fn(&Url) -> bool,
        Source::GoogleDrive => allowed_drive_download,
        Source::Gitlab => allowed_gitlab_download,
    };
    let expected = if let Some(expected) = &release.checksum {
        expected.clone()
    } else if let Some(checksum) = &release.checksum_url {
        let sums = get_text(task, checksum, allowed_download, "text/plain", SUM_LIMIT)?;
        checksum_for(&sums, &release.asset_name).ok_or("找不到这个更新包的校验值。")?
    } else {
        return Err("发布页缺少更新包的 SHA-256 校验值。".into());
    };
    task.ensure_active()?;
    let cache_key = format!("{}-{}", source.as_str(), release.asset_name);
    if let Some(cached) = crate::update_cache::open(&cache_key, PACKAGE_LIMIT) {
        if restore_package(cached, path, &expected) {
            return Ok(expected);
        }
    }
    save_to(task, &url, allowed, path, PACKAGE_LIMIT, progress)?;
    task.ensure_active()?;
    if !sha256_file(path)?.eq_ignore_ascii_case(&expected) {
        return Err("更新包校验失败，已取消安装。".into());
    }
    crate::update_cache::store(&cache_key, |file| {
        std::io::copy(&mut std::fs::File::open(path)?, file).map(|_| ())
    });
    Ok(expected)
}

fn restore_package(mut cached: impl Read, path: &Path, expected: &str) -> bool {
    let Ok(mut file) = std::fs::File::create_new(path) else { return false };
    let copied = std::io::copy(&mut cached, &mut file);
    drop(file);
    if copied.is_ok() && sha256_file(path).is_ok_and(|hash| hash.eq_ignore_ascii_case(expected)) {
        return true;
    }
    let _ = std::fs::remove_file(path);
    false
}
/// Percent when the server sent a length, otherwise the size saved so far.
fn download_progress(received: u64, total: Option<u64>) -> Option<String> {
    let label = if let Some(total) = total.filter(|total| *total > 0) {
        let percent = received.saturating_mul(100) / total;
        format!("{}%", percent.min(100))
    } else if received > 0 {
        format_bytes(received)
    } else {
        return None;
    };
    Some(format!("正在下载并校验更新包（{label}）。"))
}
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let whole = unit == 0 || value >= 10.0 || (value - value.round()).abs() < 1e-9;
    if whole {
        format!("{} {}", value.round() as u64, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
fn sha256_digest(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(file)) = (parts.next(), parts.next()) else { continue; };
        if parts.next().is_some() { continue; }
        if file.trim_start_matches('*') == name && sha256_digest(hash) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|_| "无法读取安装包。")?;
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE(std::ptr::null_mut());
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS::default()).is_err() {
            return Err("无法计算校验值。".into());
        }
        let mut hash = BCRYPT_HASH_HANDLE(std::ptr::null_mut());
        if BCryptCreateHash(alg, &mut hash, None, None, 0).is_err() {
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            return Err("无法计算校验值。".into());
        }
        let mut buf = [0u8; 65536];
        loop {
            let read = match file.read(&mut buf) {
                Ok(read) => read,
                Err(_) => {
                    let _ = BCryptDestroyHash(hash);
                    let _ = BCryptCloseAlgorithmProvider(alg, 0);
                    return Err("无法读取安装包。".into());
                }
            };
            if read == 0 { break; }
            if BCryptHashData(hash, &buf[..read], 0).is_err() {
                let _ = BCryptDestroyHash(hash);
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err("无法计算校验值。".into());
            }
        }
        let mut out = [0u8; 32];
        let finished = BCryptFinishHash(hash, &mut out, 0);
        let _ = BCryptDestroyHash(hash);
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        if finished.is_err() { return Err("无法计算校验值。".into()); }
        Ok(out.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}
fn get_text(task: &UpdateTask, raw: &str, allowed: impl Fn(&Url) -> bool, accept: &str, max: u64) -> Result<String, String> {
    task.ensure_active()?;
    let url = Url::parse(raw).map_err(|_| "更新地址无效。")?;
    let mut body = Vec::new();
    https::fetch(&url, allowed, accept, max, METADATA_TIMEOUTS, &mut |chunk| {
        task.ensure_active()?;
        body.extend_from_slice(chunk);
        Ok(())
    }).map_err(fetch_error)?;
    if body.is_empty() { return Err("更新服务器没有返回发布信息。".into()); }
    String::from_utf8(body).map_err(|_| "更新服务器返回了无法识别的内容。".into())
}
fn save_to(
    task: &UpdateTask,
    url: &Url,
    allowed: impl Fn(&Url) -> bool,
    path: &Path,
    max: u64,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    task.ensure_active()?;
    let mut file = std::fs::File::create_new(path).map_err(|_| "无法保存安装包。")?;
    let result = https::fetch_with_progress(url, allowed, "application/octet-stream", max, DOWNLOAD_TIMEOUTS, &mut |chunk| {
        task.ensure_active()?;
        file.write_all(chunk).map_err(|_| "无法保存安装包。".into())
    }, progress).map_err(fetch_error);
    drop(file);
    if result.is_err() { let _ = std::fs::remove_file(path); }
    result
}
fn fetch_error(error: https::Error) -> String {
    match error {
        https::Error::InvalidUrl => "更新地址不在该通道的服务器上。".into(),
        https::Error::RedirectLimit => "更新地址重定向过多。".into(),
        https::Error::Transport => "无法连接更新服务器，请稍后再试。".into(),
        https::Error::Status(status) => {
            eprintln!("Rove update: HTTP {status}");
            status_message(status)
        }
        https::Error::TooLarge => "更新服务器返回的内容过大。".into(),
        https::Error::Write(message) => message,
    }
}
fn status_message(status: u32) -> String {
    if status == 403 || status == 429 { "更新服务器暂时限制了检查，请稍后再试。".into() }
    else if status == 404 { "这个通道还没有发布。".into() }
    else { "更新服务器没有返回发布信息。".into() }
}
fn request_target(url: &Url) -> Result<String, String> {
    https::target(url)
        .ok()
        .map(str::to_owned)
        .ok_or_else(|| "更新地址无效。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn version(tag: &str) -> Version { parse_version(tag).unwrap().0 }
    #[test]
    fn gitlab_mirrors_match_the_requested_ref_and_canary_commit() {
        let sha = "f9399f8428c55ac0f2fb0a7ba3ea0ed06d184276";
        let pipelines = serde_json::json!([
            {"id": 1, "ref": "main", "status": "success", "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"id": 2, "ref": "main", "status": "failed", "sha": sha},
            {"id": 3, "ref": "v0.1.5", "status": "success", "sha": sha},
            {"id": 4, "ref": "main", "status": "success", "sha": sha},
        ]);
        assert_eq!(gitlab_pipeline_ids(&pipelines, "main", Some(sha)), vec![4]);
        assert_eq!(gitlab_pipeline_ids(&pipelines, "v0.1.5", None), vec![3]);
        let jobs = serde_json::json!([
            {"id": 5, "name": "frontend", "status": "success", "ref": "main"},
            {"id": 6, "name": "windows-installer", "status": "success", "ref": "v0.1.5",
             "artifacts_file": {"filename": "x64.zip"}},
            {"id": 7, "name": "windows-installer", "status": "success", "ref": "main",
             "artifacts_file": {"filename": "x64.zip"}},
        ]);
        assert_eq!(gitlab_job_id(&jobs, "main"), Some(7));
        assert!(allowed_gitlab_download(&Url::parse("https://git.fuckanthropic.today/api/v4/projects/2/jobs/7/artifacts/release/x.zip").unwrap()));
        assert!(!allowed_gitlab_download(&Url::parse("https://git.fuckanthropic.today/api/v4/projects/3/jobs/7/artifacts/release/x.zip").unwrap()));
        assert!(!allowed_gitlab_download(&Url::parse("https://git.fuckanthropic.today.bad.example/api/v4/projects/2/jobs/7/artifacts/release/x.zip").unwrap()));
        assert!(!allowed_gitlab_download(&Url::parse("https://hub.haitang000.cn/api/v4/projects/2/jobs/7/artifacts/release/x.zip").unwrap()));
    }
    #[test]
    fn drive_shared_ids_resolve_to_the_allowlisted_download_endpoint() {
        let url = drive_download_url("https://drive.google.com/open?id=setup_abc").unwrap();
        assert_eq!(url.as_str(), "https://drive.usercontent.google.com/download?id=setup_abc&export=download&confirm=t");
        assert!(allowed_drive_download(&url));
        assert!(drive_download_url("https://drive.google.com/open?id=setup_abc&redirect=bad").is_none());
        assert!(!allowed_drive_download(&Url::parse("https://drive.usercontent.google.com.bad.example/download").unwrap()));
    }
    #[test]
    fn cached_package_must_match_the_latest_checksum() {
        let path = std::env::temp_dir().join(format!("rove-cache-test-{}", Uuid::new_v4()));
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(!restore_package(&b"bad"[..], &path, expected));
        assert!(!path.exists());
        assert!(restore_package(&b"abc"[..], &path, expected));
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn a_download_changed_while_waiting_cannot_be_staged() {
        let directory = std::env::temp_dir().join(format!("rove-update-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let target = directory.join("Rove.exe");
        std::fs::write(&target, b"MZ original executable").unwrap();
        let kind = PackageKind::Setup;
        let update = PreparedUpdate::new(target, kind).unwrap();
        let package = update.package();
        std::fs::write(&package, b"MZ verified installer").unwrap();
        let checksum = sha256_file(&package).unwrap();
        let report = Report::new(Channel::Preview, "ready", "");
        let downloaded = DownloadedUpdate { update, checksum, kind, report };
        assert_eq!(std::fs::read_dir(package.parent().unwrap()).unwrap().count(), 1);
        std::fs::write(&package, b"MZ changed installer").unwrap();

        let result = downloaded.prepare(|_| panic!("should not stage a changed package"));
        assert!(matches!(result, Err(Report { phase: "error", .. })));
        assert!(!package.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn versions_follow_semver_and_preview_does_not_downgrade_to_canary() {
        assert!(version("v0.1.3") > version("0.1.2"));
        assert!(version("0.1.2") > version("0.1.2-canary.1"));
        assert!(version("0.1.3-canary.1") > version("0.1.2"));
        assert!(version("0.1.3-canary.2") > version("0.1.3-canary.1"));
        assert!(version("1.0.0-alpha") < version("1.0.0-alpha.1"));
        assert!(version("1.0.0-alpha.1") < version("1.0.0-alpha.beta"));
        assert!(version("1.0.0-rc.1") < version("1.0.0"));
        assert!(parse_version("v0.1").is_none());
        assert!(parse_version("latest").is_none());
    }
    #[test]
    fn github_release_selects_the_package_for_each_installation() {
        let body = r#"{
            "tag_name":"v0.2.0",
            "body":"窗口拖动\n修复",
            "assets":[
                {"name":"Rove-0.2.0-windows-x64.zip","browser_download_url":"https://github.com/haitang000/RoveBrowser/releases/download/v0.2.0/Rove-0.2.0-windows-x64.zip","digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                {"name":"Rove-0.2.0-windows-x64-setup.exe","browser_download_url":"https://github.com/haitang000/RoveBrowser/releases/download/v0.2.0/Rove-0.2.0-windows-x64-setup.exe"},
                {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/haitang000/RoveBrowser/releases/download/v0.2.0/SHA256SUMS.txt"}
            ]
        }"#;
        let release = release_from_github(&serde_json::from_str(body).unwrap(), PackageKind::Setup).unwrap();
        assert_eq!(release.version_text, "0.2.0");
        assert!(release.asset_url.contains("setup.exe"));
        assert!(release.checksum_url.is_some());
        let portable = release_from_github(&serde_json::from_str(body).unwrap(), PackageKind::Portable).unwrap();
        assert!(portable.asset_url.ends_with("-windows-x64.zip"));
        assert_eq!(portable.checksum, Some("a".repeat(64)));
        let hostile = r#"{
            "tag_name":"v9.9.9",
            "assets":[{"name":"Rove-9.9.9-windows-x64-setup.exe","browser_download_url":"https://evil.example/Rove-9.9.9-windows-x64-setup.exe"}]
        }"#;
        assert!(release_from_github(&serde_json::from_str(hostile).unwrap(), PackageKind::Setup).is_err());
    }
    #[test]
    fn preview_upgrade_accepts_both_repository_paths_without_downgrading_stable() {
        let tag = "v0.2.0-beta1";
        for kind in [PackageKind::Setup, PackageKind::Portable] {
            let name = format!("Rove-0.2.0-beta1{}", kind.suffix());
            let base = format!("https://github.com/zeroformai/rove/releases/download/{tag}");
            for repo in ["haitang000/RoveBrowser", "zeroformai/rove"] {
                let source = format!("https://github.com/{repo}/releases/download/{tag}");
                let feed = serde_json::json!({"preview":[
                    {"tag_name":"v0.1.6", "assets":[asset("v0.1.6", &format!("Rove-0.1.6{}", kind.suffix()))]},
                    {"tag_name":tag, "prerelease":true, "assets":[
                        {"name":name, "browser_download_url":format!("{source}/{name}")},
                        {"name":"SHA256SUMS.txt", "browser_download_url":format!("{source}/SHA256SUMS.txt")}
                    ]}
                ]}).to_string();
                let release = parse_feed(&feed, kind).unwrap();
                assert_eq!(release.asset_url, format!("{base}/{name}"));
                assert_eq!(release.checksum_url, Some(format!("{base}/SHA256SUMS.txt")));
                assert!(matches!(judge(&version("0.1.6"), release.clone()), Outcome::Available(_)));
                assert!(matches!(judge(&version(tag), release.clone()), Outcome::Current));
                assert!(matches!(judge(&version("0.2.0"), release), Outcome::Ahead { .. }));
            }
            for url in [
                format!("{base}/{name}?extra=1"),
                format!("{base}/{name}#extra"),
                format!("{base}/{name}").replace("/zeroformai/", "/other/"),
                format!("{base}/{name}").replace("/v0.2.0-beta1/", "/v0.1.6/"),
            ] {
                assert!(github_asset_url(&url, tag, &name).is_err());
            }
        }
    }
    #[test]
    fn preview_selects_versioned_releases_including_prereleases() {
        let release = |version: &str, draft| {
            let tag = format!("v{version}");
            serde_json::json!({"tag_name":tag, "draft":draft, "prerelease":version.contains('-'),
                "assets":[asset(&tag, &format!("Rove-{version}-windows-x64-setup.exe"))]})
        };
        let body = serde_json::json!([
            {"tag_name":"canary","draft":false,"prerelease":true,"assets":[]},
            release("0.1.3-beta.2", false),
            release("0.1.5", true),
            release("0.1.2", false),
        ]);
        let feed = serde_json::json!({"preview":body, "canary":null}).to_string();
        assert_eq!(parse_feed(&feed, PackageKind::Setup).unwrap().version_text, "0.1.3-beta.2");
        let body = serde_json::json!([release("0.1.3", false), release("0.1.3-beta.2", false)]);
        assert_eq!(parse_preview(&body, PackageKind::Setup).unwrap().version_text, "0.1.3");
    }

    fn asset(tag: &str, name: &str) -> Value {
        serde_json::json!({
            "name":name,
            "browser_download_url":format!("https://github.com/haitang000/RoveBrowser/releases/download/{tag}/{name}"),
            "digest":format!("sha256:{}", "a".repeat(64))
        })
    }

    #[test]
    fn canary_packages_come_from_gitlab_artifacts_not_github() {
        let commit = "f99534f3508fdff6f7d17faf0a28d7cb54c99e38";
        let hash = "a".repeat(64);
        let sums = format!(
            "{hash}  Rove-0.1.2-windows-x64-setup.exe\n{}  Rove-0.1.2-windows-x64.zip\n",
            "b".repeat(64)
        );
        let (_, version_text, asset_name, checksum) = canary_package_from_sums(&sums, PackageKind::Setup).unwrap();
        assert_eq!(version_text, "0.1.2");
        assert_eq!(asset_name, "Rove-0.1.2-windows-x64-setup.exe");
        assert_eq!(checksum, hash);
        let (_, _, archive, _) = canary_package_from_sums(&sums, PackageKind::Portable).unwrap();
        assert_eq!(archive, "Rove-0.1.2-windows-x64.zip");
        assert!(canary_package_from_sums("not-a-hash  Rove-0.1.2-windows-x64-setup.exe\n", PackageKind::Setup).is_none());
        let build = CanaryBuild { commit: commit.into(), run: 147 };
        assert_eq!(build.commit, commit);
        assert!(build.already_installed(Some(commit), None));
        assert!(build.already_installed(Some(&commit.to_ascii_uppercase()), Some(146)));
        assert!(!build.already_installed(Some(&commit[..8]), Some(146)));
        assert!(build.already_installed(Some("different-commit"), Some(148)));
        assert!(!build.already_installed(Some("different-commit"), Some(146)));
        let report = check(Channel::Canary, Source::Github, &UpdateTask::default()).unwrap_err();
        assert!(report.message.contains("GitHub"));
    }

    #[test]
    fn update_checks_accept_only_the_public_static_feed() {
        assert!(allowed_feed(&Url::parse(UPDATE_FEED).unwrap()));
        for url in [
            "https://api.github.com/repos/haitang000/RoveBrowser/releases",
            "https://raw.githubusercontent.com/haitang000/RoveBrowser/main/updates.json",
            "https://raw.githubusercontent.com/other/RoveBrowser/refs/heads/update-feed/updates.json",
        ] {
            assert!(!allowed_feed(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[test]
    fn drive_links_cannot_open_other_hosts_or_redirect_endpoints() {
        for url in [
            "https://drive.google.com.bad.example/open?id=good",
            "https://drive.google.com@bad.example/open?id=good",
            "https://drive.google.com/open?id=good&continue=https://bad.example",
            "https://drive.google.com/url?id=good",
            "https://drive.google.com/open?id=https%3A%2F%2Fbad.example",
        ] {
            assert!(drive_file_url(url).is_none(), "{url}");
        }
    }
    #[test]
    fn download_progress_is_shown_in_parentheses() {
        assert_eq!(download_progress(0, Some(1000)).as_deref(), Some("正在下载并校验更新包（0%）。"));
        assert_eq!(download_progress(420, Some(1000)).as_deref(), Some("正在下载并校验更新包（42%）。"));
        assert_eq!(download_progress(1000, Some(1000)).as_deref(), Some("正在下载并校验更新包（100%）。"));
        assert_eq!(download_progress(1500, Some(1000)).as_deref(), Some("正在下载并校验更新包（100%）。"));
        assert_eq!(download_progress(1536, None).as_deref(), Some("正在下载并校验更新包（1.5 KB）。"));
        assert_eq!(download_progress(10 * 1024 * 1024, None).as_deref(), Some("正在下载并校验更新包（10 MB）。"));
        assert!(download_progress(0, None).is_none());
        assert!(download_progress(0, Some(0)).is_none());
    }
    #[test]
    fn checksum_lines_match_the_installer_name() {
        let hash = "a".repeat(64);
        let sums = format!("{hash}  Rove-0.2.0-windows-x64-setup.exe\n{}  other.zip\n", "b".repeat(64));
        assert_eq!(checksum_for(&sums, "Rove-0.2.0-windows-x64-setup.exe").as_deref(), Some(hash.as_str()));
        assert!(checksum_for(&sums, "missing.exe").is_none());
    }
    #[test]
    fn judging_a_release_offers_only_a_newer_version() {
        let older = release_from_github(&serde_json::from_str(r#"{
            "tag_name":"v0.0.1",
            "assets":[{"name":"Rove-0.0.1-windows-x64-setup.exe","browser_download_url":"https://github.com/haitang000/RoveBrowser/releases/download/v0.0.1/Rove-0.0.1-windows-x64-setup.exe"}]
        }"#).unwrap(), PackageKind::Setup).unwrap();
        let current = parse_version(CURRENT).unwrap().0;
        assert!(matches!(judge(&current, older), Outcome::Ahead { .. }));
    }
}
