//! Overlay window lifecycle: created hidden, shown once its frame is painted.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_log::log;

pub(crate) const LABEL: &str = "overlay";
const OPEN_FAILED: &str = "Не вдалося відкрити вікно виділення. Перезапустіть RustLens.";

fn open_failed(error: tauri::Error) -> String {
    log::error!("Overlay window setup failed: {error}");
    OPEN_FAILED.into()
}

pub(crate) fn create(
    app: &AppHandle,
    origin: (i32, i32),
    width: u32,
    height: u32,
) -> Result<(), String> {
    if let Some(stale) = app.get_webview_window(LABEL) {
        let _ = stale.destroy();
    }

    let overlay = WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("index.html?view=overlay".into()),
    )
    .title("RustLens")
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    // Shown by JS after the frame is decoded, otherwise the user sees a black flash.
    .visible(false)
    .build()
    .map_err(open_failed)?;

    overlay
        .set_position(PhysicalPosition::new(origin.0, origin.1))
        .map_err(open_failed)?;

    overlay
        .set_size(PhysicalSize::new(width, height))
        .map_err(open_failed)
}

pub(crate) fn show(app: &AppHandle) -> Result<(), String> {
    let overlay = app
        .get_webview_window(LABEL)
        .ok_or("Вікно виділення недоступне.")?;

    overlay.show().map_err(open_failed)?;

    overlay.set_focus().map_err(open_failed)
}

pub(crate) fn close(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window(LABEL) {
        let _ = overlay.destroy();
    }
}

pub(crate) fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}
