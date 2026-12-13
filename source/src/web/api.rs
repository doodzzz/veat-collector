//! HTTP routes of the web service.

use super::auth::{self, Login};
use super::config::{self, random_bytes};
use super::runs::{self, CollectOptions};
use super::{assets, files, store, tlscert, App, Token, S};
use crate::schema;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path as UrlPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{middleware, Extension, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

type R<T> = Result<T, ApiError>;

fn err<T>(code: StatusCode, msg: impl Into<String>) -> R<T> {
    Err(ApiError(code, msg.into()))
}

pub fn routes(app: S) -> Router {
    let protected = Router::new()
        .route("/api/logout", post(logout))
        .route("/api/password", post(password))
        .route("/api/meta", get(meta))
        .route("/api/files", get(list_files))
        .route("/api/files/download", get(download))
        .route("/api/files/view", get(view))
        .route("/api/files/zip", get(zip_dir))
        .route("/api/files/latest", get(zip_latest))
        .route("/api/files/exports", get(export_list))
        .route("/api/files/delete", post(delete_exports))
        .route("/api/inputs", get(inputs).post(upload_input))
        .route("/api/inputs/{name}", get(preview_input).delete(delete_input))
        .route("/api/inputs/{name}/source", post(set_input_source))
        .route("/api/template", get(template))
        .route("/api/logs", get(logs))
        .route("/api/logs/delete", post(delete_logs))
        .route("/api/ca", get(ca_list).post(upload_ca))
        .route("/api/ca/{name}", delete(delete_ca))
        .route("/api/anon", get(anon))
        .route("/api/anon/key", post(anon_key))
        .route("/api/anon/key/upload", post(anon_key_upload))
        .route("/api/anon/maps/{name}", get(download_map).delete(delete_map))
        .route("/api/runs", get(list_runs).post(start_run))
        .route("/api/destinations", get(dest_list).post(dest_create))
        .route("/api/destinations/{id}", axum::routing::put(dest_update).delete(dest_delete))
        .route("/api/destinations/{id}/test", post(dest_test))
        .route("/api/schedules", get(sched_list).post(sched_create))
        .route("/api/schedules/preview", post(sched_preview))
        .route("/api/schedules/{id}", axum::routing::put(sched_update).delete(sched_delete))
        .route("/api/schedules/{id}/enabled", post(sched_enable))
        .route("/api/schedules/{id}/run", post(sched_run))
        .route("/api/runs/{id}", get(get_run).delete(delete_run))
        .route("/api/runs/{id}/log", get(run_log))
        .route("/api/runs/{id}/cancel", post(cancel_run))
        .route("/api/compare", post(compare).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024)))
        .route("/api/layout", get(layout))
        .route("/api/settings", get(settings))
        .route("/api/settings/tls", post(upload_tls))
        .route("/api/settings/tls/self-signed", post(self_signed))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .route_layer(middleware::from_fn_with_state(app.clone(), super::guard));
    Router::new()
        .route("/", get(index))
        .route("/assets/{*path}", get(asset))
        .route("/api/health", get(health))
        .route("/api/login", post(login))
        .route("/api/session", get(session))
        .merge(protected)
        .fallback(not_found)
        .with_state(app)
}

async fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response()
}

async fn index(h: HeaderMap) -> Response {
    assets::serve("index.html", &h)
}

async fn asset(UrlPath(p): UrlPath<String>, h: HeaderMap) -> Response {
    assets::serve(&p, &h)
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")}))
}

// ------------------------------------------------------------------ sign-in

#[derive(Deserialize)]
struct LoginReq {
    password: String,
}

fn session_cookie(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("{}={token}; Path=/; HttpOnly; Secure; SameSite=Strict", auth::COOKIE)).unwrap()
}

/// Refuses sign-ins posted from another site (the Host header, or the HTTP/2 :authority).
fn same_origin(h: &HeaderMap, uri: &axum::http::Uri) -> bool {
    let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(String::from).or_else(|| uri.authority().map(|a| a.to_string())).unwrap_or_default();
    origin.strip_prefix("https://").map(|o| o.eq_ignore_ascii_case(&host)).unwrap_or(false)
}

async fn login(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, uri: axum::http::Uri, h: HeaderMap, Json(b): Json<LoginReq>) -> R<Response> {
    if !same_origin(&h, &uri) {
        return err(StatusCode::FORBIDDEN, "sign-in from another site refused");
    }
    match app.auth.login(&app.cfg, peer.ip(), &b.password).await? {
        Login::Ok { token, csrf, must_change } => {
            let mut r = Json(json!({"user": auth::USER, "csrf": csrf, "must_change": must_change})).into_response();
            r.headers_mut().insert(header::SET_COOKIE, session_cookie(&token));
            Ok(r)
        }
        Login::Wrong => err(StatusCode::UNAUTHORIZED, "wrong password"),
        Login::Throttled(s) => err(StatusCode::TOO_MANY_REQUESTS, format!("too many failed sign-ins from this address: try again in {} minute(s)", s.div_ceil(60))),
        Login::NotConfigured => err(StatusCode::SERVICE_UNAVAILABLE, "no administrator password is set: run `sudo veat-collector web-password` on the server"),
    }
}

/// Tells the page whether it is signed in (200 either way, so a fresh visit logs no error).
async fn session(State(app): State<S>, h: HeaderMap) -> Json<Value> {
    match super::cookie(&h, auth::COOKIE).and_then(|t| app.auth.touch(&app.cfg, &t)) {
        Some((csrf, must_change)) => Json(json!({"signed_in": true, "user": auth::USER, "csrf": csrf, "must_change": must_change, "version": env!("CARGO_PKG_VERSION")})),
        None => Json(json!({"signed_in": false})),
    }
}

