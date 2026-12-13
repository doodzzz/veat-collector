//! Browsing and downloading the collected files: safe path resolution under the exports folder,
//! directory listings, single-file downloads and streamed ZIP archives.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Resolves a client-supplied relative path inside `root`; refuses anything that could escape it.
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = rel.trim_matches('/');
    if rel.contains('\0') || rel.contains('\\') {
        bail!("invalid path");
    }
    let mut p = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => {
                if s.to_str().map(|x| x.starts_with('.')).unwrap_or(true) {
                    bail!("invalid path");
                }
                p.push(s);
            }
            Component::CurDir => {}
            _ => bail!("invalid path"),
        }
    }
    let canon_root = root.canonicalize().with_context(|| format!("{} is missing", root.display()))?;
    let canon = p.canonicalize().context("not found")?;
    if !canon.starts_with(&canon_root) {
        bail!("invalid path");
    }
    Ok(canon)
}

pub fn rel_of(root: &Path, p: &Path) -> String {
    let r = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    p.strip_prefix(&r).map(|x| x.to_string_lossy().to_string()).unwrap_or_default()
}

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
    pub kind: &'static str,
    /// For a vCenter folder: latest export stamp, last status, VM/host counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vcenter: Option<VcSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<usize>,
    /// Collection stamp of a workbook or CSV folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
}

#[derive(Serialize, Default)]
pub struct VcSummary {
    pub latest: Option<String>,
    pub exports: usize,
    pub status: String,
    pub vms: u64,
    pub hosts: u64,
    pub message: String,
    pub anonymized: bool,
    /// "vcd" for a Cloud Director folder, "vcfops" for a VCF Operations folder.
    pub source: String,
    pub orgs: u64,
    pub instances: u64,
    pub domains: u64,
    pub certificates: u64,
    pub passwords: u64,
    /// JSON API sources: what was read ("12 segments", ...) and the Health sheet findings.
    pub items: Vec<String>,
    pub findings: u64,
}

fn mtime(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn kind(name: &str, dir: bool) -> &'static str {
    if dir {
        return if name.ends_with("_csv") || name == "csv" { "csvdir" } else { "dir" };
    }
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "xlsx" => "xlsx",
        "csv" => "csv",
        "log" => "log",
        "json" => "json",
        _ => "file",
    }
}

/// File name prefix of exports written by versions before 1.2.0 (still recognised so that
/// older exports keep showing up as "latest").
const LEGACY_PREFIX: &str = "RVTools_export_all_";

/// Export stamp in a name: VEAT-Collector_export_all_<source>_YYYY-MM-DD_HH.MM.SS(.xlsx|_csv),
/// the Cloud Director workbook VEAT-Collector_vcd_export_…, and the names written before
/// 1.8.1, which had no source (VEAT-Collector_export_all_YYYY-MM-DD_HH.MM.SS.xlsx).
pub fn stamp_of(name: &str) -> Option<&str> {
    let rest = name
        .strip_prefix(crate::schema::export_prefix().as_str())
        .or_else(|| name.strip_prefix(crate::schema::vcd_export_prefix().as_str()))
        .or_else(|| name.strip_prefix(crate::schema::vcfops_export_prefix().as_str()))
        .or_else(|| crate::api::METAS.iter().find_map(|m| name.strip_prefix(crate::api::export_prefix(m.source).as_str())))
        .or_else(|| name.strip_prefix(LEGACY_PREFIX))?;
    let body = rest.strip_suffix(".xlsx").or_else(|| rest.strip_suffix("_csv"))?;
    if body.len() < 19 || !body.is_char_boundary(body.len() - 19) {
        return None;
    }
    let (source, st) = body.split_at(body.len() - 19);
    if !source.is_empty() && (source.len() < 2 || !source.ends_with('_')) {
        return None;
    }
    let ok = st.as_bytes().iter().enumerate().all(|(i, b)| match i {
        4 | 7 => *b == b'-',
        10 => *b == b'_',
        13 | 16 => *b == b'.',
        _ => b.is_ascii_digit(),
    });
    if ok { Some(st) } else { None }
}

