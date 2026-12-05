use super::format_ddl;

#[test]
fn formats_mysql_create_table_with_options() {
    let raw = "CREATE TABLE `activity` (`id` bigint(20) NOT NULL AUTO_INCREMENT, `owner_id` bigint(20) NOT NULL COMMENT 'activity owner, test', `content` json NOT NULL COMMENT 'activity content', PRIMARY KEY (`id`)) ENGINE=InnoDB AUTO_INCREMENT=764 DEFAULT CHARSET=utf8 COMMENT='activity'";
    let formatted = format_ddl(raw, 2);
    assert_eq!(
        formatted,
        "\
CREATE TABLE `activity` (
  `id` bigint(20) NOT NULL AUTO_INCREMENT,
  `owner_id` bigint(20) NOT NULL COMMENT 'activity owner, test',
  `content` json NOT NULL COMMENT 'activity content',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB
  AUTO_INCREMENT=764
  DEFAULT CHARSET=utf8
  COMMENT='activity';"
    );
}

#[test]
fn formats_postgres_create_table_and_indexes() {
    let raw = "CREATE TABLE \"public\".\"users\" (\n  \"id\" bigint NOT NULL DEFAULT nextval('users_id_seq'::regclass),\n  \"meta\" jsonb\n);\n\nCREATE INDEX \"idx_meta\" ON \"public\".\"users\" USING gin (meta);";
    let formatted = format_ddl(raw, 2);
    assert!(formatted.contains("CREATE TABLE \"public\".\"users\" (\n  \"id\""));
    assert!(formatted.contains("\n);"));
    assert!(formatted.contains("CREATE INDEX \"idx_meta\""));
}
