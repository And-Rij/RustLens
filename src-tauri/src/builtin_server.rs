//! Runs the downloaded `llama-server` on loopback for the built-in model.
//! The server is started ahead of the first translation and warmed up: the first Vulkan request
//! takes seconds, which must not land on the player's first capture.

use std::{
    fs::File,
    net::TcpListener,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri_plugin_log::log;

use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::{builtin_model, translation::EngineKind};

pub(crate) const MODEL_ALIAS: &str = "translategemma-4b";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    Gpu,
    Cpu,
}

impl Device {
    pub(crate) fn of(kind: EngineKind) -> Option<Self> {
        match kind {
            EngineKind::BuiltinGpu => Some(Self::Gpu),
            EngineKind::BuiltinCpu => Some(Self::Cpu),
            _ => None,
        }
    }
}

struct Running {
    child: Child,
    device: Device,
    base: String,
    // Set after the health check and warm-up: until then requests get `503 Loading model`.
    ready: bool,
}

#[derive(Default)]
pub struct BuiltinServer {
    running: Mutex<Option<Running>>,
    // Serializes starts so two windows asking at once do not spawn two servers.
    starting: tauri::async_runtime::Mutex<()>,
}

impl BuiltinServer {
    fn take(&self) -> Option<Running> {
        self.running
            .lock()
            .ok()
            .and_then(|mut running| running.take())
    }

    /// Kills the server; also called from the exit handler, so it must not need the async runtime.
    pub(crate) fn kill(&self) {
        if let Some(mut running) = self.take() {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
    }

    pub(crate) async fn stop(&self) {
        let _starting = self.starting.lock().await;
        self.kill();
    }

    fn alive_base(&self, device: Device) -> Option<String> {
        let mut running = self.running.lock().ok()?;
        let current = running.as_mut()?;
        let alive = matches!(current.child.try_wait(), Ok(None));
        (alive && current.ready && current.device == device).then(|| current.base.clone())
    }

    /// Returns the API base of a ready server for `device`, starting or restarting it if needed.
    pub(crate) async fn ensure(&self, app: &AppHandle, device: Device) -> Result<String, String> {
        if let Some(base) = self.alive_base(device) {
            return Ok(base);
        }
        let _starting = self.starting.lock().await;
        if let Some(base) = self.alive_base(device) {
            return Ok(base);
        }
        self.kill();

        let Some((server, model)) = builtin_model::installed(app) else {
            return Err("Спершу завантажте вбудовану модель на екрані «Моделі».".into());
        };
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map(|address| address.port())
            .map_err(|error| {
                log::error!("No free port for llama-server: {error}");
                "Не вдалося запустити вбудовану модель.".to_string()
            })?;

        let mut command = Command::new(&server);
        command
            .arg("-m")
            .arg(&model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-a", MODEL_ALIAS, "-c", "4096", "-np", "1", "--no-webui"])
            .stdin(Stdio::null());
        match device {
            Device::Gpu => command.args(["-ngl", "99"]),
            Device::Cpu => command.args(["-dev", "none", "-ngl", "0"]),
        };
        if let Some(dir) = server.parent() {
            command.current_dir(dir);
        }
        // Server output goes to its own log: it is technical and never contains the user's text.
        let log_file = app
            .path()
            .app_log_dir()
            .ok()
            .and_then(|dir| File::create(dir.join("llama-server.log")).ok());
        match log_file.and_then(|file| Some((file.try_clone().ok()?, file))) {
            Some((out, err)) => command.stdout(out).stderr(err),
            None => command.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let child = command.spawn().map_err(|error| {
            log::error!("Could not start llama-server: {error}");
            "Не вдалося запустити вбудовану модель.".to_string()
        })?;
        exit_with_app(&child);
        let base = format!("http://127.0.0.1:{port}/v1");
        if let Ok(mut running) = self.running.lock() {
            *running = Some(Running {
                child,
                device,
                base: base.clone(),
                ready: false,
            });
        }

        if let Err(error) = self.wait_ready(port).await {
            self.kill();
            log::error!("llama-server did not become ready on {device:?}: {error}");
            return Err(match device {
                Device::Gpu => "Не вдалося запустити модель на відеокарті. Спробуйте режим CPU на екрані «Моделі».".into(),
                Device::Cpu => "Не вдалося запустити вбудовану модель. Подробиці — у llama-server.log у папці журналів.".into(),
            });
        }
        warm_up(&base).await;
        if let Ok(mut running) = self.running.lock()
            && let Some(current) = running.as_mut()
        {
            current.ready = true;
        }
        Ok(base)
    }

    async fn wait_ready(&self, port: u16) -> Result<(), String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|error| error.to_string())?;
        let health = format!("http://127.0.0.1:{port}/health");
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(120) {
            let exited = self
                .running
                .lock()
                .ok()
                .and_then(|mut running| running.as_mut()?.child.try_wait().ok()?);
            if let Some(status) = exited {
                return Err(format!("exited with {status}"));
            }
            if let Ok(response) = client.get(&health).send().await
                && response.status().is_success()
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err("timed out".into())
    }
}

/// Ties the server's lifetime to RustLens, so a crash or a forced kill does not leave ~3 GB behind.
/// Windows kills every process in a kill-on-close job once the last handle to the job closes,
/// and the only handle lives in this process.
#[cfg(windows)]
fn exit_with_app(child: &Child) {
    use std::{os::windows::io::AsRawHandle, sync::OnceLock};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    // Stored as an address: raw handles are not `Send`. The job is never closed on purpose.
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls with a zeroed, correctly sized limit structure.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            (set != 0).then_some(job as usize)
        }
    });
    // SAFETY: the job handle is valid for the whole process and the child handle is owned by `child`.
    let assigned = job.is_some_and(|job| unsafe {
        AssignProcessToJobObject(job as _, child.as_raw_handle()) != 0
    });
    if !assigned {
        log::warn!("llama-server is not tied to the app; it may outlive a crash");
    }
}

// shortcut: macOS and Linux still leak the server on a crash; planned fix in AGENTS.md §12.
#[cfg(not(windows))]
fn exit_with_app(_child: &Child) {}

/// One tiny completion so GPU shaders are compiled before the first real translation.
async fn warm_up(base: &str) {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
    else {
        return;
    };
    let body = json!({
        "model": MODEL_ALIAS,
        "messages": [{ "role": "user", "content": "Hi" }],
        "max_tokens": 1,
    });
    if let Err(error) = client
        .post(format!("{base}/chat/completions"))
        .json(&body)
        .send()
        .await
    {
        log::warn!("llama-server warm-up failed: {error}");
    }
}

/// Starts the server in the background when the saved engine is built-in, so it is warm by the first capture.
pub(crate) fn prewarm(app: &AppHandle, kind: EngineKind) {
    let Some(device) = Device::of(kind) else {
        return;
    };
    if builtin_model::installed(app).is_none() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = app.state::<BuiltinServer>().ensure(&app, device).await {
            log::warn!("Built-in model prewarm failed: {error}");
        }
    });
}
