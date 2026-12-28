//! aid-models — Which model files the system uses, and getting them safely.
//!
//! The list (`models.toml`) is part of the program, so nobody can point a
//! download somewhere else. A file only gets its real name in `/models` after its
//! contents match the checksum in the list.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const MANIFEST: &str = include_str!("../../../models.toml");
pub const FOLDER: &str = "/models";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Lean,
    Full,
}

impl Profile {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "lean" => Some(Self::Lean),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFile {
    pub name: String,
    /// What it is for, such as `chat` or `names`.
    pub role: String,
    pub profile: Profile,
    /// Its name in the models folder.
    pub file: String,
    /// Whether the download is an archive that becomes a folder.
    #[serde(default)]
    pub archive: bool,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub license: String,
}

#[derive(Deserialize)]
struct Manifest {
    models: Vec<ModelFile>,
}

/// Everything in the list, or only the files of one profile. `full` includes `lean`.
pub fn models(profile: Profile) -> Vec<ModelFile> {
    let manifest: Manifest = toml::from_str(MANIFEST).expect("models.toml is checked by the tests");
    manifest.models.into_iter().filter(|model| profile == Profile::Full || model.profile == Profile::Lean).collect()
}

/// Where the model for a role is, if it has been downloaded.
pub fn installed(folder: &Path, role: &str) -> Option<PathBuf> {
    let model = models(Profile::Full).into_iter().find(|model| model.role == role)?;
    Some(folder.join(model.file)).filter(|path| path.exists())
}

fn checksum(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            n => hash.update(&buffer[..n]),
        }
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Reads a downloaded model again and compares it with the list. An archive was
/// checked before it was unpacked, so only its presence can be confirmed.
pub fn verify(folder: &Path, model: &ModelFile) -> io::Result<bool> {
    let path = folder.join(&model.file);
    if !path.exists() {
        return Ok(false);
    }
    Ok(model.archive || checksum(&path)? == model.sha256)
}

/// Downloads a model unless it is there already. An interrupted download goes on
/// where it stopped.
pub fn fetch(folder: &Path, model: &ModelFile) -> io::Result<()> {
    let goal = folder.join(&model.file);
    if goal.exists() {
        return Ok(());
    }
    let part = folder.join(format!("{}.part", model.file));
    if fs::metadata(&part).map(|part| part.len()).unwrap_or(0) < model.size {
        let status = Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error", "--retry", "5", "--proto", "=https"])
            .args(["--continue-at", "-", "--output"])
            .arg(&part)
            .arg(&model.url)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("{} could not be downloaded", model.name)));
        }
    }
    if checksum(&part)? != model.sha256 {
        fs::remove_file(&part)?;
        return Err(io::Error::other(format!("{}: the download is damaged and was deleted", model.name)));
    }
    if model.archive {
        unpack(folder, model, &part)?;
        return fs::remove_file(&part);
    }
    fs::set_permissions(&part, fs::Permissions::from_mode(0o644))?;
    fs::rename(&part, &goal)
}

/// The archive holds one folder with the model's name. It is unpacked beside its
/// final place, so a half-unpacked model is never used.
fn unpack(folder: &Path, model: &ModelFile, archive: &Path) -> io::Result<()> {
    let unpacked = folder.join(format!("{}.unpacking", model.file));
    if unpacked.exists() {
        fs::remove_dir_all(&unpacked)?;
    }
    fs::create_dir(&unpacked)?;
    let status = Command::new("tar")
        .args(["--extract", "--no-same-owner", "--no-same-permissions", "--file"])
        .arg(archive)
        .arg("--directory")
        .arg(&unpacked)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("{} could not be unpacked", model.name)));
    }
    fs::rename(unpacked.join(&model.file), folder.join(&model.file))?;
    fs::remove_dir_all(&unpacked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_is_pinned() {
        let all = models(Profile::Full);
        for model in &all {
            assert!(model.url.starts_with("https://"), "{}", model.name);
            assert!(model.sha256.len() == 64 && model.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", model.name);
            assert!(!model.file.contains('/') && model.size > 0, "{}", model.name);
            // Hugging Face addresses must name a revision, not a branch.
            if let Some((_, rest)) = model.url.split_once("/resolve/") {
                assert_eq!(rest.split('/').next().unwrap().len(), 40, "{}", model.name);
            }
        }
        let mut roles: Vec<_> = all.iter().map(|model| &model.role).collect();
        roles.sort();
        roles.dedup();
        assert_eq!(roles.len(), all.len());
        assert!(models(Profile::Lean).len() < all.len());
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("aid-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn model(sha256: &str, archive: bool) -> ModelFile {
        ModelFile {
            name: "Test".into(),
            role: "test".into(),
            profile: Profile::Lean,
            file: "voice".into(),
            archive,
            url: "https://nowhere.invalid/".into(),
            sha256: sha256.into(),
            size: 1,
            license: "MIT".into(),
        }
    }

    #[test]
    fn a_damaged_download_is_deleted() {
        let folder = folder("damaged");
        fs::write(folder.join("voice.part"), "abd").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(fetch(&folder, &model(abc, false)).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        fs::write(folder.join("voice.part"), "abc").unwrap();
        fetch(&folder, &model(abc, false)).unwrap();
        assert!(verify(&folder, &model(abc, false)).unwrap());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_archive_becomes_a_folder() {
        let folder = folder("archive");
        fs::create_dir(folder.join("voice")).unwrap();
        fs::write(folder.join("voice/model.onnx"), "x").unwrap();
        let status = Command::new("tar")
            .args(["--create", "--file", "voice.part", "voice"])
            .current_dir(&folder)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_dir_all(folder.join("voice")).unwrap();
        let model = model(&checksum(&folder.join("voice.part")).unwrap(), true);
        fetch(&folder, &model).unwrap();
        assert_eq!(fs::read_to_string(folder.join("voice/model.onnx")).unwrap(), "x");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
