mod keychain;
#[cfg(test)]
mod tests;

use keychain::{OsKeychainMasterKeyStore, OsLegacyKeyringSource};
#[cfg(target_os = "macos")]
pub use keychain::keychain_helper_main;

use velodeck_core::{ConnectionConfig, ObjectStorageConfig, SshResourceConfig};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use url::Url;

pub(super) const KEYRING_SERVICE: &str = "com.velodeck.desktop";
/// Single 256-bit master encryption key stored in the OS Keychain.
/// All actual credentials live locally in `~/.config/velodeck/secrets.vault`
/// encrypted with AES-256-GCM using this key.
pub(super) const KEYRING_MASTER_KEY_ACCOUNT: &str = "velodeck_master_key_v1";
/// Legacy single-entry JSON vault previously stored directly in the OS Keychain.
/// Automatically migrated into the local encrypted vault on first access.
pub(super) const LEGACY_KEYRING_VAULT_ACCOUNT: &str = "velodeck_vault_v1";
pub(super) const LEGACY_VELODB_KEYRING_SERVICE: &str = "com.velodb.desktop";
pub(super) const LEGACY_VELODB_MASTER_KEY_ACCOUNT: &str = "velodb_master_key_v1";
const ENCRYPTED_VAULT_FILENAME: &str = "secrets.vault";

const VAULT_ENVELOPE_VERSION: u32 = 1;
const VAULT_ALG_AES_256_GCM: &str = "aes-256-gcm";
const VAULT_AAD_V1: &[u8] = b"velodeck-secrets-vault-v1";
const LEGACY_VELODB_VAULT_AAD_V1: &[u8] = b"velodb-secrets-vault-v1";
pub(super) const MASTER_KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// A batch of vault mutations keyed by account: `Some(secret)` stores the
/// value, `None` makes sure the account is absent. Accounts are unique within
/// a batch, so the order they are applied in never matters.
pub type SecretBatch = BTreeMap<String, Option<String>>;

pub trait SecretBackend {
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str) -> Result<(), String>;

    /// Reads several accounts in a single vault decryption / round-trip when
    /// the backend supports it.
    fn get_many(&self, accounts: &[String]) -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        for account in accounts {
            if let Some(secret) = self.get(account)? {
                out.insert(account.clone(), secret);
            }
        }
        Ok(out)
    }

    /// Applies a whole batch in as few vault round-trips as the backend can
    /// manage. All-or-nothing: on `Err` the caller must assume none of the
    /// operations took effect and keep the plaintext credentials it holds.
    fn apply_batch(&self, ops: &SecretBatch) -> Result<(), String> {
        for (account, value) in ops {
            match value {
                Some(secret) => self.set(account, secret)?,
                None => self.delete(account)?,
            }
        }
        Ok(())
    }
}

/// Applies `ops` to `vault` in memory and reports whether anything actually
/// changed, so callers can skip a write for a no-op batch.
fn apply_to_vault(vault: &mut BTreeMap<String, String>, ops: &SecretBatch) -> bool {
    let mut changed = false;
    for (account, value) in ops {
        match value {
            Some(secret) => {
                if vault.get(account) != Some(secret) {
                    vault.insert(account.clone(), secret.clone());
                    changed = true;
                }
            }
            None => {
                if vault.remove(account).is_some() {
                    changed = true;
                }
            }
        }
    }
    changed
}

#[derive(Debug, Serialize, Deserialize)]
struct EncryptedVaultEnvelope {
    version: u32,
    alg: String,
    nonce: String,
    ciphertext: String,
}

fn generate_random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let rng = SystemRandom::new();
    let mut buf = [0u8; N];
    rng.fill(&mut buf)
        .map_err(|_| "failed to generate cryptographic random bytes".to_string())?;
    Ok(buf)
}

fn encrypt_vault_map_with_aad(
    key: &[u8; MASTER_KEY_LEN],
    map: &BTreeMap<String, String>,
    aad: &[u8],
) -> Result<String, String> {
    let plaintext = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    let nonce_bytes = generate_random_bytes::<NONCE_LEN>()?;
    let unbound = UnboundKey::new(&AES_256_GCM, key)
        .map_err(|_| "invalid AES-256-GCM master key".to_string())?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut in_out = plaintext;
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::from(aad), &mut in_out)
        .map_err(|_| "failed to encrypt secrets vault".to_string())?;

    let envelope = EncryptedVaultEnvelope {
        version: VAULT_ENVELOPE_VERSION,
        alg: VAULT_ALG_AES_256_GCM.to_string(),
        nonce: BASE64.encode(nonce_bytes),
        ciphertext: BASE64.encode(&in_out),
    };
    serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())
}

