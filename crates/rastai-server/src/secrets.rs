//! The two secret stores, read through (contracts 8.5; layout rust-control-plane.md 8.3): the OS keychain first
//! (keychain.rs), then the encrypted file `<config>/auth/secrets.enc` (secrets_file.rs), under the same names.
//!
//! - A lookup tries the keychain, then the file. A keychain that refuses the read is `RRS-S4002`, and the file isn't
//!   tried: it may hold an older copy. A keychain service that doesn't answer falls through to the file; a name the
//!   file lacks is then `RRS-S4004` for a caller that needs the value (`get_secret`), and simply absent for one that
//!   can go on without it (`get_optional_secret`).
//! - A write goes to the keychain when it answers and then leaves the file, else to the file, and the first fallback
//!   of the daemon's life carries the `RRS-S4001` warning. A keychain that refuses a write is `RRS-S3005`.
//! - A delete removes the name from both stores. A keychain that refuses is `RRS-S4003` and nothing is removed; one
//!   that doesn't answer leaves the file's copy removed and a warning that the keychain wasn't checked.
//! - A listing has one row per name and store, the keychain's first.
//! - Every `{reason}` is a fixed word from keychain.rs or secrets_file.rs, never a library's message.
//!
//! **This version has no keychain** (keychain.rs, issue #322): `OsKeychain` answers `NotInThisBuild`, so the file is the
//! only store, a name it lacks is simply missing, and the first write or listing warns once with `RRS-S4001`. The
//! keychain order above runs unchanged against the fake keychain of tests/secrets.rs.
//!
//! The file is read and rewritten whole under `file_lock`, a std mutex never held across an await. The keychain's
//! calls are short and synchronous, as `keyring`'s are.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use rastai_core::paths::DataPaths;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_diagnostic;
use rastai_formats::commands::secret::SecretSummary;

use crate::error::ServerError;
use crate::keychain::{Keychain, KeychainFailure, OsKeychain};
use crate::secrets_file::{FileSecrets, read_file_secrets, write_file_secrets};

/// The store names of `SecretSummary.store` (contracts 8.5).
pub const KEYCHAIN_STORE: &str = "keychain";
pub const ENCRYPTED_FILE_STORE: &str = "encrypted_file";
/// The account of the Hugging Face token (contracts 8.5).
pub const HF_TOKEN_ACCOUNT: &str = "hf_token";
/// The fixed account names of contracts 8.5. The keychain can't be listed (`keyring` reads one name at a time), so a
/// listing asks it for these and for every name the file holds; a name outside both is the gap issue #322 records.
const KNOWN_ACCOUNTS: &[&str] = &[HF_TOKEN_ACCOUNT, "archive.mysql", "archive.objects"];
const CODE_KEYCHAIN_FALLBACK: &str = "RRS-S4001";
/// The warning of a delete made while the keychain wasn't answering. The contract names no code of its own for it
/// yet, so it is the fallback warning with words that say the keychain wasn't checked; one constant to change.
const CODE_KEYCHAIN_UNCHECKED: &str = CODE_KEYCHAIN_FALLBACK;
const KEYCHAIN_UNCHECKED_REASON: &str = "the keychain service isn't answering, so it wasn't checked for this secret";

/// The secret stores of one daemon: its keychain, the file's lock, and whether the fallback warning has been given.
pub struct SecretStores {
    keychain: RwLock<Arc<dyn Keychain>>,
    file_lock: Mutex<()>,
    fallback_warned: AtomicBool,
}

/// Where a write went, and the `RRS-S4001` warning when it was the daemon's first fallback to the file.
#[derive(Debug)]
pub struct SecretWritten {
    pub store: &'static str,
    pub warning: Option<Diagnostic>,
}

/// Whether a store held the name, and the warning when the keychain couldn't be checked.
#[derive(Debug)]
pub struct SecretDeleted {
    pub removed: bool,
    pub warning: Option<Diagnostic>,
}

