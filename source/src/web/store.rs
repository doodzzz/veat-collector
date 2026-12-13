//! Uploaded lists (data sources: vCenters or Cloud Directors), CA bundles, the anonymization key and the anonymization maps.

use super::config::{random_bytes, set_mode, write_private, WebConfig};
use super::tlscert;
use crate::input;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A safe file name: letters, digits, dot, dash, underscore; forced extension.
pub fn safe_name(raw: &str, ext: &str) -> Result<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let stem = base.strip_suffix(&format!(".{ext}")).or_else(|| base.strip_suffix(&format!(".{}", ext.to_uppercase()))).unwrap_or(base);
    let clean: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == '_').to_string();
    if clean.is_empty() {
        bail!("choose a file name with letters or digits");
    }
    if clean.len() > 80 {
        bail!("the file name is too long (80 characters at most)");
    }
    Ok(format!("{clean}.{ext}"))
}

fn modified(p: &Path) -> i64 {
    std::fs::metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|e| e.to_str()) == Some(ext) && p.is_file()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

pub fn named(dir: &Path, name: &str, ext: &str) -> Result<PathBuf> {
    let n = safe_name(name, ext)?;
    if n != name {
        bail!("unknown file '{name}'");
    }
    let p = dir.join(&n);
    if !p.is_file() {
        bail!("'{name}' does not exist");
    }
    Ok(p)
}

// ------------------------------------------------------------------ Lists (Data Sources page)

#[derive(Serialize)]
pub struct InputInfo {
    pub name: String,
    /// What the list holds: `vcenter` (vCenter Servers), `vcd` (Cloud Director sites), `vcfops`
    /// (VCF Operations) or one of the JSON API sources (`nsx`, `sddcm`, `vcfa`, `avi`, `recovery`,
    /// `logs`).
    pub source: String,
    pub vcenters: usize,
    pub size: u64,
    pub uploaded: i64,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct InputRow {
    pub fqdn: String,
    pub ip: String,
    pub port: u16,
    pub username: String,
    pub password: &'static str,
}

/// Normalised source name of a list: `vcenter`, `vcd`, `vcfops`, `nsx`, `sddcm`, `vcfa`, `avi`,
/// `recovery` or `logs`.
pub fn source_name(s: &str) -> Result<&'static str> {
    let t = s.trim();
    if t.is_empty() {
        return Ok("vcenter");
    }
    match crate::collect::Source::from_key(t) {
        Some(x) => Ok(x.key()),
        None => bail!("unknown source '{t}' ({})", crate::collect::Source::ALL.iter().map(|x| x.key()).collect::<Vec<_>>().join(", ")),
    }
}

/// What a list of this source holds, in words.
pub fn source_label(s: &str) -> &'static str {
    match s {
        "vcd" => "Cloud Director sites",
        "vcfops" => "VCF Operations instances",
        "nsx" => "NSX Managers",
        "sddcm" => "SDDC Managers",
        "vcfa" => "VCF Automation instances",
        "avi" => "Avi Controllers",
        "recovery" => "VCF Protection and Recovery sites",
        "logs" => "VCF Operations for logs instances",
        _ => "vCenter Servers",
    }
}

/// The product a source points at.
pub fn source_product(s: &str) -> &'static str {
    match s {
        "vcd" => "VMware Cloud Director",
        "vcfops" => "VCF Operations",
        "nsx" => "NSX Manager",
        "sddcm" => "SDDC Manager",
        "vcfa" => "VCF Automation",
        "avi" => "Avi Load Balancer",
        "recovery" => "VCF Protection and Recovery",
        "logs" => "VCF Operations for logs",
        _ => "vCenter Server",
    }
}

static SOURCES_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn sources_file(cfg: &WebConfig) -> PathBuf {
    cfg.inputs().join(".sources.json")
}