fn encrypt_vault_map(
    key: &[u8; MASTER_KEY_LEN],
    map: &BTreeMap<String, String>,
) -> Result<String, String> {
    encrypt_vault_map_with_aad(key, map, VAULT_AAD_V1)
}

fn decrypt_vault_map_with_aad(
    key: &[u8; MASTER_KEY_LEN],
    raw: &str,
    aad: &[u8],
) -> Result<BTreeMap<String, String>, String> {
    let envelope: EncryptedVaultEnvelope =
        serde_json::from_str(raw).map_err(|e| format!("invalid secrets vault format: {e}"))?;
    if envelope.version != VAULT_ENVELOPE_VERSION {
        return Err(format!(
            "unsupported secrets vault version: {}",
            envelope.version
        ));
    }
    if envelope.alg != VAULT_ALG_AES_256_GCM {
        return Err(format!(
            "unsupported secrets vault algorithm: {}",
            envelope.alg
        ));
    }
    let nonce_vec = BASE64
        .decode(&envelope.nonce)
        .map_err(|e| format!("invalid vault nonce encoding: {e}"))?;
    let nonce_bytes: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| "invalid vault nonce length".to_string())?;
    let mut ciphertext = BASE64
        .decode(&envelope.ciphertext)
        .map_err(|e| format!("invalid vault ciphertext encoding: {e}"))?;

    let unbound = UnboundKey::new(&AES_256_GCM, key)
        .map_err(|_| "invalid AES-256-GCM master key".to_string())?;
    let opening_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let plaintext = opening_key
        .open_in_place(nonce, Aad::from(aad), &mut ciphertext)
        .map_err(|_| "failed to decrypt secrets vault (wrong key or tampered file)".to_string())?;
    serde_json::from_slice(plaintext)
        .map_err(|e| format!("invalid decrypted secrets vault JSON: {e}"))
}

fn decrypt_vault_map_with_fallback(
    key: &[u8; MASTER_KEY_LEN],
    raw: &str,
) -> Result<(BTreeMap<String, String>, bool), String> {
    match decrypt_vault_map_with_aad(key, raw, VAULT_AAD_V1) {
        Ok(map) => Ok((map, false)),
        Err(primary_err) => {
            if let Ok(map) = decrypt_vault_map_with_aad(key, raw, LEGACY_VELODB_VAULT_AAD_V1) {
                Ok((map, true))
            } else {
                Err(primary_err)
            }
        }
    }
}

#[cfg(test)]
fn decrypt_vault_map(
    key: &[u8; MASTER_KEY_LEN],
    raw: &str,
) -> Result<BTreeMap<String, String>, String> {
    decrypt_vault_map_with_fallback(key, raw).map(|(map, _)| map)
}

fn write_private_file_atomic(path: &Path, contents: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "invalid secrets vault path".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    tmp.write_all(contents.as_bytes())
        .map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

fn default_vault_dir() -> PathBuf {
    velodeck_core::config_dir()
}

/// Abstracts where the 256-bit master encryption key lives (OS Keychain in
/// production, in-memory fakes in unit tests).
pub(super) trait MasterKeyStore {
    fn load_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String>;
    fn store_key(&self, key: &[u8; MASTER_KEY_LEN]) -> Result<(), String>;
    fn load_legacy_velodb_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
        Ok(None)
    }
}

/// Abstracts reading/deleting legacy credentials that older versions stored
/// directly in the OS Keychain before switching to a local encrypted vault.
pub(super) trait LegacyKeyringSource {
    fn read_legacy_vault(&self) -> Result<Option<BTreeMap<String, String>>, String>;
    fn delete_legacy_vault(&self);
    fn read_legacy_account(&self, account: &str) -> Result<Option<String>, String>;
    fn delete_legacy_account(&self, account: &str);
}

static MASTER_KEY_CACHE: OnceLock<Mutex<Option<[u8; MASTER_KEY_LEN]>>> = OnceLock::new();
static VAULT_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub(super) fn master_key_cache() -> &'static Mutex<Option<[u8; MASTER_KEY_LEN]>> {
    MASTER_KEY_CACHE.get_or_init(|| Mutex::new(None))
}

fn vault_io_lock() -> &'static Mutex<()> {
    VAULT_IO_LOCK.get_or_init(|| Mutex::new(()))
}


