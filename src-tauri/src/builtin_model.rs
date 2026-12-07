//! Downloads the built-in TranslateGemma model and the llama.cpp runtime that serves it.
//! Both are pinned by URL and SHA-256: a file that does not match is never used.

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
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, async_runtime::spawn_blocking};
use tauri_plugin_opener::OpenerExt;

use crate::{builtin_server::BuiltinServer, capture::MAIN_LABEL};

struct Asset {
    url: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
}

const MODEL: Asset = Asset {
    url: "https://huggingface.co/mradermacher/translategemma-4b-it-GGUF/resolve/d37868f759d2f817a43d28dd80cf9f982ffa62fd/translategemma-4b-it.Q4_K_M.gguf",
    file: "translategemma-4b-it.Q4_K_M.gguf",
    size: 2_489_909_760,
    sha256: "81200d03e843d2ec1ece6eeafe7d13cb6e5211e1fcd336ade55790b683a08330",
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
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinStatus {
    state: BuiltinState,
    downloaded_mb: u32,
    total_mb: u32,
    error: Option<String>,
}

fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes / 1_000_000).unwrap_or(u32::MAX)
}

struct Job {
    cancel: AtomicBool,
    downloaded: AtomicU64,
    verifying: AtomicBool,
}

#[derive(Default)]
pub struct BuiltinDownloadState {
    active: Mutex<Option<Arc<Job>>>,
    // Kept so a failure is still explained when the Models screen was not open at the time.
    last_error: Mutex<Option<String>>,
}

impl BuiltinDownloadState {
    fn active(&self) -> Option<Arc<Job>> {
        self.active.lock().ok().and_then(|job| job.clone())
    }

    fn set_last_error(&self, error: Option<String>) {
        if let Ok(mut last) = self.last_error.lock() {
            *last = error;
        }
    }
}

fn total_size() -> u64 {
    MODEL.size + RUNTIME.as_ref().map_or(0, |runtime| runtime.size)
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

fn model_path(root: &Path) -> PathBuf {
    root.join(MODEL.file)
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

/// Paths of a fully downloaded and verified installation, if there is one.
pub(crate) fn installed(app: &AppHandle) -> Option<(PathBuf, PathBuf)> {
    let root = root(app).ok()?;
    let model = model_path(&root);
    let server = find_server(&root.join(RUNTIME_DIR))?;
    model.is_file().then_some((server, model))
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |metadata| metadata.len())
}

/// Bytes already on disk, counting finished parts in full and partial files as far as they go.
fn bytes_on_disk(root: &Path) -> u64 {
    let model = model_path(root);
    let model_bytes = if model.is_file() {
        MODEL.size
    } else {
        file_len(&partial(&model)).min(MODEL.size)
    };
    let runtime_bytes = RUNTIME.as_ref().map_or(0, |runtime| {
        if find_server(&root.join(RUNTIME_DIR)).is_some() {
            runtime.size
        } else {
            file_len(&partial(&root.join(runtime.file))).min(runtime.size)
        }
    });
    model_bytes + runtime_bytes
}

fn current_status(app: &AppHandle, state: &BuiltinDownloadState) -> BuiltinStatus {
    let status = |state, downloaded: u64| BuiltinStatus {
        state,
        downloaded_mb: megabytes(downloaded),
        total_mb: megabytes(total_size()),
        error: None,
    };
    if RUNTIME.is_none() {
        return status(BuiltinState::Unsupported, 0);
    }
    if let Some(job) = state.active() {
        let stage = if job.verifying.load(Ordering::Relaxed) {
            BuiltinState::Verifying
        } else {
            BuiltinState::Downloading
        };
        return status(stage, job.downloaded.load(Ordering::Relaxed));
    }
    if installed(app).is_some() {
        return status(BuiltinState::Ready, total_size());
    }
    let downloaded = root(app).map_or(0, |root| bytes_on_disk(&root));
    BuiltinStatus {
        error: state.last_error.lock().ok().and_then(|error| error.clone()),
        ..status(BuiltinState::Missing, downloaded)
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
) -> BuiltinStatus {
    current_status(&app, &state)
}

/// Starts or resumes the download in the background; progress arrives as `builtin-model-progress`.
#[tauri::command]
#[specta::specta]
pub(crate) fn download_builtin_model(
    window: WebviewWindow,
    state: State<'_, BuiltinDownloadState>,
) -> Result<BuiltinStatus, String> {
    require_main(&window)?;
    let app = window.app_handle().clone();
    let Some(runtime) = RUNTIME.as_ref() else {
        return Err("Вбудована модель недоступна на цій платформі.".into());
    };
    let root = root(&app)?;
    {
        state.set_last_error(None);
        let mut active = state
            .active
            .lock()
            .map_err(|_| "Стан завантаження недоступний.".to_string())?;
        if active.is_some() {
            return Err("Модель уже завантажується.".into());
        }
        *active = Some(Arc::new(Job {
            cancel: AtomicBool::new(false),
            downloaded: AtomicU64::new(bytes_on_disk(&root)),
            verifying: AtomicBool::new(false),
        }));
    }
    let status = current_status(&app, &state);

    tauri::async_runtime::spawn(async move {
        let downloads = app.state::<BuiltinDownloadState>();
        let Some(job) = downloads.active() else {
            return;
        };
        let result = install(&app, &root, runtime, &job).await;
        if let Ok(mut active) = downloads.active.lock() {
            *active = None;
        }
        // A cancel the user asked for is not an error: the card already offers "Продовжити".
        if !job.cancel.load(Ordering::Relaxed) {
            downloads.set_last_error(result.err());
        }
        let status = current_status(&app, &downloads);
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
    server: State<'_, BuiltinServer>,
) -> Result<BuiltinStatus, String> {
    require_main(&window)?;
    if state.active().is_some() {
        return Err("Спершу скасуйте завантаження.".into());
    }
    let app = window.app_handle().clone();
    server.stop();
    state.set_last_error(None);
    let root = root(&app)?;
    spawn_blocking(move || match fs::remove_dir_all(&root) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
    .await
    .map_err(|error| error.to_string())
    .and_then(|result| result.map_err(|error| error.to_string()))
    .map_err(|error| {
        log::error!("Could not delete the built-in model: {error}");
        "Не вдалося видалити файли моделі. Закрийте програми, що можуть їх використовувати, і повторіть.".to_string()
    })?;
    Ok(current_status(&app, &state))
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
    if find_server(&runtime_dir).is_none() {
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

    let model = model_path(root);
    if !model.is_file() {
        download(&client, &MODEL, &model, job, &progress).await?;
        let _ = fs::write(root.join("NOTICE.txt"), NOTICE);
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
        let state = if job.verifying.load(Ordering::Relaxed) {
            BuiltinState::Verifying
        } else {
            BuiltinState::Downloading
        };
        let status = BuiltinStatus {
            state,
            downloaded_mb: megabytes(job.downloaded.load(Ordering::Relaxed)),
            total_mb: megabytes(total_size()),
            error: None,
        };
        let _ = self.app.emit_to(MAIN_LABEL, PROGRESS_EVENT, &status);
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

    #[test]
    fn partial_files_are_counted_up_to_their_size() {
        let root = std::env::temp_dir().join(format!("rustlens-builtin-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(partial(&model_path(&root)), vec![0; 10]).unwrap();
        assert_eq!(bytes_on_disk(&root), 10);
        fs::remove_dir_all(root).unwrap();
    }
}
