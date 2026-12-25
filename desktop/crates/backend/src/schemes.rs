//! Whose links the system opens with this app: those of its own, and those made for Stremio as long as the user
//! wants that. Whoever had them before gets them back.

use crate::backend::Backend;
use crate::channel::IS_RELEASED;

/// What the links of Stremio begin with.
pub const STREMIO: &str = "stremio";

impl Backend {
    /// Tells the system what the user wants. Takes a moment.
    pub fn claim_links(&self) {
        if !self.folders.is_real {
            return;
        }
        let takes_stremio = self.with_memory(|memory| memory.takes_links);
        self.runtime.spawn_blocking(move || {
            if let Err(error) = system::claim(takes_stremio) {
                tracing::warn!("the system opens links as before: {error}");
            }
        });
    }

    /// The same at the start, unless somebody only tries out what they built.
    pub(crate) fn claim_links_at_first(&self) {
        if IS_RELEASED {
            self.claim_links();
        }
    }
}

/// Gives back what others had before, for whoever takes this app away.
pub fn forget() -> anyhow::Result<()> {
    system::claim(false)
}

#[cfg(windows)]
mod system {
    use super::STREMIO;
    use crate::channel::OWN;
    use crate::registry::{forget, read, remove, write};

    /// Beside its own values, what was there before.
    const BEFORE: [&str; 2] = ["PolarityReplacedCommand", "PolarityReplacedIcon"];