pub fn is_vcenter_dir(p: &Path) -> bool {
    if p.join("collection-summary.json").is_file() {
        return true;
    }
    std::fs::read_dir(p)
        .map(|rd| rd.flatten().any(|e| stamp_of(&e.file_name().to_string_lossy()).is_some()))
        .unwrap_or(false)
}

fn vc_summary(p: &Path) -> VcSummary {
    let mut s = VcSummary::default();
    let mut stamps: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            if let Some(st) = stamp_of(&e.file_name().to_string_lossy()) {
                stamps.push(st.to_string());
            }
        }
    }
    stamps.sort();
    stamps.dedup();
    s.exports = stamps.len();
    s.latest = stamps.last().cloned();
    if let Ok(b) = std::fs::read(p.join("collection-summary.json"))
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b)
    {
        s.status = v["status"].as_str().unwrap_or("").to_string();
        s.vms = v["vms"].as_u64().unwrap_or(0);
        s.hosts = v["hosts"].as_u64().unwrap_or(0);
        s.message = v["message"].as_str().unwrap_or("").to_string();
        s.anonymized = v["anonymized"].as_bool().unwrap_or(false);
        s.source = v["source"].as_str().unwrap_or("").to_string();
        s.orgs = v["orgs"].as_u64().unwrap_or(0);
        s.instances = v["instances"].as_u64().unwrap_or(0);
        s.domains = v["domains"].as_u64().unwrap_or(0);
        s.certificates = v["certificates"].as_u64().unwrap_or(0);
        s.passwords = v["passwords"].as_u64().unwrap_or(0);
        s.items = v["items"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        s.findings = v["findings"].as_u64().unwrap_or(0);
    }
    s
}

pub fn list(root: &Path, dir: &Path) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        // run summaries are shown on the Logs page, not among the exports
        if name.starts_with('.') || name.ends_with(".partial") || (is_run_summary(&name) && e.path().is_file()) {
            continue;
        }
        let Ok(m) = std::fs::metadata(e.path()) else { continue };
        let dir = m.is_dir();
        let path = e.path();
        out.push(Entry {
            kind: kind(&name, dir),
            path: rel_of(root, &path),
            size: if dir { 0 } else { m.len() },
            modified: mtime(&m),
            vcenter: if dir && is_vcenter_dir(&path) { Some(vc_summary(&path)) } else { None },
            items: if dir { std::fs::read_dir(&path).map(|r| r.count()).ok() } else { None },
            stamp: stamp_of(&name).map(String::from),
            dir,
            name,
        });
    }
    // folders first, then newest exports first
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| if a.dir { a.name.to_lowercase().cmp(&b.name.to_lowercase()) } else { b.name.cmp(&a.name) }));
    Ok(out)
}

/// File name prefix of the run summary CSV that every `collect` writes into its output folder.
pub const RUN_SUMMARY_PREFIX: &str = "veat-collector-summary_";

pub fn is_run_summary(name: &str) -> bool {
    name.starts_with(RUN_SUMMARY_PREFIX) && name.ends_with(".csv")
}

/// One run summary CSV, for the Logs page.
#[derive(Serialize, Debug)]
pub struct RunSummary {
    /// Path relative to the exports root.
    pub path: String,
    pub name: String,
    /// Output folder of the run, relative to the exports root ("" = Exports itself).
    pub folder: String,
    pub stamp: Option<String>,
    pub size: u64,
    pub modified: i64,
    /// vCenters / Cloud Directors of the run, as named in the CSV.
    pub sources: Vec<String>,
    pub ok: usize,
    pub failed: usize,
}

