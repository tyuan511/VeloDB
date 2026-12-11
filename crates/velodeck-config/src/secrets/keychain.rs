use super::{
    master_key_cache, LegacyKeyringSource, MasterKeyStore, KEYRING_MASTER_KEY_ACCOUNT,
    KEYRING_SERVICE, LEGACY_KEYRING_VAULT_ACCOUNT, LEGACY_VELODB_KEYRING_SERVICE,
    LEGACY_VELODB_MASTER_KEY_ACCOUNT, MASTER_KEY_LEN,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use keyring::{Entry, Error as KeyringError};
use std::collections::BTreeMap;
#[cfg(all(target_os = "macos", not(test)))]
use std::io::Write;
use std::path::PathBuf;

/// Verify that `--keychain-helper` was spawned directly by the exact same
/// VeloDeck executable rather than an arbitrary local process trying to use the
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
        return Err(anyhow::anyhow!("keychain helper must be spawned by VeloDeck"));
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
        "get-legacy-velodb-master-key" => {
            let entry = Entry::new(
                LEGACY_VELODB_KEYRING_SERVICE,
                LEGACY_VELODB_MASTER_KEY_ACCOUNT,
            )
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

pub(super) fn decode_master_key_b64(encoded: &str) -> Result<[u8; MASTER_KEY_LEN], String> {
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
pub(super) struct OsKeychainMasterKeyStore;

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

    fn load_legacy_velodb_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
        #[cfg(all(target_os = "macos", not(test)))]
        if let Some(res) = run_macos_keychain_helper("get-legacy-velodb-master-key", None) {
            let out = res?;
            if let Some(encoded) = out.strip_prefix("FOUND\n") {
                let key = decode_master_key_b64(encoded)?;
                let mut guard = master_key_cache()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *guard = Some(key);
                return Ok(Some(key));
            }
            if out.starts_with("NOT_FOUND") {
                return Ok(None);
            }
        }

        let entry = Entry::new(
            LEGACY_VELODB_KEYRING_SERVICE,
            LEGACY_VELODB_MASTER_KEY_ACCOUNT,
        )
        .map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(encoded) => {
                let key = decode_master_key_b64(&encoded)?;
                let mut guard = master_key_cache()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *guard = Some(key);
                Ok(Some(key))
            }
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

pub(super) struct OsLegacyKeyringSource;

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



