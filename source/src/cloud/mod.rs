//! Upload destinations: Box (a server app using client credentials) and Google Drive (a service
//! account writing into a Shared Drive). Each collected vCenter goes up as one ZIP, in a folder
//! named after the collection date under the destination folder.
//!
//! Destinations live in one private JSON file (0600, owned by the service account), managed on
//! the web page; the command line refers to them by name.

pub mod boxcom;
pub mod gdrive;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_FILE: &str = "/var/lib/veat-collector/destinations.json";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TestResult {
    pub at: i64,
    pub ok: bool,
    pub message: String,
}

/// One upload destination, secrets included (never sent to the browser).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Destination {
    pub id: String,
    pub name: String,
    /// "box" or "gdrive"
    pub kind: String,
    /// Box folder id, or Google Drive folder / Shared Drive id.
    pub folder: String,
    /// Optional HTTP(S) proxy for this destination, e.g. http://proxy.corp:3128
    #[serde(default)]
    pub proxy: String,
    /// Extra trusted CA bundles (names in the data folder's ca/ directory), for TLS-inspecting proxies.
    #[serde(default)]
    pub ca: Vec<String>,
    #[serde(default)]
    pub box_client_id: String,
    #[serde(default)]
    pub box_client_secret: String,
    /// "enterprise" (the app's service account) or "user" (a managed user).
    #[serde(default)]
    pub box_subject_type: String,
    #[serde(default)]
    pub box_subject_id: String,
    /// The Google service account key (the JSON file Google Cloud gives you).
    #[serde(default)]
    pub google_key: Option<Value>,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub last_test: Option<TestResult>,
}

impl Destination {
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "box" => "Box",
            "gdrive" => "Google Drive",
            _ => "?",
        }
    }

    /// What the browser may see: no client secret, no private key.
    pub fn public(&self) -> Value {
        let g = self.google_key.as_ref();
        json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind,
            "kind_label": self.kind_label(),
            "folder": self.folder,
            "proxy": self.proxy,
            "ca": self.ca,
            "box_client_id": self.box_client_id,
            "box_subject_type": self.box_subject_type,
            "box_subject_id": self.box_subject_id,
            "has_secret": match self.kind.as_str() {
                "box" => !self.box_client_secret.is_empty(),
                _ => g.map(|k| k.get("private_key").is_some()).unwrap_or(false),
            },
            "google_client_email": g.and_then(|k| k["client_email"].as_str()).unwrap_or(""),
            "google_project_id": g.and_then(|k| k["project_id"].as_str()).unwrap_or(""),
            "created": self.created,
            "last_test": self.last_test,
        })
    }

    /// Checks the fields and normalises pasted folder links to ids.
    pub fn validate(&mut self) -> Result<()> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() || self.name.chars().count() > 64 || self.name.chars().any(|c| c.is_control()) {
            bail!("the name must be 1 to 64 characters");
        }
        self.folder = folder_id(&self.kind, &self.folder)?;
        self.proxy = self.proxy.trim().to_string();
        if !self.proxy.is_empty() {
            let ok = (self.proxy.starts_with("http://") || self.proxy.starts_with("https://")) && reqwest::Proxy::all(&self.proxy).is_ok();
            if !ok {
                bail!("the proxy must look like http://proxy.example.com:3128");
            }
        }
        match self.kind.as_str() {
            "box" => {
                self.box_client_id = self.box_client_id.trim().to_string();
                self.box_client_secret = self.box_client_secret.trim().to_string();
                self.box_subject_id = self.box_subject_id.trim().to_string();
                if self.box_subject_type.is_empty() {
                    self.box_subject_type = "enterprise".into();
                }
                if self.box_client_id.len() < 8 || !self.box_client_id.chars().all(|c| c.is_ascii_alphanumeric()) {
                    bail!("enter the Box app's client ID (Developer Console > your app > Configuration)");
                }
                if self.box_client_secret.len() < 8 || self.box_client_secret.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    bail!("enter the Box app's client secret");
                }
                if !matches!(self.box_subject_type.as_str(), "enterprise" | "user") {
                    bail!("the Box account must be the app's service account (enterprise) or a managed user");
                }
                if self.box_subject_id.is_empty() || !self.box_subject_id.chars().all(|c| c.is_ascii_digit()) {
                    bail!(if self.box_subject_type == "user" { "enter the Box user ID (digits)" } else { "enter the Box enterprise ID (digits; Admin Console > Account & Billing)" });
                }
                self.google_key = None;
            }
            "gdrive" => {
                let key = self.google_key.as_ref().ok_or_else(|| anyhow!("upload the service account key (JSON) from Google Cloud"))?;
                gdrive::ServiceKey::from_json(key)?;
                self.box_client_id.clear();
                self.box_client_secret.clear();
                self.box_subject_id.clear();
                self.box_subject_type.clear();
            }
            _ => bail!("the destination type must be Box or Google Drive"),
        }
        Ok(())
    }
}

