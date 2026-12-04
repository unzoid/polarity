//! Retained as a no-op IPC shim after native iOS moved to SwiftUI (`apple/`).
//! Desktop and Android estimate subject focus directly on the web side (`src/components/DetailArt.tsx`).

/// The subject's place across the picture, 0 (left) to 1 (right), from a base64 JPEG; `None` on
/// desktop and Android shells.
#[tauri::command]
pub async fn art_focus(picture: String) -> Option<f64> {
    let _ = picture;
    None
}
