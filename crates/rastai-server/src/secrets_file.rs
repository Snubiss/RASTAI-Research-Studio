//! `<config>/auth/secrets.enc`, the encrypted secret store, and its key `<config>/auth/secrets.key` (contracts 8.5,
//! layout rust-control-plane.md 8.3). The one file that calls ring (contracts 2.5): ChaCha20-Poly1305, constant-time
//! in software, so it is safe on a CPU without AES instructions.
//!
//! `secrets.enc` holds a 12-byte nonce, fresh on every write, then the sealed JSON
//! `{"format_version": 1, "secrets": {<account>: <value>}}` and its 16-byte tag. The key is 32 random bytes as 64
//! lowercase hex characters, created with the first write. Both files are written like `owner.token`: to
//! `<name>.tmp`, created 0600, synced, renamed over the file, the folder synced.
//!
//! Reading: either file with another mode is refused (`RRS-S4005`); one that can't be read, isn't a regular file, is
//! damaged or fails authentication is `RRS-S4006`, and so is a missing key beside an existing `secrets.enc`: a new
//! key would only hide the old secrets. Every `{reason}` of `RRS-S4006` is one of 8.5's fixed words (`io_error`,
//! `key_missing`, `damaged`, `authentication_failed`): a JSON error from serde can quote the text it choked on, which
//! may be a secret, so no library's message is ever kept.
//!
//! Writing: a failure is a write failure, never "can't be read": `RRS-S3002` for a full disk, `RRS-S3005` otherwise,
//! with a fixed phrase and the path. A store that would grow past what a read accepts is refused before anything is
//! written, so a write can never leave a file every later read refuses. A folder sync that fails after the rename is
//! logged, and the write, which landed, succeeds.
//!
//! The nonce and the key come from the operating system's random source through ring, on every platform. Writes are
//! serialized by the caller (secrets.rs holds its lock across each read and rewrite).

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use rastai_core::paths::{DataPaths, encrypted_secrets_path, secrets_key_path};
use rastai_diag::logger::log_warn;

use crate::auth_files::lowercase_hex;
use crate::error::ServerError;

/// The only `format_version` this daemon writes and reads.
const FORMAT_VERSION: u32 = 1;
const KEY_BYTES: usize = 32;
const KEY_TEXT_LENGTH: usize = KEY_BYTES * 2;
/// A key file is 64 characters and maybe a newline someone added; anything longer isn't a key.
const KEY_READ_LIMIT: u64 = KEY_TEXT_LENGTH as u64 + 2;
/// A secrets file past this is not one Rastai wrote; refusing it keeps a planted file from filling memory. A write
/// that would pass it is refused, so the daemon never writes a file it would then refuse to read.
pub const SECRETS_READ_LIMIT: u64 = 16 * 1024 * 1024;
const TEMPORARY_SUFFIX: &str = ".tmp";
#[cfg(unix)]
const PRIVATE_FILE_MODE: u32 = 0o600;
#[cfg(unix)]
const AUTH_FOLDER_MODE: u32 = 0o700;
#[cfg(unix)]
const PERMISSION_BITS: u32 = 0o7777;
/// The `{reason}` words of `RRS-S4006` (contracts 8.5), and the only text an error here carries.
pub const REASON_IO_ERROR: &str = "io_error";
pub const REASON_KEY_MISSING: &str = "key_missing";
pub const REASON_DAMAGED: &str = "damaged";
pub const REASON_AUTHENTICATION_FAILED: &str = "authentication_failed";
// What each read failure is, by the word 8.5 gives it. A file too short or too long, a key that isn't 64 hex
// characters, content that isn't Rastai's object, and something other than a regular file (a FIFO would block the
// read) are damaged.
const KEY_MISSING_REASON: &str = REASON_KEY_MISSING;
const KEY_DAMAGED_REASON: &str = REASON_DAMAGED;
const FILE_TOO_SHORT_REASON: &str = REASON_DAMAGED;
const DECRYPT_FAILED_REASON: &str = REASON_AUTHENTICATION_FAILED;
const CONTENT_DAMAGED_REASON: &str = REASON_DAMAGED;
const FILE_TOO_LONG_REASON: &str = REASON_DAMAGED;
const NOT_A_FILE_REASON: &str = REASON_DAMAGED;
const UNREADABLE_REASON: &str = REASON_IO_ERROR;
// The `{reason}` phrases of a write failure (`RRS-S3005`), fixed text so no library's message reaches it.
const WRITE_TOO_LARGE: &str = "the secret store would pass its 16 MiB limit, so nothing was saved";
const WRITE_FILE_FAILED: &str = "the file couldn't be written";
const WRITE_FOLDER_FAILED: &str = "the auth folder couldn't be created";
const WRITE_NO_RANDOM: &str = "the operating system's random source couldn't be read";
const WRITE_SEAL_FAILED: &str = "the secrets couldn't be sealed";
const FOLDER_SYNC_WARNING: &str = "a secret was saved, but its folder couldn't be synced";

