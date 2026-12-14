//! JSON API data sources: NSX Manager, SDDC Manager, VCF Automation, Avi Load Balancer,
//! VCF Protection and Recovery and VCF Operations for logs (`collect --source nsx|sddcm|vcfa|
//! avi|recovery|logs`).
//!
//! Every product follows the same shape: a read-only sign-in (`login`) that hands back a
//! `Client` carrying the product's session header, a set of GET reads into `Data` (`fetch`),
//! sheets built from that data with `jsheet` closures (`sheets`), findings (`health`), and a
//! one-line connectivity check (`check`). This module holds the shared client (paging styles,
//! retries, denied and failed reads, secret scrubbing), the shared sheet context
//! (anonymization, certificates) and the generic collect that writes
//! `VEAT-Collector_<source>_export_<server>_<stamp>.xlsx` with `<prefix>Health` and
//! `<prefix>MetaData` sheets.
//!
//! Only reads: GET, plus the sign-in and sign-out calls each product needs. Secrets (passwords,
//! private keys, tokens, passphrases) are dropped from every answer before anything else sees
//! it; license keys are masked to their last group.

pub mod avi;
pub mod logs;
pub mod nsx;
pub mod recovery;
pub mod sddcm;
pub mod vcfa;

use crate::anon::Anon;
use crate::cell::Cell;
use crate::collect::{Opts, Outcome, Source};
use crate::events::{self, or_cancel};
use crate::input::Target;
use crate::jsheet::{self, at, cert_info, int, text, Built};
use crate::log::Log;
use crate::vcd::Got;
use crate::vim;
use crate::writer::Book;
use anyhow::{anyhow, Result};
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Reads at the same time when one list is read per parent object.
const FANOUT: usize = 6;
/// Pages read at most for one list (a safety stop against a server that never ends a list).
const MAX_PAGES: usize = 2000;
const DAY_MS: i64 = 86_400_000;

// ---------------------------------------------------------------- source metadata

/// What the collector says about one JSON API source.
pub struct Meta {
    pub source: Source,
    /// Product name, e.g. "NSX Manager".
    pub label: &'static str,
    /// Plural used in progress lines, e.g. "NSX Managers".
    pub plural: &'static str,
    /// Sheet name prefix, e.g. "nsx" (nsxSegment, nsxHealth, ...).
    #[allow(dead_code)]
    pub prefix: &'static str,
    /// CSV template.
    pub template: &'static str,
    /// What a read-only account needs (shown when reads are refused).
    pub role_hint: &'static str,
    /// Health and MetaData sheet names, and the version column of MetaData.
    pub health: &'static str,
    pub metadata: &'static str,
    pub version_header: &'static str,
}

pub const METAS: &[Meta] = &[
    Meta { source: Source::Nsx, label: "NSX Manager", plural: "NSX Managers", prefix: "nsx", template: nsx::TEMPLATE, role_hint: "the NSX Auditor role covers them", health: "nsxHealth", metadata: "nsxMetaData", version_header: "NSX Manager version" },
    Meta { source: Source::Sddcm, label: "SDDC Manager", plural: "SDDC Managers", prefix: "sddcm", template: sddcm::TEMPLATE, role_hint: "the SDDC Manager VIEWER role covers them", health: "sddcmHealth", metadata: "sddcmMetaData", version_header: "SDDC Manager version" },
    Meta { source: Source::Vcfa, label: "VCF Automation", plural: "VCF Automation instances", prefix: "vcfa", template: vcfa::TEMPLATE, role_hint: "a provider account of the System organization with read access covers them", health: "vcfaHealth", metadata: "vcfaMetaData", version_header: "VCF Automation version" },
    Meta { source: Source::Avi, label: "Avi Load Balancer", plural: "Avi Controllers", prefix: "avi", template: avi::TEMPLATE, role_hint: "an Avi read-only role on all tenants covers them", health: "aviHealth", metadata: "aviMetaData", version_header: "Avi Load Balancer version" },
    Meta { source: Source::Recovery, label: "VCF Protection and Recovery", plural: "VCF Protection and Recovery sites", prefix: "dr", template: recovery::TEMPLATE, role_hint: "a vCenter account with the Site Recovery Manager and vSphere Replication read-only privileges covers them", health: "drHealth", metadata: "drMetaData", version_header: "VCF Protection and Recovery version" },
    Meta { source: Source::Logs, label: "VCF Operations for logs", plural: "VCF Operations for logs instances", prefix: "logs", template: logs::TEMPLATE, role_hint: "an account with the View Admin or Super Admin role covers them", health: "logsHealth", metadata: "logsMetaData", version_header: "VCF Operations for logs version" },
];

pub fn meta(s: Source) -> Option<&'static Meta> {
    METAS.iter().find(|m| m.source == s)
}

/// Workbook file name prefix of a JSON API source: `VEAT-Collector_<source>_export_`.
pub fn export_prefix(s: Source) -> String {
    format!("{}_{}_export_", crate::schema::PRODUCT, s.key())
}

