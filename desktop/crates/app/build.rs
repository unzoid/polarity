//! Puts the icon, the name and the version into the program file, where Windows looks for them.

#[allow(dead_code)]
#[path = "../backend/src/channel.rs"]
mod channel;

use channel::{OWN, VERSION};
use std::path::Path;

/// Windows wants four numbers. The last one is that of a build for those who try what comes next.
fn numbers(version: &str) -> String {
    let (version, build) = version.split_once('-').unwrap_or((version, ""));
    let build = build.rsplit('.').next().filter(|build| build.parse::<u16>().is_ok()).unwrap_or("0");
    format!("{},{build}", version.replace('.', ","))
}

fn main() {
    println!("cargo:rerun-if-changed=windows");
    println!("cargo:rerun-if-changed=../backend/src/channel.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo says where this is");
    let about = std::fs::read_to_string("windows/polarity.rc").expect("it is there");
    let filled = [
        ("{icon}", format!("{folder}/windows/polarity.ico").replace('\\', "/")),
        ("{name}", OWN.name.to_owned()),
        ("{program}", OWN.program.to_owned()),
        ("{version}", VERSION.to_owned()),
        ("{numbers}", numbers(VERSION)),
    ];
    let about = filled.iter().fold(about, |about, (place, words)| about.replace(place, words));
    let path = Path::new(&std::env::var_os("OUT_DIR").expect("cargo has a folder for it")).join("polarity.rc");
    std::fs::write(&path, about).expect("it can be written");
    embed_resource::compile(path, embed_resource::NONE).manifest_optional().expect("the icon has to go in");
}
