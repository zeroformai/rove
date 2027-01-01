//! Updates for the official, user-owned Linux x64 Canary tarball.
use crate::update_task::UpdateTask;
use flate2::read::GzDecoder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use soup::{gio::{self, prelude::*}, prelude::SessionExt, Message, MessageFlags, Session, Status};
use url::Url;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::{fs::{MetadataExt, OpenOptionsExt, PermissionsExt}, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const GITLAB_HOST: &str = "git.fuckanthropic.today";
const GITLAB_PROJECT: &str = "https://git.fuckanthropic.today/api/v4/projects/2";
const MARKER: &str = ".rove-linux-portable";
const MARKER_CONTENT: &str = "rove-linux-x64-v1\n";
const CLEANUP_ARG: &str = "--rove-linux-update=";
const PACKAGE_LIMIT: usize = 128 * 1024 * 1024;
const BINARY_LIMIT: usize = 96 * 1024 * 1024;

pub enum Check {
    Current,
    Ready(Download),
}

pub struct Download {
    pub id: String,
    pub version: String,
    binary: Vec<u8>,
}

struct Release {
    version: String,
    asset: String,
    entry: String,
    checksum: String,
    commit: String,
}

fn is_commit(sha: &str) -> bool {
    sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn running_commit() -> Option<&'static str> {
    option_env!("ROVE_CANARY_COMMIT").map(str::trim).filter(|sha| is_commit(sha))
}

fn running_pipeline() -> Option<u64> {
    option_env!("ROVE_CANARY_RUN").and_then(|value| value.parse::<u64>().ok()).filter(|id| *id > 0)
}

fn token_is_valid(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn portable_target() -> Result<PathBuf, String> {
    if !cfg!(target_arch = "x86_64") || running_commit().is_none() {
        return Err("此 Linux 构建不支持自动更新，请安装官方 Canary 便携包。".into());
    }
    let path = std::env::current_exe().map_err(|e| format!("无法定位当前 Rove：{e}"))?;
    let uid = fs::metadata("/proc/self").map_err(|e| format!("无法识别当前 Linux 用户：{e}"))?.uid();
    let safe_owner = |p: &Path, is_file: bool| fs::symlink_metadata(p).is_ok_and(|meta|
        uid != 0 && meta.uid() == uid && meta.mode() & 0o022 == 0
            && if is_file { meta.is_file() } else { meta.is_dir() }
    );
    if !safe_owner(&path, true) || !path.parent().is_some_and(|dir| safe_owner(dir, false)) {
        return Err("请在当前用户独占且可写的目录中运行 Rove，自动更新不支持提权。".into());
    }
    if path.file_name().and_then(|p| p.to_str()) != Some("rove")
        || !path.parent().is_some_and(|p| {
            let marker = p.join(MARKER);
            fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file() && m.len() == MARKER_CONTENT.len() as u64)
                && fs::read_to_string(marker).as_deref().is_ok_and(|s| s == MARKER_CONTENT)
        })
    {
        return Err("当前安装不支持自动替换，请使用官方 Canary 便携包。".into());
    }
    Ok(path)
}

fn pipeline_commits(body: &[u8]) -> Result<Vec<(u64, String)>, String> {
    let data: Value = serde_json::from_slice(body).map_err(|_| "无法读取 GitLab 构建信息。")?;
    let mut pipelines: Vec<_> = data.as_array().into_iter().flatten()
        .filter(|pipeline| pipeline["ref"] == "main" && pipeline["status"] == "success")
        .filter_map(|pipeline| {
            let id = pipeline["id"].as_u64().filter(|id| *id > 0)?;
            let sha = pipeline["sha"].as_str().filter(|sha| is_commit(sha))?.to_ascii_lowercase();
            Some((id, sha))
        })
        .collect();
    pipelines.sort_by(|a, b| b.0.cmp(&a.0));
    pipelines.truncate(5);
    if pipelines.is_empty() {
        return Err("Canary 通道还没有构建。".into());
    }
    Ok(pipelines)
}

fn linux_job_id(body: &[u8], sha: &str) -> Option<u64> {
    let data: Value = serde_json::from_slice(body).ok()?;
    data.as_array()?.iter()
        .find(|job| {
            job["name"] == "linux-package" && job["status"] == "success" && job["ref"] == "main"
                && job["commit"]["id"].as_str().is_none_or(|commit| commit.eq_ignore_ascii_case(sha))
                && job["artifacts_file"]["filename"].as_str().is_some_and(|name| !name.is_empty())
        })
        .and_then(|job| job["id"].as_u64())
        .filter(|id| *id > 0)
}

fn release_from_metadata(body: &[u8], expected_commit: &str, job: u64) -> Option<Release> {
    let metadata: Value = serde_json::from_slice(body).ok()?;
    let commit = metadata["commit"].as_str().filter(|sha| is_commit(sha))?;
    if !commit.eq_ignore_ascii_case(expected_commit) {
        return None;
    }
    let version = metadata["version"].as_str().filter(|version| {
        !version.is_empty() && version.len() <= 64
            && version.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && version.bytes().all(|c| c.is_ascii_alphanumeric() || b"-.".contains(&c))
    })?;
    let filename = format!("Rove-{version}-linux-x64.tar.gz");
    if metadata["filename"].as_str() != Some(filename.as_str()) {
        return None;
    }
    let checksum = metadata["sha256"].as_str()
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))?
        .to_ascii_lowercase();
    Some(Release {
        version: version.to_owned(),
        asset: format!("{GITLAB_PROJECT}/jobs/{job}/artifacts/release/{filename}"),
        entry: format!("Rove-{version}-linux-x64/rove"),
        checksum,
        commit: commit.to_ascii_lowercase(),
    })
}

