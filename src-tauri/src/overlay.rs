//! Overlay window lifecycle: created hidden, shown once its frame is painted.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

pub(crate) const LABEL: &str = "overlay";

pub(crate) fn create(
    app: &AppHandle,
    origin: (i32, i32),
    width: u32,
    height: u32,
) -> Result<(), String> {
    if let Some(stale) = app.get_webview_window(LABEL) {
        let _ = stale.close();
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
    .map_err(|error| format!("Не вдалося відкрити вікно виділення: {error}"))?;

    overlay
        .set_position(PhysicalPosition::new(origin.0, origin.1))
        .map_err(|error| error.to_string())?;

    overlay
        .set_size(PhysicalSize::new(width, height))
        .map_err(|error| error.to_string())
}

pub(crate) fn show(app: &AppHandle) -> Result<(), String> {
    let overlay = app
        .get_webview_window(LABEL)
        .ok_or("Вікно виділення недоступне.")?;

    overlay.show().map_err(|error| error.to_string())?;

    overlay.set_focus().map_err(|error| error.to_string())
}

pub(crate) fn close(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window(LABEL) {
        let _ = overlay.close();
    }
}

pub(crate) fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}
