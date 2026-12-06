//! Box: a Custom App with server authentication (client credentials grant). A Box admin
//! authorizes the app once; the destination folder is shared with the app's service account
//! (or the managed user it acts as). Files up to 50 MB go up in one request, larger ones in a
//! chunked upload session.

use super::{error_text, read_part, size_of, url_env, Token, Uploaded, Uploader};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

const DIRECT_LIMIT: u64 = 50 * 1024 * 1024;

fn api() -> String {
    url_env("VEATC_BOX_API_URL", "https://api.box.com")
}

fn upload_base() -> String {
    url_env("VEATC_BOX_UPLOAD_URL", "https://upload.box.com/api")
}

async fn token(u: &Uploader) -> Result<String> {
    let mut t = u.token.lock().await;
    if let Some(x) = t.as_ref()
        && x.until > Instant::now()
    {
        return Ok(x.value.clone());
    }
    let d = &u.d;
    let form = [
        ("grant_type", "client_credentials"),
        ("client_id", d.box_client_id.as_str()),
        ("client_secret", d.box_client_secret.as_str()),
        ("box_subject_type", d.box_subject_type.as_str()),
        ("box_subject_id", d.box_subject_id.as_str()),
    ];
    let url = format!("{}/oauth2/token", api());
    let r = u.send("Box sign-in", || u.http.post(&url).form(&form)).await?;
    let st = r.status();
    let body = r.text().await.unwrap_or_default();
    if !st.is_success() {
        let why = error_text(&body);
        bail!(
            "Box refused the app's sign-in (HTTP {}: {why}). Check the client ID and secret, that a Box admin authorized the app (Admin Console > Integrations > Platform Apps Manager) and the {} ID",
            st.as_u16(),
            if d.box_subject_type == "user" { "user" } else { "enterprise" }
        );
    }
    let v: Value = serde_json::from_str(&body).context("unexpected Box sign-in answer")?;
    let value = v["access_token"].as_str().ok_or_else(|| anyhow!("Box sign-in returned no access token"))?.to_string();
    let life = v["expires_in"].as_u64().unwrap_or(3600).max(120);
    *t = Some(Token { value: value.clone(), until: Instant::now() + Duration::from_secs(life - 60) });
    Ok(value)
}

async fn get_json(u: &Uploader, what: &str, url: &str) -> Result<(u16, Value)> {
    let tok = token(u).await?;
    let r = u.send(what, || u.http.get(url).bearer_auth(&tok)).await?;
    let st = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    Ok((st, serde_json::from_str(&body).unwrap_or(Value::String(body))))
}

fn api_error(what: &str, st: u16, v: &Value) -> anyhow::Error {
    let msg = match v {
        Value::String(s) => error_text(s),
        _ => v["message"].as_str().map(String::from).unwrap_or_else(|| error_text(&v.to_string())),
    };
    anyhow!("{what}: HTTP {st}: {msg}")
}

/// The id of the item that a 409 answer says already exists.
fn conflict_id(v: &Value) -> Option<String> {
    let c = &v["context_info"]["conflicts"];
    let item = if c.is_array() { &c[0] } else { c };
    item["id"].as_str().map(String::from)
}

