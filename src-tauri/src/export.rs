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
    history::{self, HistoryEntry, WordDetails},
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

/// Text as an HTML field: Anki shows `<br>`, not raw line breaks, once the file allows HTML.
fn html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push_str("<br>");
            }
            '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
    }
    out
}

/// Byte range of a case-insensitive match, so the word can be bolded in its line.
/// A whole word wins over a match inside another word ("it" in "Wait, it's"); scripts
/// without spaces, such as Japanese, have no whole words and take the first match.
pub(crate) fn find_ignore_case(haystack: &str, needle: &str) -> Option<std::ops::Range<usize>> {
    let needle: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return None;
    }
    let mut matches = haystack.char_indices().filter_map(|(start, _)| {
        let mut want = needle.iter();
        for (offset, ch) in haystack[start..].char_indices() {
            for lower in ch.to_lowercase() {
                if want.next() != Some(&lower) {
                    return None;
                }
            }
            if want.len() == 0 {
                return Some(start..start + offset + ch.len_utf8());
            }
        }
        None
    });
    let whole_word = |range: &std::ops::Range<usize>| {
        !haystack[..range.start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
            && !haystack[range.end..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
    };
    let first = matches.next()?;
    if whole_word(&first) {
        return Some(first);
    }
    matches.find(whole_word).or(Some(first))
}

/// Word cards: the word in its game line on the front, so it is recalled in context.
/// The dictionary form opens the card, so "flickered" and "flicker" read as one word;
/// the line shows the form that was actually there.
fn word_card(entry: &HistoryEntry, word: &WordDetails) -> (String, String) {
    let mut front = format!("<b>{}</b>", html(&word.lemma));
    if !word.context.is_empty() {
        front.push_str("<br><br>");
        match find_ignore_case(&word.context, &entry.source_text) {
            Some(range) => {
                let _ = write!(
                    front,
                    "{}<b>{}</b>{}",
                    html(&word.context[..range.start]),
                    html(&word.context[range.clone()]),
                    html(&word.context[range.end..])
                );
            }
            None => front.push_str(&html(&word.context)),
        }
    }
    // A model may give no short translation; the meaning then opens the back.
    let mut back = html(&entry.translated_text);
    if !back.is_empty() {
        back.push_str("<br><br>");
    }
    back.push_str(&html(&word.meaning));
    if !word.examples.is_empty() {
        back.push_str("<ul>");
        for example in &word.examples {
            let _ = write!(back, "<li>{}</li>", html(example));
        }
        back.push_str("</ul>");
    }
    (front, back)
}

pub(crate) fn format_anki_tsv(entries: &[HistoryEntry]) -> String {
    let mut out = String::from("#separator:tab\n#html:true\n#tags column:3\n");
    for entry in entries {
        let languages = format!("rustlens {}-{}", entry.source_lang, entry.target_lang);
        let (front, back, tags) = match &entry.word {
            Some(word) => {
                let (front, back) = word_card(entry, word);
                (front, back, format!("{languages} word"))
            }
            None => (
                html(&entry.source_text),
                html(&entry.translated_text),
                languages,
            ),
        };
        let _ = writeln!(
            out,
            "{}\t{}\t{}",
            escape_tsv_field(&front),
            escape_tsv_field(&back),
            escape_tsv_field(&tags)
        );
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
            word: None,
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
            "#separator:tab\n#html:true\n#tags column:3\nKeep an eye on the eastern gate.\tСлідкуйте за східним входом.\trustlens en-uk\n"
        );
    }

    #[test]
    fn format_anki_tsv_escapes_html_tabs_quotes_and_leading_hash() {
        let tsv = format_anki_tsv(&[entry(
            "#1\t\"Line 1\"\r\n<Line 2>",
            "Рядок\t\"2\"\nПростий текст & co",
        )]);

        assert_eq!(
            tsv,
            "#separator:tab\n#html:true\n#tags column:3\n\"#1\t\"\"Line 1\"\"<br>&lt;Line 2&gt;\"\t\"Рядок\t\"\"2\"\"<br>Простий текст &amp; co\"\trustlens en-uk\n"
        );
    }

    #[test]
    fn format_anki_tsv_puts_the_dictionary_form_and_the_line_on_the_front() {
        let mut word = entry("Wits", "кмітливість");
        word.word = Some(WordDetails {
            lemma: "wit".into(),
            meaning: "Your ability to think <fast>.".into(),
            examples: vec!["He lived by his wits.".into()],
            context: "Keep your blade sharp & your wits sharper.".into(),
        });

        let tsv = format_anki_tsv(&[word]);

        assert_eq!(
            tsv.lines().nth(3).unwrap(),
            "<b>wit</b><br><br>Keep your blade sharp &amp; your <b>wits</b> sharper.\t\
             кмітливість<br><br>Your ability to think &lt;fast&gt;.<ul><li>He lived by his wits.</li></ul>\t\
             rustlens en-uk word"
        );
    }

    #[test]
    fn format_anki_tsv_starts_the_back_with_the_meaning_without_a_translation() {
        let mut word = entry("wits", "");
        word.word = Some(WordDetails {
            lemma: "wits".into(),
            meaning: "Your ability to think fast.".into(),
            examples: Vec::new(),
            context: String::new(),
        });

        let tsv = format_anki_tsv(&[word]);

        assert_eq!(
            tsv.lines().nth(3).unwrap(),
            "<b>wits</b>	Your ability to think fast.	rustlens en-uk word"
        );
    }

    #[test]
    fn find_ignore_case_prefers_whole_words_and_matches_whole_characters() {
        assert_eq!(find_ignore_case("Über die Straße", "straße"), Some(10..17));
        assert_eq!(find_ignore_case("ÜBER", "über"), Some(0..5));
        assert_eq!(find_ignore_case("gate", "gates"), None);
        assert_eq!(find_ignore_case("gate", ""), None);
        assert_eq!(find_ignore_case("Wait, it's here", "it"), Some(6..8));
        assert_eq!(find_ignore_case("Waiting", "wait"), Some(0..4));
        assert_eq!(find_ignore_case("目を離すな", "離す"), Some(6..12));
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
