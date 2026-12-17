use std::time::Duration;
use tauri_plugin_log::log;

use reqwest::{Client, RequestBuilder, StatusCode, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, async_runtime::spawn_blocking};

use crate::{
    builtin_model::BuiltinModel,
    builtin_server::{BuiltinServers, Device},
    capture::MAIN_LABEL,
    history, result_window,
};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EngineKind {
    LlamaApp,
    Ollama,
    LmStudio,
    Custom,
    OpenAi,
    Gemini,
    OpenRouter,
    DeepSeek,
    /// Default for a fresh install: it needs no other program, so the welcome screen starts
    /// on its download card instead of a connection error.
    #[default]
    BuiltinGpu,
    BuiltinCpu,
}

impl EngineKind {
    /// Keyring account of a cloud provider; `None` for local servers, which take no key.
    pub(crate) fn key_account(self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("openai"),
            Self::Gemini => Some("gemini"),
            Self::OpenRouter => Some("openrouter"),
            Self::DeepSeek => Some("deepseek"),
            Self::LlamaApp
            | Self::Ollama
            | Self::LmStudio
            | Self::Custom
            | Self::BuiltinGpu
            | Self::BuiltinCpu => None,
        }
    }
}

/// An OpenAI-compatible server. `custom_url` is kept while a preset is selected,
/// so switching back to the custom server does not lose the address.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranslationEngine {
    pub kind: EngineKind,
    pub custom_url: String,
    /// JSON object merged into every chat request, e.g. `{"reasoning_effort": "none"}`.
    pub extra_params: String,
}

const CUSTOM_URL_HINT: &str =
    "Вкажіть адресу OpenAI-сумісного сервера, наприклад http://127.0.0.1:8080/v1.";

impl TranslationEngine {
    fn name(&self) -> &'static str {
        match self.kind {
            EngineKind::LlamaApp => "Llama App",
            EngineKind::Ollama => "Ollama",
            EngineKind::LmStudio => "LM Studio",
            EngineKind::Custom => "власним сервером",
            EngineKind::OpenAi => "OpenAI",
            EngineKind::Gemini => "Gemini",
            EngineKind::OpenRouter => "OpenRouter",
            EngineKind::DeepSeek => "DeepSeek",
            EngineKind::BuiltinGpu | EngineKind::BuiltinCpu => "вбудованою моделлю",
        }
    }

    /// The built-in engine has no fixed address: the server of `builtin` is started (and warmed
    /// up) on demand.
    pub(crate) async fn base_url(
        &self,
        app: &AppHandle,
        builtin: BuiltinModel,
    ) -> Result<String, String> {
        match Device::of(self.kind) {
            Some(device) => {
                app.state::<BuiltinServers>()
                    .get(builtin)
                    .ensure(app, device)
                    .await
            }
            None => self.api_base(),
        }
    }

    pub(crate) fn extra_params(&self) -> Result<Map<String, Value>, String> {
        if self.extra_params.trim().is_empty() {
            return Ok(Map::new());
        }
        match serde_json::from_str(&self.extra_params) {
            Ok(Value::Object(params)) => Ok(params),
            _ => Err("Додаткові параметри мають бути JSON-об’єктом, наприклад {\"reasoning_effort\": \"none\"}.".into()),
        }
    }

    fn request_body(
        &self,
        model: &str,
        text: &str,
        languages: TranslationLanguages,
    ) -> Result<Value, String> {
        let prompt = languages.prompt(text)?;
        // TranslateGemma's GGUF chat template wraps every message in its own translation
        // instruction built from these codes; without them it asks for English → English.
        // Llama App renders the same template; other servers use their own or ignore the codes.
        let gemma_template = Device::of(self.kind).is_some()
            || (self.kind == EngineKind::LlamaApp
                && model.to_ascii_lowercase().contains("translategemma"));
        let content = if gemma_template {
            text
        } else {
            prompt.as_str()
        };
        let mut body = Map::new();
        body.insert("model".into(), model.into());
        body.insert(
            "messages".into(),
            json!([{ "role": "user", "content": content }]),
        );
        body.insert("stream".into(), false.into());
        // Cloud APIs reject unknown fields and some models reject these values, so cloud
        // requests stay minimal; extra params cover provider-specific needs.
        if self.kind.key_account().is_none() {
            body.insert("temperature".into(), 0.into());
            body.insert("max_tokens".into(), 1024.into());
            let mut kwargs = json!({ "enable_thinking": false });
            if gemma_template {
                kwargs["source_lang_code"] = languages.source.code().into();
                kwargs["target_lang_code"] = languages.target.code().into();
            }
            body.insert("chat_template_kwargs".into(), kwargs);
        }
        body.extend(self.extra_params()?);
        Ok(Value::Object(body))
    }

    fn api_base(&self) -> Result<String, String> {
        let preset = match self.kind {
            EngineKind::LlamaApp => "http://127.0.0.1:9931/v1",
            EngineKind::Ollama => "http://127.0.0.1:11434/v1",
            EngineKind::LmStudio => "http://127.0.0.1:1234/v1",
            EngineKind::OpenAi => "https://api.openai.com/v1",
            EngineKind::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            EngineKind::OpenRouter => "https://openrouter.ai/api/v1",
            EngineKind::DeepSeek => "https://api.deepseek.com",
            EngineKind::BuiltinGpu | EngineKind::BuiltinCpu => {
                return Err("Вбудована модель ще не запущена.".into());
            }
            EngineKind::Custom => {
                let url = reqwest::Url::parse(self.custom_url.trim())
                    .map_err(|_| CUSTOM_URL_HINT.to_string())?;
                if !matches!(url.scheme(), "http" | "https")
                    || url.host().is_none()
                    // A password in the address would land in settings.json and in error logs.
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(CUSTOM_URL_HINT.into());
                }
                return Ok(url.as_str().trim_end_matches('/').to_owned());
            }
        };
        Ok(preset.into())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
