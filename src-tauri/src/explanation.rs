//! Explains words of a recognized line to a learner: meaning, a short translation, examples.
//! Uses its own engine and model (`AppSettings.explainer`): TranslateGemma can only translate.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tauri::{Emitter, Manager, State, WebviewWindow};
use tauri_plugin_log::log;

use crate::{
    builtin_model::BuiltinModel,
    builtin_server::Device,
    capture::MAIN_LABEL,
    history::{self, NewWord},
    result_window,
    translation::{TranslationClient, TranslationEngine, TranslationLanguages},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExplanationItem {
    phrase: String,
    /// Dictionary form of the phrase; cloud models may leave it out.
    #[serde(default)]
    lemma: String,
    meaning: String,
    translation: String,
    examples: Vec<String>,
    // Filled by RustLens after saving, never by the model.
    #[serde(default)]
    history_id: Option<u32>,
    #[serde(default)]
    marked_for_export: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Explanation {
    items: Vec<ExplanationItem>,
    /// The explanation is still shown when saving it failed.
    #[serde(default)]
    history_error: Option<String>,
}

/// Local servers (llama.cpp, Ollama, LM Studio) turn it into a grammar, so even a 4B model
/// answers with valid JSON in this shape. Property order is the order the model writes them.
fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "minItems": 1,
                "maxItems": 3,
                "items": {
                    "type": "object",
                    "properties": {
                        "phrase": { "type": "string" },
                        "lemma": { "type": "string" },
                        "meaning": { "type": "string" },
                        "translation": { "type": "string" },
                        "examples": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": 3,
                            "items": { "type": "string" }
                        }
                    },
                    "required": ["phrase", "lemma", "meaning", "translation", "examples"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["items"],
        "additionalProperties": false
    })
}

