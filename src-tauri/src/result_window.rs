use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_log::log;

use crate::capture::CaptureState;
use crate::geometry::{Rect, result_window_rect};

pub(crate) const LABEL: &str = "result";

// Logical pixels. The page reports its content height and the window follows it up to the cap.
const WIDTH: f64 = 360.0;
const MIN_HEIGHT: f64 = 120.0;
const MAX_HEIGHT: f64 = 480.0;
const FIRST_HEIGHT: f64 = 240.0;

pub(crate) fn open(app: &AppHandle, selection: Rect) -> Result<(), String> {
    let (window, height) = if let Some(window) = app.get_webview_window(LABEL) {
        // The last fitted height: the page reports a new one only when its content height changes.
        let height = window
            .inner_size()
            .and_then(|size| Ok(size.to_logical::<f64>(window.scale_factor()?).height))
            .unwrap_or(FIRST_HEIGHT);
        (window, height)
    } else {
        let window =
            WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html?view=result".into()))
                .title("RustLens")
                .decorations(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(false)
                .build()
                .map_err(|error| error.to_string())?;
        crate::settings::apply_window_theme(&window, crate::settings::current_theme(app));
        (window, FIRST_HEIGHT)
    };

    if let Err(error) = place(&window, selection, height)
        .and_then(|()| {
            app.emit_to(LABEL, "fragment-ready", ())
                .map_err(|error| error.to_string())
        })
        .and_then(|()| window.show().map_err(|error| error.to_string()))
    {
        let _ = window.destroy();
        return Err(error);
    }

    if let Err(error) = window.set_focus() {
        log::error!("Failed to focus the result window: {error}");
    }

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) fn hide_result_window(window: WebviewWindow) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Ця дія доступна у вікні результату.".into());
    }

    window.hide().map_err(|error| {
        log::error!("Failed to hide the result window: {error}");
        "Не вдалося закрити вікно результату.".into()
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) fn fit_result_window(
    window: WebviewWindow,
    capture: State<'_, CaptureState>,
    height: f64,
) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Ця дія доступна у вікні результату.".into());
    }
    if !height.is_finite() {
        return Err("Некоректна висота вікна результату.".into());
    }
    let Some(selection) = capture.fragment_rect()? else {
        return Ok(());
    };

    // Placing again keeps the taller window off the selected text.
    place(&window, selection, height.clamp(MIN_HEIGHT, MAX_HEIGHT)).map_err(|error| {
        log::error!("Failed to fit the result window: {error}");
        "Не вдалося змінити розмір вікна результату.".into()
    })
}

/// Languages and models are chosen in the main window, so the result window links to it.
#[tauri::command]
#[specta::specta]
pub(crate) fn show_main_window(window: WebviewWindow) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Ця дія доступна у вікні результату.".into());
    }
    crate::tray::show_main(window.app_handle());
    Ok(())
}

fn place(window: &WebviewWindow, selection: Rect, height: f64) -> Result<(), String> {
    let center_x = selection.x as f64 + selection.width as f64 / 2.0;
    let center_y = selection.y as f64 + selection.height as f64 / 2.0;
    let monitor = window
        .monitor_from_point(center_x, center_y)
        .map_err(|error| error.to_string())?
        .ok_or("No monitor contains the selected fragment")?;
    let area = monitor.work_area();
    let work_area = Rect::new(
        i64::from(area.position.x),
        i64::from(area.position.y),
        i64::from(area.size.width),
        i64::from(area.size.height),
    );

    let scale = monitor.scale_factor();
    let size = LogicalSize::new(WIDTH, height).to_physical::<u32>(scale);
    let gap = (12.0 * scale).round() as u32;
    let bounds = result_window_rect(selection, work_area, (size.width, size.height), gap)
        .ok_or("The monitor has no usable work area")?;

    // Move to the target monitor before applying its scaled size.
    window
        .set_position(PhysicalPosition::new(bounds.x as i32, bounds.y as i32))
        .map_err(|error| error.to_string())?;
    window
        .set_size(PhysicalSize::new(bounds.width as u32, bounds.height as u32))
        .map_err(|error| error.to_string())
}
