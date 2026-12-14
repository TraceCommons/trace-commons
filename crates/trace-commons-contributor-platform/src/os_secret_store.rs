//! Per-entry OS storage for opaque, versioned Cloud credential references.

use std::fmt;
use std::sync::Arc;

use keyring_core::{Entry, Error as KeyringError, api::CredentialStore as NativeStore};

use crate::credential_store::{
    CredentialError, CredentialReference, MAX_SECRET_BYTES, SecretBackend,
};

/// Which keychain namespace a build reads and writes: the access group its
/// entitlement grants and the service names of its entries. A plain value,
/// supplied by the contributor's channel module (`channel::KEYCHAIN`), so a
/// staging build and a production build never share an entry. This crate
/// holds no channel's values itself.
///
/// The service names are a stable namespace: neither account names nor
/// config-directory paths belong in OS credential metadata. A validated
/// reference supplies each entry's unique ID.
///
/// The access group is the team group the app's entitlement and provisioning
/// profile both name. Access is granted by this group rather than by a
/// per-binary ACL, which is what stops an upgrade prompting: any build signed
/// by the same team with this group reads the item, and there is no ACL to
/// invalidate. It is used on macOS only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeychainIdentity {
    pub access_group: &'static str,
    /// The Cloud (NEAR AI) credential store.
    pub cloud_service: &'static str,
    /// The account and device store.
    pub account_service: &'static str,
    /// The Insights digest and counter keys.
    pub insights_digest_key_service: &'static str,
    /// The daemon's own copy of a Claude Code usage access token, so a
    /// Refresh does not reopen Claude Code's Keychain item every time.
    pub claude_usage_service: &'static str,
}

impl KeychainIdentity {
    /// Every service name, for checks that they share one namespace.
    pub const fn services(&self) -> [&'static str; 4] {
        [
            self.cloud_service,
            self.account_service,
            self.insights_digest_key_service,
            self.claude_usage_service,
        ]
    }
}

/// Synchronous OS operations may prompt the user or block on the session bus.
/// Async callers must use `spawn_blocking`, including for construction, and
/// serialize mutations through the lifecycle owner. Creating this handle does
/// not establish that the store is unlocked; each operation fails closed.
#[derive(Clone)]
pub struct OsSecretBackend {
    store: Arc<NativeStore>,
    service: &'static str,
}

// The Insights digest key: one fixed entry per OS user, so every process that
// reads the same Insights store derives the same keyed digests. The account is
// a constant label, never a path, account name or identifier.
const INSIGHTS_DIGEST_KEY_ACCOUNT: &str = "insights-digest-key-v1";
// The daemon's own key for the Insights counter pass (feed T). A separate
// entry from the in-process store's key: the daemon's digests never leave
// it, and clearing its store on unenroll forgets only this key.
const INSIGHTS_COUNTER_KEY_ACCOUNT: &str = "insights-counter-key-v1";
// The Claude usage token cache: one fixed entry per OS user holding every
// cached login, so unenroll and the Claude switch can clear it in one delete
// without enumerating logins that have since gone away.
const CLAUDE_USAGE_CACHE_ACCOUNT: &str = "claude-usage-token-cache-v1";
const CHAT_TOOLS_BRAVE_KEY_ACCOUNT: &str = "chat-tools-brave-key-v1";
const CHAT_TOOLS_GITHUB_TOKEN_ACCOUNT: &str = "chat-tools-github-token-v1";

impl OsSecretBackend {
    pub fn new(identity: &KeychainIdentity) -> Result<Self, CredentialError> {
        Self::protected(identity, identity.cloud_service)
    }

    /// The store holding the Insights digest key (owner decision D16, open:
    /// OS keychain custody). On macOS this is the same data-protection store
    /// and access group as the Cloud credential, so an unentitled process
    /// (the CLI, a test runner) is refused rather than prompted.
    pub fn insights_digest_key(identity: &KeychainIdentity) -> Result<Self, CredentialError> {
        Self::protected(identity, identity.insights_digest_key_service)
    }

