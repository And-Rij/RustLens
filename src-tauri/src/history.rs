use std::{fs, path::Path, sync::Mutex};
use tauri_plugin_log::log;

use rusqlite::{Connection, Row, TransactionBehavior};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, async_runtime::spawn_blocking};

use crate::{capture::MAIN_LABEL, result_window};

const SCHEMA_VERSION: i64 = 4;
const DB_FILE_NAME: &str = "history.sqlite3";
const DEFAULT_HISTORY_LIMIT: u32 = 100;
const MAX_HISTORY_LIMIT: u32 = 1000;
const HISTORY_ENTRY_UPDATED_EVENT: &str = "history-entry-updated";
/// Column order must match `row_to_entry`.
const ENTRY_COLUMNS: &str = "id, source_text, translated_text, source_lang, target_lang, \
     created_at, marked_for_export, meaning, examples, context, lemma";

/// An explained word: `source_text` holds the word as it stood in the line, `translated_text`
/// its short translation. Also the edited word fields sent back by the History screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WordDetails {
    /// Dictionary form ("flicker" for "flickered"); the word itself for words saved before it was asked for.
    pub(crate) lemma: String,
    pub(crate) meaning: String,
    pub(crate) examples: Vec<String>,
    /// The recognized line the word was explained in.
    pub(crate) context: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryEntry {
    pub(crate) id: u32,
    pub(crate) source_text: String,
    pub(crate) translated_text: String,
    pub(crate) source_lang: String,
    pub(crate) target_lang: String,
    pub(crate) created_at: String,
    pub(crate) marked_for_export: bool,
    /// Present only for explained words; translations of whole fragments have none.
    pub(crate) word: Option<WordDetails>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryPage {
    pub(crate) entries: Vec<HistoryEntry>,
    pub(crate) total: u32,
    pub(crate) matched: u32,
    pub(crate) export_total: u32,
}

#[derive(Default)]
pub(crate) struct HistoryState(Mutex<Option<Connection>>);

impl HistoryState {
    fn with_connection<T>(
        &self,
        app: &AppHandle,
        op: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut slot = self
            .0
            .lock()
            .map_err(|_| "База історії перекладів тимчасово недоступна.".to_string())?;
        if slot.is_none() {
            let dir = app.path().app_local_data_dir().map_err(|error| {
                db_error(
                    "Could not locate app local data directory",
                    error,
                    "Не вдалося визначити папку для історії перекладів.",
                )
            })?;
            *slot = Some(open_history(&dir.join(DB_FILE_NAME))?);
        }
        let conn = slot
            .as_ref()
            .ok_or_else(|| "База історії перекладів недоступна.".to_string())?;
        op(conn)
    }
}

fn db_error(context: &str, error: impl std::fmt::Display, message: &str) -> String {
    log::error!("{context}: {error}");
    message.into()
}

fn row_to_entry(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let source_text: String = row.get(1)?;
    let meaning: Option<String> = row.get(7)?;
    let word = match meaning {
        Some(meaning) => Some(WordDetails {
            lemma: row
                .get::<_, Option<String>>(10)?
                .filter(|lemma| !lemma.is_empty())
                .unwrap_or_else(|| source_text.clone()),
            meaning,
            examples: split_examples(&row.get::<_, Option<String>>(8)?.unwrap_or_default()),
            context: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        }),
        None => None,
    };
    Ok(HistoryEntry {
        id: row.get(0)?,
        source_text,
        translated_text: row.get(2)?,
        source_lang: row.get(3)?,
        target_lang: row.get(4)?,
        created_at: row.get(5)?,
        marked_for_export: row.get(6)?,
        word,
    })
}

/// Examples are single sentences, so one per line is enough and keeps the column searchable.
fn join_examples(examples: &[String]) -> String {
    examples
        .iter()
        .map(|example| example.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|example| !example.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn split_examples(examples: &str) -> Vec<String> {
    examples
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn open_history(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| {
            db_error(
                "Could not create history directory",
                error,
                "Не вдалося підготувати папку для історії перекладів.",
            )
        })?;
    }

    let mut conn = Connection::open(path).map_err(|error| {
        db_error(
            "Could not open history database",
            error,
            "Не вдалося відкрити базу історії перекладів.",
        )
    })?;

    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )
    .map_err(|error| {
        db_error(
            "Could not configure history database",
            error,
            "Не вдалося налаштувати базу історії перекладів.",
        )
    })?;

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| {
            db_error(
                "Could not start history migration transaction",
                error,
                "Не вдалося оновити базу історії перекладів.",
            )
        })?;

    let version: i64 = tx
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| {
            db_error(
                "Could not read history schema version",
                error,
                "Не вдалося перевірити версію бази історії перекладів.",
            )
        })?;

    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err("База історії створена новішою або несумісною версією RustLens.".into());
    }

    if version < 1 {
        tx.execute_batch(
            "CREATE TABLE translations (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 source_text TEXT NOT NULL,
                 translated_text TEXT NOT NULL,
                 source_lang TEXT NOT NULL,
                 target_lang TEXT NOT NULL,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
             );
             PRAGMA user_version = 1;",
        )
        .map_err(|error| {
            db_error(
                "Could not migrate history database to v1",
                error,
                "Не вдалося створити таблицю історії перекладів.",
            )
        })?;
    }

    if version < 2 {
        tx.execute_batch(
            "ALTER TABLE translations
             ADD COLUMN marked_for_export INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 2;",
        )
        .map_err(|error| {
            db_error(
                "Could not migrate history database to v2",
                error,
                "Не вдалося оновити таблицю історії перекладів.",
            )
        })?;
    }

    // Explained words share the table, so search, marks, deletion and export work for both.
    if version < 3 {
        tx.execute_batch(
            "ALTER TABLE translations ADD COLUMN meaning TEXT;
             ALTER TABLE translations ADD COLUMN examples TEXT;
             ALTER TABLE translations ADD COLUMN context TEXT;
             PRAGMA user_version = 3;",
        )
        .map_err(|error| {
            db_error(
                "Could not migrate history database to v3",
                error,
                "Не вдалося оновити таблицю історії перекладів.",
            )
        })?;
    }

    if version < 4 {
        tx.execute_batch(
            "ALTER TABLE translations ADD COLUMN lemma TEXT;
             PRAGMA user_version = 4;",
        )
        .map_err(|error| {
            db_error(
                "Could not migrate history database to v4",
                error,
                "Не вдалося оновити таблицю історії перекладів.",
            )
        })?;
    }

    tx.commit().map_err(|error| {
        db_error(
            "Could not commit history migration",
            error,
            "Не вдалося зберегти структуру бази історії перекладів.",
        )
    })?;

    Ok(conn)
}

