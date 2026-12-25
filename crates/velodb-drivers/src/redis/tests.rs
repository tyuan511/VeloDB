use super::*;


    #[test]
    fn parses_redis_info_and_client_list_metrics() {
        let info = "# Clients\nconnected_clients:12\nmaxclients:2000\nblocked_clients:1\n# Memory\nused_memory_human:42.50M\n# Stats\ninstantaneous_ops_per_sec:340\nkeyspace_hits:900\nkeyspace_misses:100\n# Keyspace\ndb:ignored\ndb0:keys=120,expires=10,avg_ttl=5000\n";
        let clients = "id=15 addr=127.0.0.1:52001 name=api age=120 idle=0 cmd=get\nid=5000000000 addr=127.0.0.1:52002 name= age=30 idle=5 cmd=ping\n";
        let (metrics, id_map) = parse_redis_metrics(info, clients, 1.8);
        assert_eq!(metrics.active_connections, 12);
        assert_eq!(metrics.max_connections, 2000);
        assert_eq!(metrics.tps, 340);
        assert_eq!(metrics.db_size, "42.50M");
        assert!((metrics.cache_hit_ratio - 90.0).abs() < 0.01);
        assert_eq!(metrics.sessions.len(), 2);
        assert_eq!(metrics.sessions[0].pid, 15);
        assert_eq!(id_map.get(&metrics.sessions[1].pid), Some(&5_000_000_000));
        assert_eq!(metrics.sessions[0].state, "active");
        assert_eq!(metrics.sessions[1].state, "idle");
        assert_eq!(metrics.top_tables.len(), 1);
        assert_eq!(metrics.top_tables[0].name, "db0");
    }

    #[test]
    fn parses_plain_redis_cli_commands_with_quotes_and_comments() {
        let script = r#"
            # comment line
            GET user:1
            SET "greeting:key" "hello \"world\"\n2" EX 60
            -- another comment
            HSET 'user:2' name 'Alice Bob'
        "#;
        let cmds = parse_redis_cli_commands(script).expect("valid cli script");
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[0], vec![json!("GET"), json!("user:1")]);
        assert_eq!(
            cmds[1],
            vec![
                json!("SET"),
                json!("greeting:key"),
                json!("hello \"world\"\n2"),
                json!("EX"),
                json!("60"),
            ]
        );
        assert_eq!(
            cmds[2],
            vec![json!("HSET"), json!("user:2"), json!("name"), json!("Alice Bob")]
        );
        assert!(parse_redis_cli_commands("SET a \"unterminated").is_err());

        // Single-quoted escapes and mid-token apostrophes in unquoted keys/values
        let edge_cmds = parse_redis_cli_commands("SET user:o'brien 'it\\'s ok'").expect("edge cli");
        assert_eq!(
            edge_cmds[0],
            vec![json!("SET"), json!("user:o'brien"), json!("it's ok")]
        );
        assert_eq!(
            strip_redis_leading_comments("# fetch\n-- note\n{\"command\":[\"GET\",\"k\"]}"),
            r#"{"command":["GET","k"]}"#
        );
    }

    #[test]
    fn parses_redis_sentinel_cluster_topologies_and_moved_redirects() {
        let sent = parse_redis_topology("redis+sentinel://:secret@10.0.0.1:26379,10.0.0.2:26379/prod-master", "2")
            .expect("sentinel uri");
        assert!(matches!(
            sent,
            RedisTopology::Sentinel { ref seeds, ref master_name, .. }
                if seeds.len() == 2 && master_name == "prod-master"
        ));

        let clus = parse_redis_topology("redis://10.0.0.1:7001,10.0.0.2:7002,10.0.0.3:7003", "")
            .expect("cluster uri");
        assert!(matches!(
            clus,
            RedisTopology::Cluster { ref seeds, .. } if seeds.len() == 3
        ));

        assert_eq!(
            parse_redis_redirect("MOVED 12182 10.0.0.2:7002"),
            Some((false, "10.0.0.2:7002".to_string()))
        );
        assert_eq!(
            parse_redis_redirect("ASK 3999 10.0.0.3:7003"),
            Some((true, "10.0.0.3:7003".to_string()))
        );
        assert_eq!(parse_redis_redirect("WRONGTYPE Operation"), None);
    }
