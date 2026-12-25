//! What the browser shows when a sign-in leads through it. Every page is one file that asks for nothing.

use crate::words::t;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::sync::OnceLock;

const FRAME: &str = include_str!("page/page.html");
const ICON: &[u8] = include_bytes!("page/icon.svg");
const PASSKEY: &str = include_str!("page/passkey.html");
const REGULAR: &[u8] = include_bytes!("page/inter-400.woff2");
const SEMIBOLD: &[u8] = include_bytes!("page/inter-600.woff2");

/// What the sign in the middle shows.
#[derive(Clone, Copy)]
enum State {
    Ready,
    Waiting,
    Done,
    Failed,
}

fn page(state: State, title: &str, text: &str, more: &str) -> String {
    static DRESSED: OnceLock<String> = OnceLock::new();
    let frame = DRESSED.get_or_init(|| {
        FRAME
            .replace("{{icon}}", &STANDARD.encode(ICON))
            .replace("{{regular}}", &STANDARD.encode(REGULAR))
            .replace("{{semibold}}", &STANDARD.encode(SEMIBOLD))
    });
    let state = match state {
        State::Ready => "ready",
        State::Waiting => "waiting",
        State::Done => "done",
        State::Failed => "failed",
    };
    frame.replace("{{state}}", state).replace("{{title}}", title).replace("{{text}}", text).replace("{{more}}", more)
}

/// Words as a script has them.
fn quoted(words: &str) -> String {
    serde_json::Value::from(words).to_string()
}

/// Asks for a passkey of this computer.
pub fn passkey(is_new: bool) -> String {
    let title = if is_new { t("Add a passkey") } else { t("Sign in with a passkey") };
    let more = PASSKEY
        .replace("{{go}}", t("Continue"))
        .replace("{{failed}}", &quoted(t("The browser could not use a passkey.")));
    page(State::Ready, title, t("Your fingerprint, your face and your PIN stay on your device."), &more)
}

pub fn done() -> String {
    page(State::Done, t("Done"), t("You can close this page and go back to Polarity."), "")
}

/// Says why nobody is signed in.
pub fn failed(why: &str) -> String {
    page(State::Failed, why, "", "")
}

/// Hands on what a service wrote where only the page itself can read it, and says so.
pub fn waiting() -> String {
    let more = format!(
        "<script>if (location.hash) {{ const body = location.hash.slice(1); history.replaceState(null, \"\", location.pathname); \
         fetch(location.pathname, {{ method: \"POST\", body }}).then(() => {{ document.querySelector(\"h1\").textContent = {}; \
         document.getElementById(\"text\").textContent = {}; document.body.dataset.state = \"done\" }}) }}</script>",
        quoted(t("Done")),
        quoted(t("You can close this page and go back to Polarity.")),
    );
    page(State::Waiting, t("One moment…"), "", &more)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pages_are_whole_and_ask_for_nothing() {
        for page in [super::passkey(true), super::passkey(false), super::done(), super::failed("No."), super::waiting()]
        {
            assert!(!page.contains("{{"), "something is not filled in");
            let links = page.matches("http").count();
            let own = page.matches("http://www.w3.org/2000/svg").count();
            assert_eq!(links, own, "a page leads out");
        }
    }

    /// Writes the pages for a look: `PAGES=<folder> cargo test written_pages -- --ignored`.
    #[test]
    #[ignore]
    fn written_pages() {
        let folder = std::path::PathBuf::from(std::env::var_os("PAGES").unwrap());
        let pages = [
            ("passkey", super::passkey(true)),
            ("done", super::done()),
            ("failed", super::failed("That did not work. Go back to Polarity.")),
            ("waiting", super::waiting()),
        ];
        for (name, page) in pages {
            std::fs::write(folder.join(name).with_extension("html"), page).unwrap();
        }
    }
}
