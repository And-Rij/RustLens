//! Global shortcuts (selection and repeating the pinned area): registration, dynamic
//! rebinding, and pause-while-recording.

use std::{str::FromStr, sync::Mutex};
use tauri_plugin_log::log;

use tauri::{AppHandle, Manager, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

pub(crate) const DEFAULT_SHORTCUT: &str = "Ctrl+Shift+L";
pub(crate) const DEFAULT_REPEAT_SHORTCUT: &str = "Ctrl+Shift+J";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutAction {
    /// Select a fragment of the screen.
    Capture,
    /// Capture the last selected area again, without selecting.
    Repeat,
}

#[derive(Debug)]
struct ShortcutInner {
    capture: String,
    repeat: String,
    /// Both shortcuts are held by the app.
    registered: bool,
    startup_error: Option<String>,
}

impl Default for ShortcutInner {
    fn default() -> Self {
        Self {
            capture: DEFAULT_SHORTCUT.to_string(),
            repeat: DEFAULT_REPEAT_SHORTCUT.to_string(),
            registered: false,
            startup_error: None,
        }
    }
}

#[derive(Default)]
pub struct ShortcutManagerState(Mutex<ShortcutInner>);

impl ShortcutManagerState {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, ShortcutInner>, String> {
        self.0
            .lock()
            .map_err(|_| "Стан гарячої клавіші недоступний.".to_string())
    }
}

fn is_function_key(code: Code) -> bool {
    matches!(
        code,
        Code::F1
            | Code::F2
            | Code::F3
            | Code::F4
            | Code::F5
            | Code::F6
            | Code::F7
            | Code::F8
            | Code::F9
            | Code::F10
            | Code::F11
            | Code::F12
    )
}

pub(crate) fn format_shortcut(shortcut: Shortcut) -> String {
    let mut parts = Vec::with_capacity(5);
    if shortcut.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".to_string());
    }
    if shortcut.mods.contains(Modifiers::ALT) {
        parts.push("Alt".to_string());
    }
    if shortcut.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".to_string());
    }
    if shortcut.mods.contains(Modifiers::SUPER) {
        parts.push("Super".to_string());
    }

    let raw_key = format!("{:?}", shortcut.key);
    let key_label = raw_key
        .strip_prefix("Key")
        .or_else(|| raw_key.strip_prefix("Digit"))
        .unwrap_or(&raw_key)
        .to_string();
    parts.push(key_label);
    parts.join("+")
}

pub(crate) fn parse_allowed(input: &str) -> Result<(Shortcut, String), String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Вкажіть гарячу клавішу.".into());
    }

    let shortcut =
        Shortcut::from_str(trimmed).map_err(|_| "Непідтримувана комбінація клавіш.".to_string())?;

    if shortcut.mods.is_empty() && !is_function_key(shortcut.key) {
        return Err("Додайте Ctrl, Alt або Shift, або виберіть клавішу F1–F12.".into());
    }

    Ok((shortcut, format_shortcut(shortcut)))
}

/// Canonical names of both shortcuts; one key cannot start two actions.
pub(crate) fn parse_pair(capture: &str, repeat: &str) -> Result<(String, String), String> {
    let (capture_shortcut, capture) = parse_allowed(capture)?;
    let (repeat_shortcut, repeat) = parse_allowed(repeat)?;
    if capture_shortcut.id() == repeat_shortcut.id() {
        return Err("Клавіші виділення й повтору області мають відрізнятися.".into());
    }
    Ok((capture, repeat))
}

/// Registers each shortcut on its own, so a busy one does not take the other down with it.
/// Returns a message per shortcut that could not be registered.
fn register_each(app: &AppHandle, names: [&str; 2]) -> Vec<String> {
    names
        .into_iter()
        .filter_map(|name| {
            let (shortcut, name) = parse_allowed(name).ok()?;
            let error = app.global_shortcut().register(shortcut).err()?;
            log::error!("Failed to register shortcut {name}: {error}");
            Some(format!(
                "Не вдалося призначити {name}: комбінація зайнята іншою програмою або системою."
            ))
        })
        .collect()
}

fn joined(errors: Vec<String>) -> Option<String> {
    (!errors.is_empty()).then(|| errors.join(" "))
}

pub(crate) fn register_initial(app: &AppHandle, capture: &str, repeat: &str) -> (String, String) {
    let capture =
        parse_allowed(capture).map_or_else(|_| DEFAULT_SHORTCUT.to_string(), |(_, name)| name);
    let repeat = parse_pair(&capture, repeat)
        .map(|(_, repeat)| repeat)
        // An unusable or clashing saved key (e.g. the selection key moved to Ctrl+Shift+J before
        // repeating existed) falls back to a default the selection key does not use.
        .or_else(|_| parse_pair(&capture, DEFAULT_REPEAT_SHORTCUT).map(|(_, repeat)| repeat))
        .unwrap_or_else(|_| DEFAULT_SHORTCUT.to_string());

    let startup_error = joined(register_each(app, [&capture, &repeat]));

    let state = app.state::<ShortcutManagerState>();
    if let Ok(mut inner) = state.lock() {
        inner.capture = capture.clone();
        inner.repeat = repeat.clone();
        inner.registered = startup_error.is_none();
        inner.startup_error = startup_error;
    }

    (capture, repeat)
}

