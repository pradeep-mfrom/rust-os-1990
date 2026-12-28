//! aid-guard — The privacy filter as one person has set it up: what it hides, the
//! record of what it did, and the encrypted list of replacements, so that
//! `[PERSON_003]` stays the same person tomorrow.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use age::secrecy::ExposeSecret;
use age::pq::Identity;
use aid_names::NameFinder;
use rustguard::vault_file::{write_encrypted_blob, VaultFilePolicy};
use rustguard::{Action, Category, Finder, PrivacyGateway, PrivacyMode, Rules};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The record starts again beyond this; the previous one is kept beside it.
const MAX_RECORD: u64 = 1024 * 1024;
const MONTH: u64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Maximum,
    #[default]
    Balanced,
    Custom,
}

/// What the person chose, as the settings file and the window know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    mode: Mode,
    /// For `custom`: names from `Category::HIDEABLE`.
    hidden: Vec<String>,
    words: Vec<String>,
}

impl Settings {
    fn rules(&self) -> Rules {
        Rules {
            mode: match self.mode {
                Mode::Maximum => PrivacyMode::Maximum,
                Mode::Balanced => PrivacyMode::Balanced,
                Mode::Custom => PrivacyMode::Custom,
            },
            hidden: Category::HIDEABLE
                .iter()
                .filter(|(_, name)| self.hidden.iter().any(|hidden| hidden == name))
                .map(|(category, _)| *category)
                .collect(),
            words: self.words.iter().map(|word| word.trim().to_string()).filter(|word| !word.is_empty()).collect(),
        }
    }
}

/// Where the key for the list of replacements is kept.
pub trait Keyring: Send + Sync {
    fn read(&self) -> io::Result<Option<String>>;
    fn write(&self, key: &str) -> io::Result<()>;
}

/// The person's own keyring, which their login password unlocks.
pub struct SecretService;

const KEY_NAME: [&str; 4] = ["service", "a1990-privacy", "kind", "replacements"];

impl Keyring for SecretService {
    fn read(&self) -> io::Result<Option<String>> {
        let output = Command::new("secret-tool").arg("lookup").args(KEY_NAME).output()?;
        let key = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(Some(key).filter(|key| !key.is_empty()))
    }

    fn write(&self, key: &str) -> io::Result<()> {
        let mut child = Command::new("secret-tool")
            .args(["store", "--label=Privacy filter of the assistant"])
            .args(KEY_NAME)
            .stdin(Stdio::piped())
            .spawn()?;
        child.stdin.take().expect("piped").write_all(key.as_bytes())?;
        match child.wait()?.success() {
            true => Ok(()),
            false => Err(io::Error::other("the keyring did not take the key")),
        }
    }
}

pub struct Guard {
    settings: PathBuf,
    data: PathBuf,
    keyring: Box<dyn Keyring>,
}

impl Guard {
    pub fn in_home(home: &Path) -> Self {
        Self::with_keyring(home, Box::new(SecretService))
    }

    pub fn with_keyring(home: &Path, keyring: Box<dyn Keyring>) -> Self {
        Self {
            settings: home.join(".config/aid/privacy.json"),
            data: home.join(".local/share/aid/privacy"),
            keyring,
        }
    }

    fn record(&self) -> PathBuf {
        self.data.join("record.jsonl")
    }

    fn vault(&self) -> PathBuf {
        self.data.join("replacements.age")
    }

