//! System tray menu, window restoration, and explicit app exit lifecycle.

use tauri::{
    AppHandle, Emitter, Manager,
    menu::{MenuBuilder, MenuItem, MenuItemBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

use crate::{capture, shortcut::ShortcutAction};

const TRAY_ID: &str = "rustlens-tray";
const MENU_SHOW_ID: &str = "show";
const MENU_CAPTURE_ID: &str = "capture";
const MENU_QUIT_ID: &str = "quit";

struct TrayCaptureItem(MenuItem<tauri::Wry>);

fn capture_menu_label(shortcut: &str) -> String {
    format!("Захопити фрагмент ({shortcut})")
}

pub(crate) fn show_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window(capture::MAIN_LABEL) {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
}

pub(crate) fn trigger_capture(app: &AppHandle, action: ShortcutAction) {
    // Runs off the shortcut/menu callback thread and surfaces failures if main was hidden.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = match action {
            ShortcutAction::Capture => capture::begin_capture(&app).await,
            ShortcutAction::Repeat => capture::repeat_capture(&app).await,
        };
        if let Err(error) = result {
            show_main(&app);
            let _ = app.emit_to(capture::MAIN_LABEL, "capture-error", error);
        }
    });
}

pub(crate) fn quit(app: &AppHandle) {
    let _ = app.remove_tray_by_id(TRAY_ID);

    let mut destroyed_any = false;
    // Destroy every webview window so WebView2 tears down before the event loop exits.
    for window in app.webview_windows().values() {
        if window.destroy().is_ok() {
            destroyed_any = true;
        }
    }

    if !destroyed_any {
        app.exit(0);
    }
}

pub(crate) fn set_capture_shortcut(app: &AppHandle, shortcut: &str) {
    if let Some(item) = app.try_state::<TrayCaptureItem>() {
        let _ = item.0.set_text(capture_menu_label(shortcut));
    }
}

pub(crate) fn setup(app: &AppHandle, shortcut: &str) -> tauri::Result<()> {
    let show = MenuItemBuilder::with_id(MENU_SHOW_ID, "Відкрити RustLens").build(app)?;
    let capture =
        MenuItemBuilder::with_id(MENU_CAPTURE_ID, capture_menu_label(shortcut)).build(app)?;
    let quit_item = MenuItemBuilder::with_id(MENU_QUIT_ID, "Вийти").build(app)?;

    app.manage(TrayCaptureItem(capture.clone()));

    let menu = MenuBuilder::new(app)
        .items(&[&show, &capture])
        .separator()
        .item(&quit_item)
        .build()?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("RustLens")
        .menu(&menu)
        // Left-click should restore the main window directly rather than popping the menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW_ID => show_main(app),
            MENU_CAPTURE_ID => trigger_capture(app, ShortcutAction::Capture),
            MENU_QUIT_ID => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}
