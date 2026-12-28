//! Mini-games over the history: each round is built fresh, and answers are not saved.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};

use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow};

use crate::{
    capture::MAIN_LABEL,
    export::find_ignore_case,
    history::{self, HistoryEntry},
};

const ROUND_SIZE: usize = 10;
const OPTION_COUNT: usize = 4;
/// Longer fragments are paragraphs, not something to recall in a quiz.
const MAX_TEXT_CHARS: usize = 120;
/// Shorter words ("the", "is") make a gap anyone can fill.
const MIN_GAP_CHARS: usize = 4;
/// A gap in a two-word label leaves nothing to guess from.
const MIN_CLOZE_WORDS: usize = 3;
const GAP: &str = "_____";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) enum GameMode {
    /// Pick the translation of a word or phrase out of four.
    Choice,
    /// Pick the word that fills the gap in a line out of four.
    Cloze,
    /// Type an explained word from its translation and its line with a gap.
    Spelling,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GameQuestion {
    pub(crate) prompt: String,
    pub(crate) hint: Option<String>,
    /// Empty when the answer is typed.
    pub(crate) options: Vec<String>,
    pub(crate) answer: String,
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn new_game_round(
    window: WebviewWindow,
    mode: GameMode,
) -> Result<Vec<GameQuestion>, String> {
    if window.label() != MAIN_LABEL {
        return Err("Ігри недоступні в цьому вікні.".into());
    }
    let entries = history::fetch_all_entries(window.app_handle().clone()).await?;
    Ok(build_round(entries, mode, &mut Rng::new()))
}

fn build_round(entries: Vec<HistoryEntry>, mode: GameMode, rng: &mut Rng) -> Vec<GameQuestion> {
    let mut entries = usable(entries);
    rng.shuffle(&mut entries);
    let mut round = Vec::with_capacity(ROUND_SIZE);
    for entry in &entries {
        if round.len() == ROUND_SIZE {
            break;
        }
        let question = match mode {
            GameMode::Choice => choice_question(entry, &entries, rng),
            GameMode::Cloze => cloze_question(entry, &entries, rng),
            GameMode::Spelling => spelling_question(entry),
        };
        round.extend(question);
    }
    round
}

/// Drops repeats (one line is often captured several times), long paragraphs and OCR noise without letters.
fn usable(entries: Vec<HistoryEntry>) -> Vec<HistoryEntry> {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| {
            let source = entry.source_text.trim();
            let translation = entry.translated_text.trim();
            source.chars().any(char::is_alphabetic)
                && !translation.is_empty()
                && source.chars().count() <= MAX_TEXT_CHARS
                && translation.chars().count() <= MAX_TEXT_CHARS
                && seen.insert((entry.source_lang.clone(), source.to_lowercase()))
        })
        .collect()
}

fn choice_question(
    entry: &HistoryEntry,
    entries: &[HistoryEntry],
    rng: &mut Rng,
) -> Option<GameQuestion> {
    let mut pool: Vec<&HistoryEntry> = entries
        .iter()
        .filter(|other| other.target_lang == entry.target_lang)
        .collect();
    rng.shuffle(&mut pool);
    // Word translations go first for a word, so the answer doesn't stand out by its length.
    pool.sort_by_key(|other| other.word.is_some() != entry.word.is_some());
    let answer = entry.translated_text.trim();
    let options = options(
        answer,
        pool.iter().map(|other| other.translated_text.trim()),
        rng,
    )?;
    Some(GameQuestion {
        prompt: entry.source_text.trim().to_owned(),
        hint: None,
        options,
        answer: answer.to_owned(),
    })
}

fn cloze_question(
    entry: &HistoryEntry,
    entries: &[HistoryEntry],
    rng: &mut Rng,
) -> Option<GameQuestion> {
    let (line, gap) = match &entry.word {
        Some(_) => {
            let line = word_line(entry)?;
            (line, find_ignore_case(line, entry.source_text.trim())?)
        }
        None => {
            let source = entry.source_text.trim();
            if words(source).count() < MIN_CLOZE_WORDS {
                return None;
            }
            let long: Vec<&str> = gap_words(source).collect();
            let picked = long.get(rng.below(long.len().max(1)))?;
            (source, find_ignore_case(source, picked)?)
        }
    };
    let answer = line[gap.clone()].to_lowercase();
    // An idiom among single words would stand out, so options have as many words as the answer.
    let answer_words = words(&answer).count();
    let mut pool: Vec<String> = entries
        .iter()
        .filter(|other| other.source_lang == entry.source_lang && other.id != entry.id)
        .flat_map(|other| match other.word {
            Some(_) => vec![other.source_text.trim().to_lowercase()],
            None => gap_words(&other.source_text)
                .map(str::to_lowercase)
                .collect(),
        })
        .filter(|candidate| words(candidate).count() == answer_words)
        .collect();
    rng.shuffle(&mut pool);
    let options = options(&answer, pool.iter().map(String::as_str), rng)?;
    Some(GameQuestion {
        prompt: format!("{}{GAP}{}", &line[..gap.start], &line[gap.end..]),
        hint: Some(entry.translated_text.trim().to_owned()),
        options,
        answer,
    })
}

fn spelling_question(entry: &HistoryEntry) -> Option<GameQuestion> {
    let word = entry.word.as_ref()?;
    let answer = entry.source_text.trim();
    let hint = match word_line(entry).and_then(|line| Some((line, find_ignore_case(line, answer)?)))
    {
        Some((line, gap)) => format!("{}{GAP}{}", &line[..gap.start], &line[gap.end..]),
        None => word.meaning.clone(),
    };
    Some(GameQuestion {
        prompt: entry.translated_text.trim().to_owned(),
        hint: Some(hint),
        options: Vec::new(),
        answer: answer.to_owned(),
    })
}

/// The line an explained word came from, when it is short enough to read and long enough to guess from.
fn word_line(entry: &HistoryEntry) -> Option<&str> {
    let line = entry.word.as_ref()?.context.trim();
    (line.chars().count() <= MAX_TEXT_CHARS && words(line).count() >= MIN_CLOZE_WORDS)
        .then_some(line)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !ch.is_alphabetic())
        .filter(|word| !word.is_empty())
}

