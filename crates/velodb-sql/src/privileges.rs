use velodb_core::i18n::tr;
use velodb_core::{DbDriver, QueryResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbAccount {
    pub username: String,
    pub host: String,
    pub is_superuser: bool,
    pub can_login: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPrivilegeRow {
    pub scope: String,
    pub object: String,
    pub privilege: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountAction {
    CreateUser {
        username: String,
        host: String,
        password: String,
        superuser: bool,
    },
    DropUser {
        username: String,
        host: String,
    },
    GrantPrivileges {
        username: String,
        host: String,
        database: String,
        schema: String,
        table: String,
        privileges: Vec<String>,
    },
    RevokePrivileges {
        username: String,
        host: String,
        database: String,
        schema: String,
        table: String,
        privileges: Vec<String>,
    },
}

pub fn supports_privilege_manager(driver: DbDriver) -> bool {
    driver.is_postgres() || driver.is_mysql_family() || driver == DbDriver::Sqlserver
}

pub fn list_accounts_sql(driver: DbDriver) -> Option<&'static str> {
    if driver.is_postgres() {
        Some(
            "SELECT rolname, '' AS host, rolsuper, rolcanlogin, \
                    CASE WHEN rolcreatedb THEN 'CREATEDB' ELSE '' END AS detail \
             FROM pg_roles \
             WHERE rolname NOT LIKE 'pg_%' \
             ORDER BY rolsuper DESC, rolname",
        )
    } else if driver.is_mysql_family() {
        Some(
            "SELECT user, host, \
                    CASE WHEN Super_priv = 'Y' THEN 1 ELSE 0 END AS is_super, \
                    CASE WHEN account_locked = 'Y' THEN 0 ELSE 1 END AS can_login, \
                    COALESCE(plugin, '') AS detail \
             FROM mysql.user \
             ORDER BY user, host",
        )
    } else if driver == DbDriver::Sqlserver {
        Some(
            "SELECT name, '' AS host, \
                    CASE WHEN name IN ('dbo', 'sa') THEN 1 ELSE 0 END AS is_super, \
                    CASE WHEN type_desc IN ('SQL_USER', 'WINDOWS_USER', 'SQL_LOGIN') THEN 1 ELSE 0 END AS can_login, \
                    type_desc AS detail \
             FROM sys.database_principals \
             WHERE type IN ('S', 'U', 'G', 'R') AND principal_id > 0 \
             ORDER BY name",
        )
    } else {
        None
    }
}

pub fn list_account_grants_sql(driver: DbDriver, username: &str, host: &str) -> Option<String> {
    let u_esc = escape_sql_str(driver, username);
    if driver.is_postgres() {
        Some(format!(
            "SELECT table_schema AS scope, table_name AS obj, privilege_type AS priv \
             FROM information_schema.role_table_grants \
             WHERE grantee = '{u_esc}' \
             ORDER BY table_schema, table_name, privilege_type \
             LIMIT 200"
        ))
    } else if driver.is_mysql_family() {
        let h_raw = if host.trim().is_empty() { "%" } else { host };
        let h_esc = escape_sql_str(driver, h_raw);
        Some(format!("SHOW GRANTS FOR '{u_esc}'@'{h_esc}'"))
    } else if driver == DbDriver::Sqlserver {
        Some(format!(
            "SELECT p.class_desc AS scope, COALESCE(OBJECT_NAME(p.major_id), DB_NAME()) AS obj, \
                    p.state_desc + ' ' + p.permission_name AS priv \
             FROM sys.database_permissions p \
             JOIN sys.database_principals u ON p.grantee_principal_id = u.principal_id \
             WHERE u.name = '{u_esc}' \
             ORDER BY obj, priv"
        ))
    } else {
        None
    }
}

pub fn parse_accounts_from_result(res: &QueryResult) -> Vec<DbAccount> {
    let mut out = Vec::with_capacity(res.rows.len());
    for row in res.rows.iter() {
        let username = row.cell(0).unwrap_or("").to_string();
        if username.is_empty() {
            continue;
        }
        let host = row.cell(1).unwrap_or("").to_string();
        let is_superuser = matches!(
            row.cell(2)
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("true" | "t" | "1" | "y")
        );
        let can_login = matches!(
            row.cell(3)
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("true" | "t" | "1" | "y")
        );
        let detail = row.cell(4).unwrap_or("").to_string();
        out.push(DbAccount {
            username,
            host,
            is_superuser,
            can_login,
            detail,
        });
    }
    out
}

pub fn parse_grants_from_result(driver: DbDriver, res: &QueryResult) -> Vec<AccountPrivilegeRow> {
    let mut out = Vec::new();
    for row in res.rows.iter() {
        if driver.is_mysql_family() && res.columns.len() == 1 {
            let line = row.cell(0).unwrap_or("").to_string();
            if !line.is_empty() {
                out.push(AccountPrivilegeRow {
                    scope: "GRANT".into(),
                    object: "*".into(),
                    privilege: line,
                });
            }
        } else {
            out.push(AccountPrivilegeRow {
                scope: row.cell(0).unwrap_or("").to_string(),
                object: row.cell(1).unwrap_or("").to_string(),
                privilege: row.cell(2).unwrap_or("").to_string(),
            });
        }
    }
    out
}

fn escape_sql_str(driver: DbDriver, s: &str) -> String {
    if driver.is_mysql_family() {
        s.replace('\\', "\\\\").replace('\'', "''")
    } else {
        s.replace('\'', "''")
    }
}

fn normalize_privileges(driver: DbDriver, privileges: &[String]) -> Result<Vec<&'static str>, String> {
    let mut normalized: Vec<&'static str> = Vec::new();
    let mut has_all = false;
    for raw in privileges {
        let upper = raw.trim().to_ascii_uppercase();
        if upper.is_empty() {
            continue;
        }
        let canonical = match upper.as_str() {
            "ALL" | "ALL PRIVILEGES" => {
                has_all = true;
                "ALL PRIVILEGES"
            }
            "SELECT" => "SELECT",
            "INSERT" => "INSERT",
            "UPDATE" => "UPDATE",
            "DELETE" => "DELETE",
            "REFERENCES" => "REFERENCES",
            "TRIGGER" => "TRIGGER",
            "ALTER" => "ALTER",
            "CREATE" => "CREATE",
            "DROP" => "DROP",
            "INDEX" => "INDEX",
            "EXECUTE" => "EXECUTE",
            "TRUNCATE" => "TRUNCATE",
            "USAGE" => "USAGE",
            "CONTROL" => "CONTROL",
            "VIEW DEFINITION" => "VIEW DEFINITION",
            _ => {
                return Err(format!("Unsupported or invalid privilege keyword: {raw}"));
            }
        };
        if !normalized.contains(&canonical) {
            normalized.push(canonical);
        }
    }
    if normalized.is_empty() {
        return Err(tr("请至少选择一项权限", "Select at least one privilege").into());
    }
    if has_all {
        if driver == DbDriver::Sqlserver {
            return Ok(vec!["CONTROL"]);
        }
        return Ok(vec!["ALL PRIVILEGES"]);
    }
    Ok(normalized)
}

pub fn build_account_action_sql(
    driver: DbDriver,
    action: &AccountAction,
) -> Result<Vec<String>, String> {
    if !supports_privilege_manager(driver) {
        return Err(tr(
            "当前数据库不支持账号与权限管理",
            "Account and privilege management is not supported for this driver",
        )
        .into());
    }
    match action {
        AccountAction::CreateUser {
            username,
            host,
            password,
            superuser,
        } => {
            let u = username.trim();
            if u.is_empty() {
                return Err(tr("请输入用户名", "Enter a username").into());
            }
            let p_esc = escape_sql_str(driver, password);
            if driver.is_postgres() {
                let uq = driver.quote_ident(u);
                let mut opts = vec!["LOGIN".to_string()];
                if *superuser {
                    opts.push("SUPERUSER".to_string());
                }
                if !password.is_empty() {
                    opts.push(format!("PASSWORD '{p_esc}'"));
                }
                Ok(vec![format!("CREATE ROLE {uq} WITH {};", opts.join(" "))])
            } else if driver.is_mysql_family() {
                let h = if host.trim().is_empty() {
                    "%"
                } else {
                    host.trim()
                };
                let u_esc = escape_sql_str(driver, u);
                let h_esc = escape_sql_str(driver, h);
                let mut stmts = vec![format!(
                    "CREATE USER '{u_esc}'@'{h_esc}' IDENTIFIED BY '{p_esc}';"
                )];
                if *superuser {
                    stmts.push(format!(
                        "GRANT ALL PRIVILEGES ON *.* TO '{u_esc}'@'{h_esc}' WITH GRANT OPTION;"
                    ));
                }
                Ok(stmts)
            } else {
                // SQL Server
                let uq = driver.quote_ident(u);
                let mut stmts = vec![format!("CREATE LOGIN {uq} WITH PASSWORD = '{p_esc}';")];
                stmts.push(format!("CREATE USER {uq} FOR LOGIN {uq};"));
                if *superuser {
                    stmts.push(format!("ALTER ROLE [db_owner] ADD MEMBER {uq};"));
                }
                Ok(stmts)
            }
        }
        AccountAction::DropUser { username, host } => {
            let u = username.trim();
            if u.is_empty() {
                return Err(tr("请选择要删除的账号", "Select an account to drop").into());
            }
            if driver.is_postgres() {
                Ok(vec![format!(
                    "DROP ROLE IF EXISTS {};",
                    driver.quote_ident(u)
                )])
            } else if driver.is_mysql_family() {
                let h = if host.trim().is_empty() {
                    "%"
                } else {
                    host.trim()
                };
                Ok(vec![format!(
                    "DROP USER IF EXISTS '{}'@'{}';",
                    escape_sql_str(driver, u),
                    escape_sql_str(driver, h)
                )])
            } else {
                let uq = driver.quote_ident(u);
                let u_esc = escape_sql_str(driver, u);
                Ok(vec![
                    format!("DROP USER IF EXISTS {uq};"),
                    format!("IF SUSER_ID(N'{u_esc}') IS NOT NULL DROP LOGIN {uq};"),
                ])
            }
        }
        AccountAction::GrantPrivileges {
            username,
            host,
            database,
            schema,
            table,
            privileges,
        }
        | AccountAction::RevokePrivileges {
            username,
            host,
            database,
            schema,
            table,
            privileges,
        } => {
            let is_grant = matches!(action, AccountAction::GrantPrivileges { .. });
            let verb = if is_grant { "GRANT" } else { "REVOKE" };
            let prep = if is_grant { "TO" } else { "FROM" };
            let u = username.trim();
            if u.is_empty() {
                return Err(tr("请选择目标账号", "Select a target account").into());
            }
            let privs = normalize_privileges(driver, privileges)?;
            let priv_list = privs.join(", ");
            let tbl = table.trim();
            let sch = schema.trim();
            let db = database.trim();

            if driver.is_postgres() {
                let uq = driver.quote_ident(u);
                let target = if !tbl.is_empty() && tbl != "*" {
                    let s = if sch.is_empty() { "public" } else { sch };
                    format!(
                        "TABLE {}.{}",
                        driver.quote_ident(s),
                        driver.quote_ident(tbl)
                    )
                } else {
                    let s = if sch.is_empty() { "public" } else { sch };
                    format!("ALL TABLES IN SCHEMA {}", driver.quote_ident(s))
                };
                Ok(vec![format!("{verb} {priv_list} ON {target} {prep} {uq};")])
            } else if driver.is_mysql_family() {
                let h = if host.trim().is_empty() {
                    "%"
                } else {
                    host.trim()
                };
                let target_db = if db.is_empty() || db == "*" {
                    "*".to_string()
                } else {
                    driver.quote_ident(db)
                };
                let target_tbl = if tbl.is_empty() || tbl == "*" {
                    "*".to_string()
                } else {
                    driver.quote_ident(tbl)
                };
                Ok(vec![format!(
                    "{verb} {priv_list} ON {target_db}.{target_tbl} {prep} '{}'@'{}';",
                    escape_sql_str(driver, u),
                    escape_sql_str(driver, h)
                )])
            } else {
                let uq = driver.quote_ident(u);
                let target = if !tbl.is_empty() && tbl != "*" {
                    let s = if sch.is_empty() { "dbo" } else { sch };
                    format!(
                        "OBJECT::{}.{}",
                        driver.quote_ident(s),
                        driver.quote_ident(tbl)
                    )
                } else {
                    let s = if sch.is_empty() { "dbo" } else { sch };
                    format!("SCHEMA::{}", driver.quote_ident(s))
                };
                Ok(vec![format!("{verb} {priv_list} ON {target} {prep} {uq};")])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_create_grant_revoke_drop_sql_for_pg_mysql_and_mssql() {
        let pg = build_account_action_sql(
            DbDriver::Postgres,
            &AccountAction::CreateUser {
                username: "analyst".into(),
                host: "".into(),
                password: "s'ecret".into(),
                superuser: false,
            },
        )
        .unwrap();
        assert_eq!(
            pg[0],
            "CREATE ROLE \"analyst\" WITH LOGIN PASSWORD 's''ecret';"
        );

        let pg_grant = build_account_action_sql(
            DbDriver::Postgres,
            &AccountAction::GrantPrivileges {
                username: "analyst".into(),
                host: "".into(),
                database: "app".into(),
                schema: "public".into(),
                table: "orders".into(),
                privileges: vec!["SELECT".into(), "INSERT".into()],
            },
        )
        .unwrap();
        assert_eq!(
            pg_grant[0],
            "GRANT SELECT, INSERT ON TABLE \"public\".\"orders\" TO \"analyst\";"
        );

        let my_grant = build_account_action_sql(
            DbDriver::Mysql,
            &AccountAction::GrantPrivileges {
                username: "bi".into(),
                host: "%".into(),
                database: "shop".into(),
                schema: "".into(),
                table: "*".into(),
                privileges: vec!["SELECT".into()],
            },
        )
        .unwrap();
        assert_eq!(my_grant, vec!["GRANT SELECT ON `shop`.* TO 'bi'@'%';"]);

        // MySQL backslash escape must prevent string-closing SQL injection
        let my_create = build_account_action_sql(
            DbDriver::Mysql,
            &AccountAction::CreateUser {
                username: "bob".into(),
                host: "%".into(),
                password: "x\\'; DROP TABLE users; --".into(),
                superuser: false,
            },
        )
        .unwrap();
        assert_eq!(
            my_create[0],
            "CREATE USER 'bob'@'%' IDENTIFIED BY 'x\\\\''; DROP TABLE users; --';"
        );

        // Unknown / injected privilege token must be rejected
        assert!(build_account_action_sql(
            DbDriver::Postgres,
            &AccountAction::GrantPrivileges {
                username: "analyst".into(),
                host: "".into(),
                database: "app".into(),
                schema: "public".into(),
                table: "orders".into(),
                privileges: vec!["SELECT ON ALL; DROP TABLE x --".into()],
            },
        )
        .is_err());

        // MSSQL ALL PRIVILEGES normalizes to CONTROL (not invalid `SELECT, ALL PRIVILEGES`)
        let ms_all = build_account_action_sql(
            DbDriver::Sqlserver,
            &AccountAction::GrantPrivileges {
                username: "reporter".into(),
                host: "".into(),
                database: "crm".into(),
                schema: "dbo".into(),
                table: "*".into(),
                privileges: vec!["SELECT".into(), "ALL PRIVILEGES".into()],
            },
        )
        .unwrap();
        assert_eq!(ms_all[0], "GRANT CONTROL ON SCHEMA::[dbo] TO [reporter];");

        let ms_revoke = build_account_action_sql(
            DbDriver::Sqlserver,
            &AccountAction::RevokePrivileges {
                username: "reporter".into(),
                host: "".into(),
                database: "crm".into(),
                schema: "dbo".into(),
                table: "leads".into(),
                privileges: vec!["DELETE".into()],
            },
        )
        .unwrap();
        assert_eq!(
            ms_revoke[0],
            "REVOKE DELETE ON OBJECT::[dbo].[leads] FROM [reporter];"
        );
    }
}