/// Source languages are those PP-OCRv6 small reads (Latin script, Japanese, Chinese);
/// Ukrainian is offered only as a target. Codes match the TranslateGemma chat template.
#[serde(rename_all = "lowercase")]
pub enum LanguageCode {
    En,
    De,
    Fr,
    Es,
    It,
    Pt,
    Nl,
    Pl,
    Cs,
    Sk,
    Sl,
    Hr,
    Hu,
    Ro,
    Sv,
    Da,
    No,
    Fi,
    Tr,
    Id,
    Ms,
    Ja,
    Zh,
    Uk,
}

impl LanguageCode {
    pub(crate) fn code(self) -> &'static str {
        self.prompt_parts().1
    }

    /// English name, as models are prompted in English.
    pub(crate) fn name(self) -> &'static str {
        self.prompt_parts().0
    }

    fn prompt_parts(self) -> (&'static str, &'static str) {
        match self {
            Self::En => ("English", "en"),
            Self::De => ("German", "de"),
            Self::Fr => ("French", "fr"),
            Self::Es => ("Spanish", "es"),
            Self::It => ("Italian", "it"),
            Self::Pt => ("Portuguese", "pt"),
            Self::Nl => ("Dutch", "nl"),
            Self::Pl => ("Polish", "pl"),
            Self::Cs => ("Czech", "cs"),
            Self::Sk => ("Slovak", "sk"),
            Self::Sl => ("Slovenian", "sl"),
            Self::Hr => ("Croatian", "hr"),
            Self::Hu => ("Hungarian", "hu"),
            Self::Ro => ("Romanian", "ro"),
            Self::Sv => ("Swedish", "sv"),
            Self::Da => ("Danish", "da"),
            Self::No => ("Norwegian", "no"),
            Self::Fi => ("Finnish", "fi"),
            Self::Tr => ("Turkish", "tr"),
            Self::Id => ("Indonesian", "id"),
            Self::Ms => ("Malay", "ms"),
            Self::Ja => ("Japanese", "ja"),
            Self::Zh => ("Chinese", "zh"),
            Self::Uk => ("Ukrainian", "uk"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct TranslationLanguages {
    pub source: LanguageCode,
    pub target: LanguageCode,
}

impl Default for TranslationLanguages {
    fn default() -> Self {
        Self {
            source: LanguageCode::En,
            target: LanguageCode::Uk,
        }
    }
}

impl TranslationLanguages {
    pub(crate) fn validate(self) -> Result<(), String> {
        if self.source == LanguageCode::Uk {
            return Err("Поточна модель OCR не підтримує українську як мову оригіналу.".into());
        }
        if self.source == self.target {
            return Err("Виберіть різні мови оригіналу й перекладу.".into());
        }
        Ok(())
    }

    fn prompt(self, text: &str) -> Result<String, String> {
        self.validate()?;
        let (source, source_code) = self.source.prompt_parts();
        let (target, target_code) = self.target.prompt_parts();
        Ok(format!(
            "You are a professional {source} ({source_code}) to {target} ({target_code}) translator. Produce only the {target} translation, without any additional explanations or commentary. Please translate the following {source} text into {target}:\n\n\n{text}"
        ))
    }
}

/// The one HTTP client for chat servers: translations and explanations.
pub(crate) struct TranslationClient(Client);

impl TranslationClient {
    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(120))
            .build()
            .map(Self)
    }
}

#[derive(Deserialize)]
struct Models {
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    status: Option<ModelStatus>,
}

#[derive(Deserialize)]
struct ModelStatus {
    value: String,
}

#[derive(Serialize, specta::Type)]
pub(crate) struct TranslationModel {
    id: String,
    loaded: bool,
}

#[derive(Deserialize)]
pub(crate) struct Completion {
    pub(crate) choices: Vec<Choice>,
}

#[derive(Deserialize)]
pub(crate) struct Choice {
    pub(crate) finish_reason: Option<String>,
    pub(crate) message: Message,
}

#[derive(Deserialize)]
pub(crate) struct Message {
    pub(crate) content: Option<String>,
}

impl Completion {
    fn into_translation(self) -> Result<String, String> {
        let choice = self
            .choices
            .into_iter()
            .next()
            .ok_or("Сервер перекладу не повернув переклад.")?;
        if choice.finish_reason.as_deref() == Some("length") {
            return Err("Модель не завершила переклад. Спробуйте коротший фрагмент.".into());
        }
        choice
            .message
            .content
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| "Сервер перекладу повернув порожній переклад.".into())
    }
}

