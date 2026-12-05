use super::helpers::*;
    use super::*;

    #[test]
    fn builds_redis_write_commands_for_string_hash_zset_and_ttl() {
        let str_cmds =
            build_redis_save_commands("k1", "string", "hello", Some(60), false).unwrap();
        assert_eq!(str_cmds[0], vec![json!("SET"), json!("k1"), json!("hello")]);
        assert_eq!(str_cmds[1], vec![json!("EXPIRE"), json!("k1"), json!(60)]);

        let keep_ttl_cmds =
            build_redis_save_commands("k1", "string", "updated", None, true).unwrap();
        assert_eq!(
            keep_ttl_cmds[0],
            vec![json!("SET"), json!("k1"), json!("updated"), json!("KEEPTTL")]
        );

        let hash_cmds =
            build_redis_save_commands("user:1", "hash", r#"{"name":"alice"}"#, Some(-1), true)
                .unwrap();
        assert_eq!(hash_cmds[0], vec![json!("DEL"), json!("user:1")]);
        assert_eq!(
            hash_cmds[1],
            vec![json!("HSET"), json!("user:1"), json!("name"), json!("alice")]
        );
        assert_eq!(hash_cmds[2], vec![json!("PERSIST"), json!("user:1")]);

        let zset_cmds =
            build_redis_save_commands("rank", "zset", r#"[["alice", 10.5]]"#, None, false)
                .unwrap();
        assert_eq!(zset_cmds[0], vec![json!("DEL"), json!("rank")]);
        assert_eq!(
            zset_cmds[1],
            vec![json!("ZADD"), json!("rank"), json!(10.5), json!("alice")]
        );
    }

    #[test]
    fn builds_redis_namespace_tree_by_colon() {
        let items = vec![
            RedisKeyItem {
                key: "user:session:1001".into(),
                key_type: "hash".into(),
                preview: "4 fields".into(),
                ttl: "1800".into(),
            },
            RedisKeyItem {
                key: "user:session:1002".into(),
                key_type: "hash".into(),
                preview: "4 fields".into(),
                ttl: "-1".into(),
            },
            RedisKeyItem {
                key: "standalone".into(),
                key_type: "string".into(),
                preview: "ok".into(),
                ttl: "-1".into(),
            },
        ];
        let rows = build_redis_key_tree(&items, &HashSet::new());
        assert_eq!(rows.len(), 5); // folder user -> folder session -> 2 leaves + 1 standalone leaf
        assert!(matches!(
            &rows[0],
            RedisTreeRow::Folder {
                label,
                count: 2,
                depth: 0,
                ..
            } if label == "user"
        ));
        let mut collapsed = HashSet::new();
        collapsed.insert("user".to_string());
        let rows_collapsed = build_redis_key_tree(&items, &collapsed);
        assert_eq!(rows_collapsed.len(), 2); // collapsed folder user + standalone leaf
    }
