//! The two secret stores, read through (contracts 8.5; layout rust-control-plane.md 8.3): the OS keychain first
//! (keychain.rs), then the encrypted file `<config>/auth/secrets.enc` (secrets_file.rs), under the same names.
//!
//! The keychain answers one of four ways (8.5): a value or absent; a refusal; not answering; unavailable.
//!
//! - A lookup tries the keychain, then the file. A refusal is `RRS-S4002`, and the file isn't tried: it may hold an
//!   older copy. Not answering falls through to the file; a name the file lacks is then `RRS-S4004` for a caller that
//!   needs the value (`get_secret`), and absent for one that can go on without it (`get_optional_secret`).
//!   Unavailable means the file is the only store, so a name it lacks is absent for every caller.
//! - A write goes to the keychain when it answers, and then leaves the file, so one store holds the name. Otherwise
//!   it goes to the file, and every write that lands there carries one `RRS-S4001` warning. A refusal is
//!   `RRS-S3005`. A name or value the stores can't keep is refused first (`RRS-C0002`): a value is capped so the
//!   file can never grow past what a read accepts.
//! - A delete removes the name from both stores. A refusal is `RRS-S4003` and nothing is removed. Not answering
//!   removes the file's copy and warns `RRS-S4008`.
//! - A listing is sorted by name, a name's keychain row before its file row. A refusal is `RRS-S4002`; not answering
//!   lists the file's rows with `RRS-S4008`; unavailable lists the file's rows.
//! - Every `{reason}` is one of 8.5's fixed words, from keychain.rs or secrets_file.rs.
//!
//! **This version has no keychain** (keychain.rs, issue #322): `OsKeychain` is unavailable (`not_wired_in`), so the
//! file holds every secret, none of the keychain codes can be raised, and every write warns once with
//! `RRS-S4001`. The keychain rules run unchanged against the fake keychain of tests/secrets.rs.
//!
//! The file is read and rewritten whole under `file_lock`, a std mutex never held across an await, so writes are
//! serialized. The keychain's calls are short and synchronous, as `keyring`'s are.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use rastai_core::paths::DataPaths;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_diagnostic;
use rastai_formats::commands::secret::SecretSummary;

use crate::error::{ServerError, server_error_diagnostic};
use crate::keychain::{Keychain, KeychainFailure, OsKeychain};
use crate::secrets_file::{FileSecrets, read_file_secrets, write_file_secrets};

/// The store names of `SecretSummary.store` (contracts 8.5).
pub const KEYCHAIN_STORE: &str = "keychain";
pub const ENCRYPTED_FILE_STORE: &str = "encrypted_file";
/// The account of the Hugging Face token (contracts 8.5).
pub const HF_TOKEN_ACCOUNT: &str = "hf_token";
/// The fixed account names of contracts 8.5. The keychain can't be listed (`keyring` reads one name at a time), so a
/// listing asks it for these and for every name the file holds; a name outside both is left to issue #322.
const KNOWN_ACCOUNTS: &[&str] = &[HF_TOKEN_ACCOUNT, "archive.mysql", "archive.objects"];
const CODE_KEYCHAIN_FALLBACK: &str = "RRS-S4001";
const CODE_ONLY_FILE_CHECKED: &str = "RRS-S4008";
/// The commands `RRS-S4008` names.
const DELETE_COMMAND_ID: &str = "secret.delete";
const LIST_COMMAND_ID: &str = "secret.list";
/// The largest value one secret may hold. Tokens and passwords are far smaller; the cap keeps the whole file well
/// under secrets_file.rs's read limit for any number of everyday secrets.
pub const SECRET_VALUE_LIMIT_BYTES: usize = 64 * 1024;
/// The longest account name. Contracts 8.5 gives account forms but no character set, so a name is any text of at
/// most this many bytes, not empty, without control characters.
pub const SECRET_NAME_LIMIT_BYTES: usize = 128;
const NAME_EXPECTED: &str = "an account name of 1 to 128 bytes without control characters";
const VALUE_EXPECTED: &str = "a value of at most 65536 bytes";

/// The secret stores of one daemon: its keychain and the file's lock.
pub struct SecretStores {
    keychain: RwLock<Arc<dyn Keychain>>,
    file_lock: Mutex<()>,
}

/// Where a write went, and the `RRS-S4001` warning when it went to the file instead of the keychain.
#[derive(Debug)]
pub struct SecretWritten {
    pub store: &'static str,
    pub warning: Option<Diagnostic>,
}

/// What an optional lookup found: the value, or none, with `RRS-S4005`/`RRS-S4006` when a refused or damaged file
/// could not be read and the caller goes on without the secret.
#[derive(Debug, PartialEq)]
pub struct OptionalSecret {
    pub value: Option<String>,
    pub warning: Option<Diagnostic>,
}

/// Whether a store held the name, and `RRS-S4008` when the keychain wasn't answering.
#[derive(Debug)]
pub struct SecretDeleted {
    pub removed: bool,
    pub warning: Option<Diagnostic>,
}