    /// The store holding the daemon's Claude usage token cache. The same
    /// data-protection store and access group as the Cloud credential, so the
    /// signed app reads its own item without a dialog and an unentitled
    /// process is refused rather than prompted.
    pub fn claude_usage_cache(identity: &KeychainIdentity) -> Result<Self, CredentialError> {
        Self::protected(identity, identity.claude_usage_service)
    }

    fn protected(
        identity: &KeychainIdentity,
        service: &'static str,
    ) -> Result<Self, CredentialError> {
        refuse_under_test_credential_store()?;
        // The access group is a macOS keychain attribute; elsewhere the
        // service names alone keep the channels apart.
        #[cfg(not(target_os = "macos"))]
        let _ = identity.access_group;
        #[cfg(target_os = "macos")]
        let store: Arc<NativeStore> = {
            // `cloud-sync` is left at its default of false, selecting the
            // device-local store. Stated rather than inherited: the retained
            // refresh token is device authority and must not synchronise to
            // iCloud.
            let configuration =
                std::collections::HashMap::from([("access-group", identity.access_group)]);
            apple_native_keyring_store::protected::Store::new_with_configuration(&configuration)
                .map_err(storage_error)?
        };
        #[cfg(target_os = "windows")]
        let store: Arc<NativeStore> =
            windows_native_keyring_store::Store::new().map_err(storage_error)?;
        #[cfg(target_os = "linux")]
        let store: Arc<NativeStore> =
            zbus_secret_service_keyring_store::Store::new().map_err(storage_error)?;

        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            Ok(Self { store, service })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = service;
            Err(CredentialError::Unavailable)
        }
    }

    /// The account and device store, deliberately still on the legacy file
    /// keychain.
    ///
    /// It is reached from `config.rs` for `login`, `whoami`, `submit` and
    /// `status`, and the Homebrew CLI is not and cannot be entitled: a
    /// command-line binary cannot carry a keychain access group. Moving this
    /// store to match the Cloud one would lock the CLI out of its own device
    /// identity. The upgrade prompt is worth removing; `submit` is not worth
    /// breaking to remove it.
    pub fn commons(identity: &KeychainIdentity) -> Result<Self, CredentialError> {
        refuse_under_test_credential_store()?;
        #[cfg(target_os = "macos")]
        let store: Arc<NativeStore> =
            apple_native_keyring_store::keychain::Store::new().map_err(storage_error)?;
        #[cfg(target_os = "windows")]
        let store: Arc<NativeStore> =
            windows_native_keyring_store::Store::new().map_err(storage_error)?;
        #[cfg(target_os = "linux")]
        let store: Arc<NativeStore> =
            zbus_secret_service_keyring_store::Store::new().map_err(storage_error)?;

        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            Ok(Self {
                store,
                service: identity.account_service,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = identity;
            Err(CredentialError::Unavailable)
        }
    }

    /// The legacy, pre-data-protection Cloud store, where builds before the
    /// move kept the Cloud credential. Reached only from moments the
    /// contributor initiated: the one-time migration that copies the active
    /// entry into the data-protection store, and the sweep of superseded
    /// entries at the ceremony tail and on forget. Nothing writes through it.
    ///
    /// In `cfg(test)` those paths use the injected legacy registry instead;
    /// the only test that opens this is the `#[ignore]`d manual round trip.
    #[cfg(target_os = "macos")]
    pub fn legacy_cloud(identity: &KeychainIdentity) -> Result<Self, CredentialError> {
        refuse_under_test_credential_store()?;
        let store: Arc<NativeStore> =
            apple_native_keyring_store::keychain::Store::new().map_err(storage_error)?;
        Ok(Self {
            store,
            service: identity.cloud_service,
        })
    }

    fn entry(&self, reference: &CredentialReference) -> Result<Entry, CredentialError> {
        self.entry_named(&reference.storage_key()?)
    }

    /// Read the Insights digest key entry. Only meaningful on the store from
    /// [`OsSecretBackend::insights_digest_key`].
    pub fn read_insights_digest_key(&self) -> Result<Vec<u8>, CredentialError> {
        self.read_fixed(INSIGHTS_DIGEST_KEY_ACCOUNT)
    }

    pub fn write_insights_digest_key(&self, bytes: &[u8]) -> Result<(), CredentialError> {
        self.write_fixed(INSIGHTS_DIGEST_KEY_ACCOUNT, bytes)
    }

    pub fn delete_insights_digest_key(&self) -> Result<(), CredentialError> {
        self.delete_fixed(INSIGHTS_DIGEST_KEY_ACCOUNT)
    }

    /// Read the daemon's Insights counter key entry (owner decision D16,
    /// open). Only meaningful on the store from
    /// [`OsSecretBackend::insights_digest_key`].
    pub fn read_insights_counter_key(&self) -> Result<Vec<u8>, CredentialError> {
        self.read_fixed(INSIGHTS_COUNTER_KEY_ACCOUNT)
    }

    pub fn write_insights_counter_key(&self, bytes: &[u8]) -> Result<(), CredentialError> {
        self.write_fixed(INSIGHTS_COUNTER_KEY_ACCOUNT, bytes)
    }

    pub fn delete_insights_counter_key(&self) -> Result<(), CredentialError> {
        self.delete_fixed(INSIGHTS_COUNTER_KEY_ACCOUNT)
    }

    /// Read the Claude usage token cache entry. Only meaningful on the store
    /// from [`OsSecretBackend::claude_usage_cache`].
    pub fn read_claude_usage_cache(&self) -> Result<Vec<u8>, CredentialError> {
        self.read_fixed(CLAUDE_USAGE_CACHE_ACCOUNT)
    }

    pub fn write_claude_usage_cache(&self, bytes: &[u8]) -> Result<(), CredentialError> {
        self.write_fixed(CLAUDE_USAGE_CACHE_ACCOUNT, bytes)
    }

    pub fn delete_claude_usage_cache(&self) -> Result<(), CredentialError> {
        self.delete_fixed(CLAUDE_USAGE_CACHE_ACCOUNT)
    }

    /// Read the user's Brave Search API key for Gateway Chat web search.
    /// Stored on the Cloud-service store; survives unenroll/sign-out.
    pub fn read_chat_tools_brave_key(&self) -> Result<Vec<u8>, CredentialError> {
        self.read_fixed(CHAT_TOOLS_BRAVE_KEY_ACCOUNT)
    }

    pub fn write_chat_tools_brave_key(&self, bytes: &[u8]) -> Result<(), CredentialError> {
        self.write_fixed(CHAT_TOOLS_BRAVE_KEY_ACCOUNT, bytes)
    }

    pub fn delete_chat_tools_brave_key(&self) -> Result<(), CredentialError> {
        self.delete_fixed(CHAT_TOOLS_BRAVE_KEY_ACCOUNT)
    }

    /// Read the user's GitHub fine-grained PAT for Gateway Chat GitHub tools.
    /// Stored on the Cloud-service store; survives unenroll/sign-out.
    pub fn read_chat_tools_github_token(&self) -> Result<Vec<u8>, CredentialError> {
        self.read_fixed(CHAT_TOOLS_GITHUB_TOKEN_ACCOUNT)
    }

    pub fn write_chat_tools_github_token(&self, bytes: &[u8]) -> Result<(), CredentialError> {
        self.write_fixed(CHAT_TOOLS_GITHUB_TOKEN_ACCOUNT, bytes)
    }

    pub fn delete_chat_tools_github_token(&self) -> Result<(), CredentialError> {
        self.delete_fixed(CHAT_TOOLS_GITHUB_TOKEN_ACCOUNT)
    }

    fn read_fixed(&self, account: &str) -> Result<Vec<u8>, CredentialError> {
        let bytes = self
            .entry_named(account)?
            .get_secret()
            .map_err(storage_error)?;
        validate_bytes(&bytes)?;
        Ok(bytes)
    }

    fn write_fixed(&self, account: &str, bytes: &[u8]) -> Result<(), CredentialError> {
        validate_bytes(bytes)?;
        self.entry_named(account)?
            .set_secret(bytes)
            .map_err(storage_error)
    }

    fn delete_fixed(&self, account: &str) -> Result<(), CredentialError> {
        self.entry_named(account)?
            .delete_credential()
            .map_err(storage_error)
    }

    fn entry_named(&self, storage_key: &str) -> Result<Entry, CredentialError> {
        // The Windows provider otherwise defaults to Enterprise persistence,
        // which permits roaming this device credential to other machines.
        #[cfg(target_os = "windows")]
        let modifiers = std::collections::HashMap::from([("persistence", "Local")]);
        #[cfg(target_os = "windows")]
        let modifiers = Some(&modifiers);
        #[cfg(not(target_os = "windows"))]
        let modifiers = None;
        self.store
            .build(self.service, storage_key, modifiers)
            .map_err(storage_error)
    }
}

