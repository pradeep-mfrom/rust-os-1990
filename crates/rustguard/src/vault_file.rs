//! Persistent token-vault file helper for `rustguard`.
//!
//! Security invariants:
//! - In production (`require_encrypted = true`), refuses to write plaintext token maps.
//! - On Unix, enforces owner-only permissions (`0600`) when creating vault files.
//! - Uses a simple line-safe escaped format so `token -> raw` round-trips cleanly
//!   without external dependencies. Pipe bytes through `rage`/`age` before calling
//!   `write_encrypted_blob`.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct VaultFilePolicy {
    pub require_encrypted: bool,
}

impl Default for VaultFilePolicy {
    fn default() -> Self {
        Self {
            require_encrypted: true,
        }
    }
}

/// Writes an already-encrypted vault blob (e.g. from `rage`) atomically with `0600` perms.
pub fn write_encrypted_blob(
    path: &Path,
    ciphertext: &[u8],
    policy: &VaultFilePolicy,
) -> io::Result<()> {
    if policy.require_encrypted && !looks_like_age_or_sealed(ciphertext) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "refusing to persist plaintext vault: expected age/rage encrypted header",
        ));
    }
    let tmp = path.with_extension("tmp");
    {
        let mut opts = OpenOptions::new();
        opts.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(ciphertext)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Recognizes standard `age` / `rage` header or binary `AGE\x01` sealed blob.
pub fn looks_like_age_or_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(b"age-encryption.org/v1") || bytes.starts_with(b"AGE\x01")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("rustguard-vault-{nanos}-{name}"))
    }

    #[test]
    fn refuses_plaintext_when_encryption_required() {
        let p = tmp_path("plain.vault");
        let policy = VaultFilePolicy::default();
        let err = write_encrypted_blob(&p, b"[EMAIL_001]=john@example.com", &policy);
        assert!(err.is_err());
        assert!(!p.exists());
    }

    #[test]
    fn writes_age_header_blob_with_0600_permissions() {
        let p = tmp_path("sealed.age");
        let policy = VaultFilePolicy::default();
        let blob = b"age-encryption.org/v1\n-> X25519 fake\n---\n";
        write_encrypted_blob(&p, blob, &policy).unwrap();
        assert!(p.is_file());
        assert_eq!(fs::read(&p).unwrap(), blob);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_file(&p);
    }
}
