//! VEAT-Collector — collects vCenter inventory into export workbooks for VEAT.
#![recursion_limit = "256"]

mod anon;
mod api;
mod cloud;
mod cell;
mod disks;
mod collect;
mod compare;
mod deep;
mod defaults;
mod events;
mod fileinfo;
mod gpu;
mod health;
mod hostrows;
mod input;
mod jsheet;
mod inv;
mod invrows;
mod log;
mod privileges;
mod rest;
mod schema;
mod tags;
mod upload;
mod util;
mod vcd;
mod vcfops;
mod vim;
mod vmrows;
mod wcp;
mod web;
mod writer;
mod xml;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "veat-collector", version, about = "VEAT-Collector: collects vCenter inventory, Supervisors and VPCs into export workbooks for VEAT", long_about = None)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)] // parsed once at start-up
enum Cmd {
    /// Collect every vCenter in the CSV (up to --parallel at the same time)
    Collect(CollectArgs),
    /// Check connectivity, login and the account's privileges (writes nothing)
    Check(CheckArgs),
    /// Compare a reference export with a VEAT-Collector export of the same vCenter
    Compare {
        /// Reference export of the same vCenter (.xlsx)
        reference: PathBuf,
        /// Export produced by veat-collector (.xlsx)
        collector: PathBuf,
        /// Also compare cell values row by row (rows matched by key columns)
        #[arg(long)]
        values: bool,
    },
    /// Print a vCenter CSV template
    Template,
    /// Print the workbook layout (sheets and columns) the collector writes
    Layout {
        /// The workbook of this source: vcenter, vcd, vcfops, nsx, sddcm, vcfa, avi, recovery or logs
        #[arg(long, value_enum, default_value_t = collect::Source::Vcenter)]
        source: collect::Source,
        /// Print the layout as JSON (sheets, columns and column types)
        #[arg(long)]
        json: bool,
        /// Print the layout of every source as JSON
        #[arg(long)]
        all: bool,
    },
    /// Print a new random anonymization key (keep it private)
    Keygen,
    /// Run the HTTPS web service (browse and download exports, run collections from the browser)
    Serve(web::ServeArgs),
    /// Set the web administrator password
    WebPassword(web::PasswordArgs),
    /// Create or show the web service TLS certificate
    WebCert(web::CertArgs),
    /// Upload collections to Box or Google Drive (one ZIP per vCenter collection)
    Upload(UploadArgs),
    /// List the upload destinations, or test one
    Destinations {
        /// Destinations file (managed on the web page)
        #[arg(long, value_name = "FILE", default_value = cloud::DEFAULT_FILE)]
        destinations: PathBuf,
        /// Sign in to this destination and check its folder
        #[arg(long, value_name = "NAME")]
        test: Option<String>,
    },
}

#[derive(Args)]
struct UploadArgs {
    /// Destination name (as set up on the web page); repeatable
    #[arg(long = "to", value_name = "NAME", required = true)]
    to: Vec<String>,
    /// Destinations file (managed on the web page)
    #[arg(long, value_name = "FILE", default_value = cloud::DEFAULT_FILE)]
    destinations: PathBuf,
    /// A vCenter folder (its newest collection), a folder of vCenter folders (the newest of
    /// each) or an export workbook / CSV folder (that collection)
    #[arg(required = true, value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Print progress as JSON lines (used by the web service)
    #[arg(long, hide = true)]
    events: bool,
}

#[derive(Args, Clone)]
struct TlsArgs {
    /// Skip TLS certificate verification
    #[arg(long, alias = "insecure")]
    bypass_ssl_check: bool,
    /// Extra trusted CA certificates (PEM), e.g. the vCenter VMCA root; repeatable
    #[arg(long = "ca-bundle", value_name = "PEM")]
    ca_bundle: Vec<PathBuf>,
    /// Per-request timeout in seconds
    #[arg(long, default_value_t = defaults::TIMEOUT)]
    timeout: u64,
    /// Use the HTTPS_PROXY / NO_PROXY environment variables (default: connect to vCenter directly)
    #[arg(long)]
    use_env_proxy: bool,
}