fn gap_words(text: &str) -> impl Iterator<Item = &str> {
    words(text).filter(|word| word.chars().count() >= MIN_GAP_CHARS)
}

/// The answer and the first distinct wrong candidates, shuffled; `None` when there are too few.
fn options<'a>(
    answer: &str,
    candidates: impl Iterator<Item = &'a str>,
    rng: &mut Rng,
) -> Option<Vec<String>> {
    let mut seen = HashSet::from([answer.to_lowercase()]);
    let mut options = vec![answer.to_owned()];
    for candidate in candidates {
        if options.len() == OPTION_COUNT {
            break;
        }
        if seen.insert(candidate.to_lowercase()) {
            options.push(candidate.to_owned());
        }
    }
    if options.len() < OPTION_COUNT {
        return None;
    }
    rng.shuffle(&mut options);
    Some(options)
}

/// xorshift64: shuffling a quiz needs no `rand` dependency.
struct Rng(u64);

impl Rng {
    fn new() -> Self {
        Self(RandomState::new().hash_one(0_u8) | 1)
    }

    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::WordDetails;

    fn phrase(id: u32, source: &str, translation: &str) -> HistoryEntry {
        HistoryEntry {
            id,
            source_text: source.into(),
            translated_text: translation.into(),
            source_lang: "en".into(),
            target_lang: "uk".into(),
            created_at: String::new(),
            marked_for_export: false,
            word: None,
        }
    }

    fn word(id: u32, source: &str, translation: &str, context: &str) -> HistoryEntry {
        HistoryEntry {
            word: Some(WordDetails {
                lemma: source.into(),
                meaning: format!("meaning of {source}"),
                examples: Vec::new(),
                context: context.into(),
            }),
            ..phrase(id, source, translation)
        }
    }

    fn history() -> Vec<HistoryEntry> {
        vec![
            phrase(
                1,
                "Keep an eye on the eastern gate.",
                "Стеж за східною брамою.",
            ),
            phrase(
                2,
                "The lantern flickered in the fog.",
                "Ліхтар мерехтів у тумані.",
            ),
            phrase(
                3,
                "Check the northern watchtower.",
                "Перевір північну вежу.",
            ),
            phrase(4, "The door is locked.", "Двері замкнені."),
            phrase(5, "the door is locked. ", "Двері зачинені."),
            phrase(6, ",  1–3", "1–3"),
            word(
                7,
                "flickered",
                "мерехтів",
                "The lantern flickered in the fog.",
            ),
            word(8, "Gate", "брама", "Keep an eye on the eastern gate."),
        ]
    }

