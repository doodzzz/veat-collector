//! Collections and connection checks started from the web UI. Each one runs the same binary as a
//! child process (`collect`/`check --events`), so a web run behaves exactly like the command line.

use super::config::{write_private, WebConfig};
use super::store;
use crate::defaults;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

fn yes() -> bool {
    true
}
fn local() -> String {
    "local".into()
}

/// Every `collect` option, as the web form sends it.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CollectOptions {
    pub input: String,
    /// "vcenter" (default), "vcd" (VMware Cloud Director), "vcfops" (VCF Operations) or a JSON
    /// API source: "nsx", "sddcm", "vcfa", "avi", "recovery", "logs".
    #[serde(default = "d_source")]
    pub source: String,
    #[serde(default)]
    pub output: String,
    #[serde(default = "d_parallel")]
    pub parallel: usize,
    #[serde(default = "yes")]
    pub verify_tls: bool,
    #[serde(default)]
    pub ca: Vec<String>,
    #[serde(default = "d_timeout")]
    pub timeout: u64,
    #[serde(default)]
    pub use_env_proxy: bool,
    #[serde(default)]
    pub anonymize: bool,
    #[serde(default = "yes")]
    pub anon_stable_key: bool,
    #[serde(default = "yes")]
    pub anon_map: bool,
    #[serde(default)]
    pub csv: bool,
    #[serde(default = "yes")]
    pub xlsx: bool,
    #[serde(default)]
    pub exclude_tags: bool,
    #[serde(default)]
    pub exclude_custom_annotations: bool,
    #[serde(default)]
    pub get_file_info: bool,
    /// vCenter: leave out the deeper configuration sheets.
    #[serde(default)]
    pub exclude_configuration: bool,
    #[serde(default)]
    pub allow_write_privileges: bool,
    #[serde(default = "local")]
    pub timezone: String,
    #[serde(default = "d_vm_batch")]
    pub vm_batch: usize,
    #[serde(default = "d_vm_parallel")]
    pub vm_parallel: usize,
    #[serde(default = "d_disk")]
    pub health_disk_free: i64,
    #[serde(default = "d_ds")]
    pub health_datastore_free: i64,
    #[serde(default = "d_vcpu")]
    pub health_vcpu_per_core: f64,
    #[serde(default = "d_vms")]
    pub health_vms_per_datastore: i64,
    /// VCF Operations: certificates expiring within this many days are flagged.
    #[serde(default = "d_cert_warn")]
    pub cert_warn_days: u32,
    /// VCF Operations: passwords expiring within this many days are flagged.
    #[serde(default = "d_password_warn")]
    pub password_warn_days: u32,
    /// Upload destinations (ids): each vCenter's collection goes up as one ZIP.
    #[serde(default)]
    pub upload: Vec<String>,
    /// Retention: keep the newest N collections of each vCenter (0 = keep all).
    #[serde(default)]
    pub keep: u32,
}

/// Uploading existing collections.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct UploadOptions {
    pub destinations: Vec<String>,
    /// vCenter folders (their newest collection) or folders holding them, relative to the exports.
    pub paths: Vec<String>,
}

fn d_parallel() -> usize {
    defaults::PARALLEL
}
fn d_timeout() -> u64 {
    defaults::TIMEOUT
}
fn d_vm_batch() -> usize {
    defaults::VM_BATCH
}
fn d_vm_parallel() -> usize {
    defaults::VM_PARALLEL
}
fn d_disk() -> i64 {
    defaults::HEALTH_DISK_FREE
}
fn d_ds() -> i64 {
    defaults::HEALTH_DATASTORE_FREE
}
fn d_vcpu() -> f64 {
    defaults::HEALTH_VCPU_PER_CORE
}
fn d_vms() -> i64 {
    defaults::HEALTH_VMS_PER_DATASTORE
}
fn d_cert_warn() -> u32 {
    defaults::CERT_WARN_DAYS
}
fn d_password_warn() -> u32 {
    defaults::PASSWORD_WARN_DAYS
}

impl Default for CollectOptions {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({"input": ""})).expect("defaults")
    }
}

/// Connection check options (subset of the collect options).
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CheckOptions {
    pub input: String,
    #[serde(default = "d_source")]
    pub source: String,
    #[serde(default = "d_parallel")]
    pub parallel: usize,
    #[serde(default = "yes")]
    pub verify_tls: bool,
    #[serde(default)]
    pub ca: Vec<String>,
    #[serde(default = "d_timeout")]
    pub timeout: u64,
    #[serde(default)]
    pub use_env_proxy: bool,
}

