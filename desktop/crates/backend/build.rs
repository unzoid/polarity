//! Tells the app where its accounts are. Whoever builds it has that in the environment or in the file `.env` of the
//! repository. Without it the app has no accounts, and neither has the dev channel, see `dev_database.rs`.

use std::path::Path;

const FILE: &str = "../../../.env";
/// What they are called there, and here.
const NAMES: [(&str, &str); 2] =
    [("VITE_SUPABASE_URL", "POLARITY_ACCOUNTS"), ("VITE_SUPABASE_PUBLISHABLE_KEY", "POLARITY_ACCOUNTS_KEY")];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=POLARITY_CHANNEL");
    if std::env::var("POLARITY_CHANNEL").is_ok_and(|channel| channel == "dev") {
        return;
    }
    // One that is not there would count as changed each time.
    if Path::new(FILE).exists() {
        println!("cargo:rerun-if-changed={FILE}");
    }
    let file = std::fs::read_to_string(FILE).unwrap_or_default();
    for (name, own) in NAMES {
        println!("cargo:rerun-if-env-changed={name}");
        let line = file.lines().filter_map(|line| line.split_once('=')).find(|(known, _)| known.trim() == name);
        let kept = line.map(|(_, value)| value.trim().trim_matches(['"', '\'']).to_owned());
        let value = std::env::var(name).ok().filter(|value| !value.is_empty()).or(kept);
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            println!("cargo:rustc-env={own}={value}");
        } else if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
            // Cargo doesn't notice a file that comes later. A change to this one makes it look again.
            println!("cargo:warning=nobody can sign in with this build, because {name} is not known");
        }
    }
}
