//! Google Drive: a service account (key file from Google Cloud) that is a member of a Shared
//! Drive. Service accounts have no storage of their own, so the destination folder must be in a
//! Shared Drive. Uploads use resumable sessions in 8 MiB chunks.

use super::{error_text, read_part, size_of, url_env, Token, Uploaded, Uploader};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

const SCOPE: &str = "https://www.googleapis.com/auth/drive";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const CHUNK: u64 = 8 * 1024 * 1024;

fn api() -> String {
    url_env("VEATC_GOOGLE_API_URL", "https://www.googleapis.com")
}

/// The parts of a service account key file the collector uses.
pub struct ServiceKey {
    pub client_email: String,
    pub token_uri: String,
    pub key_id: String,
    key: ring::signature::RsaKeyPair,
}

impl ServiceKey {
    pub fn from_json(v: &Value) -> Result<ServiceKey> {
        if v["type"].as_str() != Some("service_account") {
            bail!("this is not a service account key: create a key for a service account in Google Cloud (IAM > Service accounts > Keys > Add key > JSON)");
        }
        let email = v["client_email"].as_str().filter(|s| s.contains('@')).ok_or_else(|| anyhow!("the key file has no client_email"))?;
        let pem = v["private_key"].as_str().ok_or_else(|| anyhow!("the key file has no private_key"))?;
        let b64: String = pem.lines().filter(|l| !l.starts_with("-----")).collect::<String>().split_whitespace().collect();
        let der = base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()).context("the key file's private_key is not valid PEM")?;
        let key = ring::signature::RsaKeyPair::from_pkcs8(&der).map_err(|e| anyhow!("the key file's private_key cannot be used ({e})"))?;
        let token_uri = v["token_uri"].as_str().unwrap_or("https://oauth2.googleapis.com/token").to_string();
        if !token_uri.starts_with("https://") {
            bail!("the key file's token_uri must be an https address");
        }
        Ok(ServiceKey { client_email: email.to_string(), token_uri, key_id: v["private_key_id"].as_str().unwrap_or("").to_string(), key })
    }

    /// A signed JWT asking for a Drive access token (RS256).
    pub fn assertion(&self, now: i64) -> Result<String> {
        let b64 = |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
        let mut header = json!({"alg": "RS256", "typ": "JWT"});
        if !self.key_id.is_empty() {
            header["kid"] = json!(self.key_id);
        }
        let claims = json!({"iss": self.client_email, "scope": SCOPE, "aud": self.token_uri, "iat": now, "exp": now + 3600});
        let msg = format!("{}.{}", b64(&header), b64(&claims));
        let mut sig = vec![0u8; self.key.public().modulus_len()];
        self.key
            .sign(&ring::signature::RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), msg.as_bytes(), &mut sig)
            .map_err(|_| anyhow!("cannot sign with the service account key"))?;
        Ok(format!("{msg}.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&sig)))
    }
}

fn key(u: &Uploader) -> Result<ServiceKey> {
    ServiceKey::from_json(u.d.google_key.as_ref().ok_or_else(|| anyhow!("the destination has no service account key"))?)
}

async fn token(u: &Uploader) -> Result<String> {
    let mut t = u.token.lock().await;
    if let Some(x) = t.as_ref()
        && x.until > Instant::now()
    {
        return Ok(x.value.clone());
    }
    let k = key(u)?;
    let jwt = k.assertion(chrono::Utc::now().timestamp())?;
    let form = [("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", jwt.as_str())];
    let r = u.send("Google sign-in", || u.http.post(&k.token_uri).form(&form)).await?;
    let st = r.status();
    let body = r.text().await.unwrap_or_default();
    if !st.is_success() {
        bail!(
            "Google refused the service account's sign-in (HTTP {}: {}). Check that the key is current (not deleted in Google Cloud) and that this machine's clock is right",
            st.as_u16(),
            error_text(&body)
        );
    }
    let v: Value = serde_json::from_str(&body).context("unexpected Google sign-in answer")?;
    let value = v["access_token"].as_str().ok_or_else(|| anyhow!("Google sign-in returned no access token"))?.to_string();
    let life = v["expires_in"].as_u64().unwrap_or(3600).max(120);
    *t = Some(Token { value: value.clone(), until: Instant::now() + Duration::from_secs(life - 60) });
    Ok(value)
}

