mod builtin_model;
mod builtin_server;
mod capture;
mod explanation;
mod export;
mod games;
mod geometry;
mod history;
mod ocr;
mod overlay;
mod result_window;
mod settings;
mod shortcut;
mod translation;
mod tray;

#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use tauri::Manager;
use tauri_plugin_global_shortcut::ShortcutState;

use tauri_specta::{Builder, collect_commands};

use crate::capture::CaptureState;

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::new().commands(collect_commands![
        shortcut::get_shortcut_status,
        shortcut::set_shortcut_paused,
        capture::get_capture_frame,
        capture::show_overlay,
        capture::submit_selection,
        capture::get_fragment,
        result_window::hide_result_window,
        result_window::show_main_window,
        result_window::fit_result_window,
        ocr::recognize_fragment,
        translation::list_translation_models,
        translation::translate_text,
        explanation::explain_text,
        translation::has_api_key,
        translation::set_api_key,
        builtin_model::get_builtin_status,
        builtin_model::download_builtin_model,
        builtin_model::cancel_builtin_download,
        builtin_model::delete_builtin_model,
        builtin_model::open_gemma_terms,
        games::new_game_round,
        history::list_history,
        history::set_history_export_mark,
        history::update_history_entry,
        history::delete_history_entry,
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
        // Release builds have no console; keep technical failure causes in the app log dir.
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(tauri_plugin_log::log::LevelFilter::Info)
                .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
                .max_file_size(1_000_000)
                .build(),
        )
        .invoke_handler(builder.invoke_handler())
        .on_window_event(|window, event| {
            // Alt+F4 in the overlay must end the capture like Esc, or the next capture is refused.
            // Our own code closes the overlay with `destroy`, which sends no close request.
            if window.label() == overlay::LABEL {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    // We destroy it ourselves; letting Tauri close it too would close it twice.
                    api.prevent_close();
                    let _ = capture::cancel_capture(window.app_handle().clone());
                    // Without an active session there is nothing to cancel, but the window still goes.
                    overlay::close(window.app_handle());
                }
                return;
            }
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
        .manage(shortcut::ShortcutManagerState::default())
        .manage(builtin_model::BuiltinDownloadState::default())
        .manage(builtin_server::BuiltinServers::default())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        // The handler runs on the event thread: only start the work here.
                        tray::trigger_capture(app, shortcut::action(app, shortcut));
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .setup(move |app| {
            let mut initial_settings = settings::load_or_default(app.handle());
            settings::apply_theme(app.handle(), initial_settings.theme);
            let (active_shortcut, repeat_shortcut) = shortcut::register_initial(
                app.handle(),
                &initial_settings.shortcut,
                &initial_settings.repeat_shortcut,
            );
            initial_settings.shortcut = active_shortcut.clone();
            initial_settings.repeat_shortcut = repeat_shortcut;
            app.state::<CaptureState>()
                .set_pinned_area(settings::load_pinned_area(app.handle()));
            builtin_server::prewarm(app.handle(), initial_settings.engine.kind);
            app.manage(settings::SettingsState::new(initial_settings));
            app.manage(translation::TranslationClient::new()?);
            builder.mount_events(app);
            tray::setup(app.handle(), &active_shortcut)?;

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // Without this the model servers would outlive the app and keep gigabytes of memory.
            if let tauri::RunEvent::Exit = event {
                app.state::<builtin_server::BuiltinServers>().stop_all();
            }
        });
}