/// Local AES-256-GCM encrypted vault (`~/.config/velodb/secrets.vault`, `0600`)
/// backed by a single 256-bit master key stored in the OS Keychain.
///
/// Keychain is only read once per process (and written once on initial setup),
/// while all credential reads/writes happen locally with atomic file writes.
struct EncryptedFileVaultBackend<K, L> {
    path: PathBuf,
    key_store: K,
    legacy: Option<L>,
}

impl EncryptedFileVaultBackend<OsKeychainMasterKeyStore, OsLegacyKeyringSource> {
    fn production() -> Self {
        Self {
            path: default_vault_dir().join(ENCRYPTED_VAULT_FILENAME),
            key_store: OsKeychainMasterKeyStore,
            legacy: Some(OsLegacyKeyringSource),
        }
    }
}

impl<K: MasterKeyStore, L: LegacyKeyringSource> EncryptedFileVaultBackend<K, L> {
    fn read_existing_vault(&self) -> Result<Option<BTreeMap<String, String>>, String> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };
        if let Some(key) = self.key_store.load_key()? {
            match decrypt_vault_map_with_fallback(&key, &raw) {
                Ok((map, used_legacy_aad)) => {
                    if used_legacy_aad {
                        let _ = self.write_vault_with_key(&key, &map);
                    }
                    return Ok(Some(map));
                }
                Err(primary_err) => {
                    if let Ok(Some(legacy_key)) = self.key_store.load_legacy_velodb_key() {
                        if let Ok((map, _)) = decrypt_vault_map_with_fallback(&legacy_key, &raw) {
                            let _ = self.key_store.store_key(&legacy_key);
                            let _ = self.write_vault_with_key(&legacy_key, &map);
                            return Ok(Some(map));
                        }
                    }
                    return Err(primary_err);
                }
            }
        }
        if let Some(legacy_key) = self.key_store.load_legacy_velodb_key()? {
            let (map, _) = decrypt_vault_map_with_fallback(&legacy_key, &raw)?;
            let _ = self.key_store.store_key(&legacy_key);
            let _ = self.write_vault_with_key(&legacy_key, &map);
            return Ok(Some(map));
        }
        Err("master key missing from OS keyring for existing secrets vault".to_string())
    }

    fn load_or_create_key(&self) -> Result<[u8; MASTER_KEY_LEN], String> {
        if let Some(key) = self.key_store.load_key()? {
            return Ok(key);
        }
        let key = generate_random_bytes::<MASTER_KEY_LEN>()?;
        self.key_store.store_key(&key)?;
        Ok(key)
    }

    fn write_vault_with_key(
        &self,
        key: &[u8; MASTER_KEY_LEN],
        map: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let encrypted = encrypt_vault_map(key, map)?;
        write_private_file_atomic(&self.path, &encrypted)
    }

    fn load_vault_for_read(
        &self,
        requested_accounts: &[String],
    ) -> Result<BTreeMap<String, String>, String> {
        if let Some(map) = self.read_existing_vault()? {
            return Ok(map);
        }

        // Local encrypted vault does not exist yet: attempt one-time migration
        // from legacy Keychain storage (`velodb_vault_v1` or per-account entries).
        let Some(legacy) = &self.legacy else {
            return Ok(BTreeMap::new());
        };

        let legacy_vault = legacy.read_legacy_vault()?;
        let had_legacy_vault = legacy_vault.is_some();
        let mut map = legacy_vault.unwrap_or_default();

        let mut migrated_accounts = Vec::new();
        for account in requested_accounts {
            if !map.contains_key(account) {
                if let Ok(Some(secret)) = legacy.read_legacy_account(account) {
                    map.insert(account.clone(), secret);
                    migrated_accounts.push(account.clone());
                }
            }
        }

        if had_legacy_vault || !migrated_accounts.is_empty() {
            // Only remove legacy Keychain entries AFTER the encrypted local
            // vault is safely written to disk. If persisting fails, still
            // return the migrated map so the user keeps working without loss.
            if let Ok(key) = self.load_or_create_key() {
                if self.write_vault_with_key(&key, &map).is_ok() {
                    if had_legacy_vault {
                        legacy.delete_legacy_vault();
                    }
                    for account in &migrated_accounts {
                        legacy.delete_legacy_account(account);
                    }
                }
            }
        }

        Ok(map)
    }
}

