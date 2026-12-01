//! Local HTTP loopback bridge for YouTube embeds on non-HTTP(S) webview origins (`tauri://localhost`).
//!
//! YouTube's embedded player requires a valid HTTP(S) `Referer` header and rejects requests whose
//! embedding document uses a custom scheme (`tauri://localhost` on macOS/Linux WKWebView) with
//! Error 153 ("Video player configuration error"). Serving a tiny strict-CSP wrapper page over
//! `http://127.0.0.1:<ephemeral-port>` gives WKWebView a standard HTTP origin so it sends a valid
//! `Referer`, while transparently relaying IFrame Player API `postMessage` frames for Watch Party sync.

use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::OnceCell;

static ORIGIN: OnceCell<String> = OnceCell::const_new();

/// Starts the loopback YouTube embed bridge on first call and returns its `http://127.0.0.1:<port>` origin.
pub async fn origin() -> Result<String, String> {
    ORIGIN
        .get_or_try_init(|| async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .map_err(|e| format!("youtube embed bridge bind failed: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("youtube embed bridge addr failed: {e}"))?
                .port();
            let base = format!("http://127.0.0.1:{port}");
            let base_clone = base.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else { continue };
                    let origin = base_clone.clone();
                    tokio::spawn(async move {
                        let _ = handle(stream, &origin).await;
                    });
                }
            });
            tracing::info!("YouTube embed loopback bridge listening on {base}");
            Ok::<String, String>(base)
        })
        .await
        .cloned()
}

async fn handle(mut stream: TcpStream, origin: &str) -> std::io::Result<()> {
    let mut buf = [0u8; 4096];
    let n = match tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return Ok(()),
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let first = req.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if method != "GET" {
        return write_response(&mut stream, "405 Method Not Allowed", "text/plain", "method not allowed").await;
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/yt" {
        return write_response(&mut stream, "404 Not Found", "text/plain", "not found").await;
    }

    let params = parse_query(query);
    let Some(video_id) = params.get("v").filter(|id| valid_video_id(id)) else {
        return write_response(&mut stream, "400 Bad Request", "text/plain", "invalid video id").await;
    };

    let html = build_html(video_id, &params, origin);
    write_response(&mut stream, "200 OK", "text/html; charset=utf-8", &html).await
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let headers = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: strict-origin-when-cross-origin\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-src https://www.youtube-nocookie.com https://www.youtube.com\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(headers.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

fn valid_video_id(id: &str) -> bool {
    (6..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_lang(lang: &str) -> bool {
    (2..=12).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(pct_decode(k), pct_decode(v));
        }
    }
    map
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn build_html(video_id: &str, params: &HashMap<String, String>, origin: &str) -> String {
    let mut q = vec![
        format!("autoplay={}", if params.get("autoplay").map(String::as_str) == Some("0") { "0" } else { "1" }),
        "rel=0".to_string(),
        "playsinline=1".to_string(),
        "iv_load_policy=3".to_string(),
        "modestbranding=1".to_string(),
    ];
    for flag in ["mute", "controls", "disablekb", "fs", "cc_load_policy"] {
        if let Some(val) = params.get(flag).filter(|v| *v == "0" || *v == "1") {
            q.push(format!("{flag}={val}"));
        }
    }
    if let Some(lang) = params.get("cc_lang_pref").filter(|l| valid_lang(l)) {
        q.push(format!("cc_lang_pref={lang}"));
    }
    let want_api = params.get("enablejsapi").map(String::as_str) == Some("1");
    if want_api {
        q.push("enablejsapi=1".to_string());
        q.push(format!("origin={origin}"));
    }
    let src = format!("https://www.youtube-nocookie.com/embed/{video_id}?{}", q.join("&"));
    let sandbox = if want_api {
        "allow-scripts allow-same-origin allow-presentation"
    } else {
        "allow-scripts allow-same-origin allow-presentation allow-popups allow-popups-to-escape-sandbox"
    };

    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"referrer\" content=\"strict-origin-when-cross-origin\">\
         <style>html,body,iframe{{margin:0;padding:0;width:100%;height:100%;border:0;background:#000;overflow:hidden;display:block}}</style>\
         </head><body>\
         <iframe id=\"yt\" src=\"{src}\" allow=\"autoplay; encrypted-media; picture-in-picture; fullscreen\" allowfullscreen referrerpolicy=\"strict-origin-when-cross-origin\" sandbox=\"{sandbox}\"></iframe>\
         <script>\
         (function(){{\
           var f=document.getElementById('yt');\
           var yt=['https://www.youtube-nocookie.com','https://www.youtube.com'];\
           window.addEventListener('message',function(e){{\
             if(e.source===f.contentWindow&&yt.indexOf(e.origin)!==-1){{window.parent.postMessage(e.data,'*');}}\
             else if(e.source===window.parent&&f.contentWindow){{f.contentWindow.postMessage(e.data,'https://www.youtube-nocookie.com');}}\
           }});\
         }})();\
         </script></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_bridge_serves_valid_referer_and_rejects_bad_ids() {
        let base = origin().await.expect("bridge starts");
        assert!(base.starts_with("http://127.0.0.1:"));
        let addr = base.strip_prefix("http://").unwrap();

        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /yt?v=TestVid0001&enablejsapi=1&autoplay=0 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200 OK"));
        assert!(out.contains("Referrer-Policy: strict-origin-when-cross-origin"));
        assert!(out.contains("https://www.youtube-nocookie.com/embed/TestVid0001?"));
        assert!(out.contains(&format!("origin={base}")));

        let mut bad = TcpStream::connect(addr).await.unwrap();
        bad.write_all(b"GET /yt?v=bad<script> HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut out_bad = String::new();
        bad.read_to_string(&mut out_bad).await.unwrap();
        assert!(out_bad.starts_with("HTTP/1.1 400 Bad Request"));
    }
}