    #[test]
    fn choice_offers_the_answer_among_four_distinct_options() {
        let round = build_round(history(), GameMode::Choice, &mut Rng(7));
        // The duplicate of "The door is locked." and the line without letters are dropped.
        assert_eq!(round.len(), 6);
        for question in &round {
            assert!(question.options.contains(&question.answer));
            let distinct: HashSet<_> = question.options.iter().map(|o| o.to_lowercase()).collect();
            assert_eq!(distinct.len(), OPTION_COUNT);
        }
    }

    #[test]
    fn cloze_hides_a_long_word_that_the_options_can_fill() {
        let round = build_round(history(), GameMode::Cloze, &mut Rng(11));
        assert!(!round.is_empty());
        for question in &round {
            assert!(question.options.contains(&question.answer));
            assert!(question.answer.chars().count() >= MIN_GAP_CHARS);
            let filled = question
                .prompt
                .replacen(GAP, &question.answer, 1)
                .to_lowercase();
            let source = history().into_iter().find(|entry| {
                let line = entry
                    .word
                    .as_ref()
                    .map_or(&entry.source_text, |w| &w.context);
                line.to_lowercase() == filled
            });
            assert!(source.is_some(), "{filled}");
        }
    }

    #[test]
    fn spelling_asks_only_for_explained_words_with_a_gap_in_their_line() {
        let mut round = build_round(history(), GameMode::Spelling, &mut Rng(3));
        round.sort_by(|a, b| a.answer.cmp(&b.answer));
        assert_eq!(
            round,
            [
                GameQuestion {
                    prompt: "брама".into(),
                    hint: Some(format!("Keep an eye on the eastern {GAP}.")),
                    options: Vec::new(),
                    answer: "Gate".into(),
                },
                GameQuestion {
                    prompt: "мерехтів".into(),
                    hint: Some(format!("The lantern {GAP} in the fog.")),
                    options: Vec::new(),
                    answer: "flickered".into(),
                },
            ]
        );
    }

    #[test]
    fn a_word_line_too_long_or_too_short_is_not_used_as_a_gap() {
        let long = format!("{} flickered.", "Very long line ".repeat(10));
        let entries = vec![
            word(1, "flickered", "мерехтів", &long),
            word(2, "Bin", "кошик", "Recycle Bin"),
        ];
        let cloze = build_round(entries.clone(), GameMode::Cloze, &mut Rng(3));
        assert!(cloze.is_empty());
        let spelling = build_round(entries, GameMode::Spelling, &mut Rng(3));
        assert!(
            spelling
                .iter()
                .all(|q| q.hint.as_deref() == Some(&format!("meaning of {}", q.answer)))
        );
        assert_eq!(spelling.len(), 2);
    }

    #[test]
    fn an_idiom_gap_offers_only_phrases_of_the_same_length() {
        let mut entries = history();
        entries.push(word(
            9,
            "hold your horses",
            "не поспішай",
            "Now hold your horses, friend.",
        ));
        // No other three-word candidates yet: too few options for the idiom.
        let round = build_round(entries.clone(), GameMode::Cloze, &mut Rng(5));
        assert!(round.iter().all(|q| q.answer != "hold your horses"));
        for (id, idiom) in [
            (10, "on the house"),
            (11, "break the ice"),
            (12, "in the fog"),
        ] {
            entries.push(word(
                id,
                idiom,
                "фраза",
                &format!("They said it was {idiom} today."),
            ));
        }
        let round = build_round(entries, GameMode::Cloze, &mut Rng(5));
        let idiom = round
            .iter()
            .find(|q| q.answer == "hold your horses")
            .expect("idiom question");
        assert!(
            idiom
                .options
                .iter()
                .all(|option| words(option).count() == 3)
        );
    }

    #[test]
    fn too_few_entries_give_an_empty_round() {
        let few = history().into_iter().take(3).collect();
        assert!(build_round(few, GameMode::Choice, &mut Rng(5)).is_empty());
    }
}
