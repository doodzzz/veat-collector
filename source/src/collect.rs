//! Collects one vCenter end to end and writes its export workbook.

use crate::anon::Anon;
use crate::cell::Cell;
use crate::events::{self, or_cancel};
use crate::fileinfo;
use crate::gpu;
use crate::health::{Health, Thresholds};
use crate::hostrows::{self, Rows};
use crate::input::Target;
use crate::inv::{self, Inv};
use crate::invrows;
use crate::log::Log;
use crate::privileges;
use crate::schema::{self, Dynamic, Sheet};
use crate::rest;
use crate::tags;
use crate::util;
use crate::vim::{self, explain_fault, explain_http_error, Fault, MoRef, TlsOptions, Vim};
use crate::vmrows::{self, VmCtx};
use crate::wcp;
use crate::writer::Book;
use anyhow::{anyhow, Context, Result};
use futures::stream::{self, StreamExt};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the CSV list points at.
#[derive(clap::ValueEnum, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Source {
    /// vCenter Server (the vCenter workbook)
    #[default]
    Vcenter,
    /// VMware Cloud Director, provider account user@System (the Cloud Director workbook)
    Vcd,
    /// VCF Operations 9.1 or later (the VCF Operations workbook: fleet, certificates, passwords)
    Vcfops,
    /// NSX Manager (the NSX workbook: fabric, routing, segments, VPCs, security)
    Nsx,
    /// SDDC Manager (the SDDC Manager workbook: domains, clusters, hosts, network pools)
    Sddcm,
    /// VCF Automation 9 provider (the VCF Automation workbook: organizations, regions, quotas)
    Vcfa,
    /// Avi Load Balancer Controller (the Avi workbook: clouds, SE groups, virtual services)
    Avi,
    /// VCF Protection and Recovery: Site Recovery Manager / vSphere Replication (the recovery workbook)
    Recovery,
    /// VCF Operations for logs (the logs workbook: integrations, forwarders, licenses)
    Logs,
}

impl Source {
    /// Name used in summaries, file names and the web service.
    pub fn key(self) -> &'static str {
        match self {
            Source::Vcenter => "vcenter",
            Source::Vcd => "vcd",
            Source::Vcfops => "vcfops",
            Source::Nsx => "nsx",
            Source::Sddcm => "sddcm",
            Source::Vcfa => "vcfa",
            Source::Avi => "avi",
            Source::Recovery => "recovery",
            Source::Logs => "logs",
        }
    }

    pub const ALL: [Source; 9] = [Source::Vcenter, Source::Vcd, Source::Vcfops, Source::Nsx, Source::Sddcm, Source::Vcfa, Source::Avi, Source::Recovery, Source::Logs];

    pub fn from_key(k: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.key() == k.trim().to_ascii_lowercase())
    }

    /// Product name: "vCenter", "Cloud Director", "NSX Manager", ...
    pub fn label(self) -> &'static str {
        match self {
            Source::Vcenter => "vCenter",
            Source::Vcd => "Cloud Director",
            Source::Vcfops => "VCF Operations",
            s => crate::api::meta(s).map(|m| m.label).unwrap_or(""),
        }
    }

    /// Plural used in progress lines: "vCenter(s)", "Cloud Director site(s)", ...
    pub fn plural(self) -> &'static str {
        match self {
            Source::Vcenter => "vCenter(s)",
            Source::Vcd => "Cloud Director site(s)",
            Source::Vcfops => "VCF Operations",
            s => crate::api::meta(s).map(|m| m.plural).unwrap_or(""),
        }
    }

    /// A JSON API source (`crate::api`).
    pub fn is_api(self) -> bool {
        crate::api::meta(self).is_some()
    }
}

