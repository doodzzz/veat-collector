//! VCF Operations as a data source (`collect --source vcfops`, VCF 9.1 and later).
//!
//! One VCF Operations account reads the fleet through the VCF Operations API (`/suite-api`):
//! the VCF integrations (instances and their domains), the fleet certificate and password
//! management, the password policies and their compliance. A token exchange
//! (`/api/auth/token/exchange`) then opens the Fleet Lifecycle service of the VCF management
//! services for the deployed components, their nodes and versions, the VCF instances (SDDC
//! lifecycle) and the release versions. Only reads: GET, plus the POST queries the API offers
//! for listing (certificates, passwords, policies, resources), the token acquire, exchange and
//! release. Password values and private keys are never asked for.

pub mod fetch;
pub mod sheets;

use crate::collect::{Opts, Outcome};
use crate::events::{self, or_cancel};
use crate::input::Target;
use crate::log::Log;
use crate::vcd::Got;
use crate::vim;
use crate::writer::Book;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Oldest VCF Operations release with the fleet certificate, password and management services APIs.
pub const MIN_VERSION: (u32, u32) = (9, 1);
/// Page size of the VCF Operations list queries.
pub const PAGE: usize = 200;
/// Page size of the Fleet Lifecycle lists (its maximum).
pub const FLEET_PAGE: usize = 100;

/// Splits `SOURCE\user` into (auth source, user name); a plain name signs in to the default
/// (local) source.
pub fn auth_source(user: &str) -> (Option<&str>, &str) {
    match user.split_once('\\') {
        Some((s, u)) if !s.trim().is_empty() && !u.is_empty() => (Some(s.trim()), u),
        _ => (None, user),
    }
}

/// "9.1.0.0" from `/api/versions/current`.
pub fn version_text(v: &Value) -> String {
    let n = |k: &str| v.get(k).and_then(|x| x.as_i64());
    match (n("major"), n("minor")) {
        (Some(a), Some(b)) => {
            let mut s = format!("{a}.{b}.{}", n("minorMinor").unwrap_or(0));
            if let Some(p) = n("patch") {
                s.push_str(&format!(".{p}"));
            }
            s
        }
        _ => String::new(),
    }
}

/// HTTP client for a management service: the collector's TLS settings plus the certificate
/// chain VCF Operations hands over for that service (VCF Operations itself was verified).
fn service_http(host: &str, port: u16, o: &Opts, chain: &[String]) -> Result<reqwest::Client> {
    vim::build_http_with(host, port, None, &o.tls, o.timeout, chain)
}

pub struct Ops {
    http: reqwest::Client,
    /// https://host[:port]/suite-api
    base: String,
    token: String,
    pub version: (u32, u32),
    pub version_text: String,
    pub log: Arc<Log>,
    pub calls: AtomicU64,
    pub bytes: AtomicU64,
    /// What the account could not read (reported once as a warning).
    pub denied: Mutex<Vec<String>>,
}

impl Ops {
    pub fn base_for(t: &Target) -> String {
        if t.port == 443 { format!("https://{}/suite-api", t.host()) } else { format!("https://{}:{}/suite-api", t.host(), t.port) }
    }

