//! aid-index — Search in the folders the person chose, by words and by meaning.
//!
//! Words are found with `tantivy`, meaning with `sqlite-vec` and a small
//! embedding model on the processor. Both rankings are merged.
//!
//! Security invariants:
//! - Only folders the person added are read, and never hidden files, keys or
//!   keyrings inside them.
//! - Everything stays in the person's own data folder.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::UNIX_EPOCH;

use rusqlite::{params, Connection, OptionalExtension};
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{Field, Schema, Value, FAST, INDEXED, STORED, TEXT};
use tantivy::{doc, Index, IndexWriter, TantivyDocument, Term};

/// About a paragraph or two: enough for an answer, small enough to be specific.
const PASSAGE_CHARS: usize = 900;
const MAX_FILE: u64 = 50 * 1024 * 1024;
const PLAIN: &[&str] = &["txt", "md", "org", "csv"];
const PARSED: &[&str] = &["pdf", "docx", "xlsx", "pptx", "png", "jpg", "jpeg", "tif", "tiff"];

/// Turns a file that is not plain text into text.
pub type Parse<'a> = dyn FnMut(&Path) -> io::Result<String> + 'a;
/// Turns passages into vectors; `None` when the embedding model is not there.
pub type Embed<'a> = dyn FnMut(&[String]) -> Option<Vec<Vec<f32>>> + 'a;

#[derive(Debug, Clone)]
pub struct IndexPaths {
    /// The chosen folders, one per line.
    pub folders: PathBuf,
    pub data: PathBuf,
}

impl IndexPaths {
    pub fn in_home(home: &Path) -> Self {
        Self {
            folders: home.join(".config/aid/folders"),
            data: home.join(".local/share/aid/index"),
        }
    }

    pub fn chosen(&self) -> Vec<PathBuf> {
        let text = fs::read_to_string(&self.folders).unwrap_or_default();
        text.lines().map(PathBuf::from).filter(|folder| folder.is_absolute()).collect()
    }

    pub fn choose(&self, folder: &Path) -> io::Result<()> {
        let name = folder.to_str().filter(|name| !name.contains('\n'));
        let name = name.ok_or_else(|| io::Error::other("This folder's name cannot be used."))?;
        if !folder.is_dir() || folder.parent().is_none() || is_private(folder) {
            return Err(io::Error::other("This folder cannot be searched."));
        }
        let mut chosen = self.chosen();
        if !chosen.iter().any(|other| other == folder) {
            chosen.push(name.into());
        }
        self.save(&chosen)
    }

    pub fn forget(&self, folder: &Path) -> io::Result<()> {
        let mut chosen = self.chosen();
        chosen.retain(|other| other != folder);
        self.save(&chosen)
    }

    fn save(&self, chosen: &[PathBuf]) -> io::Result<()> {
        fs::create_dir_all(self.folders.parent().expect("has a folder"))?;
        let lines: String = chosen.iter().map(|folder| format!("{}\n", folder.display())).collect();
        fs::write(&self.folders, lines)
    }
}

/// Hidden folders hold keys, passwords and app data, so nothing in them is read.
fn is_private(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
        || matches!(
            path.extension().and_then(|kind| kind.to_str()),
            Some("kdbx" | "pem" | "key" | "gpg" | "age" | "p12" | "pfx")
        )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: usize,
    pub removed: usize,
    pub unreadable: usize,
}

pub struct LocalIndex {
    db: Connection,
    words: Index,
    passage: Field,
    text: Field,
}

fn wrong(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::other(error)
}