pub struct Opts {
    pub source: Source,
    pub out: PathBuf,
    pub tls: TlsOptions,
    pub timeout: Duration,
    pub anon: Option<Arc<Anon>>,
    pub csv: bool,
    pub xlsx: bool,
    pub tags: bool,
    pub custom_fields: bool,
    pub file_info: bool,
    pub file_info_timeout: Duration,
    pub thresholds: Thresholds,
    pub vm_batch: usize,
    pub vm_parallel: usize,
    /// VCF Operations: certificates expiring within this many days are reported.
    pub cert_warn_days: u32,
    /// VCF Operations: passwords expiring within this many days are reported.
    pub password_warn_days: u32,
    /// vCenter: also collect the deeper configuration sheets (`deep`).
    pub deep: bool,
    pub quiet: bool,
}

#[derive(Serialize, Default, Clone)]
pub struct Outcome {
    pub vcenter: String,
    pub ip: String,
    pub status: String,
    pub message: String,
    pub vcenter_version: String,
    pub user: String,
    pub read_only: Option<bool>,
    pub vms: usize,
    pub hosts: usize,
    /// Physical GPUs (vHostGPU rows).
    pub gpus: usize,
    pub clusters: usize,
    pub datastores: usize,
    pub seconds: f64,
    pub soap_calls: u64,
    pub megabytes_received: f64,
    pub export: Option<String>,
    pub csv_dir: Option<String>,
    pub debug_log: String,
    pub warnings: Vec<String>,
    pub anonymized: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uploads: Vec<crate::upload::UploadResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<crate::upload::Retention>,
    /// "vcd" for a Cloud Director (absent for vCenter).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Cloud Director: organizations and org VDCs.
    #[serde(skip_serializing_if = "is_zero")]
    pub orgs: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub vdcs: usize,
    /// VCF Operations: VCF instances, domains, certificates and password accounts.
    #[serde(skip_serializing_if = "is_zero")]
    pub instances: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub domains: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub certificates: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub passwords: usize,
    /// VCF Operations: certificates and passwords expired, or expiring within the warning windows.
    #[serde(skip_serializing_if = "is_zero")]
    pub certificates_expired: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub certificates_expiring: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub passwords_expired: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub passwords_expiring: usize,
    /// JSON API sources: what was read ("12 segments", ...), and the Health sheet findings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub findings: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn describe(e: &anyhow::Error, host: &str, port: u16) -> String {
    for cause in e.chain() {
        if let Some(f) = cause.downcast_ref::<Fault>() {
            return explain_fault(f);
        }
        if let Some(h) = cause.downcast_ref::<reqwest::Error>() {
            return explain_http_error(h, host, port);
        }
    }
    format!("{e:#}")
}

pub async fn run(t: Target, o: Arc<Opts>) -> Outcome {
    let key = t.sdk_server();
    let out = run_inner(t, o).await;
    events::emit(serde_json::json!({"ev": "done", "vc": key, "outcome": out}));
    out
}