pub(crate) fn insert_translation(
    conn: &Connection,
    source_text: &str,
    translated_text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<HistoryEntry, String> {
    let source_text = source_text.trim();
    let translated_text = translated_text.trim();
    let source_lang = source_lang.trim();
    let target_lang = target_lang.trim();

    if source_text.is_empty()
        || translated_text.is_empty()
        || source_lang.is_empty()
        || target_lang.is_empty()
    {
        return Err("Немає даних для збереження в історію.".into());
    }

    // query_one steps past RETURNING to SQLITE_DONE so autocommit errors are not dropped.
    conn.query_one(
        &format!(
            "INSERT INTO translations (source_text, translated_text, source_lang, target_lang)
             VALUES (?1, ?2, ?3, ?4)
             RETURNING {ENTRY_COLUMNS}"
        ),
        [source_text, translated_text, source_lang, target_lang],
        row_to_entry,
    )
    .map_err(|error| {
        db_error(
            "Could not insert translation into history",
            error,
            "Не вдалося зберегти переклад в історію.",
        )
    })
}

/// A word to save: what the explanation model returned for one item.
pub(crate) struct NewWord {
    pub(crate) word: String,
    /// Empty when the model gave none; the word itself is stored then.
    pub(crate) lemma: String,
    pub(crate) translation: String,
    pub(crate) meaning: String,
    pub(crate) examples: Vec<String>,
}

/// Saves explained words of one line. Explaining the same word in the same line again refreshes
/// its row instead of adding a copy, and keeps its export mark.
pub(crate) fn save_words(
    conn: &Connection,
    words: &[NewWord],
    context: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<Vec<HistoryEntry>, String> {
    let failed = |error: rusqlite::Error| {
        db_error(
            "Could not save explained words to history",
            error,
            "Не вдалося зберегти пояснення в історію.",
        )
    };
    let context = context.trim();
    let tx = conn.unchecked_transaction().map_err(failed)?;
    let mut saved = Vec::with_capacity(words.len());
    for word in words {
        let (text, translation, meaning) = (
            word.word.trim(),
            word.translation.trim(),
            word.meaning.trim(),
        );
        if text.is_empty() || meaning.is_empty() {
            continue;
        }
        let examples = join_examples(&word.examples);
        let lemma = Some(word.lemma.trim())
            .filter(|lemma| !lemma.is_empty())
            .unwrap_or(text);
        let params = (
            text,
            translation,
            source_lang,
            target_lang,
            meaning,
            &examples,
            context,
            lemma,
        );
        let updated = tx
            .query_row(
                &format!(
                    "UPDATE translations
                     SET translated_text = ?2, meaning = ?5, examples = ?6, lemma = ?8
                     WHERE id = (
                         SELECT id FROM translations
                         WHERE meaning IS NOT NULL AND source_text = ?1 AND context = ?7
                           AND source_lang = ?3 AND target_lang = ?4
                         ORDER BY id DESC LIMIT 1
                     )
                     RETURNING {ENTRY_COLUMNS}"
                ),
                params,
                row_to_entry,
            )
            .map(Some)
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(failed)?;
        let entry = match updated {
            Some(entry) => entry,
            None => tx
                .query_one(
                    &format!(
                        "INSERT INTO translations
                             (source_text, translated_text, source_lang, target_lang,
                              meaning, examples, context, lemma)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                         RETURNING {ENTRY_COLUMNS}"
                    ),
                    params,
                    row_to_entry,
                )
                .map_err(failed)?,
        };
        saved.push(entry);
    }
    tx.commit().map_err(failed)?;
    Ok(saved)
}

pub(crate) fn set_translation_export_mark(
    conn: &Connection,
    id: u32,
    marked: bool,
) -> Result<HistoryEntry, String> {
    conn.query_one(
        &format!(
            "UPDATE translations
             SET marked_for_export = ?2
             WHERE id = ?1
             RETURNING {ENTRY_COLUMNS}"
        ),
        (i64::from(id), i64::from(marked)),
        row_to_entry,
    )
    .map_err(|error| match error {
        rusqlite::Error::QueryReturnedNoRows => "Запис в історії не знайдено.".into(),
        other => db_error(
            "Could not update export mark in history",
            other,
            "Не вдалося оновити позначку для експорту.",
        ),
    })
}

/// Clears marks only on the given rows, so entries marked after the export was read stay marked.
pub(crate) fn clear_export_marks(
    conn: &Connection,
    ids: &[u32],
) -> Result<Vec<HistoryEntry>, String> {
    let failed = |error: rusqlite::Error| {
        db_error(
            "Could not clear export marks",
            error,
            "Не вдалося зняти позначки після експорту.",
        )
    };

    let tx = conn.unchecked_transaction().map_err(failed)?;
    let mut cleared = Vec::with_capacity(ids.len());
    {
        let mut stmt = tx
            .prepare(&format!(
                "UPDATE translations
                 SET marked_for_export = 0
                 WHERE id = ?1 AND marked_for_export = 1
                 RETURNING {ENTRY_COLUMNS}"
            ))
            .map_err(failed)?;
        for &id in ids {
            let mut rows = stmt.query([i64::from(id)]).map_err(failed)?;
            if let Some(row) = rows.next().map_err(failed)? {
                cleared.push(row_to_entry(row).map_err(failed)?);
            }
        }
    }
    tx.commit().map_err(failed)?;
    Ok(cleared)
}

/// What the History screen sends after editing a row: the texts of a phrase, plus the word
/// fields for an explained word.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryEdit {
    pub(crate) source_text: String,
    pub(crate) translated_text: String,
    pub(crate) word: Option<WordDetails>,
}

/// A phrase stays a phrase and a word a word: the kind decides which columns the edit may set.
pub(crate) fn update_translation(
    conn: &Connection,
    id: u32,
    edit: &HistoryEdit,
) -> Result<HistoryEntry, String> {
    let source_text = edit.source_text.trim();
    let translated_text = edit.translated_text.trim();
    if source_text.is_empty() {
        return Err("Оригінал не може бути порожнім.".into());
    }
    let id = i64::from(id);
    let result = match &edit.word {
        None => {
            if translated_text.is_empty() {
                return Err("Переклад не може бути порожнім.".into());
            }
            conn.query_row(
                &format!(
                    "UPDATE translations SET source_text = ?2, translated_text = ?3
                     WHERE id = ?1 AND meaning IS NULL
                     RETURNING {ENTRY_COLUMNS}"
                ),
                (id, source_text, translated_text),
                row_to_entry,
            )
        }
        Some(word) => {
            let meaning = word.meaning.trim();
            if meaning.is_empty() {
                return Err("Значення слова не може бути порожнім.".into());
            }
            let lemma = Some(word.lemma.trim())
                .filter(|lemma| !lemma.is_empty())
                .unwrap_or(source_text);
            conn.query_row(
                &format!(
                    "UPDATE translations
                     SET source_text = ?2, translated_text = ?3, lemma = ?4, meaning = ?5,
                         examples = ?6, context = ?7
                     WHERE id = ?1 AND meaning IS NOT NULL
                     RETURNING {ENTRY_COLUMNS}"
                ),
                (
                    id,
                    source_text,
                    translated_text,
                    lemma,
                    meaning,
                    join_examples(&word.examples),
                    word.context.trim(),
                ),
                row_to_entry,
            )
        }
    };
    result.map_err(|error| match error {
        rusqlite::Error::QueryReturnedNoRows => "Запис в історії не знайдено.".to_string(),
        other => db_error(
            "Could not update history entry",
            other,
            "Не вдалося зберегти зміни запису.",
        ),
    })
}

pub(crate) fn delete_translation(conn: &Connection, id: u32) -> Result<(), String> {
    let deleted = conn
        .execute("DELETE FROM translations WHERE id = ?1", [i64::from(id)])
        .map_err(|error| {
            db_error(
                "Could not delete translation from history",
                error,
                "Не вдалося видалити запис з історії.",
            )
        })?;
    if deleted == 0 {
        return Err("Запис в історії не знайдено.".into());
    }
    Ok(())
}

pub(crate) fn list_translations(
    conn: &Connection,
    query: Option<&str>,
    export_only: bool,
    limit: u32,
) -> Result<HistoryPage, String> {
    let needle = query
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase);

    if let Some(needle) = needle {
        // shortcut: scans history in Rust for full Unicode case-insensitive match; switch to FTS5 if history grows to tens of thousands of rows.
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {ENTRY_COLUMNS} FROM translations ORDER BY id DESC"
            ))
            .map_err(|error| {
                db_error(
                    "Could not prepare translation history search query",
                    error,
                    "Не вдалося завантажити історію перекладів.",
                )
            })?;

        let mut rows = stmt.query([]).map_err(|error| {
            db_error(
                "Could not search translation history",
                error,
                "Не вдалося завантажити історію перекладів.",
            )
        })?;

        let max_entries = usize::try_from(limit).unwrap_or(usize::MAX);
        let mut entries = Vec::new();
        let mut total = 0_u32;
        let mut matched = 0_u32;
        let mut export_total = 0_u32;

        while let Some(row) = rows.next().map_err(|error| {
            db_error(
                "Could not read translation history",
                error,
                "Не вдалося завантажити історію перекладів.",
            )
        })? {
            let entry = row_to_entry(row).map_err(|error| {
                db_error(
                    "Could not decode translation history entry",
                    error,
                    "Не вдалося завантажити історію перекладів.",
                )
            })?;
            total = total.saturating_add(1);
            if entry.marked_for_export {
                export_total = export_total.saturating_add(1);
            }

            if (!export_only || entry.marked_for_export)
                && (entry.source_text.to_lowercase().contains(&needle)
                    || entry.translated_text.to_lowercase().contains(&needle))
            {
                matched = matched.saturating_add(1);
                if entries.len() < max_entries {
                    entries.push(entry);
                }
            }
        }

        return Ok(HistoryPage {
            entries,
            total,
            matched,
            export_total,
        });
    }

    let (total, export_total): (u32, u32) = conn
        .query_one(
            "SELECT COUNT(*), COALESCE(SUM(marked_for_export), 0) FROM translations",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| {
            db_error(
                "Could not count translation history",
                error,
                "Не вдалося завантажити історію перекладів.",
            )
        })?;

    let sql = format!(
        "SELECT {ENTRY_COLUMNS}
         FROM translations
         WHERE ?2 = 0 OR marked_for_export = 1
         ORDER BY id DESC
         LIMIT ?1"
    );

    let mut stmt = conn.prepare(&sql).map_err(|error| {
        db_error(
            "Could not prepare translation history query",
            error,
            "Не вдалося завантажити історію перекладів.",
        )
    })?;

    let rows = stmt
        .query_map((i64::from(limit), export_only), row_to_entry)
        .map_err(|error| {
            db_error(
                "Could not query translation history",
                error,
                "Не вдалося завантажити історію перекладів.",
            )
        })?;

    let entries = rows.collect::<Result<Vec<_>, _>>().map_err(|error| {
        db_error(
            "Could not read translation history",
            error,
            "Не вдалося завантажити історію перекладів.",
        )
    })?;

    let matched = if export_only { export_total } else { total };

    Ok(HistoryPage {
        entries,
        total,
        matched,
        export_total,
    })
}

