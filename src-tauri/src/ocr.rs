use std::{fs, path::Path, sync::Mutex};
use tauri_plugin_log::log;

use ocr_rs::{Backend, OcrEngine, OcrEngineConfig};
use tauri::{Manager, WebviewWindow, async_runtime::spawn_blocking};

use crate::{
    capture::{CaptureState, MAIN_LABEL},
    result_window,
};

#[derive(Default)]
pub(crate) struct OcrState(Mutex<Ocr>);

#[derive(Default)]
struct Ocr {
    engine: Option<OcrEngine>,
    // Main and result windows both ask for the same fragment, and screens may remount:
    // recognition is owned here so asking again is free.
    last: Option<(u32, String)>,
}

impl Ocr {
    fn text_for(
        &mut self,
        id: u32,
        recognize: impl FnOnce(&mut Option<OcrEngine>) -> Result<String, String>,
    ) -> Result<String, String> {
        if let Some((cached, text)) = &self.last
            && *cached == id
        {
            return Ok(text.clone());
        }
        let text = recognize(&mut self.engine)?;
        self.last = Some((id, text.clone()));
        Ok(text)
    }
}

fn load_engine(models: &Path) -> Result<OcrEngine, String> {
    let read = |name: &str| {
        fs::read(models.join(name)).map_err(|error| {
            log::error!("Could not read OCR resource {name}: {error}");
            "Не вдалося прочитати файли моделі розпізнавання."
        })
    };

    OcrEngine::from_bytes(
        &read("PP-OCRv6_small_det.mnn")?,
        &read("PP-OCRv6_small_rec.mnn")?,
        &read("ppocr_keys_v6_small.txt")?,
        Some(OcrEngineConfig::new().with_backend(Backend::CPU)),
    )
    .map_err(|error| {
        log::error!("Could not initialize OCR: {error}");
        "Не вдалося завантажити модель розпізнавання.".into()
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn recognize_fragment(window: WebviewWindow, id: u32) -> Result<String, String> {
    if !matches!(window.label(), MAIN_LABEL | result_window::LABEL) {
        return Err("Розпізнавання недоступне в цьому вікні.".into());
    }

    let app = window.app_handle().clone();
    spawn_blocking(move || {
        let state = app.state::<OcrState>();
        let mut ocr = state.0.lock().map_err(|_| "Розпізнавання недоступне.")?;
        ocr.text_for(id, |engine| {
            let image = app.state::<CaptureState>().fragment_image(id)?;

            if engine.is_none() {
                let resources = app.path().resource_dir().map_err(|error| {
                    log::error!("Could not locate OCR resources: {error}");
                    "Не вдалося знайти файли моделі розпізнавання."
                })?;
                *engine = Some(load_engine(&resources.join("models"))?);
            }

            let lines = engine
                .as_ref()
                .ok_or("Модель розпізнавання недоступна.")?
                .recognize(&image)
                .map_err(|error| {
                    log::error!("OCR failed: {error}");
                    "Не вдалося розпізнати текст."
                })?;

            Ok(lines
                .into_iter()
                .map(|line| line.text)
                .collect::<Vec<_>>()
                .join("\n"))
        })
    })
    .await
    .map_err(|error| {
        log::error!("OCR worker failed: {error}");
        "Розпізнавання завершилося з помилкою."
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognition_runs_once_per_fragment_and_retries_after_errors() {
        let mut ocr = Ocr::default();
        let mut runs = 0;
        let mut text_for = |id, result: Result<&str, &str>| {
            ocr.text_for(id, |_| {
                runs += 1;
                result.map(str::to_owned).map_err(str::to_owned)
            })
        };

        assert_eq!(text_for(1, Ok("first")).unwrap(), "first");
        assert_eq!(text_for(1, Ok("ignored")).unwrap(), "first");
        assert!(text_for(2, Err("busy")).is_err());
        assert_eq!(text_for(2, Ok("second")).unwrap(), "second");
        assert_eq!(runs, 3);
    }

    #[test]
    #[ignore = "requires downloaded OCR models"]
    fn packaged_model_ignores_a_blank_fragment() {
        let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
        let engine = load_engine(&models).unwrap();
        let blank = image::DynamicImage::new_rgba8(590, 93);

        assert!(engine.recognize(&blank).unwrap().is_empty());
    }
}