/// One row per name and store, and the `RRS-S4001` warning when the listing was the first fallback.
#[derive(Debug)]
pub struct SecretListing {
    pub secrets: Vec<SecretSummary>,
    pub warning: Option<Diagnostic>,
}

/// The production stores: the OS keychain (none in this version, see the top) and the file.
pub fn new_secret_stores() -> SecretStores {
    SecretStores {
        keychain: RwLock::new(Arc::new(OsKeychain)),
        file_lock: Mutex::new(()),
        fallback_warned: AtomicBool::new(false),
    }
}

/// A test seam: tests/secrets.rs puts a fake keychain in a test daemon. A running daemon never calls it.
pub fn replace_keychain(stores: &SecretStores, keychain: Arc<dyn Keychain>) {
    *stores.keychain.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = keychain;
}

fn current_keychain(stores: &SecretStores) -> Arc<dyn Keychain> {
    stores
        .keychain
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// The secret's value for a caller that needs it, or None when no store holds it. A keychain that isn't answering
/// while the file lacks the name is `RRS-S4004`: the value may be in the keychain, or it was never saved.
pub fn get_secret(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<Option<String>, ServerError> {
    match look_up(stores, paths, name)? {
        Lookup::Found(value) => Ok(Some(value)),
        Lookup::Absent => Ok(None),
        Lookup::NotInFileKeychainSilent(failure) => Err(ServerError::KeychainNotAnswering {
            name: name.to_string(),
            reason: failure.reason().to_string(),
        }),
    }
}

/// The secret's value for a caller that can go on without it (the HF token of a public model): a keychain that
/// isn't answering while the file lacks the name is the same as no secret (orchestrator decision 2 of 2026-12-17).
pub fn get_optional_secret(
    stores: &SecretStores,
    paths: &DataPaths,
    name: &str,
) -> Result<Option<String>, ServerError> {
    match look_up(stores, paths, name)? {
        Lookup::Found(value) => Ok(Some(value)),
        Lookup::Absent | Lookup::NotInFileKeychainSilent(_) => Ok(None),
    }
}

/// What the two stores say about one name.
enum Lookup {
    Found(String),
    Absent,
    /// The keychain didn't answer and the file doesn't hold the name, so the keychain may.
    NotInFileKeychainSilent(KeychainFailure),
}

/// The keychain first, then the file. A keychain that refuses the read stops the lookup (`RRS-S4002`): the file may
/// hold an older copy.
fn look_up(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<Lookup, ServerError> {
    let keychain_failure = match current_keychain(stores).read(name) {
        Ok(Some(value)) => return Ok(Lookup::Found(value)),
        Ok(None) => None,
        Err(KeychainFailure::Refused) => {
            return Err(ServerError::KeychainReadRefused {
                name: name.to_string(),
                reason: KeychainFailure::Refused.reason().to_string(),
            });
        }
        Err(failure) => Some(failure),
    };
    let file_value = {
        let _held = lock_file(stores);
        read_file_secrets(paths)?.value(name).map(str::to_string)
    };
    match (file_value, keychain_failure) {
        (Some(value), _) => Ok(Lookup::Found(value)),
        (None, Some(KeychainFailure::Unavailable)) => Ok(Lookup::NotInFileKeychainSilent(KeychainFailure::Unavailable)),
        (None, _) => Ok(Lookup::Absent),
    }
}

/// Stores the value in the keychain when it answers, and then takes the name out of the file, so one store holds it
/// (orchestrator decision 5 of 2026-12-17); else in the file. The file is read first under its lock, so a file that
/// is refused (`RRS-S4005`) or unusable (`RRS-S4006`) stops the write before anything changes, and is never written
/// over.
pub fn set_secret(
    stores: &SecretStores,
    paths: &DataPaths,
    name: &str,
    value: &str,
) -> Result<SecretWritten, ServerError> {
    let _held = lock_file(stores);
    let mut secrets = read_file_secrets(paths)?;
    let failure = match current_keychain(stores).write(name, value) {
        Ok(()) => {
            if secrets.remove(name) {
                write_file_secrets(paths, &secrets)?;
            }
            return Ok(SecretWritten {
                store: KEYCHAIN_STORE,
                warning: None,
            });
        }
        Err(KeychainFailure::Refused) => {
            let reason = KeychainFailure::Refused.reason().to_string();
            return Err(ServerError::KeychainWriteRefused { reason });
        }
        Err(failure) => failure,
    };
    secrets.insert(name, value);
    write_file_secrets(paths, &secrets)?;
    Ok(SecretWritten {
        store: ENCRYPTED_FILE_STORE,
        warning: fallback_warning(stores, failure),
    })
}

/// Removes the name from both stores. `removed` is true when either held it. A keychain that refuses stops the
/// delete before the file is touched (`RRS-S4003`). A keychain that isn't answering leaves the keychain unchecked:
/// the file's copy is still removed, and the answer carries a warning that the keychain may hold the name.
pub fn delete_secret(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<SecretDeleted, ServerError> {
    let (removed_from_keychain, keychain_failure) = match current_keychain(stores).remove(name) {
        Ok(removed) => (removed, None),
        Err(KeychainFailure::Refused) => {
            return Err(ServerError::KeychainDeleteRefused {
                name: name.to_string(),
                reason: KeychainFailure::Refused.reason().to_string(),
            });
        }
        Err(failure) => (false, Some(failure)),
    };
    let removed_from_file = remove_from_file(stores, paths, name)?;
    let warning = match keychain_failure {
        Some(KeychainFailure::Unavailable) => Some(diagnostic(
            CODE_KEYCHAIN_UNCHECKED,
            &[("reason", KEYCHAIN_UNCHECKED_REASON)],
        )),
        _ => None,
    };
    Ok(SecretDeleted {
        removed: removed_from_keychain || removed_from_file,
        warning,
    })
}

/// Every name each store holds, the keychain's rows first.
pub fn list_secrets(stores: &SecretStores, paths: &DataPaths) -> Result<SecretListing, ServerError> {
    let file_names = {
        let _held = lock_file(stores);
        read_file_secrets(paths)?.names()
    };
    let mut asked: BTreeSet<String> = KNOWN_ACCOUNTS.iter().map(|name| name.to_string()).collect();
    asked.extend(file_names.iter().cloned());
    let keychain = current_keychain(stores);
    let mut secrets = Vec::new();
    let mut warning = None;
    for name in &asked {
        match keychain.read(name) {
            Ok(Some(_)) => secrets.push(summary(name, KEYCHAIN_STORE)),
            Ok(None) => {}
            Err(KeychainFailure::Refused) => {
                return Err(ServerError::KeychainReadRefused {
                    name: name.clone(),
                    reason: KeychainFailure::Refused.reason().to_string(),
                });
            }
            Err(failure) => {
                warning = fallback_warning(stores, failure);
                break;
            }
        }
    }
    for name in &file_names {
        secrets.push(summary(name, ENCRYPTED_FILE_STORE));
    }
    Ok(SecretListing { secrets, warning })
}

fn remove_from_file(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<bool, ServerError> {
    let _held = lock_file(stores);
    let mut secrets: FileSecrets = read_file_secrets(paths)?;
    if !secrets.remove(name) {
        return Ok(false);
    }
    write_file_secrets(paths, &secrets)?;
    Ok(true)
}

fn summary(name: &str, store: &str) -> SecretSummary {
    SecretSummary {
        name: name.to_string(),
        store: store.to_string(),
    }
}

/// `RRS-S4001` the first time this daemon falls back to the file, and never again: the fallback is a standing fact,
/// not news on every write. The daemon's log gets it too.
fn fallback_warning(stores: &SecretStores, failure: KeychainFailure) -> Option<Diagnostic> {
    if stores.fallback_warned.swap(true, Ordering::SeqCst) {
        return None;
    }
    let warning = diagnostic(CODE_KEYCHAIN_FALLBACK, &[("reason", failure.reason())]);
    log_diagnostic(&warning, &[]);
    Some(warning)
}

fn lock_file(stores: &SecretStores) -> std::sync::MutexGuard<'_, ()> {
    stores.file_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
