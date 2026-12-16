// Prevents an extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The bundled FFmpeg's OpenSSL looks for Homebrew's CA file, and HLS segment requests drop
    // mpv's tls-ca-file, so point OpenSSL at the system bundle before any thread starts.
    #[cfg(target_os = "macos")]
    if let Some(ca) = polar_player::certs::macos_ca_file() {
        std::env::set_var("SSL_CERT_FILE", ca);
    }
    polar_lib::run()
}