async fn logout(State(app): State<S>, Extension(t): Extension<Token>) -> Response {
    app.auth.logout(&t.0);
    let mut r = Json(json!({"ok": true})).into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!("{}=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0", auth::COOKIE)).unwrap(),
    );
    r
}

#[derive(Deserialize)]
struct PasswordReq {
    current: String,
    new: String,
}

async fn password(State(app): State<S>, Extension(t): Extension<Token>, Json(b): Json<PasswordReq>) -> R<Json<Value>> {
    let admin = auth::load_admin(&app.cfg)?.ok_or_else(|| ApiError(StatusCode::SERVICE_UNAVAILABLE, "no administrator password is set".into()))?;
    let (cur, hash) = (b.current.clone(), admin.hash.clone());
    if !tokio::task::spawn_blocking(move || auth::verify_password(&cur, &hash)).await.unwrap_or(false) {
        return err(StatusCode::BAD_REQUEST, "the current password is not correct");
    }
    auth::check_policy(&b.new)?;
    if b.new == b.current {
        return err(StatusCode::BAD_REQUEST, "choose a password different from the current one");
    }
    let cfg = app.cfg.clone();
    let new = b.new.clone();
    tokio::task::spawn_blocking(move || auth::save_admin(&cfg, &new, false)).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let _ = std::fs::remove_file(app.cfg.data.join("web/initial-admin-password"));
    app.auth.password_changed(&t.0);
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------ meta / settings

fn server_zone() -> String {
    if let Ok(tz) = std::env::var("TZ")
        && !tz.trim().is_empty()
    {
        return tz.trim_start_matches(':').to_string();
    }
    if let Ok(p) = std::fs::read_link("/etc/localtime") {
        let s = p.to_string_lossy().to_string();
        if let Some(i) = s.find("zoneinfo/") {
            return s[i + 9..].to_string();
        }
    }
    if let Ok(s) = std::fs::read_to_string("/etc/timezone") {
        return s.trim().to_string();
    }
    "UTC".into()
}

async fn meta(State(app): State<S>) -> Json<Value> {
    let mut zones: Vec<&str> = chrono_tz::TZ_VARIANTS.iter().map(|z| z.name()).filter(|n| n.contains('/') && !n.starts_with("Etc/") && !n.starts_with("SystemV/") && !n.starts_with("US/")).collect();
    zones.sort();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "sheets": schema::ALL.len() + crate::deep::layout().len(),
        "vcd_sheets": crate::vcd::sheets::layout().len(),
        "vcfops_sheets": crate::vcfops::sheets::layout().len(),
        "api_sheets": crate::api::METAS.iter().map(|m| (m.source.key().to_string(), json!(crate::api::layout(m.source).len()))).collect::<serde_json::Map<String, Value>>(),
        "hostname": config::hostname(),
        "server_zone": server_zone(),
        "server_offset": chrono::Local::now().format("%:z").to_string(),
        "defaults": CollectOptions::default(),
        "timezones": zones,
        "data_dir": app.cfg.data.display().to_string(),
        "exports_dir": app.cfg.exports().display().to_string(),
        "inputs_dir": app.cfg.inputs().display().to_string(),
        "min_password": auth::MIN_PASSWORD,
    }))
}

async fn settings(State(app): State<S>) -> R<Json<Value>> {
    let cert = tlscert::current(&app.cfg).ok();
    let port = app.cfg.listen.port();
    let urls: Vec<String> = if app.cfg.listen.ip().is_unspecified() {
        let mut v: Vec<String> = config::host_ips().into_iter().filter(|i| i.is_ipv4()).map(|i| format!("https://{i}:{port}")).collect();
        v.insert(0, format!("https://{}:{port}", config::hostname()));
        v
    } else {
        vec![format!("https://{}:{port}", app.cfg.listen.ip())]
    };
    let disk = config::disk_space(&app.cfg.data).map(|(f, t)| json!({"free": f, "total": t}));
    let admin = auth::load_admin(&app.cfg)?;
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "listen": app.cfg.listen.to_string(),
        "urls": urls,
        "data_dir": app.cfg.data.display().to_string(),
        "config_file": app.cfg.config_file.as_ref().map(|p| p.display().to_string()),
        "tls_cert": app.cfg.tls_cert.display().to_string(),
        "cert": cert,
        "idle_minutes": app.cfg.idle_minutes,
        "max_hours": app.cfg.max_hours,
        "sessions": app.auth.session_count(),
        "disk": disk,
        "started": app.started.to_rfc3339(),
        "binary": app.exe.display().to_string(),
        "password_changed": admin.map(|a| a.changed),
    })))
}

// ------------------------------------------------------------------ files

#[derive(Deserialize)]
struct PathQ {
    #[serde(default)]
    path: String,
}

