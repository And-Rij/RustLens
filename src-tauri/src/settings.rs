//! Persistent user settings (`settings.json`) and window theme synchronization.

use std::sync::Mutex;
use tauri_plugin_log::log;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, State, Theme, WebviewWindow, async_runtime::spawn_blocking,
};
use tauri_plugin_store::StoreExt;

use crate::{
    builtin_model::BuiltinModel,
    builtin_server::{self, BuiltinServers, Device},
    capture,
    geometry::Rect,
    overlay, result_window, shortcut,
    translation::{TranslationEngine, TranslationLanguages},
};

const STORE_FILE: &str = "settings.json";
const SETTINGS_KEY: &str = "settings";
// Kept apart from `AppSettings`: the webview saves whole settings objects and would overwrite
// a newer area with its stale copy.
const PINNED_AREA_KEY: &str = "pinnedArea";
pub(crate) const SETTINGS_UPDATED_EVENT: &str = "settings-updated";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub(crate) fn into_tauri_theme(self) -> Option<Theme> {
        match self {
            Self::System => None,
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
// No `#[serde(default)]`: it would make every field optional in the generated TS type.
// Partial files from older versions are filled in by `parse_settings`.
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub model: String,
    pub languages: TranslationLanguages,
    pub theme: ThemeMode,
    pub shortcut: String,
    /// Captures the last selected area again, without selecting.
    pub repeat_shortcut: String,
    pub engine: TranslationEngine,
    /// The welcome screen was finished; until then the main window shows it instead of the app.
    pub onboarded: bool,
    /// Engine for word explanations; separate because TranslateGemma can only translate.
    pub explainer: TranslationEngine,
    /// Ignored by the built-in engine, which serves one model.
    pub explainer_model: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            model: String::new(),
            languages: TranslationLanguages::default(),
            theme: ThemeMode::System,
            shortcut: shortcut::DEFAULT_SHORTCUT.to_string(),
            repeat_shortcut: shortcut::DEFAULT_REPEAT_SHORTCUT.to_string(),
            engine: TranslationEngine::default(),
            onboarded: false,
            explainer: TranslationEngine::default(),
            explainer_model: String::new(),
        }
    }
}

pub struct SettingsState {
    settings: Mutex<AppSettings>,
    // Async lock held for a whole update: read → rebind → save → replace → emit must not interleave.
    update: tauri::async_runtime::Mutex<()>,
}

impl SettingsState {
    pub(crate) fn new(initial: AppSettings) -> Self {
        Self {
            settings: Mutex::new(initial),
            update: tauri::async_runtime::Mutex::new(()),
        }
    }

    fn current(&self) -> Result<AppSettings, String> {
        self.settings
            .lock()
            .map(|settings| settings.clone())
            .map_err(|_| "Стан налаштувань недоступний.".to_string())
    }

    fn replace(&self, next: AppSettings) -> Result<(), String> {
        *self
            .settings
            .lock()
            .map_err(|_| "Стан налаштувань недоступний.".to_string())? = next;
        Ok(())
    }
}

fn normalize(mut settings: AppSettings) -> AppSettings {
    settings.model = settings.model.trim().to_string();
    settings.explainer_model = settings.explainer_model.trim().to_string();
    settings.shortcut = settings.shortcut.trim().to_string();
    settings.repeat_shortcut = settings.repeat_shortcut.trim().to_string();
    for engine in [&mut settings.engine, &mut settings.explainer] {
        engine.custom_url = engine.custom_url.trim().to_string();
        engine.extra_params = engine.extra_params.trim().to_string();
    }
    if settings.shortcut.is_empty() {
        settings.shortcut = shortcut::DEFAULT_SHORTCUT.to_string();
    }
    if settings.repeat_shortcut.is_empty() {
        settings.repeat_shortcut = shortcut::DEFAULT_REPEAT_SHORTCUT.to_string();
    }
    settings
}

/// Recursive, so a nested object saved by an older version (e.g. `engine` before `extraParams`)
/// keeps its fields and gets defaults for the new ones instead of failing the whole parse.
fn merge(
    defaults: &mut serde_json::Map<String, serde_json::Value>,
    saved: serde_json::Map<String, serde_json::Value>,
) {
    for (key, value) in saved {
        match (defaults.get_mut(&key), value) {
            (Some(serde_json::Value::Object(default)), serde_json::Value::Object(saved)) => {
                merge(default, saved);
            }
            (_, value) => {
                defaults.insert(key, value);
            }
        }
    }
}