fn allowed_gitlab_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some(GITLAB_HOST)
        && url.username().is_empty() && url.password().is_none() && url.port().is_none()
        && url.fragment().is_none()
        && url.path().starts_with("/api/v4/projects/2/")
        && (url.query().is_none()
            || url.path().ends_with("/pipelines")
            || url.path().ends_with("/jobs"))
}

fn read_update(task: &UpdateTask, mut input: impl Read, max: usize, deadline: Instant) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        task.ensure_active()?;
        if Instant::now() >= deadline {
            return Err("读取 GitLab 更新数据超时。".into());
        }
        let len = input.read(&mut buffer).map_err(|error| format!("无法读取 GitLab 更新数据：{error}"))?;
        if len == 0 {
            return Ok(output);
        }
        if output.len() + len > max {
            return Err("更新数据超过大小上限。".into());
        }
        output.extend_from_slice(&buffer[..len]);
    }
}

fn fetch(task: &UpdateTask, url: &str, redirects: bool, seconds: u64, max: usize) -> Result<Vec<u8>, String> {
    // Use the same system HTTP/TLS stack as WebKitGTK. Never invoke an
    // external executable; validate every GitLab redirect before opening it.
    let session = Session::new();
    session.set_timeout(seconds.min(20) as u32);
    session.set_user_agent("Rove Linux Updater");
    let mut url = Url::parse(url).map_err(|_| "Linux 更新地址无效。")?;
    if !allowed_gitlab_url(&url) {
        return Err("Linux 更新地址无效。".into());
    }
    let deadline = Instant::now() + Duration::from_secs(seconds);
    for _ in 0..=4 {
        task.ensure_active()?;
        if Instant::now() >= deadline {
            return Err("读取 GitLab 更新数据超时。".into());
        }
        let msg = Message::new("GET", url.as_str()).map_err(|_| "Linux 更新地址无效。")?;
        msg.set_flags(MessageFlags::NO_REDIRECT);
        // The release digest describes the raw uploaded archive.
        if let Some(headers) = msg.request_headers() {
            headers.replace("Accept-Encoding", "identity");
        }
        let body = session.send(&msg, None::<&gio::Cancellable>)
            .map_err(|error| format!("无法连接 GitLab 更新服务：{error}"))?;
        let status = msg.status();
        let headers = msg.response_headers().ok_or("GitLab 更新响应没有标头。")?;
        if status == Status::Ok {
            if headers.content_length() > max as i64 {
                return Err("更新数据超过大小上限。".into());
            }
            return read_update(task, body.into_read(), max, deadline);
        }
        if !redirects || !matches!(status, Status::MovedPermanently | Status::Found | Status::SeeOther | Status::TemporaryRedirect | Status::PermanentRedirect) {
            return Err(format!("GitLab 更新请求失败（{status:?}）。"));
        }
        url = headers.one("Location").and_then(|location| url.join(&location).ok())
            .filter(allowed_gitlab_url)
            .ok_or("拒绝未经验证的 Linux 更新下载地址。")?;
    }
    Err("GitLab 更新下载重定向次数过多。".into())
}

struct TempFile(PathBuf);

