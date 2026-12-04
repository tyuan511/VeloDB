use crate::adapter::ConnectionConfig;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use keyring::{Entry, Error as KeyringError};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use url::Url;

const KEYRING_SERVICE: &str = "com.velodb.desktop";
/// Single 256-bit master encryption key stored in the OS Keychain.
/// All actual credentials live locally in `~/.config/velodb/secrets.vault`
/// encrypted with AES-256-GCM using this key.
const KEYRING_MASTER_KEY_ACCOUNT: &str = "velodb_master_key_v1";
/// Legacy single-entry JSON vault previously stored directly in the OS Keychain.
/// Automatically migrated into the local encrypted vault on first access.
const LEGACY_KEYRING_VAULT_ACCOUNT: &str = "velodb_vault_v1";
const ENCRYPTED_VAULT_FILENAME: &str = "secrets.vault";

const VAULT_ENVELOPE_VERSION: u32 = 1;
const VAULT_ALG_AES_256_GCM: &str = "aes-256-gcm";
const VAULT_AAD_V1: &[u8] = b"velodb-secrets-vault-v1";
const MASTER_KEY_LEN: usize = 32;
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

fn encrypt_vault_map(
    key: &[u8; MASTER_KEY_LEN],
    map: &BTreeMap<String, String>,
) -> Result<String, String> {
    let plaintext = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    let nonce_bytes = generate_random_bytes::<NONCE_LEN>()?;
    let unbound = UnboundKey::new(&AES_256_GCM, key)
        .map_err(|_| "invalid AES-256-GCM master key".to_string())?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut in_out = plaintext;
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::from(VAULT_AAD_V1), &mut in_out)
        .map_err(|_| "failed to encrypt secrets vault".to_string())?;

    let envelope = EncryptedVaultEnvelope {
        version: VAULT_ENVELOPE_VERSION,
        alg: VAULT_ALG_AES_256_GCM.to_string(),
        nonce: BASE64.encode(nonce_bytes),
        ciphertext: BASE64.encode(&in_out),
    };
    serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())
}

fn decrypt_vault_map(
    key: &[u8; MASTER_KEY_LEN],
    raw: &str,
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
        .open_in_place(nonce, Aad::from(VAULT_AAD_V1), &mut ciphertext)
        .map_err(|_| "failed to decrypt secrets vault (wrong key or tampered file)".to_string())?;
    serde_json::from_slice(plaintext)
        .map_err(|e| format!("invalid decrypted secrets vault JSON: {e}"))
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
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
        .join("velodb")
}

/// Abstracts where the 256-bit master encryption key lives (OS Keychain in
/// production, in-memory fakes in unit tests).
trait MasterKeyStore {
    fn load_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String>;
    fn store_key(&self, key: &[u8; MASTER_KEY_LEN]) -> Result<(), String>;
}

/// Abstracts reading/deleting legacy credentials that older versions stored
/// directly in the OS Keychain before switching to a local encrypted vault.
trait LegacyKeyringSource {
    fn read_legacy_vault(&self) -> Result<Option<BTreeMap<String, String>>, String>;
    fn delete_legacy_vault(&self);
    fn read_legacy_account(&self, account: &str) -> Result<Option<String>, String>;
    fn delete_legacy_account(&self, account: &str);
}

static MASTER_KEY_CACHE: OnceLock<Mutex<Option<[u8; MASTER_KEY_LEN]>>> = OnceLock::new();
static VAULT_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn master_key_cache() -> &'static Mutex<Option<[u8; MASTER_KEY_LEN]>> {
    MASTER_KEY_CACHE.get_or_init(|| Mutex::new(None))
}

fn vault_io_lock() -> &'static Mutex<()> {
    VAULT_IO_LOCK.get_or_init(|| Mutex::new(()))
}

