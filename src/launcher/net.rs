//! HTTP helpers: a shared client, verified file downloads and parallel batch downloads.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures::{StreamExt, TryStreamExt};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

use super::events::{Cancel, ProgressUnit, Reporter};

pub const USER_AGENT: &str = concat!("AkulavLauncher/", env!("CARGO_PKG_VERSION"));

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(32)
        .build()?)
}

pub async fn get_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut last_err = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(500 * 2u64.pow(attempt))).await;
        }
        match client.get(url).send().await.and_then(|r| r.error_for_status()) {
            Ok(resp) => match resp.bytes().await {
                Ok(b) => return Ok(b.to_vec()),
                Err(e) => last_err = Some(e),
            },
            Err(e) => {
                // Don't retry 4xx responses, they won't get better.
                if e.status().is_some_and(|s| s.is_client_error()) {
                    return Err(e).with_context(|| format!("GET {url}"));
                }
                last_err = Some(e)
            }
        }
    }
    Err(last_err.unwrap()).with_context(|| format!("GET {url}"))
}

/// The size a server announces for `url`, when it does. From the header: what reqwest calls the
/// content length is the size of the answer's body, and the answer to a `HEAD` has none.
pub async fn remote_size(client: &reqwest::Client, url: &str) -> Option<u64> {
    let resp = client.head(url).send().await.ok()?.error_for_status().ok()?;
    resp.headers().get(reqwest::header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok().filter(|n| *n > 0)
}

pub async fn get_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let bytes = get_bytes(client, url).await?;
    Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

pub async fn get_json<T: serde::de::DeserializeOwned>(client: &reqwest::Client, url: &str) -> Result<T> {
    let text = get_text(client, url).await?;
    serde_json::from_str(&text).with_context(|| format!("invalid JSON from {url}"))
}

pub fn sha1_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub executable: bool,
}

impl DownloadTask {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        Self { url: url.into(), dest: dest.into(), sha1: None, size: None, executable: false }
    }
    pub fn sha1(mut self, sha1: Option<String>) -> Self {
        self.sha1 = sha1.filter(|s| !s.is_empty());
        self
    }
    pub fn size(mut self, size: Option<u64>) -> Self {
        self.size = size.filter(|s| *s > 0);
        self
    }
}

/// Whether `task.dest` must be (re)downloaded. A quick check compares size only;
/// a full check (`verify`) also compares the SHA-1.
pub fn needs_download(task: &DownloadTask, verify: bool) -> bool {
    let Ok(meta) = std::fs::metadata(&task.dest) else { return true };
    if !meta.is_file() {
        return true;
    }
    if let Some(size) = task.size {
        if meta.len() != size {
            return true;
        }
    } else if meta.len() == 0 {
        return true;
    }
    if verify {
        if let Some(expected) = &task.sha1 {
            return match sha1_file(&task.dest) {
                Ok(actual) => !actual.eq_ignore_ascii_case(expected),
                Err(_) => true,
            };
        }
    }
    false
}

/// Download one URL to `dest`, verifying SHA-1 if known. Reports streamed bytes via `on_bytes`.
///
/// Resumable: bytes already in `dest.part` (from a dropped connection, a cancel or a closed
/// launcher) are kept and the rest is asked for with a `Range` request. A server that ignores the
/// range answers 200 and the file starts over. The hash covers the whole file either way, so a
/// stale or corrupt `.part` is caught and thrown away.
pub async fn download_file(
    client: &reqwest::Client,
    task: &DownloadTask,
    on_bytes: &(dyn Fn(i64) + Send + Sync),
    cancel: &Cancel,
) -> Result<()> {
    if let Some(parent) = task.dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = part_path(&task.dest);
    let mut last_err: Option<anyhow::Error> = None;

    for attempt in 0..4u32 {
        cancel.check()?;
        if attempt > 0 {
            cancel.race(tokio::time::sleep(Duration::from_millis(400 * 2u64.pow(attempt)))).await?;
        }
        // Progress reported during this attempt, rolled back if it fails.
        let mut reported: i64 = 0;
        let result: Result<()> = async {
            let mut hasher = Sha1::new();
            let mut have = resume_point(&part, task.size, &mut hasher).await;
            let mut req = client.get(&task.url);
            if have > 0 {
                req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
            }
            let resp = cancel.race(req.send()).await??;
            if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                // The part is as long as (or longer than) the file: start again.
                let _ = tokio::fs::remove_file(&part).await;
                bail!("the partial download no longer matches the file on the server");
            }
            let resp = resp.error_for_status()?;
            let resumed = have > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
            let mut file = if resumed {
                tokio::fs::OpenOptions::new().append(true).open(&part).await?
            } else {
                have = 0;
                hasher = Sha1::new();
                tokio::fs::File::create(&part).await?
            };
            on_bytes(have as i64);
            reported += have as i64;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = cancel.race(stream.next()).await? {
                let chunk = chunk?;
                hasher.update(&chunk);
                file.write_all(&chunk).await?;
                reported += chunk.len() as i64;
                on_bytes(chunk.len() as i64);
            }
            file.flush().await?;
            drop(file);
            if let Some(expected) = &task.sha1 {
                let actual = hex::encode(hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected) {
                    let _ = tokio::fs::remove_file(&part).await;
                    bail!("checksum mismatch (expected {expected}, got {actual})");
                }
            }
            Ok(())
        }
        .await;

        match result {
            Ok(()) => {
                replace_file(&part, &task.dest).await?;
                #[cfg(unix)]
                if task.executable {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&task.dest, std::fs::Permissions::from_mode(0o755));
                }
                return Ok(());
            }
            Err(e) => {
                // Roll back this attempt's progress (the next attempt reports the kept part again).
                on_bytes(-reported);
                // A cancel keeps the part, so the next try picks up where this one stopped.
                if super::events::is_cancelled_error(&e) {
                    return Err(e);
                }
                let fatal = e
                    .downcast_ref::<reqwest::Error>()
                    .and_then(|r| r.status())
                    .is_some_and(|s| s.is_client_error());
                last_err = Some(e);
                if fatal {
                    let _ = tokio::fs::remove_file(&part).await;
                    break;
                }
            }
        }
    }
    Err(last_err.unwrap()).with_context(|| format!("downloading {}", task.url))
}