#[derive(Args)]
struct CheckArgs {
    /// CSV with columns fqdn, ip, username, password [, port]
    #[arg(short, long)]
    input: PathBuf,
    /// What the list points at: vcenter, vcd (VMware Cloud Director, user@System) or vcfops
    /// (VCF Operations 9.1+)
    #[arg(long, value_enum, default_value_t = collect::Source::Vcenter)]
    source: collect::Source,
    #[command(flatten)]
    tls: TlsArgs,
    /// vCenters checked at the same time
    #[arg(short, long, default_value_t = defaults::PARALLEL)]
    parallel: usize,
    /// Print progress as JSON lines (used by the web service)
    #[arg(long, hide = true)]
    events: bool,
}

#[derive(Args)]
struct CollectArgs {
    /// CSV with columns fqdn, ip, username, password [, port]
    #[arg(short, long)]
    input: PathBuf,
    /// What the list points at: vcenter (vCenter workbook), vcd (VMware Cloud Director with a
    /// provider account user@System; Cloud Director workbook) or vcfops (VCF Operations 9.1 or
    /// later; VCF Operations workbook)
    #[arg(long, value_enum, default_value_t = collect::Source::Vcenter)]
    source: collect::Source,
    /// Output directory (one sub-directory per vCenter)
    #[arg(short, long)]
    output: PathBuf,
    /// vCenters collected at the same time (1-50)
    #[arg(short, long, default_value_t = defaults::PARALLEL)]
    parallel: usize,
    #[command(flatten)]
    tls: TlsArgs,
    /// Anonymize VM names, VM IPs, ESX host names, ESX IPs and Supervisor addresses
    #[arg(long)]
    anonymize: bool,
    /// Key file for anonymization: the same key gives the same pseudonyms across runs and vCenters
    #[arg(long, value_name = "FILE", requires = "anonymize")]
    anon_key_file: Option<PathBuf>,
    /// Write the original-to-pseudonym mapping to this CSV (keep it private; never ship it with the exports)
    #[arg(long, value_name = "FILE", requires = "anonymize")]
    anon_map: Option<PathBuf>,
    /// Also write one CSV file per sheet (VEAT-Collector_tab<sheet>.csv) per vCenter
    #[arg(long)]
    csv: bool,
    /// Do not write the xlsx workbook (only with --csv)
    #[arg(long, requires = "csv")]
    no_xlsx: bool,
    /// Do not export vSphere tags
    #[arg(long)]
    exclude_tags: bool,
    /// Do not export custom attributes
    #[arg(long)]
    exclude_custom_annotations: bool,
    /// Do not collect the deeper configuration sheets (cluster, switch and host settings,
    /// vLCM image, vSAN, storage policies, roles and permissions, DNS lookups)
    #[arg(long)]
    exclude_configuration: bool,
    /// Populate vFileInfo by browsing every datastore (needs Datastore.Browse; slow)
    #[arg(long)]
    get_file_info: bool,
    /// No effect since 1.5.0 (accounts with more than the Read-only role are accepted); kept for old scripts
    #[arg(long, hide = true)]
    #[allow(dead_code)]
    allow_write_privileges: bool,
    /// Write timestamps in UTC instead of this machine's local time
    #[arg(long, conflicts_with = "timezone")]
    utc: bool,
    /// Time zone for timestamps and file names: local (default), UTC or an IANA name such as Asia/Riyadh
    #[arg(long, value_name = "ZONE")]
    timezone: Option<String>,
    /// VMs per PropertyCollector request
    #[arg(long, default_value_t = defaults::VM_BATCH)]
    vm_batch: usize,
    /// VM requests in flight per vCenter
    #[arg(long, default_value_t = defaults::VM_PARALLEL)]
    vm_parallel: usize,
    /// Health threshold: guest disk free %
    #[arg(long, default_value_t = defaults::HEALTH_DISK_FREE)]
    health_disk_free: i64,
    /// Health threshold: datastore free %
    #[arg(long, default_value_t = defaults::HEALTH_DATASTORE_FREE)]
    health_datastore_free: i64,
    /// Health threshold: running vCPUs per core
    #[arg(long, default_value_t = defaults::HEALTH_VCPU_PER_CORE)]
    health_vcpu_per_core: f64,
    /// Health threshold: VMs per datastore
    #[arg(long, default_value_t = defaults::HEALTH_VMS_PER_DATASTORE)]
    health_vms_per_datastore: i64,
    /// Report certificates expiring within this many days (vCenter, VCF Operations, NSX, SDDC
    /// Manager, Avi Load Balancer)
    #[arg(long, default_value_t = defaults::CERT_WARN_DAYS, value_parser = clap::value_parser!(u32).range(1..=3650))]
    cert_warn_days: u32,
    /// VCF Operations: report passwords expiring within this many days
    #[arg(long, default_value_t = defaults::PASSWORD_WARN_DAYS, value_parser = clap::value_parser!(u32).range(1..=3650))]
    password_warn_days: u32,
    /// After each vCenter, upload its collection (one ZIP) to this destination; repeatable
    #[arg(long, value_name = "NAME")]
    upload: Vec<String>,
    /// Destinations file (managed on the web page)
    #[arg(long, value_name = "FILE", default_value = cloud::DEFAULT_FILE)]
    destinations: PathBuf,
    /// Retention: after each vCenter, keep only its newest N collections; older ones are
    /// deleted, and their ZIPs in the --upload destinations are moved to the trash (0 = keep all)
    #[arg(long, value_name = "N", default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1000))]
    keep: u32,
    /// Only print warnings, errors and the final summary
    #[arg(short, long)]
    quiet: bool,
    /// Print progress as JSON lines instead of text (used by the web service)
    #[arg(long, hide = true)]
    events: bool,
}

