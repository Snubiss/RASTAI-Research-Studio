//! The `secret` area's types (contracts 6.4, 8.5): the OS keychain entries the daemon keeps, by account name.
//!
//! A secret's value is an argument of `secret.set` and nothing else. Its field is `secret`, so the command journal
//! writes it as `"<redacted>"` (contracts 5.1); the listing returns names and stores only, never values. Its Debug is
//! hand-written for the same reason: `{:?}` prints the value as `"<redacted>"`.
//!
//! A secret lives in one of two stores (contracts 8.5): the OS keychain, or the encrypted file `secrets.enc` when the
//! keychain was unavailable at the time it was written. Lookups read through both, so `secret.list` says which one
//! holds each name.

use serde::{Deserialize, Serialize};

use crate::commands::{REDACTED_VALUE, command_type, secret};
use crate::describe::types::{FieldKind, REQUIRED, TypeDescription, enum_of, field, list_of};

const SET_COMMAND_ID: &str = "secret.set";
const DELETE_COMMAND_ID: &str = "secret.delete";
const LIST_COMMAND_ID: &str = "secret.list";
const SECRET_SUMMARY_TYPE: &str = "SecretSummary";
/// The stores a secret can live in, the keychain first because lookups try it first (contracts 8.5).
const SECRET_STORES: &[&str] = &["keychain", "encrypted_file"];

/// Store a value under a keychain account name, such as `hf_token`. Debug is hand-written: it never prints the value.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSetArgs {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for SecretSetArgs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SecretSetArgs")
            .field("name", &self.name)
            .field("value", &REDACTED_VALUE)
            .finish()
    }
}

/// The account name that was written. The value is never echoed back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSetResult {
    pub name: String,
}

/// Remove a keychain account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretDeleteArgs {
    pub name: String,
}

/// Whether the account existed and was removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretDeleteResult {
    pub name: String,
    pub removed: bool,
}

/// `secret.list` takes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretListArgs {}

/// Every secret the daemon holds, by name and store, never its value. A name both stores hold (written to the file
/// while the keychain was down, and to the keychain later) has a row for each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretListResult {
    pub secrets: Vec<SecretSummary>,
}

/// One row of `secret.list`: an account name and the store that holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSummary {
    pub name: String,
    /// One of `SECRET_STORES`.
    pub store: String,
}

pub fn describe_secret_set_args() -> TypeDescription {
    let fields = vec![
        field(
            "name",
            FieldKind::String,
            REQUIRED,
            "The keychain account name, such as hf_token.",
        ),
        secret(field(
            "value",
            FieldKind::String,
            REQUIRED,
            "The secret's value. The journal never holds it.",
        )),
    ];
    command_type(
        "SecretSetArgs",
        SET_COMMAND_ID,
        "Store a secret under an account name.",
        fields,
    )
}

pub fn describe_secret_set_result() -> TypeDescription {
    let fields = vec![field(
        "name",
        FieldKind::String,
        REQUIRED,
        "The account name that was written.",
    )];
    command_type(
        "SecretSetResult",
        SET_COMMAND_ID,
        "The account that was written.",
        fields,
    )
}

pub fn describe_secret_delete_args() -> TypeDescription {
    let fields = vec![field(
        "name",
        FieldKind::String,
        REQUIRED,
        "The keychain account name to remove.",
    )];
    command_type("SecretDeleteArgs", DELETE_COMMAND_ID, "Remove a secret.", fields)
}

pub fn describe_secret_delete_result() -> TypeDescription {
    let fields = vec![
        field("name", FieldKind::String, REQUIRED, "The account name."),
        field(
            "removed",
            FieldKind::Boolean,
            REQUIRED,
            "True when the account existed and was removed.",
        ),
    ];
    command_type(
        "SecretDeleteResult",
        DELETE_COMMAND_ID,
        "The outcome of the removal.",
        fields,
    )
}

pub fn describe_secret_list_args() -> TypeDescription {
    command_type(
        "SecretListArgs",
        LIST_COMMAND_ID,
        "secret.list takes no arguments.",
        Vec::new(),
    )
}

pub fn describe_secret_list_result() -> TypeDescription {
    let fields = vec![field(
        "secrets",
        list_of(FieldKind::Type(SECRET_SUMMARY_TYPE.to_string())),
        REQUIRED,
        "Every secret by account name and store, sorted by name; a name both stores hold has a row for each, keychain first. Never a value.",
    )];
    command_type(
        "SecretListResult",
        LIST_COMMAND_ID,
        "The secrets the daemon holds, by name and store, never their values.",
        fields,
    )
}

pub fn describe_secret_summary() -> TypeDescription {
    let fields = vec![
        field(
            "name",
            FieldKind::String,
            REQUIRED,
            "The account name, such as hf_token.",
        ),
        field(
            "store",
            enum_of(SECRET_STORES),
            REQUIRED,
            "keychain for the OS keychain, encrypted_file for secrets.enc.",
        ),
    ];
    command_type(
        SECRET_SUMMARY_TYPE,
        LIST_COMMAND_ID,
        "One secret's account name and the store that holds it.",
        fields,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_prints_the_name_and_never_the_value() {
        let arguments = SecretSetArgs {
            name: "hf_token".to_string(),
            value: "hf_secretvalue123".to_string(),
        };
        let printed = format!("{arguments:?} {arguments:#?}");
        assert!(!printed.contains("hf_secretvalue123"), "{printed}");
        assert!(
            printed.contains("hf_token") && printed.contains(REDACTED_VALUE),
            "{printed}"
        );
    }
}