    /// `POST /api/auth/token/acquire`, then the version check.
    pub async fn login(http: &reqwest::Client, base: &str, user: &str, pass: &str, log: Arc<Log>) -> Result<(Ops, Value)> {
        let (host, port) = {
            let h = base.trim_start_matches("https://").split('/').next().unwrap_or("");
            match h.rsplit_once(':') {
                Some((a, p)) if p.chars().all(|c| c.is_ascii_digit()) => (a.to_string(), p.parse().unwrap_or(443)),
                _ => (h.to_string(), 443u16),
            }
        };
        let (source, name) = auth_source(user);
        let mut body = json!({"username": name, "password": pass});
        if let Some(s) = source {
            body["authSource"] = json!(s);
        }
        let r = http
            .post(format!("{base}/api/auth/token/acquire"))
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("cannot reach VCF Operations: {}", explain(&e, &host, port)))?;
        let st = r.status().as_u16();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        match st {
            200..=299 => {}
            401 => bail!("login failed for {user}: wrong user name or password (an account of another auth source signs in as SOURCE\\user)"),
            403 => bail!("login refused for {user}: the account may not use the VCF Operations API"),
            404 => bail!("{base}/api/auth/token/acquire answered HTTP 404: this does not look like VCF Operations (is this list meant for vCenter or Cloud Director?)"),
            _ => bail!("login failed for {user}: HTTP {st} {}", v.get("message").and_then(|m| m.as_str()).unwrap_or("")),
        }
        let token = v.get("token").and_then(|t| t.as_str()).map(String::from).ok_or_else(|| anyhow!("login answered without a token: this does not look like VCF Operations"))?;
        let mut ops = Ops {
            http: http.clone(),
            base: base.to_string(),
            token,
            version: (0, 0),
            version_text: String::new(),
            log,
            calls: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            denied: Mutex::new(Vec::new()),
        };
        let ver = match ops.get("/api/versions/current").await {
            Got::Ok(v) => v,
            _ => {
                ops.logout().await;
                bail!("{base}/api/versions/current did not answer: this does not look like VCF Operations");
            }
        };
        ops.version_text = version_text(&ver);
        let n = |k: &str| ver.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        ops.version = (n("major"), n("minor"));
        if ops.version < MIN_VERSION {
            ops.logout().await;
            bail!(
                "VCF Operations {} is older than {}.{}: the VCF Operations source needs {}.{} or later (fleet certificate, password and management services APIs)",
                ops.version_text, MIN_VERSION.0, MIN_VERSION.1, MIN_VERSION.0, MIN_VERSION.1
            );
        }
        let mut out = v;
        out["version"] = ver;
        Ok((ops, out))
    }

    pub async fn logout(&self) {
        let _ = self.http.post(format!("{}/api/auth/token/release", self.base)).header("Authorization", format!("OpsToken {}", self.token)).header("Accept", "application/json").send().await;
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Got {
        let mut last = String::new();
        for attempt in 0..3u32 {
            if events::cancelled() {
                return Got::Failed("cancelled".into());
            }
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
            }
            let mut rq = self.http.request(method.clone(), format!("{}{path}", self.base)).header("Authorization", format!("OpsToken {}", self.token)).header("Accept", "application/json");
            if let Some(b) = body {
                rq = rq.json(b);
            }
            self.calls.fetch_add(1, Ordering::Relaxed);
            let r = match rq.send().await {
                Ok(r) => r,
                Err(e) => {
                    last = e.to_string();
                    continue;
                }
            };
            let st = r.status().as_u16();
            let bytes = r.bytes().await.unwrap_or_default();
            self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            match st {
                200..=299 => return Got::Ok(if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) }),
                404 | 405 | 501 => return Got::Missing,
                401 | 403 => {
                    self.log.debug(format!("{method} {path}: HTTP {st}"));
                    return Got::Denied(st);
                }
                429 | 502 | 503 | 504 => last = format!("HTTP {st}"),
                _ => return Got::Failed(format!("HTTP {st} {}", err_message(&bytes)).trim().to_string()),
            }
        }
        Got::Failed(last)
    }

    pub async fn get(&self, path: &str) -> Got {
        self.send(reqwest::Method::GET, path, None).await
    }

    /// A read that logs problems and gives `None` for anything but success.
    pub async fn value(&self, what: &str, path: &str, body: Option<&Value>) -> Option<Value> {
        let m = if body.is_some() { reqwest::Method::POST } else { reqwest::Method::GET };
        let got = self.send(m, path, body).await;
        self.keep(what, path, got)
    }

    fn keep(&self, what: &str, path: &str, got: Got) -> Option<Value> {
        match got {
            Got::Ok(v) => Some(v),
            Got::Missing => {
                self.log.debug(format!("{what}: not available ({path})"));
                None
            }
            Got::Denied(_) => {
                self.denied(what);
                None
            }
            Got::Failed(e) => {
                self.log.warn(format!("{what}: {e} ({path})"));
                None
            }
        }
    }

    pub fn denied(&self, what: &str) {
        let mut d = self.denied.lock().expect("lock");
        if !d.iter().any(|x| x == what) {
            d.push(what.to_string());
        }
    }

    /// Every page of a POST query (0-based `page`, `pageInfo.totalCount`), items under `key`.
    pub async fn query(&self, what: &str, path: &str, body: &Value, key: &str) -> Option<Vec<Value>> {
        let mut out = Vec::new();
        let sep = if path.contains('?') { '&' } else { '?' };
        for page in 0..10_000usize {
            let p = format!("{path}{sep}page={page}&pageSize={PAGE}");
            let v = self.value(what, &p, Some(body)).await;
            let Some(v) = v else {
                return if page == 0 { None } else { Some(out) };
            };
            let items = v.get(key).and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let n = items.len();
            out.extend(items);
            let total = v.pointer("/pageInfo/totalCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            if n == 0 || out.len() >= total {
                break;
            }
        }
        Some(out)
    }

    /// `POST /api/auth/token/exchange`: a JWT for the given management services and their addresses.
    pub async fn exchange(&self, keys: &[String]) -> Option<(String, Vec<Value>)> {
        let v = self.value("token exchange for the management services", "/api/auth/token/exchange?includeServiceDetails=true", Some(&json!({"serviceKeys": keys}))).await?;
        let jwt = v.get("jwtToken").and_then(|x| x.as_str())?.to_string();
        let services = v.get("services").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        Some((jwt, services))
    }
}

