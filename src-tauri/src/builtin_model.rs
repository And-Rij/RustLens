//! Downloads the built-in models (TranslateGemma for translation, Gemma 4 for explanations)
//! and the llama.cpp runtime they share. All are pinned by URL and SHA-256: a file that does not
//! match is never used.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tauri_plugin_log::log;

use reqwest::{Client, StatusCode, header::RANGE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, async_runtime::spawn_blocking};
use tauri_plugin_opener::OpenerExt;

use crate::{builtin_server::BuiltinServers, capture::MAIN_LABEL};

struct Asset {
    url: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
}

/// What a built-in model is for; each has its own file and server, the runtime is shared.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum BuiltinModel {
    Translation,
    Explanation,
}

impl BuiltinModel {
    const ALL: [Self; 2] = [Self::Translation, Self::Explanation];

    fn asset(self) -> &'static Asset {
        match self {
            Self::Translation => &TRANSLATION_MODEL,
            Self::Explanation => &EXPLANATION_MODEL,
        }
    }

    /// The model name the server answers to.
    pub(crate) fn alias(self) -> &'static str {
        match self {
            Self::Translation => "translategemma-4b",
            Self::Explanation => "gemma-4-e4b",
        }
    }
}

const TRANSLATION_MODEL: Asset = Asset {
    url: "https://huggingface.co/mradermacher/translategemma-4b-it-GGUF/resolve/d37868f759d2f817a43d28dd80cf9f982ffa62fd/translategemma-4b-it.Q4_K_M.gguf",
    file: "translategemma-4b-it.Q4_K_M.gguf",
    size: 2_489_909_760,
    sha256: "81200d03e843d2ec1ece6eeafe7d13cb6e5211e1fcd336ade55790b683a08330",
};

/// Google's quantization-aware Q4_0 build (Apache 2.0): close to full quality in a 5 GB file (~3 GB of VRAM). Chosen over
/// Qwen3.5 4B/9B in a side-by-side test on game lines (2026-12-14).
const EXPLANATION_MODEL: Asset = Asset {
    url: "https://huggingface.co/google/gemma-4-E4B-it-qat-q4_0-gguf/resolve/4b4a2c1d584be7264f87aac328a1bc739ce81b6c/gemma-4-E4B_q4_0-it.gguf",
    file: "gemma-4-E4B_q4_0-it.gguf",
    size: 5_154_941_280,
    sha256: "676c35070db6dbe52f93e9c864ee0fba4eddea94b9c875d9cb10daff453fbaee",
};

/// Vulkan builds also ship the CPU backends, so one runtime serves both device modes.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const RUNTIME: Option<Asset> = Some(Asset {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13046/llama-b13046-bin-win-vulkan-x64.zip",
    file: "llama-b13046-bin-win-vulkan-x64.zip",
    size: 38_685_480,
    sha256: "09c0b06d0ed1ac1a137cf683514c2e627a14dfe7f5ce57ec98aaaf2887171264",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const RUNTIME: Option<Asset> = Some(Asset {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13046/llama-b13046-bin-macos-arm64.tar.gz",
    file: "llama-b13046-bin-macos-arm64.tar.gz",
    size: 17_197_102,
    sha256: "ea79f109ac189c22f4da4fdc398875770480bdd53193074aa0b9a82fcf7db076",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: Option<Asset> = Some(Asset {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13046/llama-b13046-bin-ubuntu-vulkan-x64.tar.gz",
    file: "llama-b13046-bin-ubuntu-vulkan-x64.tar.gz",
    size: 36_596_231,
    sha256: "7fc9ba213d93dabd4f5d353f684e01c4f8fb0818978e29a8fd42760ed9bb09c0",
});
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64"),
)))]
const RUNTIME: Option<Asset> = None;

