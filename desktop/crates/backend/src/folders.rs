//! Where the app keeps what is the user's, and what can be fetched again.

use crate::channel::OWN;
use crate::files;
use anyhow::Context as _;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Folders {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    /// The list of the downloads, which belong to this computer and do not move to another with the user.
    pub downloads: PathBuf,
    /// Where films go that are downloaded, unless the user wants them elsewhere.
    pub films: PathBuf,
    /// The folder where all apps keep what is the user's.
    pub roaming: PathBuf,
    /// What the user wrote for mpv, if they want that.
    pub mpv: PathBuf,
    pub former: Former,
    /// These are the folders of the user, and not others for a look or a test. Windows hears nothing of those.
    pub is_real: bool,
}

/// What only the Polarity before this one used, which was a web page in a window.
#[derive(Clone, Debug)]
pub struct Former {
    /// What it fetched. On Windows that lay beside all else of this computer.
    pub cache: PathBuf,
    /// All that its web view kept.
    pub web: PathBuf,
}

impl Folders {
    /// Those of this app among the folders of the user, where the one before it had them too.
    pub fn of_user() -> anyhow::Result<Self> {
        let films = files::videos().join("Polarity");
        #[cfg(windows)]
        {
            let named = |variable: &str| {
                std::env::var_os(variable).map(PathBuf::from).with_context(|| format!("{variable} is not set"))
            };
            let (roaming, own) = (named("APPDATA")?, named("LOCALAPPDATA")?.join(OWN.folder));
            Ok(Self {
                mpv: roaming.join(OWN.folder).join("mpv"),
                data: roaming.join(OWN.folder),
                cache: own.join("cache"),
                logs: own.join("logs"),
                downloads: own.join("downloads"),
                films,
                roaming,
                former: Former { web: own.join("EBWebView"), cache: own },
                is_real: true,
            })
        }
        #[cfg(target_os = "macos")]
        {
            let library = std::env::home_dir().context("there is no home folder")?.join("Library");
            let (roaming, cache) = (library.join("Application Support"), library.join("Caches").join(OWN.folder));
            let data = roaming.join(OWN.folder);
            Ok(Self {
                logs: library.join("Logs").join(OWN.folder),
                downloads: data.join("downloads"),
                mpv: data.join("mpv"),
                former: Former { web: library.join("WebKit").join(OWN.folder), cache: cache.clone() },
                data,
                cache,
                films,
                roaming,
                is_real: true,
            })
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let home = std::env::home_dir().context("there is no home folder")?;
            let named = |variable: &str, usual: &str| {
                let set = std::env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute());
                set.unwrap_or_else(|| home.join(usual))
            };
            let roaming = named("XDG_DATA_HOME", ".local/share");
            let (data, cache) = (roaming.join(OWN.folder), named("XDG_CACHE_HOME", ".cache").join(OWN.folder));
            Ok(Self {
                logs: data.join("logs"),
                downloads: data.join("downloads"),
                mpv: named("XDG_CONFIG_HOME", ".config").join(OWN.folder).join("mpv"),
                former: Former { web: data.clone(), cache: cache.clone() },
                data,
                cache,
                films,
                roaming,
                is_real: true,
            })
        }
    }

    /// All of them in one folder.
    pub fn under(root: PathBuf) -> Self {
        Self {
            cache: root.join("cache"),
            logs: root.join("logs"),
            downloads: root.join("downloads"),
            films: root.join("films"),
            roaming: root.join("roaming"),
            mpv: root.join("mpv"),
            former: Former { cache: root.join("former"), web: root.join("web") },
            data: root,
            is_real: false,
        }
    }
}
