use super::config_dir;
use crate::adapter::DbDriver;
use std::{fs, io, path::Path};

const FILENAME: &str = "recent_drivers.json";

#[derive(Default)]
pub(crate) struct RecentDrivers(Vec<DbDriver>);

impl RecentDrivers {
    pub(crate) fn load() -> Self {
        Self::read_from(&config_dir()).unwrap_or_default()
    }

    fn read_from(dir: &Path) -> io::Result<Self> {
        match fs::File::open(dir.join(FILENAME)) {
            Ok(file) => {
                let raw: Vec<serde_json::Value> = serde_json::from_reader(file)?;
                let drivers = raw
                    .into_iter()
                    .filter_map(|v| serde_json::from_value::<DbDriver>(v).ok())
                    .collect();
                Ok(Self(drivers))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn matching_choices(&self, search: &str) -> (Vec<DbDriver>, Vec<DbDriver>) {
        let catalog: Vec<_> = DbDriver::ALL
            .into_iter()
            .filter(|driver| driver.allows_new_connections())
            .filter(|driver| driver.matches_search(search))
            .collect();
        let recent = self
            .0
            .iter()
            .copied()
            .filter(|driver| catalog.contains(driver))
            .collect();
        (recent, catalog)
    }

    fn promote(&mut self, driver: DbDriver) {
        self.0.retain(|d| *d != driver);
        self.0.insert(0, driver);
    }

    pub(crate) fn record(&mut self, driver: DbDriver) {
        self.promote(driver);
        if let Ok(saved) = Self::save_choice(&config_dir(), driver) {
            *self = saved;
        }
    }

    fn save_choice(dir: &Path, driver: DbDriver) -> io::Result<Self> {
        // Multiple open copies of VeloDB may select different drivers.
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("recent_drivers.lock"))?;
        lock.lock()?;
        let mut recent = Self::read_from(dir).or_else(|e| match e.kind() {
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => Ok(Self::default()),
            _ => Err(e),
        })?;
        recent.promote(driver);
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), &recent.0)?;
        file.persist(dir.join(FILENAME))?;
        Ok(recent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_selections_survive_reopening_and_remain_in_the_filtered_catalog() {
        use DbDriver::*;
        let dir = tempfile::tempdir().unwrap();
        let initial = RecentDrivers::read_from(dir.path()).unwrap();
        let (recent, catalog) = initial.matching_choices("");
        assert!(recent.is_empty());
        assert_eq!(catalog.len(), DbDriver::ALL.len());
        for driver in [Sqlite, Mariadb, Sqlite, Clickhouse] {
            RecentDrivers::save_choice(dir.path(), driver).unwrap();
        }
        // Retired driver names stored in older files should be skipped cleanly.
        fs::write(
            dir.path().join(FILENAME),
            r#"["clickhouse","duckdb","sqlite","mariadb","snowflake"]"#,
        )
        .unwrap();
        let reopened = RecentDrivers::read_from(dir.path()).unwrap();
        assert_eq!(
            reopened.matching_choices(""),
            (vec![Clickhouse, Sqlite, Mariadb], catalog)
        );
        assert_eq!(
            reopened.matching_choices("sqlite3"),
            (vec![Sqlite], vec![Sqlite])
        );
        assert_eq!(
            reopened.matching_choices("ClickHouse"),
            (vec![Clickhouse], vec![Clickhouse])
        );
        assert_eq!(
            reopened.matching_choices("no-such-driver"),
            (vec![], vec![])
        );
    }
}