async fn run_inner(t: Target, o: Arc<Opts>) -> Outcome {
    let started = Instant::now();
    let dir = o.out.join(t.dir_name());
    let mut out = Outcome {
        vcenter: t.server(),
        ip: t.ip.map(|i| i.to_string()).unwrap_or_default(),
        anonymized: o.anon.is_some(),
        ..Default::default()
    };
    if events::cancelled() {
        out.status = "cancelled".into();
        out.message = "cancelled before this vCenter started".into();
        return out;
    }
    if o.source != Source::Vcenter {
        out.source = Some(o.source.key().into());
    }
    events::phase(&t.sdk_server(), "starting");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        out.status = "failed".into();
        out.message = format!("cannot create output directory {}: {e}", dir.display());
        return out;
    }
    let log_path = dir.join("veat-collector-debug.log");
    out.debug_log = log_path.display().to_string();
    let log = match Log::open(&log_path, &t.sdk_server(), o.quiet) {
        Ok(l) => Arc::new(l),
        Err(e) => {
            out.status = "failed".into();
            out.message = format!("cannot open {}: {e}", log_path.display());
            return out;
        }
    };
    log.info(format!(
        "start: VEAT Collector {} -> https://{}:{}{} as {}",
        env!("CARGO_PKG_VERSION"),
        t.host(),
        t.port,
        t.ip.map(|i| format!(" (connecting to {i})")).unwrap_or_default(),
        t.username
    ));
    log.debug(format!(
        "options: tls_bypass={} ca_bundles={} timeout={}s anonymize={} csv={} xlsx={} tags={} custom_attributes={} file_info={} vm_batch={} vm_parallel={}",
        o.tls.bypass,
        o.tls.ca_bundle.len(),
        o.timeout.as_secs(),
        o.anon.is_some(),
        o.csv,
        o.xlsx,
        o.tags,
        o.custom_fields,
        o.file_info,
        o.vm_batch,
        o.vm_parallel
    ));
    let res = if o.source == Source::Vcd {
        crate::vcd::collect(&t, &o, &dir, log.clone(), &mut out).await
    } else if o.source == Source::Vcfops {
        crate::vcfops::collect(&t, &o, &dir, log.clone(), &mut out).await
    } else if o.source.is_api() {
        crate::api::collect(&t, &o, &dir, log.clone(), &mut out).await
    } else {
        collect(&t, &o, &dir, log.clone(), &mut out).await
    };
    out.seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    match res {
        Ok(()) => {
            out.status = if out.warnings.is_empty() { "ok".into() } else { "ok-with-warnings".into() };
            if o.source.is_api() {
                log.info(format!("done in {:.1}s: {} -> {}", out.seconds, crate::api::done_line(&out), out.export.clone().or(out.csv_dir.clone()).unwrap_or_default()));
            } else if o.source == Source::Vcfops {
                log.info(format!(
                    "done in {:.1}s: {} VCF instances, {} domains, {} certificates, {} password accounts -> {}",
                    out.seconds,
                    out.instances,
                    out.domains,
                    out.certificates,
                    out.passwords,
                    out.export.clone().or(out.csv_dir.clone()).unwrap_or_default()
                ));
            } else if o.source == Source::Vcd {
                log.info(format!(
                    "done in {:.1}s: {} organizations, {} org VDCs, {} VMs, {} hosts -> {}",
                    out.seconds,
                    out.orgs,
                    out.vdcs,
                    out.vms,
                    out.hosts,
                    out.export.clone().or(out.csv_dir.clone()).unwrap_or_default()
                ));
            } else {
                log.info(format!(
                    "done in {:.1}s: {} VMs, {} hosts, {} clusters, {} datastores -> {}",
                    out.seconds,
                    out.vms,
                    out.hosts,
                    out.clusters,
                    out.datastores,
                    out.export.clone().or(out.csv_dir.clone()).unwrap_or_default()
                ));
            }
        }
        Err(e) if events::is_cancel(&e) => {
            out.status = "cancelled".into();
            out.message = "cancelled by the operator; partial files were removed".into();
            log.warn("CANCELLED: stopped by the operator; nothing was written for this run");
        }
        Err(e) => {
            out.status = "failed".into();
            out.message = describe(&e, &t.host(), t.port);
            log.error(format!("FAILED: {}", out.message));
            log.debug(format!("error detail: {e:?}"));
        }
    }
    let summary = dir.join("collection-summary.json");
    if let Ok(j) = serde_json::to_string_pretty(&out) {
        let _ = std::fs::write(summary, j);
    }
    log.flush();
    out
}