fn resolve(app: &S, rel: &str) -> R<PathBuf> {
    files::resolve(&app.cfg.exports(), rel).map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteReq {
    path: String,
    /// vcenter (the whole folder), older (every collection but the newest) or collection (one stamp)
    what: String,
    #[serde(default)]
    stamp: String,
}

/// Deletes exports of one vCenter folder (local files only; uploaded copies are not touched).
async fn delete_exports(State(app): State<S>, Json(q): Json<DeleteReq>) -> R<Json<Value>> {
    let root = app.cfg.exports();
    let dir = resolve(&app, &q.path)?;
    if q.path.trim().trim_matches('/').is_empty() || dir == root.canonicalize().unwrap_or(root.clone()) {
        return err(StatusCode::BAD_REQUEST, "choose a vCenter folder");
    }
    if !dir.is_dir() || !files::is_vcenter_dir(&dir) {
        return err(StatusCode::BAD_REQUEST, "not a vCenter folder (no collections in it)");
    }
    if let Some(r) = app.runs.list().into_iter().find(|r| r.active() && (r.kind == "collect" || r.kind == "upload")) {
        let what = if r.kind == "upload" { "upload" } else { "collection" };
        return err(StatusCode::CONFLICT, format!("{what} {} is running: delete after it finishes", r.id));
    }
    let rel = files::rel_of(&root, &dir);
    let (deleted, removed) = tokio::task::spawn_blocking(move || -> Result<(Vec<String>, bool), ApiError> {
        let all = files::stamps(&dir);
        let which: Vec<String> = match q.what.as_str() {
            "vcenter" => {
                std::fs::remove_dir_all(&dir).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, denied(&dir, e)))?;
                return Ok((all, true));
            }
            "older" => files::beyond(&dir, 1),
            "collection" => {
                if !all.contains(&q.stamp) {
                    return Err(ApiError(StatusCode::NOT_FOUND, format!("no collection {} in this folder", q.stamp)));
                }
                vec![q.stamp.clone()]
            }
            _ => return Err(ApiError(StatusCode::BAD_REQUEST, "what must be vcenter, older or collection".into())),
        };
        let (done, e) = files::delete_collections(&dir, &which);
        match e {
            Some(e) if done.is_empty() => Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, e)),
            Some(e) => Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("deleted {} collection(s), then: {e}", done.len()))),
            None => Ok((done, false)),
        }
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    eprintln!("exports deleted: {rel} ({} collection(s){})", deleted.len(), if removed { ", folder removed" } else { "" });
    Ok(Json(json!({"ok": true, "deleted": deleted, "folder_removed": removed})))
}

fn denied(p: &Path, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        format!("cannot delete {}: {e} (it may belong to root from an older command-line run: delete it as root)", p.display())
    } else {
        format!("cannot delete {}: {e}", p.display())
    }
}

async fn list_files(State(app): State<S>, Query(q): Query<PathQ>) -> R<Json<Value>> {
    let root = app.cfg.exports();
    let dir = resolve(&app, &q.path)?;
    if !dir.is_dir() {
        return err(StatusCode::BAD_REQUEST, "not a folder");
    }
    let rel = files::rel_of(&root, &dir);
    let entries = tokio::task::spawn_blocking({
        let root = root.clone();
        let dir = dir.clone();
        move || files::list(&root, &dir)
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let mut crumbs = vec![json!({"name": "Exports", "path": ""})];
    let mut acc = String::new();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        crumbs.push(json!({"name": part, "path": acc}));
    }
    let vcenters = files::vcenter_dirs(&dir).len();
    Ok(Json(json!({
        "path": rel,
        "crumbs": crumbs,
        "entries": entries,
        "vcenters_below": vcenters,
        "is_vcenter": files::is_vcenter_dir(&dir),
        "latest_workbook": files::latest_workbook(&dir),
    })))
}

fn ascii_name(n: &str) -> String {
    n.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' { c } else { '_' }).collect()
}

fn pct(n: &str) -> String {
    n.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn attachment(name: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("attachment; filename=\"{}\"; filename*=UTF-8''{}", ascii_name(name), pct(name))).unwrap_or(HeaderValue::from_static("attachment"))
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "csv" => "text/csv; charset=utf-8",
        "log" | "txt" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "zip" => "application/zip",
        "pem" => "application/x-pem-file",
        _ => "application/octet-stream",
    }
}

async fn send_file(p: &Path, name: &str) -> R<Response> {
    let f = tokio::fs::File::open(p).await.map_err(|_| ApiError(StatusCode::NOT_FOUND, "file not found".into()))?;
    let len = f.metadata().await?.len();
    let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f, 256 * 1024));
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, mime_of(name))
        .header(header::CONTENT_LENGTH, len)
        .header(header::CONTENT_DISPOSITION, attachment(name))
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap())
}

async fn download(State(app): State<S>, Query(q): Query<PathQ>) -> R<Response> {
    let p = resolve(&app, &q.path)?;
    if !p.is_file() {
        return err(StatusCode::BAD_REQUEST, "not a file (folders download as ZIP)");
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "download".into());
    send_file(&p, &name).await
}

async fn view(State(app): State<S>, Query(q): Query<PathQ>) -> R<Json<Value>> {
    const MAX: u64 = 2 * 1024 * 1024;
    let p = resolve(&app, &q.path)?;
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !matches!(name.rsplit('.').next(), Some("log" | "json" | "csv" | "txt")) || !p.is_file() {
        return err(StatusCode::BAD_REQUEST, "only log, JSON, CSV and text files can be shown");
    }
    let size = std::fs::metadata(&p)?.len();
    let text = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(&p)?;
        let is_log = p.extension().and_then(|e| e.to_str()) == Some("log");
        if size > MAX && is_log {
            f.seek(SeekFrom::Start(size - MAX))?;
        }
        let mut buf = Vec::new();
        f.take(MAX).read_to_end(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf).to_string())
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(json!({"name": name, "size": size, "truncated": size > MAX, "tail": name.ends_with(".log") && size > MAX, "text": text})))
}