/// A folder id, or the id taken from a pasted folder link.
pub fn folder_id(kind: &str, s: &str) -> Result<String> {
    let s = s.trim();
    let id = match kind {
        "box" => {
            let id = match s.find("/folder/") {
                Some(i) => s[i + 8..].split(['/', '?', '#']).next().unwrap_or(""),
                None => s,
            };
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
                bail!("enter the Box folder ID (the number at the end of the folder's link, app.box.com/folder/<ID>)");
            }
            if id == "0" {
                bail!("choose a folder, not the root of All Files");
            }
            id
        }
        "gdrive" => {
            let id = match s.find("/folders/") {
                Some(i) => s[i + 9..].split(['/', '?', '#']).next().unwrap_or(""),
                None => match s.find("id=") {
                    Some(i) if s.starts_with("http") => s[i + 3..].split(['&', '#']).next().unwrap_or(""),
                    _ => s,
                },
            };
            if id.len() < 10 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                bail!("enter the Shared Drive folder ID (the last part of the folder's link, drive.google.com/drive/folders/<ID>)");
            }
            id
        }
        _ => bail!("the destination type must be Box or Google Drive"),
    };
    Ok(id.to_string())
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    destinations: Vec<Destination>,
}

pub fn load(path: &Path) -> Result<Vec<Destination>> {
    match std::fs::read(path) {
        Ok(b) => Ok(serde_json::from_slice::<File>(&b).with_context(|| format!("{} is not a valid destinations file", path.display()))?.destinations),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(anyhow!("cannot read {}: {e}", path.display())),
    }
}

/// Finds a destination by id or (case-insensitive) name.
pub fn find<'a>(list: &'a [Destination], key: &str) -> Result<&'a Destination> {
    list.iter()
        .find(|d| d.id == key)
        .or_else(|| list.iter().find(|d| d.name.eq_ignore_ascii_case(key.trim())))
        .ok_or_else(|| anyhow!("no upload destination named '{key}' (destinations are set up on the web page, Uploads)"))
}

/// Result of one uploaded file.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Uploaded {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub url: String,
    /// An earlier upload with the same name was replaced (new version).
    pub replaced: bool,
}

pub(crate) struct Token {
    pub value: String,
    pub until: Instant,
}

/// A signed-in client for one destination. Tokens are renewed shortly before they expire and
/// date folders are created once.
pub struct Uploader {
    pub d: Destination,
    pub(crate) http: reqwest::Client,
    pub(crate) token: tokio::sync::Mutex<Option<Token>>,
    pub(crate) folders: tokio::sync::Mutex<HashMap<String, String>>,
    /// Google: the Shared Drive the destination folder belongs to.
    pub(crate) drive_id: tokio::sync::Mutex<Option<String>>,
}