impl<K: MasterKeyStore, L: LegacyKeyringSource> SecretBackend for EncryptedFileVaultBackend<K, L> {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        let mut map = self.get_many(&[account.to_string()])?;
        Ok(map.remove(account))
    }

    fn get_many(&self, accounts: &[String]) -> Result<BTreeMap<String, String>, String> {
        if accounts.is_empty() {
            return Ok(BTreeMap::new());
        }
        let _io_guard = vault_io_lock().lock().unwrap_or_else(|e| e.into_inner());
        let vault = self.load_vault_for_read(accounts)?;
        let mut out = BTreeMap::new();
        for account in accounts {
            if let Some(secret) = vault.get(account) {
                out.insert(account.clone(), secret.clone());
            }
        }
        Ok(out)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let mut ops = SecretBatch::new();
        ops.insert(account.to_string(), Some(secret.to_string()));
        self.apply_batch(&ops)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        let mut ops = SecretBatch::new();
        ops.insert(account.to_string(), None);
        self.apply_batch(&ops)
    }

    fn apply_batch(&self, ops: &SecretBatch) -> Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        let _io_guard = vault_io_lock().lock().unwrap_or_else(|e| e.into_inner());

        if let Some(mut vault) = self.read_existing_vault()? {
            if !apply_to_vault(&mut vault, ops) {
                return Ok(());
            }
            let key = self.key_store.load_key()?.ok_or_else(|| {
                "master key missing from OS keyring for existing secrets vault".to_string()
            })?;
            return self.write_vault_with_key(&key, &vault);
        }

        // First write before `secrets.vault` exists: fold in any legacy
        // Keychain vault first so nothing is lost if a write precedes a read.
        let (mut vault, had_legacy_vault) = match &self.legacy {
            Some(legacy) => match legacy.read_legacy_vault()? {
                Some(legacy_map) => (legacy_map, true),
                None => (BTreeMap::new(), false),
            },
            None => (BTreeMap::new(), false),
        };

        let changed = apply_to_vault(&mut vault, ops);
        if !changed && !had_legacy_vault {
            // Pure no-op deletes with no existing vault: don't touch Keychain
            // or create an empty vault file.
            return Ok(());
        }

        let key = self.load_or_create_key()?;
        self.write_vault_with_key(&key, &vault)?;
        if had_legacy_vault {
            if let Some(legacy) = &self.legacy {
                legacy.delete_legacy_vault();
            }
        }
        Ok(())
    }
}

/// Local `0600` JSON vault used only inside `cargo test` so unit tests never
/// touch the user's real OS Keychain or `~/.config/velodeck/secrets.vault`.
#[cfg_attr(not(test), allow(dead_code))]
struct DevFileVaultBackend {
    path: PathBuf,
}

#[cfg_attr(not(test), allow(dead_code))]
impl DevFileVaultBackend {
    fn new() -> Self {
        Self {
            path: default_vault_dir().join("secrets.dev.json"),
        }
    }

    fn read_map(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> Result<(), String> {
        let raw = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
        write_private_file_atomic(&self.path, &raw)
    }
}

impl SecretBackend for DevFileVaultBackend {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.read_map().get(account).cloned())
    }

    fn get_many(&self, accounts: &[String]) -> Result<BTreeMap<String, String>, String> {
        if accounts.is_empty() {
            return Ok(BTreeMap::new());
        }
        let map = self.read_map();
        let mut out = BTreeMap::new();
        for account in accounts {
            if let Some(secret) = map.get(account) {
                out.insert(account.clone(), secret.clone());
            }
        }
        Ok(out)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let mut map = self.read_map();
        map.insert(account.to_string(), secret.to_string());
        self.write_map(&map)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        let mut map = self.read_map();
        if map.remove(account).is_some() {
            self.write_map(&map)?;
        }
        Ok(())
    }

    fn apply_batch(&self, ops: &SecretBatch) -> Result<(), String> {
        let mut map = self.read_map();
        if apply_to_vault(&mut map, ops) {
            self.write_map(&map)?;
        }
        Ok(())
    }
}

fn active_backend() -> Box<dyn SecretBackend> {
    if cfg!(test) {
        Box::new(DevFileVaultBackend::new())
    } else {
        Box::new(EncryptedFileVaultBackend::production())
    }
}

fn secret_key(scope: &str, conn_id: &str, field: &str) -> String {
    format!("{scope}:{conn_id}:{field}")
}

fn uri_has_password(raw_uri: &str) -> bool {
    Url::parse(raw_uri)
        .ok()
        .and_then(|u| u.password().map(|p| !p.is_empty()))
        .unwrap_or(false)
}