/// Raises the soft open-file limit to the hard limit: every vCenter needs about 50 files at
/// once (one temporary file per worksheet, the log, sockets), twice that with CSV files, and
/// shells often start with a soft limit of 1024.
fn raise_nofile() -> u64 {
    #[cfg(unix)]
    unsafe {
        let mut r: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) == 0 {
            let want = r.rlim_max.min(1_048_576);
            if r.rlim_cur < want {
                let n = libc::rlimit { rlim_cur: want, rlim_max: r.rlim_max };
                if libc::setrlimit(libc::RLIMIT_NOFILE, &n) == 0 {
                    return want as u64;
                }
            }
            return r.rlim_cur as u64;
        }
    }
    65_536
}

fn tls_opts(a: &TlsArgs) -> vim::TlsOptions {
    vim::TlsOptions { bypass: a.bypass_ssl_check, ca_bundle: a.ca_bundle.clone(), env_proxy: a.use_env_proxy }
}

static NOFILE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(65_536);

fn main() {
    let cli = Cli::parse();
    // Behave like a normal CLI when piped into `head` and friends, but only for the commands
    // that just print: with the default action, a server closing a connection during a
    // vectored write would end a collection silently (SIGPIPE).
    #[cfg(unix)]
    if matches!(cli.cmd, Cmd::Template | Cmd::Layout { .. } | Cmd::Keygen | Cmd::Compare { .. }) {
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    let nofile = raise_nofile();
    NOFILE.store(nofile, std::sync::atomic::Ordering::Relaxed);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 32);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build().expect("tokio runtime");
    let code = match rt.block_on(real_main(cli)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    };
    std::process::exit(code);
}