impl fmt::Debug for OsSecretBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OsSecretBackend").finish_non_exhaustive()
    }
}

impl SecretBackend for OsSecretBackend {
    fn read(&self, reference: &CredentialReference) -> Result<Vec<u8>, CredentialError> {
        // The OS API returns a complete blob. Enforce the portable limit before
        // returning it to the bundle decoder; do not attempt a fallback read.
        let bytes = self.entry(reference)?.get_secret().map_err(storage_error)?;
        validate_bytes(&bytes)?;
        Ok(bytes)
    }

    fn write(&self, reference: &CredentialReference, bytes: &[u8]) -> Result<(), CredentialError> {
        validate_bytes(bytes)?;
        // Binary APIs preserve UTF-8 JSON verbatim; Windows password APIs would
        // convert it to UTF-16, changing the portable byte limit and read format.
        self.entry(reference)?
            .set_secret(bytes)
            .map_err(storage_error)
    }

    fn delete(&self, reference: &CredentialReference) -> Result<(), CredentialError> {
        self.entry(reference)?
            .delete_credential()
            .map_err(storage_error)
    }
}

fn validate_bytes(bytes: &[u8]) -> Result<(), CredentialError> {
    if bytes.len() > MAX_SECRET_BYTES {
        return Err(CredentialError::TooLarge);
    }
    // KDE Wallet requires UTF-8. Schema validation stays in credential_store;
    // its serde JSON representation already satisfies this encoding contract.
    if bytes.is_empty() || std::str::from_utf8(bytes).is_err() {
        return Err(CredentialError::InvalidBundle);
    }
    Ok(())
}

