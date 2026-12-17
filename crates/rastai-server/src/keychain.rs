//! The OS keychain as the secret stores see it (contracts 8.5; layout rust-control-plane.md 8.3): the `Keychain`
//! trait, which reads, writes and removes one secret by name and nothing else, because that is all `keyring::Entry`
//! offers, and `OsKeychain`, the production keychain.
//!
//! **The OS keychain is not wired in yet** (owner decision of 2026-12-17 on issue #74; the keychain is issue #322).
//! `keyring` 4.2.0's Linux store runs on zbus 5, which brings three crates cargo-deny refuses as unmaintained
//! (RUSTSEC-2026-0370, -0371, -0372), so `keyring` isn't in the build. `OsKeychain` answers `NotWiredIn` to every
//! call: "unavailable" in contracts 8.5's four answers, so secrets.rs keeps every secret in
//! `<config>/auth/secrets.enc`, a name the file lacks is simply absent, and every write warns once with `RRS-S4001`
//! (`not_wired_in`). Wiring a keychain in changes this file alone, which becomes `keyring`'s one wrapper file
//! (contracts 2.5): secrets.rs already runs the keychain-first, read-through order through the trait, and
//! `tests/secrets.rs` proves it against a fake keychain.

/// The keychain service every Rastai secret will be kept under; the account is the secret's name (contracts 8.5).
pub const KEYCHAIN_SERVICE: &str = "rastai";
/// The `{reason}` words of the keychain codes (contracts 8.5): fixed, never a keychain library's error text, which can
/// quote a secret's bytes (`keyring`'s `BadEncoding` does).
pub const REASON_LOCKED: &str = "locked";
pub const REASON_ACCESS_DENIED: &str = "access_denied";
pub const REASON_PLATFORM_ERROR: &str = "platform_error";
pub const REASON_NOT_ANSWERING: &str = "not_answering";
pub const REASON_NO_SERVICE: &str = "no_service";
pub const REASON_NOT_WIRED_IN: &str = "not_wired_in";

/// Why a keychain call didn't answer with a value or "absent" (contracts 8.5's four answers). No variant carries
/// text: a keychain wrapper sorts its library's errors into these, and the words shown are `reason`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainFailure {
    /// A refusal: the keychain is locked (`RRS-S4002`, `RRS-S4003`, or `RRS-S3005` for a write).
    Locked,
    /// A refusal: the user or the system denied access.
    AccessDenied,
    /// A refusal: the keychain answered with an error of its own.
    PlatformError,
    /// Not answering: a keychain service that exists but fails, such as a D-Bus that is down. It may still hold
    /// secrets, so a lookup that needs one the file lacks is `RRS-S4004`, and a delete or listing warns `RRS-S4008`.
    NotAnswering,
    /// Unavailable: no keychain service on this machine (a headless Linux box without a Secret Service). The file is
    /// the only store, so a name it lacks is absent.
    NoService,
    /// Unavailable: this version has no keychain store at all (see the top). The file is the only store.
    NotWiredIn,
}

impl KeychainFailure {
    /// The fixed word the keychain codes and `RRS-S4001` show as `{reason}`.
    pub fn reason(&self) -> &'static str {
        match self {
            KeychainFailure::Locked => REASON_LOCKED,
            KeychainFailure::AccessDenied => REASON_ACCESS_DENIED,
            KeychainFailure::PlatformError => REASON_PLATFORM_ERROR,
            KeychainFailure::NotAnswering => REASON_NOT_ANSWERING,
            KeychainFailure::NoService => REASON_NO_SERVICE,
            KeychainFailure::NotWiredIn => REASON_NOT_WIRED_IN,
        }
    }

    /// The keychain answered and said no.
    pub fn is_refusal(&self) -> bool {
        matches!(
            self,
            KeychainFailure::Locked | KeychainFailure::AccessDenied | KeychainFailure::PlatformError
        )
    }

    /// There is no keychain to ask, so the file holds every secret.
    pub fn is_unavailable(&self) -> bool {
        matches!(self, KeychainFailure::NoService | KeychainFailure::NotWiredIn)
    }
}

/// One keychain, by secret name under `KEYCHAIN_SERVICE`. Calls are short and synchronous, like `keyring`'s.
pub trait Keychain: Send + Sync {
    /// The value, or None when the keychain holds no such name.
    fn read(&self, name: &str) -> Result<Option<String>, KeychainFailure>;
    fn write(&self, name: &str, value: &str) -> Result<(), KeychainFailure>;
    /// True when the keychain held the name and removed it, false when it held none.
    fn remove(&self, name: &str) -> Result<bool, KeychainFailure>;
}

/// The production keychain. In this version it has no store behind it (see the top).
pub struct OsKeychain;

impl Keychain for OsKeychain {
    fn read(&self, _name: &str) -> Result<Option<String>, KeychainFailure> {
        Err(KeychainFailure::NotWiredIn)
    }

    fn write(&self, _name: &str, _value: &str) -> Result<(), KeychainFailure> {
        Err(KeychainFailure::NotWiredIn)
    }

    fn remove(&self, _name: &str) -> Result<bool, KeychainFailure> {
        Err(KeychainFailure::NotWiredIn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_version_has_no_keychain_and_says_so_plainly() {
        let keychain = OsKeychain;
        assert_eq!(keychain.read("hf_token"), Err(KeychainFailure::NotWiredIn));
        assert_eq!(keychain.write("hf_token", "value"), Err(KeychainFailure::NotWiredIn));
        assert_eq!(keychain.remove("hf_token"), Err(KeychainFailure::NotWiredIn));
        assert!(KeychainFailure::NotWiredIn.is_unavailable());
        assert_eq!(KeychainFailure::NotWiredIn.reason(), "not_wired_in");
    }

    #[test]
    fn every_reason_is_one_of_the_contract_words() {
        let contract_words = [
            "not_wired_in",
            "no_service",
            "not_answering",
            "locked",
            "access_denied",
            "platform_error",
        ];
        let every_failure = [
            KeychainFailure::Locked,
            KeychainFailure::AccessDenied,
            KeychainFailure::PlatformError,
            KeychainFailure::NotAnswering,
            KeychainFailure::NoService,
            KeychainFailure::NotWiredIn,
        ];
        for failure in every_failure {
            assert!(contract_words.contains(&failure.reason()), "{failure:?}");
            let kinds = [
                failure.is_refusal(),
                failure.is_unavailable(),
                failure == KeychainFailure::NotAnswering,
            ];
            assert_eq!(
                kinds.iter().filter(|kind| **kind).count(),
                1,
                "{failure:?} is one of the three"
            );
        }
    }
}