/// What each list holds, by list name (`inputs/.sources.json`, 0600). Since 1.9.0 the source
/// is chosen when a list is uploaded; older lists are recorded once by `record_source`.
pub fn list_sources(cfg: &WebConfig) -> std::collections::BTreeMap<String, String> {
    std::fs::read(sources_file(cfg)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn list_source(cfg: &WebConfig, name: &str) -> Option<String> {
    list_sources(cfg).remove(name)
}

fn edit_sources(cfg: &WebConfig, f: impl FnOnce(&mut std::collections::BTreeMap<String, String>)) -> Result<()> {
    let _g = SOURCES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = list_sources(cfg);
    f(&mut m);
    write_private(&sources_file(cfg), &serde_json::to_vec_pretty(&m)?, 0o600, &cfg.data)
}

pub fn set_list_source(cfg: &WebConfig, name: &str, source: &str) -> Result<()> {
    let s = source_name(source)?;
    edit_sources(cfg, |m| {
        m.insert(name.to_string(), s.to_string());
    })
}

pub fn forget_list_source(cfg: &WebConfig, name: &str) {
    let _ = edit_sources(cfg, |m| {
        m.remove(name);
    });
}

/// A collection or check must use the source its list was uploaded for.
pub fn require_source(cfg: &WebConfig, name: &str, source: &str) -> Result<()> {
    let want = source_name(source)?;
    if let Some(have) = list_source(cfg, name)
        && have != want
    {
        bail!(
            "the list '{name}' holds {}: choose {} as the source, or change the list on the Data Sources page",
            source_label(&have),
            source_product(&have)
        );
    }
    Ok(())
}

/// Lists without a recorded source (uploaded before 1.9.0, or copied in by hand), by name.
pub fn unrecorded_lists(cfg: &WebConfig) -> Vec<String> {
    let known = list_sources(cfg);
    files_with_ext(&cfg.inputs(), "csv")
        .into_iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .filter(|n| !known.contains_key(n))
        .collect()
}

/// Best guess for a list without a recorded source: every user name of the System organization
/// means Cloud Director.
pub fn guess_source(cfg: &WebConfig, name: &str) -> &'static str {
    let Ok(p) = named(&cfg.inputs(), name, "csv") else { return "vcenter" };
    match input::load(&p) {
        Ok((t, _)) if !t.is_empty() && t.iter().all(|t| t.username.to_ascii_lowercase().ends_with("@system")) => "vcd",
        _ => "vcenter",
    }
}

pub fn inputs(cfg: &WebConfig) -> Vec<InputInfo> {
    let sources = list_sources(cfg);
    files_with_ext(&cfg.inputs(), "csv")
        .into_iter()
        .map(|p| {
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let (vcenters, warnings, error) = match input::load(&p) {
                Ok((t, w)) => (t.len(), w.into_iter().filter(|x| !x.contains("readable by other users")).collect(), None),
                Err(e) => (0, vec![], Some(format!("{e:#}"))),
            };
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let source = sources.get(&name).cloned().unwrap_or_else(|| "vcenter".into());
            InputInfo { name, source, vcenters, size, uploaded: modified(&p), warnings, error }
        })
        .collect()
}

/// Validates an uploaded CSV with the same parser `collect` uses, then stores it (mode 0600)
/// together with what it holds.
pub fn save_input(cfg: &WebConfig, name: &str, bytes: &[u8], replace: bool, source: &str) -> Result<InputInfo> {
    let source = source_name(source)?;
    if bytes.len() > 1024 * 1024 {
        bail!("the file is larger than 1 MB");
    }
    let name = safe_name(name, "csv")?;
    let dest = cfg.inputs().join(&name);
    if dest.exists() && !replace {
        bail!("a list named '{name}' already exists: delete it first or tick 'Replace'");
    }
    let tmp = cfg.tmp().join(format!("upload-{}.csv", hex(&random_bytes::<8>())));
    write_private(&tmp, bytes, 0o600, &cfg.data)?;
    let parsed = input::load(&tmp);
    let res = match parsed {
        Ok((t, w)) => {
            if t.is_empty() {
                Err(anyhow::anyhow!("the file contains no server lines"))
            } else if t.len() > 500 {
                Err(anyhow::anyhow!("the file lists {} servers (500 at most)", t.len()))
            } else {
                std::fs::rename(&tmp, &dest).with_context(|| format!("cannot store {}", dest.display()))?;
                set_mode(&dest, 0o600);
                set_list_source(cfg, &name, source)?;
                Ok(InputInfo { name, source: source.to_string(), vcenters: t.len(), size: bytes.len() as u64, uploaded: modified(&dest), warnings: w.into_iter().filter(|x| !x.contains("readable by other users")).collect(), error: None })
            }
        }
        Err(e) => Err(anyhow::anyhow!("{}", format!("{e:#}").replace(&tmp.display().to_string(), &name))),
    };
    let _ = std::fs::remove_file(&tmp);
    res
}

/// The list without passwords.
pub fn preview_input(cfg: &WebConfig, name: &str) -> Result<(Vec<InputRow>, Vec<String>)> {
    let p = named(&cfg.inputs(), name, "csv")?;
    let (t, w) = input::load(&p)?;
    Ok((
        t.into_iter()
            .map(|t| InputRow {
                fqdn: t.fqdn.clone(),
                ip: t.ip.map(|i| i.to_string()).unwrap_or_default(),
                port: t.port,
                username: t.username.clone(),
                password: "••••••••",
            })
            .collect(),
        w.into_iter().filter(|x| !x.contains("readable by other users")).collect(),
    ))
}

// ------------------------------------------------------------------ CA bundles

#[derive(Serialize)]
pub struct CaInfo {
    pub name: String,
    pub size: u64,
    pub uploaded: i64,
    pub certs: Vec<tlscert::CertInfo>,
}

pub fn ca_list(cfg: &WebConfig) -> Vec<CaInfo> {
    files_with_ext(&cfg.ca(), "pem")
        .into_iter()
        .map(|p| {
            let b = std::fs::read(&p).unwrap_or_default();
            let certs = tlscert::certs_from_pem(&b).map(|v| v.iter().filter_map(|c| tlscert::info_der(c).ok()).collect()).unwrap_or_default();
            CaInfo { name: p.file_name().unwrap().to_string_lossy().to_string(), size: b.len() as u64, uploaded: modified(&p), certs }
        })
        .collect()
}

pub fn save_ca(cfg: &WebConfig, name: &str, bytes: &[u8]) -> Result<CaInfo> {
    if bytes.len() > 1024 * 1024 {
        bail!("the file is larger than 1 MB");
    }
    let certs = tlscert::certs_from_pem(bytes)?;
    let infos: Vec<tlscert::CertInfo> = certs.iter().map(|c| tlscert::info_der(c)).collect::<Result<_>>()?;
    let lower = name.to_ascii_lowercase();
    let base = lower.strip_suffix(".crt").or_else(|| lower.strip_suffix(".cer")).map(|_| &name[..name.len() - 4]).unwrap_or(name);
    let name = safe_name(base, "pem")?;
    let dest = cfg.ca().join(&name);
    write_private(&dest, bytes, 0o640, &cfg.data)?;
    Ok(CaInfo { name, size: bytes.len() as u64, uploaded: modified(&dest), certs: infos })
}

// ------------------------------------------------------------------ anonymization

#[derive(Serialize)]
pub struct KeyInfo {
    pub exists: bool,
    pub created: i64,
    pub fingerprint: String,
}

pub fn key_info(cfg: &WebConfig) -> KeyInfo {
    match std::fs::read(cfg.anon_key()) {
        Ok(b) => KeyInfo { exists: true, created: modified(&cfg.anon_key()), fingerprint: hex(&Sha256::digest(&b)[..6]) },
        Err(_) => KeyInfo { exists: false, created: 0, fingerprint: String::new() },
    }
}

/// Creates the stable anonymization key if missing (or a new one when `replace`; the old one is kept as a backup).
pub fn ensure_key(cfg: &WebConfig, replace: bool) -> Result<KeyInfo> {
    let p = cfg.anon_key();
    if p.exists() && !replace {
        return Ok(key_info(cfg));
    }
    if p.exists() {
        let bak = cfg.keys().join(format!("anon.key.{}.old", chrono::Utc::now().format("%Y%m%d%H%M%S")));
        std::fs::rename(&p, &bak)?;
    }
    let k = crate::anon::random_key();
    write_private(&p, format!("{}\n", hex(&k)).as_bytes(), 0o600, &cfg.data)?;
    Ok(key_info(cfg))
}

/// Installs a key made with `veat-collector keygen` (same pseudonyms as earlier command-line runs).
pub fn upload_key(cfg: &WebConfig, bytes: &[u8]) -> Result<KeyInfo> {
    if bytes.len() > 4096 {
        bail!("a key file is a short line of text (veat-collector keygen); this file is too large");
    }
    if bytes.iter().filter(|b| !b.is_ascii_whitespace()).count() < 16 {
        bail!("the key is too short (use `veat-collector keygen` to make one)");
    }
    let p = cfg.anon_key();
    if p.exists() {
        let bak = cfg.keys().join(format!("anon.key.{}.old", chrono::Utc::now().format("%Y%m%d%H%M%S")));
        std::fs::rename(&p, &bak)?;
    }
    write_private(&p, bytes, 0o600, &cfg.data)?;
    Ok(key_info(cfg))
}

#[derive(Serialize)]
pub struct MapInfo {
    pub name: String,
    pub size: u64,
    pub created: i64,
    pub entries: usize,
}

pub fn maps(cfg: &WebConfig) -> Vec<MapInfo> {
    let mut v: Vec<MapInfo> = files_with_ext(&cfg.maps(), "csv")
        .into_iter()
        .map(|p| {
            let entries = std::fs::read_to_string(&p).map(|s| s.lines().count().saturating_sub(1)).unwrap_or(0);
            MapInfo { name: p.file_name().unwrap().to_string_lossy().to_string(), size: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), created: modified(&p), entries }
        })
        .collect();
    v.sort_by_key(|m| std::cmp::Reverse(m.created));
    v
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(safe_name("prod vCenters.csv", "csv").unwrap(), "prod_vCenters.csv");
        assert_eq!(safe_name("C:\\Users\\me\\list.CSV", "csv").unwrap(), "list.csv");
        assert_eq!(safe_name("../../etc/passwd", "csv").unwrap(), "passwd.csv");
        assert!(safe_name("...", "csv").is_err());
        assert_eq!(safe_name("vmca.pem", "pem").unwrap(), "vmca.pem");
    }

    #[test]
    fn sources_and_templates() {
        assert_eq!(source_name("").unwrap(), "vcenter");
        assert_eq!(source_name(" vcfops ").unwrap(), "vcfops");
        assert_eq!(source_name("NSX").unwrap(), "nsx");
        assert!(source_name("bogus").is_err());
        assert_eq!(source_label("recovery"), "VCF Protection and Recovery sites");
        assert_eq!(source_label("vcfops"), "VCF Operations instances");
        assert_eq!(source_product("vcd"), "VMware Cloud Director");
        // the templates the web service hands out match the files installed with the release
        // and load with the collector's own rules
        let dir = std::env::temp_dir().join(format!("veatc-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let api_files: Vec<(String, &str, usize)> = crate::api::METAS.iter().map(|m| (format!("{}.csv", m.source.key()), m.template, m.template.lines().filter(|l| !l.starts_with('#')).count() - 1)).collect();
        let mut all: Vec<(&str, &str, usize)> = vec![(input::TEMPLATE, "vcenters.csv", 2), (input::VCD_TEMPLATE, "vcd.csv", 1), (input::VCFOPS_TEMPLATE, "vcfops.csv", 2)];
        all.extend(api_files.iter().map(|(f, b, n)| (*b, f.as_str(), *n)));
        for (body, file, rows) in all {
            let shipped = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(file)).unwrap();
            assert_eq!(shipped, body, "examples/{file} differs from its template");
            let p = dir.join(file);
            std::fs::write(&p, body).unwrap();
            assert_eq!(input::load(&p).unwrap().0.len(), rows, "{file}");
        }
        let p = dir.join("vcfops.csv");
        let (t, _) = input::load(&p).unwrap();
        assert_eq!(t[1].username, "vIDMAuthSource\\svc-veat@example.local");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
