//! Which Polarity this is. The released one, the one that tries what comes next and one that somebody built
//! can be on a computer beside each other, so each has its own name, folders and secrets.

/// The names the system and the files of the user know an app by.
#[derive(Debug, PartialEq, Eq)]
pub struct Channel {
    pub name: &'static str,
    /// What the system knows it by.
    pub id: &'static str,
    /// What its links begin with.
    pub scheme: &'static str,
    /// Its folder among those of all apps.
    pub folder: &'static str,
    /// What its secrets are filed under.
    pub service: &'static str,
    /// The name of its file once it is installed. Cargo always calls it `polarity`.
    pub program: &'static str,
    /// Where people fetch it themselves.
    pub page: &'static str,
}

/// The names Polarity had before it was a native app. With them it finds all that was kept then.
pub const RELEASE: Channel = Channel {
    name: "Polarity",
    id: "app.getpolar.desktop",
    scheme: "polarity",
    folder: "app.getpolar.desktop",
    service: "app.getpolar.desktop",
    program: "polar",
    page: "https://github.com/unzoid/polarity/releases/latest",
};

pub const DEV: Channel = Channel {
    name: "Polarity Dev",
    id: "app.getpolar.desktop.dev",
    scheme: "polarity-dev",
    folder: "app.getpolar.desktop.dev",
    service: "app.getpolar.desktop.dev",
    program: "polarity-dev",
    page: "https://github.com/unzoid/polarity/releases/tag/dev",
};

/// What somebody built, which leaves alone what the others keep.
pub const LOCAL: Channel = Channel {
    name: "Polarity Native",
    id: "app.getpolar.native",
    scheme: "polarity-native",
    folder: if cfg!(target_os = "linux") { "polarity-native" } else { "Polarity Native" },
    service: "polarity-native",
    program: "polarity",
    page: "https://github.com/unzoid/polarity",
};

pub const OWN: Channel = match option_env!("POLARITY_CHANNEL") {
    None => LOCAL,
    Some(channel) => match channel.as_bytes() {
        b"release" => RELEASE,
        b"dev" => DEV,
        _ => panic!("POLARITY_CHANNEL is `release` or `dev`"),
    },
};

/// This build is one of those that people get, and not what somebody built.
pub const IS_RELEASED: bool = option_env!("POLARITY_CHANNEL").is_some();

/// This build is the one that tries what comes next.
pub const IS_DEV: bool =
    matches!(option_env!("POLARITY_CHANNEL"), Some(channel) if matches!(channel.as_bytes(), b"dev"));

/// The version of this build. Those of the dev channel have a number of their own.
pub const VERSION: &str = match option_env!("POLARITY_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_share_nothing() {
        let all = [&RELEASE, &DEV, &LOCAL];
        for names in [
            all.map(|one| one.name),
            all.map(|one| one.id),
            all.map(|one| one.scheme),
            all.map(|one| one.folder),
            all.map(|one| one.service),
            all.map(|one| one.program),
            all.map(|one| one.page),
        ] {
            assert!(names[0] != names[1] && names[0] != names[2] && names[1] != names[2], "{names:?}");
        }
        assert!(semver::Version::parse(VERSION).is_ok());
    }
}
