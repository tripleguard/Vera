use crate::{runtime_install, rust_chat::RustChat};
use reqwest::{redirect::Policy, Client, Response, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const REPOSITORY: &str = "/ggml-org/llama.cpp/releases";
const METADATA: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=5";
const METADATA_LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    assets: Vec<Asset>,
}

impl Release {
    fn build(&self) -> Option<u32> {
        self.tag_name
            .strip_prefix('b')
            .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|number| number.parse().ok())
    }
}

#[derive(Deserialize)]
struct Asset {
    #[serde(default)]
    id: Option<u64>,
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

struct Candidate {
    tag: String,
    build: u32,
    flavor: &'static str,
    archive: Archive,
    cuda: Option<Archive>,
}

struct Archive {
    url: Url,
    api_url: Option<Url>,
    digest: String,
    size: u64,
}

impl Candidate {
    fn summary(&self) -> Value {
        json!({"tag": self.tag, "build": self.build, "flavor": self.flavor, "bytes": self.archive.size + self.cuda.as_ref().map_or(0, |a| a.size)})
    }
}

#[derive(Default)]
struct State {
    candidate: Option<Candidate>,
    installed: Option<Value>,
    last_result: Option<Value>,
    checked_at: Option<Instant>,
}

impl State {
    fn remember(&mut self, response: Value, candidate: Option<Candidate>) -> Value {
        self.candidate = candidate;
        self.last_result = Some(response.clone());
        self.checked_at = Some(Instant::now());
        response
    }

    fn snapshot(&self) -> Option<Value> {
        self.installed.clone().or_else(|| self.last_result.clone())
    }
}

pub(crate) enum BackgroundCheck {
    Busy,
    Recent,
    Checked(Value),
}

#[derive(Default)]
pub(crate) struct Updater([Mutex<State>; 2]);

impl Updater {
    pub(crate) async fn check(&self, chat: &RustChat, cuda: bool) -> Result<Value, String> {
        chat.ensure_local_runtime()?;
        let requested = Instant::now();
        let mut state = self.0[cuda as usize].lock().await;
        if let Some(installed) = &state.installed {
            return Ok(installed.clone());
        }
        // A manual check arriving during the background request can use its result.
        if state.checked_at.is_some_and(|checked| checked >= requested) {
            if let Some(response) = &state.last_result {
                return Ok(response.clone());
            }
        }
        Self::check_locked(chat, cuda, &mut state).await
    }

    pub(crate) async fn background_check(
        &self,
        chat: &RustChat,
        cuda: bool,
        interval: Duration,
    ) -> Result<BackgroundCheck, String> {
        chat.ensure_local_runtime()?;
        let Ok(mut state) = self.0[cuda as usize].try_lock() else {
            return Ok(BackgroundCheck::Busy);
        };
        if state.installed.is_some()
            || state
                .checked_at
                .is_some_and(|checked| checked.elapsed() < interval)
        {
            return Ok(BackgroundCheck::Recent);
        }
        Self::check_locked(chat, cuda, &mut state)
            .await
            .map(BackgroundCheck::Checked)
    }

    pub(crate) fn snapshot(&self, cuda: bool) -> Option<Value> {
        self.0[cuda as usize]
            .try_lock()
            .ok()
            .and_then(|state| state.snapshot())
    }