/// Verify that `--keychain-helper` was spawned directly by the exact same
/// VeloDB executable rather than an arbitrary local process trying to use the
/// signed binary as a Keychain oracle.
#[cfg(target_os = "macos")]
fn verify_keychain_helper_parent() -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn getppid() -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut u8, buffersize: u32) -> i32;
    }

    let ppid = unsafe { getppid() };
    if ppid <= 1 {
        return Err(anyhow::anyhow!("keychain helper must be spawned by VeloDB"));
    }
    let mut buf = [0u8; 4096];
    let len = unsafe { proc_pidpath(ppid, buf.as_mut_ptr(), buf.len() as u32) };
    if len <= 0 {
        return Err(anyhow::anyhow!("unable to verify keychain helper parent process"));
    }
    let parent_raw = PathBuf::from(OsStr::from_bytes(&buf[..len as usize]));
    let self_raw = std::env::current_exe()
        .map_err(|e| anyhow::anyhow!("unable to resolve current executable: {e}"))?;
    let parent_canon = std::fs::canonicalize(&parent_raw).unwrap_or(parent_raw);
    let self_canon = std::fs::canonicalize(&self_raw).unwrap_or(self_raw);
    if parent_canon != self_canon {
        return Err(anyhow::anyhow!(
            "refusing keychain-helper request from unauthorized parent process"
        ));
    }
    Ok(())
}

/// Short-lived self-subprocess entrypoint for macOS Keychain reads/writes.
///
/// On macOS, calling `Security.framework`'s legacy Keychain APIs (`SecKeychain*`,
/// used by the `keyring` crate) loads the entire `login.keychain-db` (~15-25 MB)
/// into an in-process `Security::AtomicBufferedFile` malloc buffer that is NEVER
/// freed for the lifetime of the process. Executing the one-time master-key
/// lookup inside a ~15 ms child of the exact same signed binary keeps the Keychain
/// ACL identical while reclaiming the entire ~22 MB buffer immediately on exit.
#[cfg(target_os = "macos")]
pub fn keychain_helper_main() -> anyhow::Result<()> {
    use std::io::Read;
    verify_keychain_helper_parent()?;

    let op = std::env::args().nth(2).unwrap_or_default();
    let mut stdin_buf = String::new();
    std::io::stdin()
        .read_to_string(&mut stdin_buf)
        .map_err(|e| anyhow::anyhow!("failed to read keychain-helper stdin: {e}"))?;

    match op.as_str() {
        "get-master-key" => {
            let entry = Entry::new(KEYRING_SERVICE, KEYRING_MASTER_KEY_ACCOUNT)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            match entry.get_password() {
                Ok(encoded) => {
                    print!("FOUND\n{}", encoded.trim());
                }
                Err(KeyringError::NoEntry) => {
                    println!("NOT_FOUND");
                }
                Err(err) => return Err(anyhow::anyhow!("{err}")),
            }
        }
        "set-master-key" => {
            let encoded = stdin_buf.trim();
            // Validate strictly before touching Keychain so truncated/empty stdin
            // can never overwrite the real master key.
            decode_master_key_b64(encoded).map_err(|e| anyhow::anyhow!("{e}"))?;
            let entry = Entry::new(KEYRING_SERVICE, KEYRING_MASTER_KEY_ACCOUNT)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            entry
                .set_password(encoded)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("OK");
        }
        "get-legacy-vault" => {
            let entry = Entry::new(KEYRING_SERVICE, LEGACY_KEYRING_VAULT_ACCOUNT)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            match entry.get_password() {
                Ok(raw) => print!("FOUND\n{raw}"),
                Err(KeyringError::NoEntry) => println!("NOT_FOUND"),
                Err(err) => return Err(anyhow::anyhow!("{err}")),
            }
        }
        "del-legacy-vault" => {
            if let Ok(entry) = Entry::new(KEYRING_SERVICE, LEGACY_KEYRING_VAULT_ACCOUNT) {
                let _ = entry.delete_credential();
            }
            println!("OK");
        }
        "get-legacy-account" => {
            if stdin_buf.is_empty() {
                return Err(anyhow::anyhow!("missing legacy account name"));
            }
            let entry = Entry::new(KEYRING_SERVICE, &stdin_buf)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            match entry.get_password() {
                Ok(secret) => print!("FOUND\n{secret}"),
                Err(KeyringError::NoEntry) => println!("NOT_FOUND"),
                Err(err) => return Err(anyhow::anyhow!("{err}")),
            }
        }
        "del-legacy-account" => {
            if !stdin_buf.is_empty() {
                if let Ok(entry) = Entry::new(KEYRING_SERVICE, &stdin_buf) {
                    let _ = entry.delete_credential();
                }
            }
            println!("OK");
        }
        other => {
            return Err(anyhow::anyhow!("unknown keychain-helper op: {other}"));
        }
    }
    Ok(())
}