const RUNTIME_DIR: &str = "llama-b13046";
const PROGRESS_EVENT: &str = "builtin-model-progress";
const GEMMA_TERMS_URL: &str = "https://ai.google.dev/gemma/terms";
const NOTICE_FILE: &str = "NOTICE.txt";
/// Only TranslateGemma needs it: Gemma 4 is Apache 2.0, not under the Gemma Terms of Use.
const NOTICE: &str = "TranslateGemma 4B is provided under and subject to the Gemma Terms of Use \
found at https://ai.google.dev/gemma/terms and the Gemma Prohibited Use Policy at \
https://ai.google.dev/gemma/prohibited_use_policy.\n\
This file is an unmodified GGUF quantization (Q4_K_M) published at \
https://huggingface.co/mradermacher/translategemma-4b-it-GGUF.\n";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum BuiltinState {
    Unsupported,
    Missing,
    Downloading,
    Verifying,
    Ready,
}

/// Sizes are in decimal megabytes: specta refuses `u64` and turns `f64` into `number | null`.
/// The runtime counts toward a model's size only while it still has to be downloaded.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinStatus {
    model: BuiltinModel,
    state: BuiltinState,
    downloaded_mb: u32,
    total_mb: u32,
    error: Option<String>,
}

fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes / 1_000_000).unwrap_or(u32::MAX)
}

struct Job {
    model: BuiltinModel,
    // Fixed at the start: the runtime leaves the remaining size once it is unpacked.
    total: u64,
    cancel: AtomicBool,
    downloaded: AtomicU64,
    verifying: AtomicBool,
}

impl Job {
    fn status(&self) -> BuiltinStatus {
        let state = if self.verifying.load(Ordering::Relaxed) {
            BuiltinState::Verifying
        } else {
            BuiltinState::Downloading
        };
        BuiltinStatus {
            model: self.model,
            state,
            downloaded_mb: megabytes(self.downloaded.load(Ordering::Relaxed)),
            total_mb: megabytes(self.total),
            error: None,
        }
    }
}

/// One download at a time: both models need the shared runtime, and two jobs would write the
/// same archive.
#[derive(Default)]
pub struct BuiltinDownloadState {
    active: Mutex<Option<Arc<Job>>>,
    // Kept so a failure is still explained when the Models screen was not open at the time.
    last_error: Mutex<Option<(BuiltinModel, String)>>,
}

impl BuiltinDownloadState {
    fn active(&self) -> Option<Arc<Job>> {
        self.active.lock().ok().and_then(|job| job.clone())
    }

    fn set_last_error(&self, error: Option<(BuiltinModel, String)>) {
        if let Ok(mut last) = self.last_error.lock() {
            *last = error;
        }
    }

    fn last_error(&self, model: BuiltinModel) -> Option<String> {
        let last = self.last_error.lock().ok()?;
        last.as_ref()
            .filter(|(failed, _)| *failed == model)
            .map(|(_, error)| error.clone())
    }
}

fn runtime_installed(root: &Path) -> bool {
    find_server(&root.join(RUNTIME_DIR)).is_some()
}

/// Bytes still to fetch when nothing is on disk yet.
fn total_size(root: &Path, model: BuiltinModel) -> u64 {
    let runtime = match &RUNTIME {
        Some(runtime) if !runtime_installed(root) => runtime.size,
        _ => 0,
    };
    model.asset().size + runtime
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|dir| dir.join("builtin"))
        .map_err(|error| {
            log::error!("App data dir is unavailable: {error}");
            "Папка даних застосунку недоступна.".to_string()
        })
}

fn model_path(root: &Path, model: BuiltinModel) -> PathBuf {
    root.join(model.asset().file)
}

fn partial(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

fn find_server(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_server(&path) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|file| file == name) {
            return Some(path);
        }
    }
    None
}

/// Paths of the server and a fully downloaded and verified model, if both are there.
pub(crate) fn installed(app: &AppHandle, model: BuiltinModel) -> Option<(PathBuf, PathBuf)> {
    let root = root(app).ok()?;
    let path = model_path(&root, model);
    let server = find_server(&root.join(RUNTIME_DIR))?;
    path.is_file().then_some((server, path))
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |metadata| metadata.len())
}

/// Bytes of `total_size` already on disk: finished files in full, partial ones as far as they go.
fn bytes_on_disk(root: &Path, model: BuiltinModel) -> u64 {
    let asset = model.asset();
    let path = model_path(root, model);
    let model_bytes = if path.is_file() {
        asset.size
    } else {
        file_len(&partial(&path)).min(asset.size)
    };
    let runtime_bytes = match &RUNTIME {
        Some(runtime) if !runtime_installed(root) => {
            file_len(&partial(&root.join(runtime.file))).min(runtime.size)
        }
        _ => 0,
    };
    model_bytes + runtime_bytes
}