async fn real_main(cli: Cli) -> Result<i32> {
    match cli.cmd {
        Cmd::Template => {
            print!("{}", input::TEMPLATE);
            Ok(0)
        }
        Cmd::Layout { all: true, .. } => {
            let sources: serde_json::Map<String, serde_json::Value> = collect::Source::ALL.iter().map(|s| (s.key().to_string(), layout_json(*s))).collect();
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({"product": schema::PRODUCT, "version": env!("CARGO_PKG_VERSION"), "sources": sources}))?);
            Ok(0)
        }
        Cmd::Layout { source, json: true, .. } => {
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({"product": schema::PRODUCT, "version": env!("CARGO_PKG_VERSION"), "source": source.key(), "sheets": layout_json(source)}))?);
            Ok(0)
        }
        Cmd::Layout { source, .. } if source != collect::Source::Vcenter => {
            let sheets = layout_typed(source);
            println!("{} {} workbook layout ({} sheets)\n", schema::PRODUCT, source.label(), sheets.len());
            for (name, h, _) in sheets {
                println!("{name} ({} columns): {}\n", h.len(), h.join(" | "));
            }
            Ok(0)
        }
        Cmd::Layout { .. } => {
            let d = schema::Dynamic {
                vm_fields: vec!["<custom attributes>".into()],
                host_fields: vec!["<custom attributes>".into()],
                cluster_fields: vec!["<custom attributes>".into()],
                datastore_fields: vec!["<custom attributes>".into()],
                vm_tags: vec!["<tag categories>".into()],
                host_tags: vec!["<tag categories>".into()],
                cluster_tags: vec!["<tag categories>".into()],
                rp_tags: vec!["<tag categories>".into()],
                datastore_tags: vec!["<tag categories>".into()],
                dvs_tags: vec!["<tag categories>".into()],
                dvpg_tags: vec!["<tag categories>".into()],
            };
            println!("{} workbook layout ({} sheets)\n", schema::PRODUCT, schema::ALL.len());
            for s in schema::ALL {
                let h = schema::headers(s, &d);
                println!("{} ({} columns): {}\n", s.name(), h.len(), h.join(" | "));
            }
            Ok(0)
        }
        Cmd::Keygen => {
            let k = anon::random_key();
            println!("{}", k.iter().map(|b| format!("{b:02x}")).collect::<String>());
            Ok(0)
        }
        Cmd::Compare { reference, collector, values } => compare::run(&reference, &collector, values),
        Cmd::Check(a) => check(a).await,
        Cmd::Serve(a) => web::serve(a).await,
        Cmd::WebPassword(a) => web::web_password(a),
        Cmd::WebCert(a) => web::web_cert(a),
        Cmd::Collect(a) => collect_all(a).await,
        Cmd::Upload(a) => upload::run(&a.destinations, &a.to, &a.paths, a.events).await,
        Cmd::Destinations { destinations, test } => upload::destinations(&destinations, test.as_deref()).await,
    }
}

/// Sheets, headers and column kinds of a source's workbook. The vCenter workbook's fixed sheets
/// have no kinds (dates aside); its sheets built from JSON do.
fn layout_typed(source: collect::Source) -> Vec<(String, Vec<String>, Vec<char>)> {
    match source {
        collect::Source::Vcenter => {
            let d = schema::Dynamic::default();
            let mut out: Vec<(String, Vec<String>, Vec<char>)> = schema::ALL
                .iter()
                .map(|s| {
                    let h = schema::headers(*s, &d);
                    let k = h.iter().map(|x| if schema::is_date_column(*s, x) { 'd' } else { '?' }).collect();
                    (s.name().to_string(), h, k)
                })
                .collect();
            let at = out.iter().position(|(n, _, _)| n == "vHealth").unwrap_or(out.len());
            let deep: Vec<_> = deep::layout().into_iter().map(|b| (b.name.to_string(), b.headers, b.kinds)).collect();
            out.splice(at..at, deep);
            out
        }
        collect::Source::Vcd => vcd::sheets::layout_built().into_iter().map(|b| (b.name.to_string(), b.headers, b.kinds)).collect(),
        collect::Source::Vcfops => vcfops::sheets::layout_built().into_iter().map(|b| (b.name.to_string(), b.headers, b.kinds)).collect(),
        s => api::layout_built(s).into_iter().map(|b| (b.name.to_string(), b.headers, b.kinds)).collect(),
    }
}

