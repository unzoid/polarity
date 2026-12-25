//! Newer versions of the app. Only a build that was told where they are asks for them.

use crate::backend::Backend;
use crate::channel::VERSION;
use anyhow::Context as _;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The link to what is written about the newest version, and the key its file has to be signed with.
const SOURCE: Option<&str> = option_env!("POLARITY_UPDATES");
const KEY: Option<&str> = option_env!("POLARITY_UPDATES_KEY");
/// What the file for this computer is written under there, and how its name ends.
const PLATFORM: &str = match (cfg!(windows), cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) {
    (true, ..) => "windows-x86_64",
    (_, true, true) => "darwin-aarch64",
    (_, true, false) => "darwin-x86_64",
    (_, _, true) => "linux-aarch64",
    _ => "linux-x86_64",
};
const ENDING: &str = if cfg!(windows) {
    "exe"
} else if cfg!(target_os = "macos") {
    "app.tar.gz"
} else {
    "AppImage"
};
/// No such file is larger than this.
const LARGEST: usize = 512 << 20;

/// The same as for the app before this one, which reads it too.
#[derive(Deserialize)]
struct Newest {
    version: Version,
    /// What is new in it, line by line.
    #[serde(default)]
    notes: String,
    platforms: HashMap<String, File>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct File {
    url: String,
    signature: String,
}

/// A newer version that nobody fetched yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub notes: Vec<String>,
    /// `None` where this app can't put it in its own place.
    file: Option<File>,
}

impl Release {
    fn place(&self, folder: &Path) -> PathBuf {
        folder.join(format!("polarity-{}.{ENDING}", self.version))
    }

    /// Whether the user has to fetch it, such as from where the system keeps its programs.
    pub fn is_by_hand(&self) -> bool {
        self.file.is_none()
    }
}

/// How much of a file is here, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fetched {
    pub got: u64,
    pub whole: Option<u64>,
}

impl Fetched {
    pub fn part(self) -> f64 {
        self.whole.filter(|whole| *whole > 0).map_or(0.0, |whole| (self.got as f64 / whole as f64).min(1.0))
    }
}

/// No list of news is longer than this.
const MOST_NOTES: usize = 6;

/// The lines of what somebody wrote, without the signs of Markdown.
fn notes(written: &str) -> Vec<String> {
    let plain = |line: &str| line.trim().trim_start_matches(['-', '*', '•', ' ']).replace("**", "");
    let lines = written.lines().filter(|line| !line.trim_start().starts_with('#')).map(plain);
    lines.filter(|line| !line.is_empty()).take(MOST_NOTES).collect()
}

/// A new version that is here and is ours.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: Version,
    file: PathBuf,
}

/// What this app does once the new version is in its place, or on its way there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Somebody waits for that, and opens the new one.
    Quit,
    /// It opens the new one itself.
    Restart,
}

impl Update {
    /// Puts it in the place of this app. That takes a moment.
    pub fn install(&self) -> anyhow::Result<Then> {
        place::put(&self.file)
    }
}

/// How each system has its apps, and how one takes the place of another.
#[cfg(windows)]
mod place {
    use super::Then;
    use std::path::Path;
    use std::time::Duration;

    const UNINSTALL: &str = "uninstall.exe";

    pub fn is_ours() -> bool {
        std::env::current_exe().is_ok_and(|app| app.with_file_name(UNINSTALL).is_file())
    }

    /// The setup unpacks the new app beside this one, waits for this one to close, and opens the new one.
    pub fn put(setup: &Path) -> anyhow::Result<Then> {
        put_beside(setup, &std::env::current_exe()?)
    }