/// The collector's explanation of a connection error, worded for VCF Operations.
pub fn explain(e: &reqwest::Error, host: &str, port: u16) -> String {
    vim::explain_http_error(e, host, port)
        .replace(&format!("Download the vCenter root CA (https://{host}/certs/download.zip), pass it"), "Pass the CA that signed its certificate")
        .replace("add the vCenter IP address", "add its IP address")
        .replace(", or raise --timeout for very large vCenters", ", or raise --timeout")
        .replace("vCenter restart", "restart")
}

/// The message of an error answer: VCF Operations `{message}`, Fleet Lifecycle
/// `{message: {defaultMessage}, detail}` (the detail often names the cause).
fn err_message(bytes: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return String::new() };
    let msg = v.get("message").and_then(|m| m.as_str().map(String::from).or_else(|| m.get("defaultMessage").and_then(|d| d.as_str()).map(String::from))).unwrap_or_default();
    let detail = v.get("detail").and_then(|d| d.as_str()).unwrap_or("").trim().to_string();
    match (msg.is_empty(), detail.is_empty()) {
        (_, true) => msg,
        (true, false) => detail,
        (false, false) if detail.contains(msg.trim_end_matches('.')) => detail,
        (false, false) => format!("{msg} ({detail})"),
    }
}

#[cfg(test)]
pub fn err_message_for_test(b: &[u8]) -> String {
    err_message(b)
}

/// A management service (Fleet Lifecycle) reached with the exchanged JWT.
pub struct Service {
    http: reqwest::Client,
    /// https://address:port/basePath
    pub base: String,
    jwt: String,
    host: String,
    port: u16,
    pub calls: AtomicU64,
    pub bytes: AtomicU64,
}