fn api_error(what: &str, st: u16, body: &str) -> anyhow::Error {
    let mut msg = error_text(body);
    if st == 403 && msg.to_lowercase().contains("storage quota") {
        msg.push_str(" (service accounts can only write into a Shared Drive)");
    }
    anyhow!("{what}: HTTP {st}: {msg}")
}

async fn get(u: &Uploader, what: &str, url: &str) -> Result<Value> {
    let tok = token(u).await?;
    let r = u.send(what, || u.http.get(url).bearer_auth(&tok)).await?;
    let st = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    if !(200..300).contains(&st) {
        if st == 404 {
            bail!("{what}: not found: share the Shared Drive (or the folder) with {} as Content manager or Contributor", key(u).map(|k| k.client_email).unwrap_or_default());
        }
        return Err(api_error(what, st, &body));
    }
    serde_json::from_str(&body).with_context(|| format!("{what}: unexpected answer"))
}

/// Folder metadata; the folder must be in a Shared Drive and accept new files.
async fn check_folder(u: &Uploader) -> Result<Value> {
    let f = get(
        u,
        "Google Drive folder",
        &format!("{}/drive/v3/files/{}?supportsAllDrives=true&fields=id,name,mimeType,driveId,trashed,capabilities/canAddChildren", api(), u.d.folder),
    )
    .await?;
    if f["mimeType"].as_str() != Some(FOLDER_MIME) {
        bail!("'{}' is a file, not a folder", f["name"].as_str().unwrap_or("?"));
    }
    if f["trashed"].as_bool() == Some(true) {
        bail!("folder '{}' is in the trash", f["name"].as_str().unwrap_or("?"));
    }
    let Some(drive) = f["driveId"].as_str() else {
        bail!("folder '{}' is in a personal My Drive: service accounts can only upload into a Shared Drive (Google Workspace)", f["name"].as_str().unwrap_or("?"));
    };
    if f["capabilities"]["canAddChildren"].as_bool() == Some(false) {
        bail!("the service account may not add files to '{}': give it the Content manager or Contributor role on the Shared Drive", f["name"].as_str().unwrap_or("?"));
    }
    *u.drive_id.lock().await = Some(drive.to_string());
    Ok(f)
}

pub async fn test(u: &Uploader) -> Result<String> {
    let k = key(u)?;
    token(u).await?;
    let f = check_folder(u).await?;
    Ok(format!(
        "Signed in to Google as {}; Shared Drive folder '{}' (id {}) accepts uploads.",
        k.client_email,
        f["name"].as_str().unwrap_or("?"),
        u.d.folder
    ))
}

fn q_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// Files named `name` directly in `parent` (folders or not).
async fn find(u: &Uploader, parent: &str, name: &str, folder: bool) -> Result<Option<String>> {
    let known = u.drive_id.lock().await.clone();
    let drive = match known {
        Some(d) => d,
        None => {
            drop(check_folder(u).await?);
            u.drive_id.lock().await.clone().unwrap_or_default()
        }
    };
    let q = format!(
        "name = '{}' and '{}' in parents and trashed = false and mimeType {} '{FOLDER_MIME}'",
        q_escape(name),
        q_escape(parent),
        if folder { "=" } else { "!=" }
    );
    let url = format!(
        "{}/drive/v3/files?q={}&corpora=drive&driveId={}&includeItemsFromAllDrives=true&supportsAllDrives=true&fields=files(id,name)&pageSize=10",
        api(),
        enc(&q),
        enc(&drive)
    );
    let v = get(u, "Google Drive search", &url).await?;
    Ok(v["files"].as_array().and_then(|a| a.first()).and_then(|f| f["id"].as_str()).map(String::from))
}