    async fn check_locked(chat: &RustChat, cuda: bool, state: &mut State) -> Result<Value, String> {
        let device = chat.runtime_device()?;
        let exe = if cuda {
            runtime_install::executable(&runtime_install::cuda_profile(chat.runtime_profile()))
                .ok()
                .flatten()
        } else {
            chat.runtime_executable()
        };
        let (current, flavors, driver) = tauri::async_runtime::spawn_blocking(move || {
            let current = exe
                .as_deref()
                .map(|path| {
                    runtime_install::build_number(path)
                        .ok_or("Не удалось определить установленную версию llama.cpp.")
                })
                .transpose()?;
            if cuda {
                let driver = runtime_install::cuda_version().ok_or(
                    "Не найден драйвер NVIDIA с поддержкой CUDA. Используйте Vulkan или CPU.",
                )?;
                return Ok((current, &[] as &[&'static str], Some(driver)));
            }
            let device = device.to_ascii_lowercase();
            let existing_cuda = exe
                .as_deref()
                .and_then(|path| path.parent())
                .is_some_and(|directory| directory.join("ggml-cuda.dll").is_file());
            let flavors: &[&str] = if matches!(device.as_str(), "none" | "cpu") {
                &["cpu"]
            } else if device.starts_with("vulkan") {
                &["vulkan"]
            } else if existing_cuda || !matches!(device.as_str(), "" | "auto") {
                return Err(
                    "Для текущего ускорителя установите совместимый архив llama.cpp вручную."
                        .to_owned(),
                );
            } else {
                &["vulkan", "cpu"]
            };
            Ok((current, flavors, None))
        })
        .await
        .map_err(crate::err)??;
        let fixture = chat.release_fixture();
        let client = client(fixture.as_ref())?;
        let url = match fixture.as_ref() {
            Some(origin) => origin.join("/releases?per_page=5"),
            None => Url::parse(METADATA),
        }
        .map_err(crate::err)?;
        let mut response = match send(&client, url, Duration::from_secs(30)).await {
            Ok(response) => response,
            Err(error) if fixture.is_none() && current.is_none() && cuda => {
                let candidate = driver.and_then(pinned_cuda).ok_or(error)?;
                let latest = candidate.summary();
                return Ok(state.remember(
                    json!({"status":"ok","update_available":true,"latest":latest,"pinned":true}),
                    Some(candidate),
                ));
            }
            Err(error) => return Err(error),
        };
        let mut metadata = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(crate::err)? {
            if metadata.len() as u64 + chunk.len() as u64 > METADATA_LIMIT {
                return Err("Ответ GitHub о релизе слишком большой.".into());
            }
            metadata.extend_from_slice(&chunk);
        }
        let releases: Vec<Release> = serde_json::from_slice(&metadata).map_err(crate::err)?;
        let (response, candidate) =
            assess_releases(releases, current, flavors, fixture.as_ref(), driver)?;
        // Preserve the last successful candidate if the network is unavailable.
        Ok(state.remember(response, candidate))
    }

    pub(crate) async fn install(
        &self,
        chat: &RustChat,
        tag: &str,
        cuda: bool,
    ) -> Result<Value, String> {
        chat.ensure_local_runtime()?;
        let mut state = self.0[cuda as usize].lock().await;
        if let Some(installed) = &state.installed {
            return Ok(installed.clone());
        }
        let Some(candidate) = state
            .candidate
            .as_ref()
            .filter(|candidate| candidate.tag == tag)
        else {
            // A background check may have changed the offer while the user
            // was confirming it. Return the actual offer without installing it.
            return state
                .snapshot()
                .ok_or_else(|| "Сначала проверьте наличие обновления llama.cpp.".into());
        };
        let client = client(chat.release_fixture().as_ref())?;
        let archive = download(&client, &candidate.archive).await?;
        let libraries = if let Some(libs) = &candidate.cuda {
            Some((download(&client, libs).await?, libs.digest.clone()))
        } else {
            None
        };
        let digest = candidate.archive.digest.clone();
        let profile: PathBuf = if cuda {
            runtime_install::cuda_profile(chat.runtime_profile())
        } else {
            chat.runtime_profile().into()
        };
        tauri::async_runtime::spawn_blocking(move || {
            runtime_install::install_pair(
                &profile,
                archive.path(),
                &digest,
                libraries
                    .as_ref()
                    .map(|(f, hash)| (f.path(), hash.as_str())),
            )
        })
        .await
        .map_err(crate::err)??;
        let result = json!({
            "status": "ok", "installed": true, "update_available": false,
            "restart_required": true, "latest": candidate.summary(),
        });
        state.candidate = None;
        state.installed = Some(result.clone());
        Ok(result)
    }
}

// Keep one small marker per runtime profile so the same update is not announced
// again on every application restart. The marker has no effect on installability.
pub(crate) fn record_update_notice(profile: &Path, stamp: &str) -> Result<bool, String> {
    let root = profile.join("llama-runtime");
    let path = root.join("last-update-notice");
    let mut previous = String::new();
    if let Ok(file) = fs::File::open(&path) {
        let _ = file.take(128).read_to_string(&mut previous);
    }
    if previous == stamp {
        return Ok(false);
    }
    fs::create_dir_all(&root).map_err(crate::err)?;
    let mut file = tempfile::NamedTempFile::new_in(&root).map_err(crate::err)?;
    file.write_all(stamp.as_bytes()).map_err(crate::err)?;
    file.persist(path).map_err(crate::err)?;
    Ok(true)
}

// A GitHub release can be published before every platform archive is uploaded.
// Only verified, compatible assets newer than the installed build are updates.
fn assess_releases(
    releases: Vec<Release>,
    current: Option<u32>,
    flavors: &[&'static str],
    fixture: Option<&Url>,
    driver: Option<(u32, u32)>,
) -> Result<(Value, Option<Candidate>), String> {
    let mut releases: Vec<_> = releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| Some((release.build()?, release)))
        .collect();
    releases.sort_by_key(|(build, _)| std::cmp::Reverse(*build));
    let (newest_build, newest) = releases
        .first()
        .ok_or("GitHub не вернул опубликованных релизов llama.cpp с номером сборки.")?;
    let newest_build = *newest_build;
    let latest_release = json!({"tag": newest.tag_name, "build": newest_build});
    let candidate = releases
        .into_iter()
        .take_while(|(build, _)| current.is_none_or(|current| *build > current))
        .find_map(|(build, release)| select(release, build, flavors, fixture, driver));
    if let Some(candidate) = candidate {
        return Ok((
            json!({
                "status": "ok", "update_available": true,
                "current": {"build": current}, "latest": candidate.summary(),
                "latest_release": latest_release,
            }),
            Some(candidate),
        ));
    }

    let current = current.ok_or(
        "В списке релизов нет совместимого архива Windows x64 с опубликованной суммой SHA-256.",
    )?;
    let reason = if newest_build <= current {
        "up_to_date"
    } else {
        "no_compatible_update"
    };
    Ok((
        json!({
            "status": "ok", "update_available": false,
            "current": {"build": current}, "latest": {"tag": format!("b{current}"), "build": current},
            "latest_release": latest_release, "reason": reason,
        }),
        None,
    ))
}

struct FetchError {
    message: String,
    retryable: bool,
}

impl FetchError {
    fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
        }
    }

    fn transient(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
        }
    }