/// How many bytes of `part` can be kept, with `hasher` fed those bytes. 0 when there is nothing
/// usable (no part, or one at least as long as the whole file, which a resume can't fix).
async fn resume_point(part: &Path, size: Option<u64>, hasher: &mut Sha1) -> u64 {
    let Ok(meta) = tokio::fs::metadata(part).await else { return 0 };
    let len = meta.len();
    if len == 0 || size.is_some_and(|s| len >= s) {
        let _ = tokio::fs::remove_file(part).await;
        return 0;
    }
    let path = part.to_path_buf();
    // Hashing a large part (a Java runtime, a pack archive) is disk-bound: keep it off the async threads.
    let hashed = tokio::task::spawn_blocking(move || -> std::io::Result<Sha1> {
        let mut file = std::fs::File::open(&path)?;
        let mut h = Sha1::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                return Ok(h);
            }
            h.update(&buf[..n]);
        }
    })
    .await;
    match hashed {
        Ok(Ok(h)) => {
            *hasher = h;
            len
        }
        _ => 0,
    }
}

/// A small JSON/text document (Mojang's version list, the Java runtime index) kept in
/// `cache_dir`: copies younger than `max_age` are used as they are, older ones are revalidated
/// with `If-None-Match` (a 304 costs no body), and when the server can't be reached the last copy
/// is used, so installed packs still start offline.
pub async fn get_cached_text(client: &reqwest::Client, url: &str, cache_dir: &Path, max_age: Duration) -> Result<String> {
    let key = hex::encode(Sha1::digest(url.as_bytes()));
    let body_path = cache_dir.join(format!("{key}.json"));
    let etag_path = cache_dir.join(format!("{key}.etag"));
    let cached = tokio::fs::read_to_string(&body_path).await.ok();
    let age = tokio::fs::metadata(&body_path).await.ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
    if let (Some(body), Some(age)) = (&cached, age) {
        if age < max_age {
            return Ok(body.clone());
        }
    }
    let etag = tokio::fs::read_to_string(&etag_path).await.ok().filter(|_| cached.is_some());
    let mut req = client.get(url);
    if let Some(tag) = &etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, tag.trim());
    }
    let fetched = async {
        let resp = req.send().await?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok::<_, anyhow::Error>(None);
        }
        let resp = resp.error_for_status()?;
        let tag = resp.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = resp.text().await?;
        Ok(Some((text, tag)))
    }
    .await;
    match (fetched, cached) {
        (Ok(None), Some(body)) => {
            // Still current: rewrite the copy so its age restarts and the next look skips the network.
            let _ = tokio::fs::write(&body_path, body.as_bytes()).await;
            Ok(body)
        }
        (Ok(Some((text, tag))), _) => {
            let text = text.trim_start_matches('\u{feff}').to_string();
            let _ = tokio::fs::create_dir_all(cache_dir).await;
            let _ = tokio::fs::write(&body_path, text.as_bytes()).await;
            match tag {
                Some(tag) => {
                    let _ = tokio::fs::write(&etag_path, tag).await;
                }
                None => {
                    let _ = tokio::fs::remove_file(&etag_path).await;
                }
            }
            Ok(text)
        }
        (Err(_), Some(body)) => Ok(body),
        (Ok(None), None) => bail!("{url} answered 304 without a cached copy"),
        (Err(e), None) => Err(e).with_context(|| format!("GET {url}")),
    }
}

