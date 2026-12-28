//! aid-names — Finds the names of people, places and organisations in a text,
//! with a small model on the processor (about 100 MB of memory while in use).
//!
//! The model reads English best. What it finds is a guess, so the privacy filter
//! only uses it for names; numbers and addresses have rules of their own.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use rustguard::{Category, Span};

/// What the model answers for each piece of a word, in its own order.
const LABELS: [Option<Category>; 9] = [
    None,
    Some(Category::Person),
    Some(Category::Person),
    Some(Category::Organisation),
    Some(Category::Organisation),
    Some(Category::Place),
    Some(Category::Place),
    None, // nationalities, events and the like
    None,
];
/// The odd labels start a name, the even ones continue it.
fn starts_name(label: usize) -> bool {
    label % 2 == 1
}

/// The model reads at most 512 pieces at once; shorter parts are faster.
const MAX_PIECES: usize = 254;
const SURE_ENOUGH: f32 = 0.6;
/// Every turn sends the whole conversation again, so answers are kept.
const KEPT_ANSWERS: usize = 256;

pub struct NameFinder {
    session: Session,
    vocabulary: Vocabulary,
    kept: HashMap<String, Vec<Span>>,
    // Outlives the session, which is why it comes last.
    _environment: Environment,
}

impl NameFinder {
    /// `runtime` is ONNX Runtime's library file.
    pub fn load(runtime: &Path, model: &Path, vocabulary: &Path) -> io::Result<Self> {
        let failed = |error: &dyn std::fmt::Display| io::Error::other(format!("the name finder did not start: {error}"));
        let environment = ort::init_from(runtime)
            .map_err(|error| failed(&error))?
            .with_telemetry(false)
            .build()
            .map_err(|error| failed(&error))?;
        let session = Session::builder(&environment)
            .and_then(|builder| Ok(builder.with_intra_threads(4)?))
            .and_then(|mut builder| builder.commit_from_file(model))
            .map_err(|error| failed(&error))?;
        let vocabulary = Vocabulary::new(&std::fs::read_to_string(vocabulary)?)?;
        Ok(Self { session, vocabulary, kept: HashMap::new(), _environment: environment })
    }

    pub fn find(&mut self, text: &str) -> io::Result<Vec<Span>> {
        if let Some(found) = self.kept.get(text) {
            return Ok(found.clone());
        }
        let mut found = Vec::new();
        let words = split(text);
        let mut rest = words.as_slice();
        while !rest.is_empty() {
            let (pieces, taken) = self.vocabulary.pieces(text, rest);
            let labels = self.label(&pieces).map_err(io::Error::other)?;
            found.extend(join(&rest[..taken], &pieces.first_of_word, &labels));
            rest = &rest[taken..];
        }
        if self.kept.len() >= KEPT_ANSWERS {
            self.kept.clear();
        }
        self.kept.insert(text.to_string(), found.clone());
        Ok(found)
    }

    /// The likeliest label for each piece, or 0 when the model is unsure.
    fn label(&mut self, pieces: &Pieces) -> ort::Result<Vec<usize>> {
        let count = pieces.ids.len();
        let ids = Tensor::from_array(([1, count], pieces.ids.clone()))?;
        let mask = Tensor::from_array(([1, count], vec![1i64; count]))?;
        let outputs = self.session.run(ort::inputs!["input_ids" => ids, "attention_mask" => mask])?;
        let (_, scores) = outputs[0].try_extract_tensor::<f32>()?;
        Ok(scores.chunks(LABELS.len()).map(likeliest).collect())
    }
}

fn likeliest(scores: &[f32]) -> usize {
    let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0);
    let total: f32 = scores.iter().map(|score| (score - scores[best]).exp()).sum();
    if 1.0 / total >= SURE_ENOUGH { best } else { 0 }
}

