//! VMware Cloud Director as a data source (`collect --source vcd`).
//!
//! A provider (System org) session reads the provider configuration and every tenant through
//! the CloudAPI (`/cloudapi`, JSON) and the legacy API (`/api`, its query service and admin
//! objects, as JSON). Everything lands in one Cloud Director workbook per Cloud Director
//! (`VEAT-Collector_vcd_export_<stamp>.xlsx`), see `sheets`.

pub mod fetch;
pub mod sheets;

use crate::collect::{Opts, Outcome};
use crate::events::{self, or_cancel};
use crate::input::Target;
use crate::log::Log;
use crate::vim;
use crate::writer::Book;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Highest API version asked for (Cloud Director 10.6.x); newer releases still answer it.
const MAX_MAJOR: u32 = 40;
/// Oldest API with a provider CloudAPI session (Cloud Director 10.0).
const MIN_MAJOR: u32 = 33;
/// Cloud Director 10.4 (IP Spaces, newer network services).
pub const API_10_4: (u32, u32) = (37, 0);
/// Records per page of the query service (`/api/query`).
pub const PAGE: usize = 128;
/// Items per page of a CloudAPI list, largest first. CloudAPI sends a `Link` response header for
/// every item of a page: at 128 a large site's lists (organizations, users, edge gateways…) carry
/// more headers than the HTTP client takes (100), and Cloud Director itself answers some of them
/// (VDC groups, VM policies) with HTTP 500 once its response-header limit is reached. A list
/// that fails that way is read again with smaller pages.
pub const CLOUDAPI_PAGES: [usize; 4] = [64, 32, 16, 8];

/// Result of a GET that may legitimately be absent or refused.
pub enum Got {
    Ok(Value),
    /// 404 / 400 / 405 / 501: not there (feature not configured, older release).
    Missing,
    /// 401 / 403: the account may not read it.
    Denied(u16),
    Failed(String),
}

/// A request error with its causes ("error sending request: message head is too large"),
/// without the URL (the caller names the path).
pub fn describe(e: &reqwest::Error) -> String {
    let mut parts = vec![if e.is_timeout() {
        "timed out".to_string()
    } else if e.is_connect() {
        "cannot connect".to_string()
    } else if e.is_body() || e.is_decode() {
        "error reading the answer".to_string()
    } else {
        "error sending request".to_string()
    }];
    let mut src = std::error::Error::source(e);
    while let Some(x) = src {
        let m = x.to_string();
        // hyper-util's own wrapper ("client error (SendRequest)") says nothing more
        if !m.is_empty() && !m.starts_with("client error (") && !parts.iter().any(|p| p.contains(&m)) {
            parts.push(m);
        }
        src = x.source();
    }
    parts.join(": ")
}

/// Whether a failed CloudAPI page is worth reading again with a smaller page size: the answer
/// was too large for the client, or Cloud Director answered HTTP 500 (its own response-header
/// limit; Broadcom KB 384482).
pub fn smaller_page_helps(e: &str) -> bool {
    e.starts_with("HTTP 500") || e.contains("message head is too large")
}

/// Whether a request failed because the answer's head was too large for the client (too many
/// or too large headers): a smaller page helps, retrying the same request does not.
pub fn too_big(e: &reqwest::Error) -> bool {
    let mut src = std::error::Error::source(e);
    while let Some(x) = src {
        let m = x.to_string();
        if m.contains("message head is too large") || m.contains("too many headers") {
            return true;
        }
        src = x.source();
    }
    false
}

pub struct Vcd {
    http: reqwest::Client,
    base: String,
    token: String,
    /// API version in use, e.g. "39.0".
    pub version: String,
    pub major_minor: (u32, u32),
    pub log: Arc<Log>,
    pub calls: AtomicU64,
    pub bytes: AtomicU64,
    /// Paths the account could not read (reported once as a warning).
    pub denied: Mutex<Vec<String>>,
}

fn parse_ver(s: &str) -> Option<(u32, u32)> {
    let mut it = s.trim().split('.');
    Some((it.next()?.parse().ok()?, it.next().unwrap_or("0").parse().ok()?))
}

/// API versions from `GET /api/versions` (no login): (version, deprecated).
pub fn parse_versions(xml: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for chunk in xml.split("<VersionInfo").skip(1) {
        let tag_end = chunk.find('>').unwrap_or(0);
        let deprecated = chunk[..tag_end].contains("deprecated=\"true\"");
        if let (Some(a), Some(b)) = (chunk.find("<Version>"), chunk.find("</Version>"))
            && a < b
        {
            out.push((chunk[a + 9..b].trim().to_string(), deprecated));
        }
    }
    out
}