fn read_run_summary(root: &Path, p: &Path) -> RunSummary {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let m = std::fs::metadata(p).ok();
    let mut s = RunSummary {
        path: rel_of(root, p),
        folder: p.parent().map(|d| rel_of(root, d)).unwrap_or_default(),
        stamp: name.strip_prefix(RUN_SUMMARY_PREFIX).and_then(|r| r.strip_suffix(".csv")).map(String::from),
        size: m.as_ref().map(|m| m.len()).unwrap_or(0),
        modified: m.as_ref().map(mtime).unwrap_or(0),
        sources: Vec::new(),
        ok: 0,
        failed: 0,
        name,
    };
    if let Ok(mut r) = csv::ReaderBuilder::new().flexible(true).from_path(p) {
        let h = r.headers().cloned().unwrap_or_default();
        let col = |n: &str| h.iter().position(|x| x == n);
        let (vc, st) = (col("vcenter"), col("status"));
        for rec in r.records().flatten() {
            if let Some(v) = vc.and_then(|i| rec.get(i)) {
                s.sources.push(v.to_string());
            }
            match st.and_then(|i| rec.get(i)) {
                Some(x) if x.starts_with("ok") => s.ok += 1,
                Some(_) => s.failed += 1,
                None => {}
            }
        }
    }
    s
}

/// Every run summary CSV under the exports root (output folders up to 4 levels deep), newest first.
pub fn run_summaries(root: &Path) -> Vec<RunSummary> {
    fn walk(root: &Path, p: &Path, depth: usize, out: &mut Vec<RunSummary>) {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            if path.is_file() && is_run_summary(&name) {
                out.push(read_run_summary(root, &path));
            } else if depth > 0 && path.is_dir() && !name.ends_with("_csv") && !std::fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(true) {
                walk(root, &path, depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, 4, &mut out);
    out.sort_by(|a, b| b.stamp.cmp(&a.stamp).then_with(|| b.modified.cmp(&a.modified)).then_with(|| a.path.cmp(&b.path)));
    out
}

/// Every vCenter folder under `base` (depth-limited), relative paths kept.
pub fn vcenter_dirs(base: &Path) -> Vec<PathBuf> {
    fn walk(p: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if is_vcenter_dir(p) {
            out.push(p.to_path_buf());
            return;
        }
        if depth == 0 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(p) {
            let mut v: Vec<_> = rd.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).collect();
            v.sort_by_key(|e| e.file_name());
            for e in v {
                walk(&e.path(), depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(base, 4, &mut out);
    out
}

/// (stamp, path) of every workbook and CSV folder in a vCenter folder, oldest first.
fn stamped(vc: &Path) -> Vec<(String, PathBuf)> {
    let mut items: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(vc) {
        for e in rd.flatten() {
            if let Some(st) = stamp_of(&e.file_name().to_string_lossy()) {
                items.push((st.to_string(), e.path()));
            }
        }
    }
    items.sort();
    items
}

/// Stamps of every collection in a vCenter folder, oldest first.
pub fn stamps(vc: &Path) -> Vec<String> {
    let mut v: Vec<String> = stamped(vc).into_iter().map(|x| x.0).collect();
    v.dedup();
    v
}

/// Deletes the workbook and CSV folder of each stamp (either name prefix). Returns the stamps
/// that are gone; the first failure stops and is returned with what was already deleted.
pub fn delete_collections(vc: &Path, which: &[String]) -> (Vec<String>, Option<String>) {
    let items = stamped(vc);
    let mut done = Vec::new();
    for st in which {
        let mut ok = true;
        for (_, p) in items.iter().filter(|x| &x.0 == st) {
            let r = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            if let Err(e) = r {
                let why = if e.kind() == std::io::ErrorKind::PermissionDenied {
                    format!("{e} (the folder may belong to root from an older command-line run: chmod g+w it, or delete it as root)")
                } else {
                    e.to_string()
                };
                return (done, Some(format!("cannot delete {}: {why}", p.display())));
            }
            ok &= !p.exists();
        }
        if ok {
            done.push(st.clone());
        }
    }
    (done, None)
}

/// The stamps beyond the newest `keep` (oldest first).
pub fn beyond(vc: &Path, keep: usize) -> Vec<String> {
    let all = stamps(vc);
    if keep == 0 || all.len() <= keep { Vec::new() } else { all[..all.len() - keep].to_vec() }
}

/// Stamp of the newest export in a vCenter folder.
pub fn latest_stamp(vc: &Path) -> Option<String> {
    stamped(vc).last().map(|x| x.0.clone())
}

/// Files of the newest export in a vCenter folder: workbook and CSV folder of the newest
/// timestamp, plus the debug log and the last collection summary.
pub fn latest_files(vc: &Path) -> Vec<PathBuf> {
    match latest_stamp(vc) {
        Some(st) => stamp_files(vc, &st),
        None => stamp_files(vc, ""),
    }
}

/// Files of the export with this stamp in a vCenter folder (workbook, CSV folder), plus the
/// debug log and the collection summary.
pub fn stamp_files(vc: &Path, stamp: &str) -> Vec<PathBuf> {
    let items = stamped(vc);
    let mut files = Vec::new();
    if !stamp.is_empty() && items.iter().any(|x| x.0 == stamp) {
        let newest = stamp.to_string();
        let mut same: Vec<PathBuf> = items.iter().filter(|x| x.0 == newest).map(|x| x.1.clone()).collect();
        same.sort_by_key(|p| p.is_dir());
        let has_csv = items.iter().any(|x| x.1.is_dir());
        files.extend(same);
        if !has_csv && vc.join("csv").is_dir() {
            // exports made by 1.0.0 kept their CSV files in csv/
            files.push(vc.join("csv"));
        }
    }
    for n in ["collection-summary.json", "veat-collector-debug.log"] {
        let p = vc.join(n);
        if p.is_file() {
            files.push(p);
        }
    }
    files
}

#[derive(Serialize)]
pub struct ExportFile {
    pub path: String,
    pub vcenter: String,
    pub folder: String,
    pub stamp: String,
    pub size: u64,
}

/// Every collector workbook under `root`, newest first (for the comparison tool).
pub fn all_exports(root: &Path) -> Vec<ExportFile> {
    let mut v = Vec::new();
    for d in vcenter_dirs(root) {
        let folder = rel_of(root, &d);
        let vcenter = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(st) = stamp_of(&n)
                    && n.ends_with(".xlsx")
                {
                    v.push(ExportFile {
                        path: rel_of(root, &e.path()),
                        vcenter: vcenter.clone(),
                        folder: folder.clone(),
                        stamp: st.to_string(),
                        size: e.metadata().map(|m| m.len()).unwrap_or(0),
                    });
                }
            }
        }
    }
    v.sort_by(|a, b| b.stamp.cmp(&a.stamp).then_with(|| a.path.cmp(&b.path)));
    v
}

/// Name of the newest workbook in a vCenter folder.
pub fn latest_workbook(vc: &Path) -> Option<String> {
    latest_files(vc).into_iter().filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("xlsx")).find_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
}

/// Newest run summary CSV directly in `dir`.
pub fn latest_run_summary(dir: &Path) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).map(is_run_summary).unwrap_or(false))
        .collect();
    v.sort();
    v.pop()
}