    fn network(error: reqwest::Error) -> Self {
        let host = error.url().and_then(Url::host_str).unwrap_or("GitHub");
        let detail = std::error::Error::source(&error)
            .map(|mut cause| {
                while let Some(next) = cause.source() {
                    cause = next;
                }
                cause.to_string()
            })
            .filter(|text| !text.contains("://"))
            .unwrap_or_default();
        let reason = if error.is_timeout() {
            "превышено время ожидания"
        } else if error.is_redirect() {
            "не удалось обработать перенаправление"
        } else if error.is_connect() {
            "не удалось подключиться"
        } else if error.is_body() {
            "соединение прервалось при загрузке"
        } else {
            "ошибка сетевого запроса"
        };
        let mut message = format!("{host}: {reason}.");
        if !detail.is_empty() {
            message.push_str(&format!(" {detail}"));
        }
        Self {
            message,
            retryable: !error.is_redirect(),
        }
    }
}

async fn download(client: &Client, archive: &Archive) -> Result<tempfile::NamedTempFile, String> {
    for attempt in 0..3 {
        // A public release has two official entry points. Both are verified
        // against the same size and SHA-256 from the release metadata.
        let url = if attempt == 1 {
            archive.api_url.as_ref().unwrap_or(&archive.url)
        } else {
            &archive.url
        };
        match download_once(client, archive, url).await {
            Ok(file) => return Ok(file),
            Err(error) if attempt == 2 || !error.retryable => return Err(error.message),
            Err(_) => tokio::time::sleep(Duration::from_secs(1 + attempt)).await,
        }
    }
    unreachable!()
}

async fn download_once(
    client: &Client,
    archive: &Archive,
    url: &Url,
) -> Result<tempfile::NamedTempFile, FetchError> {
    let mut response = request(client, url.clone(), Duration::from_secs(900), true).await?;
    // Some intermediaries cache the JSON metadata response to the asset API.
    // Try the ordinary download URL again instead of treating JSON as a ZIP.
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("json"))
    {
        return Err(FetchError::transient(
            "GitHub вернул описание архива вместо файла.",
        ));
    }
    if response
        .content_length()
        .is_some_and(|len| len != archive.size)
    {
        return Err(FetchError::permanent(
            "Размер архива llama.cpp отличается от указанного в релизе.",
        ));
    }
    let mut file =
        tempfile::NamedTempFile::new().map_err(|e| FetchError::permanent(crate::err(e)))?;
    let mut size = 0;
    while let Some(chunk) = response.chunk().await.map_err(FetchError::network)? {
        size += chunk.len() as u64;
        if size > archive.size {
            return Err(FetchError::permanent("Превышен размер архива llama.cpp."));
        }
        file.write_all(&chunk)
            .map_err(|e| FetchError::permanent(crate::err(e)))?;
    }
    if size != archive.size {
        return Err(FetchError::transient(
            "Архив llama.cpp загружен не полностью.",
        ));
    }
    file.as_file()
        .sync_all()
        .map_err(|e| FetchError::permanent(crate::err(e)))?;
    Ok(file)
}

