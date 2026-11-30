mod capture;
mod export;
mod geometry;
mod history;
mod ocr;
mod overlay;
mod result_window;
mod settings;
mod translation;
mod tray;

#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use std::sync::Mutex;
use tauri::Manager;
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
        settings::get_settings,
        settings::update_settings,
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
        // Register single-instance first so a second launch hands off before claiming hotkeys.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .invoke_handler(builder.invoke_handler())
        .on_window_event(|window, event| {
            if window.label() != capture::MAIN_LABEL {
                return;
            }

            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                // The hidden result window must not keep the app running after the main window closes.
                tauri::WindowEvent::Destroyed => {
                    if let Some(result) =
                        window.app_handle().get_webview_window(result_window::LABEL)
                    {
                        let _ = result.destroy();
                    }
                }
                _ => {}
            }
        })
        .manage(CaptureState::default())
        .manage(ocr::OcrState::default())
        .manage(history::HistoryState::default())
        .manage(export::ExportState::default())
        .manage(StartupState::default())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .setup(move |app| {
            let initial_settings = settings::load_or_default(app.handle());
            settings::apply_theme(app.handle(), initial_settings.theme);
            app.manage(settings::SettingsState::new(initial_settings));
            app.manage(translation::LlamaClient::new()?);
            builder.mount_events(app);
            tray::setup(app.handle())?;

            let shortcut = app.global_shortcut().on_shortcut(
                "Ctrl+Shift+L",
                |app: &tauri::AppHandle, _shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }

                    // The handler runs on the event thread: only start the work here.
                    tray::trigger_capture(app);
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
