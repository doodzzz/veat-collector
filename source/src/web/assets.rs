//! The web UI, compiled into the binary (works offline, nothing to deploy separately).

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::sync::OnceLock;

struct Asset {
    bytes: &'static [u8],
    gz: Option<Vec<u8>>,
    etag: String,
    mime: &'static str,
}

macro_rules! asset {
    ($p:literal) => {
        ($p, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/web/", $p)) as &'static [u8])
    };
}

const FILES: &[(&str, &[u8])] = &[
    asset!("index.html"),
    asset!("app.js"),
    asset!("app.css"),
    asset!("icons.js"),
    asset!("favicon.svg"),
    asset!("AA2.png"),
    asset!("vendor/clr-ui.min.css"),
    asset!("vendor/LICENSES.txt"),
    asset!("vendor/fonts/ClarityCity-Regular.woff2"),
    asset!("vendor/fonts/ClarityCity-Medium.woff2"),
    asset!("vendor/fonts/ClarityCity-SemiBold.woff2"),
    asset!("vendor/fonts/ClarityCity-Bold.woff2"),
];

fn mime(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn table() -> &'static HashMap<&'static str, Asset> {
    static T: OnceLock<HashMap<&'static str, Asset>> = OnceLock::new();
    T.get_or_init(|| {
        FILES
            .iter()
            .map(|(p, b)| {
                let m = mime(p);
                let gz = if m.starts_with("text/") || m == "image/svg+xml" {
                    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
                    let _ = e.write_all(b);
                    e.finish().ok()
                } else {
                    None
                };
                let d = Sha256::digest(b);
                let etag = format!("\"{}-{}\"", env!("CARGO_PKG_VERSION"), d[..8].iter().map(|x| format!("{x:02x}")).collect::<String>());
                (*p, Asset { bytes: b, gz, etag, mime: m })
            })
            .collect()
    })
}

pub fn serve(path: &str, req: &HeaderMap) -> Response {
    let Some(a) = table().get(path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if req.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(a.etag.as_str()) {
        return Response::builder().status(StatusCode::NOT_MODIFIED).header(header::ETAG, &a.etag).body(Body::empty()).unwrap();
    }
    let gzip_ok = req.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).map(|v| v.contains("gzip")).unwrap_or(false);
    let mut r = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, a.mime)
        .header(header::ETAG, &a.etag)
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::VARY, "Accept-Encoding");
    let body = match (&a.gz, gzip_ok) {
        (Some(g), true) => {
            r = r.header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            Body::from(g.clone())
        }
        _ => Body::from(a.bytes),
    };
    r.body(body).unwrap()
}