fn zip_response(name: String, base: PathBuf, items: Vec<PathBuf>, prefix: String) -> Response {
    let disposition = attachment(&format!("{prefix}.zip"));
    let (w, r) = tokio::io::duplex(512 * 1024);
    let bridge = tokio_util::io::SyncIoBridge::new(w);
    tokio::task::spawn_blocking(move || {
        let out = std::io::BufWriter::with_capacity(512 * 1024, bridge);
        if let Err(e) = files::write_zip(out, &base, &items, &prefix) {
            eprintln!("zip {name}: {e:#}");
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(tokio_util::io::ReaderStream::with_capacity(r, 256 * 1024)))
        .unwrap()
}

async fn zip_dir(State(app): State<S>, Query(q): Query<PathQ>) -> R<Response> {
    let p = resolve(&app, &q.path)?;
    if !p.is_dir() {
        return err(StatusCode::BAD_REQUEST, "not a folder");
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "exports".into());
    let base = p.parent().map(Path::to_path_buf).unwrap_or_else(|| p.clone());
    Ok(fix_zip_name(zip_response(name.clone(), base, vec![p], String::new()), &format!("{name}.zip")))
}

fn fix_zip_name(mut r: Response, name: &str) -> Response {
    r.headers_mut().insert(header::CONTENT_DISPOSITION, attachment(name));
    r
}

/// The newest export of every vCenter under the folder, as one ZIP.
async fn zip_latest(State(app): State<S>, Query(q): Query<PathQ>) -> R<Response> {
    let dir = resolve(&app, &q.path)?;
    let vcs = files::vcenter_dirs(&dir);
    if vcs.is_empty() {
        return err(StatusCode::NOT_FOUND, "no vCenter exports in this folder yet");
    }
    let mut items: Vec<PathBuf> = vcs.iter().flat_map(|v| files::latest_files(v)).collect();
    if let Some(s) = files::latest_run_summary(&dir) {
        items.push(s);
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H.%M.%S");
    let prefix = format!("veat-collector-latest_{stamp}");
    Ok(zip_response(prefix.clone(), dir, items, prefix))
}

// ------------------------------------------------------------------ uploads

struct Upload {
    filename: String,
    bytes: Vec<u8>,
}

async fn read_multipart(mut m: Multipart, max_total: usize) -> R<(HashMap<String, Upload>, HashMap<String, String>)> {
    let mut files = HashMap::new();
    let mut fields = HashMap::new();
    let mut total = 0usize;
    while let Some(mut f) = m.next_field().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("upload failed: {e}")))? {
        let name = f.name().unwrap_or("").to_string();
        let filename = f.file_name().map(String::from);
        let mut bytes = Vec::new();
        while let Some(c) = f.chunk().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("upload failed: {e}")))? {
            total += c.len();
            if total > max_total {
                return err(StatusCode::PAYLOAD_TOO_LARGE, format!("the upload is larger than {} MB", max_total / 1024 / 1024));
            }
            bytes.extend_from_slice(&c);
        }
        match filename {
            Some(filename) => {
                files.insert(name, Upload { filename, bytes });
            }
            None => {
                fields.insert(name, String::from_utf8_lossy(&bytes).to_string());
            }
        }
    }
    Ok((files, fields))
}

fn truthy(v: Option<&String>) -> bool {
    matches!(v.map(|s| s.as_str()), Some("1" | "true" | "on" | "yes"))
}

/// Records what each list without a recorded source holds (lists uploaded before 1.9.0):
/// the source of the schedules that use it, else of its last collection or test, else a
/// guess from the user names (all `…@System` = Cloud Director).
pub(crate) fn record_list_sources(app: &App) {
    for name in store::unrecorded_lists(&app.cfg) {
        let from_schedules = app.schedules.sources_for_input(&name);
        let source = if let Some((_, s)) = from_schedules.iter().find(|(_, s)| s != "vcenter").or(from_schedules.first()) {
            store::source_name(s).unwrap_or("vcenter").to_string()
        } else if let Some(s) = app
            .runs
            .list()
            .into_iter()
            .filter(|r| r.input == name && (r.kind == "collect" || r.kind == "check"))
            .find_map(|r| r.options.get("source").and_then(|v| v.as_str()).and_then(|s| store::source_name(s).ok()))
        {
            s.to_string()
        } else {
            store::guess_source(&app.cfg, &name).to_string()
        };
        let _ = store::set_list_source(&app.cfg, &name, &source);
    }
}

async fn inputs(State(app): State<S>) -> Json<Value> {
    record_list_sources(&app);
    Json(json!(store::inputs(&app.cfg)))
}

/// Schedules that use the list `name` with another source than `source` (they would stop
/// working), with the source they use.
fn schedules_with_other_source(app: &App, name: &str, source: &str) -> Vec<(String, String)> {
    app.schedules.sources_for_input(name).into_iter().filter(|(_, s)| s != source).collect()
}

fn schedule_names(v: &[(String, String)]) -> String {
    v.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")
}

