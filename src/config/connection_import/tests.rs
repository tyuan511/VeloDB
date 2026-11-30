use super::*;
use std::fs;

#[test]
fn preview_has_one_choice_per_new_importable_connection() {
    let cfg = server_config(DbDriver::Postgres, "reports.example", "", "", "reader").unwrap();
    let rows = || {
        vec![
            Entry::new("跳板机", Err(anyhow!("需要手动配置隧道"))),
            Entry::new("报表库", Ok(cfg.clone())),
            Entry::new("报表库", Ok(cfg.clone())),
        ]
    };
    let choices = import_choices(rows(), &[]);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].config.name, "报表库");
    assert!(!choices[0].selected);
    assert!(import_choices(rows(), std::slice::from_ref(&choices[0].config)).is_empty());
}

#[test]
fn dbeaver_project_mixed_drivers_and_routes() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path().join("General/.dbeaver");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("data-sources.json"), r#"{"connections":{
        "one":{"name":"订单","provider":"postgresql","driver":"postgres-jdbc","read-only":true,
            "configuration":{"url":"jdbc:postgresql://[::1]:5440/sales?sslmode=verify-full",
            "host":"stale","type":"prod","auth-properties":{"user":"ops"}}},
        "two":{"name":"SSH","provider":"mysql","configuration":{"host":"internal","handlers":{"ssh":{"enabled":true}}}},
        "three":{"name":"未知","driver":"other","configuration":{}},
        "four":{"name":"Maria","driver":"mariadb","provider":"mysql","configuration":{"host":"db.example","port":3307,"database":"app"}}
    }}"#).unwrap();
    let entries = Source::DBeaver
        .discover(project.path(), Some(project.path()))
        .unwrap();
    let pg = entries
        .iter()
        .find(|e| e.name == "订单")
        .unwrap()
        .config
        .as_ref()
        .unwrap();
    assert_eq!(
        (&*pg.host, pg.port, &*pg.database, &*pg.username),
        ("::1", 5440, "sales", "ops")
    );
    assert_eq!(pg.ssl_mode, SslMode::VerifyFull);
    assert!(pg.read_only);
    assert_eq!(pg.env, "prod");
    let maria = entries
        .iter()
        .find(|e| e.name == "Maria")
        .unwrap()
        .config
        .as_ref()
        .unwrap();
    assert_eq!((maria.driver, maria.port), (DbDriver::Mariadb, 3307));
    assert_eq!(entries.iter().filter(|e| e.config.is_err()).count(), 2);
}

#[test]
fn navicat_native_binary_and_xml_stores_allow_partial_import_and_retry() {
    let home = tempfile::tempdir().unwrap();
    let common = home
        .path()
        .join("Library/Application Support/PremiumSoft CyberTech/Navicat CC/Common");
    let prefs = home.path().join("Library/Preferences");
    fs::create_dir_all(&common).unwrap();
    fs::create_dir_all(&prefs).unwrap();
    let xml = r#"<plist version="1.0"><dict><key>Connections</key><dict><key>MySQL</key><dict>
        <key>Shop</key><dict><key>host</key><string>db.example</string><key>port</key><integer>3308</integer>
        <key>defaultdatabase</key><string>orders</string><key>username</key><string>reader</string>
        <key>password</key><data>YQ==</data></dict>
        <key>Via SSH</key><dict><key>host</key><string>internal</string><key>ssh</key><true/>
        <key>ssh_param</key><dict><key>host</key><string>relay</string></dict></dict>
        </dict></dict></dict></plist>"#;
    plist::Value::from_reader_xml(xml.as_bytes())
        .unwrap()
        .to_file_binary(common.join("conn.plist"))
        .unwrap();
    fs::write(
        prefs.join("com.prect.NavicatPremium.plist"),
        r#"<plist version="1.0"><dict><key>Servers</key><dict>
        <key>Report</key><dict><key>ConnType</key><string>POSTGRESQL</string>
        <key>Host</key><string>reports.example</string></dict>
        </dict></dict></plist>"#,
    )
    .unwrap();
    let entries = Source::Navicat.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 3);
    let mut choices = import_choices(entries, &[]);
    assert_eq!(choices.len(), 2);
    assert!(selected_connections(&choices, &[]).is_empty());
    let shop = choices
        .iter_mut()
        .find(|e| e.config.name == "Shop")
        .unwrap();
    let c = &shop.config;
    assert_eq!(
        (&*c.host, c.port, &*c.database, &*c.username),
        ("db.example", 3308, "orders", "reader")
    );
    assert!(c.password.is_empty());
    shop.selected = true;
    let first = selected_connections(&choices, &[]);
    assert_eq!(first.len(), 1);
    let store = tempfile::tempdir().unwrap();
    let (saved, written) = save_selected(store.path(), &choices).unwrap();
    assert_eq!(written, 1);
    assert_eq!(saved[0].name, "Shop");
    let (reloaded, again) = save_selected(store.path(), &choices).unwrap();
    assert_eq!(again, 0);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].id, saved[0].id);
    let entries = Source::Navicat.discover(home.path(), None).unwrap();
    let remaining = import_choices(entries, &first);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].config.name, "Report");
}

