use std::{fs, path::Path, sync::Mutex};

use rusqlite::{Connection, Row, TransactionBehavior};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, async_runtime::spawn_blocking};

use crate::{capture::MAIN_LABEL, result_window};

const SCHEMA_VERSION: i64 = 2;
const DB_FILE_NAME: &str = "history.sqlite3";
const DEFAULT_HISTORY_LIMIT: u32 = 100;
const MAX_HISTORY_LIMIT: u32 = 1000;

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
    eprintln!("{context}: {error}");
    message.into()
}

fn row_to_entry(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        source_text: row.get(1)?,
        translated_text: row.get(2)?,
        source_lang: row.get(3)?,
        target_lang: row.get(4)?,
        created_at: row.get(5)?,
        marked_for_export: row.get(6)?,
    })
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
        "INSERT INTO translations (source_text, translated_text, source_lang, target_lang)
         VALUES (?1, ?2, ?3, ?4)
         RETURNING id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export",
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

pub(crate) fn set_translation_export_mark(
    conn: &Connection,
    id: u32,
    marked: bool,
) -> Result<HistoryEntry, String> {
    conn.query_one(
        "UPDATE translations
         SET marked_for_export = ?2
         WHERE id = ?1
         RETURNING id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export",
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
            .prepare(
                "SELECT id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export
                 FROM translations
                 ORDER BY id DESC",
            )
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

    let sql = if export_only {
        "SELECT id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export
         FROM translations
         WHERE marked_for_export = 1
         ORDER BY id DESC
         LIMIT ?1"
    } else {
        "SELECT id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export
         FROM translations
         ORDER BY id DESC
         LIMIT ?1"
    };

    let mut stmt = conn.prepare(sql).map_err(|error| {
        db_error(
            "Could not prepare translation history query",
            error,
            "Не вдалося завантажити історію перекладів.",
        )
    })?;

    let rows = stmt
        .query_map([i64::from(limit)], row_to_entry)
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
        .prepare(
            "SELECT id, source_text, translated_text, source_lang, target_lang, created_at, marked_for_export
             FROM translations
             WHERE marked_for_export = 1
             ORDER BY id ASC",
        )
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

pub(crate) async fn fetch_export_batch(
    app: AppHandle,
) -> Result<(Vec<HistoryEntry>, String), String> {
    spawn_blocking(move || {
        app.state::<HistoryState>().with_connection(&app, |conn| {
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
        })
    })
    .await
    .map_err(|error| {
        db_error(
            "History export worker failed",
            error,
            "Не вдалося завантажити позначені записи для експорту.",
        )
    })?
}

pub(crate) async fn record_translation(
    app: AppHandle,
    source_text: String,
    translated_text: String,
    source_lang: &'static str,
    target_lang: &'static str,
) -> Result<HistoryEntry, String> {
    spawn_blocking(move || {
        app.state::<HistoryState>().with_connection(&app, |conn| {
            insert_translation(
                conn,
                &source_text,
                &translated_text,
                source_lang,
                target_lang,
            )
        })
    })
    .await
    .map_err(|error| {
        db_error(
            "History write worker failed",
            error,
            "Не вдалося зберегти переклад в історію.",
        )
    })?
}

pub(crate) async fn fetch_history(
    app: AppHandle,
    query: Option<String>,
    export_only: bool,
    limit: u32,
) -> Result<HistoryPage, String> {
    spawn_blocking(move || {
        app.state::<HistoryState>().with_connection(&app, |conn| {
            list_translations(conn, query.as_deref(), export_only, limit)
        })
    })
    .await
    .map_err(|error| {
        db_error(
            "History read worker failed",
            error,
            "Не вдалося завантажити історію перекладів.",
        )
    })?
}

pub(crate) async fn update_export_mark(
    app: AppHandle,
    id: u32,
    marked: bool,
) -> Result<HistoryEntry, String> {
    spawn_blocking(move || {
        app.state::<HistoryState>()
            .with_connection(&app, |conn| set_translation_export_mark(conn, id, marked))
    })
    .await
    .map_err(|error| {
        db_error(
            "History update worker failed",
            error,
            "Не вдалося оновити позначку для експорту.",
        )
    })?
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
    fetch_history(
        window.app_handle().clone(),
        query,
        export_only.unwrap_or(false),
        limit,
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

    let entry = update_export_mark(window.app_handle().clone(), id, marked).await?;
    let _ = window
        .app_handle()
        .emit_to(MAIN_LABEL, "history-updated", ());
    Ok(entry)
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
        assert_eq!(version, 2);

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
        assert_eq!(version, 2);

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
    fn open_history_migrates_v1_database_to_v2_preserving_rows() {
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
        assert_eq!(version, 2);

        let page = list_translations(&conn, None, false, 10).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].source_text, "Legacy");
        assert!(!page.entries[0].marked_for_export);
        assert_eq!(page.export_total, 0);
    }

    #[test]
    fn open_history_rejects_newer_schema_version() {
        let temp = TempDb::new();
        {
            let conn = open_history(&temp.path).unwrap();
            conn.execute_batch("PRAGMA user_version = 3;").unwrap();
        }

        let result = open_history(&temp.path);
        assert!(result.is_err());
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