/// The version to use: the highest supported one up to `MAX_MAJOR`, preferring non-deprecated.
pub fn pick_version(list: &[(String, bool)]) -> Option<String> {
    let ok = |dep: bool| {
        list.iter()
            .filter(|(v, d)| *d == dep && parse_ver(v).is_some_and(|(m, _)| m <= MAX_MAJOR))
            .max_by_key(|(v, _)| parse_ver(v))
            .map(|(v, _)| v.clone())
    };
    ok(false).or_else(|| ok(true))
}

/// The path part of a URL (hrefs carry Cloud Director's public address, which may not be the
/// address used to connect).
pub fn path_of(href: &str) -> String {
    match href.find("://") {
        Some(i) => match href[i + 3..].find('/') {
            Some(j) => href[i + 3 + j..].to_string(),
            None => "/".into(),
        },
        None => href.to_string(),
    }
}

/// The last segment of an id or href: `urn:vcloud:org:<uuid>` or `…/api/admin/vdc/<uuid>` -> uuid.
pub fn uuid_of(id: &str) -> String {
    let t = id.trim_end_matches('/');
    let last = t.rsplit(['/', ':']).next().unwrap_or(t);
    last.trim_start_matches("vm-").trim_start_matches("vapp-").to_string()
}

pub(crate) fn qenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

impl Vcd {
    pub fn base_for(t: &Target) -> String {
        if t.port == 443 { format!("https://{}", t.host()) } else { format!("https://{}:{}", t.host(), t.port) }
    }

    /// `GET /api/versions` and the version to use.
    pub async fn versions(http: &reqwest::Client, base: &str) -> Result<(String, Vec<(String, bool)>)> {
        let r = http.get(format!("{base}/api/versions")).header("Accept", "application/*+xml").send().await?;
        let st = r.status();
        let body = r.text().await.unwrap_or_default();
        if !st.is_success() {
            if st == reqwest::StatusCode::NOT_FOUND {
                bail!("{base}/api/versions answered HTTP {st}: this does not look like VMware Cloud Director (is this list meant for vCenter?)");
            }
            bail!("{base}/api/versions answered HTTP {st}: not VMware Cloud Director, or a proxy, firewall or load balancer answers in its place (is this list meant for vCenter?)");
        }
        let list = parse_versions(&body);
        let v = pick_version(&list).ok_or_else(|| anyhow!("{base}/api/versions lists no API version: this does not look like VMware Cloud Director"))?;
        Ok((v, list))
    }

    /// Opens a provider session (`user@System`). The bare user name gets `@System`.
    pub async fn login(http: &reqwest::Client, base: &str, user: &str, pass: &str, version: &str, log: Arc<Log>) -> Result<(Vcd, Value)> {
        let mm = parse_ver(version).unwrap_or((0, 0));
        if mm.0 < MIN_MAJOR {
            bail!("Cloud Director API {version} is older than 10.0 (API {MIN_MAJOR}.0): not supported");
        }
        let user = if user.contains('@') { user.to_string() } else { format!("{user}@System") };
        let r = http
            .post(format!("{base}/cloudapi/1.0.0/sessions/provider"))
            .basic_auth(&user, Some(pass))
            .header("Accept", format!("application/json;version={version}"))
            .send()
            .await?;
        let st = r.status().as_u16();
        let token = r.headers().get("x-vmware-vcloud-access-token").and_then(|h| h.to_str().ok()).map(String::from);
        let body: Value = r.json().await.unwrap_or(Value::Null);
        match st {
            200..=299 => {}
            401 => bail!("login failed for {user}: wrong user name or password, or not a provider account (provider accounts sign in as name@System)"),
            403 => bail!("login refused for {user}: the account is not allowed to open a provider session (use a System organization account)"),
            _ => bail!("login failed for {user}: HTTP {st} {}", body.get("message").and_then(|m| m.as_str()).unwrap_or("")),
        }
        let token = token.ok_or_else(|| anyhow!("login answered without an access token"))?;
        let org = body.pointer("/org/name").and_then(|v| v.as_str()).unwrap_or("");
        if !org.is_empty() && !org.eq_ignore_ascii_case("System") {
            bail!("{user} belongs to organization '{org}': a provider account of the System organization is needed");
        }
        let v = Vcd {
            http: http.clone(),
            base: base.to_string(),
            token,
            version: version.to_string(),
            major_minor: mm,
            log,
            calls: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            denied: Mutex::new(Vec::new()),
        };
        Ok((v, body))
    }

    pub fn at_least(&self, v: (u32, u32)) -> bool {
        self.major_minor >= v
    }

    pub async fn logout(&self) {
        let _ = self
            .http
            .delete(format!("{}/cloudapi/1.0.0/sessions/current", self.base))
            .bearer_auth(&self.token)
            .header("Accept", format!("application/json;version={}", self.version))
            .send()
            .await;
    }