async fn upload_input(State(app): State<S>, m: Multipart) -> R<Json<Value>> {
    let (files, fields) = read_multipart(m, 2 * 1024 * 1024).await?;
    let f = files.get("file").ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "choose a CSV file".into()))?;
    let name = fields.get("name").filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| f.filename.clone());
    let source = store::source_name(fields.get("source").map(String::as_str).unwrap_or("")).map_err(|e| ApiError(StatusCode::BAD_REQUEST, e.to_string()))?;
    let replace = truthy(fields.get("replace"));
    if replace {
        let other = schedules_with_other_source(&app, &name, source);
        if !other.is_empty() {
            return err(StatusCode::CONFLICT, format!("schedule(s) {} use '{name}' for {}: change or delete them first", schedule_names(&other), store::source_label(&other[0].1)));
        }
    }
    Ok(Json(json!(store::save_input(&app.cfg, &name, &f.bytes, replace, source)?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceReq {
    source: String,
}

/// Changes what a list holds (vCenter Servers, Cloud Director sites or VCF Operations).
async fn set_input_source(State(app): State<S>, UrlPath(name): UrlPath<String>, Json(q): Json<SourceReq>) -> R<Json<Value>> {
    store::named(&app.cfg.inputs(), &name, "csv").map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    let source = store::source_name(&q.source).map_err(|e| ApiError(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Some(r) = app.runs.list().into_iter().find(|r| r.active() && r.input == name) {
        return err(StatusCode::CONFLICT, format!("run {} is using this list right now", r.id));
    }
    let other = schedules_with_other_source(&app, &name, source);
    if !other.is_empty() {
        return err(StatusCode::CONFLICT, format!("schedule(s) {} use this list as it is: change or delete them first", schedule_names(&other)));
    }
    store::set_list_source(&app.cfg, &name, source)?;
    Ok(Json(json!({"name": name, "source": source})))
}

async fn preview_input(State(app): State<S>, UrlPath(name): UrlPath<String>) -> R<Json<Value>> {
    let (rows, warnings) = store::preview_input(&app.cfg, &name).map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(Json(json!({"name": name, "rows": rows, "warnings": warnings})))
}

async fn delete_input(State(app): State<S>, UrlPath(name): UrlPath<String>) -> R<Json<Value>> {
    let p = store::named(&app.cfg.inputs(), &name, "csv").map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    if let Some(r) = app.runs.list().into_iter().find(|r| r.active() && r.input == name) {
        return err(StatusCode::CONFLICT, format!("run {} is using this list right now", r.id));
    }
    let used = app.schedules.using_file(Some(&name), None);
    if !used.is_empty() {
        return err(StatusCode::CONFLICT, format!("schedule(s) {} use this list: change or delete them first", used.join(", ")));
    }
    std::fs::remove_file(p)?;
    store::forget_list_source(&app.cfg, &name);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct TemplateQ {
    #[serde(default)]
    source: String,
}

async fn template(Query(q): Query<TemplateQ>) -> Response {
    let api_tpl = crate::collect::Source::from_key(&q.source).and_then(crate::api::meta).map(|m| (format!("{}-template.csv", m.source.key()), m.template));
    let (name, body): (String, &str) = match (q.source.as_str(), api_tpl) {
        ("vcd", _) => ("vcd-template.csv".into(), crate::input::VCD_TEMPLATE),
        ("vcfops", _) => ("vcfops-template.csv".into(), crate::input::VCFOPS_TEMPLATE),
        (_, Some((n, b))) => (n, b),
        _ => ("vcenters-template.csv".into(), crate::input::TEMPLATE),
    };
    Response::builder()
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, attachment(&name))
        .body(Body::from(body))
        .unwrap()
}

// ------------------------------------------------------------------ logs (run summaries)

async fn logs(State(app): State<S>) -> R<Json<Value>> {
    let root = app.cfg.exports();
    let list = tokio::task::spawn_blocking(move || files::run_summaries(&root)).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let size: u64 = list.iter().map(|s| s.size).sum();
    Ok(Json(json!({"summaries": list, "size": size})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteLogsReq {
    /// One summary (path relative to Exports) ...
    #[serde(default)]
    path: String,
    /// ... or every summary.
    #[serde(default)]
    all: bool,
}

/// Deletes one run summary CSV, or all of them. Exports and debug logs are not touched.
async fn delete_logs(State(app): State<S>, Json(q): Json<DeleteLogsReq>) -> R<Json<Value>> {
    let root = app.cfg.exports();
    let targets: Vec<PathBuf> = if q.all {
        let r = root.clone();
        tokio::task::spawn_blocking(move || files::run_summaries(&r)).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?.into_iter().map(|s| root.join(s.path)).collect()
    } else {
        let p = resolve(&app, &q.path)?;
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !p.is_file() || !files::is_run_summary(&name) {
            return err(StatusCode::BAD_REQUEST, "not a collector summary");
        }
        vec![p]
    };
    let mut deleted = Vec::new();
    for p in targets {
        std::fs::remove_file(&p).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, denied(&p, e)))?;
        deleted.push(files::rel_of(&root, &p));
    }
    Ok(Json(json!({"deleted": deleted})))
}

async fn ca_list(State(app): State<S>) -> Json<Value> {
    Json(json!(store::ca_list(&app.cfg)))
}

async fn upload_ca(State(app): State<S>, m: Multipart) -> R<Json<Value>> {
    let (files, fields) = read_multipart(m, 2 * 1024 * 1024).await?;
    let f = files.get("file").ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "choose a PEM file".into()))?;
    let name = fields.get("name").filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| f.filename.clone());
    Ok(Json(json!(store::save_ca(&app.cfg, &name, &f.bytes)?)))
}

async fn delete_ca(State(app): State<S>, UrlPath(name): UrlPath<String>) -> R<Json<Value>> {
    let p = store::named(&app.cfg.ca(), &name, "pem").map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    let used = app.schedules.using_file(None, Some(&name));
    if !used.is_empty() {
        return err(StatusCode::CONFLICT, format!("schedule(s) {} use this CA bundle: change or delete them first", used.join(", ")));
    }
    let dests: Vec<String> = crate::cloud::load(&app.cfg.destinations())?.into_iter().filter(|d| d.ca.iter().any(|c| c == &name)).map(|d| d.name).collect();
    if !dests.is_empty() {
        return err(StatusCode::CONFLICT, format!("upload destination(s) {} use this CA bundle: change them first", dests.join(", ")));
    }
    std::fs::remove_file(p)?;
    Ok(Json(json!({"ok": true})))
}

async fn anon(State(app): State<S>) -> Json<Value> {
    Json(json!({"key": store::key_info(&app.cfg), "maps": store::maps(&app.cfg)}))
}

async fn anon_key(State(app): State<S>) -> R<Json<Value>> {
    if app.runs.active_collect().is_some() {
        return err(StatusCode::CONFLICT, "a collection is running: wait until it finishes");
    }
    Ok(Json(json!(store::ensure_key(&app.cfg, true)?)))
}

async fn anon_key_upload(State(app): State<S>, m: Multipart) -> R<Json<Value>> {
    if app.runs.active_collect().is_some() {
        return err(StatusCode::CONFLICT, "a collection is running: wait until it finishes");
    }
    let (files, _) = read_multipart(m, 64 * 1024).await?;
    let f = files.get("file").ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "choose the key file".into()))?;
    Ok(Json(json!(store::upload_key(&app.cfg, &f.bytes)?)))
}

async fn download_map(State(app): State<S>, UrlPath(name): UrlPath<String>) -> R<Response> {
    let p = store::named(&app.cfg.maps(), &name, "csv").map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    send_file(&p, &format!("anonymization-map_{name}")).await
}

async fn delete_map(State(app): State<S>, UrlPath(name): UrlPath<String>) -> R<Json<Value>> {
    let p = store::named(&app.cfg.maps(), &name, "csv").map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    std::fs::remove_file(p)?;
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------ runs

#[derive(Deserialize)]
struct RunsQ {
    #[serde(default)]
    active: Option<String>,
}

async fn list_runs(State(app): State<S>, Query(q): Query<RunsQ>) -> Json<Value> {
    let mut v = app.runs.list();
    if matches!(q.active.as_deref(), Some("1" | "true" | "yes")) {
        v.retain(|r| r.active());
    }
    Json(json!(v))
}

async fn export_list(State(app): State<S>) -> R<Json<Value>> {
    let root = app.cfg.exports();
    let v = tokio::task::spawn_blocking(move || files::all_exports(&root)).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!(v)))
}