#[tokio::test]
async fn jetbrains_project_reads_the_original_sqlite_database() {
    let project = tempfile::tempdir().unwrap();
    let work = project.path().join("code/report");
    let dir = work.join(".idea");
    fs::create_dir_all(&dir).unwrap();
    let options = project
        .path()
        .join("Library/Application Support/JetBrains/DataGrip2026.2/options");
    fs::create_dir_all(&options).unwrap();
    fs::write(options.join("recentProjects.xml"), r#"<application><component name="RecentProjectsManager">
        <option name="additionalInfo"><map><entry key="$USER_HOME$/code/report"/></map></option></component></application>"#).unwrap();

    fs::write(dir.join("dataSources.xml"), r#"<project><component name="DataSourceManagerImpl">
        <data-source name="本地" uuid="a"><jdbc-url>jdbc:sqlite:$PROJECT_DIR$/数据 #1.db</jdbc-url></data-source>
        <data-source name="远端" uuid="b"><jdbc-url>jdbc:mysql://db.example/test</jdbc-url></data-source>
        <data-source name="隧道" uuid="c"><jdbc-url>jdbc:mysql://internal/test</jdbc-url></data-source>
        </component></project>"#).unwrap();
    fs::write(
        dir.join("dataSources.local.xml"),
        r#"<project><component>
        <data-source uuid="b"><user-name>viewer</user-name></data-source>
        <data-source uuid="c"><ssh-settings enabled="true"/></data-source>
        </component></project>"#,
    )
    .unwrap();
    rusqlite::Connection::open(work.join("数据 #1.db"))
        .unwrap()
        .execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES (42)")
        .unwrap();
    let entries = Source::DataGrip.discover(project.path(), None).unwrap();
    assert_eq!(
        entries
            .iter()
            .find(|e| e.name == "远端")
            .unwrap()
            .config
            .as_ref()
            .unwrap()
            .username,
        "viewer"
    );
    assert!(entries
        .iter()
        .find(|e| e.name == "隧道")
        .unwrap()
        .config
        .is_err());
    let cfg = entries
        .into_iter()
        .find(|e| e.name == "本地")
        .unwrap()
        .config
        .unwrap();
    let adapter = crate::adapter::create_adapter(cfg).unwrap();
    let result = adapter
        .execute_sql("SELECT x FROM marker", true)
        .await
        .unwrap();
    assert_eq!(result.rows[0][0].as_deref(), Some("42"));
}

#[test]
fn discovery_distinguishes_an_empty_app_from_a_damaged_project() {
    let home = tempfile::tempdir().unwrap();
    for source in [Source::DBeaver, Source::DataGrip, Source::Navicat] {
        assert!(source.discover(home.path(), None).unwrap().is_empty());
    }
    let dir = home
        .path()
        .join("Library/DBeaverData/workspace6/Sales/.dbeaver");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("data-sources.json"), "invalid").unwrap();
    assert!(Source::DBeaver.discover(home.path(), None).is_err());
    fs::write(dir.join("data-sources-development.json"), r#"{"connections":{"ok":{"name":"Local","driver":"mysql","configuration":{"host":"localhost"}}}}"#).unwrap();
    let entries = Source::DBeaver.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "Local");
    assert!(entries[1].config.is_err());
}

#[tokio::test]
async fn tableplus_discovers_standalone_and_setapp_and_saves_only_selected_connections() {
    let home = tempfile::tempdir().unwrap();
    let standard = home
        .path()
        .join("Library/Application Support/com.tinyapp.TablePlus/Data");
    let setapp = home
        .path()
        .join("Library/Application Support/com.tinyapp.TablePlus-setapp/Data");
    fs::create_dir_all(&standard).unwrap();
    fs::create_dir_all(&setapp).unwrap();
    let local_db = home.path().join("库存.db");
    rusqlite::Connection::open(&local_db)
        .unwrap()
        .execute_batch("CREATE TABLE stock(n); INSERT INTO stock VALUES (17)")
        .unwrap();
    let xml = r#"<plist version="1.0"><array><dict>
        <key>ConnectionName</key><string>Sales</string><key>Driver</key><string>PostgreSQL</string>
        <key>DatabaseHost</key><string>db.example</string><key>DatabasePort</key><integer>5440</integer>
        <key>DatabaseName</key><string>orders</string><key>DatabaseUser</key><string>reader</string>
        <key>Enviroment</key><string>production</string><key>isOverSSH</key><false/>
        <key>TLSMode</key><integer>0</integer><key>isReadOnly</key><integer>1</integer>
        </dict><dict><key>ConnectionName</key><string>Tunnel</string><key>Driver</key><string>MySQL</string>
        <key>isOverSSH</key><integer>1</integer></dict></array></plist>"#;
    plist::Value::from_reader_xml(xml.as_bytes())
        .unwrap()
        .to_file_binary(standard.join("Connections.plist"))
        .unwrap();
    let mut sqlite = plist::Dictionary::new();
    sqlite.insert("ConnectionName".into(), "库存".into());
    sqlite.insert("Driver".into(), "SQLite".into());
    sqlite.insert("DatabasePath".into(), local_db.to_str().unwrap().into());
    plist::Value::Array(vec![plist::Value::Dictionary(sqlite)])
        .to_file_xml(setapp.join("Connections.plist"))
        .unwrap();

    let entries = Source::TablePlus.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 3);
    let sales = entries
        .iter()
        .find(|e| e.name == "Sales")
        .unwrap()
        .config
        .as_ref()
        .unwrap();
    assert_eq!(
        (
            &*sales.host,
            sales.port,
            &*sales.username,
            &*sales.database,
            &*sales.env
        ),
        ("db.example", 5440, "reader", "orders", "prod")
    );
    assert!(sales.read_only && sales.password.is_empty());
    assert!(entries
        .iter()
        .find(|e| e.name == "Tunnel")
        .unwrap()
        .config
        .is_err());
    let mut choices = import_choices(entries, &[]);
    assert!(choices.iter().all(|e| !e.selected));
    choices
        .iter_mut()
        .find(|e| e.config.name == "库存")
        .unwrap()
        .selected = true;
    let store = tempfile::tempdir().unwrap();
    let (mut saved, count) = save_selected(store.path(), &choices).unwrap();
    assert_eq!((saved.len(), count), (1, 1));
    let adapter = crate::adapter::create_adapter(saved.pop().unwrap()).unwrap();
    assert_eq!(
        adapter
            .execute_sql("SELECT n FROM stock", true)
            .await
            .unwrap()
            .rows[0][0]
            .as_deref(),
        Some("17")
    );
    assert_eq!(save_selected(store.path(), &choices).unwrap().1, 0);
}