impl Uploader {
    /// `ca_dir`: where the destination's CA bundle names are looked up.
    pub fn new(d: &Destination, ca_dir: &Path) -> Result<Uploader> {
        let mut b = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(15 * 60))
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_keepalive(Duration::from_secs(30))
            .user_agent(concat!("veat-collector/", env!("CARGO_PKG_VERSION")));
        if !d.proxy.is_empty() {
            b = b.proxy(reqwest::Proxy::all(&d.proxy).with_context(|| format!("invalid proxy {}", d.proxy))?);
        }
        for name in &d.ca {
            let p = ca_dir.join(name);
            let pem = std::fs::read(&p).with_context(|| format!("cannot read CA bundle {}", p.display()))?;
            for c in reqwest::Certificate::from_pem_bundle(&pem).with_context(|| format!("{} is not a PEM certificate bundle", p.display()))? {
                b = b.add_root_certificate(c);
            }
        }
        Ok(Uploader {
            d: d.clone(),
            http: b.build()?,
            token: tokio::sync::Mutex::new(None),
            folders: tokio::sync::Mutex::new(HashMap::new()),
            drive_id: tokio::sync::Mutex::new(None),
        })
    }

    /// Signs in and checks that the destination folder exists and accepts files.
    pub async fn test(&self) -> Result<String> {
        match self.d.kind.as_str() {
            "box" => boxcom::test(self).await,
            "gdrive" => gdrive::test(self).await,
            _ => bail!("unknown destination type"),
        }
    }

    /// Uploads `path` as `name` into the sub-folder `sub` of the destination folder (created
    /// when missing). A file of the same name is replaced by a new version.
    pub async fn upload(&self, sub: &str, path: &Path, name: &str) -> Result<Uploaded> {
        match self.d.kind.as_str() {
            "box" => boxcom::upload(self, sub, path, name).await,
            "gdrive" => gdrive::upload(self, sub, path, name).await,
            _ => bail!("unknown destination type"),
        }
    }

    /// Moves `name` in sub-folder `sub` to the trash; then the sub-folder too when it is empty.
    /// Ok(false) when the file is not there (nothing to do).
    pub async fn trash(&self, sub: &str, name: &str) -> Result<bool> {
        match self.d.kind.as_str() {
            "box" => boxcom::trash(self, sub, name).await,
            "gdrive" => gdrive::trash(self, sub, name).await,
            _ => bail!("unknown destination type"),
        }
    }

    /// Sends a request built by `mk`, retrying network errors, 429 and 5xx (three tries,
    /// honouring Retry-After up to a minute).
    pub(crate) async fn send(&self, what: &str, mk: impl Fn() -> reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let mut last = String::new();
        for attempt in 0..4u32 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
            }
            match mk().send().await {
                Ok(r) => {
                    let st = r.status().as_u16();
                    if st == 429 || st >= 500 {
                        let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0).min(60);
                        last = format!("HTTP {st}: {}", error_text(&r.text().await.unwrap_or_default()));
                        if wait > 0 {
                            tokio::time::sleep(Duration::from_secs(wait)).await;
                        }
                        continue;
                    }
                    return Ok(r);
                }
                Err(e) => last = explain(&e),
            }
        }
        bail!("{what}: {last}")
    }
}

/// The message inside a Box or Google error body, else the body itself (shortened).
pub(crate) fn error_text(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        for p in ["/error_description", "/message", "/error/message", "/error"] {
            if let Some(s) = v.pointer(p).and_then(|x| x.as_str())
                && !s.is_empty()
            {
                return s.to_string();
            }
        }
    }
    let t = body.trim();
    if t.chars().count() > 300 { format!("{}…", t.chars().take(300).collect::<String>()) } else { t.to_string() }
}