/// One row per name and store, and `RRS-S4008` when the keychain wasn't answering.
#[derive(Debug)]
pub struct SecretListing {
    pub secrets: Vec<SecretSummary>,
    pub warning: Option<Diagnostic>,
}

/// What the two stores say about one name.
enum Lookup {
    Found(String),
    Absent,
    /// The keychain isn't answering and the file doesn't hold the name, so the keychain may.
    MaybeInKeychain,
}

/// The production stores: the OS keychain (none in this version, see the top) and the file.
pub fn new_secret_stores() -> SecretStores {
    SecretStores {
        keychain: RwLock::new(Arc::new(OsKeychain)),
        file_lock: Mutex::new(()),
    }
}

/// A test seam: tests/secrets.rs puts a fake keychain in a test daemon. A running daemon never calls it.
pub fn replace_keychain(stores: &SecretStores, keychain: Arc<dyn Keychain>) {
    *stores.keychain.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = keychain;
}

/// The secret's value for a caller that needs it, or None when no store holds it. A keychain that isn't answering
/// while the file lacks the name is `RRS-S4004`: the value may be in the keychain, or it was never saved.
pub fn get_secret(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<Option<String>, ServerError> {
    match look_up(stores, paths, name)? {
        Lookup::Found(value) => Ok(Some(value)),
        Lookup::Absent => Ok(None),
        Lookup::MaybeInKeychain => Err(ServerError::KeychainNotAnswering { name: name.to_string() }),
    }
}

/// The secret's value for a caller that can go on without it (the HF token of a public model, `GetSecret`): a
/// keychain that isn't answering while the file lacks the name is the same as no secret, and so is a file that is
/// refused or damaged, whose code the caller carries as a warning (contracts 8.5). A keychain that refuses still
/// stops the call with `RRS-S4002`.
pub fn get_optional_secret(
    stores: &SecretStores,
    paths: &DataPaths,
    name: &str,
) -> Result<OptionalSecret, ServerError> {
    let found = match look_up(stores, paths, name) {
        Ok(found) => found,
        Err(error) if is_file_failure(&error) => {
            return Ok(OptionalSecret {
                value: None,
                warning: Some(server_error_diagnostic(&error)),
            });
        }
        Err(error) => return Err(error),
    };
    let value = match found {
        Lookup::Found(value) => Some(value),
        Lookup::Absent | Lookup::MaybeInKeychain => None,
    };
    Ok(OptionalSecret { value, warning: None })
}

fn is_file_failure(error: &ServerError) -> bool {
    matches!(
        error,
        ServerError::SecretFileTooOpen { .. } | ServerError::SecretFileUnusable { .. }
    )
}

/// Stores the value in the keychain when it answers, then takes the name out of the file. Otherwise in the file. The
/// file is read first under its lock, so a file that is refused (`RRS-S4005`) or unusable (`RRS-S4006`) stops the
/// write before anything changes, and is never written over.
pub fn set_secret(
    stores: &SecretStores,
    paths: &DataPaths,
    name: &str,
    value: &str,
) -> Result<SecretWritten, ServerError> {
    check_secret_name(name)?;
    check_secret_value(value)?;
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
        Err(failure) if failure.is_refusal() => {
            return Err(ServerError::KeychainWriteRefused {
                reason: failure.reason(),
            });
        }
        Err(failure) => failure,
    };
    secrets.insert(name, value);
    write_file_secrets(paths, &secrets)?;
    Ok(SecretWritten {
        store: ENCRYPTED_FILE_STORE,
        warning: Some(fallback_warning(failure)),
    })
}