// First install only, when the GitHub release API is unavailable (e.g. rate limit).
fn pinned_cuda(driver: (u32, u32)) -> Option<Candidate> {
    let assets = [
        (
            "llama-b13729-bin-win-cuda-13.5-x64.zip",
            229817898,
            "bcad9b1d3b06ce9bdd490c50f86adc8472035a480cb2d4d342e025524c2276ca",
        ),
        (
            "cudart-llama-bin-win-cuda-13.5-x64.zip",
            426314199,
            "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba",
        ),
        (
            "llama-b13729-bin-win-cuda-12.4-x64.zip",
            392404379,
            "26377c007dbbbff7406965080f86945ebed141435567a11467a517468c1f29f3",
        ),
        (
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            391443627,
            "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6",
        ),
    ]
    .into_iter()
    .map(|(name, size, hash)| Asset {
        id: None,
        name: name.into(),
        size,
        digest: Some(format!("sha256:{hash}")),
        browser_download_url: format!("https://github.com{REPOSITORY}/download/b13729/{name}"),
    })
    .collect();
    select(
        Release {
            tag_name: "b13729".into(),
            draft: false,
            assets,
        },
        13729,
        &[],
        None,
        Some(driver),
    )
}

#[test]
fn cuda_selects_matching_pair_within_driver_limit() {
    assert!(pinned_cuda((12, 3)).is_none());
    for (driver, expected) in [((13, 3), "12.4"), ((13, 5), "13.5")] {
        let pair = pinned_cuda(driver).unwrap();
        assert!(pair.archive.url.path().contains(expected));
        assert!(pair.cuda.unwrap().url.path().contains(expected));
    }
}