async fn collect(t: &Target, o: &Opts, dir: &std::path::Path, log: Arc<Log>, out: &mut Outcome) -> Result<()> {
    let host = t.host();
    let http = vim::build_http(&host, t.port, t.ip, &o.tls, o.timeout)?;
    let vim = Vim::new(http.clone(), &host, t.port, log.clone());

    let vc = t.sdk_server();
    // 1. Service content (no login needed) — proves the endpoint is a vSphere SDK.
    events::phase(&vc, "connecting");
    let tp = Instant::now();
    let sc = or_cancel(async { vim.retrieve_service_content().await.context("cannot reach the vSphere SDK") }).await?;
    let a = &sc.about;
    out.vcenter_version = a.full_name.clone();
    log.info(format!("connected: {} (API {}, instance {})", a.full_name, a.api_version, a.instance_uuid));
    if a.api_type != "VirtualCenter" {
        log.warn(format!("{} is not a vCenter Server (apiType {}); collecting what a standalone host exposes", t.server(), a.api_type));
    }
    if !vim::api_at_least(&a.api_version, "6.5") {
        log.warn(format!("vSphere API {} is older than 6.5; some columns will be empty", a.api_version));
    }
    log.debug(format!("service content in {} ms", tp.elapsed().as_millis()));
    let root = sc.root_folder.clone().ok_or_else(|| anyhow!("vCenter returned no root folder"))?;

    // 2. Login.
    events::phase(&vc, "login");
    let session = vim.login(&t.username, &t.password).await.context("login failed")?;
    let user = session.string("userName").unwrap_or_else(|| t.username.clone());
    out.user = user.clone();
    log.info(format!("logged in as {user}"));
    let session_key = session.string("key").unwrap_or_default();

    let result = or_cancel(async {
        // 3. Read-only privilege check.
        events::phase(&vc, "privileges");
        match privileges::check(&vim, &root, &user, &session_key).await {
            Ok(pc) => {
                log.debug(format!("privileges at the root folder ({}): {}", pc.method, pc.privileges.join(", ")));
                out.read_only = Some(pc.read_only());
                if !pc.can_read_root {
                    let w = "the account has no System.Read on the vCenter root folder: assign the Read-only role at the root with 'Propagate to children', otherwise the export will be incomplete".to_string();
                    log.warn(&w);
                    out.warnings.push(w);
                }
                if !pc.tolerated.is_empty() {
                    log.info(format!("account also holds read-only privileges used for vLicense/vFileInfo: {}", pc.tolerated.join(", ")));
                }
                // Any account is fine (the collector only reads): the privileges are logged, not judged.
                if pc.read_only() {
                    log.info("account has the Read-only role");
                } else {
                    log.info(format!(
                        "account holds {} privilege(s) beyond the Read-only role ({}{}); the collector only reads",
                        pc.extra.len(),
                        pc.extra.iter().take(8).cloned().collect::<Vec<_>>().join(", "),
                        if pc.extra.len() > 8 { ", ..." } else { "" }
                    ));
                }
            }
            Err(e) => {
                let w = format!("could not verify the account's privileges: {e}");
                log.warn(&w);
                out.warnings.push(w);
            }
        }

        // 4. Inventory in parallel with the REST reads (tags, Supervisors and VPCs).
        events::phase(&vc, "inventory");
        let ti = Instant::now();
        let server = t.sdk_server();
        let api_version = sc.about.api_version.clone();
        let rest_fut = async {
            if !o.tags && !o.deep && !vim::api_at_least(&api_version, "7.0") {
                return (None, wcp::Wcp::default(), None, crate::api::Data::default());
            }
            let base = if t.port == 443 { format!("https://{host}") } else { format!("https://{host}:{}", t.port) };
            let api = match rest::Rest::login(&http, &base, &t.username, &t.password, &log).await {
                Ok(a) => a,
                Err(e) => {
                    if o.tags {
                        log.info(format!("tags not collected: {e}"));
                    }
                    let w = if vim::api_at_least(&api_version, "7.0") {
                        Some(format!("Supervisor and VPC details not collected: {e}"))
                    } else {
                        None
                    };
                    return (None, wcp::Wcp::default(), w, crate::api::Data::default());
                }
            };
            let tw = Instant::now();
            let (tag_map, w, deep_rest) = futures::join!(
                async {
                    if !o.tags {
                        return None;
                    }
                    match tags::fetch(&api, &log).await {
                        Ok(m) => Some(m),
                        Err(e) => {
                            log.info(format!("tags not collected: {e}"));
                            None
                        }
                    }
                },
                async {
                    let w = wcp::fetch(&api, &api_version, &log).await;
                    log.info(format!("Supervisor/VPC: {} ({} ms)", w.counts(), tw.elapsed().as_millis()));
                    w
                },
                async {
                    if o.deep { crate::deep::rest_reads(&api, &log).await } else { crate::api::Data::default() }
                }
            );
            api.logout().await;
            (tag_map, w, None, deep_rest)
        };
        let (inv_res, (tag_map, wcp_data, rest_warning, deep_rest)) = futures::join!(inv::gather(&vim, &root, o.anon.as_deref(), &server), rest_fut);
        let (mut inv, view) = inv_res?;
        if let Some(m) = tag_map {
            inv.tags = m;
        }
        inv.warnings.extend(rest_warning);
        inv.warnings.extend(wcp_data.warnings.iter().map(|w| format!("Supervisor/VPC: {w}")));
        for w in &inv.warnings {
            log.warn(w);
        }
        out.warnings.extend(inv.warnings.iter().cloned());
        log.info(format!(
            "inventory: {} VMs, {} clusters, {} datastores, {} resource pools/vApps, {} DV switches, {} DV port groups, {} tagged objects ({} ms)",
            inv.vms.len(),
            inv.clusters.len(),
            inv.datastores.len(),
            inv.pools.len(),
            inv.dvs.len(),
            inv.dvpgs.len(),
            inv.tags.len(),
            ti.elapsed().as_millis()
        ));
        out.vms = inv.vms.len();
        out.clusters = inv.clusters.len();
        out.datastores = inv.datastores.len();
        host_licenses(&vim, &mut inv).await;

        // 5. Dynamic columns.
        let mut d = Dynamic::default();
        if o.custom_fields {
            d.vm_fields = inv.field_names(&["VirtualMachine"]);
            d.host_fields = inv.field_names(&["HostSystem"]);
            d.cluster_fields = inv.field_names(&["ClusterComputeResource"]);
            d.datastore_fields = inv.field_names(&["Datastore"]);
        }
        d.vm_tags = inv.tag_categories(&["VirtualMachine"]);
        d.host_tags = inv.tag_categories(&["HostSystem"]);
        d.cluster_tags = inv.tag_categories(&["ClusterComputeResource"]);
        d.rp_tags = inv.tag_categories(&["ResourcePool", "VirtualApp"]);
        d.datastore_tags = inv.tag_categories(&["Datastore"]);
        d.dvs_tags = inv.tag_categories(&["VmwareDistributedVirtualSwitch", "DistributedVirtualSwitch"]);
        d.dvpg_tags = inv.tag_categories(&["DistributedVirtualPortgroup"]);

        // 6. Workbook (and the CSV folder of the same run, named after the same timestamp).
        let stamp = util::now_fixed().format("%Y-%m-%d_%H.%M.%S").to_string();
        let prefix = schema::export_prefix();
        let base = schema::export_name(&prefix, &t.dir_name(), &stamp);
        let xlsx_path = dir.join(format!("{base}.xlsx"));
        let csv_dir = if o.csv { Some(dir.join(format!("{base}_csv"))) } else { None };
        // rust_xlsxwriter panics when it cannot create its temporary files: turn that into an error
        let deep_defs: Vec<crate::writer::SheetDef> = if o.deep { crate::deep::layout().iter().map(|b| b.def()).collect() } else { Vec::new() };
        let mut book = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Book::create_with(&xlsx_path, csv_dir.as_deref(), dir, &d, o.xlsx, deep_defs)))
            .map_err(|_| anyhow!("cannot create the workbook's temporary files in {} (disk full or too many open files?)", dir.display()))??;
        let mut health = Health::default();

        // 7. Hosts (and their adapters, switches, VMkernel ports, paths).
        events::phase(&vc, "hosts");
        let th = Instant::now();
        let mut host_health = Health::default();
        let hosts = hostrows::collect_hosts(&vim, &view, &inv, o.anon.as_deref(), &d, &o.thresholds, &mut host_health)
            .await
            .context("cannot read ESX hosts")?;
        out.hosts = hosts.count;
        log.info(format!(
            "hosts: {} read, {} GPU(s), {} local disk(s) / NVMe device(s) ({} ms)",
            hosts.count,
            hosts.gpus.len(),
            hosts.disks.len(),
            th.elapsed().as_millis()
        ));

        // 8. VMs, streamed in name order.
        events::progress(&vc, "vms", 0, inv.vms.len());
        let tv = Instant::now();
        let mut vm_files: HashSet<String> = HashSet::new();
        let (written, gpu_users) =
            stream_vms(&vim, &vc, &inv, &d, &hosts.pg_switch, &hosts.gpu_index, o, &mut book, &mut health, &mut vm_files, &log, out).await?;
        log.info(format!("VMs: {written} written ({} ms)", tv.elapsed().as_millis()));
        // vHealth lists VM findings first, then hosts, clusters and datastores.
        health.rows.extend(host_health.rows);

        // 9. The other tabs.
        events::phase(&vc, "tabs");
        put(&mut book, Sheet::VSource, vec![(String::new(), invrows::vsource(&inv, &sc.about))])?;
        put(&mut book, Sheet::VRp, invrows::vrp(&inv, &d))?;
        put(&mut book, Sheet::VCluster, invrows::vcluster(&inv, &d, &mut health))?;
        put(&mut book, Sheet::VHost, hosts.host)?;
        put(&mut book, Sheet::VHba, hosts.hba)?;
        put(&mut book, Sheet::VNic, hosts.nic)?;
        put(&mut book, Sheet::VSwitch, hosts.vswitch)?;
        put(&mut book, Sheet::VPort, hosts.port)?;
        put(&mut book, Sheet::DvSwitch, invrows::dvswitch(&inv, &d))?;
        put(&mut book, Sheet::DvPort, invrows::dvport(&inv, &d))?;
        put(&mut book, Sheet::VScVmk, hosts.vmk)?;
        put(&mut book, Sheet::VDatastore, invrows::vdatastore(&inv, &d, &o.thresholds, &mut health))?;
        put(&mut book, Sheet::VMultiPath, hosts.multipath)?;
        put(&mut book, Sheet::VLicense, invrows::vlicense(&inv))?;
        if o.file_info {
            events::phase(&vc, "fileinfo");
            let tf = Instant::now();
            let names: HashMap<String, String> = match &o.anon {
                Some(_) => inv.vms.iter().map(|v| (v.real_name.clone(), v.name.clone())).collect(),
                None => HashMap::new(),
            };
            let fc = fileinfo::FileCtx { inv: &inv, vm_files: &vm_files, names: &names };
            let rows = fileinfo::collect(&vim, &fc, &mut health, o.file_info_timeout).await;
            log.info(format!("vFileInfo: {} files ({} ms)", rows.len(), tf.elapsed().as_millis()));
            put(&mut book, Sheet::VFileInfo, rows)?;
        }
        out.gpus = hosts.gpus.len();
        put(&mut book, Sheet::VHostGpu, gpu::host_rows(hosts.gpus, &gpu_users))?;
        put(&mut book, Sheet::VHostDisk, hosts.disks)?;
        if o.deep {
            events::phase(&vc, "configuration");
            let tc = Instant::now();
            let dd = crate::deep::gather(&vim, &inv, &hosts.raw, &log).await;
            let dns_rows = crate::deep::dns(&t.server(), &dd).await;
            let ctx = crate::api::Ctx { anon: o.anon.as_deref(), server: inv.server.clone(), version: String::new(), label: "VI SDK Server", cert_warn_days: o.cert_warn_days, now_ms: chrono::Utc::now().timestamp_millis() };
            let built = crate::deep::build(&dd, &deep_rest, &dns_rows, &ctx, &inv.vc_uuid, o.anon.as_deref());
            let base = book.extra_at();
            for (i, b) in built.iter().enumerate() {
                for r in &b.rows {
                    book.row_at(base + i, r)?;
                }
            }
            for (n, m, k) in crate::deep::findings(&dd, &deep_rest, &dns_rows, &ctx) {
                health.add(&n, m, &k);
            }
            let summary: Vec<String> = built.iter().filter(|s| !s.rows.is_empty()).map(|s| format!("{} {}", s.name, s.rows.len())).collect();
            log.info(format!("configuration: {} ({} ms)", summary.join(", "), tc.elapsed().as_millis()));
        }
        let wr = wcp::rows(&wcp_data, &inv, o.anon.as_deref(), &mut health);
        put(&mut book, Sheet::VSupervisor, wr.supervisor)?;
        put(&mut book, Sheet::VSupervisorNet, wr.network)?;
        put(&mut book, Sheet::VSupervisorService, wr.service)?;
        put(&mut book, Sheet::VNamespace, wr.namespace)?;
        put(&mut book, Sheet::VVmClass, wr.vm_class)?;
        put(&mut book, Sheet::VZone, wr.zone)?;
        put(&mut book, Sheet::VNsxProject, wr.project)?;
        put(&mut book, Sheet::VVpc, wr.vpc)?;
        put(&mut book, Sheet::VVpcSubnet, wr.subnet)?;
        put(&mut book, Sheet::VVpcProfile, wr.profile)?;
        put(&mut book, Sheet::VIpBlock, wr.ip_block)?;
        let sdk = [Cell::from(inv.server.clone()), Cell::from(inv.vc_uuid.clone())];
        for (name, msg, kind) in &health.rows {
            book.row(Sheet::VHealth, &[Cell::from(name.clone()), Cell::from(msg.clone()), Cell::from(kind.clone()), sdk[0].clone(), sdk[1].clone()])?;
        }
        book.row(
            Sheet::VMetaData,
            &[
                Cell::from(schema::major_version()),
                Cell::s(env!("CARGO_PKG_VERSION")),
                Cell::D(util::now_local()),
                Cell::from(inv.server.clone()),
            ],
        )?;
        let truncated = book.truncated_sheets();
        if !truncated.is_empty() {
            let w = format!("Excel row limit reached on: {} (use --csv for the full data)", truncated.join(", "));
            log.warn(&w);
            out.warnings.push(w);
        }
        events::phase(&vc, "writing");
        let tw = Instant::now();
        let saved = tokio::task::block_in_place(|| book.finish())?;
        if let Some(p) = saved {
            log.info(format!("wrote {} ({} ms)", p.display(), tw.elapsed().as_millis()));
            out.export = Some(p.display().to_string());
        }
        if let Some(c) = csv_dir {
            out.csv_dir = Some(c.display().to_string());
        }
        Ok(view)
    })
    .await;
    // Once the files are written the run counts as complete, even if a stop request arrives now.
    if let Ok(view) = &result {
        vim.destroy_view(view).await;
    }
    let result = result.map(|_| ());
    if events::cancelled() {
        // Do not hang on a slow vCenter while stopping.
        let _ = tokio::time::timeout(Duration::from_secs(15), vim.logout()).await;
    } else {
        vim.logout().await;
    }
    out.soap_calls = vim.calls.load(std::sync::atomic::Ordering::Relaxed);
    out.megabytes_received = (vim.bytes.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0 * 10.0).round() / 10.0;
    log.debug(format!("SOAP calls: {}, received {:.1} MiB", out.soap_calls, out.megabytes_received));
    result
}