    fn url(&self, path: &str) -> String {
        let p = if path.starts_with("http") { path_of(path) } else { path.to_string() };
        format!("{}{p}", self.base)
    }

    /// GET (JSON). `tenant` = org uuid for the tenant context header.
    pub async fn get(&self, path: &str, tenant: Option<&str>) -> Got {
        let accept = if path.contains("/cloudapi/") {
            format!("application/json;version={}", self.version)
        } else {
            format!("application/*+json;version={}", self.version)
        };
        let mut last = String::new();
        for attempt in 0..3u32 {
            if events::cancelled() {
                return Got::Failed("cancelled".into());
            }
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
            }
            let mut rq = self.http.get(self.url(path)).bearer_auth(&self.token).header("Accept", &accept);
            if let Some(t) = tenant {
                rq = rq.header("X-VMWARE-VCLOUD-TENANT-CONTEXT", t);
            }
            self.calls.fetch_add(1, Ordering::Relaxed);
            let r = match rq.send().await {
                Ok(r) => r,
                Err(e) => {
                    if too_big(&e) {
                        return Got::Failed(describe(&e));
                    }
                    last = describe(&e);
                    continue;
                }
            };
            let st = r.status().as_u16();
            let body = match r.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    last = describe(&e);
                    continue;
                }
            };
            self.bytes.fetch_add(body.len() as u64, Ordering::Relaxed);
            match st {
                200..=299 => {
                    if body.is_empty() {
                        return Got::Ok(Value::Null);
                    }
                    return match serde_json::from_slice(&body) {
                        Ok(v) => Got::Ok(v),
                        Err(e) => Got::Failed(format!("the answer is not readable JSON ({e})")),
                    };
                }
                400 | 404 | 405 | 501 => return Got::Missing,
                401 | 403 => {
                    self.log.debug(format!("GET {path}: HTTP {st}"));
                    return Got::Denied(st);
                }
                429 | 502 | 503 | 504 => last = format!("HTTP {st}"),
                _ => {
                    let msg = serde_json::from_slice::<Value>(&body)
                        .ok()
                        .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
                        .unwrap_or_default();
                    return Got::Failed(format!("HTTP {st} {msg}").trim().to_string());
                }
            }
        }
        Got::Failed(last)
    }

    /// GET that logs problems and gives `None` for anything but success.
    pub async fn value(&self, what: &str, path: &str, tenant: Option<&str>) -> Option<Value> {
        let got = self.get(path, tenant).await;
        self.report(what, path, got)
    }

    /// Logs a GET's problem (debug for absent, one warning per kind for refused, a warning for
    /// a failure) and gives the value on success.
    fn report(&self, what: &str, path: &str, got: Got) -> Option<Value> {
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

    fn denied(&self, what: &str) {
        let mut d = self.denied.lock().expect("lock");
        if !d.iter().any(|x| x == what) {
            d.push(what.to_string());
        }
    }

    /// All pages of a CloudAPI list (`values`).
    /// Starts at `CLOUDAPI_PAGES[0]` items per page; when a page's answer is too big for the
    /// client or Cloud Director answers HTTP 500, the list is read again from the first page with
    /// the next smaller size (the last size reports the problem like any other read).
    pub async fn list(&self, what: &str, path: &str, tenant: Option<&str>) -> Vec<Value> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut out = Vec::new();
        'size: for (i, size) in CLOUDAPI_PAGES.iter().enumerate() {
            let smaller = CLOUDAPI_PAGES.get(i + 1);
            out.clear();
            for page in 1..=100_000usize {
                let p = format!("{path}{sep}page={page}&pageSize={size}");
                let got = self.get(&p, tenant).await;
                if let Some(next) = smaller {
                    let retry = match &got {
                        Got::Failed(e) if smaller_page_helps(e) => Some(e.clone()),
                        _ => None,
                    };
                    if let Some(e) = retry {
                        self.log.debug(format!("{what}: {e} at {size} per page ({p}), reading again with {next} per page"));
                        continue 'size;
                    }
                }
                let Some(v) = self.report(what, &p, got) else { break 'size };
                let vals = v.get("values").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                let n = vals.len();
                out.extend(vals);
                let pages = v.get("pageCount").and_then(|x| x.as_u64()).unwrap_or(1) as usize;
                if n == 0 || page >= pages {
                    break 'size;
                }
            }
            break;
        }
        out
    }

    /// All records of a query-service type (`/api/query?type=…&format=records`).
    pub async fn query(&self, ty: &str, filter: Option<&str>) -> Vec<Value> {
        let mut out = Vec::new();
        let f = filter.map(|f| format!("&filter={}", qenc(f))).unwrap_or_default();
        for page in 1..=100_000usize {
            let p = format!("/api/query?type={ty}&format=records&pageSize={PAGE}&page={page}{f}");
            let Some(v) = self.value(&format!("query {ty}"), &p, None).await else { break };
            let recs = v.get("record").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let n = recs.len();
            out.extend(recs);
            let total = v.get("total").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            if n == 0 || out.len() >= total {
                break;
            }
        }
        out
    }
}

