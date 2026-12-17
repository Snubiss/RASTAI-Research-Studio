//! The OS keychain as the secret stores see it (contracts 8.5; layout rust-control-plane.md 8.3): the `Keychain` trait,
//! which reads, writes and removes one secret by name and nothing else, because that is all `keyring::Entry` offers,
//! and `OsKeychain`, the production keychain.
//!
//! **The OS keychain is not wired in yet** (owner decision of 2026-12-17 on issue #74; the keychain is issue #322).
//! `keyring` 4.2.0's Linux store runs on zbus 5, which brings three crates cargo-deny refuses as unmaintained
//! (RUSTSEC-2026-0370, -0371, -0372), so `keyring` isn't in the build. `OsKeychain` answers `NotInThisBuild` to every
//! call, and secrets.rs keeps every secret in `<config>/auth/secrets.enc`, with the `RRS-S4001` warning naming the
//! reason once. Wiring a keychain in changes this file alone: secrets.rs already runs the keychain-first, read-through
//! order through the trait, and `tests/secrets.rs` proves it against a fake keychain.

/// The keychain service every Rastai secret will be kept under; the account is the secret's name (contracts 8.5).
pub const KEYCHAIN_SERVICE: &str = "rastai";
/// The `{reason}` words of the keychain codes: fixed, chosen here, never a keychain library's error text, which can
/// quote a secret's bytes (`keyring`'s `BadEncoding` does; orchestrator decision 6 of 2026-12-17 on issue #74).
const REFUSED_REASON: &str = "locked or access denied";
const UNAVAILABLE_REASON: &str = "the keychain service isn't answering";
/// Why there is no keychain, as the `RRS-S4001` warning shows it: a plain fact about this version, not a failure.
const NOT_IN_THIS_BUILD_REASON: &str =
    "this version of Rastai doesn't use the OS keychain yet, so it keeps secrets in its own encrypted file";

/// Why a keychain call didn't answer. No variant carries text: a keychain wrapper sorts its library's errors into
/// these, and the words shown are `reason`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainFailure {
    /// The keychain answered and said no: it is locked, or the user denied access (`RRS-S4002`, `RRS-S4003`, or
    /// `RRS-S3005` for a write).
    Refused,
    /// The keychain service didn't answer: no Secret Service on a headless Linux box, a D-Bus that is down. It may
    /// still hold secrets, so a lookup that needs one the file lacks is `RRS-S4004`.
    Unavailable,
    /// This version has no keychain store at all (see the top), so the file is the only store and holds every secret:
    /// a name it lacks is simply missing.
    NotInThisBuild,
}

impl KeychainFailure {
    /// The fixed words the `RRS-S4001` warning and the keychain codes show.
    pub fn reason(&self) -> &'static str {
        match self {
            KeychainFailure::Refused => REFUSED_REASON,
            KeychainFailure::Unavailable => UNAVAILABLE_REASON,
            KeychainFailure::NotInThisBuild => NOT_IN_THIS_BUILD_REASON,
        }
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
        Err(KeychainFailure::NotInThisBuild)
    }

    fn write(&self, _name: &str, _value: &str) -> Result<(), KeychainFailure> {
        Err(KeychainFailure::NotInThisBuild)
    }

    fn remove(&self, _name: &str) -> Result<bool, KeychainFailure> {
        Err(KeychainFailure::NotInThisBuild)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_version_has_no_keychain_and_says_so_plainly() {
        let keychain = OsKeychain;
        assert_eq!(keychain.read("hf_token"), Err(KeychainFailure::NotInThisBuild));
        assert_eq!(
            keychain.write("hf_token", "value"),
            Err(KeychainFailure::NotInThisBuild)
        );
        assert_eq!(keychain.remove("hf_token"), Err(KeychainFailure::NotInThisBuild));
        let reason = KeychainFailure::NotInThisBuild.reason();
        assert!(
            reason.contains("encrypted file") && !reason.contains("fail"),
            "{reason}"
        );
    }
}