/// A test build never touches the user's real credential store. The
/// production call sites already route to the test file store under this
/// feature; this refuses any path added later that does not. Every
/// constructor calls it: `commons` and `legacy_cloud` open their own stores
/// rather than going through `new`, so a check in `new` alone left both of
/// them reaching the real keychain from an integration test.
/// (`cfg(test)` is exempt: only the manual, `#[ignore]`d round trips below
/// construct a real store there, and they exist to reach it. That is this
/// crate's own `cfg(test)`: a dependent crate's unit tests, built with the
/// feature forwarded, are refused like any integration test.)
fn refuse_under_test_credential_store() -> Result<(), CredentialError> {
    if cfg!(all(feature = "test-credential-store", not(test))) {
        Err(CredentialError::Unavailable)
    } else {
        Ok(())
    }
}

fn storage_error(error: KeyringError) -> CredentialError {
    // Platform errors can contain secret bytes or identifying metadata. Never
    // format, log, or retain them in the daemon's error surface.
    match error {
        KeyringError::NoEntry => CredentialError::NoEntry,
        KeyringError::TooLong(_, _) => CredentialError::TooLarge,
        KeyringError::BadEncoding(_) | KeyringError::BadDataFormat(_, _) => {
            CredentialError::InvalidBundle
        }
        #[cfg(target_os = "macos")]
        KeyringError::PlatformFailure(ref inner) if is_missing_entitlement(&**inner) => {
            CredentialError::Unentitled
        }
        _ => CredentialError::Unavailable,
    }
}

/// errSecMissingEntitlement, recovered from the boxed platform error.
///
/// The store crate matches -34018 by name and then returns it as an ordinary
/// `PlatformFailure`, so the variant alone cannot distinguish it. The OSStatus
/// survives on the boxed value.
#[cfg(target_os = "macos")]
fn is_missing_entitlement(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    error
        .downcast_ref::<security_framework::base::Error>()
        .is_some_and(|error| error.code() == -34018)
}

#[cfg(test)]
mod tests {
    use crate::credential_store::{
        CredentialError, CredentialReference, MAX_SECRET_BYTES, SecretBackend,
    };
    use crate::os_secret_store::{
        KeychainIdentity, OsSecretBackend, storage_error, validate_bytes,
    };