#[cfg(all(target_os = "macos", not(test)))]
fn run_macos_keychain_helper(op: &str, stdin_payload: Option<&str>) -> Option<Result<String, String>> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().ok()?;
    let mut child = Command::new(exe)
        .arg("--keychain-helper")
        .arg(op)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(payload) = stdin_payload {
        if let Some(mut stdin) = child.stdin.take() {
            if let Err(err) = stdin.write_all(payload.as_bytes()) {
                let _ = child.wait();
                return Some(Err(format!("failed to send payload to keychain helper: {err}")));
            }
        }
    } else {
        drop(child.stdin.take());
    }
    let output = child.wait_with_output().ok()?;
    if output.status.success() {
        Some(Ok(String::from_utf8_lossy(&output.stdout).into_owned()))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Some(Err(if stderr.is_empty() {
            format!("keychain helper exited with {}", output.status)
        } else {
            stderr
        }))
    }
}

fn decode_master_key_b64(encoded: &str) -> Result<[u8; MASTER_KEY_LEN], String> {
    let decoded = BASE64
        .decode(encoded.trim())
        .map_err(|e| format!("invalid master key encoding in keyring: {e}"))?;
    decoded
        .try_into()
        .map_err(|_| "invalid master key length in keyring".to_string())
}

/// Stores ONLY the single 256-bit master key in the OS Keychain and caches it
/// in process memory after the first read so subsequent saves/loads never hit
/// the Keychain.
struct OsKeychainMasterKeyStore;

impl MasterKeyStore for OsKeychainMasterKeyStore {
    fn load_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
        let mut guard = master_key_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(key) = *guard {
            return Ok(Some(key));
        }

        #[cfg(all(target_os = "macos", not(test)))]
        if let Some(res) = run_macos_keychain_helper("get-master-key", None) {
            let out = res?;
            if let Some(encoded) = out.strip_prefix("FOUND\n") {
                let key = decode_master_key_b64(encoded)?;
                *guard = Some(key);
                return Ok(Some(key));
            }
            if out.starts_with("NOT_FOUND") {
                return Ok(None);
            }
        }

        let entry = Entry::new(KEYRING_SERVICE, KEYRING_MASTER_KEY_ACCOUNT)
            .map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(encoded) => {
                let key = decode_master_key_b64(&encoded)?;
                *guard = Some(key);
                Ok(Some(key))
            }
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn store_key(&self, key: &[u8; MASTER_KEY_LEN]) -> Result<(), String> {
        let mut guard = master_key_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let encoded = BASE64.encode(key);

        #[cfg(all(target_os = "macos", not(test)))]
        if let Some(res) = run_macos_keychain_helper("set-master-key", Some(&encoded)) {
            let out = res?;
            if out.trim() == "OK" {
                *guard = Some(*key);
                return Ok(());
            }
            return Err(format!("unexpected keychain helper response: {}", out.trim()));
        }

        let entry = Entry::new(KEYRING_SERVICE, KEYRING_MASTER_KEY_ACCOUNT)
            .map_err(|e| e.to_string())?;
        entry.set_password(&encoded).map_err(|e| e.to_string())?;
        *guard = Some(*key);
        Ok(())
    }
}

struct OsLegacyKeyringSource;

