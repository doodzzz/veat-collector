//! VEAT Collector — collects vCenter inventory into RVTools-layout exports for VEAT.

mod anon;
mod cell;
mod collect;
mod compare;
mod fileinfo;
mod health;
mod hostrows;
mod input;
mod inv;
mod invrows;
mod log;
mod privileges;
mod schema;
mod tags;
mod util;
mod vim;
mod vmrows;
mod writer;
mod xml;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "veat-collector", version, about = "Collects vCenter inventory into RVTools 4.8.2-layout exports for VEAT", long_about = None)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Collect every vCenter in the CSV (up to --parallel at the same time)
    Collect(CollectArgs),
    /// Check connectivity, login and read-only privileges only (writes nothing)
    Check(CheckArgs),
    /// Compare an RVTools export with a VEAT Collector export of the same vCenter
    Compare {
        /// Reference export produced by RVTools (.xlsx)
        rvtools: PathBuf,
        /// Export produced by veat-collector (.xlsx)
        collector: PathBuf,
        /// Also compare cell values row by row (rows matched by key columns)
        #[arg(long)]
        values: bool,
    },
    /// Print a vCenter CSV template
    Template,
    /// Print the workbook layout (sheets and columns) the collector writes
    Layout,
    /// Print a new random anonymization key (keep it private)
    Keygen,
}

#[derive(Args, Clone)]
struct TlsArgs {
    /// Skip TLS certificate verification (like RVTools -BypassSSLCheck)
    #[arg(long, alias = "insecure")]
    bypass_ssl_check: bool,
    /// Extra trusted CA certificates (PEM), e.g. the vCenter VMCA root; repeatable
    #[arg(long = "ca-bundle", value_name = "PEM")]
    ca_bundle: Vec<PathBuf>,
    /// Per-request timeout in seconds
    #[arg(long, default_value_t = 600)]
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
    #[command(flatten)]
    tls: TlsArgs,
    /// vCenters checked at the same time
    #[arg(short, long, default_value_t = 50)]
    parallel: usize,
}

#[derive(Args)]
struct CollectArgs {
    /// CSV with columns fqdn, ip, username, password [, port]
    #[arg(short, long)]
    input: PathBuf,
    /// Output directory (one sub-directory per vCenter)
    #[arg(short, long)]
    output: PathBuf,
    /// vCenters collected at the same time (1-50)
    #[arg(short, long, default_value_t = 50)]
    parallel: usize,
    #[command(flatten)]
    tls: TlsArgs,
    /// Anonymize VM names, VM IPs, ESX host names and ESX IPs
    #[arg(long)]
    anonymize: bool,
    /// Key file for anonymization: the same key gives the same pseudonyms across runs and vCenters
    #[arg(long, value_name = "FILE", requires = "anonymize")]
    anon_key_file: Option<PathBuf>,
    /// Write the original-to-pseudonym mapping to this CSV (keep it private; never ship it with the exports)
    #[arg(long, value_name = "FILE", requires = "anonymize")]
    anon_map: Option<PathBuf>,
    /// Also write RVTools "Export all to csv" files (RVTools_tab*.csv) per vCenter
    #[arg(long)]
    csv: bool,
    /// Do not write the xlsx workbook (only with --csv)
    #[arg(long, requires = "csv")]
    no_xlsx: bool,
    /// Do not export vSphere tags (like RVTools -ExcludeTags)
    #[arg(long)]
    exclude_tags: bool,
    /// Do not export custom attributes (like RVTools -ExcludeCustomAnnotations)
    #[arg(long)]
    exclude_custom_annotations: bool,
    /// Populate vFileInfo by browsing every datastore (like RVTools -GetFileInfo; needs Datastore.Browse; slow)
    #[arg(long)]
    get_file_info: bool,
    /// Continue when the account holds privileges beyond the Read-only role
    #[arg(long)]
    allow_write_privileges: bool,
    /// Write timestamps in UTC instead of this machine's local time (RVTools uses local time)
    #[arg(long)]
    utc: bool,
    /// VMs per PropertyCollector request
    #[arg(long, default_value_t = 100)]
    vm_batch: usize,
    /// VM requests in flight per vCenter
    #[arg(long, default_value_t = 4)]
    vm_parallel: usize,
    /// Health threshold: guest disk free %
    #[arg(long, default_value_t = 10)]
    health_disk_free: i64,
    /// Health threshold: datastore free %
    #[arg(long, default_value_t = 10)]
    health_datastore_free: i64,
    /// Health threshold: running vCPUs per core
    #[arg(long, default_value_t = 8.0)]
    health_vcpu_per_core: f64,
    /// Health threshold: VMs per datastore
    #[arg(long, default_value_t = 64)]
    health_vms_per_datastore: i64,
    /// Only print warnings, errors and the final summary
    #[arg(short, long)]
    quiet: bool,
}

fn tls_opts(a: &TlsArgs) -> vim::TlsOptions {
    vim::TlsOptions { bypass: a.bypass_ssl_check, ca_bundle: a.ca_bundle.clone(), env_proxy: a.use_env_proxy }
}

fn main() {
    // Behave like a normal CLI when piped into `head` and friends.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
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
        Cmd::Layout => {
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
            println!("RVTools {} workbook layout ({} sheets)\n", schema::RVTOOLS_VERSION, schema::ALL.len());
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
        Cmd::Compare { rvtools, collector, values } => compare::run(&rvtools, &collector, values),
        Cmd::Check(a) => check(a).await,
        Cmd::Collect(a) => collect_all(a).await,
    }
}