// ---------------------------------------------------------------- secrets

/// "*****-*****-*****-*****-ABCDE" for a license key (any text of 5-character groups).
pub fn mask_license(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() >= 3 {
        let last = parts[parts.len() - 1];
        let mut out: Vec<String> = parts[..parts.len() - 1].iter().map(|p| "*".repeat(p.len())).collect();
        out.push(last.to_string());
        out.join("-")
    } else if t.len() > 5 {
        format!("{}{}", "*".repeat(t.len() - 5), &t[t.len() - 5..])
    } else {
        "*****".into()
    }
}

fn looks_like_license(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    p.len() == 5 && p.iter().all(|g| g.len() == 5 && g.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn license_key_name(k: &str) -> bool {
    let l = k.to_ascii_lowercase().replace('_', "");
    l == "licensekey" || l == "licensestring" || l == "serialkey"
}

/// Drops secret keys everywhere in `v` and masks license keys.
pub fn clean(v: &mut Value) {
    match v {
        Value::Object(m) => {
            let keys: Vec<String> = m.keys().cloned().collect();
            for k in keys {
                let lic = license_key_name(&k) || (k == "key" && m.get(&k).and_then(|x| x.as_str()).is_some_and(looks_like_license));
                if lic {
                    if let Some(Value::String(s)) = m.get(&k) {
                        let masked = mask_license(s);
                        m.insert(k, json!(masked));
                    }
                } else if crate::vcfops::fetch::secret_key(&k) {
                    m.remove(&k);
                } else if let Some(x) = m.get_mut(&k) {
                    clean(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(clean),
        _ => {}
    }
}

// ---------------------------------------------------------------- data

/// What a product read: lists and single objects by name.
#[derive(Default)]
pub struct Data {
    lists: BTreeMap<String, Vec<Value>>,
    objs: BTreeMap<String, Value>,
    /// Reads that failed (shown on the Health sheet).
    pub failures: Vec<String>,
}

static NULL: Value = Value::Null;

impl Data {
    pub fn list(&self, k: &str) -> &[Value] {
        self.lists.get(k).map(|v| v.as_slice()).unwrap_or(&[])
    }
    pub fn obj(&self, k: &str) -> &Value {
        self.objs.get(k).unwrap_or(&NULL)
    }
    pub fn set_list(&mut self, k: &str, v: Vec<Value>) {
        self.lists.insert(k.to_string(), v);
    }
    pub fn add_list(&mut self, k: &str, v: Vec<Value>) {
        self.lists.entry(k.to_string()).or_default().extend(v);
    }
    pub fn set_obj(&mut self, k: &str, v: Value) {
        self.objs.insert(k.to_string(), v);
    }
    pub fn has(&self, k: &str) -> bool {
        self.lists.contains_key(k) || self.objs.contains_key(k)
    }
}

// ---------------------------------------------------------------- client

/// How a list answer is paged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paging {
    /// One answer: the answer itself when it is an array, else the array under the key
    /// (an object without that key counts as one item when the key is empty).
    One(&'static str),
    /// NSX: `results` and `cursor`.
    Cursor,
    /// CloudAPI: `values`, `page` / `pageSize`, `pageCount`.
    Pages,
    /// Avi: `results` and a `next` URL, `page_size`.
    Next,
    /// Site Recovery / vSphere Replication: `list`, `limit` / `offset`, `_meta.total`.
    Offset,
}

pub struct Client {
    http: reqwest::Client,
    /// https://host[:port]
    pub base: String,
    headers: Vec<(String, String)>,
    basic: Option<(String, String)>,
    /// Accept header (JSON by default; versioned for VCF Automation).
    accept: String,
    /// Accept header for legacy `/api/` paths, when it differs.
    accept_api: Option<String>,
    pub log: Arc<Log>,
    pub calls: AtomicU64,
    pub bytes: AtomicU64,
    /// What the account could not read (reported once as a warning).
    pub denied: Mutex<Vec<String>>,
    /// Reads that failed for another reason.
    pub failed: Mutex<Vec<String>>,
    pub version: String,
    pub user: String,
    /// What the sign-in said (roles, session details), product specific.
    pub info: Value,
    /// Headers sent only on paths with a given prefix (one session per API of an appliance).
    path_headers: Vec<(String, String, String)>,
    /// Sign-out requests: method and path.
    logout: Vec<(reqwest::Method, String)>,
    host: String,
    port: u16,
}

pub fn base_for(t: &Target) -> String {
    if t.port == 443 { format!("https://{}", t.host()) } else { format!("https://{}:{}", t.host(), t.port) }
}

impl Client {
    pub fn new(http: &reqwest::Client, t: &Target, log: Arc<Log>) -> Client {
        Client {
            http: http.clone(),
            base: base_for(t),
            headers: Vec::new(),
            basic: None,
            accept: "application/json".into(),
            accept_api: None,
            log,
            calls: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            denied: Mutex::new(Vec::new()),
            failed: Mutex::new(Vec::new()),
            version: String::new(),
            user: t.username.clone(),
            info: Value::Null,
            path_headers: Vec::new(),
            logout: Vec::new(),
            host: t.host(),
            port: t.port,
        }
    }
    pub fn header(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        self.headers.retain(|(a, _)| !a.eq_ignore_ascii_case(k));
        self.headers.push((k.to_string(), v));
    }
    pub fn accept(&mut self, json: &str, legacy: Option<&str>) {
        self.accept = json.to_string();
        self.accept_api = legacy.map(String::from);
    }
    fn accept_for(&self, path: &str) -> &str {
        match &self.accept_api {
            Some(a) if path.starts_with("/api/") => a,
            _ => &self.accept,
        }
    }
    pub fn basic(&mut self, user: &str, pass: &str) {
        self.basic = Some((user.to_string(), pass.to_string()));
    }
    pub fn header_for(&mut self, prefix: &str, k: &str, v: impl Into<String>) {
        self.path_headers.push((prefix.to_string(), k.to_string(), v.into()));
    }
    pub fn on_logout(&mut self, m: reqwest::Method, path: &str) {
        self.logout.push((m, path.to_string()));
    }
    fn with_headers(&self, mut rq: reqwest::RequestBuilder, path: &str) -> reqwest::RequestBuilder {
        rq = rq.header("Accept", self.accept_for(path));
        for (k, v) in &self.headers {
            rq = rq.header(k.as_str(), v.as_str());
        }
        for (p, k, v) in &self.path_headers {
            if path.starts_with(p.as_str()) {
                rq = rq.header(k.as_str(), v.as_str());
            }
        }
        rq
    }

    fn url(&self, path: &str) -> String {
        if let Some(rest) = path.strip_prefix("https://").or_else(|| path.strip_prefix("http://")) {
            // A full URL from the server (a `next` link): keep the path, use our own address.
            let p = rest.find('/').map(|i| &rest[i..]).unwrap_or("/");
            return format!("{}{p}", self.base);
        }
        format!("{}{path}", self.base)
    }

    /// The collector's explanation of a connection error.
    pub fn explain(&self, e: &reqwest::Error) -> String {
        crate::vcfops::explain(e, &self.host, self.port)
    }

    /// A request with this client's session; `body` as JSON.
    pub async fn send(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Got {
        self.send_as(method, path, body, None).await
    }

    /// Like `send`, with basic credentials for this one request (a remote-site sign-in).
    pub async fn send_as(&self, method: reqwest::Method, path: &str, body: Option<&Value>, basic: Option<(&str, &str)>) -> Got {
        let mut last = String::new();
        for attempt in 0..3u32 {
            if events::cancelled() {
                return Got::Failed("cancelled".into());
            }
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
            }
            let mut rq = self.with_headers(self.http.request(method.clone(), self.url(path)), path);
            if let Some((u, p)) = basic {
                rq = rq.basic_auth(u, Some(p));
            } else if let Some((u, p)) = &self.basic {
                rq = rq.basic_auth(u, Some(p));
            }
            if let Some(b) = body {
                rq = rq.json(b);
            }
            self.calls.fetch_add(1, Ordering::Relaxed);
            let r = match rq.send().await {
                Ok(r) => r,
                Err(e) => {
                    // an answer whose head is too large for the client fails the same way again
                    if crate::vcd::too_big(&e) {
                        return Got::Failed(crate::vcd::describe(&e));
                    }
                    last = self.explain(&e);
                    continue;
                }
            };
            let st = r.status().as_u16();
            let bytes = r.bytes().await.unwrap_or_default();
            self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            match st {
                200..=299 => {
                    let mut v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
                    clean(&mut v);
                    return Got::Ok(v);
                }
                400 | 404 | 405 | 501 => {
                    self.log.debug(format!("{method} {path}: HTTP {st} {}", err_message(&bytes)));
                    return Got::Missing;
                }
                401 | 403 => {
                    self.log.debug(format!("{method} {path}: HTTP {st} {}", err_message(&bytes)));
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

    /// Records a refused read once.
    pub fn deny(&self, what: &str) {
        let mut d = self.denied.lock().expect("lock");
        if !d.iter().any(|x| x == what) {
            d.push(what.to_string());
        }
    }

    fn fail(&self, what: &str, path: &str, e: &str) {
        self.log.warn(format!("{what}: {e} ({path})"));
        let mut f = self.failed.lock().expect("lock");
        if !f.iter().any(|x| x.starts_with(&format!("{what}:"))) {
            f.push(format!("{what}: {e}"));
        }
    }

    /// What `got` holds, logging anything but success.
    pub fn keep(&self, what: &str, path: &str, got: Got) -> Option<Value> {
        match got {
            Got::Ok(v) => Some(v),
            Got::Missing => {
                self.log.debug(format!("{what}: not available ({path})"));
                None
            }
            Got::Denied(_) => {
                self.deny(what);
                None
            }
            Got::Failed(e) => {
                self.fail(what, path, &e);
                None
            }
        }
    }

    /// One GET that logs problems and gives `None` for anything but success.
    pub async fn value(&self, what: &str, path: &str) -> Option<Value> {
        let got = self.get(path).await;
        self.keep(what, path, got)
    }

    /// Every item of a list, following its paging. `None` when the first read fails.
    pub async fn list(&self, what: &str, path: &str, paging: Paging) -> Option<Vec<Value>> {
        let sep = |p: &str| if p.contains('?') { '&' } else { '?' };
        let items_of = |v: &Value, key: &str| -> Vec<Value> {
            match v {
                Value::Array(a) => a.clone(),
                Value::Object(_) if key.is_empty() => vec![v.clone()],
                Value::Object(m) => m.get(key).and_then(|x| x.as_array()).cloned().unwrap_or_default(),
                _ => Vec::new(),
            }
        };
        let mut out = Vec::new();
        match paging {
            Paging::One(key) => {
                let v = self.value(what, path).await?;
                out = items_of(&v, key);
            }
            Paging::Cursor => {
                let mut cursor: Option<String> = None;
                for page in 0..MAX_PAGES {
                    let p = match &cursor {
                        Some(c) => format!("{path}{}cursor={}", sep(path), crate::vcd::qenc(c)),
                        None => path.to_string(),
                    };
                    let Some(v) = self.value(what, &p).await else { return if page == 0 { None } else { Some(out) } };
                    let items = items_of(&v, "results");
                    let n = items.len();
                    out.extend(items);
                    cursor = v.get("cursor").and_then(|c| c.as_str()).filter(|c| !c.is_empty()).map(String::from);
                    if n == 0 || cursor.is_none() {
                        break;
                    }
                }
            }
            Paging::Pages => {
                // CloudAPI: a `Link` header per item, so a large page can be too big for the
                // client or for the server's header limit; read again with smaller pages then
                let sizes = crate::vcd::CLOUDAPI_PAGES;
                'size: for (i, size) in sizes.iter().enumerate() {
                    out.clear();
                    for page in 1..=MAX_PAGES {
                        let p = format!("{path}{}page={page}&pageSize={size}", sep(path));
                        let got = self.get(&p).await;
                        if let (Some(next), Got::Failed(e)) = (sizes.get(i + 1), &got)
                            && crate::vcd::smaller_page_helps(e)
                        {
                            self.log.debug(format!("{what}: {e} at {size} per page ({p}), reading again with {next} per page"));
                            continue 'size;
                        }
                        let Some(v) = self.keep(what, &p, got) else { return if page == 1 { None } else { Some(out) } };
                        let items = items_of(&v, "values");
                        let n = items.len();
                        out.extend(items);
                        let pages = v.get("pageCount").and_then(|x| x.as_u64()).unwrap_or(1) as usize;
                        if n == 0 || page >= pages {
                            break 'size;
                        }
                    }
                    break;
                }
            }
            Paging::Next => {
                let mut p = format!("{path}{}page_size=200", sep(path));
                for page in 0..MAX_PAGES {
                    let Some(v) = self.value(what, &p).await else { return if page == 0 { None } else { Some(out) } };
                    let items = items_of(&v, "results");
                    let n = items.len();
                    out.extend(items);
                    match v.get("next").and_then(|x| x.as_str()).filter(|x| !x.is_empty()) {
                        Some(next) if n > 0 => p = next.to_string(),
                        _ => break,
                    }
                }
            }
            Paging::Offset => {
                let limit = 100usize;
                for page in 0..MAX_PAGES {
                    // the next offset is what came back so far: a server may cap the page size
                    let p = format!("{path}{}limit={limit}&offset={}", sep(path), out.len());
                    let Some(v) = self.value(what, &p).await else { return if page == 0 { None } else { Some(out) } };
                    let items = items_of(&v, "list");
                    let n = items.len();
                    out.extend(items);
                    let total = v.pointer("/_meta/total").and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0) as usize;
                    if n == 0 || out.len() >= total {
                        break;
                    }
                }
            }
        }
        Some(out)
    }

    /// One list per parent (at most `FANOUT` at a time); `path` gives the parent's list path
    /// (None skips it) and `tag` copies what the rows need from the parent.
    pub async fn each<P, T>(&self, what: &str, parents: &[Value], paging: Paging, path: P, tag: T) -> Vec<Value>
    where
        P: Fn(&Value) -> Option<String>,
        T: Fn(&Value, &mut Value),
    {
        let jobs: Vec<(usize, String)> = parents.iter().enumerate().filter_map(|(i, p)| path(p).map(|s| (i, s))).collect();
        let got: Vec<(usize, Vec<Value>)> = stream::iter(jobs)
            .map(|(i, p)| async move { (i, self.list(what, &p, paging).await.unwrap_or_default()) })
            .buffered(FANOUT)
            .collect()
            .await;
        let mut out = Vec::new();
        for (i, items) in got {
            for mut it in items {
                tag(&parents[i], &mut it);
                out.push(it);
            }
        }
        out
    }

    /// One object per parent; `merge` puts it into the parent.
    pub async fn each_value<P>(&self, what: &str, parents: &mut [Value], path: P, key: &str)
    where
        P: Fn(&Value) -> Option<String>,
    {
        let jobs: Vec<(usize, String)> = parents.iter().enumerate().filter_map(|(i, p)| path(p).map(|s| (i, s))).collect();
        let got: Vec<(usize, Option<Value>)> = stream::iter(jobs).map(|(i, p)| async move { (i, self.value(what, &p).await) }).buffered(FANOUT).collect().await;
        for (i, v) in got {
            if let (Some(v), Some(m)) = (v, parents[i].as_object_mut()) {
                m.insert(key.to_string(), v);
            }
        }
    }

    pub async fn sign_out(&self) {
        for (m, p) in &self.logout {
            let _ = self.with_headers(self.http.request(m.clone(), self.url(p)), p).send().await;
        }
    }
}

/// The message of an error answer (`message`, `error_message`, `errorMessage`, `error`,
/// `details`).
pub fn err_message(bytes: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return String::new() };
    for k in ["error_message", "errorMessage", "message", "error", "detail", "details"] {
        let t = text(v.get(k));
        if !t.is_empty() {
            return t.chars().take(300).collect();
        }
    }
    String::new()
}

/// Splits `PROVIDER\user` into (provider, user); a plain name has no provider.
pub fn provider_user(user: &str) -> (Option<&str>, &str) {
    match user.split_once('\\') {
        Some((s, u)) if !s.trim().is_empty() && !u.is_empty() => (Some(s.trim()), u),
        _ => (None, user),
    }
}

// ---------------------------------------------------------------- sheets

pub struct Ctx<'a> {
    pub anon: Option<&'a Anon>,
    /// host[:port] of the source.
    pub server: String,
    pub version: String,
    /// Last column header: the product name.
    pub label: &'static str,
    /// A certificate expiring within this many days is reported.
    pub cert_warn_days: u32,
    /// Collection time, epoch ms.
    pub now_ms: i64,
}

pub type R<'a, 'c> = jsheet::R<'a, Ctx<'c>>;

impl<'c> Ctx<'c> {
    pub fn empty(label: &'static str) -> Ctx<'static> {
        Ctx { anon: None, server: String::new(), version: String::new(), label, cert_warn_days: 30, now_ms: 0 }
    }
    /// An ESX host name (or address) as the export shows it.
    pub fn host(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.host(n),
            _ => n.to_string(),
        }
    }
    pub fn vm(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.vm(n),
            _ => n.to_string(),
        }
    }
    /// Addresses (one, or a list separated by commas or spaces).
    pub fn ip(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.ip_list(n),
            _ => n.to_string(),
        }
    }
    /// Whole days from now to `ms` (negative = past).
    pub fn days_to(&self, ms: Option<i64>) -> Option<i64> {
        ms.filter(|x| *x > 0).map(|x| {
            let diff = x - self.now_ms;
            if diff < 0 { (diff / DAY_MS).min(-1) } else { diff / DAY_MS }
        })
    }
    pub fn expiry_state(&self, days: Option<i64>) -> &'static str {
        match days {
            None => "",
            Some(d) if d < 0 => "Expired",
            Some(d) if d <= self.cert_warn_days as i64 => "Expiring",
            Some(_) => "Valid",
        }
    }
    /// A sheet sorted by its first three columns.
    pub fn sheet<F: Fn(&mut R<'_, 'c>, &Value)>(&self, name: &'static str, items: &[Value], f: F) -> Built {
        jsheet::build(name, items, self, true, (self.label, &self.server), f)
    }
    /// A sheet in the order of `items`.
    pub fn sheet_ordered<F: Fn(&mut R<'_, 'c>, &Value)>(&self, name: &'static str, items: &[Value], f: F) -> Built {
        jsheet::build(name, items, self, false, (self.label, &self.server), f)
    }
}

/// Certificate columns from PEM text (or base64 DER): subject, issuer, valid from, valid to,
/// days left and state.
pub fn cert_columns(r: &mut R, pem: &str) {
    let info = if pem.is_empty() { None } else { cert_info(pem) };
    let (subject, issuer, nb, na) = match &info {
        Some((s, i, a, b)) => (s.clone(), i.clone(), Some(*a * 1000), Some(*b * 1000)),
        None => (String::new(), String::new(), None, None),
    };
    date_columns(r, &subject, &issuer, nb, na);
}

/// Certificate columns from known values (epoch ms).
pub fn date_columns(r: &mut R, subject: &str, issuer: &str, not_before: Option<i64>, not_after: Option<i64>) {
    let days = r.ctx.days_to(not_after);
    let state = r.ctx.expiry_state(days);
    r.t("Subject", subject);
    r.t("Issuer", issuer);
    r.put("Valid from", true, Cell::date(not_before.and_then(crate::util::from_millis)));
    r.put("Valid to", true, Cell::date(not_after.and_then(crate::util::from_millis)));
    r.n("Days to expiry", days);
    r.t("Expiry state", state);
}

/// Epoch milliseconds of a time given as epoch seconds or milliseconds, or as text.
pub fn epoch_ms(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(_) => int(v).filter(|x| *x > 0).map(|x| if x < 100_000_000_000 { x * 1000 } else { x }),
        Value::String(s) => {
            if let Ok(n) = s.trim().parse::<i64>() {
                return Some(if n < 100_000_000_000 { n * 1000 } else { n }).filter(|x| *x > 0);
            }
            let t = s.trim();
            chrono::DateTime::parse_from_rfc3339(t)
                .ok()
                .or_else(|| chrono::DateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f%z").ok())
                .map(|d| d.timestamp_millis())
                .or_else(|| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|n| n.and_utc().timestamp_millis()))
                .or_else(|| chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).map(|n| n.and_utc().timestamp_millis()))
        }
        _ => None,
    }
}

/// A finding for the Health sheet.
pub fn finding(name: impl Into<String>, kind: &str, severity: &str, message: impl Into<String>) -> Value {
    json!({"name": name.into(), "kind": kind, "severity": severity, "message": message.into()})
}

/// `<prefix>Health` and `<prefix>MetaData`.
fn closing_sheets(m: &Meta, d: &Data, mut findings: Vec<Value>, ctx: &Ctx, user: &str) -> Vec<Built> {
    for f in &d.failures {
        findings.push(finding(ctx.server.clone(), m.label, "Warning", format!("read failed: {f}")));
    }
    let h = ctx.sheet_ordered(m.health, &findings, |r, v| {
        r.s("Name", v, "name");
        r.s("Kind", v, "kind");
        r.s("Severity", v, "severity");
        r.s("Message", v, "message");
    });
    let meta = json!({"version": ctx.version, "collector": env!("CARGO_PKG_VERSION"), "zone": crate::util::zone_label(), "anon": ctx.anon.is_some(), "user": user, "certDays": ctx.cert_warn_days});
    let md = ctx.sheet_ordered(m.metadata, &[meta], |r, v| {
        r.s(m.version_header, v, "version");
        r.s("VEAT-Collector version", v, "collector");
        r.put("xlsx creation datetime", true, if v.is_null() { Cell::E } else { Cell::D(crate::util::now_local()) });
        r.s("Time zone", v, "zone");
        r.b("Anonymized", v, "anon");
        r.s("Account", v, "user");
        r.i("Certificate warning (days)", v, "certDays");
    });
    vec![h, md]
}

// ---------------------------------------------------------------- dispatch

async fn login(s: Source, t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    match s {
        Source::Nsx => nsx::login(t, http, log).await,
        Source::Sddcm => sddcm::login(t, http, log).await,
        Source::Vcfa => vcfa::login(t, http, log).await,
        Source::Avi => avi::login(t, http, log).await,
        Source::Recovery => recovery::login(t, http, log).await,
        Source::Logs => logs::login(t, http, log).await,
        _ => Err(anyhow!("not a JSON API source")),
    }
}

async fn fetch(s: Source, c: &Client, t: &Target) -> Data {
    match s {
        Source::Nsx => nsx::fetch(c).await,
        Source::Sddcm => sddcm::fetch(c).await,
        Source::Vcfa => vcfa::fetch(c).await,
        Source::Avi => avi::fetch(c).await,
        Source::Recovery => recovery::fetch(c, t).await,
        Source::Logs => logs::fetch(c).await,
        _ => Data::default(),
    }
}

/// The product's own sheets (without Health and MetaData).
pub fn sheets(s: Source, d: &Data, ctx: &Ctx) -> Vec<Built> {
    match s {
        Source::Nsx => nsx::sheets(d, ctx),
        Source::Sddcm => sddcm::sheets(d, ctx),
        Source::Vcfa => vcfa::sheets(d, ctx),
        Source::Avi => avi::sheets(d, ctx),
        Source::Recovery => recovery::sheets(d, ctx),
        Source::Logs => logs::sheets(d, ctx),
        _ => Vec::new(),
    }
}

fn health(s: Source, d: &Data, ctx: &Ctx) -> Vec<Value> {
    match s {
        Source::Nsx => nsx::health(d, ctx),
        Source::Sddcm => sddcm::health(d, ctx),
        Source::Vcfa => vcfa::health(d, ctx),
        Source::Avi => avi::health(d, ctx),
        Source::Recovery => recovery::health(d, ctx),
        Source::Logs => logs::health(d, ctx),
        _ => Vec::new(),
    }
}

/// "12 segments, 3 tier-0 gateways, ..." for the log and the summary.
fn counts(s: Source, d: &Data) -> Vec<(&'static str, usize)> {
    match s {
        Source::Nsx => nsx::counts(d),
        Source::Sddcm => sddcm::counts(d),
        Source::Vcfa => vcfa::counts(d),
        Source::Avi => avi::counts(d),
        Source::Recovery => recovery::counts(d),
        Source::Logs => logs::counts(d),
        _ => Vec::new(),
    }
}

/// Every sheet of a source's workbook, with no data (`layout --source`).
pub fn layout(s: Source) -> Vec<(&'static str, Vec<String>)> {
    layout_built(s).into_iter().map(|x| (x.name, x.headers)).collect()
}

/// Every sheet of a source's workbook with no rows (headers and column kinds).
pub fn layout_built(s: Source) -> Vec<Built> {
    let Some(m) = meta(s) else { return Vec::new() };
    let ctx = Ctx::empty(m.label);
    let d = Data::default();
    let mut b = sheets(s, &d, &ctx);
    b.extend(closing_sheets(m, &d, Vec::new(), &ctx, ""));
    b
}

fn summary_line(c: &[(&'static str, usize)]) -> String {
    c.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")
}

/// Collects one source into `dir` (called from `collect::run`).
pub async fn collect(t: &Target, o: &Opts, dir: &Path, log: Arc<Log>, out: &mut Outcome) -> Result<()> {
    let m = meta(o.source).ok_or_else(|| anyhow!("not a JSON API source"))?;
    let key = t.sdk_server();
    let http = vim::build_http(&t.host(), t.port, t.ip, &o.tls, o.timeout)?;

    events::phase(&key, "login");
    let client = or_cancel(login(o.source, t, &http, log.clone())).await?;
    out.user = client.user.clone();
    out.vcenter_version = client.version.clone();
    log.info(format!("logged in as {} to {} {}", client.user, m.label, client.version));

    events::phase(&key, "reading");
    let t0 = Instant::now();
    let res = or_cancel(async { Ok(fetch(o.source, &client, t).await) }).await;
    client.sign_out().await;
    let mut data = res?;
    let cnt = counts(o.source, &data);
    log.info(format!("read in {} ms: {}", t0.elapsed().as_millis(), summary_line(&cnt)));
    let denied = client.denied.lock().expect("lock").clone();
    if !denied.is_empty() {
        let w = format!("the account may not read: {} ({})", denied.join(", "), m.role_hint);
        log.warn(&w);
        out.warnings.push(w);
    }
    let failed = client.failed.lock().expect("lock").clone();
    if !failed.is_empty() {
        let w = format!("{} read(s) failed: {}", failed.len(), failed.iter().take(8).cloned().collect::<Vec<_>>().join("; "));
        out.warnings.push(w);
        data.failures.extend(failed);
    }
    out.source = Some(o.source.key().into());
    out.items = cnt.iter().map(|(k, n)| format!("{n} {k}")).collect();
    out.soap_calls = client.calls.load(Ordering::Relaxed);
    out.megabytes_received = (client.bytes.load(Ordering::Relaxed) as f64 / 1_048_576.0 * 10.0).round() / 10.0;

    events::phase(&key, "writing");
    let ctx = Ctx { anon: o.anon.as_deref(), server: key.clone(), version: client.version.clone(), label: m.label, cert_warn_days: o.cert_warn_days, now_ms: chrono::Utc::now().timestamp_millis() };
    let mut built = sheets(o.source, &data, &ctx);
    let findings = health(o.source, &data, &ctx);
    out.findings = findings.len();
    built.extend(closing_sheets(m, &data, findings, &ctx, &client.user));
    let stamp = crate::util::now_fixed().format("%Y-%m-%d_%H.%M.%S").to_string();
    let base = crate::schema::export_name(&export_prefix(o.source), &t.dir_name(), &stamp);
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

/// The done line of a collection log.
pub fn done_line(out: &Outcome) -> String {
    out.items.join(", ")
}

/// Connectivity check (`check --source`): sign in, version, what the account sees.
pub async fn check(s: Source, t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<String> {
    let m = meta(s).ok_or_else(|| anyhow!("not a JSON API source"))?;
    let c = login(s, t, http, log).await?;
    let sees = match s {
        Source::Nsx => nsx::check(&c).await,
        Source::Sddcm => sddcm::check(&c).await,
        Source::Vcfa => vcfa::check(&c).await,
        Source::Avi => avi::check(&c).await,
        Source::Recovery => recovery::check(&c).await,
        Source::Logs => logs::check(&c).await,
        _ => String::new(),
    };
    c.sign_out().await;
    let denied = c.denied.lock().expect("lock").clone();
    let extra = if denied.is_empty() { String::new() } else { format!(" | may not read {}", denied.join(", ")) };
    Ok(format!("{} {} | {} | sees {sees}{extra}", m.label, c.version, c.user))
}

/// "n things" for a check line: the size of a list read, or why it could not be read.
pub async fn count_of(c: &Client, what: &str, path: &str, paging: Paging) -> String {
    match c.get(path).await {
        Got::Ok(v) => {
            let n = match (&v, paging) {
                (Value::Array(a), _) => a.len(),
                (_, Paging::Cursor) => int(v.get("result_count")).map(|x| x as usize).unwrap_or_else(|| jsheet::arr(&v, "results").len()),
                (_, Paging::Pages) => int(v.get("resultTotal")).map(|x| x as usize).unwrap_or_else(|| jsheet::arr(&v, "values").len()),
                (_, Paging::Next) => int(v.get("count")).map(|x| x as usize).unwrap_or_else(|| jsheet::arr(&v, "results").len()),
                (_, Paging::Offset) => int(at(&v, "_meta.total")).map(|x| x as usize).unwrap_or_else(|| jsheet::arr(&v, "list").len()),
                (_, Paging::One(k)) => jsheet::arr(&v, k).len(),
            };
            format!("{n} {what}")
        }
        Got::Denied(st) => format!("may not read {what} (HTTP {st})"),
        Got::Missing => format!("no {what}"),
        Got::Failed(e) => format!("cannot read {what}: {e}"),
    }
}

/// Last path segment of an object path ("/infra/tier-0s/t0-a" -> "t0-a").
pub fn last_seg(p: &str) -> String {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// Name of the object at `path` in a list (by `path` or `id`), else the path's last segment.
pub fn name_by_path(items: &[Value], path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    items
        .iter()
        .find(|x| text(x.get("path")) == path || text(x.get("id")) == path || text(x.get("unique_id")) == path)
        .map(|x| jsheet::first(x, &["display_name", "name"]))
        .unwrap_or_else(|| last_seg(path))
}

/// Joins texts that are not empty.
pub fn join_texts<I: IntoIterator<Item = String>>(it: I) -> String {
    it.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_masking_and_secrets() {
        assert_eq!(mask_license("AAAAA-BBBBB-CCCCC-DDDDD-EEEEE"), "*****-*****-*****-*****-EEEEE");
        assert_eq!(mask_license("abcdefghij"), "*****fghij");
        let mut v = json!({"name": "x", "password": "p", "license_key": "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE", "key": "AAAAA-BBBBB-CCCCC-DDDDD-11111",
            "nested": [{"private_key": "k", "passphrase": "s", "authentication_scheme": {"username": "u", "password": "p"}, "keep": 1}]});
        clean(&mut v);
        assert_eq!(v["license_key"], "*****-*****-*****-*****-EEEEE");
        assert_eq!(v["key"], "*****-*****-*****-*****-11111");
        assert!(v.get("password").is_none());
        assert!(v["nested"][0].get("private_key").is_none() && v["nested"][0].get("passphrase").is_none());
        assert!(v["nested"][0]["authentication_scheme"].get("password").is_none());
        assert_eq!(v["nested"][0]["keep"], 1);
        let mut k = json!({"key": "-----BEGIN PRIVATE KEY-----"});
        clean(&mut k);
        assert!(k.get("key").is_none());
    }

    #[test]
    fn epochs_and_paths() {
        assert_eq!(epoch_ms(Some(&json!(1_700_000_000))), Some(1_700_000_000_000));
        assert_eq!(epoch_ms(Some(&json!(1_700_000_000_123i64))), Some(1_700_000_000_123));
        assert_eq!(epoch_ms(Some(&json!("1700000000"))), Some(1_700_000_000_000));
        assert_eq!(epoch_ms(Some(&json!(0))), None);
        assert_eq!(epoch_ms(Some(&json!("2026-01-02T03:04:05.000Z"))), Some(1_767_323_045_000));
        assert_eq!(epoch_ms(Some(&json!("2026-01-02"))), Some(1_767_312_000_000));
        assert_eq!(last_seg("/infra/tier-0s/t0-a"), "t0-a");
        assert_eq!(provider_user("ActiveDirectory\\bob"), (Some("ActiveDirectory"), "bob"));
        assert_eq!(provider_user("admin"), (None, "admin"));
    }

    #[test]
    fn every_source_has_a_layout() {
        for m in METAS {
            let l = layout(m.source);
            assert!(l.len() >= 4, "{}", m.label);
            let names: Vec<&str> = l.iter().map(|(n, _)| *n).collect();
            assert!(names.iter().all(|n| n.starts_with(m.prefix)), "{names:?}");
            assert!(names.contains(&format!("{}Health", m.prefix).as_str()));
            let mut sorted = names.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(sorted.len(), names.len(), "duplicate sheet names in {}", m.label);
            for (n, h) in &l {
                let mut hs = h.clone();
                hs.sort();
                hs.dedup();
                assert_eq!(hs.len(), h.len(), "duplicate headers in {n}");
                assert!(n.len() <= 31, "{n}");
            }
        }
    }
}