    /// This app stays open while the setup unpacks, which takes most of the time and can fail.
    pub(super) fn put_beside(setup: &Path, app: &Path) -> anyhow::Result<Then> {
        // `polarity.nsi` writes it after everything else.
        let last = app.with_file_name(".new").join(UNINSTALL);
        if last.exists() {
            std::fs::remove_file(&last)?;
        }
        let mut setup = std::process::Command::new(setup).args(["/S", "/UPDATE", "/R"]).spawn()?;
        while !last.exists() {
            if let Some(end) = setup.try_wait()? {
                anyhow::bail!("the setup ended with {end}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(Then::Quit)
    }
}

/// The unpacked app and the backup are on the same volume as the installed app.
#[cfg(any(target_os = "macos", test))]
fn replace_bundle(own: &Path, new: &Path, before: &Path) -> anyhow::Result<()> {
    std::fs::rename(own, before)?;
    if let Err(error) = std::fs::rename(new, own) {
        std::fs::rename(before, own).context("could not restore the app, kept the backup in the update folder")?;
        return Err(error.into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod place {
    use super::Then;
    use anyhow::Context as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn bundle() -> Option<PathBuf> {
        let app = std::env::current_exe().ok()?;
        let bundle = app.ancestors().nth(3).filter(|bundle| bundle.extension().is_some_and(|kind| kind == "app"))?;
        // macOS runs an app from a copy that can't be changed until somebody moved it out of where it was fetched.
        let is_copy =
            bundle.starts_with("/Volumes") || bundle.components().any(|part| part.as_os_str() == "AppTranslocation");
        (!is_copy).then(|| bundle.to_owned())
    }

    pub fn is_ours() -> bool {
        bundle().is_some()
    }

    pub fn put(packed: &Path) -> anyhow::Result<Then> {
        let own = bundle().context("this app is in no place of its own")?;
        // Beside it, as nothing can be moved in one step between two disks.
        let folder = own.with_file_name(format!(".polarity-{}", std::process::id()));
        std::fs::create_dir(&folder)?;
        let before = folder.join("before");
        let moved = change(packed, &own, &folder, &before);
        // A failed rollback can leave the only working copy in this folder.
        if moved.is_ok() || matches!(before.try_exists(), Ok(false)) {
            std::fs::remove_dir_all(&folder).ok();
        }
        moved.map(|()| Then::Restart)
    }

    fn change(packed: &Path, own: &Path, folder: &Path, before: &Path) -> anyhow::Result<()> {
        let unpacked = Command::new("/usr/bin/tar").arg("-xzf").arg(packed).arg("-C").arg(folder).status()?;
        anyhow::ensure!(unpacked.success(), "the new app can't be unpacked");
        let mut inside = std::fs::read_dir(folder)?.flatten().map(|entry| entry.path());
        let new =
            inside.find(|path| path.extension().is_some_and(|kind| kind == "app")).context("there is no app in it")?;
        super::replace_bundle(own, &new, before)
    }
}

#[cfg(target_os = "linux")]
mod place {
    use super::Then;
    use anyhow::Context as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    /// Only an AppImage is a file of its own. All else belongs to the system.
    fn image() -> Option<PathBuf> {
        std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|image| image.is_file())
    }

    pub fn is_ours() -> bool {
        image().is_some()
    }

    pub fn put(new: &Path) -> anyhow::Result<Then> {
        let own = image().context("this app is no AppImage")?;
        let beside = own.with_extension(format!("{}.part", std::process::id()));
        let moved = std::fs::copy(new, &beside)
            .and_then(|_| std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o755)))
            .and_then(|()| std::fs::rename(&beside, &own));
        moved.inspect_err(|_| drop(std::fs::remove_file(&beside)))?;
        Ok(Then::Restart)
    }
}

/// In builds for work on the app, a release that is only there to be looked at.
fn example() -> Option<Release> {
    let told = crate::scores::stand_in("POLARITY_UPDATE")?;
    let Newest { version, notes: written, .. } = serde_json::from_value(told).ok()?;
    Some(Release { version, notes: notes(&written), file: Some(File::default()) })
}

/// Comes as slowly as over a line, but from nowhere.
async fn fetch_example(release: &Release, heard: impl Fn(Fetched)) -> Update {
    let whole = 96_400_000;
    for step in 0..=60 {
        heard(Fetched { got: whole * step / 60, whole: Some(whole) });
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Update { version: release.version.clone(), file: PathBuf::new() }
}

/// Whether this app knows where newer ones are.
pub fn are_there() -> bool {
    SOURCE.is_some() && KEY.is_some() || example().is_some()
}

/// Keys and signatures are often packed once more, to be a single line.
fn unpacked(text: &str) -> String {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim()).ok();
    let inner =
        bytes.and_then(|bytes| String::from_utf8(bytes).ok()).filter(|inner| inner.contains("untrusted comment"));
    inner.unwrap_or_else(|| text.to_owned())
}

fn decode_key_and_sig(key: &str, signature: &str) -> anyhow::Result<(PublicKey, Signature)> {
    let key = unpacked(key);
    let key = PublicKey::decode(&key).or_else(|_| PublicKey::from_base64(key.trim())).context("the key of this app")?;
    let signature = Signature::decode(&unpacked(signature)).context("the signature of the file")?;
    Ok((key, signature))
}

fn verify_file(path: &Path, key: &PublicKey, signature: &Signature) -> anyhow::Result<()> {
    match key.verify_stream(signature) {
        Ok(mut verifier) => {
            use std::io::Read as _;
            let mut file = std::fs::File::open(path)?;
            let mut buf = [0u8; 64 << 10];
            loop {
                let count = file.read(&mut buf)?;
                if count == 0 {
                    break;
                }
                verifier.update(&buf[..count]);
            }
            verifier.finalize().context("the file is not ours")
        }
        Err(minisign_verify::Error::UnsupportedLegacyMode) => {
            let bytes = std::fs::read(path)?;
            key.verify(&bytes, signature, false).context("the file is not ours")
        }
        Err(error) => Err(error).context("the file is not ours"),
    }
}

fn part_path(file: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    file.with_extension(format!("{:x}.part", std::process::id() as u64 ^ (NEXT.fetch_add(1, Ordering::Relaxed) << 32)))
}

/// Whether there is something newer than `own`, and which.
async fn newest(
    http: &reqwest::Client,
    folder: &Path,
    source: &str,
    own: &Version,
    can_change: bool,
) -> anyhow::Result<Option<Release>> {
    let mut newest: Newest = http.get(source).send().await?.error_for_status()?.json().await?;
    if newest.version <= *own {
        // Whatever led to this version is done.
        let folder = folder.to_owned();
        tokio::task::spawn_blocking(move || {
            if folder.exists() {
                std::fs::remove_dir_all(folder).ok();
            }
        })
        .await
        .ok();
        return Ok(None);
    }
    let file = newest.platforms.remove(PLATFORM).filter(|_| can_change);
    Ok(Some(Release { version: newest.version, notes: notes(&newest.notes), file }))
}

/// The file of a release that came during an earlier start, if nobody changed it.
async fn kept(folder: &Path, release: &Release, key: &str) -> Option<Update> {
    let (public_key, signature) = decode_key_and_sig(key, &release.file.as_ref()?.signature).ok()?;
    let file = release.place(folder);
    let path = file.clone();
    let is_ours =
        tokio::task::spawn_blocking(move || path.is_file() && verify_file(&path, &public_key, &signature).is_ok());
    is_ours.await.unwrap_or(false).then(|| Update { version: release.version.clone(), file })
}

async fn fetch(
    http: &reqwest::Client,
    folder: &Path,
    release: &Release,
    key: &str,
    heard: impl Fn(Fetched),
) -> anyhow::Result<Update> {
    if let Some(update) = kept(folder, release, key).await {
        return Ok(update);
    }
    let File { url, signature } = release.file.as_ref().context("there is no file for this computer")?;
    let (public_key, signature) = decode_key_and_sig(key, signature)?;
    let update = Update { file: release.place(folder), version: release.version.clone() };
    let dir = folder.to_owned();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(dir)).await??;
    let part = part_path(&update.file);
    let download = async {
        use tokio::io::AsyncWriteExt as _;
        let mut answer = http.get(url).timeout(Duration::from_secs(3600)).send().await?.error_for_status()?;
        let mut out = tokio::io::BufWriter::with_capacity(64 << 10, tokio::fs::File::create(&part).await?);
        let verified_stream = {
            let mut stream_verifier = public_key.verify_stream(&signature).ok();
            let mut total = 0_usize;
            let whole = answer.content_length();
            heard(Fetched { got: 0, whole });
            while let Some(part_bytes) = answer.chunk().await? {
                total = total.checked_add(part_bytes.len()).context("the file is too large")?;
                anyhow::ensure!(total <= LARGEST, "the file is too large");
                if let Some(verifier) = &mut stream_verifier {
                    verifier.update(&part_bytes);
                }
                out.write_all(&part_bytes).await?;
                heard(Fetched { got: total as u64, whole });
            }
            out.flush().await?;
            drop(out);
            match stream_verifier {
                Some(mut verifier) => {
                    verifier.finalize().context("the file is not ours")?;
                    true
                }
                None => false,
            }
        };
        if !verified_stream {
            let (check_part, key, sig) = (part.clone(), public_key, signature);
            tokio::task::spawn_blocking(move || verify_file(&check_part, &key, &sig)).await??;
        }
        let (from, to) = (part.clone(), update.file.clone());
        tokio::task::spawn_blocking(move || std::fs::rename(from, to)).await??;
        anyhow::Ok(())
    }
    .await;
    if let Err(error) = download {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(error);
    }
    Ok(update)
}

impl Backend {
    fn updates(&self) -> PathBuf {
        self.folders.cache.join("updates")
    }

    /// The newest version if there is one after this, and its file if that is here already.
    pub async fn newer(&self) -> anyhow::Result<Option<(Release, Option<Update>)>> {
        if let Some(release) = example() {
            return Ok(Some((release, None)));
        }
        let (Some(source), Some(key)) = (SOURCE, KEY) else { return Ok(None) };
        let own = VERSION.parse().expect("the version of this app is one");
        let folder = self.updates();
        let Some(release) = newest(&self.http, &folder, source, &own, place::is_ours()).await? else {
            return Ok(None);
        };
        let update = kept(&folder, &release, key).await;
        Ok(Some((release, update)))
    }

    /// Fetches a new version, and says how much of it is here.
    pub async fn fetch_update(&self, release: &Release, heard: impl Fn(Fetched)) -> anyhow::Result<Update> {
        if example().as_ref() == Some(release) {
            return Ok(fetch_example(release, heard).await);
        }
        fetch(&self.http, &self.updates(), release, KEY.context("nothing is known of updates")?, heard).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    /// A key made for this test, and what it signed: the words `a setup`.
    const OWN_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkKUldRQkFnTUVCUVlIQ0FBL2RLbVpDZUQvdzFmNmNDZXJMTWt5OHlzV3NZaFQzQlhiWEtVQ0s0a0MK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQpSVVFCQWdNRUJRWUhDRHlvYm5ma1ZHUG1SQmZPK28wRnhIRTljMExETU4weW1DRGZ5c0VKVi96dHFxMWpLdWpOSjVsd0lDV25BNTkrTDUxTWZyU0RWUll0Q1dmcTR0dFUzQVU9CnRydXN0ZWQgY29tbWVudDogdGltZXN0YW1wOjEKT0xTcEw2cDlmSkZoQmFhcXE1cnk1NWxQcGdYT2lXTmh3dVM3TGRVRkJaSW9DTHg1K1pQVjlVWU5PMzYwOUFDbVlSZnYvN1VOMDlmVTNVSXZScmwyQ2c9PQo=";

    /// Answers with `about` and `setup`, and returns where.
    async fn server(version: &str, setup: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let about = serde_json::json!({
            "version": version,
            "notes": "## New\n- **Faster** lists\n\n* Fewer mistakes\n",
            "platforms": { PLATFORM: { "url": format!("{root}/setup"), "signature": SIGNATURE } },
        });
        tokio::spawn(async move {
            while let Ok((mut connection, _)) = listener.accept().await {
                let mut asked = [0; 1024];
                let length = connection.read(&mut asked).await.unwrap();
                let body =
                    if asked[..length].starts_with(b"GET /setup") { setup.to_owned() } else { about.to_string() };
                let answer =
                    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                connection.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        root
    }

    #[test]
    fn a_failed_bundle_replacement_restores_the_installed_app() {
        let root = std::env::temp_dir().join(format!("polarity-bundle-{}", std::process::id()));
        let (own, new, before) = (root.join("Polarity.app"), root.join("new.app"), root.join("before"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("version"), "old").unwrap();
        assert!(replace_bundle(&own, &new, &before).is_err());
        assert_eq!(std::fs::read_to_string(own.join("version")).unwrap(), "old");
        assert!(!before.exists());
        std::fs::create_dir(&new).unwrap();
        std::fs::write(new.join("version"), "new").unwrap();
        replace_bundle(&own, &new, &before).unwrap();
        assert_eq!(std::fs::read_to_string(own.join("version")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(before.join("version")).unwrap(), "old");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn this_app_stays_until_the_new_one_is_unpacked() {
        let folder = std::env::temp_dir().join(format!("polarity-place-{}", std::process::id()));
        let new = folder.join(".new");
        std::fs::create_dir_all(&new).unwrap();
        let setup = |lines: &str| {
            let setup = folder.join("setup.cmd");
            std::fs::write(&setup, format!("@echo off\r\n{lines}\r\n")).unwrap();
            place::put_beside(&setup, &folder.join("polar.exe"))
        };
        // Of a setup that was stopped at the end of its work.
        std::fs::write(new.join("uninstall.exe"), "").unwrap();
        assert!(setup("exit /b 2").unwrap_err().to_string().contains('2'));
        let done = setup(r#"if "%1 %2 %3"=="/S /UPDATE /R" type nul > "%~dp0.new\uninstall.exe""#);
        assert_eq!(done.unwrap(), Then::Quit);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[tokio::test]
    async fn only_newer_setups_that_are_ours_are_kept() {
        let folder = std::env::temp_dir().join(format!("polarity-updates-{}", std::process::id()));
        let http = crate::http::builder().build().unwrap();
        let own: Version = "0.9.0".parse().unwrap();
        let look = async |source: String| newest(&http, &folder, &source, &own, true).await;
        let ask = async |source: String| {
            let release = look(source).await?.context("nothing is newer")?;
            fetch(&http, &folder, &release, OWN_KEY, |_| ()).await
        };

        let release = look(server("0.10.0", "a setup").await).await.unwrap().unwrap();
        assert_eq!(release.notes, ["Faster lists", "Fewer mistakes"]);
        assert!(!folder.exists(), "nothing is fetched before somebody wants it");
        assert_eq!(kept(&folder, &release, OWN_KEY).await, None);
        let heard = std::cell::RefCell::new(Vec::new());
        let update = fetch(&http, &folder, &release, OWN_KEY, |now| heard.borrow_mut().push(now)).await.unwrap();
        assert_eq!(heard.borrow().first().map(|now| (now.got, now.whole)), Some((0, Some(7))));
        assert_eq!(heard.borrow().last().map(|now| now.part()), Some(1.0));
        assert_eq!(kept(&folder, &release, OWN_KEY).await, Some(update.clone()));
        assert_eq!(
            (update.version.to_string().as_str(), std::fs::read(&update.file).unwrap().as_slice()),
            ("0.10.0", &b"a setup"[..])
        );
        // It is not fetched again, unless somebody changed it.
        assert_eq!(ask(server("0.10.0", "another").await).await.unwrap(), update);
        std::fs::write(&update.file, "changed").unwrap();
        assert!(ask(server("0.10.0", "another").await).await.is_err());
        let other = look(server("0.11.0", "a setup!").await).await.unwrap().unwrap();
        assert!(fetch(&http, &folder, &other, OWN_KEY, |_| ()).await.is_err());
        assert!(!other.place(&folder).exists() && !other.is_by_hand());
        // Where the system keeps its programs it is only told.
        let told = newest(&http, &folder, &server("0.11.0", "a setup").await, &own, false).await.unwrap().unwrap();
        assert!(told.is_by_hand() && fetch(&http, &folder, &told, OWN_KEY, |_| ()).await.is_err());

        assert_eq!(look(server("0.9.0", "a setup").await).await.unwrap(), None);
        assert!(!folder.exists(), "what is old goes away");
    }
}
