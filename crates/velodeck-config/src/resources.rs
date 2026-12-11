use crate::secrets;
use crate::{load_connection_groups, load_connections, normalize_connection_groups};
use anyhow::Context as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use velodeck_core::{
    config_dir, ConnectionConfig, ObjectStorageConfig, PortForwardRule, ResourceRecord,
    ShellSnippet, SshAuthMode, SshResourceConfig, TunnelKind,
};

const SSH_RESOURCES_FILE: &str = "ssh_resources.json";
const OBJECT_STORAGE_RESOURCES_FILE: &str = "object_storage_resources.json";
const PORT_FORWARDS_FILE: &str = "port_forwards.json";
const SHELL_SNIPPETS_FILE: &str = "shell_snippets.json";
const PORTUS_SECRET_PREFIX: &str = "enc:v1:";

fn write_json_atomic<T: serde::Serialize + ?Sized>(dir: &Path, filename: &str, value: &T) {
    let _ = fs::create_dir_all(dir);
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(dir) {
        if serde_json::to_writer_pretty(file.as_file_mut(), value).is_ok() {
            let _ = file.persist(dir.join(filename));
        }
    }
}

pub fn load_ssh_resources() -> Vec<SshResourceConfig> {
    let dir = config_dir();
    let mut hosts = load_ssh_resources_in(&dir);
    if secrets::hydrate_ssh_resources_from_keyring(&mut hosts) {
        save_ssh_resources(&hosts);
    }
    hosts
}

pub fn load_ssh_resources_in(dir: &Path) -> Vec<SshResourceConfig> {
    let path = dir.join(SSH_RESOURCES_FILE);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    if let Ok(parsed) = serde_json::from_str::<Vec<SshResourceConfig>>(&raw) {
        parsed
    } else if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
        items
            .into_iter()
            .filter_map(|v| serde_json::from_value::<SshResourceConfig>(v).ok())
            .collect()
    } else {
        Vec::new()
    }
}

pub fn save_ssh_resources(hosts: &[SshResourceConfig]) {
    let dir = config_dir();
    let redacted = secrets::redact_ssh_resources_for_disk(hosts);
    save_ssh_resources_in(&dir, &redacted);
}

pub fn save_ssh_resources_in(dir: &Path, hosts: &[SshResourceConfig]) {
    write_json_atomic(dir, SSH_RESOURCES_FILE, hosts);
}

pub fn load_object_storage_resources() -> Vec<ObjectStorageConfig> {
    let dir = config_dir();
    let mut stores = load_object_storage_resources_in(&dir);
    if secrets::hydrate_object_storage_from_keyring(&mut stores) {
        save_object_storage_resources(&stores);
    }
    stores
}

pub fn load_object_storage_resources_in(dir: &Path) -> Vec<ObjectStorageConfig> {
    let path = dir.join(OBJECT_STORAGE_RESOURCES_FILE);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    if let Ok(parsed) = serde_json::from_str::<Vec<ObjectStorageConfig>>(&raw) {
        parsed
    } else if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
        items
            .into_iter()
            .filter_map(|v| serde_json::from_value::<ObjectStorageConfig>(v).ok())
            .collect()
    } else {
        Vec::new()
    }
}

pub fn save_object_storage_resources(stores: &[ObjectStorageConfig]) {
    let dir = config_dir();
    let redacted = secrets::redact_object_storage_for_disk(stores);
    save_object_storage_resources_in(&dir, &redacted);
}

pub fn save_object_storage_resources_in(dir: &Path, stores: &[ObjectStorageConfig]) {
    write_json_atomic(dir, OBJECT_STORAGE_RESOURCES_FILE, stores);
}

pub fn load_port_forwards() -> Vec<PortForwardRule> {
    load_port_forwards_in(&config_dir())
}