pub(crate) fn is_registered(app: &AppHandle) -> bool {
    app.state::<ShortcutManagerState>()
        .lock()
        .is_ok_and(|inner| inner.registered)
}

pub(crate) fn action(app: &AppHandle, pressed: &Shortcut) -> ShortcutAction {
    let repeat = app
        .state::<ShortcutManagerState>()
        .lock()
        .ok()
        .and_then(|inner| parse_allowed(&inner.repeat).ok());
    match repeat {
        Some((repeat, _)) if repeat.id() == pressed.id() => ShortcutAction::Repeat,
        _ => ShortcutAction::Capture,
    }
}

/// Applies both shortcuts or neither: on any refusal the previous pair comes back, also when
/// recording paused them and the new pair is invalid.
pub(crate) fn rebind(
    app: &AppHandle,
    capture: &str,
    repeat: &str,
) -> Result<(String, String), String> {
    let state = app.state::<ShortcutManagerState>();
    let (previous_capture, previous_repeat) = {
        let inner = state.lock()?;
        (inner.capture.clone(), inner.repeat.clone())
    };

    let _ = app.global_shortcut().unregister_all();
    let error = match parse_pair(capture, repeat) {
        Ok((capture, repeat)) => {
            let errors = register_each(app, [&capture, &repeat]);
            if errors.is_empty() {
                let mut inner = state.lock()?;
                inner.capture = capture.clone();
                inner.repeat = repeat.clone();
                inner.registered = true;
                inner.startup_error = None;
                drop(inner);

                crate::tray::set_capture_shortcut(app, &capture);
                return Ok((capture, repeat));
            }
            let _ = app.global_shortcut().unregister_all();
            errors.join(" ")
        }
        Err(error) => error,
    };

    let restore_errors = register_each(app, [&previous_capture, &previous_repeat]);
    if let Ok(mut inner) = state.lock() {
        inner.registered = restore_errors.is_empty();
        inner.startup_error = joined(restore_errors);
    }
    Err(error)
}

#[tauri::command]
#[specta::specta]
pub fn get_shortcut_status(
    state: State<'_, ShortcutManagerState>,
) -> Result<Option<String>, String> {
    Ok(state.lock()?.startup_error.clone())
}

#[tauri::command]
#[specta::specta]
pub fn set_shortcut_paused(
    app: AppHandle,
    state: State<'_, ShortcutManagerState>,
    paused: bool,
) -> Result<(), String> {
    if paused {
        state.lock()?.registered = false;
        let _ = app.global_shortcut().unregister_all();
        return Ok(());
    }

    let (capture, repeat) = {
        let inner = state.lock()?;
        if inner.registered {
            return Ok(());
        }
        (inner.capture.clone(), inner.repeat.clone())
    };

    // One may already be back after a partial failure; registering it twice would fail.
    let _ = app.global_shortcut().unregister_all();
    let error = joined(register_each(&app, [&capture, &repeat]));
    let mut inner = state.lock()?;
    inner.registered = error.is_none();
    inner.startup_error = error.clone();
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_allowed_accepts_modified_keys_and_standalone_function_keys() {
        for (input, expected) in [
            ("Ctrl+Shift+L", "Ctrl+Shift+L"),
            ("alt+KeyQ", "Alt+Q"),
            ("F9", "F9"),
            ("Ctrl+Digit1", "Ctrl+1"),
        ] {
            let (parsed, formatted) = parse_allowed(input).expect(input);
            assert_eq!(formatted, expected);
            let round_trip = Shortcut::from_str(&formatted).expect("formatted shortcut must parse");
            assert_eq!(round_trip.mods, parsed.mods);
            assert_eq!(round_trip.key, parsed.key);
        }
    }

    #[test]
    fn parse_pair_needs_two_different_keys() {
        assert_eq!(
            parse_pair("ctrl+shift+KeyL", "Ctrl+Shift+K"),
            Ok(("Ctrl+Shift+L".into(), "Ctrl+Shift+K".into()))
        );
        assert!(parse_pair("Ctrl+Shift+K", "shift+ctrl+KeyK").is_err());
        assert!(parse_pair("F9", "").is_err());
    }

    #[test]
    fn parse_allowed_rejects_empty_bare_keys_and_invalid_strings() {
        for invalid in ["", "   ", "L", "Space", "Escape", "NotAKey"] {
            assert!(
                parse_allowed(invalid).is_err(),
                "expected error for {invalid:?}"
            );
        }
    }
}