fn current_status(
    app: &AppHandle,
    state: &BuiltinDownloadState,
    model: BuiltinModel,
) -> BuiltinStatus {
    let status = |state, downloaded: u64, total: u64| BuiltinStatus {
        model,
        state,
        downloaded_mb: megabytes(downloaded),
        total_mb: megabytes(total),
        error: None,
    };
    if RUNTIME.is_none() {
        return status(BuiltinState::Unsupported, 0, 0);
    }
    if let Some(job) = state.active().filter(|job| job.model == model) {
        return job.status();
    }
    let size = model.asset().size;
    if installed(app, model).is_some() {
        return status(BuiltinState::Ready, size, size);
    }
    let (downloaded, total) = root(app).map_or((0, size), |root| {
        (bytes_on_disk(&root, model), total_size(&root, model))
    });
    BuiltinStatus {
        error: state.last_error(model),
        ..status(BuiltinState::Missing, downloaded, total)
    }
}

fn require_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == MAIN_LABEL {
        Ok(())
    } else {
        Err("Вбудована модель керується лише в головному вікні.".into())
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) fn get_builtin_status(
    app: AppHandle,
    state: State<'_, BuiltinDownloadState>,
    model: BuiltinModel,
) -> BuiltinStatus {
    current_status(&app, &state, model)
}

