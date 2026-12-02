use crate::adapter::ConnectionConfig;
use keyring::{Entry, Error as KeyringError};
use std::collections::BTreeMap;
use std::path::PathBuf;
use url::Url;

const KEYRING_SERVICE: &str = "com.velodb.desktop";
const KEYRING_VAULT_ACCOUNT: &str = "velodb_vault_v1";

pub trait SecretBackend {
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str) -> Result<(), String>;
}

pub struct OsKeyringBackend;

impl OsKeyringBackend {
    fn read_vault(&self) -> Result<BTreeMap<String, String>, String> {
        let entry = Entry::new(KEYRING_SERVICE, KEYRING_VAULT_ACCOUNT).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(raw) => serde_json::from_str(&raw).map_err(|e| e.to_string()),
            Err(KeyringError::NoEntry) => Ok(BTreeMap::new()),
            Err(err) => Err(err.to_string()),
        }
    }

    fn write_vault(&self, map: &BTreeMap<String, String>) -> Result<(), String> {
        let entry = Entry::new(KEYRING_SERVICE, KEYRING_VAULT_ACCOUNT).map_err(|e| e.to_string())?;
        let raw = serde_json::to_string(map).map_err(|e| e.to_string())?;
        entry.set_password(&raw).map_err(|e| e.to_string())
    }
}

impl SecretBackend for OsKeyringBackend {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        let mut vault = self.read_vault()?;
        if let Some(val) = vault.get(account).cloned() {
            return Ok(Some(val));
        }
        // Fallback: migrate legacy per-account Keychain entry into the single vault
        if let Ok(legacy_entry) = Entry::new(KEYRING_SERVICE, account) {
            if let Ok(secret) = legacy_entry.get_password() {
                vault.insert(account.to_string(), secret.clone());
                if self.write_vault(&vault).is_ok() {
                    let _ = legacy_entry.delete_credential();
                }
                return Ok(Some(secret));
            }
        }
        Ok(None)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let mut vault = self.read_vault()?;
        vault.insert(account.to_string(), secret.to_string());
        self.write_vault(&vault)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        let mut vault = self.read_vault()?;
        if vault.remove(account).is_some() {
            self.write_vault(&vault)?;
        }
        Ok(())
    }
}

/// Local `0600` JSON vault used in debug builds so recompiling unsigned binaries
/// never triggers repeated macOS Keychain authorization dialogs.
struct DevFileVaultBackend {
    path: PathBuf,
}

impl DevFileVaultBackend {
    fn new() -> Self {
        let dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("velodb");
        Self {
            path: dir.join("secrets.dev.json"),
        }
    }

    fn read_map(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let raw = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, raw).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

impl SecretBackend for DevFileVaultBackend {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.read_map().get(account).cloned())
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
}