#[test]
fn workbench_reads_tcp_profiles_and_preserves_security_settings() {
    let home = tempfile::tempdir().unwrap();
    let dir = home
        .path()
        .join("Library/Application Support/MySQL/Workbench");
    fs::create_dir_all(&dir).unwrap();
    let mut xml = String::from(
        r#"<data grt_format="2.0"><value type="list" content-type="object" content-struct-name="db.mgmt.Connection">"#,
    );
    for (name, driver, fields) in [
        (
            "Analytics",
            "native",
            r#"<value key="hostName">mysql.example</value><value key="userName">reader</value><value key="port">3307</value><value key="schema">sales</value><value key="useSSL">4</value>"#,
        ),
        (
            "Legacy",
            "native",
            r#"<value key="host">localhost</value><value key="username">dev</value>"#,
        ),
        (
            "Tunnel",
            "native_sshtun",
            r#"<value key="hostName">internal</value>"#,
        ),
        (
            "Custom CA",
            "native",
            r#"<value key="hostName">private</value><value key="useSSL">2</value><value key="sslCA">ca.pem</value>"#,
        ),
    ] {
        xml.push_str(&format!(r#"<value type="object" struct-name="db.mgmt.Connection"><link key="driver">com.mysql.rdbms.mysql.driver.{driver}</link><value key="name">{name}</value><value type="dict" key="parameterValues">{fields}</value></value>"#));
    }
    xml.push_str("</value></data>");
    fs::write(dir.join("connections.xml"), xml).unwrap();
    let entries = Source::MySqlWorkbench.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 4);
    let cfg = entries[0].config.as_ref().unwrap();
    assert_eq!(
        (
            &*cfg.name,
            &*cfg.host,
            cfg.port,
            &*cfg.username,
            &*cfg.database,
            cfg.ssl_mode
        ),
        (
            "Analytics",
            "mysql.example",
            3307,
            "reader",
            "sales",
            SslMode::VerifyFull
        )
    );
    assert!(entries[1].config.is_err() && entries[3].config.is_err());
    let old = entries[2].config.as_ref().unwrap();
    assert_eq!(
        (&*old.username, old.port, old.ssl_mode),
        ("dev", 3306, SslMode::Disable)
    );
    let mut choices = import_choices(entries, &[]);
    assert_eq!(choices.len(), 2);
    choices[0].selected = true;
    let (saved, count) = save_selected(home.path(), &choices).unwrap();
    assert_eq!(count, 1);
    assert_eq!(saved[0].name, "Analytics");
}

#[test]
fn sequel_reads_nested_native_favorites_for_each_app() {
    let home = tempfile::tempdir().unwrap();
    let xml = r#"<plist version="1.0"><dict><key>Favorites Root</key><dict>
    <key>Name</key><string>Favorites</string><key>Children</key><array><dict>
    <key>Name</key><string>Team</string><key>Children</key><array><dict>
    <key>name</key><string>Orders</string><key>type</key><integer>0</integer>
    <key>host</key><string>sequel.example</string><key>port</key><string>3310</string>
    <key>user</key><string>analyst</string><key>database</key><string>orders</string>
    <key>useSSL</key><integer>1</integer></dict><dict>
    <key>name</key><string>SSH</string><key>type</key><integer>2</integer></dict><dict>
    <key>name</key><string>Standard</string><key>type</key><integer>0</integer>
    <key>host</key><string>localhost</string><key>useSSL</key><false/></dict>
    </array></dict></array></dict></dict></plist>"#;
    let plist = plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
    for (source, path) in [
        (Source::SequelAce, "Library/Containers/com.sequel-ace.sequel-ace/Data/Library/Application Support/Sequel Ace/Data/Favorites.plist"),
        (Source::SequelPro, "Library/Application Support/Sequel Pro/Data/Favorites.plist"),
    ] {
        let path = home.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if source == Source::SequelAce {
            plist.to_file_binary(&path).unwrap();
        } else {
            plist.to_file_xml(&path).unwrap();
        }
        let entries = source.discover(home.path(), None).unwrap();
        assert_eq!(entries.len(), 3);
            let cfg = entries[0].config.as_ref().unwrap();
        assert_eq!((&*cfg.name, cfg.driver, &*cfg.host, cfg.port, &*cfg.username, &*cfg.database, cfg.ssl_mode),
                   ("Orders", DbDriver::Mysql, "sequel.example", 3310, "analyst", "orders", SslMode::Require));
        assert!(entries[1].config.as_ref().unwrap_err().contains("SSH"));
        assert_eq!(entries[2].config.as_ref().unwrap().ssl_mode, if source == Source::SequelAce { SslMode::Prefer } else { SslMode::Disable });
    }
}

#[test]
fn pgadmin_reads_desktop_registrations_from_current_and_legacy_databases() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".pgadmin");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pgadmin4.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(r#"CREATE TABLE user(id INTEGER PRIMARY KEY, email TEXT);
        INSERT INTO user VALUES (1, 'pgadmin4@pgadmin.org'), (2, 'other@example.org');
        CREATE TABLE server(name TEXT, host TEXT, port INTEGER, maintenance_db TEXT,
            username TEXT, user_id INTEGER, ssl_mode TEXT, sslrootcert TEXT, use_ssh_tunnel INTEGER);
        INSERT INTO server VALUES ('Reports','pg.example',5544,'reports','reader',1,'require','',0),
            ('Tenant','other',5432,'postgres','other',2,'prefer',NULL,0),
            ('Tunnel','internal',5432,'postgres','reader',1,'prefer',NULL,1),
            ('Certificate','private',5432,'postgres','reader',1,'verify-full','cert.pem',0);"#).unwrap();
    let entries = Source::PgAdmin.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 3);
    assert!(entries[0].config.is_err() && entries[2].config.is_err());
    let cfg = entries[1].config.as_ref().unwrap();
    assert_eq!(
        (
            &*cfg.host,
            cfg.port,
            &*cfg.database,
            &*cfg.username,
            cfg.ssl_mode
        ),
        ("pg.example", 5544, "reports", "reader", SslMode::Require)
    );
    db.execute_batch(r#"ALTER TABLE server DROP COLUMN ssl_mode;
        ALTER TABLE server DROP COLUMN sslrootcert;
        ALTER TABLE server ADD COLUMN connection_params TEXT;
        ALTER TABLE server ADD COLUMN is_adhoc INTEGER DEFAULT 0;
        UPDATE server SET connection_params='{"sslmode":"verify-full","connect_timeout":10}' WHERE name='Reports';
        UPDATE server SET is_adhoc=1 WHERE name='Tunnel';
        UPDATE server SET connection_params='{"hostaddr":"127.0.0.1"}' WHERE name='Certificate';"#).unwrap();
    drop(db);
    let original = fs::read(&path).unwrap();
    let entries = Source::PgAdmin.discover(home.path(), None).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].config.is_err());
    assert_eq!(
        entries[1].config.as_ref().unwrap().ssl_mode,
        SslMode::VerifyFull
    );
    assert_eq!(fs::read(&path).unwrap(), original);
}