#[derive(Deserialize)]
struct StartReq {
    kind: String,
    options: Value,
}

async fn start_run(State(app): State<S>, Json(b): Json<StartReq>) -> R<Json<Value>> {
    let id = app.runs.start(&b.kind, b.options).map_err(|e| {
        let m = format!("{e:#}");
        ApiError(if m.contains("still running") { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST }, m)
    })?;
    Ok(Json(json!({"id": id})))
}

async fn get_run(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    let r = app.runs.get(&id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such run".into()))?;
    Ok(Json(json!(r)))
}

#[derive(Deserialize)]
struct LogQ {
    #[serde(default)]
    after: usize,
    #[serde(default)]
    limit: Option<usize>,
}

async fn run_log(State(app): State<S>, UrlPath(id): UrlPath<String>, Query(q): Query<LogQ>) -> R<Json<Value>> {
    if app.runs.get(&id).is_none() {
        return err(StatusCode::NOT_FOUND, "no such run");
    }
    let lines = app.runs.log(&id, q.after, q.limit.unwrap_or(2000).min(10_000));
    Ok(Json(json!({"after": q.after, "lines": lines})))
}

async fn cancel_run(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    app.runs.cancel(&id)?;
    Ok(Json(json!({"ok": true})))
}

async fn delete_run(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    app.runs.delete(&id)?;
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------ tools

async fn compare(State(app): State<S>, mut m: Multipart) -> R<Json<Value>> {
    let tmp = app.cfg.tmp().join(format!("compare-{}.xlsx", store::hex(&random_bytes::<8>())));
    let mut collector = String::new();
    let mut values = false;
    let mut got_file = false;
    let mut upload_name = String::new();
    let res: R<()> = async {
        while let Some(mut f) = m.next_field().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("upload failed: {e}")))? {
            match f.name().unwrap_or("") {
                "reference" => {
                    upload_name = f.file_name().unwrap_or("reference.xlsx").to_string();
                    use tokio::io::AsyncWriteExt;
                    let mut out = tokio::fs::File::create(&tmp).await?;
                    while let Some(c) = f.chunk().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("upload failed: {e}")))? {
                        out.write_all(&c).await?;
                    }
                    out.flush().await?;
                    got_file = true;
                }
                "collector" => collector = f.text().await.unwrap_or_default(),
                "values" => values = matches!(f.text().await.unwrap_or_default().as_str(), "1" | "true" | "on"),
                _ => {}
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if !got_file {
        return err(StatusCode::BAD_REQUEST, "choose the reference export (.xlsx)");
    }
    let col = match resolve(&app, &collector) {
        Ok(p) if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("xlsx") => p,
        _ => {
            let _ = std::fs::remove_file(&tmp);
            return err(StatusCode::BAD_REQUEST, "choose a collector export (.xlsx) to compare with");
        }
    };
    let named = app.cfg.tmp().join(format!("{}-{}", store::hex(&random_bytes::<4>()), store::safe_name(&upload_name, "xlsx").unwrap_or_else(|_| "reference.xlsx".into())));
    let _ = std::fs::rename(&tmp, &named);
    let r = runs::compare(&app.exe, &named, &col, values).await;
    let _ = std::fs::remove_file(&named);
    let (code, report) = r?;
    Ok(Json(json!({
        "exit_code": code,
        "identical": code == 0,
        "report": report,
        "reference": upload_name,
        "collector": files::rel_of(&app.cfg.exports(), &col),
    })))
}

async fn layout() -> Json<Value> {
    let ph = |s: &str| vec![s.to_string()];
    let d = schema::Dynamic {
        vm_fields: ph("<custom attributes>"),
        host_fields: ph("<custom attributes>"),
        cluster_fields: ph("<custom attributes>"),
        datastore_fields: ph("<custom attributes>"),
        vm_tags: ph("<tag categories>"),
        host_tags: ph("<tag categories>"),
        cluster_tags: ph("<tag categories>"),
        rp_tags: ph("<tag categories>"),
        datastore_tags: ph("<tag categories>"),
        dvs_tags: ph("<tag categories>"),
        dvpg_tags: ph("<tag categories>"),
    };
    let mut sheets: Vec<Value> = schema::ALL.iter().map(|s| json!({"sheet": s.name(), "columns": schema::headers(*s, &d)})).collect();
    let at = sheets.iter().position(|x| x["sheet"] == "vHealth").unwrap_or(sheets.len());
    let deep: Vec<Value> = crate::deep::layout().into_iter().map(|b| json!({"sheet": b.name, "columns": b.headers})).collect();
    sheets.splice(at..at, deep);
    let vcd: Vec<Value> = crate::vcd::sheets::layout().into_iter().map(|(n, h)| json!({"sheet": n, "columns": h})).collect();
    let vcfops: Vec<Value> = crate::vcfops::sheets::layout().into_iter().map(|(n, h)| json!({"sheet": n, "columns": h})).collect();
    let api: serde_json::Map<String, Value> = crate::api::METAS
        .iter()
        .map(|m| (m.source.key().to_string(), Value::Array(crate::api::layout(m.source).into_iter().map(|(n, h)| json!({"sheet": n, "columns": h})).collect())))
        .collect();
    Json(json!({"product": schema::PRODUCT, "sheets": sheets, "vcd_sheets": vcd, "vcfops_sheets": vcfops, "api_sheets": api}))
}

// ------------------------------------------------------------------ web certificate

async fn upload_tls(State(app): State<S>, m: Multipart) -> R<Json<Value>> {
    let (files, _) = read_multipart(m, 2 * 1024 * 1024).await?;
    let (Some(c), Some(k)) = (files.get("cert"), files.get("key")) else {
        return err(StatusCode::BAD_REQUEST, "choose both the certificate (PEM, with its chain) and the private key (PEM)");
    };
    let info = tlscert::validate_pair(&c.bytes, &k.bytes)?;
    tlscert::install(&app.cfg, &c.bytes, &k.bytes)?;
    app.tls
        .reload_from_pem_file(&app.cfg.tls_cert, &app.cfg.tls_key)
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("certificate stored but not loaded: {e}")))?;
    Ok(Json(json!(info)))
}