impl LegacyKeyringSource for OsLegacyKeyringSource {
    fn read_legacy_vault(&self) -> Result<Option<BTreeMap<String, String>>, String> {
        #[cfg(all(target_os = "macos", not(test)))]
        if let Some(res) = run_macos_keychain_helper("get-legacy-vault", None) {
            let out = res?;
            if let Some(raw) = out.strip_prefix("FOUND\n") {
                return serde_json::from_str(raw)
                    .map(Some)
                    .map_err(|e| format!("invalid legacy keyring vault JSON: {e}"));
            }
            if out.starts_with("NOT_FOUND") {
                return Ok(None);
            }
        }

        let entry = Entry::new(KEYRING_SERVICE, LEGACY_KEYRING_VAULT_ACCOUNT)
            .map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|e| format!("invalid legacy keyring vault JSON: {e}")),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn delete_legacy_vault(&self) {
        #[cfg(all(target_os = "macos", not(test)))]
        if matches!(
            run_macos_keychain_helper("del-legacy-vault", None),
            Some(Ok(ref out)) if out.trim() == "OK"
        ) {
            return;
        }
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, LEGACY_KEYRING_VAULT_ACCOUNT) {
            let _ = entry.delete_credential();
        }
    }

    fn read_legacy_account(&self, account: &str) -> Result<Option<String>, String> {
        #[cfg(all(target_os = "macos", not(test)))]
        if let Some(res) = run_macos_keychain_helper("get-legacy-account", Some(account)) {
            let out = res?;
            if let Some(secret) = out.strip_prefix("FOUND\n") {
                return Ok(Some(secret.to_string()));
            }
            if out.starts_with("NOT_FOUND") {
                return Ok(None);
            }
        }

        let entry = Entry::new(KEYRING_SERVICE, account).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn delete_legacy_account(&self, account: &str) {
        #[cfg(all(target_os = "macos", not(test)))]
        if matches!(
            run_macos_keychain_helper("del-legacy-account", Some(account)),
            Some(Ok(ref out)) if out.trim() == "OK"
        ) {
            return;
        }
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, account) {
            let _ = entry.delete_credential();
        }
    }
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
        let key = self.key_store.load_key()?.ok_or_else(|| {
            "master key missing from OS keyring for existing secrets vault".to_string()
        })?;
        decrypt_vault_map(&key, &raw).map(Some)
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
/// touch the user's real OS Keychain or `~/.config/velodb/secrets.vault`.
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
    cfg: &crate::config::sync::SyncConfig,
) -> crate::config::sync::SyncConfig {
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
    cfg: &mut crate::config::sync::SyncConfig,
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
    cfg: &crate::config::sync::SyncConfig,
) -> crate::config::sync::SyncConfig {
    if cfg!(test) || crate::bench::bench_config().is_some() {
        return cfg.clone();
    }
    let backend = active_backend();
    redact_and_store_sync_config_with(backend.as_ref(), cfg)
}

