use super::*;

    use velodeck_core::SshTunnelConfig;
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
        legacy_velodb_key: RefCell<Option<[u8; MASTER_KEY_LEN]>>,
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

        fn load_legacy_velodb_key(&self) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
            Ok(*self.legacy_velodb_key.borrow())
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
            ssh_resource_id: None,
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
                    ssh_resource_id: None,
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

    #[test]
    fn decrypts_legacy_velodb_aad_and_migrates_legacy_master_key() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_key = [0x42u8; MASTER_KEY_LEN];
        let mut legacy_map = BTreeMap::new();
        legacy_map.insert("conn:db1:db_password".to_string(), "s3cr3t".to_string());
        let raw = encrypt_vault_map_with_aad(&legacy_key, &legacy_map, LEGACY_VELODB_VAULT_AAD_V1)
            .unwrap();
        std::fs::write(dir.path().join(ENCRYPTED_VAULT_FILENAME), raw).unwrap();

        let key_store = FakeMasterKeyStore {
            legacy_velodb_key: RefCell::new(Some(legacy_key)),
            ..Default::default()
        };
        let backend = make_encrypted_backend(&dir, key_store, None);

        assert_eq!(
            backend.get("conn:db1:db_password").unwrap().as_deref(),
            Some("s3cr3t")
        );
        assert_eq!(*backend.key_store.key.borrow(), Some(legacy_key));
        assert_eq!(backend.key_store.store_calls.get(), 1);

        // Vault file was re-encrypted using the new VeloDeck AAD.
        let upgraded_raw =
            std::fs::read_to_string(dir.path().join(ENCRYPTED_VAULT_FILENAME)).unwrap();
        let decrypted =
            decrypt_vault_map_with_aad(&legacy_key, &upgraded_raw, VAULT_AAD_V1).unwrap();
        assert_eq!(decrypted.get("conn:db1:db_password").map(String::as_str), Some("s3cr3t"));
    }