fn layout_json(source: collect::Source) -> serde_json::Value {
    let kind = |k: char| match k {
        's' => "str",
        'i' => "int",
        'f' => "float",
        'b' => "bool",
        'd' => "date",
        _ => "any",
    };
    serde_json::Value::Array(
        layout_typed(source)
            .into_iter()
            .map(|(n, h, k)| serde_json::json!({"sheet": n, "columns": h.iter().zip(k.iter()).map(|(h, k)| serde_json::json!({"name": h, "type": kind(*k)})).collect::<Vec<_>>()}))
            .collect(),
    )
}

fn print_summary(rows: &[collect::Outcome], source: collect::Source) {
    let heading = source.label().to_uppercase();
    let heading = heading.as_str();
    let w = rows.iter().map(|r| r.vcenter.len()).max().unwrap_or(7).max(heading.len());
    println!();
    // VCF Operations has no VMs to count: its columns are instances and certificates; the JSON
    // API sources show their findings and API calls
    let ops = source == collect::Source::Vcfops;
    let api = source.is_api();
    let (c1, c2) = if ops { ("INSTANCES", "CERTS") } else if api { ("FINDINGS", "CALLS") } else { ("VMS", "HOSTS") };
    let (w1, w2) = (c1.len().max(6), c2.len().max(5));
    println!("{:<w$}  {:<16}  {:>w1$}  {:>w2$}  {:>7}  MESSAGE", heading, "STATUS", c1, c2, "SECONDS");
    for r in rows {
        let msg = if r.status == "failed" {
            r.message.clone()
        } else if !r.warnings.is_empty() {
            format!("{} warning(s), see {}", r.warnings.len(), r.debug_log)
        } else {
            r.export.clone().or(r.csv_dir.clone()).unwrap_or_default()
        };
        let (v1, v2) = if ops { (r.instances, r.certificates) } else if api { (r.findings, r.soap_calls as usize) } else { (r.vms, r.hosts) };
        println!("{:<w$}  {:<16}  {:>w1$}  {:>w2$}  {:>7.1}  {}", r.vcenter, r.status, v1, v2, r.seconds, msg);
    }
}

/// Prints a line unless JSON events are on (the web service reads stdout).
macro_rules! say {
    ($($t:tt)*) => { if !events::on() { println!($($t)*); } };
}