pub async fn test(u: &Uploader) -> Result<String> {
    let (st, me) = get_json(u, "Box account", &format!("{}/2.0/users/me?fields=name,login", api())).await?;
    if st != 200 {
        return Err(api_error("Box account", st, &me));
    }
    let who = format!("{} ({})", me["name"].as_str().unwrap_or("?"), me["login"].as_str().unwrap_or("?"));
    let folder = &u.d.folder;
    let (st, f) = get_json(u, "Box folder", &format!("{}/2.0/folders/{folder}?fields=name,permissions", api())).await?;
    match st {
        200 => {}
        404 | 403 => bail!("signed in as {who}, but folder {folder} was not found: share the folder with {} (Editor or Uploader)", me["login"].as_str().unwrap_or("the app's service account")),
        _ => return Err(api_error("Box folder", st, &f)),
    }
    let name = f["name"].as_str().unwrap_or("?").to_string();
    if f["permissions"]["can_upload"].as_bool() == Some(false) {
        bail!("signed in as {who}; folder '{name}' is shared read-only: give {} the Editor or Uploader role", me["login"].as_str().unwrap_or("the account"));
    }
    // preflight: would an upload into this folder be accepted?
    let tok = token(u).await?;
    let url = format!("{}/2.0/files/content", api());
    let body = json!({"name": format!(".veat-collector-test-{}.zip", chrono::Utc::now().timestamp()), "parent": {"id": folder}, "size": 1024});
    let r = u.send("Box upload check", || u.http.request(reqwest::Method::OPTIONS, &url).bearer_auth(&tok).json(&body)).await?;
    let st = r.status().as_u16();
    if !(200..300).contains(&st) {
        let t = r.text().await.unwrap_or_default();
        bail!("signed in as {who}; Box would refuse uploads into '{name}' (HTTP {st}: {})", error_text(&t));
    }
    Ok(format!("Signed in to Box as {who}; folder '{name}' (id {folder}) accepts uploads."))
}

/// The id of sub-folder `name` of the destination folder, created when missing.
async fn subfolder(u: &Uploader, name: &str) -> Result<String> {
    let mut cache = u.folders.lock().await;
    if let Some(id) = cache.get(name) {
        return Ok(id.clone());
    }
    let tok = token(u).await?;
    let url = format!("{}/2.0/folders?fields=id,name", api());
    let body = json!({"name": name, "parent": {"id": u.d.folder}});
    let r = u.send("Box folder", || u.http.post(&url).bearer_auth(&tok).json(&body)).await?;
    let st = r.status().as_u16();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    let id = match st {
        200 | 201 => v["id"].as_str().map(String::from),
        409 => conflict_id(&v),
        404 | 403 => bail!("Box folder {} is not shared with the app's account any more", u.d.folder),
        _ => return Err(api_error("cannot create the Box folder", st, &v)),
    }
    .ok_or_else(|| anyhow!("Box did not return the folder id of '{name}'"))?;
    cache.insert(name.to_string(), id.clone());
    Ok(id)
}

/// Id of the item called `name` directly in `parent` (folders or files), without creating it.
async fn child(u: &Uploader, parent: &str, name: &str, folder: bool) -> Result<Option<String>> {
    let want = if folder { "folder" } else { "file" };
    let mut offset = 0u64;
    loop {
        let (st, v) = get_json(u, "Box folder listing", &format!("{}/2.0/folders/{parent}/items?fields=name,type&limit=1000&offset={offset}", api())).await?;
        match st {
            200 => {}
            404 => return Ok(None),
            _ => return Err(api_error("Box folder listing", st, &v)),
        }
        let entries = v["entries"].as_array().cloned().unwrap_or_default();
        if let Some(e) = entries.iter().find(|e| e["type"].as_str() == Some(want) && e["name"].as_str() == Some(name)) {
            return Ok(e["id"].as_str().map(String::from));
        }
        offset += entries.len() as u64;
        if entries.is_empty() || offset >= v["total_count"].as_u64().unwrap_or(0) {
            return Ok(None);
        }
    }
}

async fn delete(u: &Uploader, what: &str, url: &str) -> Result<bool> {
    let tok = token(u).await?;
    let r = u.send(what, || u.http.delete(url).bearer_auth(&tok)).await?;
    let st = r.status().as_u16();
    match st {
        200..=299 => Ok(true),
        404 => Ok(false),
        403 => {
            let v: Value = r.json().await.unwrap_or(Value::Null);
            Err(anyhow::anyhow!("{:#} (moving files to the trash needs the Editor role for the app's service account)", api_error(what, st, &v)))
        }
        _ => {
            let v: Value = r.json().await.unwrap_or(Value::Null);
            Err(api_error(what, st, &v))
        }
    }
}

