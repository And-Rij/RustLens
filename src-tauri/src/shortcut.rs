//! Global capture shortcut registration, dynamic rebinding, and pause-while-recording.

use std::{str::FromStr, sync::Mutex};

use tauri::{AppHandle, Manager, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

pub(crate) const DEFAULT_SHORTCUT: &str = "Ctrl+Shift+L";

#[derive(Debug)]
struct ShortcutInner {
    active: String,
    registered: bool,
    paused: bool,
    startup_error: Option<String>,
}

impl Default for ShortcutInner {
    fn default() -> Self {
        Self {
            active: DEFAULT_SHORTCUT.to_string(),
            registered: false,
            paused: false,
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

pub(crate) fn register_initial(app: &AppHandle, configured: &str) -> String {
    let (shortcut, canonical) = parse_allowed(configured).unwrap_or_else(|_| {
        parse_allowed(DEFAULT_SHORTCUT).expect("default shortcut must be valid")
    });

    let startup_error = match app.global_shortcut().register(shortcut) {
        Ok(()) => None,
        Err(error) => {
            eprintln!("Failed to register initial shortcut {canonical}: {error}");
            Some(format!("Не вдалося зареєструвати {canonical}: {error}"))
        }
    };

    let state = app.state::<ShortcutManagerState>();
    if let Ok(mut inner) = state.lock() {
        inner.active = canonical.clone();
        inner.registered = startup_error.is_none();
        inner.paused = false;
        inner.startup_error = startup_error;
    }

    canonical
}

pub(crate) fn is_registered(app: &AppHandle) -> bool {
    app.state::<ShortcutManagerState>()
        .lock()
        .is_ok_and(|inner| inner.registered)
}

pub(crate) fn rebind(app: &AppHandle, next: &str) -> Result<String, String> {
    let (new_shortcut, canonical) = parse_allowed(next)?;
    let state = app.state::<ShortcutManagerState>();
    let prev_active = state.lock()?.active.clone();

    let _ = app.global_shortcut().unregister_all();

    match app.global_shortcut().register(new_shortcut) {
        Ok(()) => {
            let mut inner = state.lock()?;
            inner.active = canonical.clone();
            inner.registered = true;
            inner.paused = false;
            inner.startup_error = None;
            drop(inner);

            crate::tray::set_capture_shortcut(app, &canonical);
            Ok(canonical)
        }
        Err(error) => {
            eprintln!("Failed to register shortcut {canonical}: {error}");
            let restored = parse_allowed(&prev_active)
                .ok()
                .is_some_and(|(prev, _)| app.global_shortcut().register(prev).is_ok());

            if let Ok(mut inner) = state.lock() {
                inner.registered = restored;
                inner.paused = false;
                inner.startup_error = if restored {
                    None
                } else {
                    Some(format!(
                        "Не вдалося повернути {prev_active} після конфлікту."
                    ))
                };
            }

            Err(format!(
                "Не вдалося призначити {canonical}: комбінація зайнята іншою програмою або системою."
            ))
        }
    }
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
        let mut inner = state.lock()?;
        inner.paused = true;
        inner.registered = false;
        drop(inner);
        let _ = app.global_shortcut().unregister_all();
        return Ok(());
    }

    let (active, should_register) = {
        let mut inner = state.lock()?;
        inner.paused = false;
        (inner.active.clone(), !inner.registered)
    };

    if !should_register {
        return Ok(());
    }

    let (shortcut, _) = parse_allowed(&active)?;
    let result = app.global_shortcut().register(shortcut);

    let mut inner = state.lock()?;
    match result {
        Ok(()) => {
            inner.registered = true;
            inner.startup_error = None;
            Ok(())
        }
        Err(error) => {
            inner.registered = false;
            let message = format!("Не вдалося відновити {active}: {error}");
            inner.startup_error = Some(message.clone());
            Err(message)
        }
    }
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
    fn parse_allowed_rejects_empty_bare_keys_and_invalid_strings() {
        for invalid in ["", "   ", "L", "Space", "Escape", "NotAKey"] {
            assert!(
                parse_allowed(invalid).is_err(),
                "expected error for {invalid:?}"
            );
        }
    }
}