fn print_summary(rows: &[collect::Outcome]) {
    let w = rows.iter().map(|r| r.vcenter.len()).max().unwrap_or(7).max(7);
    println!();
    println!("{:<w$}  {:<16}  {:>6}  {:>5}  {:>7}  MESSAGE", "VCENTER", "STATUS", "VMS", "HOSTS", "SECONDS");
    for r in rows {
        let msg = if r.status == "failed" {
            r.message.clone()
        } else if !r.warnings.is_empty() {
            format!("{} warning(s), see {}", r.warnings.len(), r.debug_log)
        } else {
            r.export.clone().or(r.csv_dir.clone()).unwrap_or_default()
        };
        println!("{:<w$}  {:<16}  {:>6}  {:>5}  {:>7.1}  {}", r.vcenter, r.status, r.vms, r.hosts, r.seconds, msg);
    }
}

async fn collect_all(a: CollectArgs) -> Result<i32> {
    let (targets, warnings) = input::load(&a.input)?;
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    if a.parallel == 0 || a.parallel > 50 {
        bail!("--parallel must be between 1 and 50");
    }
    util::set_utc(a.utc);
    std::fs::create_dir_all(&a.output).with_context(|| format!("cannot create {}", a.output.display()))?;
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
        out: a.output.clone(),
        tls: tls_opts(&a.tls),
        timeout: Duration::from_secs(a.tls.timeout.max(30)),
        anon: anon.clone(),
        csv: a.csv,
        xlsx: !a.no_xlsx,
        tags: !a.exclude_tags,
        custom_fields: !a.exclude_custom_annotations,
        allow_write: a.allow_write_privileges,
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
        quiet: a.quiet,
    });
    let started = Instant::now();
    println!(
        "VEAT Collector {}: {} vCenter(s), up to {} at a time -> {}{}",
        env!("CARGO_PKG_VERSION"),
        targets.len(),
        a.parallel.min(targets.len()),
        a.output.display(),
        if anon.is_some() { " (anonymized)" } else { "" }
    );
    if a.tls.bypass_ssl_check {
        eprintln!("warning: TLS certificate verification is disabled (--bypass-ssl-check)");
    }
    let sem = Arc::new(tokio::sync::Semaphore::new(a.parallel));
    let mut handles = Vec::new();
    for t in targets {
        let sem = sem.clone();
        let opts = opts.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.expect("semaphore");
            collect::run(t, opts).await
        }));
    }
    let mut results = Vec::new();
    for h in handles {
        match h.await {
            Ok(r) => results.push(r),
            Err(e) => results.push(collect::Outcome { status: "failed".into(), message: format!("internal error: {e}"), ..Default::default() }),
        }
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H.%M.%S");
    let sum_csv = a.output.join(format!("veat-collector-summary_{stamp}.csv"));
    {
        let mut w = csv::Writer::from_path(&sum_csv)?;
        w.write_record(["vcenter", "ip", "status", "vms", "hosts", "clusters", "datastores", "seconds", "user", "read_only", "version", "export", "debug_log", "message", "warnings"])?;
        for r in &results {
            w.write_record([
                r.vcenter.clone(),
                r.ip.clone(),
                r.status.clone(),
                r.vms.to_string(),
                r.hosts.to_string(),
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
        println!("anonymization map written to {} (private: do not share it with the exports)", p.display());
    }
    print_summary(&results);
    let failed = results.iter().filter(|r| r.status == "failed").count();
    println!(
        "\n{} of {} vCenter(s) collected in {:.1}s; summary: {}",
        results.len() - failed,
        results.len(),
        started.elapsed().as_secs_f64(),
        sum_csv.display()
    );
    Ok(if failed == 0 { 0 } else { 2 })
}

async fn check(a: CheckArgs) -> Result<i32> {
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
        handles.push(tokio::spawn(async move {
            let _p = sem.acquire_owned().await.expect("semaphore");
            let log = Arc::new(log::Log::console_only(&t.server(), true));
            let host = t.host();
            let res: Result<String> = async {
                let http = vim::build_http(&host, t.port, t.ip, &tls, timeout)?;
                let v = vim::Vim::new(http, &host, t.port, log.clone());
                let sc = v.retrieve_service_content().await?;
                let root = sc.root_folder.clone().ok_or_else(|| anyhow!("no root folder"))?;
                let s = v.login(&t.username, &t.password).await?;
                let user = s.string("userName").unwrap_or_default();
                let key = s.string("key").unwrap_or_default();
                let pc = privileges::check(&v, &root, &user, &key).await;
                v.logout().await;
                let verdict = match pc {
                    Ok(pc) if pc.read_only() && pc.can_read_root => "read-only, sees the whole inventory".to_string(),
                    Ok(pc) if pc.read_only() => "read-only, but NO System.Read at the root: export would be incomplete".to_string(),
                    Ok(pc) => format!("NOT read-only: {}", pc.extra.join(", ")),
                    Err(e) => format!("privileges not verifiable: {e}"),
                };
                Ok(format!("{} | {} | {}", sc.about.full_name, user, verdict))
            }
            .await;
            (t.server(), res.map_err(|e| {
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
        match r {
            Ok(s) => println!("OK    {name}: {s}"),
            Err(e) => {
                bad += 1;
                println!("FAIL  {name}: {e}");
            }
        }
    }
    Ok(if bad == 0 { 0 } else { 2 })
}