pub fn load_port_forwards_in(dir: &Path) -> Vec<PortForwardRule> {
    let path = dir.join(PORT_FORWARDS_FILE);
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_port_forwards(rules: &[PortForwardRule]) {
    save_port_forwards_in(&config_dir(), rules);
}

pub fn save_port_forwards_in(dir: &Path, rules: &[PortForwardRule]) {
    write_json_atomic(dir, PORT_FORWARDS_FILE, rules);
}

pub fn default_shell_snippets() -> Vec<ShellSnippet> {
    vec![
        ShellSnippet {
            id: "sh-sys-ports".into(),
            name: "Listening Ports".into(),
            command: "ss -tulpn 2>/dev/null || lsof -iTCP -sTCP:LISTEN -P".into(),
            group: "Diagnostics".into(),
            tags: vec!["network".into()],
            auto_enter: true,
        },
        ShellSnippet {
            id: "sh-disk-top".into(),
            name: "Disk Usage Top 10".into(),
            command: "du -sh * 2>/dev/null | sort -rh | head -n 10".into(),
            group: "Diagnostics".into(),
            tags: vec!["disk".into()],
            auto_enter: true,
        },
        ShellSnippet {
            id: "sh-journal".into(),
            name: "Follow Service Logs".into(),
            command: "journalctl -f -n 50".into(),
            group: "Logs".into(),
            tags: vec!["logs".into()],
            auto_enter: true,
        },
        ShellSnippet {
            id: "sh-docker-ps".into(),
            name: "Docker Containers".into(),
            command: "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'".into(),
            group: "Docker".into(),
            tags: vec!["docker".into()],
            auto_enter: true,
        },
    ]
}

pub fn load_shell_snippets() -> Vec<ShellSnippet> {
    load_shell_snippets_in(&config_dir())
}

pub fn load_shell_snippets_in(dir: &Path) -> Vec<ShellSnippet> {
    let path = dir.join(SHELL_SNIPPETS_FILE);
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(default_shell_snippets)
}

pub fn save_shell_snippets(snippets: &[ShellSnippet]) {
    save_shell_snippets_in(&config_dir(), snippets);
}

pub fn save_shell_snippets_in(dir: &Path, snippets: &[ShellSnippet]) {
    write_json_atomic(dir, SHELL_SNIPPETS_FILE, snippets);
}

pub fn load_all_resources() -> Vec<ResourceRecord> {
    let mut out: Vec<ResourceRecord> = load_connections()
        .into_iter()
        .map(ResourceRecord::from_db_connection)
        .collect();
    out.extend(
        load_ssh_resources()
            .into_iter()
            .map(ResourceRecord::from_ssh),
    );
    out.extend(
        load_object_storage_resources()
            .into_iter()
            .map(ResourceRecord::from_object_storage_config),
    );
    out
}

pub fn load_resource_groups(
    conns: &[ConnectionConfig],
    ssh_hosts: &[SshResourceConfig],
) -> Vec<String> {
    load_all_resource_groups(conns, ssh_hosts, &[])
}

pub fn load_all_resource_groups(
    conns: &[ConnectionConfig],
    ssh_hosts: &[SshResourceConfig],
    object_stores: &[ObjectStorageConfig],
) -> Vec<String> {
    let mut out = load_connection_groups(conns);
    for host in ssh_hosts {
        if let Some(group) = host.normalized_group() {
            if !out.iter().any(|existing| existing == group) {
                out.push(group.to_string());
            }
        }
    }
    for store in object_stores {
        if let Some(group) = store.normalized_group() {
            if !out.iter().any(|existing| existing == group) {
                out.push(group.to_string());
            }
        }
    }
    normalize_connection_groups(&out, conns)
}

pub fn parse_ssh_config_resources(content: &str) -> Vec<SshResourceConfig> {
    #[derive(Default, Clone)]
    struct Block {
        patterns: Vec<String>,
        host_name: Option<String>,
        port: Option<u16>,
        user: Option<String>,
        identity_file: Option<String>,
        proxy_jump: Option<String>,
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut current: Option<Block> = None;

    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (key, val) = if let Some((k, v)) = line.split_once('=') {
            (k.trim(), v.trim())
        } else {
            let mut parts = line.splitn(2, |c: char| c.is_whitespace());
            let k = parts.next().unwrap_or("").trim();
            let v = parts.next().unwrap_or("").trim();
            (k, v)
        };
        if key.is_empty() || val.is_empty() {
            continue;
        }
        let unquote = |s: &str| s.trim_matches(|c| c == '"' || c == '\'').to_string();
        if key.eq_ignore_ascii_case("Host") {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let patterns = val
                .split_whitespace()
                .map(unquote)
                .filter(|s| !s.is_empty())
                .collect();
            current = Some(Block {
                patterns,
                ..Default::default()
            });
        } else if let Some(ref mut blk) = current {
            match key.to_ascii_lowercase().as_str() {
                "hostname" => {
                    if blk.host_name.is_none() {
                        blk.host_name = Some(unquote(val));
                    }
                }
                "port" => {
                    if blk.port.is_none() {
                        blk.port = unquote(val).parse::<u16>().ok().filter(|p| *p != 0);
                    }
                }
                "user" => {
                    if blk.user.is_none() {
                        blk.user = Some(unquote(val));
                    }
                }
                "identityfile" => {
                    if blk.identity_file.is_none() {
                        let v = unquote(val);
                        if !v.eq_ignore_ascii_case("none") {
                            blk.identity_file = Some(v);
                        }
                    }
                }
                "proxyjump" => {
                    if blk.proxy_jump.is_none() {
                        let v = unquote(val);
                        if !v.eq_ignore_ascii_case("none") {
                            blk.proxy_jump = Some(v);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(last) = current {
        blocks.push(last);
    }

    let wildcard_defaults = blocks
        .iter()
        .find(|b| b.patterns.iter().any(|p| p == "*"))
        .cloned()
        .unwrap_or_default();

    let fallback_user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".to_string());

    let mut seen_aliases = HashSet::new();
    let mut entries = Vec::new();
    for blk in blocks {
        for pat in &blk.patterns {
            if pat.contains('*') || pat.contains('?') || pat.starts_with('!') {
                continue;
            }
            if !seen_aliases.insert(pat.to_ascii_lowercase()) {
                continue;
            }
            let address = blk
                .host_name
                .as_deref()
                .unwrap_or(pat.as_str())
                .replace("%h", pat);
            let port = blk.port.or(wildcard_defaults.port).unwrap_or(22);
            let username = blk
                .user
                .clone()
                .or_else(|| wildcard_defaults.user.clone())
                .unwrap_or_else(|| fallback_user.clone());
            let identity_file = blk
                .identity_file
                .clone()
                .or_else(|| wildcard_defaults.identity_file.clone())
                .unwrap_or_default();
            let jump_host = blk
                .proxy_jump
                .clone()
                .or_else(|| wildcard_defaults.proxy_jump.clone())
                .unwrap_or_default();
            let auth_mode = if !identity_file.is_empty() {
                SshAuthMode::Key
            } else {
                SshAuthMode::Agent
            };
            entries.push(SshResourceConfig {
                id: format!("ssh-cfg-{}", uuid::Uuid::new_v4().simple()),
                name: pat.clone(),
                address,
                port,
                username,
                auth_mode,
                identity_file,
                jump_host,
                label: "SSH Config".to_string(),
                ..Default::default()
            });
        }
    }
    entries
}

pub fn import_ssh_config_resources() -> anyhow::Result<Vec<SshResourceConfig>> {
    let Some(home) = dirs::home_dir() else {
        return Ok(Vec::new());
    };
    let path = home.join(".ssh").join("config");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    Ok(parse_ssh_config_resources(&raw))
}

#[derive(Debug, Default, Clone)]
pub struct PortusImportBundle {
    pub ssh_hosts: Vec<SshResourceConfig>,
    pub port_forwards: Vec<PortForwardRule>,
    pub snippets: Vec<ShellSnippet>,
    pub skipped_non_ssh: usize,
}

#[derive(Debug, Deserialize)]
struct PortusSettingsFile {
    #[serde(default)]
    hosts: Vec<PortusHostProfile>,
    #[serde(default)]
    keychain: Vec<PortusKeychainEntry>,
    #[serde(default)]
    snippets: Vec<PortusSnippet>,
    #[serde(default)]
    tunnels: Vec<PortusTunnel>,
}

#[derive(Debug, Deserialize)]
struct PortusKeychainEntry {
    id: u64,
    #[serde(default)]
    key_path: String,
    #[serde(default)]
    secret: String,
}

#[derive(Debug, Deserialize)]
struct PortusHostProfile {
    id: u64,
    name: String,
    #[serde(default = "default_portus_protocol")]
    protocol: String,
    address: String,
    #[serde(default)]
    username: String,
    #[serde(default = "default_ssh_port_22")]
    port: u16,
    #[serde(default)]
    keychain_id: Option<u64>,
    #[serde(default)]
    identity_file: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    jump_host: String,
    #[serde(default)]
    jump_host_id: Option<u64>,
    #[serde(default)]
    jump_relay_command: String,
    #[serde(default)]
    jump_relay_keychain_id: Option<u64>,
    #[serde(default)]
    jump_relay_password: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    last_connected: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct PortusSnippet {
    id: u64,
    name: String,
    command: String,
    #[serde(default)]
    group: String,
    #[serde(default = "default_true_flag")]
    add_newline: bool,
}

#[derive(Debug, Deserialize)]
struct PortusTunnel {
    id: u64,
    name: String,
    #[serde(default)]
    kind: TunnelKind,
    host_id: u64,
    #[serde(default)]
    bind_address: String,
    bind_port: u16,
    #[serde(default)]
    target_host: String,
    #[serde(default)]
    target_port: u16,
}

fn default_portus_protocol() -> String {
    "ssh".to_string()
}

fn default_ssh_port_22() -> u16 {
    22
}

fn default_true_flag() -> bool {
    true
}

fn read_portus_local_key(dir: &Path) -> Option<[u8; 32]> {
    let bytes = fs::read(dir.join(".host_key")).ok()?;
    bytes.try_into().ok()
}

fn decrypt_portus_secret(raw: &str, key: Option<&[u8; 32]>) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let Some(encoded) = raw.strip_prefix(PORTUS_SECRET_PREFIX) else {
        return raw.to_string();
    };
    let Some(key) = key else {
        return String::new();
    };
    let Ok(bytes) = BASE64.decode(encoded.as_bytes()) else {
        return String::new();
    };
    if bytes.len() <= 12 {
        return String::new();
    }
    let (nonce_slice, cipher_slice) = bytes.split_at(12);
    let Ok(nonce_bytes): Result<[u8; 12], _> = nonce_slice.try_into() else {
        return String::new();
    };
    let Ok(unbound) = UnboundKey::new(&AES_256_GCM, key) else {
        return String::new();
    };
    let opening = LessSafeKey::new(unbound);
    let mut buf = cipher_slice.to_vec();
    let Ok(plain) = opening.open_in_place(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::empty(),
        &mut buf,
    ) else {
        return String::new();
    };
    String::from_utf8(plain.to_vec()).unwrap_or_default()
}

pub fn detect_portus_config_dir() -> Option<PathBuf> {
    let candidate = dirs::config_dir()?.join("Portus");
    candidate.join("settings.json").is_file().then_some(candidate)
}

pub fn import_portus_settings(dir: &Path) -> anyhow::Result<PortusImportBundle> {
    let settings_path = dir.join("settings.json");
    let raw = fs::read_to_string(&settings_path)
        .with_context(|| format!("Failed to read {}", settings_path.display()))?;
    let parsed: PortusSettingsFile = serde_json::from_str(&raw)
        .with_context(|| format!("Failed to parse {}", settings_path.display()))?;
    let key = read_portus_local_key(dir);
    let keychain_by_id: HashMap<u64, &PortusKeychainEntry> =
        parsed.keychain.iter().map(|entry| (entry.id, entry)).collect();

    let mut bundle = PortusImportBundle::default();
    let mut imported_ssh_ids = HashSet::new();

    for host in &parsed.hosts {
        if !host.protocol.eq_ignore_ascii_case("ssh") {
            bundle.skipped_non_ssh += 1;
            continue;
        }
        let id = format!("portus-ssh-{}", host.id);
        imported_ssh_ids.insert(host.id);

        let mut identity_file = host.identity_file.clone();
        let mut password = decrypt_portus_secret(&host.password, key.as_ref());
        let mut passphrase = String::new();
        if let Some(kc) = host.keychain_id.and_then(|kid| keychain_by_id.get(&kid)) {
            if identity_file.trim().is_empty() && !kc.key_path.trim().is_empty() {
                identity_file = kc.key_path.clone();
            }
            let kc_secret = decrypt_portus_secret(&kc.secret, key.as_ref());
            if !kc_secret.is_empty() {
                if !identity_file.trim().is_empty() {
                    passphrase = kc_secret;
                } else if password.is_empty() {
                    password = kc_secret;
                }
            }
        }

        let mut jump_relay_password =
            decrypt_portus_secret(&host.jump_relay_password, key.as_ref());
        if jump_relay_password.is_empty() {
            if let Some(kc) = host
                .jump_relay_keychain_id
                .and_then(|kid| keychain_by_id.get(&kid))
            {
                jump_relay_password = decrypt_portus_secret(&kc.secret, key.as_ref());
            }
        }

        let auth_mode = if !identity_file.trim().is_empty() {
            SshAuthMode::Key
        } else if !password.is_empty() {
            SshAuthMode::Password
        } else {
            SshAuthMode::Agent
        };
        let group = (!host.group.trim().is_empty()).then(|| host.group.trim().to_string());

        bundle.ssh_hosts.push(SshResourceConfig {
            id,
            name: host.name.clone(),
            address: host.address.clone(),
            port: host.port,
            username: host.username.clone(),
            auth_mode,
            identity_file,
            password,
            passphrase,
            jump_host: host.jump_host.clone(),
            jump_host_id: host.jump_host_id.map(|jid| format!("portus-ssh-{jid}")),
            jump_relay_command: host.jump_relay_command.clone(),
            jump_relay_password,
            default_dir: None,
            env: "custom".to_string(),
            label: "Portus".to_string(),
            color: "#06b6d4".to_string(),
            group,
            tags: host.tags.clone(),
            pinned: false,
            read_only: false,
            mcp_allowed: true,
            last_connected_at: host.last_connected,
        });
    }

    for tunnel in parsed.tunnels {
        if !imported_ssh_ids.contains(&tunnel.host_id) {
            continue;
        }
        bundle.port_forwards.push(PortForwardRule {
            id: format!("portus-tun-{}", tunnel.id),
            name: tunnel.name,
            kind: tunnel.kind,
            resource_id: format!("portus-ssh-{}", tunnel.host_id),
            bind_address: if tunnel.bind_address.trim().is_empty() {
                "127.0.0.1".to_string()
            } else {
                tunnel.bind_address
            },
            bind_port: tunnel.bind_port,
            target_host: tunnel.target_host,
            target_port: tunnel.target_port,
        });
    }

    for snippet in parsed.snippets {
        bundle.snippets.push(ShellSnippet {
            id: format!("portus-snip-{}", snippet.id),
            name: snippet.name,
            command: snippet.command,
            group: snippet.group,
            tags: Vec::new(),
            auto_enter: snippet.add_newline,
        });
    }

    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{SecretBackend, SecretBatch};
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MemSecrets {
        map: RefCell<HashMap<String, String>>,
    }

    impl SecretBackend for MemSecrets {
        fn get(&self, account: &str) -> Result<Option<String>, String> {
            Ok(self.map.borrow().get(account).cloned())
        }
        fn set(&self, account: &str, secret: &str) -> Result<(), String> {
            self.map
                .borrow_mut()
                .insert(account.to_string(), secret.to_string());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<(), String> {
            self.map.borrow_mut().remove(account);
            Ok(())
        }
        fn apply_batch(&self, ops: &SecretBatch) -> Result<(), String> {
            for (k, v) in ops {
                match v {
                    Some(s) => self.set(k, s)?,
                    None => self.delete(k)?,
                }
            }
            Ok(())
        }
    }

    #[test]
    fn ssh_secret_slots_strip_on_disk_and_hydrate_in_memory() {
        let backend = MemSecrets::default();
        let host = SshResourceConfig {
            id: "ssh-1".into(),
            name: "prod-web".into(),
            address: "10.0.0.12".into(),
            username: "deploy".into(),
            password: "pw-123".into(),
            passphrase: "pp-456".into(),
            jump_relay_password: "relay-789".into(),
            ..Default::default()
        };

        let redacted = secrets::redact_and_store_ssh_resources_with(&backend, &[host]);
        assert!(redacted[0].password.is_empty());
        assert!(redacted[0].passphrase.is_empty());
        assert!(redacted[0].jump_relay_password.is_empty());

        let mut loaded = redacted;
        secrets::hydrate_ssh_resources_with(&backend, &mut loaded);
        assert_eq!(loaded[0].password, "pw-123");
        assert_eq!(loaded[0].passphrase, "pp-456");
        assert_eq!(loaded[0].jump_relay_password, "relay-789");
    }

    #[test]
    fn object_storage_secret_slots_strip_and_hydrate() {
        let backend = MemSecrets::default();
        let store = velodeck_core::ObjectStorageConfig {
            id: "s3-1".into(),
            bucket: "artifacts".into(),
            access_key_id: "AKIA123".into(),
            secret_access_key: "top-secret".into(),
            session_token: Some("tok-xyz".into()),
            ..Default::default()
        };
        let redacted = secrets::redact_and_store_object_storage_with(&backend, &[store]);
        assert!(redacted[0].secret_access_key.is_empty());
        assert_eq!(redacted[0].session_token, None);

        let mut loaded = redacted;
        secrets::hydrate_object_storage_with(&backend, &mut loaded);
        assert_eq!(loaded[0].secret_access_key, "top-secret");
        assert_eq!(loaded[0].session_token.as_deref(), Some("tok-xyz"));

        let dir = tempfile::tempdir().unwrap();
        let persisted = vec![velodeck_core::ObjectStorageConfig {
            id: "s3-disk".into(),
            name: "Media Assets".into(),
            provider: velodeck_core::ObjectStorageProvider::CloudflareR2,
            endpoint: "https://account.r2.cloudflarestorage.com".into(),
            region: "auto".into(),
            bucket: "assets".into(),
            prefix: "public/".into(),
            group: Some("Storage".into()),
            pinned: true,
            ..Default::default()
        }];
        save_object_storage_resources_in(dir.path(), &persisted);
        let decoded = load_object_storage_resources_in(dir.path());
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].display_title(), "Media Assets");
        assert_eq!(decoded[0].endpoint_summary(), "s3://assets/public/");
        assert!(load_all_resource_groups(&[], &[], &decoded).contains(&"Storage".to_string()));
    }

    #[test]
    fn parses_openssh_config_with_proxyjump_and_wildcard_defaults() {
        let raw = r#"
Host *
  User ubuntu
  IdentityFile ~/.ssh/id_ed25519

Host bastion
  HostName 203.0.113.10
  Port 2222

Host web-1 web-2
  HostName %h.internal
  ProxyJump bastion
"#;
        let parsed = parse_ssh_config_resources(raw);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "bastion");
        assert_eq!(parsed[0].address, "203.0.113.10");
        assert_eq!(parsed[0].port, 2222);
        assert_eq!(parsed[0].username, "ubuntu");
        assert_eq!(parsed[0].identity_file, "~/.ssh/id_ed25519");

        assert_eq!(parsed[1].name, "web-1");
        assert_eq!(parsed[1].address, "web-1.internal");
        assert_eq!(parsed[1].jump_host, "bastion");
        assert_eq!(parsed[2].address, "web-2.internal");
    }

    #[test]
    fn imports_portus_settings_and_decrypts_host_key_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let key = [0x17u8; 32];
        fs::write(dir.path().join(".host_key"), key).unwrap();

        let nonce = [0x09u8; 12];
        let unbound = UnboundKey::new(&AES_256_GCM, &key).unwrap();
        let sealing = LessSafeKey::new(unbound);
        let mut pw_buf = b"my-ssh-pw".to_vec();
        sealing
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut pw_buf,
            )
            .unwrap();
        let mut combined = nonce.to_vec();
        combined.extend_from_slice(&pw_buf);
        let enc_pw = format!("{PORTUS_SECRET_PREFIX}{}", BASE64.encode(&combined));

        let settings_json = serde_json::json!({
            "hosts": [
                {
                    "id": 10,
                    "name": "Prod Bastion",
                    "protocol": "ssh",
                    "address": "198.51.100.5",
                    "username": "ops",
                    "port": 22,
                    "password": enc_pw,
                    "group": "Production",
                    "tags": ["edge"]
                },
                {
                    "id": 11,
                    "name": "Serial Console",
                    "protocol": "serial",
                    "address": "/dev/ttyUSB0",
                    "port": 22
                }
            ],
            "tunnels": [
                {
                    "id": 3,
                    "name": "DB Tunnel",
                    "kind": "local",
                    "host_id": 10,
                    "bind_address": "127.0.0.1",
                    "bind_port": 15432,
                    "target_host": "127.0.0.1",
                    "target_port": 5432
                }
            ],
            "snippets": [
                {
                    "id": 7,
                    "name": "Uptime",
                    "command": "uptime",
                    "group": "Ops",
                    "add_newline": true
                }
            ]
        });
        fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&settings_json).unwrap(),
        )
        .unwrap();

        let bundle = import_portus_settings(dir.path()).unwrap();
        assert_eq!(bundle.skipped_non_ssh, 1);
        assert_eq!(bundle.ssh_hosts.len(), 1);
        assert_eq!(bundle.ssh_hosts[0].id, "portus-ssh-10");
        assert_eq!(bundle.ssh_hosts[0].password, "my-ssh-pw");
        assert_eq!(bundle.ssh_hosts[0].group.as_deref(), Some("Production"));
        assert_eq!(bundle.port_forwards.len(), 1);
        assert_eq!(bundle.port_forwards[0].resource_id, "portus-ssh-10");
        assert_eq!(bundle.snippets.len(), 1);
        assert_eq!(bundle.snippets[0].command, "uptime");
    }

    #[test]
    fn persists_ssh_resources_tunnels_and_snippets_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = vec![SshResourceConfig {
            id: "ssh-a".into(),
            name: "app-01".into(),
            address: "10.1.2.3".into(),
            username: "root".into(),
            ..Default::default()
        }];
        save_ssh_resources_in(dir.path(), &hosts);
        assert_eq!(load_ssh_resources_in(dir.path()), hosts);

        let rules = vec![PortForwardRule {
            id: "tun-1".into(),
            name: "Redis".into(),
            kind: TunnelKind::Local,
            resource_id: "ssh-a".into(),
            bind_address: "127.0.0.1".into(),
            bind_port: 16379,
            target_host: "127.0.0.1".into(),
            target_port: 6379,
        }];
        save_port_forwards_in(dir.path(), &rules);
        assert_eq!(load_port_forwards_in(dir.path()), rules);

        let snips = vec![ShellSnippet {
            id: "s-1".into(),
            name: "Check Disk".into(),
            command: "df -h".into(),
            group: "Sys".into(),
            tags: vec![],
            auto_enter: true,
        }];
        save_shell_snippets_in(dir.path(), &snips);
        assert_eq!(load_shell_snippets_in(dir.path()), snips);

        let _unused = BTreeMap::<String, String>::new();
    }
}