fn request_error(engine: &TranslationEngine, error: reqwest::Error) -> String {
    let name = engine.name();
    log::error!("Request to {name} failed: {error}");
    if error.is_connect() && Device::of(engine.kind).is_some() {
        "Вбудована модель не відповідає. Перевірте її на екрані «Моделі».".into()
    } else if error.is_connect() && engine.kind.key_account().is_some() {
        format!("Не вдалося з’єднатися з {name}. Перевірте підключення до інтернету.")
    } else if error.is_connect() {
        format!("Не вдалося з’єднатися з {name}. Перевірте, чи сервер запущено.")
    } else if error.is_timeout() {
        "Сервер моделі не відповів вчасно. Зачекайте, поки модель завантажиться, і повторіть."
            .into()
    } else {
        "Сервер моделі не зміг виконати запит. Перевірте адресу й стан моделі.".into()
    }
}

fn status_error(engine: &TranslationEngine, status: StatusCode) -> String {
    // `name` of these engines is in the instrumental case, which does not fit a subject.
    let name = match engine.kind {
        EngineKind::Custom | EngineKind::BuiltinGpu | EngineKind::BuiltinCpu => "Сервер моделі",
        _ => engine.name(),
    };
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            format!("{name} не прийняв ключ API. Додайте або перевірте ключ на екрані «Моделі».")
        }
        StatusCode::TOO_MANY_REQUESTS => format!(
            "{name}: перевищено ліміт запитів або закінчилися кошти на рахунку. Спробуйте пізніше."
        ),
        StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => {
            format!("{name} відхилив запит. Перевірте модель і додаткові параметри.")
        }
        _ => "Сервер моделі не зміг виконати запит. Перевірте адресу й стан моделі.".into(),
    }
}

const API_KEY_UPDATED_EVENT: &str = "api-key-updated";
const KEYRING_SERVICE: &str = "com.andrij.rustlens";

fn key_entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, account).map_err(|error| {
        log::error!("Credential store is unavailable: {error}");
        "Системне сховище ключів недоступне.".to_string()
    })
}

fn read_api_key(account: &str) -> Result<Option<String>, String> {
    match key_entry(account)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => {
            log::error!("Could not read the API key: {error}");
            Err("Не вдалося прочитати ключ API із системного сховища.".into())
        }
    }
}