impl LocalIndex {
    pub fn open(data: &Path) -> io::Result<Self> {
        static VECTORS: Once = Once::new();
        VECTORS.call_once(|| {
            // SAFETY: this is the entry point sqlite-vec documents for static linking;
            // the signature is the one SQLite expects of an extension.
            #[allow(clippy::missing_transmute_annotations)]
            unsafe {
                rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
                    sqlite_vec::sqlite3_vec_init as *const (),
                )));
            }
        });
        let words_folder = data.join("words");
        fs::create_dir_all(&words_folder)?;
        let db = Connection::open(data.join("passages.db")).map_err(wrong)?;
        db.busy_timeout(std::time::Duration::from_secs(10)).map_err(wrong)?;
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS files (
                 id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, version TEXT NOT NULL
             ) STRICT;
             CREATE TABLE IF NOT EXISTS passages (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
                 text TEXT NOT NULL
             ) STRICT;
             CREATE INDEX IF NOT EXISTS passages_by_file ON passages(file);",
        )
        .map_err(wrong)?;

        let mut schema = Schema::builder();
        let passage = schema.add_u64_field("passage", INDEXED | STORED | FAST);
        let text = schema.add_text_field("text", TEXT);
        let folder = tantivy::directory::MmapDirectory::open(&words_folder).map_err(wrong)?;
        let words = Index::open_or_create(folder, schema.build()).map_err(wrong)?;
        Ok(Self { db, words, passage, text })
    }

    /// Reads new and changed files, and forgets those that are gone.
    pub fn update(&mut self, folders: &[PathBuf], parse: &mut Parse, embed: &mut Embed) -> io::Result<Changes> {
        let mut changes = Changes::default();
        let mut writer: IndexWriter = self.words.writer_with_num_threads(1, 30_000_000).map_err(wrong)?;

        let mut found = Vec::new();
        for folder in folders {
            // The chosen folder itself was checked when it was added.
            collect(folder, &mut found);
        }
        let present: HashSet<&PathBuf> = found.iter().map(|(path, _)| path).collect();

        let mut known = HashMap::new();
        {
            let mut query = self.db.prepare("SELECT path, version FROM files").map_err(wrong)?;
            let rows = query
                .query_map([], |row| Ok((PathBuf::from(row.get::<_, String>(0)?), row.get::<_, String>(1)?)))
                .map_err(wrong)?;
            for row in rows {
                let (path, version) = row.map_err(wrong)?;
                known.insert(path, version);
            }
        }
        for path in known.keys().filter(|path| !present.contains(path)) {
            self.forget(&mut writer, path)?;
            changes.removed += 1;
        }

        for (path, version) in &found {
            if known.get(path) == Some(version) {
                continue;
            }
            let Some(name) = path.to_str() else { continue };
            let text = if has_kind(path, PLAIN) {
                fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            } else {
                parse(path)
            };
            // Remembered even when unreadable, so a broken file is not retried for ever.
            let text = text.unwrap_or_else(|_| {
                changes.unreadable += 1;
                String::new()
            });
            let passages = split(&text);
            let vectors = if passages.is_empty() { None } else { embed(&passages) };

            self.forget(&mut writer, path)?;
            self.db
                .execute("INSERT INTO files (path, version) VALUES (?1, ?2)", params![name, version])
                .map_err(wrong)?;
            let file = self.db.last_insert_rowid();
            for (number, text) in passages.iter().enumerate() {
                self.db
                    .execute("INSERT INTO passages (file, text) VALUES (?1, ?2)", params![file, text])
                    .map_err(wrong)?;
                let id = self.db.last_insert_rowid();
                writer.add_document(doc!(self.passage => id as u64, self.text => text.as_str())).map_err(wrong)?;
                if let Some(vector) = vectors.as_ref().and_then(|vectors| vectors.get(number)) {
                    self.add_vector(id, vector)?;
                }
            }
            changes.added += 1;
        }
        writer.commit().map_err(wrong)?;
        Ok(changes)
    }

    fn forget(&self, writer: &mut IndexWriter, path: &Path) -> io::Result<()> {
        let name = path.to_string_lossy();
        let mut query = self
            .db
            .prepare("SELECT p.id FROM passages p JOIN files f ON f.id = p.file WHERE f.path = ?1")
            .map_err(wrong)?;
        let ids: Vec<i64> = query
            .query_map([&name], |row| row.get(0))
            .and_then(Iterator::collect)
            .map_err(wrong)?;
        for id in ids {
            writer.delete_term(Term::from_field_u64(self.passage, id as u64));
            if self.vector_size()?.is_some() {
                self.db.execute("DELETE FROM vectors WHERE rowid = ?1", [id]).map_err(wrong)?;
            }
        }
        self.db.execute("DELETE FROM files WHERE path = ?1", [&name]).map_err(wrong)?;
        Ok(())
    }

    /// The table for vectors is made once the embedding model's size is known.
    fn vector_size(&self) -> io::Result<Option<usize>> {
        self.db
            .query_row("SELECT sql FROM sqlite_master WHERE name = 'vectors'", [], |row| row.get::<_, String>(0))
            .optional()
            .map(|sql| sql.and_then(|sql| sql.split(['[', ']']).nth(1)?.parse().ok()))
            .map_err(wrong)
    }

    fn add_vector(&self, id: i64, vector: &[f32]) -> io::Result<()> {
        match self.vector_size()? {
            None => {
                let table = format!(
                    "CREATE VIRTUAL TABLE vectors USING vec0(embedding float[{}] distance_metric=cosine)",
                    vector.len()
                );
                self.db.execute_batch(&table).map_err(wrong)?;
            }
            Some(size) if size != vector.len() => return Ok(()),
            Some(_) => {}
        }
        self.db
            .execute("INSERT INTO vectors (rowid, embedding) VALUES (?1, ?2)", params![id, bytes(vector)])
            .map_err(wrong)?;
        Ok(())
    }

    /// The best passages for a question, at most two from the same file.
    pub fn search(&self, question: &str, vector: Option<&[f32]>, limit: usize) -> io::Result<Vec<Hit>> {
        const DEEP: usize = 30;
        // Each list gives 1/(60+place) points, so a passage high in both comes first.
        let mut points: HashMap<i64, f32> = HashMap::new();

        let searcher = self.words.reader().map_err(wrong)?.searcher();
        let mut parser = QueryParser::for_index(&self.words, vec![self.text]);
        parser.set_field_boost(self.text, 1.0);
        let (query, _) = parser.parse_query_lenient(question);
        let best = searcher.search(&query, &TopDocs::with_limit(DEEP).order_by_score()).map_err(wrong)?;
        for (place, (_, address)) in best.into_iter().enumerate() {
            let document: TantivyDocument = searcher.doc(address).map_err(wrong)?;
            if let Some(id) = document.get_first(self.passage).and_then(|id| id.as_u64()) {
                *points.entry(id as i64).or_default() += 1.0 / (60.0 + place as f32);
            }
        }

        if let Some(vector) = vector.filter(|vector| self.vector_size().ok().flatten() == Some(vector.len())) {
            let mut query = self
                .db
                .prepare("SELECT rowid FROM vectors WHERE embedding MATCH ?1 AND k = ?2 ORDER BY distance")
                .map_err(wrong)?;
            let rows = query
                .query_map(params![bytes(vector), DEEP as i64], |row| row.get::<_, i64>(0))
                .map_err(wrong)?;
            for (place, id) in rows.enumerate() {
                *points.entry(id.map_err(wrong)?).or_default() += 1.0 / (60.0 + place as f32);
            }
        }

        let mut ranked: Vec<(i64, f32)> = points.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut hits: Vec<Hit> = Vec::new();
        for (id, _) in ranked {
            let hit = self
                .db
                .query_row(
                    "SELECT f.path, p.text FROM passages p JOIN files f ON f.id = p.file WHERE p.id = ?1",
                    [id],
                    |row| Ok(Hit { path: PathBuf::from(row.get::<_, String>(0)?), text: row.get(1)? }),
                )
                .optional()
                .map_err(wrong)?;
            let Some(hit) = hit else { continue };
            if hits.iter().filter(|other| other.path == hit.path).count() < 2 {
                hits.push(hit);
            }
            if hits.len() == limit {
                break;
            }
        }
        Ok(hits)
    }
}

