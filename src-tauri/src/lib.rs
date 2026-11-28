mod capture;
mod export;
mod geometry;
mod history;
mod ocr;
mod overlay;
mod result_window;
mod translation;

#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use tauri_specta::{Builder, collect_commands};

use crate::capture::CaptureState;

#[derive(Default)]
struct StartupState {
    error: Mutex<Option<String>>,
}

#[tauri::command]
#[specta::specta]
fn get_shortcut_status(state: tauri::State<'_, StartupState>) -> Result<Option<String>, String> {
    let error = state
        .error
        .lock()
        .map_err(|_| "Failed to lock startup state".to_string())?;

    Ok(error.clone())
}

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::new().commands(collect_commands![
        get_shortcut_status,
        capture::start_capture,
        capture::get_capture_frame,
        capture::show_overlay,
        capture::submit_selection,
        capture::get_fragment,
        result_window::hide_result_window,
        ocr::recognize_fragment,
        translation::list_translation_models,
        translation::translate_text,
        history::list_history,
        history::set_history_export_mark,
        export::export_anki_tsv,
        export::reveal_last_export,
        capture::cancel_capture
    ])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();

    #[cfg(debug_assertions)]
    {
        let bindings = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
        let export = builder.export(Typescript::default(), bindings);
        if let Err(error) = &export {
            eprintln!("Builder export error: {error}");
        }
        if std::env::var_os("RUSTLENS_EXPORT_BINDINGS").is_some() {
            if export.is_err() {
                std::process::exit(1);
            }
            return;
        }
    }

    tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .on_window_event(|window, event| {
            // The hidden result window must not keep the app running after the main window closes.
            if window.label() == capture::MAIN_LABEL
                && matches!(event, tauri::WindowEvent::Destroyed)
                && let Some(result) = window.app_handle().get_webview_window(result_window::LABEL)
            {
                let _ = result.destroy();
            }
        })
        .manage(CaptureState::default())
        .manage(ocr::OcrState::default())
        .manage(history::HistoryState::default())
        .manage(export::ExportState::default())
        .manage(StartupState::default())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            app.manage(translation::LlamaClient::new()?);
            builder.mount_events(app);

            let shortcut = app.global_shortcut().on_shortcut(
                "Ctrl+Shift+L",
                |app: &tauri::AppHandle, _shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }

                    // The handler runs on the event thread: only start the work here.
                    let app = app.clone();

                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = capture::begin_capture(&app).await {
                            let _ = app.emit("capture-error", error);
                        }
                    });
                },
            );

            if let Err(error) = shortcut {
                let state = app.state::<StartupState>();

                if let Ok(mut slot) = state.error.lock() {
                    *slot = Some(error.to_string())
                }
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
