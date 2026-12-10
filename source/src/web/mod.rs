//! `veat-collector serve`: HTTPS web service to run collections and browse/download the results.

mod api;
mod assets;
mod auth;
mod config;
pub mod files;
mod runs;
mod schedule;
mod store;
mod tlscert;

use anyhow::{bail, Context, Result};
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum_server::tls_rustls::RustlsConfig;
use clap::Args;
use config::WebConfig;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Args)]
pub struct ServeArgs {
    /// Configuration file
    #[arg(long, default_value = config::DEFAULT_CONFIG)]
    config: PathBuf,
    /// Address and port to listen on (overrides the config file), e.g. 0.0.0.0:8443
    #[arg(long)]
    listen: Option<String>,
    /// Data directory (overrides the config file)
    #[arg(long, value_name = "DIR")]
    data_dir: Option<PathBuf>,
}

#[derive(Args)]
pub struct PasswordArgs {
    /// Configuration file
    #[arg(long, default_value = config::DEFAULT_CONFIG)]
    config: PathBuf,
    /// Data directory (overrides the config file)
    #[arg(long, value_name = "DIR")]
    data_dir: Option<PathBuf>,
    /// Read the new password from the first line of standard input
    #[arg(long, conflicts_with = "generate")]
    password_stdin: bool,
    /// Generate a random password, print it, and require a change at the first sign-in
    #[arg(long)]
    generate: bool,
    /// Only set the password if none exists yet (used by the installer)
    #[arg(long)]
    if_missing: bool,
}

#[derive(Args)]
pub struct CertArgs {
    /// Configuration file
    #[arg(long, default_value = config::DEFAULT_CONFIG)]
    config: PathBuf,
    /// Data directory (overrides the config file)
    #[arg(long, value_name = "DIR")]
    data_dir: Option<PathBuf>,
    /// Replace the current certificate with a new self-signed one
    #[arg(long)]
    force: bool,
    /// Extra DNS name or IP address for the self-signed certificate (repeatable)
    #[arg(long = "name", value_name = "NAME")]
    names: Vec<String>,
}

pub struct App {
    pub cfg: WebConfig,
    pub auth: auth::Auth,
    pub runs: Arc<runs::Runs>,
    pub tls: RustlsConfig,
    pub exe: PathBuf,
    pub started: chrono::DateTime<chrono::Utc>,
    pub schedules: Arc<schedule::Scheduler>,
    /// Serialises changes to the destinations file.
    pub dest_lock: tokio::sync::Mutex<()>,
}

pub type S = Arc<App>;

/// Marks a request as authenticated; carries the session token.
#[derive(Clone)]
pub struct Token(pub String);