impl TempFile {
    fn create(dir: &Path, prefix: &str) -> Result<(Self, File), String> {
        let path = dir.join(format!("{prefix}{}", uuid::Uuid::new_v4().simple()));
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600)
            .open(&path).map_err(|e| format!("无法写入 Linux 更新文件：{e}"))?;
        Ok((Self(path), file))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn unpack(archive: &[u8], release: &Release) -> Result<Vec<u8>, String> {
    if format!("{:x}", Sha256::digest(archive)) != release.checksum {
        return Err("Linux 更新包校验失败，未安装。".into());
    }
    // Never extract onto disk. Only read the expected regular-file member
    // from the compressed stream, with limits on both member and total data.
    let decoder = GzDecoder::new(archive);
    let mut tar = tar::Archive::new(decoder.take(PACKAGE_LIMIT as u64));
    let error = |e| format!("无法读取 Linux 更新压缩包：{e}");
    let mut binary = None;
    for item in tar.entries().map_err(error)? {
        let entry = item.map_err(error)?;
        if entry.path_bytes().as_ref() != release.entry.as_bytes() {
            continue;
        }
        if !entry.header().entry_type().is_file() || entry.size() > BINARY_LIMIT as u64 || binary.is_some() {
            return Err("Linux 更新包的程序文件无效。".into());
        }
        let size = entry.size() as usize;
        let mut bytes = Vec::new();
        entry.take(BINARY_LIMIT as u64 + 1).read_to_end(&mut bytes).map_err(error)?;
        if bytes.len() != size {
            return Err("Linux 更新包的程序文件不完整。".into());
        }
        binary = Some(bytes);
    }
    let binary = binary.ok_or("Linux 更新包没有程序文件。")?;
    if !binary.starts_with(b"\x7fELF\x02\x01") || binary.get(18..20) != Some(&[62, 0]) {
        return Err("Linux 更新包没有有效的 x64 程序。".into());
    }
    Ok(binary)
}

pub fn check(task: &UpdateTask, progress: impl FnOnce(&str)) -> Result<Check, String> {
    portable_target()?;
    let installed = running_commit().ok_or("无法识别当前 Canary 构建。")?;
    let installed_pipeline = running_pipeline();
    let pipelines_url = format!(
        "{GITLAB_PROJECT}/pipelines?ref=main&status=success&order_by=id&sort=desc&per_page=5"
    );
    let data = fetch(task, &pipelines_url, false, 20, 1024 * 1024)?;
    let pipelines = pipeline_commits(&data)?;
    let mut last_error = None;
    for (pipeline, sha) in pipelines {
        if installed_pipeline.is_some_and(|current| current > pipeline) {
            return Ok(Check::Current);
        }
        if sha.eq_ignore_ascii_case(installed) {
            return Ok(Check::Current);
        }
        let jobs_url = format!("{GITLAB_PROJECT}/pipelines/{pipeline}/jobs?per_page=50");
        let jobs = match fetch(task, &jobs_url, false, 20, 1024 * 1024) {
            Ok(jobs) => jobs,
            Err(error) => { last_error = Some(error); continue; }
        };
        let Some(job) = linux_job_id(&jobs, &sha) else { continue; };
        let metadata_url = format!("{GITLAB_PROJECT}/jobs/{job}/artifacts/release/ROVE-CANARY.json");
        let metadata = match fetch(task, &metadata_url, false, 20, 16 * 1024) {
            Ok(metadata) => metadata,
            Err(error) => { last_error = Some(error); continue; }
        };
        let Some(release) = release_from_metadata(&metadata, &sha, job) else {
            last_error = Some("无法读取 GitLab Canary 构建信息。".into());
            continue;
        };
        task.ensure_active()?;
        progress(&release.version);
        let cache_key = format!("linux-gitlab-{}", release.commit);
        let cached = crate::update_cache::open(&cache_key, PACKAGE_LIMIT as u64).and_then(|mut file| {
            let mut archive = Vec::new();
            file.read_to_end(&mut archive).ok()?;
            unpack(&archive, &release).ok()
        });
        let binary = match cached {
            Some(binary) => binary,
            None => {
                let archive = fetch(task, &release.asset, true, 180, PACKAGE_LIMIT)?;
                task.ensure_active()?;
                let binary = unpack(&archive, &release)?;
                crate::update_cache::store(&cache_key, |file| file.write_all(&archive));
                binary
            }
        };
        return Ok(Check::Ready(Download {
            id: uuid::Uuid::new_v4().simple().to_string(),
            version: release.version,
            binary,
        }));
    }
    match last_error {
        Some(error) => Err(error),
        None => Err("这一版 Canary 还没有发布 Linux x64 更新包。".into()),
    }
}

pub struct Restart {
    target: PathBuf,
    backup: PathBuf,
    token: String,
}

impl Download {
    pub fn install(&self) -> Result<Restart, String> {
        replace(portable_target()?, &self.binary)
    }
}

fn replace(target: PathBuf, binary: &[u8]) -> Result<Restart, String> {
    let dir = target.parent().ok_or("无法识别安装目录。")?;
    let (stage, mut file) = TempFile::create(dir, ".rove-linux-stage-")?;
    file.write_all(binary).and_then(|_| file.set_permissions(fs::Permissions::from_mode(0o755)))
        .and_then(|_| file.sync_all()).map_err(|e| format!("无法准备 Linux 更新：{e}"))?;
    drop(file);
    let token = uuid::Uuid::new_v4().simple().to_string();
    let backup = dir.join(format!(".rove-linux-previous-{token}"));
    fs::hard_link(&target, &backup).map_err(|e| format!("无法备份当前 Rove：{e}"))?;
    if let Err(error) = fs::rename(&stage.0, &target) {
        let _ = fs::remove_file(&backup);
        return Err(format!("无法替换当前 Rove：{error}"));
    }
    Ok(Restart { target, backup, token })
}

impl Restart {
    pub fn start(&self) -> Result<(), String> {
        let error = Command::new(&self.target).arg(format!("{CLEANUP_ARG}{}", self.token)).exec();
        // exec returns only on failure. Drop rolls back the previous version.
        Err(format!("无法重启 Rove，正在恢复上一版：{error}"))
    }
}

impl Drop for Restart {
    fn drop(&mut self) {
        if let Err(e) = fs::rename(&self.backup, &self.target) {
            eprintln!("Rove update rollback: {e}");
        }
    }
}

pub fn clean_previous() {
    let Some(token) = std::env::args_os().skip(1).find_map(|arg|
        arg.to_str()?.strip_prefix(CLEANUP_ARG).filter(|value| token_is_valid(value)).map(str::to_owned)
    ) else { return };
    if let Ok(target) = portable_target() {
        if let Some(dir) = target.parent() {
            let _ = fs::remove_file(dir.join(format!(".rove-linux-previous-{token}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pipelines_and_linux_jobs_only_accept_successful_main_builds() {
        let sha = "f99534f3508fdff6f7d17faf0a28d7cb54c99e38";
        let pipelines = serde_json::to_vec(&json!([
            {"id": 1, "ref": "main", "status": "failed", "sha": sha},
            {"id": 2, "ref": "feature", "status": "success", "sha": sha},
            {"id": 3, "ref": "main", "status": "success", "sha": sha.to_ascii_uppercase()}
        ])).unwrap();
        assert_eq!(pipeline_commits(&pipelines).unwrap(), vec![(3, sha.into())]);
        let jobs = serde_json::to_vec(&json!([
            {"id": 5, "name": "frontend", "status": "success", "ref": "main"},
            {"id": 6, "name": "linux-package", "status": "success", "ref": "main",
             "commit": {"id": sha}, "artifacts_file": {"filename": "x64.zip"}}
        ])).unwrap();
        assert_eq!(linux_job_id(&jobs, sha), Some(6));
        assert_eq!(linux_job_id(&jobs, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), None);
    }

    #[test]
    fn canary_metadata_requires_a_matching_commit_and_safe_filename() {
        let sha = "f99534f3508fdff6f7d17faf0a28d7cb54c99e38";
        let digest = "ab".repeat(32);
        let valid = serde_json::to_vec(&json!({
            "commit": sha, "version": "0.2.0-beta3",
            "filename": "Rove-0.2.0-beta3-linux-x64.tar.gz", "sha256": digest
        })).unwrap();
        let release = release_from_metadata(&valid, sha, 707).unwrap();
        assert_eq!(release.entry, "Rove-0.2.0-beta3-linux-x64/rove");
        assert_eq!(release.version, "0.2.0-beta3");
        assert_eq!(release.checksum, digest);
        assert_eq!(release.asset, "https://git.fuckanthropic.today/api/v4/projects/2/jobs/707/artifacts/release/Rove-0.2.0-beta3-linux-x64.tar.gz");
        assert!(release_from_metadata(&valid, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 707).is_none());
        for invalid in [
            json!({"commit": sha, "version": "0.2.0", "filename": "../Rove-0.2.0-linux-x64.tar.gz", "sha256": digest}),
            json!({"commit": sha, "version": "0.2.0", "filename": "Rove-0.2.0-linux-x64.tar.gz", "sha256": "bad"}),
            json!({"commit": "bad", "version": "0.2.0", "filename": "Rove-0.2.0-linux-x64.tar.gz", "sha256": digest}),
        ] {
            assert!(release_from_metadata(&serde_json::to_vec(&invalid).unwrap(), sha, 707).is_none());
        }
    }

    #[test]
    fn restricts_gitlab_urls_and_caps_response_bytes() {
        assert!(allowed_gitlab_url(&Url::parse("https://git.fuckanthropic.today/api/v4/projects/2/pipelines?ref=main&status=success").unwrap()));
        assert!(allowed_gitlab_url(&Url::parse("https://git.fuckanthropic.today/api/v4/projects/2/pipelines/7/jobs?per_page=50").unwrap()));
        assert!(allowed_gitlab_url(&Url::parse("https://git.fuckanthropic.today/api/v4/projects/2/jobs/7/artifacts/release/ROVE-CANARY.json").unwrap()));
        for bad in [
            "http://git.fuckanthropic.today/api/v4/projects/2/pipelines",
            "https://git.fuckanthropic.today.evil.test/api/v4/projects/2/pipelines",
            "https://user@git.fuckanthropic.today/api/v4/projects/2/pipelines",
            "https://git.fuckanthropic.today/api/v4/projects/3/pipelines",
            "https://hub.haitang000.cn/api/v4/projects/2/pipelines",
            "https://git.fuckanthropic.today/api/v4/projects/2/jobs/7/artifacts/release/x.zip?token=bad",
        ] {
            assert!(!allowed_gitlab_url(&Url::parse(bad).unwrap()), "{bad}");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        assert_eq!(read_update(&UpdateTask::default(), b"test".as_slice(), 4, deadline).unwrap(), b"test");
        assert!(read_update(&UpdateTask::default(), b"test!".as_slice(), 4, deadline).is_err());
    }

    #[test]
    #[ignore = "queries the public Canary pipelines on GitLab"]
    fn live_gitlab_metadata_without_external_tools() {
        let url = format!("{GITLAB_PROJECT}/pipelines?ref=main&status=success&order_by=id&sort=desc&per_page=5");
        let metadata = fetch(&UpdateTask::default(), &url, false, 20, 1024 * 1024).unwrap();
        assert!(!pipeline_commits(&metadata).unwrap().is_empty());
    }

    #[test]
    fn rejects_non_regular_archive_member_even_with_matching_digest() {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o755);
        let entry = "Rove-0.1.5-linux-x64/rove";
        builder.append_link(&mut header, entry, "another-file").unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();
        let release = Release {
            version: String::new(),
            asset: String::new(),
            entry: entry.into(),
            checksum: format!("{:x}", Sha256::digest(&archive)),
            commit: String::new(),
        };
        assert!(unpack(&archive, &release).is_err());
    }

    #[test]
    fn verified_tarball_stages_only_the_executable_and_failed_restart_rolls_back() {
        let dir = std::env::temp_dir().join(format!("rove-linux-update-test-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&dir).unwrap();
        let template = fs::read("/usr/bin/true").unwrap();
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for (name, bytes) in [
            ("Rove-0.1.5-linux-x64/rove", template.as_slice()),
            ("Rove-0.1.5-linux-x64/unrelated", b"not extracted".as_slice()),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o755);
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            builder.append_data(&mut header, name, bytes).unwrap();
        }
        let archive = builder.into_inner().unwrap().finish().unwrap();
        let mut release = Release {
            version: "0.1.5".into(),
            asset: String::new(),
            entry: "Rove-0.1.5-linux-x64/rove".into(),
            checksum: "00".repeat(32),
            commit: String::new(),
        };
        assert!(unpack(&archive, &release).is_err());
        release.checksum = format!("{:x}", Sha256::digest(&archive));
        assert_eq!(unpack(&archive, &release).unwrap(), template);
        assert!(!dir.join("unrelated").exists());
        let installed = dir.join("rove");
        fs::write(&installed, b"old").unwrap();
        let restart = replace(installed.clone(), b"not executable").unwrap();
        assert_eq!(fs::read(&installed).unwrap(), b"not executable");
        assert_eq!(fs::read(&restart.backup).unwrap(), b"old");
        fs::set_permissions(&installed, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(restart.start().is_err());
        drop(restart);
        assert_eq!(fs::read(&installed).unwrap(), b"old");
        fs::remove_dir_all(dir).unwrap();
    }
}