#[derive(Deserialize)]
struct SelfSignedReq {
    #[serde(default)]
    names: Vec<String>,
}

async fn self_signed(State(app): State<S>, Json(b): Json<SelfSignedReq>) -> R<Json<Value>> {
    if b.names.len() > 20 {
        return err(StatusCode::BAD_REQUEST, "20 extra names at most");
    }
    let (_, info) = tlscert::ensure(&app.cfg, true, &b.names)?;
    app.tls
        .reload_from_pem_file(&app.cfg.tls_cert, &app.cfg.tls_key)
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("certificate stored but not loaded: {e}")))?;
    Ok(Json(json!(info)))
}

// ---------------------------------------------------------------- upload destinations

fn save_destinations(app: &App, list: &[crate::cloud::Destination]) -> R<()> {
    let body = serde_json::to_vec_pretty(&json!({"destinations": list})).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    config::write_private(&app.cfg.destinations(), &body, 0o600, &app.cfg.data)?;
    Ok(())
}

/// Destination form: secrets may be left empty on an update to keep the stored ones.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DestReq {
    name: String,
    kind: String,
    folder: String,
    #[serde(default)]
    proxy: String,
    #[serde(default)]
    ca: Vec<String>,
    #[serde(default)]
    box_client_id: String,
    #[serde(default)]
    box_client_secret: String,
    #[serde(default)]
    box_subject_type: String,
    #[serde(default)]
    box_subject_id: String,
    /// The service account key file's text.
    #[serde(default)]
    google_key: String,
}

fn apply(app: &App, d: &mut crate::cloud::Destination, b: DestReq) -> R<()> {
    if d.kind.is_empty() || d.kind != b.kind {
        // a new destination, or its type changed: every secret must come with the form
        d.box_client_secret.clear();
        d.google_key = None;
    }
    d.name = b.name;
    d.kind = b.kind;
    d.folder = b.folder;
    d.proxy = b.proxy;
    for c in &b.ca {
        store::named(&app.cfg.ca(), c, "pem").map_err(|_| ApiError(StatusCode::BAD_REQUEST, format!("CA bundle '{c}' does not exist")))?;
    }
    d.ca = b.ca;
    d.box_client_id = b.box_client_id;
    if !b.box_client_secret.trim().is_empty() {
        d.box_client_secret = b.box_client_secret;
    }
    d.box_subject_type = b.box_subject_type;
    d.box_subject_id = b.box_subject_id;
    if !b.google_key.trim().is_empty() {
        if b.google_key.len() > 64 * 1024 {
            return err(StatusCode::BAD_REQUEST, "the key file is too large");
        }
        let v: Value = serde_json::from_str(&b.google_key).map_err(|_| ApiError(StatusCode::BAD_REQUEST, "the key file is not JSON: download a JSON key for the service account".into()))?;
        d.google_key = Some(v);
    }
    d.validate()?;
    d.last_test = None;
    Ok(())
}

async fn dest_list(State(app): State<S>) -> R<Json<Value>> {
    let list = crate::cloud::load(&app.cfg.destinations())?;
    Ok(Json(json!(list.iter().map(|d| {
        let mut v = d.public();
        v["schedules"] = json!(app.schedules.using_destination(&d.id));
        v
    }).collect::<Vec<_>>())))
}

async fn dest_create(State(app): State<S>, Json(b): Json<DestReq>) -> R<Json<Value>> {
    let _g = app.dest_lock.lock().await;
    let mut list = crate::cloud::load(&app.cfg.destinations())?;
    let mut d = crate::cloud::Destination::default();
    apply(&app, &mut d, b)?;
    if list.iter().any(|x| x.name.eq_ignore_ascii_case(&d.name)) {
        return err(StatusCode::CONFLICT, format!("a destination named '{}' already exists", d.name));
    }
    if list.len() >= 50 {
        return err(StatusCode::BAD_REQUEST, "at most 50 destinations");
    }
    d.id = format!("d-{}", store::hex(&random_bytes::<5>()));
    d.created = chrono::Utc::now().timestamp();
    let id = d.id.clone();
    list.push(d);
    save_destinations(&app, &list)?;
    Ok(Json(json!({"id": id})))
}