fn select(
    release: Release,
    build: u32,
    flavors: &[&'static str],
    fixture: Option<&Url>,
    driver: Option<(u32, u32)>,
) -> Option<Candidate> {
    let tag = release.tag_name;
    let verified = |name: String| -> Option<Archive> {
        let asset = release.assets.iter().find(|a| a.name == name)?;
        let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        if !runtime_install::digest_ok(digest)
            || !(1..=runtime_install::MAX_ZIP).contains(&asset.size)
        {
            return None;
        }
        let path = format!("{REPOSITORY}/download/{tag}/{name}");
        let url = match fixture {
            Some(origin) => origin.join(&path),
            None => Url::parse(&format!("https://github.com{path}")),
        }
        .ok()?;
        if Url::parse(&asset.browser_download_url).ok()? != url {
            return None;
        }
        Some(Archive {
            url,
            api_url: asset.id.filter(|id| *id != 0).and_then(|id| {
                let path = format!("/repos/ggml-org/llama.cpp/releases/assets/{id}");
                match fixture {
                    Some(origin) => origin.join(&path),
                    None => Url::parse(&format!("https://api.github.com{path}")),
                }
                .ok()
            }),
            digest: digest.into(),
            size: asset.size,
        })
    };
    if let Some(driver) = driver {
        let prefix = format!("llama-{tag}-bin-win-cuda-");
        let mut variants: Vec<(u32, u32)> = release
            .assets
            .iter()
            .filter_map(|asset| {
                let version = asset.name.strip_prefix(&prefix)?.strip_suffix("-x64.zip")?;
                let (major, minor) = version.split_once('.')?;
                Some((major.parse().ok()?, minor.parse().ok()?))
            })
            .filter(|v| *v <= driver)
            .collect();
        variants.sort_unstable();
        for (major, minor) in variants.into_iter().rev() {
            let suffix = format!("bin-win-cuda-{major}.{minor}-x64.zip");
            if let (Some(archive), Some(libs)) = (
                verified(format!("llama-{tag}-{suffix}")),
                verified(format!("cudart-llama-{suffix}")),
            ) {
                return Some(Candidate {
                    tag,
                    build,
                    flavor: "cuda",
                    archive,
                    cuda: Some(libs),
                });
            }
        }
        return None;
    }
    flavors.iter().find_map(|&flavor| {
        let archive = verified(format!("llama-{tag}-bin-win-{flavor}-x64.zip"))?;
        Some(Candidate {
            tag: tag.clone(),
            build,
            flavor,
            archive,
            cuda: None,
        })
    })
}

fn client(fixture: Option<&Url>) -> Result<Client, String> {
    let fixture = fixture.cloned();
    let mut builder = Client::builder()
        .user_agent("Vera-Llama-Updater")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30));
    if fixture.is_some() {
        builder = builder.no_proxy();
    }
    builder
        .redirect(Policy::custom(move |attempt| {
            let url = attempt.url();
            let trusted = if let Some(origin) = &fixture {
                url.origin() == origin.origin()
            } else {
                url.scheme() == "https"
                    && url.port().is_none()
                    && matches!(
                        url.host_str(),
                        Some(
                            "github.com"
                                | "api.github.com"
                                | "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                        )
                    )
            };
            if trusted
                && url.username().is_empty()
                && url.password().is_none()
                && attempt.previous().len() < 5
            {
                attempt.follow()
            } else {
                attempt.error("Недопустимое перенаправление при скачивании релиза")
            }
        }))
        .build()
        .map_err(crate::err)
}

async fn send(client: &Client, url: Url, timeout: Duration) -> Result<Response, String> {
    for attempt in 0..3 {
        match request(client, url.clone(), timeout, false).await {
            Ok(response) => return Ok(response),
            Err(error) if attempt == 2 || !error.retryable => return Err(error.message),
            Err(_) => tokio::time::sleep(Duration::from_secs(1 + attempt)).await,
        }
    }
    unreachable!()
}