fn parse_settings(value: Option<serde_json::Value>) -> AppSettings {
    let Some(serde_json::Value::Object(mut saved)) = value else {
        if value.is_some() {
            log::warn!("Saved settings are not an object, falling back to defaults");
        }
        return AppSettings::default();
    };
    let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(AppSettings::default())
    else {
        return AppSettings::default();
    };
    // Files written before the welcome screen existed belong to people who already set the app up.
    saved.entry("onboarded").or_insert(true.into());
    // Files from before the engine choice (0.1.0) were set up for Llama App, the only engine then.
    saved
        .entry("engine")
        .or_insert(serde_json::json!({ "kind": "llamaApp" }));
    merge(&mut merged, saved);

    match serde_json::from_value::<AppSettings>(serde_json::Value::Object(merged)) {
        Ok(parsed) => normalize(parsed),
        Err(error) => {
            log::warn!("Failed to parse saved settings, falling back to defaults: {error}");
            AppSettings::default()
        }
    }
}

pub(crate) fn load_or_default(app: &AppHandle) -> AppSettings {
    let store = match app.store(STORE_FILE) {
        Ok(store) => store,
        Err(error) => {
            log::error!("Failed to open settings store: {error}");
            return AppSettings::default();
        }
    };

    parse_settings(store.get(SETTINGS_KEY))
}

pub(crate) fn load_pinned_area(app: &AppHandle) -> Option<Rect> {
    let store = app
        .store(STORE_FILE)
        .inspect_err(|error| log::error!("Failed to open settings store: {error}"))
        .ok()?;
    serde_json::from_value(store.get(PINNED_AREA_KEY)?)
        .inspect_err(|error| log::warn!("Ignoring an unreadable pinned area: {error}"))
        .ok()
}

pub(crate) fn save_pinned_area(app: &AppHandle, area: Rect) -> Result<(), String> {
    let store = app.store(STORE_FILE).map_err(|error| error.to_string())?;
    store.set(
        PINNED_AREA_KEY,
        serde_json::to_value(area).map_err(|error| error.to_string())?,
    );
    store.save().map_err(|error| error.to_string())
}

pub(crate) fn apply_window_theme(window: &WebviewWindow, theme: ThemeMode) {
    let _ = window.set_theme(theme.into_tauri_theme());
}

pub(crate) fn apply_theme(app: &AppHandle, theme: ThemeMode) {
    for window in app.webview_windows().values() {
        if window.label() == overlay::LABEL {
            continue;
        }
        apply_window_theme(window, theme);
    }
}

pub(crate) fn current_theme(app: &AppHandle) -> ThemeMode {
    app.state::<SettingsState>()
        .current()
        .map(|settings| settings.theme)
        .unwrap_or_default()
}

#[tauri::command]
#[specta::specta]
pub fn get_settings(state: State<'_, SettingsState>) -> Result<AppSettings, String> {
    state.current()
}