    /// A namespace for these tests. Real OS stores are only reached by the
    /// `#[ignore]`d manual round trips; every other test refuses before any
    /// store is opened.
    const IDENTITY: KeychainIdentity = KeychainIdentity {
        access_group: "KXSWJN7WY8.ai.tracecommons.shell",
        cloud_service: "trace-commons.near-ai.credentials",
        account_service: "trace-commons.account.credentials",
        insights_digest_key_service: "trace-commons.insights.digest-key",
        claude_usage_service: "trace-commons.claude-usage.token-cache",
    };
    use keyring_core::Error as KeyringError;

    #[test]
    fn portable_bounds_accept_utf8_json_and_reject_invalid_or_oversized_bytes() {
        let encoded = serde_json::to_vec(&serde_json::json!({"value": "é\\\""})).unwrap();
        assert_eq!(validate_bytes(&encoded), Ok(()));
        let exact = "é".repeat(MAX_SECRET_BYTES / 2).into_bytes();
        assert_eq!(validate_bytes(&exact), Ok(()));
        let mut oversized = exact;
        oversized.push(b'x');
        assert_eq!(validate_bytes(&oversized), Err(CredentialError::TooLarge));
        assert_eq!(validate_bytes(&[]), Err(CredentialError::InvalidBundle));
        assert_eq!(validate_bytes(&[0xff]), Err(CredentialError::InvalidBundle));
    }

    #[test]
    fn platform_details_are_replaced_with_fixed_error_labels() {
        let private = "synthetic-private-platform-detail";
        let cause = || Box::new(std::io::Error::other(private));
        for (error, expected) in [
            (KeyringError::NoEntry, CredentialError::NoEntry),
            (
                KeyringError::TooLong(private.into(), 1),
                CredentialError::TooLarge,
            ),
            (
                KeyringError::BadEncoding(private.as_bytes().to_vec()),
                CredentialError::InvalidBundle,
            ),
            (
                KeyringError::BadDataFormat(private.as_bytes().to_vec(), cause()),
                CredentialError::InvalidBundle,
            ),
            (
                KeyringError::PlatformFailure(cause()),
                CredentialError::Unavailable,
            ),
            (
                KeyringError::NoStorageAccess(cause()),
                CredentialError::Unavailable,
            ),
            (
                KeyringError::BadStoreFormat(private.into()),
                CredentialError::Unavailable,
            ),
            (
                KeyringError::Invalid(private.into(), private.into()),
                CredentialError::Unavailable,
            ),
            (
                KeyringError::Ambiguous(Vec::new()),
                CredentialError::Unavailable,
            ),
            (KeyringError::NoDefaultStore, CredentialError::Unavailable),
            (
                KeyringError::NotSupportedByStore(private.into()),
                CredentialError::Unavailable,
            ),
        ] {
            let safe = storage_error(error);
            assert_eq!(safe, expected);
            assert!(!safe.to_string().contains(private));
            assert!(!format!("{safe:?}").contains(private));
        }
    }