fn redact_uri_password(raw_uri: &str) -> Option<String> {
    let mut parsed = Url::parse(raw_uri).ok()?;
    if parsed.password().is_some() {
        let _ = parsed.set_password(None);
        Some(parsed.to_string())
    } else {
        None
    }
}

pub fn store_secret_or_keep(
    backend: &dyn SecretBackend,
    account: &str,
    value: &str,
) -> bool {
    if value.is_empty() {
        let _ = backend.delete(account);
        true
    } else {
        backend.set(account, value).is_ok()
    }
}

/// Plans the vault operations that move `conn`'s sensitive fields out of the
/// JSON on disk. Pure (no I/O): `Some(secret)` stores a value, `None` makes
/// sure the account is absent. Must stay in lock-step with
/// `redacted_connection_copy`, which strips exactly the fields planned here.
fn plan_connection_secret_ops(scope: &str, conn: &ConnectionConfig, ops: &mut SecretBatch) {
    let id = conn.id.as_str();
    ops.insert(
        secret_key(scope, id, "db_password"),
        (!conn.password.is_empty()).then(|| conn.password.clone()),
    );

    let uri_op = match conn.driver_uri.as_deref() {
        Some(uri) if uri_has_password(uri) => Some(uri.to_string()),
        _ => None,
    };
    ops.insert(secret_key(scope, id, "driver_uri"), uri_op);

    match conn.ssh.as_ref() {
        Some(ssh) => {
            let pw = ssh.password.as_deref().unwrap_or("");
            ops.insert(
                secret_key(scope, id, "ssh_password"),
                (!pw.is_empty()).then(|| pw.to_string()),
            );
            let pp = ssh.passphrase.as_deref().unwrap_or("");
            ops.insert(
                secret_key(scope, id, "ssh_passphrase"),
                (!pp.is_empty()).then(|| pp.to_string()),
            );
        }
        None => {
            ops.insert(secret_key(scope, id, "ssh_password"), None);
            ops.insert(secret_key(scope, id, "ssh_passphrase"), None);
        }
    }
}

/// A copy of `conn` with every credential covered by `plan_connection_secret_ops`
/// removed: safe to write to disk once those operations have been applied.
fn redacted_connection_copy(conn: &ConnectionConfig) -> ConnectionConfig {
    let mut stored = conn.clone();
    stored.password.clear();
    if let Some(uri) = conn.driver_uri.as_deref() {
        if let Some(redacted) = redact_uri_password(uri) {
            stored.driver_uri = Some(redacted);
        }
    }
    if let Some(ssh) = stored.ssh.as_mut() {
        ssh.password = None;
        ssh.passphrase = None;
    }
    stored
}

/// Persists sensitive credentials in `backend` and returns a redacted copy of
/// `conn` safe to write to disk. If the backend is unavailable, the original
/// credential stays intact so the user never loses saved access.
pub fn redact_and_store_connection(
    backend: &dyn SecretBackend,
    scope: &str,
    conn: &ConnectionConfig,
) -> ConnectionConfig {
    let mut ops = SecretBatch::new();
    plan_connection_secret_ops(scope, conn, &mut ops);
    if backend.apply_batch(&ops).is_ok() {
        redacted_connection_copy(conn)
    } else {
        conn.clone()
    }
}