/// Writes a ZIP of `items` (files or folders) to `w`, names relative to `base`, under `prefix/`.
pub fn write_zip<W: Write>(w: W, base: &Path, items: &[PathBuf], prefix: &str) -> Result<u64> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new_stream(w);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let deflated = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(6)).large_file(true);
    let mut n = 0u64;
    let mut stack: Vec<PathBuf> = items.iter().rev().cloned().collect();
    let mut files: Vec<PathBuf> = Vec::new();
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|x| !x.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with('.') || n.ends_with(".partial")).unwrap_or(true)).collect();
                v.sort();
                stack.extend(v.into_iter().rev());
            }
        } else if p.is_file() {
            files.push(p);
        }
    }
    for f in files {
        let rel = f.strip_prefix(base).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        let name = if prefix.is_empty() { rel } else { format!("{prefix}/{rel}") };
        let lower = name.to_ascii_lowercase();
        let opts = if lower.ends_with(".xlsx") || lower.ends_with(".zip") || lower.ends_with(".gz") { stored } else { deflated };
        let modified = std::fs::metadata(&f).ok().and_then(|m| m.modified().ok());
        let opts = match modified.and_then(zip_time) {
            Some(dt) => opts.last_modified_time(dt),
            None => opts,
        };
        z.start_file(name, opts)?;
        let mut src = std::fs::File::open(&f).with_context(|| format!("cannot read {}", f.display()))?;
        n += std::io::copy(&mut src, &mut z)?;
    }
    z.finish()?;
    Ok(n)
}