impl Service {
    pub fn new(details: &Value, jwt: String, o: &Opts) -> Result<Service> {
        let addr = details.get("address").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("no address"))?;
        let port = details.get("port").and_then(|x| x.as_u64()).filter(|p| *p > 0 && *p < 65536).unwrap_or(443) as u16;
        let base_path = details.get("basePath").and_then(|x| x.as_str()).unwrap_or("").trim_end_matches('/');
        let host = if addr.contains(':') && !addr.starts_with('[') { format!("[{addr}]") } else { addr.to_string() };
        let chain: Vec<String> = details.get("certificates").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default();
        let base_path = if base_path.is_empty() || base_path.starts_with('/') { base_path.to_string() } else { format!("/{base_path}") };
        let base = if port == 443 { format!("https://{host}{base_path}") } else { format!("https://{host}:{port}{base_path}") };
        Ok(Service { http: service_http(addr, port, o, &chain)?, base, jwt, host: addr.to_string(), port, calls: AtomicU64::new(0), bytes: AtomicU64::new(0) })
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Got {
        let mut last = String::new();
        for attempt in 0..3u32 {
            if events::cancelled() {
                return Got::Failed("cancelled".into());
            }
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
            }
            let mut rq = self.http.request(method.clone(), format!("{}{path}", self.base)).bearer_auth(&self.jwt).header("Accept", "application/json");
            if let Some(b) = body {
                rq = rq.json(b);
            }
            self.calls.fetch_add(1, Ordering::Relaxed);
            let r = match rq.send().await {
                Ok(r) => r,
                Err(e) => {
                    last = explain(&e, &self.host, self.port);
                    continue;
                }
            };
            let st = r.status().as_u16();
            let bytes = r.bytes().await.unwrap_or_default();
            self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            match st {
                200..=299 => return Got::Ok(if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) }),
                404 | 405 | 501 => return Got::Missing,
                401 | 403 => return Got::Denied(st),
                429 | 502 | 503 | 504 => last = format!("HTTP {st}"),
                _ => return Got::Failed(format!("HTTP {st} {}", err_message(&bytes)).trim().to_string()),
            }
        }
        Got::Failed(last)
    }

    pub async fn get(&self, path: &str) -> Got {
        self.send(reqwest::Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Got {
        self.send(reqwest::Method::POST, path, Some(body)).await
    }

    /// Every page of a Fleet Lifecycle list (1-based `pageNumber`, `pageMetadata.totalPages`).
    /// Err = the error of a failed read; a list the account may not read is reported as denied.
    pub async fn list(&self, ops: &Ops, what: &str, path: &str, key: &str) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let sep = if path.contains('?') { '&' } else { '?' };
        for page in 1..=10_000usize {
            let p = format!("{path}{sep}pageNumber={page}&pageSize={FLEET_PAGE}");
            let v = match self.get(&p).await {
                Got::Ok(v) => v,
                Got::Missing => {
                    ops.log.debug(format!("{what}: not available (Fleet Lifecycle {p})"));
                    return Ok(out);
                }
                Got::Denied(_) => {
                    ops.denied(&format!("Fleet Lifecycle {what}"));
                    return Ok(out);
                }
                Got::Failed(e) => {
                    ops.log.debug(format!("{what}: {e} (Fleet Lifecycle {p})"));
                    return Err(e);
                }
            };
            let items = v.get(key).and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let n = items.len();
            out.extend(items);
            let pages = v.pointer("/pageMetadata/totalPages").and_then(|x| x.as_u64()).unwrap_or(1) as usize;
            if n == 0 || page >= pages {
                break;
            }
        }
        Ok(out)
    }
}

/// Collects one VCF Operations into `dir` (called from `collect::run` for `--source vcfops`).
pub async fn collect(t: &Target, o: &Opts, dir: &Path, log: Arc<Log>, out: &mut Outcome) -> Result<()> {
    let key = t.sdk_server();
    let http = vim::build_http(&t.host(), t.port, t.ip, &o.tls, o.timeout)?;
    let base = Ops::base_for(t);

    events::phase(&key, "login");
    let (ops, session) = or_cancel(Ops::login(&http, &base, &t.username, &t.password, log.clone())).await?;
    out.user = t.username.clone();
    out.vcenter_version = ops.version_text.clone();
    log.info(format!("logged in as {} to VCF Operations {} (roles: {})", t.username, ops.version_text, crate::jsheet::text(session.get("roles"))));

    let t0 = Instant::now();
    let res = or_cancel(fetch::fetch(&ops, o, &key, &session)).await;
    ops.logout().await;
    let data = res?;
    log.info(format!("read in {} ms: {}", t0.elapsed().as_millis(), data.counts()));
    let denied = ops.denied.lock().expect("lock").clone();
    if !denied.is_empty() {
        let w = format!("the account may not read: {} (a VCF Operations role with read access to fleet management and the VCF integrations covers them)", denied.join(", "));
        log.warn(&w);
        out.warnings.push(w);
    }
    for w in &data.warnings {
        log.warn(w);
    }
    out.warnings.extend(data.warnings.iter().cloned());
    out.source = Some("vcfops".into());
    out.instances = data.instance_count();
    out.domains = data.domains.len();
    out.certificates = data.certificates.len();
    out.passwords = data.passwords.len();
    out.hosts = data.esx_count();
    out.soap_calls = ops.calls.load(Ordering::Relaxed) + data.service_calls;
    out.megabytes_received = ((ops.bytes.load(Ordering::Relaxed) + data.service_bytes) as f64 / 1_048_576.0 * 10.0).round() / 10.0;

    events::phase(&key, "writing");
    let ctx = sheets::Ctx { anon: o.anon.as_deref(), server: key.clone(), version: ops.version_text.clone(), cert_warn_days: o.cert_warn_days, password_warn_days: o.password_warn_days, now_ms: chrono::Utc::now().timestamp_millis() };
    let built = sheets::build(&data, &ctx);
    let ex = sheets::expiry(&data, &ctx);
    (out.certificates_expired, out.certificates_expiring, out.passwords_expired, out.passwords_expiring) = (ex.certs_expired, ex.certs_expiring, ex.pw_expired, ex.pw_expiring);
    let stamp = crate::util::now_fixed().format("%Y-%m-%d_%H.%M.%S").to_string();
    let base = crate::schema::export_name(&crate::schema::vcfops_export_prefix(), &t.dir_name(), &stamp);
    let xlsx = dir.join(format!("{base}.xlsx"));
    let csv_dir = if o.csv { Some(dir.join(format!("{base}_csv"))) } else { None };
    let defs = built.iter().map(|s| s.def()).collect();
    let mut book = Book::create_defs(&xlsx, csv_dir.as_deref(), dir, defs, o.xlsx)?;
    for (i, s) in built.iter().enumerate() {
        for r in &s.rows {
            book.row_at(i, r)?;
        }
    }
    let truncated = book.truncated_sheets();
    if !truncated.is_empty() {
        let w = format!("Excel's row limit reached on: {} (the CSV files are complete)", truncated.join(", "));
        log.warn(&w);
        out.warnings.push(w);
    }
    if let Some(p) = book.finish()? {
        out.export = Some(p.display().to_string());
    }
    if let Some(c) = csv_dir {
        out.csv_dir = Some(c.display().to_string());
    }
    let summary: Vec<String> = built.iter().filter(|s| !s.rows.is_empty()).map(|s| format!("{} {}", s.name, s.rows.len())).collect();
    log.info(format!("sheets: {}", summary.join(", ")));
    Ok(())
}

