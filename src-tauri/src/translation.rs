use std::time::Duration;
use tauri_plugin_log::log;

use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{Emitter, Manager, State, WebviewWindow};

use crate::{capture::MAIN_LABEL, history, result_window};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EngineKind {
    #[default]
    LlamaApp,
    Ollama,
    LmStudio,
    Custom,
}

/// A local OpenAI-compatible server. `custom_url` is kept while a preset is selected,
/// so switching back to the custom server does not lose the address.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranslationEngine {
    pub kind: EngineKind,
    pub custom_url: String,
}

const CUSTOM_URL_HINT: &str =
    "Вкажіть адресу OpenAI-сумісного сервера, наприклад http://127.0.0.1:8080/v1.";

impl TranslationEngine {
    fn name(&self) -> &'static str {
        match self.kind {
            EngineKind::LlamaApp => "Llama App",
            EngineKind::Ollama => "Ollama",
            EngineKind::LmStudio => "LM Studio",
            EngineKind::Custom => "сервером перекладу",
        }
    }

    fn api_base(&self) -> Result<String, String> {
        let preset = match self.kind {
            EngineKind::LlamaApp => "http://127.0.0.1:9931/v1",
            EngineKind::Ollama => "http://127.0.0.1:11434/v1",
            EngineKind::LmStudio => "http://127.0.0.1:1234/v1",
            EngineKind::Custom => {
                let url = reqwest::Url::parse(self.custom_url.trim())
                    .map_err(|_| CUSTOM_URL_HINT.to_string())?;
                if !matches!(url.scheme(), "http" | "https")
                    || url.host().is_none()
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
#[serde(rename_all = "lowercase")]
pub enum LanguageCode {
    En,
    Pl,
    De,
    Uk,
}

impl LanguageCode {
    fn code(self) -> &'static str {
        self.prompt_parts().1
    }

    fn prompt_parts(self) -> (&'static str, &'static str) {
        match self {
            Self::En => ("English", "en"),
            Self::Pl => ("Polish", "pl"),
            Self::De => ("German", "de"),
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
    fn prompt(self, text: &str) -> Result<String, String> {
        if self.source == LanguageCode::Uk {
            return Err("Поточна модель OCR не підтримує українську як мову оригіналу.".into());
        }
        if self.source == self.target {
            return Err("Виберіть різні мови оригіналу й перекладу.".into());
        }
        let (source, source_code) = self.source.prompt_parts();
        let (target, target_code) = self.target.prompt_parts();
        Ok(format!(
            "You are a professional {source} ({source_code}) to {target} ({target_code}) translator. Produce only the {target} translation, without any additional explanations or commentary. Please translate the following {source} text into {target}:\n\n\n{text}"
        ))
    }
}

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
struct Completion {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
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
    log::error!("Translation request to {name} failed: {error}");
    if error.is_connect() {
        format!("Не вдалося з’єднатися з {name}. Перевірте, чи сервер запущено.")
    } else if error.is_timeout() {
        "Сервер перекладу не відповів вчасно. Зачекайте, поки модель завантажиться, і повторіть."
            .into()
    } else {
        "Сервер перекладу не зміг виконати запит. Перевірте адресу й стан моделі.".into()
    }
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
    let error = |error| request_error(&engine, error);
    let response = client
        .0
        .get(format!("{}/models", engine.api_base()?))
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(error)?
        .error_for_status()
        .map_err(error)?
        .json::<Models>()
        .await
        .map_err(error)?;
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
    let translated = client
        .translate(&engine, &model, &source, languages)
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
    async fn translate(
        &self,
        engine: &TranslationEngine,
        model: &str,
        text: &str,
        languages: TranslationLanguages,
    ) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() || model.trim().is_empty() {
            return Err("Виберіть модель і введіть текст для перекладу.".into());
        }
        let prompt = languages.prompt(text)?;

        let error = |error| request_error(engine, error);
        self.0
            .post(format!("{}/chat/completions", engine.api_base()?))
            .json(&json!({
                "model": model,
                "messages": [{ "role": "user", "content": prompt }],
                "stream": false,
                "temperature": 0,
                "max_tokens": 1024,
                "chat_template_kwargs": { "enable_thinking": false },
            }))
            .send()
            .await
            .map_err(error)?
            .error_for_status()
            .map_err(error)?
            .json::<Completion>()
            .await
            .map_err(error)?
            .into_translation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn engines_resolve_presets_and_validate_custom_urls() {
        let engine = |kind, url: &str| TranslationEngine {
            kind,
            custom_url: url.into(),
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
            let engine = TranslationEngine::default();
            for (source, target, text, expected) in cases {
                let languages = TranslationLanguages { source, target };
                let translation = client
                    .translate(&engine, &model, text, languages)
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
                .translate(&engine, &model, dialogue, languages)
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