async fn collect_all(a: CollectArgs) -> Result<i32> {
    if a.events {
        events::enable();
    }
    let (targets, warnings) = input::load(&a.input)?;
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    events::set_stop_note(match a.source {
        collect::Source::Vcenter => "stopping: finishing open requests and logging out of every vCenter (send the signal again to exit at once)",
        collect::Source::Vcd => "stopping: finishing open requests and logging out of every Cloud Director (send the signal again to exit at once)",
        collect::Source::Vcfops => "stopping: finishing open requests and logging out of every VCF Operations (send the signal again to exit at once)",
        _ => "stopping: finishing open requests and signing out (send the signal again to exit at once)",
    });
    if a.parallel == 0 || a.parallel > 50 {
        bail!("--parallel must be between 1 and 50");
    }
    // Stay within the open-file limit instead of failing half-way.
    let sheets = schema::ALL.len() as u64;
    let per_vc: u64 = sheets + 13 + if a.csv { sheets } else { 0 } + if a.get_file_info { 8 } else { 0 };
    let limit = NOFILE.load(std::sync::atomic::Ordering::Relaxed);
    let fit = (limit.saturating_sub(64) / per_vc).max(1) as usize;
    let parallel = if a.parallel.min(targets.len()) > fit {
        eprintln!(
            "warning: the open-file limit ({limit}) allows only {fit} vCenters at a time with these options; collecting {fit} at a time (raise it with `ulimit -n 65536` for {} at a time)",
            a.parallel.min(targets.len())
        );
        fit
    } else {
        a.parallel
    };
    let uploaders = upload::prepare(&a.destinations, &a.upload)?;
    let zone = if a.utc { util::Zone::Utc } else { util::parse_zone(a.timezone.as_deref().unwrap_or("local"))? };
    util::set_zone(zone);
    events::install_signal_handlers();
    std::fs::create_dir_all(&a.output).with_context(|| format!("cannot create {}", a.output.display()))?;
    // A shared export folder (setgid, e.g. /var/lib/veat-collector/exports): keep new files
    // group-writable so the web service account can add later runs to the same vCenter folders.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&a.output).map(|m| m.permissions().mode() & 0o2000 != 0).unwrap_or(false) {
            unsafe {
                libc::umask(0o002);
            }
        }
    }
    let anon = if a.anonymize {
        let secret = match &a.anon_key_file {
            Some(p) => {
                let raw = std::fs::read(p).with_context(|| format!("cannot read anonymization key {}", p.display()))?;
                if raw.iter().filter(|b| !b.is_ascii_whitespace()).count() < 16 {
                    bail!("anonymization key {} is too short (use `veat-collector keygen`)", p.display());
                }
                raw
            }
            None => anon::random_key().to_vec(),
        };
        Some(Arc::new(anon::Anon::new(&secret, a.anon_map.is_some())))
    } else {
        None
    };
    let opts = Arc::new(collect::Opts {
        source: a.source,
        out: a.output.clone(),
        tls: tls_opts(&a.tls),
        timeout: Duration::from_secs(a.tls.timeout.max(30)),
        anon: anon.clone(),
        csv: a.csv,
        xlsx: !a.no_xlsx,
        tags: !a.exclude_tags,
        custom_fields: !a.exclude_custom_annotations,
        file_info: a.get_file_info,
        file_info_timeout: Duration::from_secs(600),
        thresholds: health::Thresholds {
            disk_free_pct: a.health_disk_free,
            ds_free_pct: a.health_datastore_free,
            vcpu_per_core: a.health_vcpu_per_core,
            vms_per_ds: a.health_vms_per_datastore,
            ..Default::default()
        },
        vm_batch: a.vm_batch.clamp(1, 1000),
        vm_parallel: a.vm_parallel.clamp(1, 16),
        cert_warn_days: a.cert_warn_days,
        password_warn_days: a.password_warn_days,
        deep: !a.exclude_configuration,
        quiet: a.quiet || a.events,
    });
    let started = Instant::now();
    events::emit(serde_json::json!({
        "ev": "start",
        "version": env!("CARGO_PKG_VERSION"),
        "vcenters": targets.iter().map(|t| t.sdk_server()).collect::<Vec<_>>(),
        "parallel": parallel.min(targets.len()),
        "output": a.output.display().to_string(),
        "anonymized": anon.is_some(),
        "timezone": util::zone_label(),
    }));
    let kind = a.source.plural();
    say!(
        "VEAT Collector {}: {} {kind}, up to {} at a time -> {}{}",
        env!("CARGO_PKG_VERSION"),
        targets.len(),
        parallel.min(targets.len()),
        a.output.display(),
        if anon.is_some() { " (anonymized)" } else { "" }
    );
    if a.tls.bypass_ssl_check {
        eprintln!("warning: TLS certificate verification is disabled (--bypass-ssl-check)");
    }
    let sem = Arc::new(tokio::sync::Semaphore::new(parallel));
    let mut handles = Vec::new();
    for t in targets {
        let sem = sem.clone();
        let opts = opts.clone();
        let names = (t.server(), t.sdk_server(), t.ip.map(|i| i.to_string()).unwrap_or_default());
        let ups = uploaders.clone();
        let keep = a.keep as usize;
        handles.push((
            names,
            tokio::spawn(async move {
                let key = t.sdk_server();
                let permit = sem.acquire_owned().await.expect("semaphore");
                let mut o = collect::run(t, opts).await;
                drop(permit);
                if !ups.is_empty()
                    && o.status.starts_with("ok")
                    && !events::cancelled()
                    && let Some(c) = upload::Collection::from_paths(&key, o.export.as_deref(), o.csv_dir.as_deref())
                {
                    // the vCenter is already reported done: upload events carry the progress
                    o.uploads = upload::upload_collection(&ups, &c).await;
                }
                if keep > 0
                    && o.status.starts_with("ok")
                    && !events::cancelled()
                    && let Some(c) = upload::Collection::from_paths(&key, o.export.as_deref(), o.csv_dir.as_deref())
                {
                    o.retention = Some(upload::retain(&ups, &c.folder, &key, keep, &o.uploads).await);
                }
                o
            }),
        ));
    }
    let mut results = Vec::new();
    for ((server, key, ip), h) in handles {
        match h.await {
            Ok(r) => results.push(r),
            Err(e) => {
                // A panic inside one vCenter's collection must not hide which vCenter failed.
                let why = match e.try_into_panic() {
                    Ok(p) => p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "unknown".into()),
                    Err(e) => e.to_string(),
                };
                let o = collect::Outcome { vcenter: server, ip, status: "failed".into(), message: format!("internal error: {why}"), ..Default::default() };
                events::emit(serde_json::json!({"ev": "done", "vc": key, "outcome": o}));
                results.push(o);
            }
        }
    }
    let stamp = util::now_fixed().format("%Y-%m-%d_%H.%M.%S");
    let sum_csv = a.output.join(format!("veat-collector-summary_{stamp}.csv"));
    {
        let mut w = csv::Writer::from_path(&sum_csv)?;
        w.write_record(["vcenter", "ip", "status", "vms", "hosts", "gpus", "clusters", "datastores", "seconds", "user", "read_only", "version", "export", "debug_log", "message", "warnings", "uploads", "retention"])?;
        for r in &results {
            w.write_record([
                r.vcenter.clone(),
                r.ip.clone(),
                r.status.clone(),
                r.vms.to_string(),
                r.hosts.to_string(),
                r.gpus.to_string(),
                r.clusters.to_string(),
                r.datastores.to_string(),
                format!("{:.1}", r.seconds),
                r.user.clone(),
                r.read_only.map(|b| b.to_string()).unwrap_or_default(),
                r.vcenter_version.clone(),
                r.export.clone().unwrap_or_default(),
                r.debug_log.clone(),
                r.message.clone(),
                r.warnings.join(" | "),
                upload::summary(&r.uploads),
                r.retention.as_ref().map(|x| x.summary()).unwrap_or_default(),
            ])?;
        }
        w.flush()?;
    }
    if let (Some(an), Some(p)) = (&anon, &a.anon_map) {
        let mut w = csv::Writer::from_path(p).with_context(|| format!("cannot write {}", p.display()))?;
        w.write_record(["kind", "original", "anonymized"])?;
        for (k, o, n) in an.mapping() {
            w.write_record([k, o, n])?;
        }
        w.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        }
        say!("anonymization map written to {} (private: do not share it with the exports)", p.display());
    }
    let failed = results.iter().filter(|r| r.status == "failed").count();
    let cancelled = results.iter().filter(|r| r.status == "cancelled").count();
    let ok = results.len() - failed - cancelled;
    let upload_failed = results.iter().flat_map(|r| r.uploads.iter()).filter(|u| u.status == "failed").count();
    let uploaded = results.iter().flat_map(|r| r.uploads.iter()).filter(|u| u.status == "ok").count();
    let retention_failed = results.iter().filter(|r| r.retention.as_ref().map(|x| x.failed()).unwrap_or(false)).count();
    let pruned: usize = results.iter().filter_map(|r| r.retention.as_ref()).map(|x| x.deleted.len()).sum();
    events::emit(serde_json::json!({
        "ev": "finish",
        "ok": ok,
        "failed": failed,
        "cancelled": cancelled,
        "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "summary": sum_csv.display().to_string(),
        "anon_map": a.anon_map.as_ref().filter(|_| anon.is_some()).map(|p| p.display().to_string()),
        "uploaded": uploaded,
        "upload_failed": upload_failed,
        "pruned": pruned,
        "retention_failed": retention_failed,
    }));
    if !events::on() {
        print_summary(&results, a.source);
        println!(
            "\n{} of {} {kind} collected in {:.1}s{}; summary: {}",
            ok,
            results.len(),
            started.elapsed().as_secs_f64(),
            if cancelled > 0 { format!(" ({cancelled} cancelled)") } else { String::new() },
            sum_csv.display()
        );
        if !uploaders.is_empty() {
            println!("{uploaded} upload(s) done{}", if upload_failed > 0 { format!(", {upload_failed} failed (see the warnings above)") } else { String::new() });
        }
        if a.keep > 0 {
            println!("Retention (newest {}): {pruned} older collection(s) deleted{}", a.keep, if retention_failed > 0 { format!(", {retention_failed} {kind} with retention errors (see the warnings above)") } else { String::new() });
        }
    }
    Ok(if cancelled > 0 { 130 } else if failed == 0 && upload_failed == 0 && retention_failed == 0 { 0 } else { 2 })
}

