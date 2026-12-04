use std::{
    fmt::Write as _,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri_plugin_log::log;

use serde::Serialize;
use tauri::{Manager, WebviewWindow, async_runtime::spawn_blocking};
use tauri_plugin_opener::OpenerExt;

use crate::{
    capture::MAIN_LABEL,
    history::{self, HistoryEntry},
};

#[derive(Default)]
pub(crate) struct ExportState(Mutex<Option<PathBuf>>);

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportResult {
    pub(crate) count: u32,
    pub(crate) path: String,
    pub(crate) marks_cleared: bool,
}

fn export_error(context: &str, error: impl std::fmt::Display, message: &str) -> String {
    log::error!("{context}: {error}");
    message.into()
}

fn escape_tsv_field(value: &str) -> String {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    let needs_quotes = normalized.starts_with('#')
        || normalized.contains('\t')
        || normalized.contains('\n')
        || normalized.contains('"');

    if !needs_quotes {
        return normalized;
    }

    let mut out = String::with_capacity(normalized.len() + 2);
    out.push('"');
    for ch in normalized.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

pub(crate) fn format_anki_tsv(entries: &[HistoryEntry]) -> String {
    let mut out = String::from("#separator:tab\n#html:false\n#tags column:3\n");
    for entry in entries {
        let front = escape_tsv_field(&entry.source_text);
        let back = escape_tsv_field(&entry.translated_text);
        let tags = escape_tsv_field(&format!(
            "rustlens {}-{}",
            entry.source_lang, entry.target_lang
        ));
        let _ = writeln!(out, "{front}\t{back}\t{tags}");
    }
    out
}

fn write_unique_tsv(dir: &Path, date: &str, content: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|error| {
        export_error(
            "Could not create export directory",
            error,
            "Не вдалося підготувати папку для експорту.",
        )
    })?;

    for suffix in 1..=1000_u32 {
        let file_name = if suffix == 1 {
            format!("rustlens-anki-{date}.tsv")
        } else {
            format!("rustlens-anki-{date}-{suffix}.tsv")
        };
        let candidate = dir.join(file_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(content.as_bytes()).map_err(|error| {
                    export_error(
                        "Could not write Anki TSV file",
                        error,
                        "Не вдалося записати файл для Anki.",
                    )
                })?;
                return Ok(candidate);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(export_error(
                    "Could not create Anki TSV file",
                    error,
                    "Не вдалося створити файл для Anki.",
                ));
            }
        }
    }

    Err("Не вдалося дібрати вільне ім’я файла для експорту.".into())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn export_anki_tsv(window: WebviewWindow) -> Result<ExportResult, String> {
    if window.label() != MAIN_LABEL {
        return Err("Експорт недоступний у цьому вікні.".into());
    }

    let app = window.app_handle().clone();
    let (entries, date) = history::fetch_export_batch(app.clone()).await?;
    if entries.is_empty() {
        return Err("Немає позначених фраз для експорту.".into());
    }

    let count = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    let content = format_anki_tsv(&entries);
    let ids = entries.iter().map(|entry| entry.id).collect();

    let path = spawn_blocking({
        let app = app.clone();
        move || {
            let dir = app
                .path()
                .download_dir()
                .or_else(|_| app.path().app_local_data_dir())
                .map_err(|error| {
                    export_error(
                        "Could not resolve export directory",
                        error,
                        "Не вдалося визначити папку для збереження файла.",
                    )
                })?;
            let path = write_unique_tsv(&dir, &date, &content)?;
            if let Ok(mut last_path) = app.state::<ExportState>().0.lock() {
                *last_path = Some(path.clone());
            }
            Ok::<PathBuf, String>(path)
        }
    })
    .await
    .map_err(|error| {
        export_error(
            "Anki export worker failed",
            error,
            "Не вдалося експортувати файл для Anki.",
        )
    })??;

    // Only after the file exists: a failed write keeps the marks for the next attempt.
    let marks_cleared = history::clear_exported_marks(app, ids).await;

    Ok(ExportResult {
        count,
        path: path.display().to_string(),
        marks_cleared,
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn reveal_last_export(window: WebviewWindow) -> Result<(), String> {
    if window.label() != MAIN_LABEL {
        return Err("Експорт недоступний у цьому вікні.".into());
    }

    let app = window.app_handle().clone();
    let path = {
        let state = app.state::<ExportState>();
        let slot = state
            .0
            .lock()
            .map_err(|_| "Стан експорту тимчасово недоступний.".to_string())?;
        slot.clone()
            .ok_or_else(|| "Спочатку виконайте експорт.".to_string())?
    };

    spawn_blocking(move || {
        app.opener().reveal_item_in_dir(&path).map_err(|error| {
            export_error(
                "Could not reveal exported file",
                error,
                "Не вдалося відкрити папку з експортованим файлом.",
            )
        })
    })
    .await
    .map_err(|error| {
        export_error(
            "Reveal export worker failed",
            error,
            "Не вдалося відкрити папку з експортованим файлом.",
        )
    })?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("rustlens-export-test-{}-{id}", std::process::id()));
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry(source_text: &str, translated_text: &str) -> HistoryEntry {
        HistoryEntry {
            id: 1,
            source_text: source_text.into(),
            translated_text: translated_text.into(),
            source_lang: "en".into(),
            target_lang: "uk".into(),
            created_at: "2026-11-28T10:00:00Z".into(),
            marked_for_export: true,
        }
    }

    #[test]
    fn format_anki_tsv_includes_headers_and_tags() {
        let tsv = format_anki_tsv(&[entry(
            "Keep an eye on the eastern gate.",
            "Слідкуйте за східним входом.",
        )]);

        assert_eq!(
            tsv,
            "#separator:tab\n#html:false\n#tags column:3\nKeep an eye on the eastern gate.\tСлідкуйте за східним входом.\trustlens en-uk\n"
        );
    }

    #[test]
    fn format_anki_tsv_escapes_tabs_quotes_newlines_and_leading_hash() {
        let tsv = format_anki_tsv(&[entry(
            "#1\t\"Line 1\"\r\n<Line 2>",
            "Рядок\t\"2\"\nПростий текст",
        )]);

        assert_eq!(
            tsv,
            "#separator:tab\n#html:false\n#tags column:3\n\"#1\t\"\"Line 1\"\"\n<Line 2>\"\t\"Рядок\t\"\"2\"\"\nПростий текст\"\trustlens en-uk\n"
        );
    }

    #[test]
    fn write_unique_tsv_creates_distinct_files_on_collision() {
        let temp = TempDir::new();
        let first = write_unique_tsv(&temp.0, "2026-11-28", "first\n").unwrap();
        let second = write_unique_tsv(&temp.0, "2026-11-28", "second\n").unwrap();

        assert_eq!(first.file_name().unwrap(), "rustlens-anki-2026-11-28.tsv");
        assert_eq!(
            second.file_name().unwrap(),
            "rustlens-anki-2026-11-28-2.tsv"
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), "first\n");
        assert_eq!(fs::read_to_string(&second).unwrap(), "second\n");
    }
}