async fn api_key(kind: EngineKind) -> Result<Option<String>, String> {
    let Some(account) = kind.key_account() else {
        return Ok(None);
    };
    spawn_blocking(move || read_api_key(account))
        .await
        .map_err(|error| {
            log::error!("Credential store task failed: {error}");
            "Не вдалося прочитати ключ API із системного сховища.".to_string()
        })?
}

/// Sends with the engine's key (if any) and maps HTTP errors to user messages.
/// With `key_required`, a cloud request without a stored key is not sent at all,
/// so the user's text never leaves the computer unauthenticated.
async fn send_json<T: DeserializeOwned>(
    engine: &TranslationEngine,
    request: RequestBuilder,
    key_required: bool,
) -> Result<T, String> {
    let request = match api_key(engine.kind).await? {
        Some(key) => request.bearer_auth(key),
        None if key_required && engine.kind.key_account().is_some() => {
            return Err(format!(
                "Додайте ключ API {} на екрані «Моделі».",
                engine.name()
            ));
        }
        None => request,
    };
    let error = |error| request_error(engine, error);
    let response = request.send().await.map_err(error)?;
    let status = response.status();
    if !status.is_success() {
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            // Auth errors may quote part of the key; the status says enough.
            log::error!("{} returned {status}", engine.name());
        } else {
            // Provider error bodies explain rejected params; they do not echo the user's text.
            let body = response.text().await.unwrap_or_default();
            let detail: String = body.chars().take(300).collect();
            log::error!("{} returned {status}: {detail}", engine.name());
        }
        return Err(status_error(engine, status));
    }
    response.json::<T>().await.map_err(error)
}

fn require_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == MAIN_LABEL {
        Ok(())
    } else {
        Err("Ключі API змінюються лише в головному вікні.".into())
    }
}

fn key_account(kind: EngineKind) -> Result<&'static str, String> {
    kind.key_account()
        .ok_or_else(|| "Цей рушій не використовує ключ API.".into())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn has_api_key(window: WebviewWindow, kind: EngineKind) -> Result<bool, String> {
    require_main(&window)?;
    key_account(kind)?;
    Ok(api_key(kind).await?.is_some())
}