/// [`get_cached_text`] parsed as JSON.
pub async fn get_cached_json<T: serde::de::DeserializeOwned>(client: &reqwest::Client, url: &str, cache_dir: &Path, max_age: Duration) -> Result<T> {
    let text = get_cached_text(client, url, cache_dir, max_age).await?;
    serde_json::from_str(&text).with_context(|| format!("invalid JSON from {url}"))
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

async fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match tokio::fs::rename(from, to).await {
        Ok(()) => Ok(()),
        Err(_) => {
            // On Windows rename fails if the target exists and is in use / read-only.
            let _ = tokio::fs::remove_file(to).await;
            tokio::fs::rename(from, to).await
        }
    }
}

/// Download many files in parallel with an aggregated byte progress bar.
pub async fn download_all(
    client: &reqwest::Client,
    tasks: Vec<DownloadTask>,
    concurrency: usize,
    verify: bool,
    reporter: &Reporter,
    cancel: &Cancel,
) -> Result<usize> {
    // Checking thousands of files (assets) is IO bound: do it off the async threads.
    let pending: Vec<DownloadTask> = tokio::task::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::new();
        tasks
            .into_iter()
            .filter(|t| seen.insert(t.dest.clone()))
            .filter(|t| needs_download(t, verify))
            .collect()
    })
    .await?;
    cancel.check()?;
    if pending.is_empty() {
        return Ok(0);
    }

    let count = pending.len();
    let total: u64 = pending.iter().map(|t| t.size.unwrap_or(0)).sum();
    let done = Arc::new(AtomicU64::new(0));
    let files_done = Arc::new(AtomicU64::new(0));
    let unit = if total > 0 { ProgressUnit::Bytes } else { ProgressUnit::Items };

    let ticker = {
        let done = done.clone();
        let files_done = files_done.clone();
        let reporter = reporter.clone();
        tokio::spawn(async move {
            loop {
                match unit {
                    ProgressUnit::Bytes => reporter.progress(done.load(Ordering::Relaxed).min(total), total, unit),
                    ProgressUnit::Items => reporter.progress(files_done.load(Ordering::Relaxed), count as u64, unit),
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        })
    };

    let on_bytes = {
        let done = done.clone();
        move |delta: i64| {
            if delta >= 0 {
                done.fetch_add(delta as u64, Ordering::Relaxed);
            } else {
                done.fetch_sub((-delta) as u64, Ordering::Relaxed);
            }
        }
    };

    let result = futures::stream::iter(pending.into_iter().map(Ok::<_, anyhow::Error>))
        .try_for_each_concurrent(concurrency.max(1), |task| {
            let on_bytes = &on_bytes;
            let files_done = &files_done;
            async move {
                download_file(client, &task, on_bytes, cancel).await?;
                files_done.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        })
        .await;

    ticker.abort();
    match unit {
        ProgressUnit::Bytes => reporter.progress(total, total, unit),
        ProgressUnit::Items => reporter.progress(count as u64, count as u64, unit),
    }
    result.map(|_| count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-file HTTP server for the tests: honours `Range`, sends an ETag and answers 304 to a
    /// matching `If-None-Match`. Returns its base URL and the request heads it saw.
    async fn serve(body: Vec<u8>) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let body = Arc::new(body);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let body = body.clone();
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let mut head = Vec::new();
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        head.extend_from_slice(&buf[..n]);
                    }
                    let head = String::from_utf8_lossy(&head).to_lowercase();
                    log.lock().unwrap().push(head.clone());
                    let header = |name: &str| head.lines().find_map(|l| l.strip_prefix(name).map(|v| v.trim().to_string()));
                    let (status, slice): (&str, &[u8]) = if header("if-none-match:").as_deref() == Some("\"v1\"") {
                        ("304 Not Modified", &[])
                    } else if let Some(from) = header("range: bytes=").and_then(|r| r.trim_end_matches('-').parse::<usize>().ok()) {
                        ("206 Partial Content", &body[from.min(body.len())..])
                    } else {
                        ("200 OK", &body[..])
                    };
                    let resp = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n", slice.len());
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(slice).await;
                });
            }
        });
        (format!("http://{addr}"), seen)
    }

    fn body() -> Vec<u8> {
        (0..100_000u32).map(|i| (i % 251) as u8).collect()
    }

    #[tokio::test]
    async fn resumes_a_partial_download() {
        let data = body();
        let (url, seen) = serve(data.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("lib.jar");
        std::fs::write(part_path(&dest), &data[..40_000]).unwrap();
        let sha = hex::encode(Sha1::digest(&data));
        let task = DownloadTask::new(format!("{url}/lib.jar"), &dest).sha1(Some(sha)).size(Some(data.len() as u64));
        let total = AtomicU64::new(0);
        download_file(&client().unwrap(), &task, &|d| { total.fetch_add(d as u64, Ordering::Relaxed); }, &Cancel::default()).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
        assert!(seen.lock().unwrap()[0].contains("range: bytes=40000-"), "asked only for the rest");
        assert_eq!(total.load(Ordering::Relaxed), data.len() as u64, "progress counts the kept part once");
    }

    #[tokio::test]
    async fn a_corrupt_part_is_thrown_away_and_downloaded_again() {
        let data = body();
        let (url, seen) = serve(data.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("lib.jar");
        std::fs::write(part_path(&dest), vec![7u8; 40_000]).unwrap();
        let sha = hex::encode(Sha1::digest(&data));
        let task = DownloadTask::new(format!("{url}/lib.jar"), &dest).sha1(Some(sha)).size(Some(data.len() as u64));
        download_file(&client().unwrap(), &task, &|_| {}, &Cancel::default()).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "the resumed try fails its checksum, the second starts over");
        assert!(!seen[1].contains("range:"));
    }

    #[tokio::test]
    async fn cached_text_revalidates_and_works_offline() {
        let (url, seen) = serve(br#"{"latest":1}"#.to_vec()).await;
        let dir = tempfile::tempdir().unwrap();
        let c = client().unwrap();
        let url = format!("{url}/manifest.json");
        assert_eq!(get_cached_text(&c, &url, dir.path(), Duration::from_secs(600)).await.unwrap(), r#"{"latest":1}"#);
        // fresh: no request at all
        get_cached_text(&c, &url, dir.path(), Duration::from_secs(600)).await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
        // stale: a conditional request, answered 304, and the copy is used
        assert_eq!(get_cached_text(&c, &url, dir.path(), Duration::ZERO).await.unwrap(), r#"{"latest":1}"#);
        assert!(seen.lock().unwrap()[1].contains("if-none-match: \"v1\""));
        // offline: the last copy
        let offline = "http://127.0.0.1:9/manifest.json";
        let key = hex::encode(Sha1::digest(url.as_bytes()));
        std::fs::copy(dir.path().join(format!("{key}.json")), dir.path().join(format!("{}.json", hex::encode(Sha1::digest(offline.as_bytes()))))).unwrap();
        assert_eq!(get_cached_text(&c, offline, dir.path(), Duration::ZERO).await.unwrap(), r#"{"latest":1}"#);
        assert!(get_cached_text(&c, "http://127.0.0.1:9/other.json", dir.path(), Duration::ZERO).await.is_err());
    }

    #[tokio::test]
    async fn the_size_comes_from_a_head_request() {
        let (url, seen) = serve(body()).await;
        assert_eq!(remote_size(&client().unwrap(), &format!("{url}/pack.zip")).await, Some(100_000));
        assert!(seen.lock().unwrap()[0].starts_with("head "));
        assert_eq!(remote_size(&client().unwrap(), "http://127.0.0.1:9/pack.zip").await, None);
    }

    #[tokio::test]
    async fn cancelling_does_not_wait_for_a_silent_server() {
        // accepts the connection and never answers
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let cancel = Cancel::default();
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            later.cancel();
        });
        let started = std::time::Instant::now();
        let err = download_file(&client().unwrap(), &DownloadTask::new(url, dir.path().join("x")), &|_| {}, &cancel).await.unwrap_err();
        assert!(super::super::events::is_cancelled_error(&err));
        assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn needs_download_checks_size_and_hash() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, b"hello").unwrap();
        let sha = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"; // sha1("hello")
        let t = DownloadTask::new("x", &p).size(Some(5)).sha1(Some(sha.into()));
        assert!(!needs_download(&t, true));
        let wrong = DownloadTask::new("x", &p).size(Some(5)).sha1(Some("00".into()));
        assert!(!needs_download(&wrong, false));
        assert!(needs_download(&wrong, true));
        let size = DownloadTask::new("x", &p).size(Some(6));
        assert!(needs_download(&size, false));
        let missing = DownloadTask::new("x", dir.path().join("nope"));
        assert!(needs_download(&missing, false));
    }

    #[test]
    fn part_paths() {
        assert_eq!(part_path(Path::new("/a/b.jar")), PathBuf::from("/a/b.jar.part"));
    }
}