    #[test]
    #[ignore = "manual real Commons OS credential round trip; may prompt"]
    fn real_commons_os_round_trip_removes_only_its_synthetic_entry() {
        let backend = OsSecretBackend::commons(&IDENTITY).expect("OS store unavailable");
        let reference = CredentialReference::allocate();
        assert!(matches!(
            backend.read(&reference),
            Err(CredentialError::NoEntry)
        ));
        struct Cleanup(OsSecretBackend, CredentialReference);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete(&self.1);
            }
        }
        let _cleanup = Cleanup(backend.clone(), reference);
        let bytes = br#"{"version":1,"binding":"synthetic","payload":"c3ludGhldGlj"}"#;
        backend.write(&reference, bytes).unwrap();
        assert_eq!(
            OsSecretBackend::commons(&IDENTITY)
                .unwrap()
                .read(&reference)
                .unwrap(),
            bytes
        );
        assert!(matches!(
            OsSecretBackend::new(&IDENTITY).unwrap().read(&reference),
            Err(CredentialError::NoEntry)
        ));
        backend.delete(&reference).unwrap();
        assert!(matches!(
            backend.read(&reference),
            Err(CredentialError::NoEntry)
        ));
    }

    /// Run explicitly on each supported OS with its user's credential store
    /// available. This uses real OS storage and only its fresh synthetic UUID.
    ///
    /// On macOS it exercises the legacy file keychain, not the Cloud store
    /// `new()` opens. That store is the data-protection keychain behind a
    /// team access group, and a `cargo test` process is never entitled to
    /// it, so a round trip through `new()` can only fail with `Unentitled`
    /// (`an_unentitled_process_is_reported_as_unentitled` asserts exactly
    /// that). The data-protection round trip is covered by the signed app's
    /// release self-check instead.
    #[test]
    #[ignore = "manual real OS credential-store round trip; may prompt for access"]
    fn real_os_round_trip_removes_only_its_synthetic_entry() {
        #[cfg(target_os = "macos")]
        let backend = OsSecretBackend::legacy_cloud(&IDENTITY).expect("OS store unavailable");
        #[cfg(not(target_os = "macos"))]
        let backend = OsSecretBackend::new(&IDENTITY).expect("OS store unavailable");
        let reference: CredentialReference = serde_json::from_value(serde_json::json!({
            "version": 1,
            "id": uuid::Uuid::new_v4(),
        }))
        .unwrap();
        assert!(matches!(
            backend.read(&reference),
            Err(CredentialError::NoEntry)
        ));

        // Cleanup also runs when a later assertion fails. Do not arm it until
        // the UUID has been checked absent, so it cannot delete another entry.
        struct Cleanup<'a>(&'a OsSecretBackend, CredentialReference);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = self.0.delete(&self.1);
            }
        }
        let _cleanup = Cleanup(&backend, reference);
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "inference_key": "synthetic-os-store-round-trip",
            "binding_digest": format!("sha256:{}", "a".repeat(64)),
        }))
        .unwrap();
        backend.write(&reference, &bytes).expect("OS write failed");
        #[cfg(windows)]
        assert_eq!(
            backend
                .entry(&reference)
                .unwrap()
                .get_attributes()
                .unwrap()
                .get("persistence")
                .map(String::as_str),
            Some("Local"),
        );
        let restored = backend.read(&reference).expect("OS read failed");
        assert!(
            restored == bytes,
            "OS credential round trip changed the payload"
        );
        assert_eq!(
            OsSecretBackend::new(&IDENTITY)
                .unwrap()
                .read(&reference)
                .unwrap(),
            bytes
        );
        backend.delete(&reference).expect("OS deletion failed");
        assert!(matches!(
            backend.read(&reference),
            Err(CredentialError::NoEntry)
        ));
    }

    /// `cargo test` runs unentitled, so the real data-protection store
    /// answers -34018 here. That makes this the one test that can prove the
    /// downcast in `storage_error` actually fires -- if the
    /// `security-framework` pin ever drifts from the one
    /// `apple-native-keyring-store` resolved, the downcast silently stops
    /// matching and every unentitled failure quietly reports as
    /// `Unavailable`. Nothing else would notice.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_unentitled_process_is_reported_as_unentitled() {
        let backend = OsSecretBackend::new(&IDENTITY).expect("store handle constructs");
        let reference = CredentialReference::allocate();
        match backend.read(&reference) {
            Err(CredentialError::Unentitled) => {}
            other => panic!("expected Unentitled from an unentitled process, got {other:?}"),
        }
    }

    /// The two stores are deliberately different backends, and this is the
    /// assertion that says so out loud. An unentitled process cannot reach
    /// the Cloud store at all, while the account store -- which the Homebrew
    /// CLI reads for `login`, `whoami` and `submit` -- keeps working exactly
    /// as it did. If someone later "simplifies" these onto one backend, this
    /// fails rather than the CLI silently losing its device identity.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_account_store_is_not_moved_with_the_cloud_store() {
        let reference = CredentialReference::allocate();
        assert!(matches!(
            OsSecretBackend::new(&IDENTITY).unwrap().read(&reference),
            Err(CredentialError::Unentitled)
        ));
        assert!(matches!(
            OsSecretBackend::commons(&IDENTITY)
                .unwrap()
                .read(&reference),
            Err(CredentialError::NoEntry)
        ));
    }
}
