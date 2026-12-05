use super::*;

    use serde_json::json;

    #[test]
    fn parses_mongo_object_id_and_scalar_ids() {
        let oid = parse_mongo_id_bson(&json!("507f1f77bcf86cd799439011"));
        assert!(matches!(oid, Bson::ObjectId(_)));
        let wrapped = parse_mongo_id_bson(&json!({"$oid": "507f1f77bcf86cd799439011"}));
        assert_eq!(oid, wrapped);
        let str_id = parse_mongo_id_bson(&json!("custom-id-123"));
        assert_eq!(str_id, Bson::String("custom-id-123".into()));
    }

    #[test]
    fn builds_mongo_query_result_with_expanded_columns() {
        let docs = vec![
            json!({
                "slug": "velodb-architecture",
                "_id": {"$oid": "6b0faf586344260282d7dffd"},
                "published": true,
                "views": 42
            })
            .to_string(),
            json!({
                "_id": {"$oid": "6b0faf586344260282d7dffe"},
                "title": "Second"
            })
            .to_string(),
        ];
        let res = build_mongo_query_result(&docs, 3.5);
        assert_eq!(res.columns, vec!["_id", "slug", "published", "views", "title"]);
        assert_eq!(
            res.column_types,
            vec!["ObjectId", "String", "Boolean", "Number", "String"]
        );
        assert_eq!(res.rows.len(), 2);
        assert_eq!(
            res.rows.get(0).unwrap(),
            vec![
                Some("6b0faf586344260282d7dffd".into()),
                Some("velodb-architecture".into()),
                Some("true".into()),
                Some("42".into()),
                None
            ]
        );
        assert_eq!(
            res.rows.get(1).unwrap(),
            vec![
                Some("6b0faf586344260282d7dffe".into()),
                None,
                None,
                None,
                Some("Second".into())
            ]
        );
    }

    #[test]
    fn parses_mongo_aggregate_pipeline_and_flags_write_stages() {
        let (pipe, is_write) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {"status": "paid"}},
            {"$group": {"_id": "$currency", "total": {"$sum": "$amount"}}}
        ]))
        .expect("valid pipeline");
        assert_eq!(pipe.len(), 2);
        assert!(!is_write);

        let (_, write_flag) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {}},
            {"$out": "archive_orders"}
        ]))
        .expect("write pipeline");
        assert!(write_flag);

        // Extended JSON ($oid, $date) must decode into real BSON types inside documents and pipelines.
        let decoded = json_value_to_bson_doc(&json!({
            "userId": {"$oid": "507f1f77bcf86cd799439011"},
            "createdAt": {"$date": "2026-01-01T00:00:00Z"},
            "status": "paid"
        }))
        .expect("extjson doc");
        assert!(matches!(decoded.get("userId"), Some(Bson::ObjectId(_))));
        assert!(matches!(decoded.get("createdAt"), Some(Bson::DateTime(_))));

        let (ext_pipe, _) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {"userId": {"$oid": "507f1f77bcf86cd799439011"}, "amount": {"$gte": 10}}}
        ]))
        .expect("extjson pipeline");
        let match_doc = ext_pipe[0].get_document("$match").unwrap();
        assert!(matches!(match_doc.get("userId"), Some(Bson::ObjectId(_))));
        assert_eq!(match_doc.get_document("amount").unwrap().get_i64("$gte").ok().or_else(|| match_doc.get_document("amount").unwrap().get_i32("$gte").ok().map(i64::from)), Some(10));
    }