fn active_backend() -> Box<dyn SecretBackend> {
    if cfg!(debug_assertions) && std::env::var("VELODB_USE_KEYCHAIN").as_deref() != Ok("1") {
        Box::new(DevFileVaultBackend::new())
    } else {
        Box::new(OsKeyringBackend)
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

/// Persists sensitive credentials in `backend` and returns a redacted copy of
/// `conn` safe to write to disk. If the OS keyring is unavailable, the original
/// credential stays intact so the user never loses saved access.
pub fn redact_and_store_connection(
    backend: &dyn SecretBackend,
    scope: &str,
    conn: &ConnectionConfig,
) -> ConnectionConfig {
    let mut stored = conn.clone();

    if store_secret_or_keep(
        backend,
        &secret_key(scope, &conn.id, "db_password"),
        &conn.password,
    ) {
        stored.password.clear();
    }

    if let Some(uri) = conn.driver_uri.as_deref() {
        let key = secret_key(scope, &conn.id, "driver_uri");
        if uri_has_password(uri) {
            if backend.set(&key, uri).is_ok() {
                if let Some(redacted) = redact_uri_password(uri) {
                    stored.driver_uri = Some(redacted);
                }
            }
        } else {
            let _ = backend.delete(&key);
        }
    } else {
        let _ = backend.delete(&secret_key(scope, &conn.id, "driver_uri"));
    }

    if let Some(ssh) = stored.ssh.as_mut() {
        let ssh_pw = ssh.password.as_deref().unwrap_or("");
        if store_secret_or_keep(
            backend,
            &secret_key(scope, &conn.id, "ssh_password"),
            ssh_pw,
        ) {
            ssh.password = None;
        }
        let ssh_passphrase = ssh.passphrase.as_deref().unwrap_or("");
        if store_secret_or_keep(
            backend,
            &secret_key(scope, &conn.id, "ssh_passphrase"),
            ssh_passphrase,
        ) {
            ssh.passphrase = None;
        }
    } else {
        let _ = backend.delete(&secret_key(scope, &conn.id, "ssh_password"));
        let _ = backend.delete(&secret_key(scope, &conn.id, "ssh_passphrase"));
    }

    stored
}

/// Restores credentials from `backend` into `conn`, migrating any legacy
/// plaintext credentials found on disk into the keyring. Returns `true` if any
/// legacy plaintext credential was migrated and disk JSON should be scrubbed.
pub fn hydrate_connection(
    backend: &dyn SecretBackend,
    scope: &str,
    conn: &mut ConnectionConfig,
) -> bool {
    let mut migrated = false;

    let pw_key = secret_key(scope, &conn.id, "db_password");
    if conn.password.is_empty() {
        if let Ok(Some(secret)) = backend.get(&pw_key) {
            conn.password = secret;
        }
    } else if backend.set(&pw_key, &conn.password).is_ok() {
        migrated = true;
    }

    let uri_key = secret_key(scope, &conn.id, "driver_uri");
    if let Some(uri) = conn.driver_uri.as_deref() {
        if uri_has_password(uri) {
            if backend.set(&uri_key, uri).is_ok() {
                migrated = true;
            }
        } else if let Ok(Some(secret_uri)) = backend.get(&uri_key) {
            conn.driver_uri = Some(secret_uri);
        }
    }

    if let Some(ssh) = conn.ssh.as_mut() {
        let ssh_pw_key = secret_key(scope, &conn.id, "ssh_password");
        match ssh.password.as_deref() {
            Some(pw) if !pw.is_empty() => {
                if backend.set(&ssh_pw_key, pw).is_ok() {
                    migrated = true;
                }
            }
            _ => {
                if let Ok(Some(secret)) = backend.get(&ssh_pw_key) {
                    ssh.password = Some(secret);
                }
            }
        }

        let ssh_pp_key = secret_key(scope, &conn.id, "ssh_passphrase");
        match ssh.passphrase.as_deref() {
            Some(pp) if !pp.is_empty() => {
                if backend.set(&ssh_pp_key, pp).is_ok() {
                    migrated = true;
                }
            }
            _ => {
                if let Ok(Some(secret)) = backend.get(&ssh_pp_key) {
                    ssh.passphrase = Some(secret);
                }
            }
        }
    }

    migrated
}

pub fn delete_connection_secrets_with(
    backend: &dyn SecretBackend,
    scope: &str,
    conn_id: &str,
) {
    for field in ["db_password", "driver_uri", "ssh_password", "ssh_passphrase"] {
        let _ = backend.delete(&secret_key(scope, conn_id, field));
    }
}

pub fn delete_connection_secrets(conn_id: &str) {
    if cfg!(test) {
        return;
    }
    let backend = active_backend();
    delete_connection_secrets_with(backend.as_ref(), "conn", conn_id);
    delete_connection_secrets_with(backend.as_ref(), "recent", conn_id);
}

pub fn redact_and_store_sync_config_with(
    backend: &dyn SecretBackend,
    cfg: &crate::config::sync::SyncConfig,
) -> crate::config::sync::SyncConfig {
    let mut stored = cfg.clone();
    if store_secret_or_keep(backend, "sync:s3_secret_access_key", &cfg.s3.secret_access_key) {
        stored.s3.secret_access_key.clear();
    }
    if store_secret_or_keep(backend, "sync:s3_session_token", &cfg.s3.session_token) {
        stored.s3.session_token.clear();
    }
    if store_secret_or_keep(backend, "sync:webdav_password", &cfg.webdav.password) {
        stored.webdav.password.clear();
    }
    stored
}

pub fn hydrate_sync_config_with(
    backend: &dyn SecretBackend,
    cfg: &mut crate::config::sync::SyncConfig,
) -> bool {
    let mut migrated = false;
    for (account, field) in [
        ("sync:s3_secret_access_key", &mut cfg.s3.secret_access_key),
        ("sync:s3_session_token", &mut cfg.s3.session_token),
        ("sync:webdav_password", &mut cfg.webdav.password),
    ] {
        if field.is_empty() {
            if let Ok(Some(secret)) = backend.get(account) {
                *field = secret;
            }
        } else if backend.set(account, field).is_ok() {
            migrated = true;
        }
    }
    migrated
}

pub fn redact_sync_config_for_disk(
    cfg: &crate::config::sync::SyncConfig,
) -> crate::config::sync::SyncConfig {
    if cfg!(test) {
        return cfg.clone();
    }
    let backend = active_backend();
    redact_and_store_sync_config_with(backend.as_ref(), cfg)
}

pub fn hydrate_sync_config_from_keyring(cfg: &mut crate::config::sync::SyncConfig) -> bool {
    if cfg!(test) {
        return false;
    }
    let backend = active_backend();
    hydrate_sync_config_with(backend.as_ref(), cfg)
}

pub fn redact_connections_for_disk(
    scope: &str,
    conns: &[ConnectionConfig],
) -> Vec<ConnectionConfig> {
    if cfg!(test) {
        return conns.to_vec();
    }
    let backend = active_backend();
    conns
        .iter()
        .map(|c| redact_and_store_connection(backend.as_ref(), scope, c))
        .collect()
}

pub fn hydrate_connections_from_keyring(
    scope: &str,
    conns: &mut [ConnectionConfig],
) -> bool {
    if cfg!(test) {
        return false;
    }
    let backend = active_backend();
    let mut migrated = false;
    for conn in conns {
        if hydrate_connection(backend.as_ref(), scope, conn) {
            migrated = true;
        }
    }
    migrated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::SshTunnelConfig;
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryBackend {
        data: RefCell<HashMap<String, String>>,
        fail_writes: bool,
    }

    impl SecretBackend for MemoryBackend {
        fn get(&self, account: &str) -> Result<Option<String>, String> {
            Ok(self.data.borrow().get(account).cloned())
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
    }

    #[test]
    fn redact_store_and_hydrate_roundtrips_all_credentials() {
        let backend = MemoryBackend::default();
        let mut conn = ConnectionConfig::from_uri("postgresql://admin:s3cr3t@db.internal:5432/app").unwrap();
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
        assert_eq!(restored.ssh.as_ref().unwrap().password.as_deref(), Some("ssh-pass"));
        assert_eq!(restored.ssh.as_ref().unwrap().passphrase.as_deref(), Some("key-pass"));
    }

    #[test]
    fn legacy_plaintext_migrates_and_driver_uri_password_is_scrubbed() {
        let backend = MemoryBackend::default();
        let mut conn = ConnectionConfig::from_uri("redis://default:r3d1s@cache.internal:6379/0").unwrap();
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
        let conn = ConnectionConfig::from_uri("postgresql://admin:s3cr3t@db.internal:5432/app").unwrap();
        let kept = redact_and_store_connection(&backend, "conn", &conn);
        assert_eq!(kept.password, "s3cr3t");
    }
}