/// The secrets `secrets.enc` holds, by account name. Printing it shows the names only, never a value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileSecrets {
    values: BTreeMap<String, String>,
}

impl FileSecrets {
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// The account names, sorted.
    pub fn names(&self) -> Vec<String> {
        self.values.keys().cloned().collect()
    }

    pub fn insert(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_string(), value.to_string());
    }

    /// True when the name was there.
    pub fn remove(&mut self, name: &str) -> bool {
        self.values.remove(name).is_some()
    }
}

impl fmt::Debug for FileSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileSecrets")
            .field("names", &self.names())
            .finish()
    }
}

/// The sealed JSON object, exactly as contracts 8.5 gives it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SealedContent {
    format_version: u32,
    secrets: BTreeMap<String, String>,
}

/// What `secrets.enc` holds; no file yet is an empty store.
pub fn read_file_secrets(paths: &DataPaths) -> Result<FileSecrets, ServerError> {
    let secrets_path = encrypted_secrets_path(paths);
    let Some(sealed) = read_private_file(&secrets_path, SECRETS_READ_LIMIT)? else {
        return Ok(FileSecrets::default());
    };
    let Some(key) = read_key(paths)? else {
        return Err(unusable(&secrets_path, KEY_MISSING_REASON));
    };
    let plain = open_sealed(&secrets_path, &key, sealed)?;
    let content: SealedContent =
        serde_json::from_slice(&plain).map_err(|_| unusable(&secrets_path, CONTENT_DAMAGED_REASON))?;
    if content.format_version != FORMAT_VERSION {
        return Err(unusable(&secrets_path, CONTENT_DAMAGED_REASON));
    }
    Ok(FileSecrets {
        values: content.secrets,
    })
}

/// Replaces `secrets.enc` with `secrets`, sealed under a fresh nonce. The key is created first when neither file
/// exists yet. The caller holds the store's lock and has just read the file, so no other write comes between.
pub fn write_file_secrets(paths: &DataPaths, secrets: &FileSecrets) -> Result<(), ServerError> {
    let secrets_path = encrypted_secrets_path(paths);
    check_existing_mode(&secrets_path)?;
    let content = SealedContent {
        format_version: FORMAT_VERSION,
        secrets: secrets.values.clone(),
    };
    let plain = serde_json::to_vec(&content).map_err(|_| not_written(&secrets_path, WRITE_SEAL_FAILED))?;
    let sealed_size = (NONCE_LEN + plain.len() + CHACHA20_POLY1305.tag_len()) as u64;
    if sealed_size > SECRETS_READ_LIMIT {
        return Err(not_written(&secrets_path, WRITE_TOO_LARGE));
    }
    let key = match read_key(paths)? {
        Some(key) => key,
        None if file_exists(&secrets_path)? => return Err(unusable(&secrets_path, KEY_MISSING_REASON)),
        None => create_key(paths)?,
    };
    let sealed = seal(&secrets_path, &key, plain)?;
    write_private_file(&secrets_path, &sealed)
}

/// The key, or None when `secrets.key` doesn't exist.
fn read_key(paths: &DataPaths) -> Result<Option<Vec<u8>>, ServerError> {
    let key_path = secrets_key_path(paths);
    let Some(text) = read_private_file(&key_path, KEY_READ_LIMIT)? else {
        return Ok(None);
    };
    match key_from_text(&text) {
        Some(key) => Ok(Some(key)),
        None => Err(unusable(&key_path, KEY_DAMAGED_REASON)),
    }
}