fn zip_time(t: SystemTime) -> Option<zip::DateTime> {
    let d: chrono::DateTime<chrono::Local> = t.into();
    use chrono::{Datelike, Timelike};
    zip::DateTime::from_date_and_time(d.year() as u16, d.month() as u8, d.day() as u8, d.hour() as u8, d.minute() as u8, d.second() as u8).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stamps_and_paths() {
        assert_eq!(stamp_of("VEAT-Collector_export_all_2026-12-05_13.51.03.xlsx"), Some("2026-12-05_13.51.03"));
        assert_eq!(stamp_of("VEAT-Collector_export_all_2026-12-05_13.51.03_csv"), Some("2026-12-05_13.51.03"));
        assert_eq!(stamp_of("VEAT-Collector_export_all_2026-12-05_13.51.03.xlsx.partial"), None);
        assert_eq!(stamp_of("VEAT-Collector_export_all_x.xlsx"), None);
        assert_eq!(stamp_of("VEAT-Collector_vcd_export_2026-12-09_18.00.00.xlsx"), Some("2026-12-09_18.00.00"));
        // since 1.8.1 the source is part of the name
        assert_eq!(stamp_of("VEAT-Collector_export_all_vc01.example.local_2026-12-10_09.00.00.xlsx"), Some("2026-12-10_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_export_all_vc01.example.local_8443_2026-12-10_09.00.00_csv"), Some("2026-12-10_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_vcd_export_vcd.example.local_2026-12-10_09.00.00.xlsx"), Some("2026-12-10_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_vcfops_export_ops.example.local_2026-12-13_09.00.00.xlsx"), Some("2026-12-13_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_nsx_export_nsx01.example.local_2026-12-14_09.00.00.xlsx"), Some("2026-12-14_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_recovery_export_dr01.example.local_443_2026-12-14_09.00.00_csv"), Some("2026-12-14_09.00.00"));
        assert_eq!(stamp_of("VEAT-Collector_export_all_vc012026-12-10_09.00.00.xlsx"), None);
        assert_eq!(stamp_of("VEAT-Collector_export_all_vc01_2026-12-10_09.00.00.xlsx.partial"), None);
        assert_eq!(stamp_of("VEAT-Collector_export_all_vc01_2026-12-10_09.00.00_csv.partial"), None);
        assert_eq!(stamp_of("VEAT-Collector_export_all__2026-12-10_09.00.00.xlsx"), None);
        assert_eq!(crate::schema::export_name(&crate::schema::export_prefix(), "vc01", "2026-12-10_09.00.00"), "VEAT-Collector_export_all_vc01_2026-12-10_09.00.00");
        assert_eq!(stamp_of(&format!("{LEGACY_PREFIX}2026-12-05_13.51.03.xlsx")), Some("2026-12-05_13.51.03"));
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("exports");
        // an older export (pre-1.2.0 name, with CSV folder) and a newer one
        std::fs::create_dir_all(root.join(format!("vc1/{LEGACY_PREFIX}2026-01-01_00.00.00_csv"))).unwrap();
        std::fs::write(root.join(format!("vc1/{LEGACY_PREFIX}2026-01-01_00.00.00.xlsx")), b"a").unwrap();
        std::fs::write(root.join("vc1/VEAT-Collector_export_all_2026-02-01_00.00.00.xlsx"), b"b").unwrap();
        std::fs::write(root.join("vc1/collection-summary.json"), b"{}").unwrap();
        std::fs::write(d.path().join("secret.txt"), b"x").unwrap();
        assert!(resolve(&root, "vc1").is_ok());
        assert!(resolve(&root, "../secret.txt").is_err());
        assert!(resolve(&root, "vc1/../../secret.txt").is_err());
        assert!(resolve(&root, "/etc/passwd").is_err() || resolve(&root, "/etc/passwd").unwrap().starts_with(root.canonicalize().unwrap()));
        assert!(resolve(&root, ".hidden").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.path().join("secret.txt"), root.join("link")).unwrap();
            assert!(resolve(&root, "link").is_err(), "symlinks out of the root are refused");
        }
        assert_eq!(stamps(&root.join("vc1")).len(), 2);
        assert_eq!(beyond(&root.join("vc1"), 1), vec!["2026-01-01_00.00.00".to_string()]);
        assert!(beyond(&root.join("vc1"), 2).is_empty() && beyond(&root.join("vc1"), 0).is_empty());
        let l = latest_files(&root.join("vc1"));
        let names: Vec<String> = l.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, vec!["VEAT-Collector_export_all_2026-02-01_00.00.00.xlsx", "collection-summary.json"]);
        assert_eq!(latest_workbook(&root.join("vc1")).as_deref(), Some("VEAT-Collector_export_all_2026-02-01_00.00.00.xlsx"));
        assert_eq!(vcenter_dirs(&root).len(), 1);
        let mut buf = Vec::new();
        write_zip(&mut buf, &root, &l, "latest").unwrap();
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(buf)).unwrap();
        assert_eq!(za.len(), 2);
        assert_eq!(za.by_index(0).unwrap().name(), "latest/vc1/VEAT-Collector_export_all_2026-02-01_00.00.00.xlsx");
        // a folder with a name from before 1.8.1 and two with the source in the name: ordered by stamp
        let vc2 = root.join("vc2.example.local");
        std::fs::create_dir_all(vc2.join("VEAT-Collector_export_all_vc2.example.local_2026-03-01_00.00.00_csv")).unwrap();
        std::fs::write(vc2.join("VEAT-Collector_export_all_vc2.example.local_2026-03-01_00.00.00.xlsx"), b"c").unwrap();
        std::fs::write(vc2.join("VEAT-Collector_export_all_2026-01-01_00.00.00.xlsx"), b"d").unwrap();
        std::fs::write(vc2.join("VEAT-Collector_export_all_vc2.example.local_2026-02-01_00.00.00.xlsx"), b"e").unwrap();
        assert_eq!(stamps(&vc2), vec!["2026-01-01_00.00.00", "2026-02-01_00.00.00", "2026-03-01_00.00.00"].into_iter().map(String::from).collect::<Vec<_>>());
        assert_eq!(beyond(&vc2, 2), vec!["2026-01-01_00.00.00".to_string()]);
        assert_eq!(latest_workbook(&vc2).as_deref(), Some("VEAT-Collector_export_all_vc2.example.local_2026-03-01_00.00.00.xlsx"));
        assert_eq!(stamp_files(&vc2, "2026-03-01_00.00.00").len(), 2);
        assert_eq!(delete_collections(&vc2, &["2026-01-01_00.00.00".to_string()]).0.len(), 1);
        assert!(!vc2.join("VEAT-Collector_export_all_2026-01-01_00.00.00.xlsx").exists());
        // run summaries: hidden from the listing, found for the Logs page (also in output folders)
        std::fs::write(root.join("veat-collector-summary_2026-03-01_00.00.10.csv"), "vcenter,ip,status\nvc1,,ok\nvc2.example.local,,failed\n").unwrap();
        std::fs::create_dir_all(root.join("q4/vc3/VEAT-Collector_export_all_2026-03-02_00.00.00_csv")).unwrap();
        std::fs::write(root.join("q4/veat-collector-summary_2026-03-02_00.00.10.csv"), "vcenter,ip,status\nvc3,,ok-with-warnings\n").unwrap();
        std::fs::write(root.join("q4/vc3/VEAT-Collector_export_all_2026-03-02_00.00.00_csv/veat-collector-summary_x.csv"), "x").unwrap();
        assert!(list(&root, &root).unwrap().iter().all(|e| !is_run_summary(&e.name)));
        let rs = run_summaries(&root);
        assert_eq!(rs.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), vec!["q4/veat-collector-summary_2026-03-02_00.00.10.csv", "veat-collector-summary_2026-03-01_00.00.10.csv"]);
        assert_eq!((rs[0].folder.as_str(), rs[0].ok, rs[0].failed, rs[0].sources.clone()), ("q4", 1, 0, vec!["vc3".to_string()]));
        assert_eq!((rs[1].folder.as_str(), rs[1].ok, rs[1].failed, rs[1].sources.len()), ("", 1, 1, 2));
    }
}