/// Words and single punctuation marks, as the model was trained on.
fn split(text: &str) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices().chain([(text.len(), ' ')]) {
        let in_word = character.is_alphanumeric();
        if !in_word {
            if let Some(start) = start.take() {
                words.push((start, at));
            }
            if !character.is_whitespace() && !character.is_control() {
                words.push((at, at + character.len_utf8()));
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    words
}

struct Pieces {
    ids: Vec<i64>,
    /// Where each word's first piece is in `ids`.
    first_of_word: Vec<usize>,
}

struct Vocabulary {
    ids: HashMap<String, i64>,
    begin: i64,
    end: i64,
    unknown: i64,
}

impl Vocabulary {
    fn new(lines: &str) -> io::Result<Self> {
        let ids: HashMap<String, i64> = lines.lines().zip(0..).map(|(piece, id)| (piece.to_string(), id)).collect();
        let special = |name: &str| ids.get(name).copied().ok_or_else(|| io::Error::other("not a word list"));
        Ok(Self { begin: special("[CLS]")?, end: special("[SEP]")?, unknown: special("[UNK]")?, ids })
    }

    /// As many words as fit, and how many that were.
    fn pieces(&self, text: &str, words: &[(usize, usize)]) -> (Pieces, usize) {
        let mut pieces = Pieces { ids: vec![self.begin], first_of_word: Vec::new() };
        for (start, end) in words {
            let word = self.word(&text[*start..*end]);
            if pieces.ids.len() + word.len() > MAX_PIECES && !pieces.first_of_word.is_empty() {
                break;
            }
            pieces.first_of_word.push(pieces.ids.len());
            pieces.ids.extend(word);
        }
        pieces.ids.push(self.end);
        let taken = pieces.first_of_word.len();
        (pieces, taken)
    }

    /// The longest known pieces from left to right; "##" marks one inside a word.
    fn word(&self, word: &str) -> Vec<i64> {
        let mut pieces = Vec::new();
        let mut start = 0;
        while start < word.len() {
            let prefix = if start == 0 { "" } else { "##" };
            let ends = word.char_indices().map(|(at, c)| at + c.len_utf8()).filter(|end| *end > start);
            let longest = ends.rev().find_map(|end| {
                self.ids.get(&format!("{prefix}{}", &word[start..end])).map(|id| (end, *id))
            });
            match longest {
                Some((end, id)) if word.len() <= 200 => {
                    pieces.push(id);
                    start = end;
                }
                _ => return vec![self.unknown],
            }
        }
        pieces
    }
}

/// Puts the words of one name together.
fn join(words: &[(usize, usize)], first_of_word: &[usize], labels: &[usize]) -> Vec<Span> {
    let mut found: Vec<Span> = Vec::new();
    let mut before: Option<Category> = None;
    for ((start, end), piece) in words.iter().zip(first_of_word) {
        let label = labels.get(*piece).copied().unwrap_or(0);
        let category = LABELS[label];
        if let Some(category) = category {
            match found.last_mut() {
                Some(last) if before == Some(category) && !starts_name(label) => last.1 = *end,
                _ => found.push((*start, *end, category)),
            }
        }
        before = category;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nCall\nPri\n##ya\nSharma\n,\nin\nPune";

    #[test]
    fn splits_words_into_known_pieces() {
        let vocabulary = Vocabulary::new(WORDS).unwrap();
        let text = "Call Priya, नमस्ते";
        let words = split(text);
        assert_eq!(&text[words[1].0..words[1].1], "Priya");
        let (pieces, taken) = vocabulary.pieces(text, &words);
        assert_eq!(taken, words.len());
        assert_eq!(pieces.ids[..6], [2, 4, 5, 6, 8, 1]);
        assert_eq!(pieces.first_of_word[..4], [1, 2, 4, 5]);
        assert!(Vocabulary::new("a\nb").is_err());
    }

    #[test]
    fn long_texts_are_read_in_parts() {
        let vocabulary = Vocabulary::new(WORDS).unwrap();
        let text = "Priya ".repeat(200);
        let words = split(&text);
        let (pieces, taken) = vocabulary.pieces(&text, &words);
        assert!(pieces.ids.len() <= MAX_PIECES + 1 && taken < words.len());
        let long = "x".repeat(5000);
        assert_eq!(vocabulary.pieces(&long, &split(&long)).1, 1);
    }

    #[test]
    fn joins_first_and_last_names() {
        let text = "Call Priya Sharma, Anna in Pune";
        let words = split(text);
        // Call | Priya | Sharma | , | Anna | in | Pune
        let labels = [0, 0, 1, 2, 0, 1, 0, 5, 0];
        let first: Vec<usize> = (1..=words.len()).collect();
        let names: Vec<_> =
            join(&words, &first, &labels).iter().map(|(start, end, kind)| (&text[*start..*end], *kind)).collect();
        assert_eq!(
            names,
            [("Priya Sharma", Category::Person), ("Anna", Category::Person), ("Pune", Category::Place)]
        );
        assert_eq!(likeliest(&[0.0, 5.0, 0.0]), 1);
        assert_eq!(likeliest(&[1.0, 1.1, 1.0]), 0);
    }
}