/// Collects one Cloud Director into `dir` (called from `collect::run` for `--source vcd`).
pub async fn collect(t: &Target, o: &Opts, dir: &Path, log: Arc<Log>, out: &mut Outcome) -> Result<()> {
    let key = t.sdk_server();
    let host = t.host();
    let http = vim::build_http(&host, t.port, t.ip, &o.tls, o.timeout)?;
    let base = Vcd::base_for(t);

    events::phase(&key, "connecting");
    let (version, list) = or_cancel(async { Vcd::versions(&http, &base).await.context("cannot reach the Cloud Director API") }).await?;
    log.info(format!("connected: Cloud Director API versions {} (using {version})", list.iter().filter(|x| !x.1).map(|x| x.0.as_str()).collect::<Vec<_>>().join(", ")));

    events::phase(&key, "login");
    let (vcd, session) = Vcd::login(&http, &base, &t.username, &t.password, &version, log.clone()).await?;
    let user = session.pointer("/user/name").and_then(|v| v.as_str()).unwrap_or(&t.username).to_string();
    out.user = format!("{user}@System");
    log.info(format!("logged in as {user}@System (site {})", session.pointer("/site/name").and_then(|v| v.as_str()).unwrap_or("")));
    if !vcd.at_least(API_10_4) {
        let w = format!("Cloud Director API {version} is older than 10.4: IP Spaces and some network services are not collected");
        log.warn(&w);
        out.warnings.push(w);
    }

    let t0 = Instant::now();
    let res = or_cancel(fetch::fetch(&vcd, &key, &session)).await;
    vcd.logout().await;
    let data = res?;
    log.info(format!("read in {} ms: {}", t0.elapsed().as_millis(), data.counts()));
    let denied = vcd.denied.lock().expect("lock").clone();
    if !denied.is_empty() {
        let w = format!("the account may not read: {} (a provider role with view rights covers them)", denied.join(", "));
        log.warn(&w);
        out.warnings.push(w);
    }
    out.vcenter_version = data.product_version();
    out.source = Some("vcd".into());
    out.vms = data.vms.len();
    out.hosts = data.hosts.len();
    out.datastores = data.datastores.len();
    out.orgs = data.orgs.len();
    out.vdcs = data.org_vdcs.len();
    out.soap_calls = vcd.calls.load(Ordering::Relaxed);
    out.megabytes_received = (vcd.bytes.load(Ordering::Relaxed) as f64 / 1_048_576.0 * 10.0).round() / 10.0;

    // Workbook (and CSV files).
    events::phase(&key, "writing");
    let ctx = sheets::Ctx { anon: o.anon.as_deref(), server: key.clone(), version: version.clone() };
    let built = sheets::build(&data, &ctx);
    let stamp = crate::util::now_fixed().format("%Y-%m-%d_%H.%M.%S").to_string();
    let prefix = crate::schema::vcd_export_prefix();
    let base = crate::schema::export_name(&prefix, &t.dir_name(), &stamp);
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
    out.warnings.extend(data.warnings.iter().cloned());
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

/// Connectivity check for `check --source vcd`: versions, provider login, a light read.
pub async fn check(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<String> {
    let base = Vcd::base_for(t);
    let (version, _) = Vcd::versions(http, &base).await?;
    let (vcd, session) = Vcd::login(http, &base, &t.username, &t.password, &version, log).await?;
    let user = session.pointer("/user/name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let orgs = match vcd.get("/cloudapi/1.0.0/orgs?page=1&pageSize=1", None).await {
        // The System organization is counted by the API but is not a tenant.
        Got::Ok(v) => format!("sees {} tenant organization(s)", v.get("resultTotal").and_then(|x| x.as_u64()).unwrap_or(0).saturating_sub(1)),
        Got::Denied(s) => format!("may not list organizations (HTTP {s})"),
        Got::Missing => "cannot list organizations".into(),
        Got::Failed(e) => format!("cannot list organizations: {e}"),
    };
    let cell = vcd.query("cell", None).await;
    vcd.logout().await;
    let ver = cell.first().and_then(|c| c.get("version")).and_then(|v| v.as_str()).unwrap_or("");
    Ok(format!("VMware Cloud Director {ver} (API {version}) | {user}@System | {orgs}"))
}