pub fn cookie(h: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for v in h.get_all(header::COOKIE) {
        for part in v.to_str().ok()?.split(';') {
            let (k, val) = part.trim().split_once('=')?;
            if k == name && !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn json_error(code: StatusCode, msg: &str, extra: Option<(&str, serde_json::Value)>) -> Response {
    let mut v = serde_json::json!({ "error": msg });
    if let Some((k, x)) = extra {
        v[k] = x;
    }
    (code, axum::Json(v)).into_response()
}

/// Session + CSRF check for every /api route except login, session and health.
async fn guard(State(app): State<S>, mut req: Request, next: Next) -> Response {
    let Some(token) = cookie(req.headers(), auth::COOKIE) else {
        return json_error(StatusCode::UNAUTHORIZED, "sign in required", None);
    };
    let Some((csrf, must_change)) = app.auth.touch(&app.cfg, &token) else {
        return json_error(StatusCode::UNAUTHORIZED, "your session has ended: sign in again", None);
    };
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        let sent = req.headers().get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !auth::same(sent, &csrf) {
            return json_error(StatusCode::FORBIDDEN, "the request was refused (missing or outdated security token): reload the page", None);
        }
    }
    let path = req.uri().path();
    if must_change && !matches!(path, "/api/password" | "/api/logout" | "/api/meta") {
        return json_error(StatusCode::FORBIDDEN, "change the administrator password first", Some(("must_change", serde_json::Value::Bool(true))));
    }
    req.extensions_mut().insert(Token(token));
    next.run(req).await
}

async fn security_headers(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert(
        "content-security-policy",
        HeaderValue::from_static("default-src 'self'; img-src 'self' data:; style-src 'self'; font-src 'self' data:; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'; object-src 'none'"),
    );
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    if api && !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    r
}

fn load_config(path: &std::path::Path, data: Option<&std::path::Path>) -> Result<WebConfig> {
    WebConfig::load(path, None, data)
}

pub fn web_password(a: PasswordArgs) -> Result<i32> {
    let cfg = load_config(&a.config, a.data_dir.as_deref())?;
    cfg.ensure_dirs()?;
    if a.if_missing && auth::load_admin(&cfg)?.is_some() {
        println!("an administrator password is already set ({}); nothing changed", cfg.admin_file().display());
        return Ok(0);
    }
    let (pw, must_change) = if a.generate {
        (auth::generate_password(), true)
    } else if a.password_stdin {
        let mut s = String::new();
        std::io::stdin().read_line(&mut s)?;
        (s.trim_end_matches(['\r', '\n']).to_string(), false)
    } else {
        let p1 = rpassword::prompt_password(format!("New password for the web administrator ({} characters or more): ", auth::MIN_PASSWORD))?;
        let p2 = rpassword::prompt_password("Repeat the password: ")?;
        if p1 != p2 {
            bail!("the passwords do not match");
        }
        (p1, false)
    };
    auth::check_policy(&pw)?;
    auth::save_admin(&cfg, &pw, must_change)?;
    let initial = cfg.data.join("web/initial-admin-password");
    if a.generate {
        config::write_private(&initial, format!("{pw}\n").as_bytes(), 0o600, &cfg.data)?;
        println!("{pw}");
        eprintln!("generated a password for user '{}' (also saved to {}; you must change it at the first sign-in)", auth::USER, initial.display());
    } else {
        let _ = std::fs::remove_file(&initial);
        eprintln!("password for user '{}' set; restart not needed (sessions that are open stay valid until they expire)", auth::USER);
    }
    Ok(0)
}

pub fn web_cert(a: CertArgs) -> Result<i32> {
    let cfg = load_config(&a.config, a.data_dir.as_deref())?;
    cfg.ensure_dirs()?;
    let (created, i) = tlscert::ensure(&cfg, a.force, &a.names)?;
    println!(
        "{} certificate {}\n  subject : {}\n  names   : {}\n  expires : {} ({} days)\n  sha256  : {}",
        if created { "created self-signed" } else { "using existing" },
        cfg.tls_cert.display(),
        i.subject,
        i.names.join(", "),
        i.not_after,
        i.days_left,
        i.sha256
    );
    if created && a.force {
        println!("restart the web service to use it: systemctl restart veat-collector-web");
    }
    Ok(0)
}

pub async fn serve(a: ServeArgs) -> Result<i32> {
    let cfg = WebConfig::load(&a.config, a.listen.as_deref(), a.data_dir.as_deref())?;
    cfg.ensure_dirs()?;
    // ring (not aws-lc-rs) keeps the build free of cmake/NASM, so it rebuilds offline on Photon OS
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (created, cert) = tlscert::ensure(&cfg, false, &[]).context("TLS certificate")?;
    if created {
        eprintln!("created a self-signed certificate for {} ({})", cert.names.join(", "), cfg.tls_cert.display());
    }
    if auth::load_admin(&cfg)?.is_none() {
        let pw = auth::generate_password();
        auth::save_admin(&cfg, &pw, true)?;
        let initial = cfg.data.join("web/initial-admin-password");
        config::write_private(&initial, format!("{pw}\n").as_bytes(), 0o600, &cfg.data)?;
        eprintln!("no administrator password was set: generated one and saved it to {} (change it at the first sign-in)", initial.display());
    }
    let exe = std::env::current_exe().context("cannot locate the veat-collector binary")?;
    let runs = runs::Runs::load(&cfg, exe.clone());
    let tls = RustlsConfig::from_pem_file(&cfg.tls_cert, &cfg.tls_key).await.context("cannot load the TLS certificate")?;
    let schedules = schedule::Scheduler::load(&cfg, runs.clone());
    schedules.spawn();
    let app = Arc::new(App { cfg: cfg.clone(), auth: auth::Auth::default(), runs, tls: tls.clone(), exe, started: chrono::Utc::now(), schedules, dest_lock: tokio::sync::Mutex::new(()) });
    api::record_list_sources(&app);

    let sweeper = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            sweeper.auth.sweep(&sweeper.cfg);
            // stale uploads (compare, CSV validation) older than a day
            if let Ok(rd) = std::fs::read_dir(sweeper.cfg.tmp()) {
                for e in rd.flatten() {
                    if e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map(|d| d > Duration::from_secs(86_400)).unwrap_or(false) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
    });

    let router = api::routes(app.clone()).layer(middleware::from_fn(security_headers));
    let handle = axum_server::Handle::new();
    let h2 = handle.clone();
    let app2 = app.clone();
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else { return };
            tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
        }
        eprintln!("stopping: active collections are stopped and their vCenter sessions logged out");
        for r in app2.runs.list().into_iter().filter(|r| r.active()) {
            let _ = app2.runs.cancel(&r.id);
        }
        for _ in 0..60 {
            if !app2.runs.list().iter().any(|r| r.active()) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        h2.graceful_shutdown(Some(Duration::from_secs(5)));
    });
    let port = cfg.listen.port();
    let hosts: Vec<String> = if cfg.listen.ip().is_unspecified() {
        config::host_ips().into_iter().filter(|i| i.is_ipv4()).map(|i| i.to_string()).collect()
    } else {
        vec![cfg.listen.ip().to_string()]
    };
    eprintln!(
        "VEAT Collector {} web service listening on {} - open {} (data: {})",
        env!("CARGO_PKG_VERSION"),
        cfg.listen,
        hosts.iter().map(|h| format!("https://{h}:{port}")).collect::<Vec<_>>().join(" or "),
        cfg.data.display()
    );
    axum_server::bind_rustls(cfg.listen, tls)
        .handle(handle)
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .await
        .with_context(|| format!("cannot listen on {} (port in use, or a privileged port without the capability?)", cfg.listen))?;
    Ok(0)
}