    /// The scheme of this app itself comes from the setup.
    pub fn claim(takes_stremio: bool) -> anyhow::Result<()> {
        let program = std::env::current_exe()?.display().to_string();
        let program = program.strip_prefix(r"\\?\").unwrap_or(&program);
        let key = format!(r"Software\Classes\{STREMIO}");
        Ok(if takes_stremio { take(&key, program) } else { give_back(&key, program) }?)
    }

    fn command(program: &str) -> String {
        format!(r#""{program}" "%1""#)
    }

    fn places(key: &str) -> [String; 2] {
        [format!(r"{key}\shell\open\command"), format!(r"{key}\DefaultIcon")]
    }

    pub(super) fn take(key: &str, program: &str) -> windows::core::Result<()> {
        let places = places(key);
        let before = places.each_ref().map(|place| read(place, None));
        let is_own = before[0].as_deref().is_some_and(|before| before.eq_ignore_ascii_case(&command(program)));
        if before[0].is_some() && !is_own && read(key, Some(BEFORE[0])).is_none() {
            for (name, before) in BEFORE.iter().zip(before) {
                before.map_or(Ok(()), |before| write(key, Some(name), &before))?;
            }
        }
        write(key, None, &format!("URL:{}", OWN.name))?;
        write(key, Some("URL Protocol"), "")?;
        write(&places[1], None, &format!("{program},0"))?;
        write(&places[0], None, &command(program))
    }

    pub(super) fn give_back(key: &str, program: &str) -> windows::core::Result<()> {
        let places = places(key);
        let before = BEFORE.map(|name| read(key, Some(name)));
        let now = read(&places[0], None);
        if !now.is_some_and(|now| now.eq_ignore_ascii_case(&command(program))) {
            // Somebody else has them since.
            return BEFORE.iter().try_for_each(|name| forget(key, name));
        }
        let [Some(command), icon] = before else { return remove(key) };
        BEFORE.iter().try_for_each(|name| forget(key, name))?;
        write(&places[0], None, &command)?;
        icon.map_or_else(|| remove(&places[1]), |icon| write(&places[1], None, &icon))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::STREMIO;
    use crate::channel::OWN;
    use anyhow::Context as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// One small file says which links come here. The setup of a system has one for those of this app, and an
    /// AppImage has no setup.
    pub fn claim(takes_stremio: bool) -> anyhow::Result<()> {
        let program = std::env::current_exe()?;
        let name = program.file_name().context("the program has no name")?.to_string_lossy();
        let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let schemes: Vec<_> =
            image.is_some().then_some(OWN.scheme).into_iter().chain(takes_stremio.then_some(STREMIO)).collect();
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|data| data.is_absolute());
        let data =
            data.or_else(|| Some(std::env::home_dir()?.join(".local/share"))).context("there is no home folder")?;
        let (folder, file) = (data.join("applications"), format!("{name}-handler.desktop"));
        let entry = entry(image.as_deref().unwrap_or(&program), &schemes);
        let path = folder.join(&file);
        if schemes.is_empty() {
            if path.exists() {
                std::fs::remove_file(&path)?;
                run(Command::new("update-desktop-database").arg(&folder));
            }
            return Ok(());
        }
        if std::fs::read_to_string(&path).is_ok_and(|known| known == entry) {
            return Ok(());
        }
        std::fs::create_dir_all(&folder)?;
        crate::keep::write(&path, entry.as_bytes())?;
        run(Command::new("update-desktop-database").arg(&folder));
        for scheme in schemes {
            run(Command::new("xdg-mime").args(["default", &file, &format!("x-scheme-handler/{scheme}")]));
        }
        Ok(())
    }

    pub(super) fn entry(program: &Path, schemes: &[&str]) -> String {
        let kinds: String = schemes.iter().map(|scheme| format!("x-scheme-handler/{scheme};")).collect();
        format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec=\"{}\" %u\nTerminal=false\nMimeType={kinds}\nNoDisplay=true\n",
            OWN.name,
            program.display()
        )
    }

    /// Not every desktop has these, and it finds the file anyway after a while.
    fn run(command: &mut Command) {
        if let Err(error) = command.status() {
            tracing::info!("the desktop was not told of a link: {error}");
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::STREMIO;
    use crate::channel::OWN;
    use std::ffi::{CStr, c_char, c_void};

    type Text = *const c_void;
    type List = *const c_void;
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(by: *const c_void, bytes: *const u8, count: isize, kind: u32, has_mark: u8) -> Text;
        fn CFStringGetCString(text: Text, to: *mut c_char, size: isize, kind: u32) -> u8;
        fn CFArrayGetCount(list: List) -> isize;
        fn CFArrayGetValueAtIndex(list: List, index: isize) -> *const c_void;
        fn CFRelease(one: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSCopyDefaultHandlerForURLScheme(scheme: Text) -> Text;
        fn LSCopyAllHandlersForURLScheme(scheme: Text) -> List;
        fn LSSetDefaultHandlerForURLScheme(scheme: Text, app: Text) -> i32;
    }

    /// One that is ours to let go.
    struct Own(*const c_void);

    impl Own {
        fn new(text: &str) -> Self {
            // SAFETY: The bytes are UTF-8 and as many as it is told.
            Self(unsafe { CFStringCreateWithBytes(std::ptr::null(), text.as_ptr(), text.len() as isize, UTF8, 0) })
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: It was made or copied for us, and nobody lets it go twice.
                unsafe { CFRelease(self.0) }
            }
        }
    }

    fn read(text: Text) -> Option<String> {
        if text.is_null() {
            return None;
        }
        let mut letters = [0 as c_char; 512];
        // SAFETY: It writes no more than fits, and a zero at the end if it could.
        unsafe {
            let could = CFStringGetCString(text, letters.as_mut_ptr(), letters.len() as isize, UTF8) != 0;
            could.then(|| CStr::from_ptr(letters.as_ptr()).to_string_lossy().into_owned())
        }
    }

    fn hand(scheme: &Own, app: &str) -> anyhow::Result<()> {
        let app = Own::new(app);
        // SAFETY: Both are texts of ours.
        match unsafe { LSSetDefaultHandlerForURLScheme(scheme.0, app.0) } {
            0 => Ok(()),
            status => anyhow::bail!("macOS refused with {status}"),
        }
    }

    /// The app says in its own list that it opens both. This is about who comes first.
    pub fn claim(takes_stremio: bool) -> anyhow::Result<()> {
        let scheme = Own::new(STREMIO);
        // SAFETY: What is copied is let go by `Own`.
        let now = read(Own(unsafe { LSCopyDefaultHandlerForURLScheme(scheme.0) }).0);
        let is_own = now.is_some_and(|now| now.eq_ignore_ascii_case(OWN.id));
        if takes_stremio == is_own {
            return Ok(());
        }
        if takes_stremio {
            return hand(&scheme, OWN.id);
        }
        // SAFETY: As above. What is in the list belongs to it.
        let all = Own(unsafe { LSCopyAllHandlersForURLScheme(scheme.0) });
        let count = if all.0.is_null() { 0 } else { unsafe { CFArrayGetCount(all.0) } };
        let other = (0..count)
            .filter_map(|index| read(unsafe { CFArrayGetValueAtIndex(all.0, index) }))
            .find(|app| !app.eq_ignore_ascii_case(OWN.id));
        // If nobody else wants them, they still come here.
        other.map_or(Ok(()), |other| hand(&scheme, &other))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn links_of_another_app_go_back_to_it() {
        use super::system::{give_back, take};
        use crate::registry::{read, remove, write};
        struct Key(String);
        impl Drop for Key {
            fn drop(&mut self) {
                remove(&self.0).ok();
            }
        }
        // Nobody has links that begin like this.
        let Key(key) = &Key(format!(r"Software\Classes\polarity-test-{}", std::process::id()));
        let (command, icon) = (format!(r"{key}\shell\open\command"), format!(r"{key}\DefaultIcon"));
        let own = r#""C:\new\polar.exe" "%1""#;
        take(key, r"C:\new\polar.exe").unwrap();
        assert_eq!(read(&command, None).as_deref(), Some(own));
        give_back(key, r"C:\new\polar.exe").unwrap();
        assert_eq!(read(key, None), None, "nobody had them");

        write(&command, None, r#""C:\other\app.exe" "%1""#).unwrap();
        write(&icon, None, r"C:\other\app.exe,1").unwrap();
        for _ in 0..2 {
            take(key, r"C:\new\polar.exe").unwrap();
        }
        assert_eq!(read(&command, None).as_deref(), Some(own));
        give_back(key, r"c:\NEW\polar.exe").unwrap();
        assert_eq!(read(&command, None).as_deref(), Some(r#""C:\other\app.exe" "%1""#));
        assert_eq!(read(&icon, None).as_deref(), Some(r"C:\other\app.exe,1"));
        assert_eq!(read(key, Some("PolarityReplacedCommand")), None);

        take(key, r"C:\new\polar.exe").unwrap();
        write(&command, None, "a third one").unwrap();
        give_back(key, r"C:\new\polar.exe").unwrap();
        assert_eq!(read(&command, None).as_deref(), Some("a third one"), "it came after this app");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_desktop_knows_which_links_come_here() {
        let entry = super::system::entry("/home/me/My Apps/Polarity.AppImage".as_ref(), &["polarity", "stremio"]);
        assert!(entry.contains("Exec=\"/home/me/My Apps/Polarity.AppImage\" %u\n"), "{entry}");
        assert!(entry.contains("MimeType=x-scheme-handler/polarity;x-scheme-handler/stremio;\n"), "{entry}");
    }
}
