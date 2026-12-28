//! aid-voice — Push to talk: records while the person speaks, turns it into text,
//! and reads replies aloud. Everything runs on the processor of this computer.
//!
//! The recording stays in this program's memory and is gone once it is text. The
//! sound of a reply is a file in RAM for as long as it plays.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// What the speech model wants: 16,000 samples a second, two bytes each.
const RATE: u32 = 16_000;
const LONGEST_RECORDING: usize = 120 * RATE as usize * 2;
/// Whether the microphone gave more than silence is for the model to decide; less
/// than a third of a second is a slip of the finger.
const SHORTEST_RECORDING: usize = RATE as usize * 2 / 3;

/// Whether every model for talking has been downloaded.
pub fn is_installed(models: &Path) -> bool {
    ["listen", "vad", "speak"].iter().all(|role| aid_models::installed(models, role).is_some())
}

/// The microphone, open from `start` until `finish`.
pub struct Recorder {
    program: Child,
    sound: Option<JoinHandle<Vec<u8>>>,
}

impl Recorder {
    pub fn start() -> io::Result<Self> {
        let mut program = Command::new("pw-record")
            .args(["--raw", "--rate", &RATE.to_string(), "--channels", "1", "--format", "s16", "-"])
            .stdout(Stdio::piped())
            .spawn()?;
        let output = program.stdout.take().expect("piped");
        let sound = std::thread::spawn(move || {
            let mut sound = Vec::new();
            let _ = output.take(LONGEST_RECORDING as u64).read_to_end(&mut sound);
            sound
        });
        Ok(Self { program, sound: Some(sound) })
    }

    /// Closes the microphone and gives back what it heard.
    fn finish(mut self) -> Vec<u8> {
        self.stop();
        self.sound.take().and_then(|sound| sound.join().ok()).unwrap_or_default()
    }