pub(crate) fn list_export_translations(conn: &Connection) -> Result<Vec<HistoryEntry>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM translations WHERE marked_for_export = 1 ORDER BY id ASC"
        ))
        .map_err(|error| {
            db_error(
                "Could not prepare export history query",
                error,
                "Не вдалося завантажити позначені записи для експорту.",
            )
        })?;

    let rows = stmt.query_map([], row_to_entry).map_err(|error| {
        db_error(
            "Could not query export history",
            error,
            "Не вдалося завантажити позначені записи для експорту.",
        )
    })?;

    rows.collect::<Result<Vec<_>, _>>().map_err(|error| {
        db_error(
            "Could not read export history",
            error,
            "Не вдалося завантажити позначені записи для експорту.",
        )
    })
}

/// Runs a database operation on a blocking worker so SQLite never stalls the async runtime.
async fn run_db<T: Send + 'static>(
    app: AppHandle,
    failure: &'static str,
    op: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    spawn_blocking(move || app.state::<HistoryState>().with_connection(&app, op))
        .await
        .map_err(|error| db_error("History worker failed", error, failure))?
}

/// Newest first, so a line captured several times keeps its latest translation.
// shortcut: reads the whole history into memory; fine up to tens of thousands of rows, page it beyond that.
pub(crate) async fn fetch_all_entries(app: AppHandle) -> Result<Vec<HistoryEntry>, String> {
    run_db(
        app,
        "Не вдалося завантажити історію для гри.",
        |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM translations ORDER BY id DESC"
                ))
                .map_err(|error| {
                    db_error(
                        "Could not prepare game history query",
                        error,
                        "Не вдалося завантажити історію для гри.",
                    )
                })?;
            stmt.query_map([], row_to_entry)
                .and_then(Iterator::collect)
                .map_err(|error| {
                    db_error(
                        "Could not query game history",
                        error,
                        "Не вдалося завантажити історію для гри.",
                    )
                })
        },
    )
    .await
}

