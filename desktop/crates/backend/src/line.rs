//! Connections between two programs on this computer: named pipes of Windows, and sockets elsewhere.

use std::io::Result;

#[cfg(windows)]
mod system {
    use super::Result;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};

    pub type Connection = NamedPipeClient;
    /// One that waits for its answers.
    pub type Plain = std::fs::File;

    pub fn name(own: &str) -> String {
        format!(r"\\.\pipe\{own}")
    }

    pub async fn connect(name: &str) -> Result<Connection> {
        ClientOptions::new().open(name)
    }

    pub fn dial(name: &str) -> Result<Plain> {
        std::fs::File::options().read(true).write(true).open(name)
    }

    /// Only to say something.
    pub fn call(name: &str) -> Result<Plain> {
        std::fs::File::options().write(true).open(name)
    }

    /// Hears those who [`call`].
    pub struct Ears {
        name: String,
        own: NamedPipeServer,
    }

    impl Ears {
        pub fn new(name: String) -> Result<Self> {
            let own = ServerOptions::new().first_pipe_instance(true).access_outbound(false).create(&name)?;
            Ok(Self { name, own })
        }

        pub async fn next(&mut self) -> Result<NamedPipeServer> {
            self.own.connect().await?;
            // The next one can come while this one is still read.
            let next = ServerOptions::new().access_outbound(false).create(&self.name)?;
            Ok(std::mem::replace(&mut self.own, next))
        }
    }

    pub fn discord() -> String {
        name("discord-ipc-")
    }
}

#[cfg(unix)]
mod system {
    use super::Result;
    use std::os::unix::fs::DirBuilderExt as _;
    use std::path::PathBuf;
    use tokio::net::{UnixListener, UnixStream};

    pub type Connection = UnixStream;
    /// One that waits for its answers.
    pub type Plain = std::os::unix::net::UnixStream;

    fn runtime() -> PathBuf {
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
    }

    /// In a folder that only this user can look into.
    pub fn name(own: &str) -> String {
        // SAFETY: It only asks.
        let folder = runtime().join(format!("polarity-{}", unsafe { libc::getuid() }));
        std::fs::DirBuilder::new().mode(0o700).create(&folder).ok();
        folder.join(own).to_string_lossy().into_owned()
    }

    pub async fn connect(name: &str) -> Result<Connection> {
        UnixStream::connect(name).await
    }

    pub fn dial(name: &str) -> Result<Plain> {
        Plain::connect(name)
    }

    /// Only to say something.
    pub fn call(name: &str) -> Result<Plain> {
        dial(name)
    }

    /// Hears those who [`call`].
    pub struct Ears {
        name: String,
        own: UnixListener,
    }

    impl Ears {
        pub fn new(name: String) -> Result<Self> {
            // One that nobody hears is left from an app that ended badly.
            if dial(&name).is_err() {
                std::fs::remove_file(&name).ok();
            }
            Ok(Self { own: UnixListener::bind(&name)?, name })
        }

        pub async fn next(&mut self) -> Result<UnixStream> {
            Ok(self.own.accept().await?.0)
        }
    }

    impl Drop for Ears {
        fn drop(&mut self) {
            std::fs::remove_file(&self.name).ok();
        }
    }

    /// Discord from Flatpak or Snap has a folder of its own.
    pub fn discord() -> String {
        let folders = ["", "app/com.discordapp.Discord", "snap.discord"].map(|own| runtime().join(own));
        let own = folders.iter().find(|folder| folder.join("discord-ipc-0").exists()).unwrap_or(&folders[0]);
        own.join("discord-ipc-").to_string_lossy().into_owned()
    }
}

pub use system::*;