/// Stores the key in the OS credential store; an empty key deletes it.
/// The key never travels back to the webview.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_api_key(
    window: WebviewWindow,
    kind: EngineKind,
    key: String,
) -> Result<(), String> {
    require_main(&window)?;
    let account = key_account(kind)?;
    let saved = spawn_blocking(move || {
        let entry = key_entry(account)?;
        let key = key.trim();
        let result = if key.is_empty() {
            match entry.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                other => other,
            }
        } else {
            entry.set_password(key)
        };
        result.map_err(|error| {
            log::error!("Could not update the API key: {error}");
            "Не вдалося зберегти ключ API в системному сховищі.".to_string()
        })
    })
    .await
    .map_err(|error| {
        log::error!("Credential store task failed: {error}");
        "Не вдалося зберегти ключ API в системному сховищі.".to_string()
    })?;
    saved?;
    // Model lists fetched with the old key are stale in both windows.
    for label in [MAIN_LABEL, result_window::LABEL] {
        let _ = window.emit_to(label, API_KEY_UPDATED_EVENT, kind);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn list_translation_models(
    window: WebviewWindow,
    client: State<'_, TranslationClient>,
    engine: TranslationEngine,
) -> Result<Vec<TranslationModel>, String> {
    if !matches!(window.label(), MAIN_LABEL | result_window::LABEL) {
        return Err("Вибір моделі недоступний у цьому вікні.".into());
    }
    let request = client
        .0
        .get(format!(
            "{}/models",
            engine
                .base_url(window.app_handle(), BuiltinModel::Translation)
                .await?
        ))
        .timeout(Duration::from_secs(10));
    let response: Models = send_json(&engine, request, false).await?;
    Ok(response
        .data
        .into_iter()
        .filter(|model| {
            model
                .status
                .as_ref()
                .is_none_or(|status| status.value != "downloading")
        })
        .map(|model| TranslationModel {
            id: model.id,
            // Servers without a status (Ollama, LM Studio) load models on demand.
            loaded: model.status.is_none_or(|status| status.value == "loaded"),
        })
        .collect())
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationResult {
    pub(crate) text: String,
    pub(crate) history_id: Option<u32>,
    pub(crate) history_error: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn translate_text(
    window: WebviewWindow,
    client: State<'_, TranslationClient>,
    engine: TranslationEngine,
    model: String,
    text: String,
    languages: TranslationLanguages,
) -> Result<TranslationResult, String> {
    if !matches!(window.label(), MAIN_LABEL | result_window::LABEL) {
        return Err("Переклад недоступний у цьому вікні.".into());
    }
    let source = text.trim().to_owned();
    let base = engine
        .base_url(window.app_handle(), BuiltinModel::Translation)
        .await?;
    let translated = client
        .translate(&engine, &base, &model, &source, languages)
        .await?;
    let (history_id, history_error) = match history::record_translation(
        window.app_handle().clone(),
        source,
        translated.clone(),
        languages.source.code(),
        languages.target.code(),
    )
    .await
    {
        Ok(entry) => {
            let _ = window
                .app_handle()
                .emit_to(MAIN_LABEL, "history-updated", ());
            (Some(entry.id), None)
        }
        Err(error) => (None, Some(error)),
    };

    Ok(TranslationResult {
        text: translated,
        history_id,
        history_error,
    })
}

impl TranslationClient {
    /// A cloud request without a stored key is not sent (see `send_json`).
    pub(crate) async fn chat(
        &self,
        engine: &TranslationEngine,
        base: &str,
        body: &Value,
    ) -> Result<Completion, String> {
        let request = self.0.post(format!("{base}/chat/completions")).json(body);
        send_json(engine, request, true).await
    }

    async fn translate(
        &self,
        engine: &TranslationEngine,
        base: &str,
        model: &str,
        text: &str,
        languages: TranslationLanguages,
    ) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() || model.trim().is_empty() {
            return Err("Виберіть модель і введіть текст для перекладу.".into());
        }
        let body = engine.request_body(model, text, languages)?;
        self.chat(engine, base, &body).await?.into_translation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_match_what_settings_store_and_templates_expect() {
        let codes = [
            "en", "de", "fr", "es", "it", "pt", "nl", "pl", "cs", "sk", "sl", "hr", "hu", "ro",
            "sv", "da", "no", "fi", "tr", "id", "ms", "ja", "zh", "uk",
        ];
        let languages: Vec<LanguageCode> = serde_json::from_value(json!(codes)).unwrap();
        for (language, code) in languages.into_iter().zip(codes) {
            assert_eq!(language.code(), code);
            assert!(!language.name().is_empty());
        }
    }

    #[test]
    fn incomplete_translation_is_an_error() {
        let response: Completion = serde_json::from_value(json!({
            "choices": [{"finish_reason": "length", "message": {"content": "Неповний результат"}}]
        }))
        .unwrap();
        assert!(response.into_translation().is_err());
    }

    #[test]
    fn prompt_uses_selected_languages_and_keeps_the_text_after_the_instruction() {
        let languages = TranslationLanguages {
            source: LanguageCode::Pl,
            target: LanguageCode::De,
        };
        let prompt = languages.prompt("Dzień dobry.").unwrap();
        assert!(
            prompt.starts_with("You are a professional Polish (pl) to German (de) translator.")
        );
        assert!(prompt.contains("Please translate the following Polish text into German:"));
        assert!(prompt.ends_with("\n\n\nDzień dobry."));
    }

    #[test]
    fn request_body_keeps_cloud_requests_minimal_and_merges_extra_params() {
        let engine = |kind, extra: &str| TranslationEngine {
            kind,
            extra_params: extra.into(),
            ..TranslationEngine::default()
        };
        let languages = TranslationLanguages::default();
        let local = engine(EngineKind::Ollama, "")
            .request_body("m", "p", languages)
            .unwrap();
        assert_eq!(local["max_tokens"], 1024);
        assert!(local.get("chat_template_kwargs").is_some());
        assert!(
            local["messages"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with("You are a professional")
        );

        let builtin = engine(EngineKind::BuiltinGpu, "")
            .request_body("m", "Press E.", languages)
            .unwrap();
        assert_eq!(builtin["messages"][0]["content"], "Press E.");
        assert_eq!(builtin["chat_template_kwargs"]["source_lang_code"], "en");
        assert_eq!(builtin["chat_template_kwargs"]["target_lang_code"], "uk");

        let llama_app = engine(EngineKind::LlamaApp, "")
            .request_body(
                "Menterium/TranslateGemma-4b-it-GGUF:Q4_K_M",
                "Press E.",
                languages,
            )
            .unwrap();
        assert_eq!(llama_app["messages"][0]["content"], "Press E.");
        assert_eq!(llama_app["chat_template_kwargs"]["source_lang_code"], "en");
        let other_model = engine(EngineKind::LlamaApp, "")
            .request_body("gemma-3-4b", "Press E.", languages)
            .unwrap();
        assert_ne!(other_model["messages"][0]["content"], "Press E.");

        let cloud = engine(
            EngineKind::OpenAi,
            r#"{"reasoning_effort": "none", "stream": true}"#,
        )
        .request_body("gpt", "p", languages)
        .unwrap();
        assert!(cloud.get("max_tokens").is_none());
        assert!(cloud.get("chat_template_kwargs").is_none());
        assert_eq!(cloud["reasoning_effort"], "none");
        assert_eq!(cloud["stream"], true);

        for bad in ["[1]", "{", "\"text\""] {
            assert!(
                engine(EngineKind::OpenAi, bad).extra_params().is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn engines_resolve_presets_and_validate_custom_urls() {
        let engine = |kind, url: &str| TranslationEngine {
            kind,
            custom_url: url.into(),
            ..TranslationEngine::default()
        };
        assert_eq!(
            engine(EngineKind::Ollama, "ignored").api_base().unwrap(),
            "http://127.0.0.1:11434/v1"
        );
        assert_eq!(
            engine(EngineKind::Custom, " http://192.168.1.5:8080/v1/ ")
                .api_base()
                .unwrap(),
            "http://192.168.1.5:8080/v1"
        );
        for bad in [
            "",
            "127.0.0.1:8080",
            "ftp://host/v1",
            "http://host/v1?key=1",
            "http://user:secret@host/v1",
        ] {
            assert!(engine(EngineKind::Custom, bad).api_base().is_err(), "{bad}");
        }
    }

    #[test]
    #[ignore = "requires Llama App and a downloaded model"]
    fn local_model_translates_enabled_language_pairs() {
        use LanguageCode::{De, En, Pl, Uk};

        let model = std::env::var("RUSTLENS_TRANSLATION_TEST_MODEL")
            .expect("set RUSTLENS_TRANSLATION_TEST_MODEL to the model ID from Llama App");
        let english = "The window is open.";
        let polish = "Mały kot śpi.";
        let german = "Heute regnet es.";
        let cases = [
            (En, Pl, english, "okno"),
            (En, De, english, "fenster"),
            (En, Uk, english, "вікно"),
            (Pl, En, polish, "cat"),
            (Pl, De, polish, "schläft"),
            (Pl, Uk, polish, "спить"),
            (De, En, german, "rain"),
            (De, Pl, german, "deszcz"),
            (De, Uk, german, "дощ"),
        ];

        tauri::async_runtime::block_on(async {
            let client = TranslationClient::new().unwrap();
            let engine = TranslationEngine {
                kind: EngineKind::LlamaApp,
                ..TranslationEngine::default()
            };
            let base = engine.api_base().unwrap();
            for (source, target, text, expected) in cases {
                let languages = TranslationLanguages { source, target };
                let translation = client
                    .translate(&engine, &base, &model, text, languages)
                    .await
                    .unwrap();
                assert!(
                    translation.to_lowercase().contains(expected),
                    "{} → {}: {translation}",
                    source.prompt_parts().1,
                    target.prompt_parts().1,
                );
            }

            let dialogue = "This refers to the form of energy Lobotomy Corporation produced. While commonly known as a source of electricity, this is not the only use for it.";
            let languages = TranslationLanguages {
                source: En,
                target: Uk,
            };
            let translation = client
                .translate(&engine, &base, &model, dialogue, languages)
                .await
                .unwrap();
            assert!(translation.contains("електр"), "{translation}");
            assert!(
                !translation.contains("професійний перекладач"),
                "{translation}"
            );
        });
    }
}