fn bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|number| number.to_le_bytes()).collect()
}

fn has_kind(path: &Path, kinds: &[&str]) -> bool {
    path.extension()
        .and_then(|kind| kind.to_str())
        .is_some_and(|kind| kinds.contains(&kind.to_ascii_lowercase().as_str()))
}

/// Links are not followed, so a folder cannot lead out of itself.
fn collect(folder: &Path, found: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = PathBuf::from(entry.file_name());
        let Ok(kind) = entry.file_type() else { continue };
        if is_private(&name) {
            continue;
        }
        if kind.is_dir() {
            collect(&path, found);
        } else if kind.is_file() && (has_kind(&path, PLAIN) || has_kind(&path, PARSED)) {
            let Ok(about) = entry.metadata() else { continue };
            if about.len() > MAX_FILE {
                continue;
            }
            let changed = about.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            found.push((path, format!("{}-{}", about.len(), changed.unwrap_or_default().as_millis())));
        }
    }
}

/// Cuts text into passages at line ends, and inside a line only when it is long.
fn split(text: &str) -> Vec<String> {
    let mut passages = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for line in text.lines() {
        let mut words: Vec<&str> = Vec::new();
        words.extend(line.split_inclusive(' '));
        if length > 0 && length + line.chars().count() > PASSAGE_CHARS {
            passages.push(std::mem::take(&mut current));
            length = 0;
        }
        for word in words {
            let size = word.chars().count();
            if length > 0 && length + size > PASSAGE_CHARS {
                passages.push(std::mem::take(&mut current));
                length = 0;
            }
            current.push_str(word);
            length += size;
        }
        if length > 0 {
            current.push('\n');
        }
    }
    passages.push(current);
    passages.iter().map(|passage| passage.trim().to_string()).filter(|passage| !passage.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir().join(format!("aid-index-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(home.join("Documents/.secret")).unwrap();
            Self(home)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join("Documents").join(name), text).unwrap();
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A stand-in for the embedding model: knows that cars and vehicles are alike.
    fn meaning(texts: &[String]) -> Option<Vec<Vec<f32>>> {
        let about = |text: &str, words: &[&str]| words.iter().any(|word| text.to_lowercase().contains(word)) as u8 as f32;
        Some(texts.iter().map(|text| vec![about(text, &["car", "vehicle"]), about(text, &["rent"]), 0.1]).collect())
    }

    fn names(hits: &[Hit]) -> Vec<String> {
        hits.iter().map(|hit| hit.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn finds_words_and_meaning_and_follows_changes() {
        let home = Home::new("search");
        home.write("flat.md", "The rent is 900 euros, due on the first.");
        home.write("garage.txt", "The vehicle needs new tyres.");
        home.write("scan.pdf", "%PDF");
        home.write("broken.pdf", "%PDF");
        home.write(".secret/diary.txt", "rent rent rent");
        home.write("passwords.kdbx", "rent");

        let paths = IndexPaths::in_home(&home.0);
        assert!(paths.choose(&home.0.join("Documents/.secret")).is_err());
        assert!(paths.choose(Path::new("/")).is_err());
        paths.choose(&home.0.join("Documents")).unwrap();
        paths.choose(&home.0.join("Documents")).unwrap();
        assert_eq!(paths.chosen().len(), 1);

        let mut parse = |path: &Path| match path.ends_with("scan.pdf") {
            true => Ok("Invoice 42 for the bicycle".to_string()),
            false => Err(io::Error::other("broken")),
        };
        let mut index = LocalIndex::open(&paths.data).unwrap();
        let changes = index.update(&paths.chosen(), &mut parse, &mut meaning).unwrap();
        assert_eq!(changes, Changes { added: 4, removed: 0, unreadable: 1 });

        assert_eq!(names(&index.search("invoice bicycle", None, 5).unwrap()), ["scan.pdf"]);
        let car = meaning(&["car".to_string()]).unwrap().remove(0);
        assert_eq!(names(&index.search("car", Some(&car), 1).unwrap()), ["garage.txt"]);
        assert_eq!(names(&index.search("rent", None, 5).unwrap()), ["flat.md"]);
        // Odd input is searched for, not obeyed.
        index.search("\"rent AND (", None, 5).unwrap();

        assert_eq!(index.update(&paths.chosen(), &mut parse, &mut meaning).unwrap(), Changes::default());
        fs::remove_file(home.0.join("Documents/flat.md")).unwrap();
        home.write("garage.txt", "The boat is in the harbour.");
        let changes = index.update(&paths.chosen(), &mut parse, &mut meaning).unwrap();
        assert_eq!((changes.added, changes.removed), (1, 1));
        assert!(index.search("rent", None, 5).unwrap().is_empty());
        assert_eq!(names(&index.search("harbour", None, 5).unwrap()), ["garage.txt"]);

        paths.forget(&home.0.join("Documents")).unwrap();
        index.update(&paths.chosen(), &mut parse, &mut meaning).unwrap();
        assert!(index.search("harbour", Some(&car), 5).unwrap().is_empty());
    }

    #[test]
    fn cuts_long_text_without_losing_any() {
        let text = format!("{}\nshort\n{}", "wörd ".repeat(500), "x".repeat(2000));
        let passages = split(&text);
        assert!(passages.len() >= 4);
        let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
        assert_eq!(passages.iter().map(|passage| letters(passage)).sum::<usize>(), letters(&text));
        assert!(split(" \n ").is_empty());
    }
}
