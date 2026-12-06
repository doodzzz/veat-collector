//! Uploading collections to Box or Google Drive: one ZIP per vCenter collection (workbook, CSV
//! folder, collection summary and debug log of that collection), into a folder named after the
//! collection date. The anonymization map is never part of it.

use crate::cloud::{self, Uploader};
use crate::events;
use crate::web::files;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// One vCenter collection: its folder and export stamp (YYYY-MM-DD_HH.MM.SS).
#[derive(Clone, Debug)]
pub struct Collection {
    /// Label used in events and messages.
    pub key: String,
    pub folder: PathBuf,
    pub stamp: String,
}

impl Collection {
    pub fn from_paths(key: &str, export: Option<&str>, csv_dir: Option<&str>) -> Option<Collection> {
        let p = PathBuf::from(export.or(csv_dir)?);
        let stamp = files::stamp_of(&p.file_name()?.to_string_lossy())?.to_string();
        Some(Collection { key: key.to_string(), folder: p.parent()?.to_path_buf(), stamp })
    }

    pub fn zip_name(&self) -> String {
        zip_name_for(&self.folder, &self.stamp)
    }

    /// Remote folder: the collection date.
    pub fn date(&self) -> String {
        self.stamp.chars().take(10).collect()
    }

    /// Writes the ZIP into `dir`; entries sit under `<vCenter folder>/`.
    pub fn zip(&self, dir: &Path) -> Result<tempfile::NamedTempFile> {
        let items = files::stamp_files(&self.folder, &self.stamp);
        if !items.iter().any(|p| files::stamp_of(&p.file_name().unwrap_or_default().to_string_lossy()).is_some()) {
            bail!("the export {} is no longer in {}", self.stamp, self.folder.display());
        }
        std::fs::create_dir_all(dir).ok();
        let tmp = tempfile::Builder::new().prefix(".veatc-upload-").suffix(".zip").tempfile_in(dir).with_context(|| format!("cannot create a temporary file in {}", dir.display()))?;
        let base = self.folder.parent().unwrap_or(Path::new("/"));
        let w = std::io::BufWriter::new(tmp.reopen()?);
        files::write_zip(w, base, &items, "")?;
        Ok(tmp)
    }
}

/// `<vCenter folder>_<stamp>.zip`
pub fn zip_name_for(folder: &Path, stamp: &str) -> String {
    let n = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "vcenter".into());
    format!("{n}_{stamp}.zip")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct UploadResult {
    pub dest_id: String,
    pub dest: String,
    pub kind: String,
    /// ok, failed or cancelled
    pub status: String,
    pub file: String,
    pub folder: String,
    pub bytes: u64,
    pub url: String,
    pub replaced: bool,
    pub seconds: f64,
    pub message: String,
}

/// Signed-in clients for the destinations named in `keys` (ids or names).
pub fn prepare(destinations_file: &Path, keys: &[String]) -> Result<Vec<Arc<Uploader>>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let list = cloud::load(destinations_file)?;
    let mut out: Vec<Arc<Uploader>> = Vec::new();
    for k in keys {
        let d = cloud::find(&list, k)?;
        if out.iter().any(|u| u.d.id == d.id) {
            continue;
        }
        out.push(Arc::new(Uploader::new(d, &cloud::ca_dir(destinations_file))?));
    }
    Ok(out)
}

fn upload_sem() -> &'static tokio::sync::Semaphore {
    static S: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    S.get_or_init(|| tokio::sync::Semaphore::new(4))
}