/// Starts or resumes the download in the background; progress arrives as `builtin-model-progress`.
#[tauri::command]
#[specta::specta]
pub(crate) fn download_builtin_model(
    window: WebviewWindow,
    state: State<'_, BuiltinDownloadState>,
    model: BuiltinModel,
) -> Result<BuiltinStatus, String> {
    require_main(&window)?;
    let app = window.app_handle().clone();
    let Some(runtime) = RUNTIME.as_ref() else {
        return Err("Вбудована модель недоступна на цій платформі.".into());
    };
    let root = root(&app)?;
    let job = {
        let mut active = state
            .active
            .lock()
            .map_err(|_| "Стан завантаження недоступний.".to_string())?;
        if let Some(job) = active.as_ref() {
            return Err(if job.model == model {
                "Модель уже завантажується.".into()
            } else {
                "Зачекайте, поки завершиться інше завантаження.".into()
            });
        }
        let job = Arc::new(Job {
            model,
            total: total_size(&root, model),
            cancel: AtomicBool::new(false),
            downloaded: AtomicU64::new(bytes_on_disk(&root, model)),
            verifying: AtomicBool::new(false),
        });
        *active = Some(job.clone());
        job
    };
    state.set_last_error(None);
    let status = job.status();

    tauri::async_runtime::spawn(async move {
        let result = install(&app, &root, runtime, &job).await;
        let downloads = app.state::<BuiltinDownloadState>();
        if let Ok(mut active) = downloads.active.lock() {
            *active = None;
        }
        // A cancel the user asked for is not an error: the card already offers "Продовжити".
        if !job.cancel.load(Ordering::Relaxed) {
            downloads.set_last_error(result.err().map(|error| (model, error)));
        }
        let status = current_status(&app, &downloads, model);
        let _ = app.emit_to(MAIN_LABEL, PROGRESS_EVENT, &status);
    });

    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub(crate) fn cancel_builtin_download(
    window: WebviewWindow,
    state: State<'_, BuiltinDownloadState>,
) -> Result<(), String> {
    require_main(&window)?;
    if let Some(job) = state.active() {
        job.cancel.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_builtin_model(
    window: WebviewWindow,
    state: State<'_, BuiltinDownloadState>,
    servers: State<'_, BuiltinServers>,
    model: BuiltinModel,
) -> Result<BuiltinStatus, String> {
    require_main(&window)?;
    // Also while the other model downloads: deleting the last model removes the whole folder,
    // the runtime archive being downloaded included.
    if let Some(job) = state.active() {
        return Err(if job.model == model {
            "Спершу скасуйте завантаження.".into()
        } else {
            "Зачекайте, поки завершиться інше завантаження.".into()
        });
    }
    let app = window.app_handle().clone();
    servers.get(model).stop();
    state.set_last_error(None);
    let root = root(&app)?;
    spawn_blocking(move || remove_model(&root, model))
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result.map_err(|error| error.to_string()))
        .map_err(|error| {
            log::error!("Could not delete the built-in model: {error}");
            "Не вдалося видалити файли моделі. Закрийте програми, що можуть їх використовувати, і повторіть.".to_string()
        })?;
    Ok(current_status(&app, &state, model))
}

fn remove_file_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the model's files; the shared runtime goes too once no other model needs it.
fn remove_model(root: &Path, model: BuiltinModel) -> std::io::Result<()> {
    let path = model_path(root, model);
    remove_file_if_present(&path)?;
    remove_file_if_present(&partial(&path))?;
    if model == BuiltinModel::Translation {
        remove_file_if_present(&root.join(NOTICE_FILE))?;
    }
    let other_left = BuiltinModel::ALL.into_iter().any(|other| {
        let path = model_path(root, other);
        other != model && (path.is_file() || partial(&path).is_file())
    });
    if other_left {
        return Ok(());
    }
    match fs::remove_dir_all(root) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) fn open_gemma_terms(window: WebviewWindow) -> Result<(), String> {
    require_main(&window)?;
    window
        .app_handle()
        .opener()
        .open_url(GEMMA_TERMS_URL, None::<&str>)
        .map_err(|error| {
            log::error!("Could not open the Gemma terms: {error}");
            format!("Не вдалося відкрити браузер. Умови: {GEMMA_TERMS_URL}")
        })
}

async fn install(app: &AppHandle, root: &Path, runtime: &Asset, job: &Job) -> Result<(), String> {
    fs::create_dir_all(root).map_err(write_error)?;
    let client = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| {
            log::error!("Could not create the download client: {error}");
            "Не вдалося підготувати завантаження.".to_string()
        })?;
    let progress = Progress::new(app);

    let runtime_dir = root.join(RUNTIME_DIR);
    if !runtime_installed(root) {
        let archive = root.join(runtime.file);
        download(&client, runtime, &archive, job, &progress).await?;
        let (archive_for_extract, dir) = (archive.clone(), runtime_dir.clone());
        spawn_blocking(move || extract(&archive_for_extract, &dir))
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result)
            .map_err(|error| {
                log::error!("Could not unpack the llama.cpp runtime: {error}");
                "Не вдалося розпакувати рушій моделі.".to_string()
            })?;
        let _ = fs::remove_file(&archive);
    }

    let model = model_path(root, job.model);
    if !model.is_file() {
        download(&client, job.model.asset(), &model, job, &progress).await?;
        if job.model == BuiltinModel::Translation {
            let _ = fs::write(root.join(NOTICE_FILE), NOTICE);
        }
    }
    Ok(())
}

/// Emits progress at most a few times per second.
struct Progress<'a> {
    app: &'a AppHandle,
    last: Mutex<Instant>,
}