pub fn hydrate_sync_config_from_keyring(cfg: &mut crate::config::sync::SyncConfig) -> bool {
    if cfg!(test) || crate::bench::bench_config().is_some() {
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
    if cfg!(test) || crate::bench::bench_config().is_some() {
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
    if cfg!(test) || crate::bench::bench_config().is_some() {
        return false;
    }
    let backend = active_backend();
    hydrate_connections_with(backend.as_ref(), scope, conns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::SshTunnelConfig;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryBackend {
        data: RefCell<HashMap<String, String>>,
        fail_writes: bool,
        batch_calls: Cell<usize>,
        get_many_calls: Cell<usize>,
    }

    impl SecretBackend for MemoryBackend {
        fn get(&self, account: &str) -> Result<Option<String>, String> {
            Ok(self.data.borrow().get(account).cloned())
        }

        fn get_many(&self, accounts: &[String]) -> Result<BTreeMap<String, String>, String> {
            self.get_many_calls.set(self.get_many_calls.get() + 1);
            let data = self.data.borrow();
            let mut out = BTreeMap::new();
            for account in accounts {
                if let Some(v) = data.get(account) {
                    out.insert(account.clone(), v.clone());
                }
            }
            Ok(out)
        }

        fn set(&self, account: &str, secret: &str) -> Result<(), String> {
            if self.fail_writes {
                return Err("keyring unavailable".into());
            }
            self.data
                .borrow_mut()
                .insert(account.to_string(), secret.to_string());
            Ok(())
        }

        fn delete(&self, account: &str) -> Result<(), String> {
            self.data.borrow_mut().remove(account);
            Ok(())
        }

        fn apply_batch(&self, ops: &SecretBatch) -> Result<(), String> {
            self.batch_calls.set(self.batch_calls.get() + 1);
            for (account, value) in ops {
                match value {
                    Some(secret) => self.set(account, secret)?,
                    None => self.delete(account)?,
                }
            }
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeMasterKeyStore {
        key: RefCell<Option<[u8; MASTER_KEY_LEN]>>,
        fail_load: Cell<bool>,
        fail_store: Cell<bool>,
        load_calls: Cell<usize>,
        store_calls: Cell<usize>,
    }

    impl MasterKeyStore for FakeMasterKeyStore {
        fn load_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
            self.load_calls.set(self.load_calls.get() + 1);
            if self.fail_load.get() {
                return Err("keychain locked".into());
            }
            Ok(*self.key.borrow())
        }

        fn store_key(&self, key: &[u8; MASTER_KEY_LEN]) -> Result<(), String> {
            self.store_calls.set(self.store_calls.get() + 1);
            if self.fail_store.get() {
                return Err("keychain write denied".into());
            }
            *self.key.borrow_mut() = Some(*key);
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeLegacySource {
        vault: RefCell<Option<BTreeMap<String, String>>>,
        accounts: RefCell<BTreeMap<String, String>>,
        vault_deleted: Cell<bool>,
        deleted_accounts: RefCell<Vec<String>>,
        read_vault_calls: Cell<usize>,
    }

    impl LegacyKeyringSource for FakeLegacySource {
        fn read_legacy_vault(&self) -> Result<Option<BTreeMap<String, String>>, String> {
            self.read_vault_calls.set(self.read_vault_calls.get() + 1);
            Ok(self.vault.borrow().clone())
        }

        fn delete_legacy_vault(&self) {
            self.vault_deleted.set(true);
            *self.vault.borrow_mut() = None;
        }

        fn read_legacy_account(&self, account: &str) -> Result<Option<String>, String> {
            Ok(self.accounts.borrow().get(account).cloned())
        }

        fn delete_legacy_account(&self, account: &str) {
            self.deleted_accounts.borrow_mut().push(account.to_string());
            self.accounts.borrow_mut().remove(account);
        }
    }

    fn batch<const N: usize>(pairs: [(&str, Option<&str>); N]) -> SecretBatch {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
            .collect()
    }

    fn make_encrypted_backend(
        dir: &tempfile::TempDir,
        key_store: FakeMasterKeyStore,
        legacy: Option<FakeLegacySource>,
    ) -> EncryptedFileVaultBackend<FakeMasterKeyStore, FakeLegacySource> {
        EncryptedFileVaultBackend {
            path: dir.path().join(ENCRYPTED_VAULT_FILENAME),
            key_store,
            legacy,
        }
    }

    #[test]
    fn redact_store_and_hydrate_roundtrips_all_credentials() {
        let backend = MemoryBackend::default();
        let mut conn =
            ConnectionConfig::from_uri("postgresql://admin:s3cr3t@db.internal:5432/app").unwrap();
        conn.ssh = Some(SshTunnelConfig {
            enabled: true,
            host: "bastion.internal".into(),
            port: 22,
            username: "ops".into(),
            auth_type: "key".into(),
            private_key_path: "~/.ssh/id_ed25519".into(),
            passphrase: Some("key-pass".into()),
            password: Some("ssh-pass".into()),
        });

        let redacted = redact_and_store_connection(&backend, "conn", &conn);
        assert!(redacted.password.is_empty());
        assert_eq!(redacted.ssh.as_ref().unwrap().password, None);
        assert_eq!(redacted.ssh.as_ref().unwrap().passphrase, None);

        let mut restored = redacted;
        assert!(!hydrate_connection(&backend, "conn", &mut restored));
        assert_eq!(restored.password, "s3cr3t");
        assert_eq!(
            restored.ssh.as_ref().unwrap().password.as_deref(),
            Some("ssh-pass")
        );
        assert_eq!(
            restored.ssh.as_ref().unwrap().passphrase.as_deref(),
            Some("key-pass")
        );
    }

    #[test]
    fn legacy_plaintext_migrates_and_driver_uri_password_is_scrubbed() {
        let backend = MemoryBackend::default();
        let mut conn =
            ConnectionConfig::from_uri("redis://default:r3d1s@cache.internal:6379/0").unwrap();
        assert!(hydrate_connection(&backend, "conn", &mut conn));

        let redacted = redact_and_store_connection(&backend, "conn", &conn);
        assert_eq!(
            redacted.driver_uri.as_deref(),
            Some("redis://default@cache.internal:6379/0")
        );

        let mut reloaded = redacted;
        assert!(!hydrate_connection(&backend, "conn", &mut reloaded));
        assert_eq!(
            reloaded.driver_uri.as_deref(),
            Some("redis://default:r3d1s@cache.internal:6379/0")
        );
    }

    #[test]
    fn unavailable_keyring_preserves_credentials_instead_of_dropping_them() {
        let backend = MemoryBackend {
            fail_writes: true,
            ..Default::default()
        };
        let conn =
            ConnectionConfig::from_uri("postgresql://admin:s3cr3t@db.internal:5432/app").unwrap();
        let kept = redact_and_store_connection(&backend, "conn", &conn);
        assert_eq!(kept.password, "s3cr3t");
    }

    #[test]
    fn apply_to_vault_reports_whether_a_batch_changed_anything() {
        let mut vault = BTreeMap::new();
        assert!(apply_to_vault(&mut vault, &batch([("a", Some("1"))])));
        assert!(!apply_to_vault(&mut vault, &batch([("a", Some("1"))])));
        assert!(apply_to_vault(&mut vault, &batch([("a", Some("2"))])));
        assert!(!apply_to_vault(&mut vault, &batch([("b", None)])));
        assert!(apply_to_vault(&mut vault, &batch([("a", None)])));
        assert!(vault.is_empty());
    }

    #[test]
    fn redact_and_store_connection_is_a_single_batch() {
        let backend = MemoryBackend::default();
        let conn =
            ConnectionConfig::from_uri("postgresql://admin:s3cr3t@db.internal:5432/app").unwrap();
        let redacted = redact_and_store_connection(&backend, "conn", &conn);
        assert!(redacted.password.is_empty());
        assert_eq!(backend.batch_calls.get(), 1);
        let stored_keys = backend.data.borrow().keys().cloned().collect::<Vec<_>>();
        assert_eq!(stored_keys, vec![format!("conn:{}:db_password", conn.id)]);

        let mut restored = redacted;
        assert!(!hydrate_connection(&backend, "conn", &mut restored));
        assert_eq!(restored.password, "s3cr3t");
    }

    #[test]
    fn planning_and_hydrating_many_connections_are_single_batches() {
        let backend = MemoryBackend::default();
        let mut conns = Vec::new();
        for i in 0..3 {
            let uri = format!("mysql://u{i}:") + "pw{}" + &format!("@db{i}/schema");
            let mut conn = ConnectionConfig::from_uri(&uri).unwrap();
            conn.id = format!("conn-{i}");
            if i == 1 {
                conn.ssh = Some(SshTunnelConfig {
                    enabled: true,
                    host: "bastion".into(),
                    port: 22,
                    username: "ops".into(),
                    auth_type: "password".into(),
                    private_key_path: String::new(),
                    passphrase: None,
                    password: Some("ssh-pw".into()),
                });
            }
            conns.push(conn);
        }

        let mut ops = SecretBatch::new();
        for conn in &conns {
            plan_connection_secret_ops("conn", conn, &mut ops);
        }
        assert_eq!(ops.len(), 12);
        assert!(backend.apply_batch(&ops).is_ok());
        assert_eq!(backend.batch_calls.get(), 1);

        let mut restored: Vec<ConnectionConfig> =
            conns.iter().map(redacted_connection_copy).collect();
        for conn in &restored {
            assert!(conn.password.is_empty());
            assert!(conn.ssh.as_ref().is_none_or(|ssh| ssh.password.is_none()));
        }

        assert!(!hydrate_connections_with(&backend, "conn", &mut restored));
        assert_eq!(backend.get_many_calls.get(), 1);
        for (a, b) in conns.iter().zip(&restored) {
            assert_eq!(a.password, b.password);
            assert_eq!(a.ssh, b.ssh);
        }
    }

    #[test]
    fn encrypted_vault_stores_ciphertext_on_disk_and_only_master_key_in_key_store() {
        let dir = tempfile::tempdir().unwrap();
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), None);

        let conn =
            ConnectionConfig::from_uri("postgresql://admin:top-secret-pw@db.internal:5432/app")
                .unwrap();
        let redacted = redact_and_store_connection(&backend, "conn", &conn);
        assert!(redacted.password.is_empty());
        // Master key was generated and written once.
        assert_eq!(backend.key_store.store_calls.get(), 1);
        assert!(backend.key_store.key.borrow().is_some());

        // File on disk must be encrypted JSON envelope, never containing plaintext.
        let vault_path = dir.path().join(ENCRYPTED_VAULT_FILENAME);
        let on_disk = std::fs::read_to_string(&vault_path).unwrap();
        assert!(!on_disk.contains("top-secret-pw"));
        assert!(!on_disk.contains(&conn.id));
        let envelope: EncryptedVaultEnvelope = serde_json::from_str(&on_disk).unwrap();
        assert_eq!(envelope.version, VAULT_ENVELOPE_VERSION);
        assert_eq!(envelope.alg, VAULT_ALG_AES_256_GCM);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&vault_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Hydrate back from encrypted vault.
        let mut restored = redacted;
        assert!(!hydrate_connection(&backend, "conn", &mut restored));
        assert_eq!(restored.password, "top-secret-pw");

        // Saving identical credentials is a no-op (file ciphertext & nonce stay untouched).
        let _ = redact_and_store_connection(&backend, "conn", &restored);
        let on_disk_after_noop = std::fs::read_to_string(&vault_path).unwrap();
        assert_eq!(on_disk, on_disk_after_noop);
        assert_eq!(backend.key_store.store_calls.get(), 1);

        // Changing password rotates the nonce and never writes to the key store again.
        restored.password = "rotated-secret-pw".into();
        let _ = redact_and_store_connection(&backend, "conn", &restored);
        let on_disk_after_change = std::fs::read_to_string(&vault_path).unwrap();
        let envelope2: EncryptedVaultEnvelope = serde_json::from_str(&on_disk_after_change).unwrap();
        assert_ne!(envelope.nonce, envelope2.nonce);
        assert!(!on_disk_after_change.contains("rotated-secret-pw"));
        assert_eq!(backend.key_store.store_calls.get(), 1);
    }

    #[test]
    fn encrypted_vault_rejects_tampered_ciphertext_and_wrong_key() {
        let dir = tempfile::tempdir().unwrap();
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), None);
        backend.set("conn:1:db_password", "secret-value").unwrap();

        // Wrong master key cannot decrypt.
        let wrong_key = generate_random_bytes::<MASTER_KEY_LEN>().unwrap();
        let vault_path = dir.path().join(ENCRYPTED_VAULT_FILENAME);
        let raw = std::fs::read_to_string(&vault_path).unwrap();
        assert!(decrypt_vault_map(&wrong_key, &raw).is_err());

        // Tampering with ciphertext fails GCM authentication.
        let mut envelope: EncryptedVaultEnvelope = serde_json::from_str(&raw).unwrap();
        let mut ct = BASE64.decode(&envelope.ciphertext).unwrap();
        ct[0] ^= 0xff;
        envelope.ciphertext = BASE64.encode(&ct);
        std::fs::write(&vault_path, serde_json::to_string(&envelope).unwrap()).unwrap();

        assert!(backend.get("conn:1:db_password").is_err());
        // Refusing to overwrite a corrupted vault preserves user data instead of clobbering it.
        assert!(backend.set("conn:2:db_password", "other").is_err());
    }

    #[test]
    fn missing_master_key_never_overwrites_existing_encrypted_vault() {
        let dir = tempfile::tempdir().unwrap();
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), None);
        backend.set("conn:1:db_password", "secret-value").unwrap();
        let vault_path = dir.path().join(ENCRYPTED_VAULT_FILENAME);
        let original_on_disk = std::fs::read_to_string(&vault_path).unwrap();

        // Simulate master key missing from Keychain while secrets.vault exists.
        *backend.key_store.key.borrow_mut() = None;

        assert!(backend.get("conn:1:db_password").is_err());
        let conn =
            ConnectionConfig::from_uri("postgresql://admin:new-pw@db.internal:5432/app").unwrap();
        let kept = redact_and_store_connection(&backend, "conn", &conn);
        // Preserves plaintext on caller side and leaves existing encrypted file intact.
        assert_eq!(kept.password, "new-pw");
        assert_eq!(std::fs::read_to_string(&vault_path).unwrap(), original_on_disk);
        assert_eq!(backend.key_store.store_calls.get(), 1);
    }

    #[test]
    fn noop_delete_without_existing_vault_does_not_create_key_or_file() {
        let dir = tempfile::tempdir().unwrap();
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), None);

        let conn = ConnectionConfig::from_uri("sqlite:///tmp/local.db").unwrap();
        let _ = redact_and_store_connection(&backend, "conn", &conn);

        assert_eq!(backend.key_store.store_calls.get(), 0);
        assert!(!dir.path().join(ENCRYPTED_VAULT_FILENAME).exists());
    }

    #[test]
    fn migrates_legacy_keychain_vault_on_first_read_and_deletes_legacy_entry() {
        let dir = tempfile::tempdir().unwrap();
        let mut legacy_map = BTreeMap::new();
        legacy_map.insert("conn:c1:db_password".to_string(), "legacy-pw".to_string());
        let legacy = FakeLegacySource {
            vault: RefCell::new(Some(legacy_map)),
            ..Default::default()
        };
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), Some(legacy));

        // First read migrates legacy vault into encrypted local file and deletes legacy entry.
        assert_eq!(
            backend.get("conn:c1:db_password").unwrap().as_deref(),
            Some("legacy-pw")
        );
        assert!(dir.path().join(ENCRYPTED_VAULT_FILENAME).exists());
        assert!(backend.legacy.as_ref().unwrap().vault_deleted.get());
        assert_eq!(backend.key_store.store_calls.get(), 1);

        // Subsequent reads use the local encrypted file and never touch legacy Keychain again.
        let calls_before = backend.legacy.as_ref().unwrap().read_vault_calls.get();
        assert_eq!(
            backend.get("conn:c1:db_password").unwrap().as_deref(),
            Some("legacy-pw")
        );
        assert_eq!(
            backend.legacy.as_ref().unwrap().read_vault_calls.get(),
            calls_before
        );
    }

    #[test]
    fn migrates_legacy_keychain_vault_when_first_operation_is_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut legacy_map = BTreeMap::new();
        legacy_map.insert("conn:old:db_password".to_string(), "old-pw".to_string());
        let legacy = FakeLegacySource {
            vault: RefCell::new(Some(legacy_map)),
            ..Default::default()
        };
        let backend = make_encrypted_backend(&dir, FakeMasterKeyStore::default(), Some(legacy));

        backend.set("sync:webdav_password", "dav-pw").unwrap();
        assert!(backend.legacy.as_ref().unwrap().vault_deleted.get());
        assert_eq!(
            backend.get("conn:old:db_password").unwrap().as_deref(),
            Some("old-pw")
        );
        assert_eq!(
            backend.get("sync:webdav_password").unwrap().as_deref(),
            Some("dav-pw")
        );
    }

    #[test]
    fn migrates_legacy_per_account_entries_and_preserves_them_if_key_store_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut legacy_accounts = BTreeMap::new();
        legacy_accounts.insert("conn:c1:db_password".to_string(), "ancient-pw".to_string());
        let legacy = FakeLegacySource {
            accounts: RefCell::new(legacy_accounts),
            ..Default::default()
        };
        let key_store = FakeMasterKeyStore::default();
        key_store.fail_store.set(true);
        let backend = make_encrypted_backend(&dir, key_store, Some(legacy));

        // Even if storing the new master key fails, read still succeeds and legacy is NOT deleted.
        assert_eq!(
            backend.get("conn:c1:db_password").unwrap().as_deref(),
            Some("ancient-pw")
        );
        assert!(backend
            .legacy
            .as_ref()
            .unwrap()
            .deleted_accounts
            .borrow()
            .is_empty());
        assert!(!dir.path().join(ENCRYPTED_VAULT_FILENAME).exists());

        // Once key store succeeds, migration persists encrypted file and deletes legacy entry.
        backend.key_store.fail_store.set(false);
        assert_eq!(
            backend.get("conn:c1:db_password").unwrap().as_deref(),
            Some("ancient-pw")
        );
        assert!(dir.path().join(ENCRYPTED_VAULT_FILENAME).exists());
        assert_eq!(
            *backend.legacy.as_ref().unwrap().deleted_accounts.borrow(),
            vec!["conn:c1:db_password".to_string()]
        );
    }
}
