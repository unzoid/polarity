//! Windows keeps the notices about episodes itself and shows them at their time, also while the app is closed.
//! Each time the calendar is read they are all taken back and written again.

use super::Notice;
use crate::channel::OWN;
use crate::link::Link;
use crate::registry::{remove, write};
use chrono::{DateTime, Utc};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::DateTime as Moment;
use windows::UI::Notifications::{
    ScheduledToastNotification, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::HSTRING;

/// What Windows knows this app by.
const APP: &str = OWN.id;

static INTRODUCED: AtomicBool = AtomicBool::new(false);
static EXE: OnceLock<std::path::PathBuf> = OnceLock::new();

fn escaped(text: &str) -> String {
    let clean = text.chars().filter(|letter| !letter.is_control()).take(200);
    clean.fold(String::with_capacity(text.len().min(200)), |mut all, letter| {
        match letter {
            '&' => all.push_str("&amp;"),
            '<' => all.push_str("&lt;"),
            '>' => all.push_str("&gt;"),
            '"' => all.push_str("&quot;"),
            _ => all.push(letter),
        }
        all
    })
}

fn document(title: &str, words: &str, link: &Link) -> windows::core::Result<XmlDocument> {
    let [title, words, link] = [title, words, &link.to_string()].map(escaped);
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        r#"<toast activationType="protocol" launch="{link}"><visual><binding template="ToastGeneric"><text>{title}</text><text>{words}</text></binding></visual></toast>"#
    )))?;
    Ok(document)
}

/// The same moment as Windows counts, in tenths of a microsecond since 1601.
fn moment(at: DateTime<Utc>) -> Moment {
    Moment { UniversalTime: (at.timestamp_millis() + 11_644_473_600_000) * 10_000 }
}

fn notifier(app: &str) -> windows::core::Result<ToastNotifier> {
    // It is fine if this was done before. It fails where another way was chosen, and that works as well.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app))
}

/// Puts `notices` in the place of those Windows had from `app`.
fn schedule(app: &str, notices: &[Notice]) -> windows::core::Result<()> {
    let notifier = notifier(app)?;
    for old in notifier.GetScheduledToastNotifications()? {
        notifier.RemoveFromSchedule(&old)?;
    }
    for notice in notices {
        let document = document(&notice.title, &notice.words, &notice.link)?;
        notifier.AddToSchedule(&ScheduledToastNotification::CreateScheduledToastNotification(
            &document,
            moment(notice.at),
        )?)?;
    }
    Ok(())
}

fn known_as(app: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{app}")
}

fn opens(scheme: &str) -> String {
    format!(r"Software\Classes\{scheme}")
}

/// Tells Windows the name of this app, and what a click on a notice opens.
fn introduce(program: &Path) -> windows::core::Result<()> {
    write(&known_as(APP), Some("DisplayName"), OWN.name)?;
    let own = opens(Link::SCHEME);
    write(&own, None, &format!("URL:{}", OWN.name))?;
    write(&own, Some("URL Protocol"), "")?;
    write(&format!(r"{own}\shell\open\command"), None, &format!(r#""{}" "%1""#, program.display()))
}

fn introduce_once() -> anyhow::Result<()> {
    if INTRODUCED.load(Ordering::Acquire) {
        return Ok(());
    }
    let program = match EXE.get() {
        Some(program) => program.as_path(),
        None => {
            let program = std::env::current_exe()?;
            EXE.get_or_init(|| program).as_path()
        }
    };
    introduce(program)?;
    INTRODUCED.store(true, Ordering::Release);
    Ok(())
}

/// Puts all that is to come in the place of what was. Nothing at all takes the app out of it.
pub fn plan(all: &[Notice]) -> anyhow::Result<()> {
    if !all.is_empty() {
        introduce_once()?;
    }
    Ok(schedule(APP, all)?)
}

pub fn show(title: &str, words: &str, link: &Link) -> anyhow::Result<()> {
    introduce_once()?;
    Ok(notifier(APP)?.Show(&ToastNotification::CreateToastNotification(&document(title, words, link)?)?)?)
}

/// Takes back all that Windows was told.
pub fn forget() -> anyhow::Result<()> {
    schedule(APP, &[])?;
    INTRODUCED.store(false, Ordering::Release);
    remove(&known_as(APP))?;
    Ok(remove(&opens(Link::SCHEME))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::title::Kind;

    #[test]
    fn a_moment_is_the_same_for_windows() {
        assert_eq!(moment(DateTime::UNIX_EPOCH).UniversalTime, 116_444_736_000_000_000);
    }

    /// Nothing is shown. The notices are for a year from now, under a name nobody has.
    #[test]
    #[ignore = "asks Windows"]
    fn windows_keeps_notices_and_gives_them_back() {
        let app = format!("Polarity.Test.{}", std::process::id());
        write(&known_as(&app), Some("DisplayName"), "Test").unwrap();
        let later = Utc::now() + chrono::Days::new(365);
        let one = |title: &str| Notice {
            at: later,
            title: title.into(),
            words: "a < b & \"c\"".into(),
            link: Link::Title(Kind::Series, "tt1".into()),
        };
        let count = || notifier(&app).unwrap().GetScheduledToastNotifications().unwrap().Size().unwrap();
        schedule(&app, &[one("First"), one("Second")]).unwrap();
        let both = count();
        schedule(&app, &[one("Third")]).unwrap();
        let after = count();
        let kept = notifier(&app).unwrap().GetScheduledToastNotifications().unwrap().GetAt(0).unwrap();
        let (text, at) =
            (kept.Content().unwrap().GetXml().unwrap().to_string(), kept.DeliveryTime().unwrap().UniversalTime);
        schedule(&app, &[]).unwrap();
        let none = count();
        remove(&known_as(&app)).unwrap();
        assert_eq!((both, after, none), (2, 1, 0));
        assert!(text.contains("a &lt; b &amp; ") && text.contains("Third"), "{text}");
        assert!((at - moment(later).UniversalTime).abs() < 10_000_000);
    }
}