#[tauri::command]
#[specta::specta]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, SettingsState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let _update = state.update.lock().await;
    let mut normalized = normalize(settings);
    normalized.engine.extra_params()?;
    normalized.explainer.extra_params()?;
    let previous = state.current()?;
    let shortcuts_changed = normalized.shortcut != previous.shortcut
        || normalized.repeat_shortcut != previous.repeat_shortcut;
    if shortcuts_changed {
        (normalized.shortcut, normalized.repeat_shortcut) =
            shortcut::rebind(&app, &normalized.shortcut, &normalized.repeat_shortcut)?;
    } else if !shortcut::is_registered(&app) {
        // Brings keys back after recording or a startup conflict. A key another app holds must
        // not block saving languages or the theme; its error stays in the shortcut status.
        let _ = shortcut::rebind(&app, &normalized.shortcut, &normalized.repeat_shortcut);
    }
    let value = serde_json::to_value(&normalized).map_err(|error| {
        log::error!("Failed to serialize settings: {error}");
        "Не вдалося зберегти налаштування.".to_string()
    })?;

    let app_for_store = app.clone();
    let saved = spawn_blocking(move || -> Result<(), String> {
        let store = app_for_store.store(STORE_FILE).map_err(|error| {
            log::error!("Failed to open settings store: {error}");
            "Не вдалося зберегти налаштування.".to_string()
        })?;
        store.set(SETTINGS_KEY, value);
        store.save().map_err(|error| {
            log::error!("Failed to save settings store: {error}");
            "Не вдалося зберегти налаштування.".to_string()
        })
    })
    .await
    .map_err(|error| {
        log::error!("Failed to join settings store task: {error}");
        "Не вдалося зберегти налаштування.".to_string()
    })
    .and_then(|result| result);
    if let Err(error) = saved {
        // The OS already has the new shortcut; keep it in step with the file that still has the old one.
        if shortcuts_changed {
            let _ = shortcut::rebind(&app, &previous.shortcut, &previous.repeat_shortcut);
        }
        return Err(error);
    }

    state.replace(normalized.clone())?;
    apply_theme(&app, normalized.theme);
    // Free a built-in model's memory as soon as another engine or device is chosen; a GPU start
    // still in progress would also make the CPU start wait behind it.
    let servers = app.state::<BuiltinServers>();
    for (model, previous, next) in [
        (
            BuiltinModel::Translation,
            previous.engine.kind,
            normalized.engine.kind,
        ),
        (
            BuiltinModel::Explanation,
            previous.explainer.kind,
            normalized.explainer.kind,
        ),
    ] {
        let device = Device::of(next);
        if device.is_none() || device != Device::of(previous) {
            servers.get(model).stop();
        }
    }
    // Only translation is warmed up: explanations are occasional, so their server starts on use.
    builtin_server::prewarm(&app, normalized.engine.kind);

    let _ = app.emit_to(capture::MAIN_LABEL, SETTINGS_UPDATED_EVENT, &normalized);
    let _ = app.emit_to(result_window::LABEL, SETTINGS_UPDATED_EVENT, &normalized);

    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translation::LanguageCode;
    use serde_json::json;

    #[test]
    fn parse_settings_returns_defaults_on_missing_or_corrupt_value() {
        assert_eq!(parse_settings(None), AppSettings::default());
        assert_eq!(
            parse_settings(Some(json!("not-an-object"))),
            AppSettings::default()
        );
        assert_eq!(
            parse_settings(Some(json!({ "theme": "neon" }))),
            AppSettings::default()
        );
    }

    #[test]
    fn parse_settings_fills_missing_fields_with_defaults() {
        let parsed = parse_settings(Some(json!({ "theme": "dark" })));
        assert_eq!(parsed.model, "");
        assert_eq!(parsed.languages, TranslationLanguages::default());
        assert_eq!(parsed.theme, ThemeMode::Dark);
        assert_eq!(parsed.shortcut, shortcut::DEFAULT_SHORTCUT);
        assert_eq!(parsed.repeat_shortcut, shortcut::DEFAULT_REPEAT_SHORTCUT);
        assert_eq!(parsed.engine.kind, crate::translation::EngineKind::LlamaApp);
        assert!(parsed.onboarded);
    }

    #[test]
    fn only_a_fresh_install_starts_with_the_welcome_screen() {
        assert!(!parse_settings(None).onboarded);
        assert_eq!(
            parse_settings(None).engine.kind,
            crate::translation::EngineKind::BuiltinGpu
        );
        assert!(!parse_settings(Some(json!({ "onboarded": false }))).onboarded);
        assert!(parse_settings(Some(json!({ "model": "x" }))).onboarded);
    }

    #[test]
    fn parse_settings_keeps_settings_saved_before_a_new_engine_field() {
        let parsed = parse_settings(Some(json!({
            "model": "translategemma",
            "languages": { "source": "pl", "target": "de" },
            "theme": "dark",
            "shortcut": "F9",
            "engine": { "kind": "custom", "customUrl": "http://127.0.0.1:8080/v1" },
        })));
        assert_eq!(parsed.model, "translategemma");
        assert_eq!(parsed.languages.source, LanguageCode::Pl);
        assert_eq!(parsed.theme, ThemeMode::Dark);
        assert_eq!(parsed.shortcut, "F9");
        assert_eq!(parsed.engine.kind, crate::translation::EngineKind::Custom);
        assert_eq!(parsed.engine.custom_url, "http://127.0.0.1:8080/v1");
        assert_eq!(parsed.engine.extra_params, "");
        // Saved before explanations existed: they get their own default engine.
        assert_eq!(
            parsed.explainer.kind,
            crate::translation::EngineKind::BuiltinGpu
        );
        assert_eq!(parsed.explainer_model, "");
    }

    #[test]
    fn normalize_trims_model_and_preserves_languages_and_theme() {
        let normalized = normalize(AppSettings {
            model: "  translategemma-4b  ".into(),
            languages: TranslationLanguages {
                source: LanguageCode::Pl,
                target: LanguageCode::De,
            },
            theme: ThemeMode::Light,
            shortcut: "  ".into(),
            repeat_shortcut: " F8 ".into(),
            engine: TranslationEngine::default(),
            onboarded: true,
            explainer: TranslationEngine {
                custom_url: " http://127.0.0.1:8080/v1 ".into(),
                ..TranslationEngine::default()
            },
            explainer_model: " gemma ".into(),
        });

        assert_eq!(normalized.model, "translategemma-4b");
        assert_eq!(normalized.explainer_model, "gemma");
        assert_eq!(normalized.explainer.custom_url, "http://127.0.0.1:8080/v1");
        assert_eq!(normalized.languages.source, LanguageCode::Pl);
        assert_eq!(normalized.languages.target, LanguageCode::De);
        assert_eq!(normalized.theme, ThemeMode::Light);
        assert_eq!(normalized.shortcut, shortcut::DEFAULT_SHORTCUT);
        assert_eq!(normalized.repeat_shortcut, "F8");
    }

    #[test]
    fn theme_mode_maps_to_tauri_theme() {
        assert_eq!(ThemeMode::System.into_tauri_theme(), None);
        assert_eq!(ThemeMode::Light.into_tauri_theme(), Some(Theme::Light));
        assert_eq!(ThemeMode::Dark.into_tauri_theme(), Some(Theme::Dark));
    }
}