async fn check(a: CheckArgs) -> Result<i32> {
    if a.events {
        events::enable();
    }
    let (targets, warnings) = input::load(&a.input)?;
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    let tls = tls_opts(&a.tls);
    let sem = Arc::new(tokio::sync::Semaphore::new(a.parallel.clamp(1, 50)));
    let mut handles = Vec::new();
    for t in targets {
        let sem = sem.clone();
        let tls = tls.clone();
        let timeout = Duration::from_secs(a.tls.timeout.max(30));
        let source = a.source;
        handles.push(tokio::spawn(async move {
            let _p = sem.acquire_owned().await.expect("semaphore");
            let log = Arc::new(log::Log::console_only(&t.server(), true));
            let host = t.host();
            let res: Result<String> = async {
                let http = vim::build_http(&host, t.port, t.ip, &tls, timeout)?;
                if source == collect::Source::Vcfops {
                    return vcfops::check(&t, &http, log.clone()).await;
                }
                if source.is_api() {
                    return api::check(source, &t, &http, log.clone()).await;
                }
                if source == collect::Source::Vcd {
                    return vcd::check(&t, &http, log.clone()).await;
                }
                let v = vim::Vim::new(http, &host, t.port, log.clone());
                let sc = v.retrieve_service_content().await?;
                let root = sc.root_folder.clone().ok_or_else(|| anyhow!("no root folder"))?;
                let s = v.login(&t.username, &t.password).await?;
                let user = s.string("userName").unwrap_or_default();
                let key = s.string("key").unwrap_or_default();
                let pc = privileges::check(&v, &root, &user, &key).await;
                v.logout().await;
                let verdict = match pc {
                    Ok(pc) if !pc.can_read_root => "NO System.Read at the root: the export would be incomplete".to_string(),
                    Ok(pc) if pc.read_only() => "Read-only role, sees the whole inventory".to_string(),
                    Ok(pc) => format!("sees the whole inventory ({} privileges beyond Read-only)", pc.extra.len()),
                    Err(e) => format!("privileges not verifiable: {e}"),
                };
                Ok(format!("{} | {} | {}", sc.about.full_name, user, verdict))
            }
            .await;
            (t.sdk_server(), res.map_err(|e| {
                for c in e.chain() {
                    if let Some(f) = c.downcast_ref::<vim::Fault>() {
                        return vim::explain_fault(f);
                    }
                    if let Some(h) = c.downcast_ref::<reqwest::Error>() {
                        return vim::explain_http_error(h, &host, t.port);
                    }
                }
                format!("{e:#}")
            }))
        }));
    }
    let mut bad = 0;
    for h in handles {
        let (name, r) = h.await?;
        events::emit(serde_json::json!({"ev": "check", "vc": name, "ok": r.is_ok(), "message": match &r { Ok(s) | Err(s) => s }}));
        match r {
            Ok(s) => say!("OK    {name}: {s}"),
            Err(e) => {
                bad += 1;
                say!("FAIL  {name}: {e}");
            }
        }
    }
    Ok(if bad == 0 { 0 } else { 2 })
}