/// Removes the name from both stores; `removed` is true when either held it. A refusal stops the delete before the
/// file is touched (`RRS-S4003`).
pub fn delete_secret(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<SecretDeleted, ServerError> {
    let (removed_from_keychain, warning) = match current_keychain(stores).remove(name) {
        Ok(removed) => (removed, None),
        Err(failure) if failure.is_refusal() => {
            return Err(ServerError::KeychainDeleteRefused {
                name: name.to_string(),
                reason: failure.reason(),
            });
        }
        Err(failure) => (false, only_file_checked(failure, DELETE_COMMAND_ID)),
    };
    let removed_from_file = remove_from_file(stores, paths, name)?;
    Ok(SecretDeleted {
        removed: removed_from_keychain || removed_from_file,
        warning,
    })
}

/// What `delete_secret` would do, changing nothing: a dry run's answer, with the same refusals and warnings.
pub fn preview_delete_secret(
    stores: &SecretStores,
    paths: &DataPaths,
    name: &str,
) -> Result<SecretDeleted, ServerError> {
    let (in_keychain, warning) = match current_keychain(stores).read(name) {
        Ok(found) => (found.is_some(), None),
        Err(failure) if failure.is_refusal() => {
            return Err(ServerError::KeychainDeleteRefused {
                name: name.to_string(),
                reason: failure.reason(),
            });
        }
        Err(failure) => (false, only_file_checked(failure, DELETE_COMMAND_ID)),
    };
    let in_file = {
        let _held = lock_file(stores);
        read_file_secrets(paths)?.value(name).is_some()
    };
    Ok(SecretDeleted {
        removed: in_keychain || in_file,
        warning,
    })
}

/// Every name each store holds, sorted by name, a name's keychain row first. A bad file fails the listing rather
/// than leaving its rows out.
pub fn list_secrets(stores: &SecretStores, paths: &DataPaths) -> Result<SecretListing, ServerError> {
    let file_names = {
        let _held = lock_file(stores);
        read_file_secrets(paths)?.names()
    };
    let mut names: BTreeSet<String> = KNOWN_ACCOUNTS.iter().map(|name| name.to_string()).collect();
    names.extend(file_names.iter().cloned());
    let (keychain_names, warning) = names_in_keychain(stores, &names)?;
    let mut secrets = Vec::new();
    for name in &names {
        if keychain_names.contains(name) {
            secrets.push(summary(name, KEYCHAIN_STORE));
        }
        if file_names.contains(name) {
            secrets.push(summary(name, ENCRYPTED_FILE_STORE));
        }
    }
    Ok(SecretListing { secrets, warning })
}

/// Not empty, at most `SECRET_NAME_LIMIT_BYTES`, no control characters (a newline in a name would break a log line).
fn check_secret_name(name: &str) -> Result<(), ServerError> {
    let found = if name.is_empty() {
        "an empty name".to_string()
    } else if name.len() > SECRET_NAME_LIMIT_BYTES {
        format!("a name of {} bytes", name.len())
    } else if name.chars().any(char::is_control) {
        "a name with a control character".to_string()
    } else {
        return Ok(());
    };
    Err(ServerError::SecretArgumentInvalid {
        found,
        expected: NAME_EXPECTED,
    })
}

/// At most `SECRET_VALUE_LIMIT_BYTES`; the refusal gives the length only, never the value.
fn check_secret_value(value: &str) -> Result<(), ServerError> {
    if value.len() <= SECRET_VALUE_LIMIT_BYTES {
        return Ok(());
    }
    Err(ServerError::SecretArgumentInvalid {
        found: format!("a value of {} bytes", value.len()),
        expected: VALUE_EXPECTED,
    })
}

fn current_keychain(stores: &SecretStores) -> Arc<dyn Keychain> {
    stores
        .keychain
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// The keychain first, then the file. A refusal stops the lookup (`RRS-S4002`): the file may hold an older copy.
fn look_up(stores: &SecretStores, paths: &DataPaths, name: &str) -> Result<Lookup, ServerError> {
    let not_answering = match current_keychain(stores).read(name) {
        Ok(Some(value)) => return Ok(Lookup::Found(value)),
        Ok(None) => false,
        Err(failure) if failure.is_refusal() => {
            return Err(ServerError::KeychainReadRefused {
                name: name.to_string(),
                reason: failure.reason(),
            });
        }
        Err(failure) => !failure.is_unavailable(),
    };
    let file_value = {
        let _held = lock_file(stores);
        read_file_secrets(paths)?.value(name).map(str::to_string)
    };
    match file_value {
        Some(value) => Ok(Lookup::Found(value)),
        None if not_answering => Ok(Lookup::MaybeInKeychain),
        None => Ok(Lookup::Absent),
    }
}

/// The names among `names` the keychain holds, and `RRS-S4008` when it stopped answering.
fn names_in_keychain(
    stores: &SecretStores,
    names: &BTreeSet<String>,
) -> Result<(BTreeSet<String>, Option<Diagnostic>), ServerError> {
    let keychain = current_keychain(stores);
    let mut held = BTreeSet::new();
    for name in names {
        match keychain.read(name) {
            Ok(Some(_)) => {
                held.insert(name.clone());
            }
            Ok(None) => {}
            Err(failure) if failure.is_refusal() => {
                return Err(ServerError::KeychainReadRefused {
                    name: name.clone(),
                    reason: failure.reason(),
                });
            }
            Err(failure) => return Ok((BTreeSet::new(), only_file_checked(failure, LIST_COMMAND_ID))),
        }
    }
    Ok((held, None))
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

/// `RRS-S4008` for a keychain that isn't answering; nothing for one that is unavailable, where the file is the only
/// store and nothing was left unchecked.
fn only_file_checked(failure: KeychainFailure, command_id: &str) -> Option<Diagnostic> {
    if failure.is_unavailable() {
        return None;
    }
    // Contracts 8.5: RRS-S4008 has no `{reason}`; its one cause is the keychain not answering.
    Some(diagnostic(CODE_ONLY_FILE_CHECKED, &[("command_id", command_id)]))
}

/// `RRS-S4001` for a write that went to the file instead of the keychain. The daemon's log gets it too.
// Contracts 8.5 and 10.3: every write that lands in the file carries one RRS-S4001, so each result says where the
// secret went.
fn fallback_warning(failure: KeychainFailure) -> Diagnostic {
    let warning = diagnostic(CODE_KEYCHAIN_FALLBACK, &[("reason", failure.reason())]);
    log_diagnostic(&warning, &[]);
    warning
}

fn lock_file(stores: &SecretStores) -> MutexGuard<'_, ()> {
    stores.file_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