async fn dest_update(State(app): State<S>, UrlPath(id): UrlPath<String>, Json(b): Json<DestReq>) -> R<Json<Value>> {
    let _g = app.dest_lock.lock().await;
    let mut list = crate::cloud::load(&app.cfg.destinations())?;
    if list.iter().any(|x| x.id != id && x.name.eq_ignore_ascii_case(b.name.trim())) {
        return err(StatusCode::CONFLICT, format!("a destination named '{}' already exists", b.name.trim()));
    }
    let d = list.iter_mut().find(|x| x.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such destination".into()))?;
    let mut nd = d.clone();
    apply(&app, &mut nd, b)?;
    *d = nd;
    save_destinations(&app, &list)?;
    Ok(Json(json!({"ok": true})))
}

async fn dest_delete(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    let _g = app.dest_lock.lock().await;
    let mut list = crate::cloud::load(&app.cfg.destinations())?;
    let used = app.schedules.using_destination(&id);
    if !used.is_empty() {
        return err(StatusCode::CONFLICT, format!("schedule(s) {} upload here: change or delete them first", used.join(", ")));
    }
    if let Some(r) = app.runs.list().into_iter().find(|r| r.active() && r.options.to_string().contains(&format!("\"{id}\""))) {
        return err(StatusCode::CONFLICT, format!("run {} is uploading here right now", r.id));
    }
    let n = list.len();
    list.retain(|d| d.id != id);
    if list.len() == n {
        return err(StatusCode::NOT_FOUND, "no such destination");
    }
    save_destinations(&app, &list)?;
    Ok(Json(json!({"ok": true})))
}

async fn dest_test(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    let list = crate::cloud::load(&app.cfg.destinations())?;
    let d = list.iter().find(|x| x.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such destination".into()))?.clone();
    let u = crate::cloud::Uploader::new(&d, &app.cfg.ca())?;
    let res = tokio::time::timeout(std::time::Duration::from_secs(90), u.test()).await.unwrap_or_else(|_| Err(anyhow::anyhow!("no answer within 90 seconds")));
    let t = crate::cloud::TestResult { at: chrono::Utc::now().timestamp(), ok: res.is_ok(), message: match &res { Ok(m) => m.clone(), Err(e) => format!("{e:#}") } };
    {
        let _g = app.dest_lock.lock().await;
        let mut list = crate::cloud::load(&app.cfg.destinations())?;
        if let Some(x) = list.iter_mut().find(|x| x.id == id) {
            x.last_test = Some(t.clone());
            save_destinations(&app, &list)?;
        }
    }
    Ok(Json(json!(t)))
}

// ---------------------------------------------------------------- schedules

async fn sched_list(State(app): State<S>) -> Json<Value> {
    Json(json!({"schedules": app.schedules.view(), "server_zone": chrono::Local::now().format("UTC%:z").to_string()}))
}

async fn sched_create(State(app): State<S>, Json(b): Json<super::schedule::Schedule>) -> R<Json<Value>> {
    let id = app.schedules.create(b)?;
    Ok(Json(json!({"id": id})))
}

async fn sched_update(State(app): State<S>, UrlPath(id): UrlPath<String>, Json(b): Json<super::schedule::Schedule>) -> R<Json<Value>> {
    app.schedules.update(&id, b).map_err(|e| {
        let m = format!("{e:#}");
        ApiError(if m == "no such schedule" { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST }, m)
    })?;
    Ok(Json(json!({"ok": true})))
}

async fn sched_delete(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    app.schedules.delete(&id).map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct EnableReq {
    enabled: bool,
}

async fn sched_enable(State(app): State<S>, UrlPath(id): UrlPath<String>, Json(b): Json<EnableReq>) -> R<Json<Value>> {
    app.schedules.set_enabled(&id, b.enabled).map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(Json(json!({"ok": true})))
}

async fn sched_run(State(app): State<S>, UrlPath(id): UrlPath<String>) -> R<Json<Value>> {
    if app.schedules.get(&id).is_none() {
        return err(StatusCode::NOT_FOUND, "no such schedule");
    }
    let run = app.schedules.fire(&id, 0).map_err(|e| {
        let m = format!("{e:#}");
        ApiError(if m.contains("still running") { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST }, m)
    })?;
    Ok(Json(json!({"id": run})))
}

/// Next run times of a schedule being edited (not saved).
#[derive(Deserialize)]
struct PreviewReq {
    frequency: String,
    time: String,
    #[serde(default)]
    weekdays: Vec<u32>,
    #[serde(default)]
    monthday: i32,
    timezone: String,
}

async fn sched_preview(Json(b): Json<PreviewReq>) -> R<Json<Value>> {
    let mut s: super::schedule::Schedule = serde_json::from_value(json!({
        "name": "preview", "frequency": b.frequency, "time": b.time, "weekdays": b.weekdays, "monthday": b.monthday,
        "timezone": b.timezone, "options": {"input": ""}
    }))
    .map_err(|e| ApiError(StatusCode::BAD_REQUEST, e.to_string()))?;
    if chrono::NaiveTime::parse_from_str(s.time.trim(), "%H:%M").is_err() {
        return err(StatusCode::BAD_REQUEST, "the time must be HH:MM (24-hour), e.g. 02:00");
    }
    crate::util::parse_zone(&s.timezone)?;
    s.weekdays.sort();
    s.weekdays.dedup();
    let next = super::schedule::next_runs(&s, chrono::Utc::now(), 3);
    Ok(Json(json!({"describe": s.describe(), "next": next.iter().map(|t| json!({"at": t.timestamp(), "label": super::schedule::label(&s, *t)})).collect::<Vec<_>>()})))
}