/// Restores credentials from `backend` into `conns` in a single vault read
/// (plus at most one batched write if legacy plaintext credentials were found
/// on disk). Returns `true` if any legacy plaintext credential was migrated
/// and disk JSON should be scrubbed.
pub fn hydrate_connections_with(
    backend: &dyn SecretBackend,
    scope: &str,
    conns: &mut [ConnectionConfig],
) -> bool {
    let mut needed = Vec::new();
    let mut migrations = SecretBatch::new();

    for conn in conns.iter() {
        let pw_key = secret_key(scope, &conn.id, "db_password");
        if conn.password.is_empty() {
            needed.push(pw_key);
        } else {
            migrations.insert(pw_key, Some(conn.password.clone()));
        }

        let uri_key = secret_key(scope, &conn.id, "driver_uri");
        if let Some(uri) = conn.driver_uri.as_deref() {
            if uri_has_password(uri) {
                migrations.insert(uri_key, Some(uri.to_string()));
            } else {
                needed.push(uri_key);
            }
        }

        if let Some(ssh) = conn.ssh.as_ref() {
            let ssh_pw_key = secret_key(scope, &conn.id, "ssh_password");
            match ssh.password.as_deref() {
                Some(pw) if !pw.is_empty() => {
                    migrations.insert(ssh_pw_key, Some(pw.to_string()));
                }
                _ => needed.push(ssh_pw_key),
            }

            let ssh_pp_key = secret_key(scope, &conn.id, "ssh_passphrase");
            match ssh.passphrase.as_deref() {
                Some(pp) if !pp.is_empty() => {
                    migrations.insert(ssh_pp_key, Some(pp.to_string()));
                }
                _ => needed.push(ssh_pp_key),
            }
        }
    }

    let fetched = if needed.is_empty() {
        BTreeMap::new()
    } else {
        backend.get_many(&needed).unwrap_or_default()
    };

    for conn in conns.iter_mut() {
        if conn.password.is_empty() {
            if let Some(secret) = fetched.get(&secret_key(scope, &conn.id, "db_password")) {
                conn.password = secret.clone();
            }
        }

        if let Some(uri) = conn.driver_uri.as_deref() {
            if !uri_has_password(uri) {
                if let Some(secret_uri) = fetched.get(&secret_key(scope, &conn.id, "driver_uri")) {
                    conn.driver_uri = Some(secret_uri.clone());
                }
            }
        }

        if let Some(ssh) = conn.ssh.as_mut() {
            if ssh.password.as_deref().is_none_or(str::is_empty) {
                if let Some(secret) = fetched.get(&secret_key(scope, &conn.id, "ssh_password")) {
                    ssh.password = Some(secret.clone());
                }
            }
            if ssh.passphrase.as_deref().is_none_or(str::is_empty) {
                if let Some(secret) = fetched.get(&secret_key(scope, &conn.id, "ssh_passphrase")) {
                    ssh.passphrase = Some(secret.clone());
                }
            }
        }
    }

    !migrations.is_empty() && backend.apply_batch(&migrations).is_ok()
}

/// Restores credentials from `backend` into `conn`, migrating any legacy
/// plaintext credentials found on disk into the vault. Returns `true` if any
/// legacy plaintext credential was migrated and disk JSON should be scrubbed.
pub fn hydrate_connection(
    backend: &dyn SecretBackend,
    scope: &str,
    conn: &mut ConnectionConfig,
) -> bool {
    hydrate_connections_with(backend, scope, std::slice::from_mut(conn))
}

pub fn delete_connection_secrets_with(
    backend: &dyn SecretBackend,
    scope: &str,
    conn_id: &str,
) {
    let ops: SecretBatch = ["db_password", "driver_uri", "ssh_password", "ssh_passphrase"]
        .into_iter()
        .map(|field| (secret_key(scope, conn_id, field), None))
        .collect();
    let _ = backend.apply_batch(&ops);
}

pub fn delete_connection_secrets(conn_id: &str) {
    if cfg!(test) {
        return;
    }
    let backend = active_backend();
    let mut ops = SecretBatch::new();
    for scope in ["conn", "recent"] {
        for field in ["db_password", "driver_uri", "ssh_password", "ssh_passphrase"] {
            ops.insert(secret_key(scope, conn_id, field), None);
        }
    }
    let _ = backend.apply_batch(&ops);
}

pub fn redact_and_store_sync_config_with(
    backend: &dyn SecretBackend,
    cfg: &crate::sync::SyncConfig,
) -> crate::sync::SyncConfig {
    let mut ops = SecretBatch::new();
    for (account, field) in [
        ("sync:s3_secret_access_key", &cfg.s3.secret_access_key),
        ("sync:s3_session_token", &cfg.s3.session_token),
        ("sync:webdav_password", &cfg.webdav.password),
    ] {
        ops.insert(
            account.to_string(),
            (!field.is_empty()).then(|| field.clone()),
        );
    }
    let mut stored = cfg.clone();
    if backend.apply_batch(&ops).is_ok() {
        stored.s3.secret_access_key.clear();
        stored.s3.session_token.clear();
        stored.webdav.password.clear();
    }
    stored
}