fn tmp_dir() -> PathBuf {
    std::env::var_os("VEATC_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1_048_576.0)
}

/// Appends a line to the vCenter's debug log (best effort).
fn note(folder: &Path, level: &str, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(folder.join("veat-collector-debug.log")) {
        let _ = writeln!(f, "{} {level:<5} {line}", crate::util::now_fixed().format("%Y-%m-%dT%H:%M:%S%:z"));
    }
}

/// Uploads one collection to every destination; one result per destination.
pub async fn upload_collection(ups: &[Arc<Uploader>], c: &Collection) -> Vec<UploadResult> {
    let mut out = Vec::new();
    if ups.is_empty() {
        return out;
    }
    let _permit = upload_sem().acquire().await.expect("semaphore");
    let base = |u: &Uploader| UploadResult {
        dest_id: u.d.id.clone(),
        dest: u.d.name.clone(),
        kind: u.d.kind_label().to_string(),
        file: c.zip_name(),
        folder: c.date(),
        ..Default::default()
    };
    let zip = match tokio::task::block_in_place(|| c.zip(&tmp_dir())) {
        Ok(z) => z,
        Err(e) => {
            for u in ups {
                let r = UploadResult { status: "failed".into(), message: format!("cannot build the ZIP: {e:#}"), ..base(u) };
                report(c, &r);
                out.push(r);
            }
            return out;
        }
    };
    let size = zip.as_file().metadata().map(|m| m.len()).unwrap_or(0);
    for u in ups {
        let t = Instant::now();
        events::emit(serde_json::json!({"ev": "upload", "vc": c.key, "result": UploadResult { status: "uploading".into(), bytes: size, ..base(u) }}));
        let r = match events::or_cancel(u.upload(&c.date(), zip.path(), &c.zip_name())).await {
            Ok(up) => UploadResult {
                status: "ok".into(),
                bytes: if up.bytes > 0 { up.bytes } else { size },
                url: up.url,
                replaced: up.replaced,
                seconds: (t.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                message: if up.replaced { "replaced the earlier upload of this collection (new version)".into() } else { String::new() },
                ..base(u)
            },
            Err(e) if events::is_cancel(&e) => UploadResult { status: "cancelled".into(), message: "stopped before the upload finished".into(), ..base(u) },
            Err(e) => UploadResult { status: "failed".into(), message: format!("{e:#}"), seconds: (t.elapsed().as_secs_f64() * 10.0).round() / 10.0, ..base(u) },
        };
        report(c, &r);
        out.push(r);
    }
    out
}

fn report(c: &Collection, r: &UploadResult) {
    let line = match r.status.as_str() {
        "ok" => format!("{} uploaded to {} '{}' as {}/{} ({}, {:.1} s){}", c.zip_name(), r.kind, r.dest, r.folder, r.file, mb(r.bytes), r.seconds, if r.replaced { ", replacing the earlier upload" } else { "" }),
        "cancelled" => format!("upload of {} to {} '{}' stopped", c.zip_name(), r.kind, r.dest),
        _ => format!("upload of {} to {} '{}' failed: {}", c.zip_name(), r.kind, r.dest, r.message),
    };
    note(&c.folder, if r.status == "ok" { "INFO" } else { "WARN" }, &format!("upload: {line}"));
    if events::on() {
        events::emit(serde_json::json!({"ev": "upload", "vc": c.key, "result": r}));
        events::emit(serde_json::json!({"ev": "log", "vc": c.key, "level": if r.status == "ok" { "INFO" } else { "WARN" }, "msg": line}));
    } else if r.status == "ok" {
        println!("{}: {line}", c.key);
    } else {
        eprintln!("warning: {}: {line}", c.key);
    }
}

/// One line per destination for summaries.
pub fn summary(rs: &[UploadResult]) -> String {
    rs.iter()
        .map(|r| match r.status.as_str() {
            "ok" => format!("{} '{}': ok", r.kind, r.dest),
            s => format!("{} '{}': {s}{}", r.kind, r.dest, if r.message.is_empty() { String::new() } else { format!(" ({})", r.message) }),
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The collections a command-line path stands for: a workbook or CSV folder (that collection),
/// a vCenter folder (its newest collection) or a folder holding vCenter folders (the newest
/// collection of each).
pub fn resolve(path: &Path) -> Result<Vec<Collection>> {
    let key = path.display().to_string();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if let Some(st) = files::stamp_of(&name) {
        let folder = path.parent().ok_or_else(|| anyhow!("{key}: no parent folder"))?.to_path_buf();
        return Ok(vec![Collection { key: shown(&folder), folder, stamp: st.to_string() }]);
    }
    if !path.is_dir() {
        bail!("{key}: not a collection (give a vCenter folder, a folder of vCenter folders or an export workbook)");
    }
    let dirs = files::vcenter_dirs(path);
    if dirs.is_empty() {
        bail!("{key}: no collected vCenter found");
    }
    let mut out = Vec::new();
    for d in dirs {
        if let Some(st) = files::latest_stamp(&d) {
            out.push(Collection { key: shown(&d), folder: d, stamp: st });
        }
    }
    if out.is_empty() {
        bail!("{key}: no export found");
    }
    Ok(out)
}

/// A path as shown in messages, without a leading "./".
fn shown(p: &Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix("./").map(String::from).unwrap_or(s)
}

/// `veat-collector upload`: uploads existing collections. Exit code 0, 2 when an upload
/// failed, 130 when stopped.
pub async fn run(destinations_file: &Path, to: &[String], paths: &[PathBuf], events_on: bool) -> Result<i32> {
    if events_on {
        events::enable();
    }
    if to.is_empty() {
        bail!("choose at least one destination with --to");
    }
    let ups = prepare(destinations_file, to)?;
    let mut cols: Vec<Collection> = Vec::new();
    for p in paths {
        for c in resolve(p)? {
            if !cols.iter().any(|x| x.folder == c.folder && x.stamp == c.stamp) {
                cols.push(c);
            }
        }
    }
    events::set_stop_note("stopping: abandoning the uploads in progress; nothing is left behind locally (send the signal again to exit at once)");
    events::install_signal_handlers();
    events::emit(serde_json::json!({"ev": "start", "vcenters": cols.iter().map(|c| c.key.clone()).collect::<Vec<_>>(), "destinations": ups.iter().map(|u| u.d.name.clone()).collect::<Vec<_>>()}));
    if !events::on() {
        println!("Uploading {} collection(s) to {}", cols.len(), ups.iter().map(|u| format!("{} '{}'", u.d.kind_label(), u.d.name)).collect::<Vec<_>>().join(", "));
    }
    let started = Instant::now();
    let mut tasks = Vec::new();
    for c in cols {
        let ups = ups.clone();
        tasks.push(tokio::spawn(async move {
            events::phase(&c.key, "uploading");
            let rs = upload_collection(&ups, &c).await;
            let status = if rs.iter().all(|r| r.status == "ok") {
                "ok"
            } else if rs.iter().any(|r| r.status == "cancelled") {
                "cancelled"
            } else {
                "failed"
            };
            events::emit(serde_json::json!({"ev": "done", "vc": c.key, "outcome": {"status": status, "message": summary(&rs), "debug_log": c.folder.join("veat-collector-debug.log").display().to_string()}}));
            (c, rs, status)
        }));
    }
    let (mut ok, mut failed, mut cancelled) = (0, 0, 0);
    for t in tasks {
        match t.await {
            Ok((_, _, "ok")) => ok += 1,
            Ok((_, _, "cancelled")) => cancelled += 1,
            _ => failed += 1,
        }
    }
    events::emit(serde_json::json!({"ev": "finish", "ok": ok, "failed": failed, "cancelled": cancelled, "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0}));
    if !events::on() {
        println!("\n{ok} uploaded, {failed} failed{} in {:.1}s", if cancelled > 0 { format!(", {cancelled} stopped") } else { String::new() }, started.elapsed().as_secs_f64());
    }
    Ok(if cancelled > 0 { 130 } else if failed > 0 { 2 } else { 0 })
}

/// `veat-collector destinations`: lists them, or tests one.
pub async fn destinations(destinations_file: &Path, test: Option<&str>) -> Result<i32> {
    let list = cloud::load(destinations_file)?;
    if let Some(k) = test {
        let d = cloud::find(&list, k)?;
        let u = Uploader::new(d, &cloud::ca_dir(destinations_file))?;
        return match u.test().await {
            Ok(m) => {
                println!("{m}");
                Ok(0)
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                Ok(1)
            }
        };
    }
    if list.is_empty() {
        println!("No upload destinations in {} (set them up on the web page, Uploads).", destinations_file.display());
        return Ok(0);
    }
    let w = list.iter().map(|d| d.name.chars().count()).max().unwrap_or(4).max(4);
    println!("{:<w$}  {:<12}  FOLDER", "NAME", "TYPE");
    for d in &list {
        println!("{:<w$}  {:<12}  {}", d.name, d.kind_label(), d.folder);
    }
    Ok(0)
}

// ---------------------------------------------------------------- retention

/// Uploaded copies moved to the trash in one destination.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RemoteTrash {
    pub dest_id: String,
    pub dest: String,
    pub kind: String,
    /// ok or failed
    pub status: String,
    pub trashed: usize,
    /// Not found there (never uploaded, or already removed).
    pub missing: usize,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Retention {
    pub keep: usize,
    /// ok, nothing, skipped (an upload failed) or failed
    pub status: String,
    /// Collections deleted locally (stamps, oldest first).
    pub deleted: Vec<String>,
    pub message: String,
    pub remote: Vec<RemoteTrash>,
}

impl Retention {
    pub fn failed(&self) -> bool {
        self.status == "failed" || self.remote.iter().any(|r| r.status == "failed")
    }

    pub fn summary(&self) -> String {
        let mut s = match self.status.as_str() {
            "nothing" => format!("keeps the newest {}: nothing older", self.keep),
            "skipped" => format!("keeps the newest {}: {}", self.keep, self.message),
            "failed" if self.deleted.is_empty() => format!("keeps the newest {}: {}", self.keep, self.message),
            "failed" => format!("keeps the newest {}: deleted {} older collection(s), then {}", self.keep, self.deleted.len(), self.message),
            _ => format!("keeps the newest {}: deleted {} older collection(s)", self.keep, self.deleted.len()),
        };
        for r in self.remote.iter().filter(|r| r.status == "ok" && r.trashed + r.missing > 0) {
            s.push_str(&format!("; {} '{}': {} moved to the trash", r.kind, r.dest, r.trashed));
        }
        s
    }
}

/// Keeps the newest `keep` collections of a vCenter folder. For each older one, oldest first,
/// its uploaded ZIP is first moved to the trash in every destination (empty date folders too),
/// then the local copy is deleted. A destination error stops there and keeps the local copy, so
/// the next run tries again and nothing is left behind in a destination.
pub async fn retain(ups: &[Arc<Uploader>], folder: &Path, key: &str, keep: usize, uploads: &[UploadResult]) -> Retention {
    let mut r = Retention { keep, status: "ok".into(), ..Default::default() };
    let old = files::beyond(folder, keep);
    r.remote = ups
        .iter()
        .map(|u| RemoteTrash { dest_id: u.d.id.clone(), dest: u.d.name.clone(), kind: u.d.kind_label().into(), status: "ok".into(), ..Default::default() })
        .collect();
    if old.is_empty() {
        r.status = "nothing".into();
        r.remote.clear();
    } else if uploads.iter().any(|x| x.status != "ok") {
        r.status = "skipped".into();
        r.message = "an upload failed, so nothing was deleted (the destinations keep their copies)".into();
        r.remote.clear();
    } else {
        'stamps: for st in &old {
            let date: String = st.chars().take(10).collect();
            let name = zip_name_for(folder, st);
            for (u, t) in ups.iter().zip(r.remote.iter_mut()) {
                match events::or_cancel(u.trash(&date, &name)).await {
                    Ok(true) => t.trashed += 1,
                    Ok(false) => t.missing += 1,
                    Err(e) => {
                        t.status = "failed".into();
                        t.message = if events::is_cancel(&e) { "stopped".into() } else { format!("{e:#}") };
                        r.status = "failed".into();
                        r.message = format!("{} '{}': {}; {st} and newer are kept locally", t.kind, t.dest, t.message);
                        break 'stamps;
                    }
                }
            }
            let (_, err) = files::delete_collections(folder, std::slice::from_ref(st));
            if let Some(e) = err {
                r.status = "failed".into();
                r.message = e;
                break;
            }
            r.deleted.push(st.clone());
        }
    }
    let line = format!("retention: {}{}", r.summary(), if r.deleted.is_empty() { String::new() } else { format!(" ({})", r.deleted.join(", ")) });
    note(folder, if r.failed() { "WARN" } else { "INFO" }, &line);
    if events::on() {
        events::emit(serde_json::json!({"ev": "retention", "vc": key, "result": r}));
        events::emit(serde_json::json!({"ev": "log", "vc": key, "level": if r.failed() { "WARN" } else { "INFO" }, "msg": line}));
    } else if r.failed() {
        eprintln!("warning: {key}: {line}");
    } else {
        println!("{key}: {line}");
    }
    r
}