pub(crate) async fn fetch_export_batch(
    app: AppHandle,
) -> Result<(Vec<HistoryEntry>, String), String> {
    run_db(
        app,
        "Не вдалося завантажити позначені записи для експорту.",
        |conn| {
            let entries = list_export_translations(conn)?;
            let date: String = conn
                .query_one(
                    "SELECT strftime('%Y-%m-%d', 'now', 'localtime')",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| {
                    db_error(
                        "Could not read local date for export",
                        error,
                        "Не вдалося визначити дату для файла експорту.",
                    )
                })?;
            Ok((entries, date))
        },
    )
    .await
}

pub(crate) async fn record_translation(
    app: AppHandle,
    source_text: String,
    translated_text: String,
    source_lang: &'static str,
    target_lang: &'static str,
) -> Result<HistoryEntry, String> {
    run_db(
        app,
        "Не вдалося зберегти переклад в історію.",
        move |conn| {
            insert_translation(
                conn,
                &source_text,
                &translated_text,
                source_lang,
                target_lang,
            )
        },
    )
    .await
}

pub(crate) async fn record_words(
    app: AppHandle,
    words: Vec<NewWord>,
    context: String,
    source_lang: &'static str,
    target_lang: &'static str,
) -> Result<Vec<HistoryEntry>, String> {
    run_db(
        app,
        "Не вдалося зберегти пояснення в історію.",
        move |conn| save_words(conn, &words, &context, source_lang, target_lang),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn list_history(
    window: WebviewWindow,
    query: Option<String>,
    export_only: Option<bool>,
    limit: Option<u32>,
) -> Result<HistoryPage, String> {
    if window.label() != MAIN_LABEL {
        return Err("Історія перекладів недоступна у цьому вікні.".into());
    }

    let limit = limit
        .unwrap_or(DEFAULT_HISTORY_LIMIT)
        .min(MAX_HISTORY_LIMIT);
    let export_only = export_only.unwrap_or(false);
    run_db(
        window.app_handle().clone(),
        "Не вдалося завантажити історію перекладів.",
        move |conn| list_translations(conn, query.as_deref(), export_only, limit),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn set_history_export_mark(
    window: WebviewWindow,
    id: u32,
    marked: bool,
) -> Result<HistoryEntry, String> {
    if !matches!(window.label(), MAIN_LABEL | result_window::LABEL) {
        return Err("Позначення записів недоступне у цьому вікні.".into());
    }

    let entry = run_db(
        window.app_handle().clone(),
        "Не вдалося оновити позначку для експорту.",
        move |conn| set_translation_export_mark(conn, id, marked),
    )
    .await?;
    notify_entries_updated(window.app_handle(), std::slice::from_ref(&entry));
    Ok(entry)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn update_history_entry(
    window: WebviewWindow,
    id: u32,
    edit: HistoryEdit,
) -> Result<HistoryEntry, String> {
    if window.label() != MAIN_LABEL {
        return Err("Редагування записів недоступне у цьому вікні.".into());
    }

    let entry = run_db(
        window.app_handle().clone(),
        "Не вдалося зберегти зміни запису.",
        move |conn| update_translation(conn, id, &edit),
    )
    .await?;
    notify_entries_updated(window.app_handle(), std::slice::from_ref(&entry));
    Ok(entry)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_history_entry(window: WebviewWindow, id: u32) -> Result<(), String> {
    if window.label() != MAIN_LABEL {
        return Err("Видалення записів недоступне у цьому вікні.".into());
    }

    run_db(
        window.app_handle().clone(),
        "Не вдалося видалити запис з історії.",
        move |conn| delete_translation(conn, id),
    )
    .await?;
    let _ = window
        .app_handle()
        .emit_to(MAIN_LABEL, "history-updated", ());
    Ok(())
}

/// Returns false if the marks could not be cleared; the export file is already written by then.
pub(crate) async fn clear_exported_marks(app: AppHandle, ids: Vec<u32>) -> bool {
    let cleared = run_db(
        app.clone(),
        "Не вдалося зняти позначки після експорту.",
        move |conn| clear_export_marks(conn, &ids),
    )
    .await;
    match cleared {
        Ok(entries) => {
            notify_entries_updated(&app, &entries);
            true
        }
        Err(_) => false,
    }
}

fn notify_entries_updated(app: &AppHandle, entries: &[HistoryEntry]) {
    let _ = app.emit_to(MAIN_LABEL, "history-updated", ());
    // The same entry can be shown in both windows; keep their export marks in sync.
    for entry in entries {
        for label in [MAIN_LABEL, result_window::LABEL] {
            let _ = app.emit_to(label, HISTORY_ENTRY_UPDATED_EVENT, entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::*;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDb {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("rustlens-history-test-{}-{id}", std::process::id()));
            let path = dir.join("history.sqlite3");
            Self { dir, path }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn open_history_creates_schema_and_sets_user_version() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);

        let mut stmt = conn.prepare("PRAGMA table_info(translations)").unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |row| row.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(
            columns,
            vec![
                "id",
                "source_text",
                "translated_text",
                "source_lang",
                "target_lang",
                "created_at",
                "marked_for_export",
                "meaning",
                "examples",
                "context",
                "lemma",
            ]
        );
    }

    #[test]
    fn open_history_reopens_existing_database_without_remigrating() {
        let temp = TempDb::new();
        {
            let conn = open_history(&temp.path).unwrap();
            conn.execute(
                "INSERT INTO translations (source_text, translated_text, source_lang, target_lang)
                 VALUES (?1, ?2, ?3, ?4)",
                ["Hello", "Привіт", "en", "uk"],
            )
            .unwrap();
        }

        let conn = open_history(&temp.path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);

        let translated: String = conn
            .query_row(
                "SELECT translated_text FROM translations WHERE source_text = ?1",
                ["Hello"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(translated, "Привіт");
    }

    #[test]
    fn open_history_migrates_v1_database_to_v4_preserving_rows() {
        let temp = TempDb::new();
        fs::create_dir_all(&temp.dir).unwrap();
        {
            let conn = Connection::open(&temp.path).unwrap();
            conn.execute_batch(
                "CREATE TABLE translations (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     source_text TEXT NOT NULL,
                     translated_text TEXT NOT NULL,
                     source_lang TEXT NOT NULL,
                     target_lang TEXT NOT NULL,
                     created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
                 );
                 INSERT INTO translations (source_text, translated_text, source_lang, target_lang)
                 VALUES ('Legacy', 'Спадщина', 'en', 'uk');
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        let conn = open_history(&temp.path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 4);

        let page = list_translations(&conn, None, false, 10).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].source_text, "Legacy");
        assert!(!page.entries[0].marked_for_export);
        assert_eq!(page.entries[0].word, None);
        assert_eq!(page.export_total, 0);

        // A word explained before v4 has no lemma; the word itself stands in.
        conn.execute_batch(
            "INSERT INTO translations (source_text, translated_text, source_lang, target_lang, meaning)
             VALUES ('wits', 'кмітливість', 'en', 'uk', 'Cleverness.');",
        )
        .unwrap();
        let page = list_translations(&conn, None, false, 10).unwrap();
        let word = page
            .entries
            .iter()
            .find_map(|entry| entry.word.as_ref())
            .unwrap();
        assert_eq!(word.lemma, "wits");
    }

    #[test]
    fn open_history_rejects_newer_schema_version() {
        let temp = TempDb::new();
        {
            let conn = open_history(&temp.path).unwrap();
            conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        }

        let result = open_history(&temp.path);
        assert!(result.is_err());
    }

    #[test]
    fn save_words_refreshes_the_same_word_in_the_same_line_and_keeps_its_mark() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let word = |translation: &str| NewWord {
            word: " wits ".into(),
            lemma: String::new(),
            translation: translation.into(),
            meaning: "Your ability to think quickly.".into(),
            examples: vec![
                "He lived by his wits.".into(),
                " ".into(),
                "Keep\nyour wits.".into(),
            ],
        };
        let line = "Keep your blade sharp and your wits sharper.";

        let first = save_words(&conn, &[word("кмітливість")], line, "en", "uk").unwrap();
        assert_eq!(first[0].source_text, "wits");
        let details = first[0].word.as_ref().unwrap();
        assert_eq!(
            details.examples,
            ["He lived by his wits.", "Keep your wits."]
        );
        assert_eq!(details.context, line);
        set_translation_export_mark(&conn, first[0].id, true).unwrap();

        let again = save_words(&conn, &[word("розум")], line, "en", "uk").unwrap();
        assert_eq!(again[0].id, first[0].id);
        assert_eq!(again[0].translated_text, "розум");
        assert!(again[0].marked_for_export);

        let other_line =
            save_words(&conn, &[word("розум")], "At your wits' end.", "en", "uk").unwrap();
        assert_ne!(other_line[0].id, first[0].id);
        let empty = NewWord {
            meaning: " ".into(),
            ..word("x")
        };
        assert!(
            save_words(&conn, &[empty], line, "en", "uk")
                .unwrap()
                .is_empty()
        );
        assert_eq!(list_translations(&conn, None, false, 10).unwrap().total, 2);
    }

    #[test]
    fn insert_and_list_persist_across_reopen() {
        let temp = TempDb::new();
        {
            let conn = open_history(&temp.path).unwrap();
            let first = insert_translation(&conn, "  Hello  ", " Привіт ", "en", "uk").unwrap();
            assert_eq!(first.source_text, "Hello");
            assert_eq!(first.translated_text, "Привіт");
            assert_eq!(first.source_lang, "en");
            assert_eq!(first.target_lang, "uk");
            assert!(!first.marked_for_export);
            assert!(first.created_at.ends_with('Z'));

            insert_translation(&conn, "Dzień dobry.", "Guten Tag.", "pl", "de").unwrap();
        }

        let conn = open_history(&temp.path).unwrap();
        let page = list_translations(&conn, None, false, 10).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.matched, 2);
        assert_eq!(page.export_total, 0);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].source_text, "Dzień dobry.");
        assert_eq!(page.entries[0].target_lang, "de");
        assert_eq!(page.entries[1].source_text, "Hello");
        assert_eq!(page.entries[1].translated_text, "Привіт");
    }

    #[test]
    fn set_translation_export_mark_toggles_and_rejects_missing_id() {
        let temp = TempDb::new();
        let id = {
            let conn = open_history(&temp.path).unwrap();
            let entry = insert_translation(&conn, "Keep going", "Тримайся", "en", "uk").unwrap();
            assert!(!entry.marked_for_export);

            let marked = set_translation_export_mark(&conn, entry.id, true).unwrap();
            assert!(marked.marked_for_export);
            entry.id
        };

        let conn = open_history(&temp.path).unwrap();
        let page = list_translations(&conn, None, false, 10).unwrap();
        assert!(page.entries[0].marked_for_export);
        assert_eq!(page.export_total, 1);

        let unmarked = set_translation_export_mark(&conn, id, false).unwrap();
        assert!(!unmarked.marked_for_export);

        assert!(set_translation_export_mark(&conn, 9999, true).is_err());
    }

    #[test]
    fn clear_export_marks_touches_only_given_marked_ids() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let exported = insert_translation(&conn, "One", "Один", "en", "uk").unwrap();
        let marked_later = insert_translation(&conn, "Two", "Два", "en", "uk").unwrap();
        let unmarked = insert_translation(&conn, "Three", "Три", "en", "uk").unwrap();
        set_translation_export_mark(&conn, exported.id, true).unwrap();
        set_translation_export_mark(&conn, marked_later.id, true).unwrap();

        let cleared = clear_export_marks(&conn, &[exported.id, unmarked.id, 9999]).unwrap();

        assert_eq!(cleared.len(), 1);
        assert_eq!(cleared[0].id, exported.id);
        assert!(!cleared[0].marked_for_export);
        let remaining = list_export_translations(&conn).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, marked_later.id);
    }

    #[test]
    fn save_words_stores_the_dictionary_form_or_falls_back_to_the_word() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let word = |word: &str, lemma: &str| NewWord {
            word: word.into(),
            lemma: lemma.into(),
            translation: "мерехтіти".into(),
            meaning: "To shine unsteadily.".into(),
            examples: Vec::new(),
        };
        let line = "The lantern flickered in the fog.";
        let saved = save_words(
            &conn,
            &[word("flickered", " flicker "), word("fog", "")],
            line,
            "en",
            "uk",
        )
        .unwrap();
        let lemmas: Vec<_> = saved
            .iter()
            .map(|entry| entry.word.as_ref().unwrap().lemma.as_str())
            .collect();
        assert_eq!(lemmas, ["flicker", "fog"]);
    }

    #[test]
    fn update_translation_edits_a_phrase_or_a_word_but_never_turns_one_into_the_other() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let phrase = insert_translation(&conn, "scçut", "розвідник", "en", "uk").unwrap();
        let word = save_words(
            &conn,
            &[NewWord {
                word: "flickered".into(),
                lemma: "flicker".into(),
                translation: "мерехтів".into(),
                meaning: "Shone unsteadily.".into(),
                examples: vec!["It flickered.".into()],
            }],
            "The lantern flickerd in the fog.",
            "en",
            "uk",
        )
        .unwrap()
        .remove(0);

        let edit = |source: &str, translation: &str, word: Option<WordDetails>| HistoryEdit {
            source_text: source.into(),
            translated_text: translation.into(),
            word,
        };
        let fixed =
            update_translation(&conn, phrase.id, &edit(" scout ", " розвідник ", None)).unwrap();
        assert_eq!((fixed.source_text.as_str(), fixed.word), ("scout", None));

        let details = WordDetails {
            lemma: " ".into(),
            meaning: " Shone in an unsteady way. ".into(),
            examples: vec!["One.".into(), " ".into(), "Two.".into()],
            context: "The lantern flickered in the fog.".into(),
        };
        let updated = update_translation(
            &conn,
            word.id,
            &edit("flickers", "мерехтить", Some(details.clone())),
        )
        .unwrap();
        assert_eq!(updated.marked_for_export, word.marked_for_export);
        assert_eq!(
            updated.word,
            Some(WordDetails {
                lemma: "flickers".into(),
                meaning: "Shone in an unsteady way.".into(),
                examples: vec!["One.".into(), "Two.".into()],
                context: "The lantern flickered in the fog.".into(),
            })
        );

        // Word fields on a phrase, or none on a word, match no row.
        assert!(
            update_translation(&conn, phrase.id, &edit("scout", "x", Some(details.clone())))
                .is_err()
        );
        assert!(update_translation(&conn, word.id, &edit("flickers", "x", None)).is_err());
        assert!(update_translation(&conn, phrase.id, &edit(" ", "x", None)).is_err());
        assert!(update_translation(&conn, phrase.id, &edit("scout", " ", None)).is_err());
        let no_meaning = WordDetails {
            meaning: " ".into(),
            ..details
        };
        assert!(
            update_translation(&conn, word.id, &edit("flickers", "", Some(no_meaning))).is_err()
        );
        assert!(update_translation(&conn, 9999, &edit("x", "y", None)).is_err());
    }

    #[test]
    fn delete_translation_removes_row_and_rejects_missing_id() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let keep = insert_translation(&conn, "Keep", "Лишити", "en", "uk").unwrap();
        let drop = insert_translation(&conn, "Drop", "Прибрати", "en", "uk").unwrap();

        delete_translation(&conn, drop.id).unwrap();

        let page = list_translations(&conn, None, false, 10).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].id, keep.id);
        assert!(delete_translation(&conn, drop.id).is_err());
    }

    #[test]
    fn list_translations_filters_by_export_only_and_query() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        let first =
            insert_translation(&conn, "First scout", "Перший розвідник", "en", "uk").unwrap();
        insert_translation(&conn, "Second scout", "Другий розвідник", "en", "uk").unwrap();
        let third = insert_translation(&conn, "Lantern", "Ліхтар", "en", "uk").unwrap();

        set_translation_export_mark(&conn, first.id, true).unwrap();
        set_translation_export_mark(&conn, third.id, true).unwrap();

        let export_page = list_translations(&conn, None, true, 10).unwrap();
        assert_eq!(export_page.total, 3);
        assert_eq!(export_page.export_total, 2);
        assert_eq!(export_page.matched, 2);
        assert_eq!(export_page.entries.len(), 2);
        assert_eq!(export_page.entries[0].id, third.id);
        assert_eq!(export_page.entries[1].id, first.id);

        let search_page = list_translations(&conn, Some("розвідник"), true, 10).unwrap();
        assert_eq!(search_page.total, 3);
        assert_eq!(search_page.export_total, 2);
        assert_eq!(search_page.matched, 1);
        assert_eq!(search_page.entries.len(), 1);
        assert_eq!(search_page.entries[0].id, first.id);
    }

    #[test]
    fn list_translations_respects_limit() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        insert_translation(&conn, "One", "Один", "en", "uk").unwrap();
        insert_translation(&conn, "Two", "Два", "en", "uk").unwrap();
        insert_translation(&conn, "Three", "Три", "en", "uk").unwrap();

        let page = list_translations(&conn, None, false, 2).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.matched, 3);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].source_text, "Three");
        assert_eq!(page.entries[1].source_text, "Two");
    }

    #[test]
    fn insert_translation_rejects_blank_input() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();

        assert!(insert_translation(&conn, "   ", "Привіт", "en", "uk").is_err());
        assert!(insert_translation(&conn, "Hello", " \n\t ", "en", "uk").is_err());
    }

    #[test]
    fn spawn_blocking_persists_translation_across_tasks() {
        let temp = TempDb::new();
        let write_path = temp.path.clone();
        let read_path = temp.path.clone();

        tauri::async_runtime::block_on(async move {
            let inserted = spawn_blocking(move || {
                let conn = open_history(&write_path)?;
                insert_translation(&conn, "Keep going", "Тримайся", "en", "uk")
            })
            .await
            .unwrap()
            .unwrap();

            let loaded = spawn_blocking(move || {
                let conn = open_history(&read_path)?;
                list_translations(&conn, None, false, 10)
            })
            .await
            .unwrap()
            .unwrap();

            assert_eq!(loaded.entries, vec![inserted]);
        });
    }

    #[test]
    fn insert_translation_reports_autocommit_failure_after_returning() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        conn.execute_batch(
            "CREATE TABLE test_parent (id INTEGER PRIMARY KEY);
             CREATE TABLE test_child (
                 parent_id INTEGER NOT NULL REFERENCES test_parent(id) DEFERRABLE INITIALLY DEFERRED
             );
             CREATE TRIGGER test_fail_on_commit AFTER INSERT ON translations BEGIN
                 INSERT INTO test_child (parent_id) VALUES (999);
             END;",
        )
        .unwrap();

        assert!(insert_translation(&conn, "Hello", "Привіт", "en", "uk").is_err());
        assert!(
            list_translations(&conn, None, false, 10)
                .unwrap()
                .entries
                .is_empty()
        );
    }

    #[test]
    fn search_finds_entries_beyond_limit_and_matches_unicode_case_insensitively() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        insert_translation(&conn, "Oldest phrase", "Найстаріша фраза", "en", "uk").unwrap();
        for index in 1..=104 {
            insert_translation(
                &conn,
                &format!("Filler line {index}"),
                &format!("Заповнювач {index}"),
                "en",
                "uk",
            )
            .unwrap();
        }

        let recent = list_translations(&conn, None, false, 100).unwrap();
        assert_eq!(recent.entries.len(), 100);
        assert_eq!(recent.total, 105);
        assert_eq!(recent.matched, 105);

        let search = list_translations(&conn, Some("найстаріша"), false, 100).unwrap();
        assert_eq!(search.total, 105);
        assert_eq!(search.matched, 1);
        assert_eq!(search.entries.len(), 1);
        assert_eq!(search.entries[0].source_text, "Oldest phrase");
    }

    #[test]
    fn search_respects_limit_while_reporting_total_matched() {
        let temp = TempDb::new();
        let conn = open_history(&temp.path).unwrap();
        insert_translation(&conn, "First scout", "Перший розвідник", "en", "uk").unwrap();
        insert_translation(&conn, "Unrelated", "Інше", "en", "uk").unwrap();
        insert_translation(&conn, "Second scout", "Другий розвідник", "en", "uk").unwrap();
        insert_translation(&conn, "Third scout", "Третій розвідник", "en", "uk").unwrap();

        let page = list_translations(&conn, Some("scout"), false, 2).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.matched, 3);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].source_text, "Third scout");
        assert_eq!(page.entries[1].source_text, "Second scout");
    }
}