fn put(book: &mut Book, sheet: Sheet, mut rows: Rows) -> Result<()> {
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, r) in rows {
        book.row(sheet, &r)?;
    }
    Ok(())
}

async fn host_licenses(vim: &Vim, inv: &mut Inv) {
    if inv.licenses.is_empty() {
        return;
    }
    let Some(lm) = vim.sc.read().unwrap().license_manager.clone() else { return };
    let Ok(Some(o)) = vim.retrieve_one(&lm, &["licenseAssignmentManager"]).await else { return };
    let Some(lam) = o.get("licenseAssignmentManager").and_then(MoRef::from_node) else { return };
    match vim.invoke("QueryAssignedLicenses", &lam, "").await {
        Ok(rv) => {
            for a in rv {
                if let (Some(e), Some(n)) = (a.s("entityId"), a.s("assignedLicense.name")) {
                    inv.host_licenses.entry(e.to_string()).or_default().push(n.to_string());
                }
            }
        }
        Err(e) => vim.log.debug(format!("license assignments not readable: {e}")),
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream_vms(
    vim: &Vim,
    vc: &str,
    inv: &Inv,
    d: &Dynamic,
    pg_switch: &HashMap<(String, String), String>,
    gpus: &gpu::GpuIndex,
    o: &Opts,
    book: &mut Book,
    health: &mut Health,
    vm_files: &mut HashSet<String>,
    log: &Log,
    out: &mut Outcome,
) -> Result<(usize, HashMap<(String, String), Vec<String>>)> {
    let ctx = VmCtx {
        inv,
        anon: o.anon.as_deref(),
        dynamic: d,
        host_pg_switch: pg_switch,
        thresholds: &o.thresholds,
        gpus,
        gpu_users: Default::default(),
    };
    let ids: Vec<MoRef> = inv.vms.iter().map(|v| MoRef::new("VirtualMachine", &v.id)).collect();
    let batches: Vec<Vec<MoRef>> = ids.chunks(o.vm_batch.max(1)).map(|c| c.to_vec()).collect();
    let total_batches = batches.len();
    let mut s = stream::iter(batches.into_iter().enumerate())
        .map(|(i, batch)| async move {
            let mut objs = Vec::new();
            let r = vim
                .retrieve_objects(&batch, "VirtualMachine", vmrows::VM_PATHS, batch.len() as u32, |x| {
                    objs.push(x);
                    Ok(())
                })
                .await;
            (i, batch, r.map(|_| objs))
        })
        .buffered(o.vm_parallel.max(1));
    let mut written = 0usize;
    let mut last_report = Instant::now();
    while let Some((i, batch, res)) = s.next().await {
        let objs = match res {
            Ok(v) => v,
            Err(e) => {
                // A single unreadable VM must not lose the whole batch: retry one by one.
                log.warn(format!("VM batch {}/{} failed ({e:#}); retrying its {} VMs one by one", i + 1, total_batches, batch.len()));
                let mut v = Vec::new();
                for m in &batch {
                    match vim.retrieve_one(m, vmrows::VM_PATHS).await {
                        Ok(Some(x)) => v.push(x),
                        Ok(None) => {}
                        Err(e) => {
                            let name = inv.vm(&m.id).map(|x| x.name.clone()).unwrap_or_default();
                            let w = format!("VM {name} ({}) could not be read and is missing from the export: {e:#}", m.id);
                            log.error(&w);
                            out.warnings.push(w);
                        }
                    }
                }
                v
            }
        };
        let mut by_id: HashMap<String, vim::ObjectContent> = objs.into_iter().map(|x| (x.obj.id.clone(), x)).collect();
        for m in &batch {
            let Some(x) = by_id.remove(&m.id) else {
                log.debug(format!("VM {} disappeared during collection", m.id));
                continue;
            };
            if !x.missing.is_empty() {
                log.debug(format!("VM {}: properties not returned: {:?}", m.id, x.missing));
            }
            if o.file_info
                && let Some(l) = x.get("layoutEx") {
                    for f in l.all("file") {
                        if let Some(n) = f.s("name") {
                            vm_files.insert(fileinfo::norm_path(n));
                        }
                    }
                }
            let vmref = inv.vm_pos.get(&m.id).copied().unwrap_or(written);
            vmrows::write_vm(&ctx, &x, vmref, book, health)?;
            written += 1;
        }
        events::progress(vc, "vms", written, inv.vms.len());
        if last_report.elapsed() > Duration::from_secs(15) {
            log.info(format!("VMs: {written}/{} written", inv.vms.len()));
            last_report = Instant::now();
        }
    }
    Ok((written, ctx.gpu_users.into_inner()))
}