pub fn hydrate_sync_config_with(
    backend: &dyn SecretBackend,
    cfg: &mut crate::sync::SyncConfig,
) -> bool {
    let mut needed = Vec::new();
    let mut migrations = SecretBatch::new();

    for (account, field) in [
        ("sync:s3_secret_access_key", &cfg.s3.secret_access_key),
        ("sync:s3_session_token", &cfg.s3.session_token),
        ("sync:webdav_password", &cfg.webdav.password),
    ] {
        if field.is_empty() {
            needed.push(account.to_string());
        } else {
            migrations.insert(account.to_string(), Some(field.clone()));
        }
    }

    let fetched = if needed.is_empty() {
        BTreeMap::new()
    } else {
        backend.get_many(&needed).unwrap_or_default()
    };

    for (account, field) in [
        ("sync:s3_secret_access_key", &mut cfg.s3.secret_access_key),
        ("sync:s3_session_token", &mut cfg.s3.session_token),
        ("sync:webdav_password", &mut cfg.webdav.password),
    ] {
        if field.is_empty() {
            if let Some(secret) = fetched.get(account) {
                *field = secret.clone();
            }
        }
    }

    !migrations.is_empty() && backend.apply_batch(&migrations).is_ok()
}

pub fn redact_sync_config_for_disk(
    cfg: &crate::sync::SyncConfig,
) -> crate::sync::SyncConfig {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return cfg.clone();
    }
    let backend = active_backend();
    redact_and_store_sync_config_with(backend.as_ref(), cfg)
}

pub fn hydrate_sync_config_from_keyring(cfg: &mut crate::sync::SyncConfig) -> bool {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return false;
    }
    let backend = active_backend();
    hydrate_sync_config_with(backend.as_ref(), cfg)
}

/// Redacts every connection in a single vault round-trip.
pub fn redact_connections_for_disk(
    scope: &str,
    conns: &[ConnectionConfig],
) -> Vec<ConnectionConfig> {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return conns.to_vec();
    }
    let backend = active_backend();
    let mut ops = SecretBatch::new();
    for conn in conns {
        plan_connection_secret_ops(scope, conn, &mut ops);
    }
    if backend.apply_batch(&ops).is_ok() {
        conns.iter().map(redacted_connection_copy).collect()
    } else {
        conns.to_vec()
    }
}

pub fn hydrate_connections_from_keyring(
    scope: &str,
    conns: &mut [ConnectionConfig],
) -> bool {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return false;
    }
    let backend = active_backend();
    hydrate_connections_with(backend.as_ref(), scope, conns)
}

fn plan_ssh_secret_ops(host: &SshResourceConfig, ops: &mut SecretBatch) {
    let id = host.id.as_str();
    for (field, value) in [
        ("password", host.password.as_str()),
        ("passphrase", host.passphrase.as_str()),
        ("jump_relay_password", host.jump_relay_password.as_str()),
    ] {
        ops.insert(
            secret_key("ssh", id, field),
            (!value.is_empty()).then(|| value.to_string()),
        );
    }
}

fn redacted_ssh_copy(host: &SshResourceConfig) -> SshResourceConfig {
    let mut stored = host.clone();
    stored.password.clear();
    stored.passphrase.clear();
    stored.jump_relay_password.clear();
    stored
}

pub fn redact_and_store_ssh_resources_with(
    backend: &dyn SecretBackend,
    hosts: &[SshResourceConfig],
) -> Vec<SshResourceConfig> {
    let mut ops = SecretBatch::new();
    for host in hosts {
        plan_ssh_secret_ops(host, &mut ops);
    }
    if backend.apply_batch(&ops).is_ok() {
        hosts.iter().map(redacted_ssh_copy).collect()
    } else {
        hosts.to_vec()
    }
}

pub fn hydrate_ssh_resources_with(
    backend: &dyn SecretBackend,
    hosts: &mut [SshResourceConfig],
) -> bool {
    let mut needed = Vec::new();
    let mut migrations = SecretBatch::new();

    for host in hosts.iter() {
        for (field, value) in [
            ("password", host.password.as_str()),
            ("passphrase", host.passphrase.as_str()),
            ("jump_relay_password", host.jump_relay_password.as_str()),
        ] {
            let key = secret_key("ssh", &host.id, field);
            if value.is_empty() {
                needed.push(key);
            } else {
                migrations.insert(key, Some(value.to_string()));
            }
        }
    }

    let fetched = if needed.is_empty() {
        BTreeMap::new()
    } else {
        backend.get_many(&needed).unwrap_or_default()
    };

    for host in hosts.iter_mut() {
        if host.password.is_empty() {
            if let Some(secret) = fetched.get(&secret_key("ssh", &host.id, "password")) {
                host.password = secret.clone();
            }
        }
        if host.passphrase.is_empty() {
            if let Some(secret) = fetched.get(&secret_key("ssh", &host.id, "passphrase")) {
                host.passphrase = secret.clone();
            }
        }
        if host.jump_relay_password.is_empty() {
            if let Some(secret) = fetched.get(&secret_key("ssh", &host.id, "jump_relay_password")) {
                host.jump_relay_password = secret.clone();
            }
        }
    }

    !migrations.is_empty() && backend.apply_batch(&migrations).is_ok()
}