async fn request(
    client: &Client,
    url: Url,
    timeout: Duration,
    asset: bool,
) -> Result<Response, FetchError> {
    let mut request = client.get(url).timeout(timeout);
    if asset {
        request = request.header(reqwest::header::ACCEPT, "application/octet-stream");
    }
    let response = request.send().await.map_err(FetchError::network)?;
    if response.status().is_success() {
        Ok(response)
    } else {
        let status = response.status();
        let message = format!("Сервер релизов llama.cpp вернул HTTP {}.", status.as_u16());
        Err(FetchError {
            message,
            retryable: status.is_server_error()
                || matches!(status.as_u16(), 408 | 429)
                || asset && matches!(status.as_u16(), 403 | 404),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn update_notice_is_persisted_once_per_build_and_engine() {
        let profile = tempfile::tempdir().unwrap();
        assert!(record_update_notice(profile.path(), "b13638:vulkan").unwrap());
        assert!(!record_update_notice(profile.path(), "b13638:vulkan").unwrap());
        assert!(record_update_notice(profile.path(), "b13639:vulkan").unwrap());
        assert!(!record_update_notice(profile.path(), "b13639:vulkan").unwrap());
        let cuda = runtime_install::cuda_profile(profile.path());
        assert!(record_update_notice(&cuda, "b13639:cuda").unwrap());
        assert!(!record_update_notice(&cuda, "b13639:cuda").unwrap());
        assert!(!record_update_notice(profile.path(), "b13639:vulkan").unwrap());
    }

    fn release(build: u32, packages: &[&str]) -> Release {
        let tag = format!("b{build}");
        let assets = packages
            .iter()
            .map(|package| {
                let name = format!("{package}-{tag}-bin-win-vulkan-x64.zip");
                Asset {
                    id: None,
                    browser_download_url: format!(
                        "https://github.com{REPOSITORY}/download/{tag}/{name}"
                    ),
                    name,
                    digest: Some(format!("sha256:{}", "a".repeat(64))),
                    size: 1024,
                }
            })
            .collect();
        Release {
            tag_name: tag,
            draft: false,
            assets,
        }
    }

    #[test]
    fn incomplete_newer_release_does_not_make_installed_runtime_an_error() {
        let (response, candidate) = assess_releases(
            vec![release(13637, &[]), release(13636, &["llama"])],
            Some(13636),
            &["vulkan", "cpu"],
            None,
            None,
        )
        .unwrap();
        assert!(candidate.is_none());
        assert_eq!(response["update_available"], false);
        assert_eq!(response["reason"], "no_compatible_update");
        assert_eq!(response["current"]["build"], 13636);
        assert_eq!(response["latest"]["tag"], "b13636");
        assert_eq!(response["latest_release"]["tag"], "b13637");
    }

    #[test]
    fn selects_the_newest_verified_compatible_update_even_if_newer_release_is_incomplete() {
        let (response, candidate) = assess_releases(
            vec![
                release(13636, &["llama"]),
                release(13638, &[]),
                release(13637, &["llama"]),
            ],
            Some(13636),
            &["vulkan", "cpu"],
            None,
            None,
        )
        .unwrap();
        assert_eq!(candidate.unwrap().build, 13637);
        assert_eq!(response["update_available"], true);
        assert_eq!(response["latest"]["tag"], "b13637");
        assert_eq!(response["latest_release"]["tag"], "b13638");
    }

    #[test]
    fn installed_build_is_reported_when_it_is_same_or_newer_than_published_release() {
        for current in [13636, 13637] {
            let mut draft = release(99999, &["llama"]);
            draft.draft = true;
            let (response, candidate) = assess_releases(
                vec![
                    release(13636, &["llama"]),
                    draft,
                    release(13635, &["llama"]),
                ],
                Some(current),
                &["vulkan"],
                None,
                None,
            )
            .unwrap();
            assert!(candidate.is_none());
            assert_eq!(response["update_available"], false);
            assert_eq!(response["reason"], "up_to_date");
            assert_eq!(response["current"]["build"], current);
            assert_eq!(response["latest"]["tag"], format!("b{current}"));
            assert_eq!(response["latest_release"]["tag"], "b13636");
        }
    }

    #[test]
    fn unverified_or_missing_archives_are_never_offered_and_initial_install_reports_error() {
        let mut unverified = release(13637, &["llama"]);
        unverified.assets[0].digest = None;
        let (response, candidate) =
            assess_releases(vec![unverified], Some(13636), &["vulkan"], None, None).unwrap();
        assert!(candidate.is_none());
        assert_eq!(response["reason"], "no_compatible_update");
        assert!(assess_releases(vec![release(13637, &[])], None, &["vulkan"], None, None).is_err());
        assert!(assess_releases(vec![], Some(13636), &["vulkan"], None, None).is_err());
        let (response, candidate) = assess_releases(
            vec![release(13636, &["llama"])],
            None,
            &["vulkan"],
            None,
            None,
        )
        .unwrap();
        assert_eq!(response["update_available"], true);
        assert_eq!(candidate.unwrap().build, 13636);
    }

    #[test]
    #[ignore = "requires access to GitHub"]
    fn assesses_public_release_list_against_installed_runtime() {
        let exe = PathBuf::from(
            std::env::var_os("VERA_LIVE_LLAMA_EXE").expect("specify llama-server.exe"),
        );
        let current = runtime_install::build_number(&exe).expect("detect installed build");
        tauri::async_runtime::block_on(async {
            let downloader = client(None).unwrap();
            let response = send(
                &downloader,
                Url::parse(METADATA).unwrap(),
                Duration::from_secs(30),
            )
            .await
            .unwrap();
            let releases: Vec<Release> =
                serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
            let (response, candidate) =
                assess_releases(releases, Some(current), &["vulkan", "cpu"], None, None).unwrap();
            assert_eq!(response["current"]["build"], current);
            assert_eq!(response["update_available"], candidate.is_some());
            if let Some(candidate) = candidate {
                assert!(candidate.build > current);
            }
            println!("{response}");
        });
    }

    #[test]
    fn interrupted_download_switches_to_verified_asset_api() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let archive = select(
            Release {
                tag_name: "b13700".into(),
                draft: false,
                assets: vec![Asset {
                    id: Some(42),
                    name: "llama-b13700-bin-win-vulkan-x64.zip".into(),
                    browser_download_url: origin
                        .join(&format!(
                            "{REPOSITORY}/download/b13700/llama-b13700-bin-win-vulkan-x64.zip"
                        ))
                        .unwrap()
                        .to_string(),
                    digest: Some(format!("sha256:{}", "a".repeat(64))),
                    size: 4,
                }],
            },
            13700,
            &["vulkan"],
            Some(&origin),
            None,
        )
        .unwrap()
        .archive;

        let server = thread::spawn(move || {
            for (path, response) in [
                ("/ggml-org/llama.cpp/releases/download/b13700/llama-b13700-bin-win-vulkan-x64.zip",
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nAB"),
                ("/repos/ggml-org/llama.cpp/releases/assets/42",
                "HTTP/1.1 302 Found\r\nLocation: /asset.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                ("/asset.zip",
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nABCD"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(&format!("GET {path} ")), "{line}");
                let mut accepts_binary = false;
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
                    accepts_binary |= line.to_ascii_lowercase().starts_with("accept: application/octet-stream");
                }
                assert!(accepts_binary);
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        let downloader = client(Some(&origin)).unwrap();
        let file = tauri::async_runtime::block_on(download(&downloader, &archive)).unwrap();
        assert_eq!(std::fs::read(file.path()).unwrap(), b"ABCD");
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires access to GitHub"]
    fn downloads_public_release_via_asset_api() {
        use sha2::{Digest, Sha256};
        use std::io::Read;

        let tag = std::env::var("VERA_LIVE_LLAMA_TAG").expect("specify a public release tag");
        tauri::async_runtime::block_on(async {
            let downloader = client(None).unwrap();
            let url = Url::parse(&format!(
                "https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/{tag}"
            ))
            .unwrap();
            let response = send(&downloader, url, Duration::from_secs(30))
                .await
                .unwrap();
            let release: Release =
                serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
            let build = release.build().unwrap();
            let archive = select(release, build, &["vulkan"], None, None)
                .unwrap()
                .archive;
            let api = archive.api_url.as_ref().unwrap();
            let file = download_once(&downloader, &archive, api)
                .await
                .unwrap_or_else(|error| panic!("{}", error.message));
            let mut input = file.reopen().unwrap();
            let mut hash = Sha256::new();
            let mut chunk = [0; 65536];
            loop {
                let read = input.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                hash.update(&chunk[..read]);
            }
            let actual: String = hash
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(actual, archive.digest);
        });
    }
}