    /// The strictest settings when the file cannot be understood.
    pub fn settings(&self) -> Settings {
        match fs::read_to_string(&self.settings) {
            Ok(text) => serde_json::from_str(&text).unwrap_or(Settings { mode: Mode::Maximum, ..Settings::default() }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        if let Some(folder) = self.settings.parent() {
            fs::create_dir_all(folder)?;
        }
        let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
        let part = self.settings.with_extension("part");
        private_file(&part)?.write_all(text.as_bytes())?;
        fs::rename(part, &self.settings)
    }

    /// Whether the model that finds names has been downloaded.
    pub fn finds_names(&self) -> bool {
        names_files().is_some()
    }

    /// The filter with the person's settings and earlier replacements.
    pub fn open(&self) -> PrivacyGateway {
        let mut gateway = PrivacyGateway::new(PrivacyMode::Balanced);
        if let Some(finder) = name_finder() {
            gateway = gateway.with_finder(finder);
        }
        gateway.rules = self.settings().rules();
        if let Err(error) = self.load_vault(&mut gateway) {
            // Only the numbering starts again; nothing is shown that should not be.
            eprintln!("privacy: earlier replacements are not available: {error}");
        }
        gateway
    }

    pub fn apply(&self, settings: &Settings, gateway: &mut PrivacyGateway) -> io::Result<()> {
        self.save_settings(settings)?;
        gateway.rules = settings.rules();
        Ok(())
    }

    /// Keeps what happened since the last call.
    pub fn save(&self, gateway: &mut PrivacyGateway) -> io::Result<()> {
        let events = gateway.take_audit_log();
        if events.is_empty() {
            return Ok(());
        }
        self.create_folder()?;
        if fs::metadata(self.record()).is_ok_and(|record| record.len() > MAX_RECORD) {
            fs::rename(self.record(), self.data.join("record-before.jsonl"))?;
        }
        let mut lines = String::new();
        for event in &events {
            let action = match event.action {
                Action::Masked => "hidden",
                Action::Blocked => "refused",
                Action::RedactedInbound => "in_answer",
            };
            let kind = Category::HIDEABLE
                .iter()
                .find(|(category, _)| *category == event.category)
                .map_or(if event.category == Category::Own { "own_word" } else { "secret" }, |(_, name)| name);
            let line = json!({"time": now(), "to": "model on this computer", "kind": kind, "action": action,
                              "token": event.token});
            lines.push_str(&format!("{line}\n"));
        }
        OpenOptions::new().append(true).create(true).mode(0o600).open(self.record())?.write_all(lines.as_bytes())?;
        self.save_vault(gateway)
    }

    /// How often each kind was hidden or refused in the last 30 days.
    pub fn summary(&self) -> BTreeMap<String, u32> {
        #[derive(Deserialize)]
        struct Line {
            time: u64,
            kind: String,
        }
        let mut counts = BTreeMap::new();
        for file in [self.data.join("record-before.jsonl"), self.record()] {
            for line in fs::read_to_string(file).unwrap_or_default().lines() {
                if let Ok(line) = serde_json::from_str::<Line>(line) {
                    if line.time + MONTH > now() {
                        *counts.entry(line.kind).or_insert(0) += 1;
                    }
                }
            }
        }
        counts
    }

    /// Deletes the record and every replacement.
    pub fn forget(&self, gateway: &mut PrivacyGateway) -> io::Result<()> {
        gateway.take_audit_log();
        *gateway.vault_mut() = Default::default();
        match fs::remove_dir_all(&self.data) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn create_folder(&self) -> io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.data)
    }

    fn load_vault(&self, gateway: &mut PrivacyGateway) -> io::Result<()> {
        let Ok(sealed) = fs::read(self.vault()) else { return Ok(()) };
        let key = self.keyring.read()?.ok_or_else(|| io::Error::other("the keyring has no key for them"))?;
        let identity = Identity::from_str(&key).map_err(io::Error::other)?;
        let text = age::decrypt(&identity, &sealed).map_err(io::Error::other)?;
        let entries: Vec<(String, String)> = serde_json::from_slice(&text)?;
        for (token, raw) in entries {
            gateway.vault_mut().remember(&token, &raw);
        }
        Ok(())
    }

    fn save_vault(&self, gateway: &PrivacyGateway) -> io::Result<()> {
        let identity = match self.keyring.read()? {
            Some(key) => Identity::from_str(&key).map_err(io::Error::other)?,
            None => {
                let identity = Identity::generate();
                self.keyring.write(identity.to_string().expose_secret())?;
                identity
            }
        };
        let entries: Vec<(&str, &str)> = gateway.vault().entries().collect();
        let sealed = age::encrypt(&identity.to_public(), &serde_json::to_vec(&entries)?).map_err(io::Error::other)?;
        write_encrypted_blob(&self.vault(), &sealed, &VaultFilePolicy::default())
    }
}

fn private_file(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn names_files() -> Option<(PathBuf, PathBuf)> {
    let folder = Path::new(aid_models::FOLDER);
    Some((aid_models::installed(folder, "names")?, aid_models::installed(folder, "names-words")?))
}

/// Loads the model for names at the first text. If it is installed but fails, the
/// whole text counts as a name, so nothing slips through unseen.
fn name_finder() -> Option<Finder> {
    let (model, words) = names_files()?;
    let runtime = std::env::var_os("ORT_DYLIB_PATH")?;
    let mut finder: Option<NameFinder> = None;
    Some(Box::new(move |text| {
        if finder.is_none() {
            match NameFinder::load(Path::new(&runtime), &model, &words) {
                Ok(loaded) => finder = Some(loaded),
                Err(error) => eprintln!("privacy: {error}"),
            }
        }
        let found = match &mut finder {
            Some(finder) => finder.find(text),
            None => Err(io::Error::other("no name finder")),
        };
        found.unwrap_or_else(|error| {
            eprintln!("privacy: {error}");
            vec![(0, text.len(), Category::Person)]
        })
    }))
}

/// Shows the record on the command line, newest last.
pub fn print_record(guard: &Guard, out: &mut dyn Write) -> io::Result<()> {
    let mut text = String::new();
    if let Ok(mut file) = fs::File::open(guard.record()) {
        file.read_to_string(&mut text)?;
    }
    out.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct TestKeyring(Arc<Mutex<Option<String>>>);

    impl Keyring for TestKeyring {
        fn read(&self) -> io::Result<Option<String>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write(&self, key: &str) -> io::Result<()> {
            *self.0.lock().unwrap() = Some(key.to_string());
            Ok(())
        }
    }

    fn home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("aid-guard-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        home
    }

    #[test]
    fn replacements_last_and_are_never_readable_on_disk() {
        let home = home("vault");
        let keyring = TestKeyring::default();
        let guard = Guard::with_keyring(&home, Box::new(keyring.clone()));
        let mut gateway = guard.open();
        gateway.inspect_outbound("a@example.com and b@example.com, key sk-testFAKEKEY0000111122223333");
        guard.save(&mut gateway).unwrap();
        for file in fs::read_dir(home.join(".local/share/aid/privacy")).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("example.com") && !text.contains("FAKEKEY"));
        }
        assert_eq!(guard.summary(), BTreeMap::from([("email".into(), 2), ("secret".into(), 1)]));

        let mut later = guard.open();
        assert_eq!(later.inspect_outbound("b@example.com").text, "[EMAIL_002]");

        *keyring.0.lock().unwrap() = None;
        assert_eq!(guard.open().vault().len(), 0);
        guard.forget(&mut later).unwrap();
        assert!(guard.summary().is_empty() && later.vault().is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn unreadable_settings_mean_the_strictest() {
        let home = home("settings");
        let guard = Guard::with_keyring(&home, Box::new(TestKeyring::default()));
        assert_eq!(guard.open().rules.mode, PrivacyMode::Balanced);
        let chosen: Settings =
            serde_json::from_str(r#"{"mode":"custom","hidden":["phone","nonsense"],"words":[" Falcon ",""]}"#).unwrap();
        let mut gateway = guard.open();
        guard.apply(&chosen, &mut gateway).unwrap();
        assert_eq!(gateway.rules.hidden, [Category::Phone]);
        assert_eq!(guard.open().rules.words, ["Falcon"]);
        fs::write(&guard.settings, "{").unwrap();
        assert_eq!(guard.open().rules.mode, PrivacyMode::Maximum);
        fs::remove_dir_all(home).unwrap();
    }
}