pub fn redact_ssh_resources_for_disk(hosts: &[SshResourceConfig]) -> Vec<SshResourceConfig> {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return hosts.to_vec();
    }
    let backend = active_backend();
    redact_and_store_ssh_resources_with(backend.as_ref(), hosts)
}

pub fn hydrate_ssh_resources_from_keyring(hosts: &mut [SshResourceConfig]) -> bool {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return false;
    }
    let backend = active_backend();
    hydrate_ssh_resources_with(backend.as_ref(), hosts)
}

pub fn delete_ssh_resource_secrets(host_id: &str) {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return;
    }
    let backend = active_backend();
    let ops: SecretBatch = ["password", "passphrase", "jump_relay_password"]
        .into_iter()
        .map(|field| (secret_key("ssh", host_id, field), None))
        .collect();
    let _ = backend.apply_batch(&ops);
}

pub fn redact_and_store_object_storage_with(
    backend: &dyn SecretBackend,
    stores: &[ObjectStorageConfig],
) -> Vec<ObjectStorageConfig> {
    let mut ops = SecretBatch::new();
    for s3 in stores {
        ops.insert(
            secret_key("s3", &s3.id, "secret_access_key"),
            (!s3.secret_access_key.is_empty()).then(|| s3.secret_access_key.clone()),
        );
        ops.insert(
            secret_key("s3", &s3.id, "session_token"),
            s3.session_token.as_ref().filter(|t| !t.is_empty()).cloned(),
        );
    }
    if backend.apply_batch(&ops).is_ok() {
        stores
            .iter()
            .map(|s3| {
                let mut copy = s3.clone();
                copy.secret_access_key.clear();
                copy.session_token = None;
                copy
            })
            .collect()
    } else {
        stores.to_vec()
    }
}

pub fn hydrate_object_storage_with(
    backend: &dyn SecretBackend,
    stores: &mut [ObjectStorageConfig],
) -> bool {
    let mut needed = Vec::new();
    let mut migrations = SecretBatch::new();
    for s3 in stores.iter() {
        let sk_key = secret_key("s3", &s3.id, "secret_access_key");
        if s3.secret_access_key.is_empty() {
            needed.push(sk_key);
        } else {
            migrations.insert(sk_key, Some(s3.secret_access_key.clone()));
        }
        let tok_key = secret_key("s3", &s3.id, "session_token");
        match s3.session_token.as_deref() {
            Some(tok) if !tok.is_empty() => {
                migrations.insert(tok_key, Some(tok.to_string()));
            }
            _ => needed.push(tok_key),
        }
    }
    let fetched = if needed.is_empty() {
        BTreeMap::new()
    } else {
        backend.get_many(&needed).unwrap_or_default()
    };
    for s3 in stores.iter_mut() {
        if s3.secret_access_key.is_empty() {
            if let Some(secret) = fetched.get(&secret_key("s3", &s3.id, "secret_access_key")) {
                s3.secret_access_key = secret.clone();
            }
        }
        if s3.session_token.as_deref().is_none_or(str::is_empty) {
            if let Some(tok) = fetched.get(&secret_key("s3", &s3.id, "session_token")) {
                s3.session_token = Some(tok.clone());
            }
        }
    }
    !migrations.is_empty() && backend.apply_batch(&migrations).is_ok()
}

pub fn redact_object_storage_for_disk(stores: &[ObjectStorageConfig]) -> Vec<ObjectStorageConfig> {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return stores.to_vec();
    }
    let backend = active_backend();
    redact_and_store_object_storage_with(backend.as_ref(), stores)
}

pub fn hydrate_object_storage_from_keyring(stores: &mut [ObjectStorageConfig]) -> bool {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return false;
    }
    let backend = active_backend();
    hydrate_object_storage_with(backend.as_ref(), stores)
}

pub fn delete_object_storage_secrets(store_id: &str) {
    if cfg!(test) || velodeck_core::is_bench_mode() {
        return;
    }
    let backend = active_backend();
    let ops: SecretBatch = ["secret_access_key", "session_token"]
        .into_iter()
        .map(|field| (secret_key("s3", store_id, field), None))
        .collect();
    let _ = backend.apply_batch(&ops);
}