fn system_prompt(languages: TranslationLanguages, selected: bool) -> String {
    let (source, target) = (languages.source.name(), languages.target.name());
    let task = if selected {
        "Explain only the selected words as they are used in the line. Return exactly one item; its phrase is the selected words."
    } else {
        "Pick the one to three words or phrases in the line that a B1 learner most likely does not know: idioms, slang, old-fashioned or rare words. Return one item for each."
    };
    format!(
        "You help a {target} speaker learn {source} while playing video games.
{task}
For each item:
- lemma: its dictionary form (infinitive for verbs, singular for nouns, base form for adjectives); the phrase itself if it is already in that form or is an idiom.
- meaning: one or two sentences in simple {source} (B1 level) about what it means in this line; say if it is an idiom, slang or old-fashioned.
- translation: a short {target} translation of that meaning, a few words.
- examples: two new natural {source} sentences that use it.
Reply only with a JSON object: {{\"items\": [{{\"phrase\": \"...\", \"lemma\": \"...\", \"meaning\": \"...\", \"translation\": \"...\", \"examples\": [\"...\", \"...\"]}}]}}"
    )
}

fn request_body(
    engine: &TranslationEngine,
    model: &str,
    text: &str,
    selection: Option<&str>,
    languages: TranslationLanguages,
) -> Result<Value, String> {
    languages.validate()?;
    let user = match selection {
        Some(selection) => format!("Line: {text}\nSelected: {selection}"),
        None => format!("Line: {text}"),
    };
    let mut body = Map::new();
    body.insert("model".into(), model.into());
    body.insert(
        "messages".into(),
        json!([
            { "role": "system", "content": system_prompt(languages, selection.is_some()) },
            { "role": "user", "content": user },
        ]),
    );
    body.insert("stream".into(), false.into());
    // Cloud APIs differ in what they accept (DeepSeek has no `json_schema`), and their large
    // models follow the JSON instruction anyway, so cloud requests stay minimal as for translation.
    if engine.kind.key_account().is_none() {
        // Low temperature: a learner needs the usual meaning, not a creative one.
        body.insert("temperature".into(), 0.3.into());
        body.insert("max_tokens".into(), 800.into());
        body.insert(
            "chat_template_kwargs".into(),
            json!({ "enable_thinking": false }),
        );
        body.insert(
            "response_format".into(),
            json!({
                "type": "json_schema",
                "json_schema": { "name": "explanation", "strict": true, "schema": schema() }
            }),
        );
    }
    body.extend(engine.extra_params()?);
    Ok(Value::Object(body))
}

/// Accepts the JSON wrapped in a code fence or a sentence, as unconstrained cloud models do.
fn parse(content: &str) -> Result<Explanation, serde_json::Error> {
    let json = match (content.find('{'), content.rfind('}')) {
        (Some(start), Some(end)) if start < end => &content[start..=end],
        _ => content,
    };
    let mut explanation: Explanation = serde_json::from_str(json)?;
    // A cloud model may echo any key; only RustLens sets these.
    explanation.history_error = None;
    for item in &mut explanation.items {
        item.history_id = None;
        item.marked_for_export = false;
        for field in [
            &mut item.phrase,
            &mut item.lemma,
            &mut item.meaning,
            &mut item.translation,
        ] {
            *field = field.trim().to_owned();
        }
        item.examples = item
            .examples
            .iter()
            .map(|example| example.trim().to_owned())
            .filter(|example| !example.is_empty())
            .collect();
    }
    explanation
        .items
        .retain(|item| !item.phrase.is_empty() && !item.meaning.is_empty());
    Ok(explanation)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn explain_text(
    window: WebviewWindow,
    client: State<'_, TranslationClient>,
    engine: TranslationEngine,
    model: String,
    text: String,
    selection: Option<String>,
    languages: TranslationLanguages,
) -> Result<Explanation, String> {
    if !matches!(window.label(), MAIN_LABEL | result_window::LABEL) {
        return Err("Пояснення недоступні в цьому вікні.".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("Немає тексту для пояснення.".into());
    }
    let selection = selection
        .as_deref()
        .map(str::trim)
        .filter(|selection| !selection.is_empty());
    // The built-in server serves one model under a fixed name; nothing to choose.
    let model = if Device::of(engine.kind).is_some() {
        BuiltinModel::Explanation.alias()
    } else {
        model.trim()
    };
    if model.is_empty() {
        return Err("Виберіть модель пояснень на екрані «Моделі», вкладка «Пояснення».".into());
    }
    let body = request_body(&engine, model, text, selection, languages)?;
    let base = engine
        .base_url(window.app_handle(), BuiltinModel::Explanation)
        .await?;
    let choice = client
        .chat(&engine, &base, &body)
        .await?
        .choices
        .into_iter()
        .next()
        .ok_or("Модель не повернула пояснення.")?;
    if choice.finish_reason.as_deref() == Some("length") {
        return Err("Пояснення не вмістилося у відповідь. Виділіть коротший фрагмент.".into());
    }
    let content = choice.message.content.unwrap_or_default();
    let mut explanation = match parse(&content) {
        Ok(explanation) if !explanation.items.is_empty() => explanation,
        result => {
            // Only where parsing stopped: serde's message may quote the reply, and with it the user's text.
            log::error!(
                "Explanation is not in the expected shape ({} chars): {:?}",
                content.len(),
                result
                    .err()
                    .map(|error| (error.classify(), error.line(), error.column()))
            );
            return Err(
                "Модель відповіла не у форматі пояснення. Спробуйте ще раз або виберіть іншу модель."
                    .into(),
            );
        }
    };

    let words = explanation
        .items
        .iter()
        .map(|item| NewWord {
            word: item.phrase.clone(),
            lemma: item.lemma.clone(),
            translation: item.translation.clone(),
            meaning: item.meaning.clone(),
            examples: item.examples.clone(),
        })
        .collect();
    let app = window.app_handle();
    match history::record_words(
        app.clone(),
        words,
        text.to_owned(),
        languages.source.code(),
        languages.target.code(),
    )
    .await
    {
        Ok(entries) => {
            // `parse` already dropped what `save_words` skips, so the rows follow the items 1:1.
            for (item, entry) in explanation.items.iter_mut().zip(entries) {
                item.history_id = Some(entry.id);
                item.marked_for_export = entry.marked_for_export;
            }
            let _ = app.emit_to(MAIN_LABEL, "history-updated", ());
        }
        Err(error) => explanation.history_error = Some(error),
    }
    Ok(explanation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translation::{EngineKind, LanguageCode};

    fn engine(kind: EngineKind, extra: &str) -> TranslationEngine {
        TranslationEngine {
            kind,
            extra_params: extra.into(),
            ..TranslationEngine::default()
        }
    }

    #[test]
    fn local_requests_are_constrained_by_the_schema_and_cloud_ones_stay_minimal() {
        let languages = TranslationLanguages::default();
        let local = request_body(
            &engine(EngineKind::BuiltinGpu, ""),
            "gemma-4-e4b",
            "Hold your horses.",
            Some("Hold your horses"),
            languages,
        )
        .unwrap();
        assert_eq!(local["response_format"]["type"], "json_schema");
        assert_eq!(local["max_tokens"], 800);
        let system = local["messages"][0]["content"].as_str().unwrap();
        assert!(system.starts_with("You help a Ukrainian speaker learn English"));
        assert!(system.contains("Explain only the selected words"));
        assert_eq!(
            local["messages"][1]["content"],
            "Line: Hold your horses.\nSelected: Hold your horses"
        );

        let cloud = request_body(
            &engine(EngineKind::OpenAi, r#"{"reasoning_effort": "none"}"#),
            "gpt",
            "Hold your horses.",
            None,
            languages,
        )
        .unwrap();
        assert!(cloud.get("response_format").is_none());
        assert!(cloud.get("temperature").is_none());
        assert_eq!(cloud["reasoning_effort"], "none");
        assert!(
            cloud["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("Pick the one to three words")
        );
        assert_eq!(cloud["messages"][1]["content"], "Line: Hold your horses.");
    }

    #[test]
    fn languages_are_checked_before_anything_is_sent() {
        let same = TranslationLanguages {
            source: LanguageCode::En,
            target: LanguageCode::En,
        };
        assert!(request_body(&engine(EngineKind::Ollama, ""), "m", "Hi", None, same).is_err());
    }

    #[test]
    fn parse_accepts_fenced_json_and_drops_empty_parts() {
        let content = "Here you go:\n```json\n{\"items\": [\
            {\"phrase\": \" wits \", \"lemma\": \" wit \", \"meaning\": \"Cleverness.\", \"translation\": \"кмітливість\", \"examples\": [\"Use your wits.\", \" \"], \"historyId\": 7, \"markedForExport\": true},\
            {\"phrase\": \"\", \"meaning\": \"x\", \"translation\": \"\", \"examples\": []}\
        ]}\n```";
        let explanation = parse(content).unwrap();
        assert_eq!(
            explanation.items,
            vec![ExplanationItem {
                phrase: "wits".into(),
                lemma: "wit".into(),
                meaning: "Cleverness.".into(),
                translation: "кмітливість".into(),
                examples: vec!["Use your wits.".into()],
                history_id: None,
                marked_for_export: false,
            }]
        );
        assert!(parse("I cannot help with that.").is_err());
        assert!(parse("{\"items\": 5}").is_err());
    }

    #[test]
    #[ignore = "requires a running llama-server with an explanation model"]
    fn local_model_explains_the_selected_words() {
        let base = std::env::var("RUSTLENS_EXPLANATION_TEST_BASE")
            .expect("set RUSTLENS_EXPLANATION_TEST_BASE, e.g. http://127.0.0.1:8080/v1");
        let engine = TranslationEngine {
            kind: EngineKind::Custom,
            custom_url: base.clone(),
            ..TranslationEngine::default()
        };
        tauri::async_runtime::block_on(async {
            let client = TranslationClient::new().unwrap();
            for selection in [Some("flickered"), None] {
                let body = request_body(
                    &engine,
                    "test",
                    "The old lantern flickered while we kept our wits about us.",
                    selection,
                    TranslationLanguages::default(),
                )
                .unwrap();
                let choice = client
                    .chat(&engine, &base, &body)
                    .await
                    .unwrap()
                    .choices
                    .remove(0);
                let explanation = parse(&choice.message.content.unwrap()).unwrap();
                let first = &explanation.items[0];
                assert!(!first.meaning.is_empty() && !first.examples.is_empty());
                if selection.is_some() {
                    assert_eq!(explanation.items.len(), 1);
                    assert_eq!(first.phrase.to_lowercase(), "flickered");
                    assert_eq!(first.lemma.to_lowercase(), "flicker");
                    assert!(
                        first
                            .translation
                            .chars()
                            .any(|c| matches!(c, 'а'..='я' | 'і' | 'ї' | 'є' | 'ґ')),
                        "{first:?}"
                    );
                }
            }
        });
    }
}