/// 64 lowercase hex characters, with at most one trailing newline, as 32 bytes.
fn key_from_text(text: &[u8]) -> Option<Vec<u8>> {
    let digits = text.strip_suffix(b"\n").unwrap_or(text);
    if digits.len() != KEY_TEXT_LENGTH {
        return None;
    }
    let mut key = Vec::with_capacity(KEY_BYTES);
    for pair in digits.chunks(2) {
        let high = hex_value(pair[0])?;
        let low = hex_value(pair[1])?;
        key.push(high * 16 + low);
    }
    Some(key)
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

fn create_key(paths: &DataPaths) -> Result<Vec<u8>, ServerError> {
    let key_path = secrets_key_path(paths);
    let mut key = vec![0u8; KEY_BYTES];
    SystemRandom::new()
        .fill(&mut key)
        .map_err(|_| not_written(&key_path, WRITE_NO_RANDOM))?;
    write_private_file(&key_path, lowercase_hex(&key).as_bytes())?;
    Ok(key)
}

fn aead_key(path: &Path, key: &[u8]) -> Result<LessSafeKey, ServerError> {
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| unusable(path, KEY_DAMAGED_REASON))?;
    Ok(LessSafeKey::new(unbound))
}

/// The nonce, then the sealed content and its tag.
fn seal(path: &Path, key: &[u8], plain: Vec<u8>) -> Result<Vec<u8>, ServerError> {
    let key = aead_key(path, key)?;
    let mut nonce_bytes = vec![0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| not_written(path, WRITE_NO_RANDOM))?;
    let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes).map_err(|_| not_written(path, WRITE_SEAL_FAILED))?;
    let mut sealed_content = plain;
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut sealed_content)
        .map_err(|_| not_written(path, WRITE_SEAL_FAILED))?;
    let mut file_bytes = nonce_bytes;
    file_bytes.extend_from_slice(&sealed_content);
    Ok(file_bytes)
}

fn open_sealed(path: &Path, key: &[u8], file_bytes: Vec<u8>) -> Result<Vec<u8>, ServerError> {
    if file_bytes.len() < NONCE_LEN + CHACHA20_POLY1305.tag_len() {
        return Err(unusable(path, FILE_TOO_SHORT_REASON));
    }
    let key = aead_key(path, key)?;
    let (nonce_bytes, sealed_content) = file_bytes.split_at(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(nonce_bytes).map_err(|_| unusable(path, FILE_TOO_SHORT_REASON))?;
    let mut in_out = sealed_content.to_vec();
    let plain = key
        .open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| unusable(path, DECRYPT_FAILED_REASON))?;
    Ok(plain.to_vec())
}

/// The file's bytes, or None when it doesn't exist. Something other than a regular file is refused before it is
/// opened, since opening a FIFO would wait for a writer forever. The mode is checked on the opened file, so a file
/// swapped between a check and the open can't slip past it.
fn read_private_file(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, ServerError> {
    // A FIFO swapped in between this check and the open below still blocks the open. Only the user who owns the data
    // folder can make that swap, and the threat model's assumption 1 trusts that user, so it stays out of scope.
    match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Err(unusable(path, NOT_A_FILE_REASON)),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unusable(path, UNREADABLE_REASON)),
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unusable(path, UNREADABLE_REASON)),
    };
    let metadata = file.metadata().map_err(|_| unusable(path, UNREADABLE_REASON))?;
    if !metadata.is_file() {
        return Err(unusable(path, NOT_A_FILE_REASON));
    }
    check_mode(path, &metadata)?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unusable(path, UNREADABLE_REASON))?;
    if bytes.len() as u64 > limit {
        return Err(unusable(path, FILE_TOO_LONG_REASON));
    }
    Ok(Some(bytes))
}

fn file_exists(path: &Path) -> Result<bool, ServerError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(unusable(path, UNREADABLE_REASON)),
    }
}

/// A write refuses a too-open file it would replace, as a read does.
fn check_existing_mode(path: &Path) -> Result<(), ServerError> {
    match fs::metadata(path) {
        Ok(metadata) => check_mode(path, &metadata),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(unusable(path, UNREADABLE_REASON)),
    }
}