fn d_source() -> String {
    "vcenter".into()
}

/// `--source <source>`; nothing for vCenter (the default). Returns the source.
fn source_args(s: &str, a: &mut Vec<String>) -> Result<&'static str> {
    let s = store::source_name(s)?;
    if s != "vcenter" {
        a.push("--source".into());
        a.push(s.into());
    }
    Ok(s)
}

fn range<T: PartialOrd + std::fmt::Display>(name: &str, v: T, lo: T, hi: T) -> Result<()> {
    if v < lo || v > hi {
        bail!("{name} must be between {lo} and {hi}");
    }
    Ok(())
}

pub fn valid_folder(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn tls_args(cfg: &WebConfig, verify: bool, ca: &[String], timeout: u64, env_proxy: bool, a: &mut Vec<String>) -> Result<()> {
    range("Request timeout", timeout, 30, 3600)?;
    if verify {
        for c in ca {
            let p = store::named(&cfg.ca(), c, "pem").map_err(|_| anyhow!("CA bundle '{c}' does not exist"))?;
            a.push("--ca-bundle".into());
            a.push(p.display().to_string());
        }
    } else {
        a.push("--bypass-ssl-check".into());
    }
    a.push("--timeout".into());
    a.push(timeout.to_string());
    if env_proxy {
        a.push("--use-env-proxy".into());
    }
    Ok(())
}

/// Validates the options and turns them into `collect` arguments.
pub fn collect_args(cfg: &WebConfig, o: &CollectOptions, run_id: &str) -> Result<(Vec<String>, PathBuf, Option<PathBuf>)> {
    let input = store::named(&cfg.inputs(), &o.input, "csv").map_err(|_| anyhow!("choose a list (the selected one does not exist)"))?;
    store::require_source(cfg, &o.input, &o.source)?;
    range("Collected at the same time", o.parallel, 1, 50)?;
    range("VMs per request", o.vm_batch, 1, 1000)?;
    range("VM requests in flight", o.vm_parallel, 1, 16)?;
    range("Guest disk free %", o.health_disk_free, 0, 100)?;
    range("Datastore free %", o.health_datastore_free, 0, 100)?;
    range("vCPUs per core", o.health_vcpu_per_core, 0.5, 64.0)?;
    range("VMs per datastore", o.health_vms_per_datastore, 1, 100_000)?;
    range("Certificate warning days", o.cert_warn_days, 1, 3650)?;
    range("Password warning days", o.password_warn_days, 1, 3650)?;
    crate::util::parse_zone(&o.timezone)?;
    if !o.xlsx && !o.csv {
        bail!("choose at least one output format (workbook or CSV files)");
    }
    let out = if o.output.trim().is_empty() {
        cfg.exports()
    } else {
        if !valid_folder(o.output.trim()) {
            bail!("the output folder name may use letters, digits, '.', '-' and '_' (64 characters at most)");
        }
        cfg.exports().join(o.output.trim())
    };
    let mut a: Vec<String> = vec!["collect".into(), "--events".into(), "-i".into(), input.display().to_string(), "-o".into(), out.display().to_string()];
    let source = source_args(&o.source, &mut a)?;
    let vc = source == "vcenter";
    a.push("--parallel".into());
    a.push(o.parallel.to_string());
    tls_args(cfg, o.verify_tls, &o.ca, o.timeout, o.use_env_proxy, &mut a)?;
    let mut map = None;
    if o.anonymize {
        a.push("--anonymize".into());
        if o.anon_stable_key {
            store::ensure_key(cfg, false)?;
            a.push("--anon-key-file".into());
            a.push(cfg.anon_key().display().to_string());
        }
        if o.anon_map {
            let m = cfg.maps().join(format!("{run_id}.csv"));
            a.push("--anon-map".into());
            a.push(m.display().to_string());
            map = Some(m);
        }
    }
    // Tags, custom attributes, file info, VM batching and health thresholds are vCenter options.
    for (on, flag) in [
        (o.csv, "--csv"),
        (!o.xlsx, "--no-xlsx"),
        (o.exclude_tags && vc, "--exclude-tags"),
        (o.exclude_custom_annotations && vc, "--exclude-custom-annotations"),
        (o.get_file_info && vc, "--get-file-info"),
        (o.exclude_configuration && vc, "--exclude-configuration"),
    ] {
        if on {
            a.push(flag.into());
        }
    }
    if !o.upload.is_empty() {
        let list = crate::cloud::load(&cfg.destinations())?;
        a.push("--destinations".into());
        a.push(cfg.destinations().display().to_string());
        for id in &o.upload {
            let d = list.iter().find(|d| &d.id == id).ok_or_else(|| anyhow!("an upload destination no longer exists: choose the destinations again"))?;
            a.push("--upload".into());
            a.push(d.name.clone());
        }
    }
    if o.keep > 1000 {
        bail!("retention: keep between 1 and 1000 collections (0 keeps all)");
    }
    if o.keep > 0 {
        a.push("--keep".into());
        a.push(o.keep.to_string());
    }
    let tz = o.timezone.trim();
    if !tz.is_empty() && !tz.eq_ignore_ascii_case("local") {
        a.push("--timezone".into());
        a.push(tz.into());
    }
    for (flag, v, def) in [
        ("--vm-batch", o.vm_batch.to_string(), defaults::VM_BATCH.to_string()),
        ("--vm-parallel", o.vm_parallel.to_string(), defaults::VM_PARALLEL.to_string()),
        ("--health-disk-free", o.health_disk_free.to_string(), defaults::HEALTH_DISK_FREE.to_string()),
        ("--health-datastore-free", o.health_datastore_free.to_string(), defaults::HEALTH_DATASTORE_FREE.to_string()),
        ("--health-vcpu-per-core", o.health_vcpu_per_core.to_string(), defaults::HEALTH_VCPU_PER_CORE.to_string()),
        ("--health-vms-per-datastore", o.health_vms_per_datastore.to_string(), defaults::HEALTH_VMS_PER_DATASTORE.to_string()),
    ] {
        if v != def && vc {
            a.push(flag.into());
            a.push(v);
        }
    }
    // Certificate expiry warnings apply to every source but Cloud Director; password expiry to
    // VCF Operations.
    for (flag, v, def, on) in [
        ("--cert-warn-days", o.cert_warn_days, defaults::CERT_WARN_DAYS, source != "vcd"),
        ("--password-warn-days", o.password_warn_days, defaults::PASSWORD_WARN_DAYS, source == "vcfops"),
    ] {
        if v != def && on {
            a.push(flag.into());
            a.push(v.to_string());
        }
    }
    Ok((a, out, map))
}

/// `upload` arguments; paths stay relative to the exports folder (the child runs there).
pub fn upload_args(cfg: &WebConfig, o: &UploadOptions) -> Result<Vec<String>> {
    if o.destinations.is_empty() {
        bail!("choose at least one destination");
    }
    if o.paths.is_empty() {
        bail!("choose what to upload");
    }
    let list = crate::cloud::load(&cfg.destinations())?;
    let mut a: Vec<String> = vec!["upload".into(), "--events".into(), "--destinations".into(), cfg.destinations().display().to_string()];
    for id in &o.destinations {
        let d = list.iter().find(|d| &d.id == id).ok_or_else(|| anyhow!("an upload destination no longer exists: choose the destinations again"))?;
        a.push("--to".into());
        a.push(d.name.clone());
    }
    let root = cfg.exports();
    for p in &o.paths {
        let abs = super::files::resolve(&root, p).map_err(|_| anyhow!("'{p}' is not in the exports folder"))?;
        let rel = super::files::rel_of(&root, &abs);
        a.push(if rel.is_empty() { ".".into() } else { rel });
    }
    Ok(a)
}

pub fn check_args(cfg: &WebConfig, o: &CheckOptions) -> Result<Vec<String>> {
    let input = store::named(&cfg.inputs(), &o.input, "csv").map_err(|_| anyhow!("choose a list (the selected one does not exist)"))?;
    store::require_source(cfg, &o.input, &o.source)?;
    range("Checked at the same time", o.parallel, 1, 50)?;
    let mut a: Vec<String> = vec!["check".into(), "--events".into(), "-i".into(), input.display().to_string(), "--parallel".into(), o.parallel.to_string()];
    source_args(&o.source, &mut a)?;
    tls_args(cfg, o.verify_tls, &o.ca, o.timeout, o.use_env_proxy, &mut a)?;
    Ok(a)
}

/// Upload arguments as an administrator would type them: export paths made absolute.
fn absolute_paths(args: &[String], exports: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev = "";
    for (i, a) in args.iter().enumerate() {
        let is_path = i > 0 && !a.starts_with("--") && !matches!(prev, "--to" | "--destinations");
        out.push(if is_path { if a == "." { exports.display().to_string() } else { exports.join(a).display().to_string() } } else { a.clone() });
        prev = a.as_str();
    }
    out
}

/// The command line an administrator would type for the same run.
pub fn command_line(a: &[String]) -> String {
    let mut s = String::from("veat-collector");
    for x in a {
        if x == "--events" {
            continue;
        }
        s.push(' ');
        if x.is_empty() || x.chars().any(|c| c.is_whitespace() || "'\"\\$`!*?&;|<>()".contains(c)) {
            s.push('\'');
            s.push_str(&x.replace('\'', r"'\''"));
            s.push('\'');
        } else {
            s.push_str(x);
        }
    }
    s
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct VcRow {
    pub vc: String,
    pub status: String,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub vms: u64,
    pub hosts: u64,
    pub seconds: f64,
    pub message: String,
    pub warnings: Vec<String>,
    pub export: Option<String>,
    pub csv_dir: Option<String>,
    pub folder: Option<String>,
    pub version: String,
    pub user: String,
    pub read_only: Option<bool>,
    /// VCF Operations: VCF instances and certificates read.
    #[serde(default)]
    pub instances: u64,
    #[serde(default)]
    pub certificates: u64,
    /// JSON API sources: what was read ("12 segments", ...) and the Health sheet findings.
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub findings: u64,
    #[serde(default)]
    pub uploads: Vec<crate::upload::UploadResult>,
    #[serde(default)]
    pub retention: Option<crate::upload::Retention>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Run {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub created: i64,
    pub finished: Option<i64>,
    pub seconds: f64,
    pub input: String,
    pub options: serde_json::Value,
    pub command: String,
    pub output: String,
    pub vcenters: Vec<VcRow>,
    pub ok: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub exit_code: Option<i32>,
    pub message: String,
    pub anon_map: Option<String>,
    pub summary: Option<String>,
    pub timezone: String,
    pub anonymized: bool,
    pub cancel_requested: bool,
    pub log_lines: usize,
    /// Started by this schedule (id, name).
    #[serde(default)]
    pub schedule: Option<String>,
    #[serde(default)]
    pub schedule_name: String,
    #[serde(default)]
    pub uploaded: usize,
    #[serde(default)]
    pub upload_failed: usize,
    /// Older collections deleted by retention, and vCenters where retention failed.
    #[serde(default)]
    pub pruned: usize,
    #[serde(default)]
    pub retention_failed: usize,
}

impl Run {
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "starting" | "running" | "stopping")
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct LogLine {
    pub t: String,
    pub vc: String,
    pub level: String,
    pub msg: String,
}

struct Live {
    pid: Option<u32>,
    log: Vec<LogLine>,
}

pub struct Runs {
    cfg: WebConfig,
    exe: PathBuf,
    runs: Mutex<BTreeMap<String, Run>>,
    live: Mutex<std::collections::HashMap<String, Live>>,
}

const MAX_LIVE_LOG: usize = 50_000;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

impl Runs {
    pub fn load(cfg: &WebConfig, exe: PathBuf) -> Arc<Runs> {
        let mut runs = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(cfg.runs()) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(b) = std::fs::read(&p)
                    && let Ok(mut r) = serde_json::from_slice::<Run>(&b)
                {
                    if r.active() {
                        r.status = "interrupted".into();
                        r.message = "the web service stopped while this run was active".into();
                        for v in r.vcenters.iter_mut() {
                            if matches!(v.status.as_str(), "queued" | "running") {
                                v.status = "interrupted".into();
                            }
                        }
                        let _ = write_private(&p, &serde_json::to_vec_pretty(&r).unwrap_or_default(), 0o640, &cfg.data);
                    }
                    runs.insert(r.id.clone(), r);
                }
            }
        }
        Arc::new(Runs { cfg: cfg.clone(), exe, runs: Mutex::new(runs), live: Mutex::new(Default::default()) })
    }

    pub fn list(&self) -> Vec<Run> {
        let mut v: Vec<Run> = self.runs.lock().unwrap().values().cloned().collect();
        v.sort_by(|a, b| b.id.cmp(&a.id));
        v.truncate(500);
        v
    }

    pub fn get(&self, id: &str) -> Option<Run> {
        self.runs.lock().unwrap().get(id).cloned()
    }

    pub fn active_collect(&self) -> Option<String> {
        self.runs.lock().unwrap().values().find(|r| r.kind == "collect" && r.active()).map(|r| r.id.clone())
    }

    fn save(&self, id: &str) {
        let r = self.runs.lock().unwrap().get(id).cloned();
        if let Some(r) = r {
            let p = self.cfg.runs().join(format!("{id}.json"));
            let _ = write_private(&p, &serde_json::to_vec_pretty(&r).unwrap_or_default(), 0o640, &self.cfg.data);
        }
    }

    fn update<F: FnOnce(&mut Run)>(&self, id: &str, f: F) {
        if let Some(r) = self.runs.lock().unwrap().get_mut(id) {
            f(r);
        }
    }

    fn rel(&self, p: &str) -> String {
        let root = self.cfg.exports();
        Path::new(p).strip_prefix(&root).map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string())
    }

    fn push_log(&self, id: &str, vc: &str, level: &str, msg: &str) {
        let line = LogLine { t: hms(), vc: vc.into(), level: level.into(), msg: msg.into() };
        if let Ok(j) = serde_json::to_string(&line) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.cfg.runs().join(format!("{id}.log"))) {
                let _ = writeln!(f, "{j}");
            }
        }
        let mut live = self.live.lock().unwrap();
        if let Some(l) = live.get_mut(id)
            && l.log.len() < MAX_LIVE_LOG
        {
            l.log.push(line);
        }
        drop(live);
        self.update(id, |r| r.log_lines += 1);
    }

    /// Log lines from `after` on (live runs from memory, finished ones from disk).
    pub fn log(&self, id: &str, after: usize, limit: usize) -> Vec<LogLine> {
        if let Some(l) = self.live.lock().unwrap().get(id) {
            return l.log.iter().skip(after).take(limit).cloned().collect();
        }
        let Ok(f) = std::fs::File::open(self.cfg.runs().join(format!("{id}.log"))) else { return vec![] };
        use std::io::BufRead;
        std::io::BufReader::new(f)
            .lines()
            .map_while(|l| l.ok())
            .skip(after)
            .take(limit)
            .filter_map(|l| serde_json::from_str(&l).ok())
            .collect()
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut runs = self.runs.lock().unwrap();
        match runs.get(id) {
            None => bail!("no such run"),
            Some(r) if r.active() => bail!("the run is still active: stop it first"),
            _ => {}
        }
        runs.remove(id);
        let _ = std::fs::remove_file(self.cfg.runs().join(format!("{id}.json")));
        let _ = std::fs::remove_file(self.cfg.runs().join(format!("{id}.log")));
        Ok(())
    }

    pub fn cancel(self: &Arc<Self>, id: &str) -> Result<()> {
        let pid = {
            let mut runs = self.runs.lock().unwrap();
            let r = runs.get_mut(id).ok_or_else(|| anyhow!("no such run"))?;
            if !r.active() {
                bail!("the run is not active");
            }
            r.cancel_requested = true;
            r.status = "stopping".into();
            drop(runs);
            self.live.lock().unwrap().get(id).and_then(|l| l.pid)
        };
        self.save(id);
        self.push_log(id, "", "WARN", "stop requested from the web UI: open requests finish, then every session is logged out");
        if let Some(pid) = pid {
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
            let me = self.clone();
            let id = id.to_string();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                if me.get(&id).map(|r| r.active()).unwrap_or(false) {
                    me.push_log(&id, "", "WARN", "still running 60 s after the stop request: terminating the process");
                    unsafe {
                        libc::kill(pid as i32, libc::SIGKILL);
                    }
                }
            });
        }
        Ok(())
    }

    pub fn new_id() -> String {
        format!("{}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"), store::hex(&super::config::random_bytes::<2>()))
    }

    /// Starts a collection, a check or an upload; returns the run id.
    pub fn start(self: &Arc<Self>, kind: &str, options: serde_json::Value) -> Result<String> {
        self.start_from(kind, options, None)
    }

    /// `origin`: the schedule (id, name) that started it.
    pub fn start_from(self: &Arc<Self>, kind: &str, options: serde_json::Value, origin: Option<(String, String)>) -> Result<String> {
        let id = Self::new_id();
        let mut cwd = self.cfg.data.clone();
        let (args, input, output, map, tz, anonymized) = match kind {
            "collect" => {
                let o: CollectOptions = serde_json::from_value(options.clone()).map_err(|e| anyhow!("invalid options: {e}"))?;
                if let Some(a) = self.active_collect() {
                    bail!("collection {a} is still running: wait for it to finish or stop it first");
                }
                let (a, out, map) = collect_args(&self.cfg, &o, &id)?;
                std::fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
                (a, o.input.clone(), self.rel(&out.display().to_string()), map, o.timezone.clone(), o.anonymize)
            }
            "check" => {
                let o: CheckOptions = serde_json::from_value(options.clone()).map_err(|e| anyhow!("invalid options: {e}"))?;
                (check_args(&self.cfg, &o)?, o.input.clone(), String::new(), None, String::new(), false)
            }
            "upload" => {
                let o: UploadOptions = serde_json::from_value(options.clone()).map_err(|e| anyhow!("invalid options: {e}"))?;
                if let Some(a) = self.active_collect() {
                    bail!("collection {a} is still running: upload after it finishes (or choose destinations in the collection options)");
                }
                cwd = self.cfg.exports();
                (upload_args(&self.cfg, &o)?, String::new(), String::new(), None, String::new(), false)
            }
            _ => bail!("unknown run type"),
        };
        let run = Run {
            id: id.clone(),
            kind: kind.into(),
            status: "starting".into(),
            created: now(),
            input,
            options,
            command: if kind == "upload" { command_line(&absolute_paths(&args, &self.cfg.exports())) } else { command_line(&args) },
            output,
            anon_map: map.as_ref().map(|m| m.file_name().unwrap().to_string_lossy().to_string()),
            timezone: tz,
            anonymized,
            schedule_name: origin.as_ref().map(|o| o.1.clone()).unwrap_or_default(),
            schedule: origin.map(|o| o.0),
            ..Default::default()
        };
        self.runs.lock().unwrap().insert(id.clone(), run);
        self.live.lock().unwrap().insert(id.clone(), Live { pid: None, log: Vec::new() });
        self.save(&id);
        let mut cmd = tokio::process::Command::new(&self.exe);
        cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir(&cwd).env("VEATC_TMP", self.cfg.tmp()).kill_on_drop(false);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.finish(&id, None, Some(format!("cannot start {}: {e}", self.exe.display())));
                bail!("cannot start the collector process: {e}");
            }
        };
        if let Some(l) = self.live.lock().unwrap().get_mut(&id) {
            l.pid = child.id();
        }
        self.update(&id, |r| r.status = "running".into());
        let stdout = child.stdout.take().expect("stdout");
        let stderr = child.stderr.take().expect("stderr");
        let me = self.clone();
        let rid = id.clone();
        tokio::spawn(async move {
            let me2 = me.clone();
            let rid2 = rid.clone();
            let err_task = tokio::spawn(async move {
                let mut last = String::new();
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let l = l.trim().to_string();
                    if l.is_empty() {
                        continue;
                    }
                    let level = if l.starts_with("error") { "ERROR" } else { "WARN" };
                    me2.push_log(&rid2, "", level, &l);
                    last = l;
                }
                last
            });
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                match serde_json::from_str::<serde_json::Value>(&l) {
                    Ok(v) => me.event(&rid, &v),
                    Err(_) if !l.trim().is_empty() => me.push_log(&rid, "", "INFO", l.trim()),
                    Err(_) => {}
                }
            }
            let status = child.wait().await.ok();
            let last_err = err_task.await.unwrap_or_default();
            let code = status.and_then(|s| s.code());
            me.finish(&rid, code, if last_err.starts_with("error") { Some(last_err.trim_start_matches("error: ").to_string()) } else { None });
        });
        Ok(id)
    }

    fn row<'a>(r: &'a mut Run, vc: &str) -> &'a mut VcRow {
        if let Some(i) = r.vcenters.iter().position(|x| x.vc == vc) {
            return &mut r.vcenters[i];
        }
        r.vcenters.push(VcRow { vc: vc.into(), status: "queued".into(), ..Default::default() });
        r.vcenters.last_mut().unwrap()
    }

    fn event(&self, id: &str, v: &serde_json::Value) {
        let ev = v["ev"].as_str().unwrap_or("");
        let vc = v["vc"].as_str().unwrap_or("").to_string();
        match ev {
            "start" => self.update(id, |r| {
                if let Some(a) = v["vcenters"].as_array() {
                    for x in a {
                        if let Some(s) = x.as_str() {
                            Self::row(r, s);
                        }
                    }
                }
                if let Some(t) = v["timezone"].as_str() {
                    r.timezone = t.into();
                }
            }),
            "phase" | "progress" => self.update(id, |r| {
                let row = Self::row(r, &vc);
                row.status = "running".into();
                row.phase = v["phase"].as_str().unwrap_or("").into();
                if ev == "progress" {
                    row.done = v["done"].as_u64().unwrap_or(0) as usize;
                    row.total = v["total"].as_u64().unwrap_or(0) as usize;
                }
            }),
            "log" => self.push_log(id, &vc, v["level"].as_str().unwrap_or("INFO"), v["msg"].as_str().unwrap_or("")),
            "done" => {
                let o = &v["outcome"];
                let export = o["export"].as_str().map(|s| self.rel(s));
                let csv_dir = o["csv_dir"].as_str().map(|s| self.rel(s));
                let folder = o["debug_log"].as_str().map(|s| self.rel(s)).and_then(|p| Path::new(&p).parent().map(|x| x.to_string_lossy().to_string()));
                self.update(id, |r| {
                    let row = Self::row(r, &vc);
                    row.status = o["status"].as_str().unwrap_or("failed").into();
                    row.phase = String::new();
                    row.vms = o["vms"].as_u64().unwrap_or(0);
                    row.hosts = o["hosts"].as_u64().unwrap_or(0);
                    row.instances = o["instances"].as_u64().unwrap_or(0);
                    row.certificates = o["certificates"].as_u64().unwrap_or(0);
                    row.items = o["items"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    row.findings = o["findings"].as_u64().unwrap_or(0);
                    row.seconds = o["seconds"].as_f64().unwrap_or(0.0);
                    row.message = o["message"].as_str().unwrap_or("").into();
                    row.warnings = o["warnings"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    row.export = export;
                    row.csv_dir = csv_dir;
                    row.folder = folder;
                    row.version = o["vcenter_version"].as_str().unwrap_or("").into();
                    row.user = o["user"].as_str().unwrap_or("").into();
                    row.read_only = o["read_only"].as_bool();
                    if row.total > 0 && row.status.starts_with("ok") {
                        row.done = row.total;
                    }
                });
                self.save(id);
            }
            "check" => self.update(id, |r| {
                let row = Self::row(r, &vc);
                let ok = v["ok"].as_bool().unwrap_or(false);
                row.status = if ok { "ok".into() } else { "failed".into() };
                row.message = v["message"].as_str().unwrap_or("").into();
            }),
            "finish" => {
                let summary = v["summary"].as_str().map(|s| self.rel(s));
                self.update(id, |r| {
                    r.ok = v["ok"].as_u64().unwrap_or(0) as usize;
                    r.failed = v["failed"].as_u64().unwrap_or(0) as usize;
                    r.cancelled = v["cancelled"].as_u64().unwrap_or(0) as usize;
                    r.uploaded = v["uploaded"].as_u64().unwrap_or(0) as usize;
                    r.upload_failed = v["upload_failed"].as_u64().unwrap_or(0) as usize;
                    r.pruned = v["pruned"].as_u64().unwrap_or(0) as usize;
                    r.retention_failed = v["retention_failed"].as_u64().unwrap_or(0) as usize;
                    r.summary = summary;
                });
            }
            "upload" => {
                if let Ok(u) = serde_json::from_value::<crate::upload::UploadResult>(v["result"].clone()) {
                    self.update(id, |r| {
                        let row = Self::row(r, &vc);
                        match row.uploads.iter_mut().find(|x| x.dest_id == u.dest_id) {
                            Some(x) => *x = u,
                            None => row.uploads.push(u),
                        }
                    });
                    self.save(id);
                }
            }
            "retention" => {
                if let Ok(x) = serde_json::from_value::<crate::upload::Retention>(v["result"].clone()) {
                    self.update(id, |r| Self::row(r, &vc).retention = Some(x));
                    self.save(id);
                }
            }
            "cancelling" => self.update(id, |r| r.status = "stopping".into()),
            _ => {}
        }
    }

    fn finish(&self, id: &str, code: Option<i32>, err: Option<String>) {
        self.update(id, |r| {
            r.exit_code = code;
            r.finished = Some(now());
            r.seconds = (r.finished.unwrap_or(r.created) - r.created) as f64;
            if r.kind == "check" {
                r.ok = r.vcenters.iter().filter(|v| v.status == "ok").count();
                r.failed = r.vcenters.iter().filter(|v| v.status == "failed").count();
            }
            for v in r.vcenters.iter_mut() {
                if matches!(v.status.as_str(), "queued" | "running") {
                    v.status = if r.cancel_requested { "cancelled".into() } else { "failed".into() };
                    if v.message.is_empty() {
                        v.message = if r.cancel_requested { "stopped before it finished".into() } else { "the collector process ended unexpectedly".into() };
                    }
                }
            }
            r.status = match code {
                _ if r.cancel_requested => "cancelled".into(),
                Some(0) => "completed".into(),
                Some(2) => "completed-with-errors".into(),
                Some(130) => "cancelled".into(),
                _ => "failed".into(),
            };
            if r.kind == "upload" {
                r.uploaded = r.vcenters.iter().flat_map(|v| v.uploads.iter()).filter(|u| u.status == "ok").count();
                r.upload_failed = r.vcenters.iter().flat_map(|v| v.uploads.iter()).filter(|u| u.status == "failed").count();
            }
            for v in r.vcenters.iter_mut() {
                for u in v.uploads.iter_mut().filter(|u| u.status == "uploading") {
                    u.status = if r.cancel_requested { "cancelled".into() } else { "failed".into() };
                }
            }
            if let Some(e) = err {
                r.message = e;
            } else if r.upload_failed > 0 && r.message.is_empty() {
                r.message = format!("{} upload(s) failed: see the vCenter rows", r.upload_failed);
            } else if r.status == "failed" && r.message.is_empty() {
                r.message = format!("the collector process ended with exit code {}", code.map(|c| c.to_string()).unwrap_or_else(|| "unknown (killed)".into()));
            }
        });
        self.save(id);
        // keep the in-memory log until the next run; disk has the full copy
        if let Some(l) = self.live.lock().unwrap().get_mut(id) {
            l.pid = None;
        }
        let active: Vec<String> = self.runs.lock().unwrap().values().filter(|r| r.active()).map(|r| r.id.clone()).collect();
        self.live.lock().unwrap().retain(|k, _| active.contains(k) || k == id);
    }
}

/// Runs `veat-collector compare` on an uploaded reference export and a collector export.
pub async fn compare(exe: &Path, reference: &Path, collector: &Path, values: bool) -> Result<(i32, String)> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("compare").arg(reference).arg(collector);
    if values {
        cmd.arg("--values");
    }
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(15 * 60), cmd.output()).await.map_err(|_| anyhow!("the comparison took longer than 15 minutes"))??;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        text.push_str(&err);
    }
    if text.len() > 4 * 1024 * 1024 {
        text.truncate(4 * 1024 * 1024);
        text.push_str("\n… report truncated at 4 MB");
    }
    let refname = reference.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok((out.status.code().unwrap_or(1), text.replace(&reference.display().to_string(), &refname)))
}

