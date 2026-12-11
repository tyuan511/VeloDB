use super::{read_text, Entry, Source};
use velodeck_core::i18n::tr;
use anyhow::{Context, Result};
use roxmltree::Document;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

impl Source {
    pub fn read_local(self) -> Result<Vec<Entry>> {
        let home = dirs::home_dir().context(tr("无法定位用户目录", "Failed to locate home directory"))?;
        let workspace = std::env::var_os("DBEAVER_WORKSPACE").map(PathBuf::from);
        let data = std::env::var_os("DBEAVER_DATA").map(PathBuf::from);
        let workspace = workspace.or_else(|| data.map(|p| p.join("workspace6")));
        self.discover(&home, workspace.as_deref())
    }

    pub(super) fn discover(self, home: &Path, workspace: Option<&Path>) -> Result<Vec<Entry>> {
        let mut scan = Scan::default();
        match self {
            Self::DBeaver => {
                let default = home.join("Library/DBeaverData/workspace6");
                for project in scan
                    .children(workspace.unwrap_or(&default))
                    .into_iter()
                    .filter(|p| p.is_dir())
                {
                    for file in scan.children(&project.join(".dbeaver")) {
                        let name = file
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or_default();
                        if name.starts_with("data-sources") && name.ends_with(".json") {
                            scan.files.insert(file);
                        }
                    }
                }
            }
            Self::DataGrip => scan.jetbrains(home),
            Self::Navicat => scan.navicat(home),
            Self::MySqlWorkbench => {
                scan.add_file(home.join("Library/Application Support/MySQL/Workbench/connections.xml"));
            }
            Self::PgAdmin => scan.add_file(home.join(".pgadmin/pgadmin4.db")),
            Self::SequelAce => scan.add_file(home.join(
                "Library/Containers/com.sequel-ace.sequel-ace/Data/Library/Application Support/Sequel Ace/Data/Favorites.plist",
            )),
            Self::SequelPro => {
                scan.add_file(home.join("Library/Application Support/Sequel Pro/Data/Favorites.plist"));
            }
            Self::TablePlus => {
                for bundle in ["com.tinyapp.TablePlus", "com.tinyapp.TablePlus-setapp"] {
                    let support = home.join("Library/Application Support").join(bundle);
                    scan.add_file(support.join("Data/Connections.plist"));
                    scan.add_file(support.join("Connections.plist"));
                }
            }
        }
        let mut entries = Vec::new();
        for path in scan.files {
            match self.read(&path) {
                Ok(mut records) => entries.append(&mut records),
                Err(err) => scan.errors.push((path, err)),
            }
        }
        entries.sort_by_cached_key(|e| e.name.to_lowercase());
        if entries.is_empty() && !scan.errors.is_empty() {
            let (path, err) = scan.errors.remove(0);
            return Err(err).with_context(|| path.display().to_string());
        }
        entries.extend(
            scan.errors
                .into_iter()
                .map(|(path, err)| Entry::new(&path.display().to_string(), Err(err))),
        );
        Ok(entries)
    }
}

#[derive(Default)]
struct Scan {
    files: BTreeSet<PathBuf>,
    errors: Vec<(PathBuf, anyhow::Error)>,
}

impl Scan {
    fn children(&mut self, dir: &Path) -> Vec<PathBuf> {
        match fs::read_dir(dir) {
            Ok(items) => items
                .filter_map(|item| match item {
                    Ok(entry) => Some(entry.path()),
                    Err(e) => {
                        self.error(dir, e);
                        None
                    }
                })
                .collect(),
            Err(e) => {
                self.error(dir, e);
                Vec::new()
            }
        }
    }

    fn error(&mut self, path: &Path, error: io::Error) {
        if error.kind() != io::ErrorKind::NotFound {
            self.errors.push((path.to_owned(), error.into()));
        }
    }

    fn add_file(&mut self, path: PathBuf) {
        match fs::metadata(&path) {
            Ok(m) if m.is_file() => {
                self.files.insert(fs::canonicalize(&path).unwrap_or(path));
            }
            Ok(_) => {}
            Err(e) => self.error(&path, e),
        }
    }

    fn navicat(&mut self, home: &Path) {
        let library = home.join("Library");
        let mut libraries = vec![library.clone()];
        for dir in self.children(&library.join("Containers")) {
            let name = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if name.starts_with("com.prect.navicat") || name.starts_with("com.navicat.") {
                libraries.push(dir.join("Data/Library"));
            }
        }
        for lib in libraries {
            self.add_file(
                lib.join("Application Support/PremiumSoft CyberTech/Navicat CC/Common/conn.plist"),
            );
            for path in self.children(&lib.join("Preferences")) {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                if name.starts_with("com.prect.Navicat") && name.ends_with(".plist") {
                    self.add_file(path);
                }
            }
        }
    }

    fn jetbrains(&mut self, home: &Path) {
        let mut projects: BTreeSet<_> = self
            .children(&home.join("DataGripProjects"))
            .into_iter()
            .filter(|p| p.is_dir())
            .collect();
        for ide in self.children(&home.join("Library/Application Support/JetBrains")) {
            let name = ide.file_name().and_then(|s| s.to_str()).unwrap_or_default();
            if ![
                "DataGrip",
                "IntelliJIdea",
                "IdeaIC",
                "PyCharm",
                "WebStorm",
                "PhpStorm",
                "GoLand",
                "RubyMine",
                "Rider",
                "CLion",
                "RustRover",
                "Aqua",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            let options = ide.join("options");
            self.add_file(options.join("dataSources.xml"));
            // DataGrip also keeps managed projects under its IDE configuration directory.
            projects.extend(
                self.children(&ide.join("projects"))
                    .into_iter()
                    .filter(|p| p.is_dir()),
            );
            let recent = options.join("recentProjects.xml");
            match read_text(&recent) {
                Ok(text) => match recent_projects(&text, home) {
                    Ok(paths) => projects.extend(paths),
                    Err(e) => self.errors.push((recent, e)),
                },
                Err(e) => self.error(&recent, e),
            }
            // Some IDE versions use a separate XML file per global data source.
            // A UUID-named introspection cache can live alongside dataSources.xml.
            if !options.join("dataSources.xml").is_file() {
                for file in self.children(&options.join("dataSources")) {
                    if file.extension().is_some_and(|ext| ext == "xml") {
                        self.add_file(file);
                    }
                }
            }
        }
        for project in projects {
            self.add_file(project.join(".idea/dataSources.xml"));
        }
    }
}

fn recent_projects(text: &str, home: &Path) -> Result<Vec<PathBuf>> {
    let doc = Document::parse(text).context(tr(
        "无法读取 JetBrains 最近项目列表",
        "Failed to parse JetBrains recent projects list",
    ))?;
    let mut paths = Vec::new();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let candidate = match (node.tag_name().name(), node.attribute("name")) {
            ("entry", _)
                if node
                    .ancestors()
                    .any(|n| n.attribute("name") == Some("additionalInfo")) =>
            {
                node.attribute("key")
            }
            ("option", Some("lastProjectLocation" | "lastOpenedProject")) => {
                node.attribute("value")
            }
            ("option", _)
                if node
                    .ancestors()
                    .any(|n| matches!(n.attribute("name"), Some("recentPaths" | "openPaths"))) =>
            {
                node.attribute("value")
            }
            _ => None,
        };
        if let Some(value) = candidate {
            let path = value
                .strip_prefix("$USER_HOME$/")
                .or_else(|| value.strip_prefix("~/"))
                .map(|p| home.join(p))
                .unwrap_or_else(|| PathBuf::from(value));
            if path.is_absolute() {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}