impl<'a> Progress<'a> {
    fn new(app: &'a AppHandle) -> Self {
        Self {
            app,
            last: Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }

    fn report(&self, job: &Job, force: bool) {
        let Ok(mut last) = self.last.lock() else {
            return;
        };
        if !force && last.elapsed() < Duration::from_millis(250) {
            return;
        }
        *last = Instant::now();
        let _ = self.app.emit_to(MAIN_LABEL, PROGRESS_EVENT, &job.status());
    }
}

fn write_error(error: std::io::Error) -> String {
    log::error!("Could not write the built-in model files: {error}");
    "Не вдалося записати файли моделі. Перевірте вільне місце на диску.".into()
}

fn network_error(error: impl std::fmt::Display) -> String {
    log::error!("Built-in model download failed: {error}");
    "Завантаження перервалося. Перевірте інтернет і натисніть «Продовжити».".into()
}

/// Downloads `asset` to `dest`, resuming a `.partial` file, and renames it only after the hash matches.
async fn download(
    client: &Client,
    asset: &Asset,
    dest: &Path,
    job: &Job,
    progress: &Progress<'_>,
) -> Result<(), String> {
    // The chunk loop is not reached for a file that is already complete, so cancel is checked here too.
    if job.cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let part = partial(dest);
    let mut have = file_len(&part);
    if have > asset.size {
        fs::remove_file(&part).map_err(write_error)?;
        have = 0;
    }

    if have < asset.size {
        let response = client
            .get(asset.url)
            .header(RANGE, format!("bytes={have}-"))
            .send()
            .await
            .map_err(network_error)?;
        let mut file = match response.status() {
            StatusCode::PARTIAL_CONTENT => {
                fs::OpenOptions::new().create(true).append(true).open(&part)
            }
            StatusCode::OK => {
                // The server ignored the range: start over instead of appending a second copy.
                job.downloaded.fetch_sub(have, Ordering::Relaxed);
                File::create(&part)
            }
            status => return Err(network_error(format!("{} returned {status}", asset.url))),
        }
        .map_err(write_error)?;
        let mut response = response;
        while let Some(chunk) = response.chunk().await.map_err(network_error)? {
            if job.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            file.write_all(&chunk).map_err(write_error)?;
            job.downloaded
                .fetch_add(chunk.len() as u64, Ordering::Relaxed);
            progress.report(job, false);
        }
        file.flush().map_err(write_error)?;
    }

    job.verifying.store(true, Ordering::Relaxed);
    progress.report(job, true);
    let (path, expected) = (part.clone(), asset.sha256);
    let matches = spawn_blocking(move || sha256_file(&path).map(|hash| hash == expected))
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result.map_err(|error| error.to_string()))
        .map_err(|error| {
            log::error!("Could not hash {}: {error}", part.display());
            "Не вдалося перевірити завантажений файл.".to_string()
        })?;
    job.verifying.store(false, Ordering::Relaxed);
    if !matches {
        log::error!("{} does not match its SHA-256", asset.file);
        job.downloaded
            .fetch_sub(file_len(&part).min(asset.size), Ordering::Relaxed);
        let _ = fs::remove_file(&part);
        return Err("Завантажений файл пошкоджено, його видалено. Спробуйте ще раз.".into());
    }
    fs::rename(&part, dest).map_err(write_error)
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Unpacks with the system `tar`: Windows 10+ ships bsdtar, which also reads `.zip`.
fn extract(archive: &Path, dir: &Path) -> Result<(), String> {
    let staging = dir.with_extension("tmp");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|error| error.to_string())?;

    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Full path: a `tar` earlier on PATH (e.g. GNU tar from Git) cannot read zip files.
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut command = Command::new(Path::new(&system).join("System32").join("tar.exe"));
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(not(windows))]
    let mut command = Command::new("tar");

    let output = command
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(&staging)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    if find_server(&staging).is_none() {
        return Err("llama-server is missing from the archive".into());
    }
    let _ = fs::remove_dir_all(dir);
    fs::rename(&staging, dir).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_a_known_digest() {
        let dir = std::env::temp_dir().join(format!("rustlens-sha-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc.txt");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rustlens-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn partial_files_are_counted_up_to_their_size() {
        let root = temp_root("builtin-partial");
        fs::write(
            partial(&model_path(&root, BuiltinModel::Translation)),
            vec![0; 10],
        )
        .unwrap();
        assert_eq!(bytes_on_disk(&root, BuiltinModel::Translation), 10);
        assert_eq!(bytes_on_disk(&root, BuiltinModel::Explanation), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_one_model_keeps_the_runtime_the_other_still_uses() {
        let root = temp_root("builtin-delete");
        let runtime = root.join(RUNTIME_DIR);
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("llama-server"), b"").unwrap();
        fs::write(model_path(&root, BuiltinModel::Translation), b"").unwrap();
        fs::write(root.join(NOTICE_FILE), b"").unwrap();
        fs::write(partial(&model_path(&root, BuiltinModel::Explanation)), b"").unwrap();

        remove_model(&root, BuiltinModel::Translation).unwrap();
        assert!(!model_path(&root, BuiltinModel::Translation).exists());
        assert!(!root.join(NOTICE_FILE).exists());
        assert!(
            runtime.exists(),
            "the explanation download still needs the runtime"
        );

        remove_model(&root, BuiltinModel::Explanation).unwrap();
        assert!(!root.exists());
    }
}