#[allow(dead_code)]
pub type LogTail = VecDeque<LogLine>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn args_and_command_line() {
        let d = tempfile::tempdir().unwrap();
        let cfg = WebConfig::load(Path::new("/nonexistent.toml"), Some("127.0.0.1:1"), Some(d.path()));
        // a missing non-default config file is an error
        assert!(cfg.is_err());
        let cfg = WebConfig::load(Path::new(super::super::config::DEFAULT_CONFIG), Some("127.0.0.1:1"), Some(d.path()));
        let cfg = match cfg {
            Ok(c) => c,
            Err(_) => return, // a real /etc/veat-collector/web.toml on this machine
        };
        cfg.ensure_dirs().unwrap();
        std::fs::write(cfg.inputs().join("prod.csv"), "fqdn,ip,username,password\nvc1.local,,u,p\n").unwrap();
        let mut o = CollectOptions { input: "prod.csv".into(), ..Default::default() };
        let (a, out, map) = collect_args(&cfg, &o, "r1").unwrap();
        assert_eq!(out, cfg.exports());
        assert!(map.is_none());
        assert_eq!(command_line(&a), format!("veat-collector collect -i {} -o {} --parallel 50 --timeout 600", cfg.inputs().join("prod.csv").display(), cfg.exports().display()));
        o.anonymize = true;
        o.verify_tls = false;
        o.csv = true;
        o.xlsx = false;
        o.timezone = "Asia/Riyadh".into();
        o.output = "q4".into();
        o.vm_batch = 200;
        let (a, out, map) = collect_args(&cfg, &o, "r2").unwrap();
        let s = command_line(&a);
        assert!(out.ends_with("exports/q4"));
        assert!(map.unwrap().ends_with("maps/r2.csv"));
        for f in ["--anonymize", "--anon-key-file", "--anon-map", "--bypass-ssl-check", "--csv", "--no-xlsx", "--timezone Asia/Riyadh", "--vm-batch 200"] {
            assert!(s.contains(f), "{f} missing in {s}");
        }
        assert!(cfg.anon_key().exists());
        o.output = "../x".into();
        assert!(collect_args(&cfg, &o, "r3").is_err());
        o.output = String::new();
        o.parallel = 51;
        assert!(collect_args(&cfg, &o, "r3").is_err());
        o.parallel = 5;
        o.input = "missing.csv".into();
        assert!(collect_args(&cfg, &o, "r3").is_err());
        assert!(serde_json::from_value::<CollectOptions>(serde_json::json!({"input": "a.csv", "bogus": 1})).is_err());
    }
}