/// A network error as a sentence.
pub(crate) fn explain(e: &reqwest::Error) -> String {
    let mut chain = e.to_string();
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(s) = src {
        let t = s.to_string();
        if !chain.contains(&t) {
            chain.push_str(": ");
            chain.push_str(&t);
        }
        src = s.source();
    }
    let lower = chain.to_lowercase();
    if e.is_timeout() {
        format!("timed out ({chain})")
    } else if lower.contains("certificate") || lower.contains("unknownissuer") || lower.contains("invalid peer") {
        format!("TLS certificate not trusted ({chain}); behind a TLS-inspecting proxy, add its CA bundle to the destination")
    } else if lower.contains("dns") || lower.contains("resolve") || lower.contains("lookup") {
        format!("cannot resolve the service's address ({chain}); this machine may need a proxy to reach the internet")
    } else if e.is_connect() {
        format!("cannot connect ({chain}); check the firewall or set a proxy on the destination")
    } else {
        chain
    }
}

/// Base URLs, overridable for tests.
pub(crate) fn url_env(var: &str, default: &str) -> String {
    std::env::var(var).ok().filter(|v| !v.trim().is_empty()).map(|v| v.trim_end_matches('/').to_string()).unwrap_or_else(|| default.to_string())
}

/// Reads a whole file part (`len` bytes at `off`).
pub(crate) fn read_part(path: &Path, off: u64, len: usize) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

pub(crate) fn size_of(path: &Path) -> Result<u64> {
    Ok(std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?.len())
}

/// Where a destination's CA bundle names are kept: the `ca` folder next to the destinations file.
pub fn ca_dir(destinations_file: &Path) -> PathBuf {
    destinations_file.parent().map(|p| p.join("ca")).unwrap_or_else(|| PathBuf::from("ca"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_links() {
        assert_eq!(folder_id("box", "123456789").unwrap(), "123456789");
        assert_eq!(folder_id("box", "https://app.box.com/folder/987654321?s=x").unwrap(), "987654321");
        assert!(folder_id("box", "0").is_err());
        assert!(folder_id("box", "abc").is_err());
        assert_eq!(folder_id("gdrive", "https://drive.google.com/drive/u/0/folders/1AbC-dEf_GhIjKlMn?usp=sharing").unwrap(), "1AbC-dEf_GhIjKlMn");
        assert_eq!(folder_id("gdrive", "0AJk3bXyZ12345Uk9PVA").unwrap(), "0AJk3bXyZ12345Uk9PVA");
        assert!(folder_id("gdrive", "short").is_err());
        assert!(folder_id("other", "1").is_err());
    }

    #[test]
    fn validation_and_public_view() {
        let mut d = Destination { name: " Box prod ".into(), kind: "box".into(), folder: "https://app.box.com/folder/42".into(), box_client_id: "abcdefgh12345678".into(), box_client_secret: "s3cr3t-value".into(), box_subject_id: "777".into(), ..Default::default() };
        d.validate().unwrap();
        assert_eq!((d.name.as_str(), d.folder.as_str(), d.box_subject_type.as_str()), ("Box prod", "42", "enterprise"));
        let p = d.public().to_string();
        assert!(!p.contains("s3cr3t") && p.contains("\"has_secret\":true"));
        d.proxy = "ftp://x".into();
        assert!(d.validate().is_err());
        d.proxy = "http://proxy.corp:3128".into();
        d.validate().unwrap();
        d.box_subject_id = "x1".into();
        assert!(d.validate().is_err());
        let list = vec![d.clone()];
        assert!(find(&list, "box PROD").is_ok());
        assert!(find(&list, "nope").is_err());
        assert_eq!(error_text(r#"{"type":"error","status":404,"code":"not_found","message":"Not Found"}"#), "Not Found");
        assert_eq!(error_text(r#"{"error":"invalid_client","error_description":"The client credentials are invalid"}"#), "The client credentials are invalid");
        assert_eq!(error_text(r#"{"error":{"code":404,"message":"File not found: x."}}"#), "File not found: x.");
    }
}