/// Connectivity check for `check --source vcfops`: sign in, version, what the account sees.
pub async fn check(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<String> {
    let base = Ops::base_for(t);
    let (ops, _) = Ops::login(http, &base, &t.username, &t.password, log).await?;
    let certs = match ops.send(reqwest::Method::POST, "/api/fleet-management/certificate-management/certificates/query?page=0&pageSize=1", Some(&json!({}))).await {
        Got::Ok(v) => format!("{} certificates", v.pointer("/pageInfo/totalCount").and_then(|x| x.as_u64()).unwrap_or(0)),
        Got::Denied(s) => format!("may not read certificates (HTTP {s})"),
        Got::Missing => "no fleet certificate management".into(),
        Got::Failed(e) => format!("cannot read certificates: {e}"),
    };
    let pw = match ops.send(reqwest::Method::POST, "/api/fleet-management/password-management/accounts/query?page=0&pageSize=1", Some(&json!({}))).await {
        Got::Ok(v) => format!("{} password accounts", v.pointer("/pageInfo/totalCount").and_then(|x| x.as_u64()).unwrap_or(0)),
        Got::Denied(s) => format!("may not read passwords (HTTP {s})"),
        Got::Missing => "no fleet password management".into(),
        Got::Failed(e) => format!("cannot read passwords: {e}"),
    };
    let fleet = match ops.get("/api/integrations/services").await {
        Got::Ok(v) => {
            let n = v.get("servicesDetails").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let lcm = v.get("servicesDetails").and_then(|x| x.as_array()).map(|a| a.iter().any(fetch::is_fleet_lcm)).unwrap_or(false);
            format!("{n} management services{}", if lcm { "" } else { " (no Fleet Lifecycle)" })
        }
        Got::Denied(s) => format!("may not list management services (HTTP {s})"),
        _ => "no management services listed".into(),
    };
    ops.logout().await;
    Ok(format!("VCF Operations {} | {} | sees {certs}, {pw}, {fleet}", ops.version_text, t.username))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_and_versions() {
        assert_eq!(auth_source("admin"), (None, "admin"));
        assert_eq!(auth_source("vIDMAuthSource\\ops@corp.local"), (Some("vIDMAuthSource"), "ops@corp.local"));
        assert_eq!(auth_source("\\admin"), (None, "\\admin"));
        assert_eq!(version_text(&json!({"major": 9, "minor": 1, "minorMinor": 2, "patch": 0})), "9.1.2.0");
        assert_eq!(version_text(&json!({"major": 9, "minor": 0})), "9.0.0");
        assert_eq!(version_text(&json!({})), "");
    }
}
