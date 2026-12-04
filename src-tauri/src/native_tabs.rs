//! iOS's own tab bar for the app's sections (ios/tabs.m, a UITabBarController around the web
//! view; src/lib/platform/nativeTabs.ts on the web side). The web app says which tabs there are,
//! which one is current and whether the bar shows; a tab the user picks comes back as a
//! `native://tab` event carrying its id. Elsewhere the web app draws its own tabs and this does
//! nothing.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Debug, Deserialize, Serialize)]
pub struct Tab {
    pub id: String,
    pub title: String,
    /// An SF Symbol name.
    pub icon: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Tabs {
    pub tabs: Vec<Tab>,
    pub selected: Option<String>,
    pub hidden: bool,
    /// Faded out under a title sheet, its room kept, so the web view isn't resized (ios/tabs.m).
    #[serde(default)]
    pub covered: bool,
    /// "light" or "dark": the bar follows the app's colour scheme, not the system's.
    #[serde(default)]
    pub scheme: Option<String>,
}

/// Show `tabs` (no-op on desktop and Android; native iOS lives in `apple/`).
#[tauri::command]
pub fn native_tabs(app: AppHandle, tabs: Tabs) {
    let _ = (app, tabs);
}