/// Moves a file to the Box trash, then its date folder when it is left empty.
pub async fn trash(u: &Uploader, sub: &str, name: &str) -> Result<bool> {
    let Some(folder) = child(u, &u.d.folder, sub, true).await? else { return Ok(false) };
    let Some(id) = child(u, &folder, name, false).await? else { return Ok(false) };
    let gone = delete(u, "Box trash", &format!("{}/2.0/files/{id}", api())).await?;
    let (st, v) = get_json(u, "Box folder listing", &format!("{}/2.0/folders/{folder}/items?fields=name&limit=1", api())).await?;
    if st == 200 && v["total_count"].as_u64() == Some(0) {
        delete(u, "Box trash (empty date folder)", &format!("{}/2.0/folders/{folder}?recursive=false", api())).await?;
        u.folders.lock().await.remove(sub);
    }
    Ok(gone)
}

fn sha1_b64(data: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, data);
    base64::engine::general_purpose::STANDARD.encode(d.as_ref())
}

fn file_result(v: &Value, replaced: bool) -> Result<Uploaded> {
    let e = if v["entries"].is_array() { &v["entries"][0] } else { v };
    let id = e["id"].as_str().ok_or_else(|| anyhow!("Box did not return the uploaded file"))?.to_string();
    Ok(Uploaded {
        url: format!("https://app.box.com/file/{id}"),
        name: e["name"].as_str().unwrap_or("").to_string(),
        bytes: e["size"].as_u64().unwrap_or(0),
        id,
        replaced,
    })
}

pub async fn upload(u: &Uploader, sub: &str, path: &Path, name: &str) -> Result<Uploaded> {
    let parent = subfolder(u, sub).await?;
    let size = size_of(path)?;
    if size <= DIRECT_LIMIT {
        direct(u, &parent, path, name, size).await
    } else {
        chunked(u, &parent, path, name, size).await
    }
}

async fn direct(u: &Uploader, parent: &str, path: &Path, name: &str, size: u64) -> Result<Uploaded> {
    let data = read_part(path, 0, size as usize)?;
    let sha1_hex = {
        let d = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &data);
        d.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    // multipart/form-data by hand: "attributes" must come before "file"
    let boundary = {
        use ring::rand::SecureRandom;
        let mut r = [0u8; 16];
        ring::rand::SystemRandom::new().fill(&mut r).map_err(|_| anyhow!("no random numbers"))?;
        format!("veatc-{}", r.iter().map(|b| format!("{b:02x}")).collect::<String>())
    };
    let form = |attrs: Value| -> Vec<u8> {
        let fname = name.replace(['"', '\r', '\n'], "_");
        let mut b = Vec::with_capacity(data.len() + 512);
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"attributes\"\r\n\r\n{attrs}\r\n").as_bytes());
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{fname}\"\r\nContent-Type: application/zip\r\n\r\n").as_bytes());
        b.extend_from_slice(&data);
        b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        b
    };
    let ctype = format!("multipart/form-data; boundary={boundary}");
    let tok = token(u).await?;
    let url = format!("{}/2.0/files/content?fields=id,name,size", upload_base());
    let attrs = json!({"name": name, "parent": {"id": parent}});
    let r = u.send("Box upload", || u.http.post(&url).bearer_auth(&tok).header("content-md5", &sha1_hex).header("content-type", &ctype).body(form(attrs.clone()))).await?;
    let st = r.status().as_u16();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200 | 201 => file_result(&v, false),
        409 => {
            let id = conflict_id(&v).ok_or_else(|| anyhow!("Box says '{name}' exists but gave no file id"))?;
            let url = format!("{}/2.0/files/{id}/content?fields=id,name,size", upload_base());
            let attrs = json!({"name": name});
            let r = u.send("Box upload (new version)", || u.http.post(&url).bearer_auth(&tok).header("content-md5", &sha1_hex).header("content-type", &ctype).body(form(attrs.clone()))).await?;
            let st = r.status().as_u16();
            let v: Value = r.json().await.unwrap_or(Value::Null);
            if !(200..300).contains(&st) {
                return Err(api_error("Box upload (new version)", st, &v));
            }
            file_result(&v, true)
        }
        _ => Err(api_error("Box upload", st, &v)),
    }
}