async fn subfolder(u: &Uploader, name: &str) -> Result<String> {
    let mut cache = u.folders.lock().await;
    if let Some(id) = cache.get(name) {
        return Ok(id.clone());
    }
    let id = match find(u, &u.d.folder, name, true).await? {
        Some(id) => id,
        None => {
            let tok = token(u).await?;
            let url = format!("{}/drive/v3/files?supportsAllDrives=true&fields=id,name", api());
            let body = json!({"name": name, "mimeType": FOLDER_MIME, "parents": [u.d.folder]});
            let r = u.send("Google Drive folder", || u.http.post(&url).bearer_auth(&tok).json(&body)).await?;
            let st = r.status().as_u16();
            let t = r.text().await.unwrap_or_default();
            if !(200..300).contains(&st) {
                return Err(api_error("cannot create the Google Drive folder", st, &t));
            }
            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            v["id"].as_str().map(String::from).ok_or_else(|| anyhow!("Google Drive did not return the folder id of '{name}'"))?
        }
    };
    cache.insert(name.to_string(), id.clone());
    Ok(id)
}

pub async fn upload(u: &Uploader, sub: &str, path: &Path, name: &str) -> Result<Uploaded> {
    let parent = subfolder(u, sub).await?;
    let size = size_of(path)?;
    let existing = find(u, &parent, name, false).await?;
    let tok = token(u).await?;
    let fields = "id,name,size,webViewLink";
    let (url, method, meta) = match &existing {
        Some(id) => (format!("{}/upload/drive/v3/files/{id}?uploadType=resumable&supportsAllDrives=true&fields={fields}", api()), reqwest::Method::PATCH, json!({})),
        None => (format!("{}/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields={fields}", api()), reqwest::Method::POST, json!({"name": name, "parents": [parent]})),
    };
    let r = u
        .send("Google Drive upload session", || {
            u.http.request(method.clone(), &url).bearer_auth(&tok).header("x-upload-content-type", "application/zip").header("x-upload-content-length", size.to_string()).json(&meta)
        })
        .await?;
    let st = r.status().as_u16();
    if !(200..300).contains(&st) {
        let t = r.text().await.unwrap_or_default();
        return Err(api_error("Google Drive upload session", st, &t));
    }
    let session = r.headers().get("location").and_then(|v| v.to_str().ok()).map(String::from).ok_or_else(|| anyhow!("Google Drive returned no upload session"))?;
    let mut off = 0u64;
    let mut stalls = 0;
    loop {
        crate::events::or_cancel(async { Ok(()) }).await?;
        let len = CHUNK.min(size - off);
        let data = if len > 0 { read_part(path, off, len as usize)? } else { Vec::new() };
        let range = if size == 0 { "bytes */0".to_string() } else { format!("bytes {}-{}/{}", off, off + len - 1, size) };
        let tok = token(u).await?;
        let sent = u.http.put(&session).bearer_auth(&tok).header("content-range", &range).body(data).send().await;
        match sent {
            Ok(r) if matches!(r.status().as_u16(), 200 | 201) => {
                let v: Value = r.json().await.unwrap_or(Value::Null);
                return finished(&v, name, size, existing.is_some());
            }
            Ok(r) if r.status().as_u16() == 308 => {
                off = confirmed(&r).unwrap_or(off + len);
                stalls = 0;
            }
            Ok(r) if r.status().as_u16() < 500 && r.status().as_u16() != 429 => {
                let st = r.status().as_u16();
                let t = r.text().await.unwrap_or_default();
                return Err(api_error("Google Drive upload", st, &t));
            }
            other => {
                // network error, 429 or 5xx: ask how far the upload got, then continue from there
                stalls += 1;
                if stalls > 5 {
                    let why = match other {
                        Ok(r) => format!("HTTP {}", r.status().as_u16()),
                        Err(e) => super::explain(&e),
                    };
                    bail!("Google Drive upload of '{name}' kept failing: {why}");
                }
                tokio::time::sleep(Duration::from_secs(2u64.pow(stalls))).await;
                let tok = token(u).await?;
                if let Ok(r) = u.http.put(&session).bearer_auth(&tok).header("content-range", format!("bytes */{size}")).send().await {
                    match r.status().as_u16() {
                        308 => off = confirmed(&r).unwrap_or(0),
                        200 | 201 => {
                            let v: Value = r.json().await.unwrap_or(Value::Null);
                            return finished(&v, name, size, existing.is_some());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

async fn set_trashed(u: &Uploader, id: &str, what: &str) -> Result<()> {
    let tok = token(u).await?;
    let url = format!("{}/drive/v3/files/{id}?supportsAllDrives=true&fields=id,trashed", api());
    let body = json!({"trashed": true});
    let r = u.send(what, || u.http.patch(&url).bearer_auth(&tok).json(&body)).await?;
    let st = r.status().as_u16();
    if (200..300).contains(&st) {
        return Ok(());
    }
    let t = r.text().await.unwrap_or_default();
    if st == 403 {
        bail!("{what}: HTTP 403: {} (moving files to the trash in a Shared Drive needs the Content manager role for the service account)", error_text(&t));
    }
    Err(api_error(what, st, &t))
}

/// Moves a file to the Shared Drive's trash, then its date folder when it is left empty.
pub async fn trash(u: &Uploader, sub: &str, name: &str) -> Result<bool> {
    let Some(folder) = find(u, &u.d.folder, sub, true).await? else { return Ok(false) };
    let Some(id) = find(u, &folder, name, false).await? else { return Ok(false) };
    set_trashed(u, &id, "Google Drive trash").await?;
    let drive = u.drive_id.lock().await.clone().unwrap_or_default();
    let q = format!("'{}' in parents and trashed = false", q_escape(&folder));
    let url = format!(
        "{}/drive/v3/files?q={}&corpora=drive&driveId={}&includeItemsFromAllDrives=true&supportsAllDrives=true&fields=files(id)&pageSize=1",
        api(),
        enc(&q),
        enc(&drive)
    );
    let v = get(u, "Google Drive listing", &url).await?;
    if v["files"].as_array().map(|a| a.is_empty()).unwrap_or(false) {
        set_trashed(u, &folder, "Google Drive trash (empty date folder)").await?;
        u.folders.lock().await.remove(sub);
    }
    Ok(true)
}

fn finished(v: &Value, name: &str, size: u64, replaced: bool) -> Result<Uploaded> {
    let id = v["id"].as_str().ok_or_else(|| anyhow!("Google Drive did not return the uploaded file"))?.to_string();
    Ok(Uploaded {
        url: v["webViewLink"].as_str().map(String::from).unwrap_or_else(|| format!("https://drive.google.com/file/d/{id}/view")),
        name: v["name"].as_str().unwrap_or(name).to_string(),
        bytes: v["size"].as_str().and_then(|s| s.parse().ok()).or(v["size"].as_u64()).unwrap_or(size),
        id,
        replaced,
    })
}

/// Next byte to send after a 308 answer (Range: bytes=0-N), or 0 when nothing was stored.
fn confirmed(r: &reqwest::Response) -> Option<u64> {
    match r.headers().get("range").and_then(|v| v.to_str().ok()) {
        Some(v) => v.rsplit('-').next().and_then(|n| n.trim().parse::<u64>().ok()).map(|n| n + 1),
        None => Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_a_jwt() {
        // A throwaway 2048-bit key generated for this test.
        let pem = include_str!("testdata/sa-test-key.pem");
        let v = json!({"type": "service_account", "client_email": "veat@test-project.iam.gserviceaccount.com", "private_key": pem, "private_key_id": "abc", "token_uri": "https://oauth2.example.com/token"});
        let k = ServiceKey::from_json(&v).unwrap();
        let jwt = k.assertion(1_700_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://oauth2.example.com/token");
        assert_eq!(claims["exp"], 1_700_003_600);
        assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[2]).unwrap().len(), 256);
        assert!(ServiceKey::from_json(&json!({"type": "authorized_user"})).is_err());
        assert!(ServiceKey::from_json(&json!({"type": "service_account", "client_email": "a@b", "private_key": "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"})).is_err());
        assert_eq!(q_escape("it's"), "it\\'s");
    }
}