    fn stop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }

    /// What was said, or an explanation for the person.
    pub fn into_text(self, models: &Path) -> io::Result<String> {
        let sound = self.finish();
        if sound.len() < SHORTEST_RECORDING {
            return Err(io::Error::other("Nothing was recorded. Check the microphone in Settings."));
        }
        let missing = || io::Error::other("The speech model is not downloaded.");
        let listen = aid_models::installed(models, "listen").ok_or_else(missing)?;
        let vad = aid_models::installed(models, "vad").ok_or_else(missing)?;
        let mut whisper = Command::new("whisper-cli")
            .args(["--no-prints", "--no-timestamps", "--threads", "6", "--no-gpu", "--vad", "--vad-model"])
            .arg(vad)
            .arg("--model")
            .arg(listen)
            // Reading from a pipe, it only prints the text when asked for a text file.
            .args(["--file", "-", "--output-txt"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        whisper.stdin.take().expect("piped").write_all(&wave(&sound))?;
        let output = whisper.wait_with_output()?;
        if !output.status.success() {
            return Err(io::Error::other("The recording could not be turned into text."));
        }
        match clean_transcript(&String::from_utf8_lossy(&output.stdout)) {
            text if text.is_empty() => Err(io::Error::other("Nothing was heard. Try again, a little louder.")),
            text => Ok(text),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Puts the header of a WAV file before raw sound.
fn wave(sound: &[u8]) -> Vec<u8> {
    let size = sound.len() as u32;
    let mut wave = Vec::with_capacity(sound.len() + 44);
    wave.extend(b"RIFF");
    wave.extend((size + 36).to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend(1u16.to_le_bytes()); // plain samples
    wave.extend(1u16.to_le_bytes()); // one channel
    wave.extend(RATE.to_le_bytes());
    wave.extend((RATE * 2).to_le_bytes());
    wave.extend(2u16.to_le_bytes());
    wave.extend(16u16.to_le_bytes());
    wave.extend(b"data");
    wave.extend(size.to_le_bytes());
    wave.extend(sound);
    wave
}

/// The model writes things like "[BLANK_AUDIO]" and "(wind blowing)" for noise.
fn clean_transcript(text: &str) -> String {
    let mut kept = String::new();
    let mut inside = None;
    for character in text.chars() {
        match (inside, character) {
            (None, '[') => inside = Some(']'),
            (None, '(') => inside = Some(')'),
            (None, other) => kept.push(other),
            (Some(end), other) if other == end => inside = None,
            _ => {}
        }
    }
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads sentences aloud, one after the other. While one is playing, the next is
/// already being prepared, so there is no gap.
pub struct Speaker {
    sentences: Sender<(u64, String)>,
    /// Goes up when the person wants quiet; older sentences are then skipped.
    turn: Arc<AtomicU64>,
    playing: Arc<Mutex<Option<Child>>>,
}

impl Speaker {
    pub fn new(models: PathBuf, scratch: PathBuf) -> Self {
        let (sentences, waiting) = channel::<(u64, String)>();
        let (sounds, ready) = sync_channel::<(u64, PathBuf)>(1);
        let turn = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(Mutex::new(None));
        let now = turn.clone();
        std::thread::spawn(move || {
            for (number, (of_turn, sentence)) in waiting.into_iter().enumerate() {
                if of_turn != now.load(Ordering::SeqCst) {
                    continue;
                }
                let file = scratch.join(format!("a1990-voice-{number}.wav"));
                match synthesise(&models, on_battery(), &sentence, &file) {
                    Ok(()) if sounds.send((of_turn, file)).is_err() => return,
                    Ok(()) => {}
                    Err(error) => eprintln!("voice: {error}"),
                }
            }
        });
        let (now, player) = (turn.clone(), playing.clone());
        std::thread::spawn(move || play_all(ready, &now, &player));
        Self { sentences, turn, playing }
    }

    pub fn say(&self, text: &str) {
        let turn = self.turn.load(Ordering::SeqCst);
        for sentence in split_sentences(&speakable(text)) {
            let _ = self.sentences.send((turn, sentence));
        }
    }

    pub fn quiet(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        if let Some(playing) = self.playing.lock().unwrap().as_mut() {
            let _ = playing.kill();
        }
    }
}

fn play_all(ready: Receiver<(u64, PathBuf)>, turn: &AtomicU64, playing: &Mutex<Option<Child>>) {
    let failed = AtomicBool::new(false);
    for (of_turn, file) in ready {
        {
            let mut playing = playing.lock().unwrap();
            if of_turn == turn.load(Ordering::SeqCst) {
                match Command::new("pw-play").arg(&file).spawn() {
                    Ok(program) => *playing = Some(program),
                    Err(error) if !failed.swap(true, Ordering::SeqCst) => eprintln!("voice: {error}"),
                    Err(_) => {}
                }
            }
        }
        // Looks now and then instead of waiting, so that `quiet` can get in.
        while matches!(playing.lock().unwrap().as_mut().map(Child::try_wait), Some(Ok(None))) {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        *playing.lock().unwrap() = None;
        let _ = fs::remove_file(file);
    }
}

fn synthesise(models: &Path, saving: bool, sentence: &str, file: &Path) -> io::Result<()> {
    let light = aid_models::installed(models, "speak-battery").filter(|_| saving);
    let mut command = Command::new("sherpa-onnx-offline-tts");
    let argument = |name: &str, folder: &Path, file: &str| format!("--{name}={}", folder.join(file).display());
    if let Some(folder) = light {
        command.args([
            argument("vits-model", &folder, "en_US-lessac-low.onnx"),
            argument("vits-tokens", &folder, "tokens.txt"),
            argument("vits-data-dir", &folder, "espeak-ng-data"),
        ]);
    } else {
        let folder = aid_models::installed(models, "speak").ok_or_else(|| io::Error::other("no voice is downloaded"))?;
        command.args([
            argument("kokoro-model", &folder, "model.int8.onnx"),
            argument("kokoro-voices", &folder, "voices.bin"),
            argument("kokoro-tokens", &folder, "tokens.txt"),
            argument("kokoro-data-dir", &folder, "espeak-ng-data"),
        ]);
    }
    let output = command
        .arg("--num-threads=4")
        .arg(format!("--output-filename={}", file.display()))
        // A sentence never starts with a dash here, so it cannot be an option.
        .arg(sentence)
        .output()?;
    if output.status.success() && file.exists() {
        return Ok(());
    }
    Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_string()))
}

/// Whether the Mac runs on its battery, where the smaller voice saves power.
fn on_battery() -> bool {
    let Ok(supplies) = fs::read_dir("/sys/class/power_supply") else { return false };
    supplies
        .flatten()
        .filter_map(|supply| fs::read_to_string(supply.path().join("online")).ok())
        .any(|online| online.trim() == "0")
}

/// Leaves out what only makes sense on a screen.
fn speakable(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| !word.starts_with("http"))
        .map(|word| word.replace(['*', '#', '`', '_', '|', '<', '>'], ""))
        .map(|word| word.trim_start_matches('-').to_string())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits after the end of a sentence, but not inside "3.5" or "example.com".
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut sentence = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        sentence.push(character);
        let ends = matches!(character, '.' | '!' | '?' | ':' | ';') && characters.peek().is_none_or(|c| c.is_whitespace());
        if ends && sentence.trim().chars().count() > 3 {
            sentences.push(std::mem::take(&mut sentence).trim().to_string());
        }
    }
    if sentence.chars().any(char::is_alphanumeric) {
        sentences.push(sentence.trim().to_string());
    }
    sentences
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_where_a_reader_would_pause() {
        let sentences = split_sentences("Hello! It is 3.5 km to example.com. Done");
        assert_eq!(sentences, ["Hello!", "It is 3.5 km to example.com.", "Done"]);
        assert!(split_sentences(" . ").is_empty());
    }

    #[test]
    fn reads_no_markup_and_no_addresses() {
        assert_eq!(speakable("- **Paris**, see https://x.org/a\n# `code`"), "Paris, see code");
        assert_eq!(speakable("--output-filename=x"), "output-filename=x");
    }

    #[test]
    fn noise_is_no_text() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n (wind blowing) "), "");
        assert_eq!(clean_transcript(" What is\n the time? "), "What is the time?");
    }

    #[test]
    fn a_recording_becomes_a_wav_file() {
        let wave = wave(&[1, 2, 3, 4]);
        assert_eq!(wave.len(), 48);
        assert_eq!(&wave[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wave[40..44].try_into().unwrap()), 4);
    }
}