async fn chunked(u: &Uploader, parent: &str, path: &Path, name: &str, size: u64) -> Result<Uploaded> {
    let tok = token(u).await?;
    let url = format!("{}/2.0/files/upload_sessions", upload_base());
    let body = json!({"folder_id": parent, "file_size": size, "file_name": name});
    let r = u.send("Box upload session", || u.http.post(&url).bearer_auth(&tok).json(&body)).await?;
    let st = r.status().as_u16();
    let mut v: Value = r.json().await.unwrap_or(Value::Null);
    let mut replaced = false;
    if st == 409 {
        let id = conflict_id(&v).ok_or_else(|| anyhow!("Box says '{name}' exists but gave no file id"))?;
        let url = format!("{}/2.0/files/{id}/upload_sessions", upload_base());
        let body = json!({"file_size": size, "file_name": name});
        let r = u.send("Box upload session (new version)", || u.http.post(&url).bearer_auth(&tok).json(&body)).await?;
        let st = r.status().as_u16();
        v = r.json().await.unwrap_or(Value::Null);
        if !(200..300).contains(&st) {
            return Err(api_error("Box upload session (new version)", st, &v));
        }
        replaced = true;
    } else if !(200..300).contains(&st) {
        return Err(api_error("Box upload session", st, &v));
    }
    let sid = v["id"].as_str().ok_or_else(|| anyhow!("Box returned no upload session"))?.to_string();
    let part_size = v["part_size"].as_u64().filter(|p| *p > 0).ok_or_else(|| anyhow!("Box returned no part size"))?;
    let part_url = v["session_endpoints"]["upload_part"].as_str().map(String::from).unwrap_or_else(|| format!("{}/2.0/files/upload_sessions/{sid}", upload_base()));
    let commit_url = v["session_endpoints"]["commit"].as_str().map(String::from).unwrap_or_else(|| format!("{}/2.0/files/upload_sessions/{sid}/commit", upload_base()));
    let mut whole = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
    let mut parts: Vec<Value> = Vec::new();
    let mut off = 0u64;
    while off < size {
        crate::events::or_cancel(async { Ok(()) }).await?;
        let len = part_size.min(size - off);
        let data = read_part(path, off, len as usize)?;
        whole.update(&data);
        let digest = format!("sha={}", sha1_b64(&data));
        let range = format!("bytes {}-{}/{}", off, off + len - 1, size);
        let tok = token(u).await?;
        let r = u
            .send("Box upload part", || {
                u.http.put(&part_url).bearer_auth(&tok).header("digest", &digest).header("content-range", &range).header("content-type", "application/octet-stream").body(data.clone())
            })
            .await?;
        let st = r.status().as_u16();
        let pv: Value = r.json().await.unwrap_or(Value::Null);
        if !(200..300).contains(&st) {
            return Err(api_error("Box upload part", st, &pv));
        }
        parts.push(pv["part"].clone());
        off += len;
    }
    let digest = format!("sha={}", base64::engine::general_purpose::STANDARD.encode(whole.finish().as_ref()));
    let body = json!({"parts": parts});
    for _ in 0..120 {
        let tok = token(u).await?;
        let r = u.send("Box upload commit", || u.http.post(&commit_url).bearer_auth(&tok).header("digest", &digest).json(&body)).await?;
        let st = r.status().as_u16();
        if st == 202 {
            let wait = r.headers().get("retry-after").and_then(|x| x.to_str().ok()).and_then(|x| x.parse::<u64>().ok()).unwrap_or(5).clamp(1, 60);
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if !(200..300).contains(&st) {
            return Err(api_error("Box upload commit", st, &v));
        }
        return file_result(&v, replaced);
    }
    bail!("Box was still processing '{name}' after 10 minutes")
}
