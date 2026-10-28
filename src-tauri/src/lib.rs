use std::sync::Mutex;

use specta_typescript::Typescript;
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use tauri_specta::{Builder, collect_commands};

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = Builder::new().commands(collect_commands![get_shortcut_status]);

    #[cfg(debug_assertions)]
    builder
        .export(Typescript::default(), "../src/bindings.ts")
        .unwrap_or_else(|error| {
            eprintln!("Builder export error: {error}");
        });

    tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .manage(StartupState::default())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            builder.mount_events(app);

            let shortcut = app.global_shortcut().on_shortcut(
                "Ctrl+Shift+L",
                |app: &tauri::AppHandle, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        let _ = app.emit("capture-requested", ());
                    }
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