#[cfg(unix)]
fn check_mode(path: &Path, metadata: &fs::Metadata) -> Result<(), ServerError> {
    use std::os::unix::fs::PermissionsExt;

    let mode = metadata.permissions().mode() & PERMISSION_BITS;
    if mode != PRIVATE_FILE_MODE {
        return Err(ServerError::SecretFileTooOpen {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

/// Windows keeps the files in the user's own profile folder, whose access list is the protection.
#[cfg(not(unix))]
fn check_mode(_path: &Path, _metadata: &fs::Metadata) -> Result<(), ServerError> {
    Ok(())
}

/// Written to `<name>.tmp`, synced, renamed over the file and the folder synced, so a crash leaves the old file or
/// the new one, never half of one.
fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), ServerError> {
    create_auth_folder(path)?;
    let temporary_path = temporary_path(path);
    match fs::remove_file(&temporary_path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(write_failure(path, &error, WRITE_FILE_FAILED)),
    }
    let mut file = open_new_private_file(path, &temporary_path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written.and_then(|()| fs::rename(&temporary_path, path)) {
        let _ = fs::remove_file(&temporary_path);
        return Err(write_failure(path, &error, WRITE_FILE_FAILED));
    }
    note_folder_sync(path, sync_folder(path));
    Ok(())
}

/// The rename landed, so the new file is in place; a failed folder sync only weakens its survival of a power cut,
/// which isn't a reason to tell the caller the secret wasn't saved. It is logged, and the write succeeds.
fn note_folder_sync(path: &Path, synced: io::Result<()>) {
    if synced.is_err() {
        log_warn(FOLDER_SYNC_WARNING, &[("path", &path.display().to_string())]);
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(TEMPORARY_SUFFIX);
    path.with_file_name(name)
}

#[cfg(unix)]
fn create_auth_folder(path: &Path) -> Result<(), ServerError> {
    use std::os::unix::fs::DirBuilderExt;

    let Some(folder) = path.parent() else {
        return Ok(());
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(AUTH_FOLDER_MODE)
        .create(folder)
        .map_err(|error| write_failure(path, &error, WRITE_FOLDER_FAILED))
}

#[cfg(not(unix))]
fn create_auth_folder(path: &Path) -> Result<(), ServerError> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(folder).map_err(|error| write_failure(path, &error, WRITE_FOLDER_FAILED))
}

/// `create_new` refuses anything already at the path, a planted link included. The mode is set again on the empty
/// file, before any byte is written, to undo a umask that took the owner's bits away.
#[cfg(unix)]
fn open_new_private_file(path: &Path, temporary_path: &Path) -> Result<File, ServerError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PRIVATE_FILE_MODE)
        .open(temporary_path)
        .map_err(|error| write_failure(path, &error, WRITE_FILE_FAILED))?;
    if let Err(error) = file.set_permissions(fs::Permissions::from_mode(PRIVATE_FILE_MODE)) {
        drop(file);
        let _ = fs::remove_file(temporary_path);
        return Err(write_failure(path, &error, WRITE_FILE_FAILED));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_new_private_file(path: &Path, temporary_path: &Path) -> Result<File, ServerError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary_path)
        .map_err(|error| write_failure(path, &error, WRITE_FILE_FAILED))
}

#[cfg(unix)]
fn sync_folder(path: &Path) -> io::Result<()> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    File::open(folder).and_then(|opened| opened.sync_all())
}

#[cfg(not(unix))]
fn sync_folder(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// A write that failed: `RRS-S3002` when the disk is full, else `RRS-S3005` with one of the fixed phrases at the top.
fn write_failure(path: &Path, error: &io::Error, reason: &'static str) -> ServerError {
    if error.kind() == ErrorKind::StorageFull {
        return ServerError::SecretDiskFull {
            path: path.to_path_buf(),
        };
    }
    not_written(path, reason)
}

/// `RRS-S3005` with one of the fixed phrases at the top.
fn not_written(path: &Path, reason: &'static str) -> ServerError {
    ServerError::SecretWriteFailed {
        path: path.to_path_buf(),
        reason,
    }
}

/// `RRS-S4006` with one of the fixed reasons at the top.
fn unusable(path: &Path, reason: &'static str) -> ServerError {
    ServerError::SecretFileUnusable {
        path: path.to_path_buf(),
        reason,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TEST_VALUE: &str = "hf_unit_test_value_never_printed";

    fn test_paths(test_name: &str) -> DataPaths {
        let root = std::env::temp_dir().join(format!("rastai-secrets-file-{test_name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        DataPaths {
            data: root.join("data"),
            config: root.join("config"),
            cache: root.join("cache"),
            state: root.join("state"),
            runtime: root.join("runtime"),
        }
    }

    fn remove_root(paths: &DataPaths) {
        let _ = fs::remove_dir_all(paths.config.parent().unwrap());
    }

    fn stored(name: &str, value: &str) -> FileSecrets {
        let mut secrets = FileSecrets::default();
        secrets.insert(name, value);
        secrets
    }

    // Contracts 10.3: RRS-S4006's `{reason}` is one of four fixed words, so no parser or OS text can reach it.
    #[test]
    fn every_file_reason_is_one_of_the_contract_words() {
        let contract_words = ["io_error", "key_missing", "damaged", "authentication_failed"];
        let reasons = [
            KEY_MISSING_REASON,
            KEY_DAMAGED_REASON,
            FILE_TOO_SHORT_REASON,
            DECRYPT_FAILED_REASON,
            CONTENT_DAMAGED_REASON,
            FILE_TOO_LONG_REASON,
            NOT_A_FILE_REASON,
            UNREADABLE_REASON,
        ];
        for reason in reasons {
            assert!(contract_words.contains(&reason), "{reason}");
        }
    }

    const CAP_VALUE_BYTES: usize = 64 * 1024;

    fn filled(count: usize) -> FileSecrets {
        let mut secrets = FileSecrets::default();
        let value = "v".repeat(CAP_VALUE_BYTES);
        for index in 0..count {
            secrets.insert(&format!("account.{index:03}"), &value);
        }
        secrets
    }

    // B1 of the PR #323 review: 250 values at secrets.rs's 64 KiB cap still fit under the read limit and read back
    // whole; a store that would pass the limit is refused with RRS-S3005 before anything is written, so the file a
    // later read sees is the last good one.
    #[test]
    fn a_store_past_the_read_limit_is_never_written() {
        let paths = test_paths("read-limit");
        write_file_secrets(&paths, &filled(250)).unwrap();
        let read = read_file_secrets(&paths).unwrap();
        assert_eq!(read.names().len(), 250);
        assert_eq!(read.value("account.249").unwrap().len(), CAP_VALUE_BYTES);
        let before = fs::read(encrypted_secrets_path(&paths)).unwrap();
        let refused = write_file_secrets(&paths, &filled(257)).unwrap_err();
        assert_eq!(refused.code(), "RRS-S3005");
        let message = crate::error::server_error_diagnostic(&refused).message;
        assert!(
            message.contains("16 MiB") && message.contains("secrets.enc"),
            "{message}"
        );
        assert_eq!(fs::read(encrypted_secrets_path(&paths)).unwrap(), before);
        assert_eq!(read_file_secrets(&paths).unwrap().names().len(), 250);
        remove_root(&paths);
    }

    // N11 of the PR #323 review: each "never a new key" guard fails a test on its own. The write guard: a write with
    // secrets.enc present and the key gone is RRS-S4006 `key_missing`, and no key is made.
    #[test]
    fn a_write_never_makes_a_new_key_beside_an_existing_store() {
        let paths = test_paths("write-key-guard");
        write_file_secrets(&paths, &stored("hf_token", TEST_VALUE)).unwrap();
        fs::remove_file(secrets_key_path(&paths)).unwrap();
        let refused = write_file_secrets(&paths, &stored("hf_token", "replacement")).unwrap_err();
        assert_eq!(
            refused,
            ServerError::SecretFileUnusable {
                path: encrypted_secrets_path(&paths),
                reason: REASON_KEY_MISSING,
            }
        );
        assert!(!secrets_key_path(&paths).exists());
        remove_root(&paths);
    }

    // N11: the read guard on its own: secrets.enc present and the key gone is `key_missing`, never an empty store.
    #[test]
    fn a_read_never_takes_a_store_without_its_key_as_empty() {
        let paths = test_paths("read-key-guard");
        write_file_secrets(&paths, &stored("hf_token", TEST_VALUE)).unwrap();
        fs::remove_file(secrets_key_path(&paths)).unwrap();
        let refused = read_file_secrets(&paths).unwrap_err();
        assert_eq!(
            refused,
            ServerError::SecretFileUnusable {
                path: encrypted_secrets_path(&paths),
                reason: REASON_KEY_MISSING,
            }
        );
        assert!(!secrets_key_path(&paths).exists());
        remove_root(&paths);
    }

    // N1 of the PR #323 review: a full disk is RRS-S3002 and any other write failure RRS-S3005, never RRS-S4006.
    #[test]
    fn a_write_failure_is_a_write_code_never_cant_be_read() {
        let path = PathBuf::from("/config/auth/secrets.enc");
        let disk_full = io::Error::from(ErrorKind::StorageFull);
        assert_eq!(write_failure(&path, &disk_full, WRITE_FILE_FAILED).code(), "RRS-S3002");
        let denied = io::Error::from(ErrorKind::PermissionDenied);
        assert_eq!(write_failure(&path, &denied, WRITE_FILE_FAILED).code(), "RRS-S3005");
        assert_eq!(not_written(&path, WRITE_NO_RANDOM).code(), "RRS-S3005");
    }

    // N1: a folder sync that fails after the rename is logged, and the write it follows still succeeds.
    #[test]
    fn a_failed_folder_sync_after_the_rename_still_succeeds() {
        let paths = test_paths("folder-sync");
        write_file_secrets(&paths, &stored("hf_token", TEST_VALUE)).unwrap();
        let path = encrypted_secrets_path(&paths);
        note_folder_sync(&path, Err(io::Error::from(ErrorKind::Other)));
        assert_eq!(read_file_secrets(&paths).unwrap().value("hf_token"), Some(TEST_VALUE));
        remove_root(&paths);
    }

    #[test]
    fn printing_the_secrets_shows_names_only() {
        let printed = format!("{:?}", stored("hf_token", TEST_VALUE));
        assert!(
            printed.contains("hf_token") && !printed.contains(TEST_VALUE),
            "{printed}"
        );
    }

    #[test]
    fn a_written_store_reads_back_and_holds_no_plain_value() {
        let paths = test_paths("round-trip");
        assert_eq!(read_file_secrets(&paths).unwrap(), FileSecrets::default());
        write_file_secrets(&paths, &stored("hf_token", TEST_VALUE)).unwrap();
        let read = read_file_secrets(&paths).unwrap();
        assert_eq!(read.value("hf_token"), Some(TEST_VALUE));
        let on_disk = fs::read(encrypted_secrets_path(&paths)).unwrap();
        let on_disk_text = String::from_utf8_lossy(&on_disk);
        assert!(!on_disk_text.contains(TEST_VALUE) && !on_disk_text.contains("hf_token"));
        let key_text = fs::read_to_string(secrets_key_path(&paths)).unwrap();
        assert_eq!(key_text.len(), KEY_TEXT_LENGTH);
        remove_root(&paths);
    }

    #[test]
    fn every_write_uses_a_fresh_nonce() {
        let paths = test_paths("fresh-nonce");
        let secrets = stored("hf_token", TEST_VALUE);
        write_file_secrets(&paths, &secrets).unwrap();
        let first = fs::read(encrypted_secrets_path(&paths)).unwrap();
        write_file_secrets(&paths, &secrets).unwrap();
        let second = fs::read(encrypted_secrets_path(&paths)).unwrap();
        assert_ne!(first[..NONCE_LEN], second[..NONCE_LEN]);
        remove_root(&paths);
    }

    #[test]
    fn a_key_is_64_lowercase_hex_characters_only() {
        assert_eq!(key_from_text(&[b'a'; 64]).unwrap().len(), KEY_BYTES);
        assert!(key_from_text(&[b'A'; 64]).is_none());
        assert!(key_from_text(&[b'a'; 63]).is_none());
        let mut with_newline = vec![b'0'; 64];
        with_newline.push(b'\n');
        assert!(key_from_text(&with_newline).is_some());
    }

    #[test]
    fn a_sealed_content_that_doesnt_parse_never_shows_in_the_error() {
        let paths = test_paths("parse-quotes-nothing");
        write_file_secrets(&paths, &FileSecrets::default()).unwrap();
        let key = read_key(&paths).unwrap().unwrap();
        let secrets_path = encrypted_secrets_path(&paths);
        // serde_json would say `invalid type: string "<value>", expected u32` for this.
        let plain = format!(r#"{{"format_version": "{TEST_VALUE}", "secrets": {{}}}}"#).into_bytes();
        let sealed = seal(&secrets_path, &key, plain).unwrap();
        fs::write(&secrets_path, sealed).unwrap();
        let error = read_file_secrets(&paths).unwrap_err();
        assert_eq!(error.code(), "RRS-S4006");
        let rendered = format!("{error:?} {}", crate::error::server_error_diagnostic(&error).message);
        assert!(!rendered.contains(TEST_VALUE), "{rendered}");
        remove_root(&paths);
    }

    #[test]
    fn errors_never_quote_the_content() {
        let paths = test_paths("errors-quote-nothing");
        write_file_secrets(&paths, &stored("hf_token", TEST_VALUE)).unwrap();
        let other_key = lowercase_hex(&[7u8; KEY_BYTES]);
        fs::write(secrets_key_path(&paths), other_key).unwrap();
        let error = read_file_secrets(&paths).unwrap_err();
        assert_eq!(error.code(), "RRS-S4006");
        let printed = format!("{error:?}");
        assert!(!printed.contains(TEST_VALUE), "{printed}");
        remove_root(&paths);
    }
}
