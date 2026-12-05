//! vFileInfo (optional, like RVTools -GetFileInfo): datastore browse + zombie checks.
//! Needs the Datastore.Browse privilege, which the Read-only role does not have.

use crate::cell::Cell;
use crate::health::Health;
use crate::hostrows::Rows;
use crate::inv::{sort_key, Inv};
use crate::vim::{MoRef, Vim};
use crate::xml::Node;
use anyhow::{anyhow, Result};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub struct FileCtx<'a> {
    pub inv: &'a Inv,
    /// Every file that belongs to a registered VM (layoutEx), as "[ds] path".
    pub vm_files: &'a HashSet<String>,
    /// real VM name -> pseudonym (empty when not anonymizing)
    pub names: &'a HashMap<String, String>,
}

fn anon_path(p: &str, names: &HashMap<String, String>) -> String {
    if names.is_empty() {
        return p.to_string();
    }
    let (head, rest) = match p.find(']') {
        Some(i) => (&p[..=i], &p[i + 1..]),
        None => ("", p),
    };
    let lead = if rest.starts_with(' ') { " " } else { "" };
    let segs: Vec<String> = rest
        .trim_start()
        .split('/')
        .map(|seg| {
            if let Some(n) = names.get(seg) {
                return n.clone();
            }
            for (real, pseudo) in names {
                if !real.is_empty() && seg.starts_with(real.as_str()) {
                    let tail = &seg[real.len()..];
                    if tail.starts_with(['.', '_', '-']) {
                        return format!("{pseudo}{tail}");
                    }
                }
            }
            seg.to_string()
        })
        .collect();
    format!("{head}{lead}{}", segs.join("/"))
}

/// "[ds]/dir", "[ds] dir", "[ds] dir/" -> "[ds] dir/"; "[ds]" or "[ds]/" -> "[ds]" (RVTools form).
pub fn norm_folder(f: &str) -> String {
    let (head, rest) = match f.find(']') {
        Some(i) => (&f[..=i], &f[i + 1..]),
        None => ("", f),
    };
    let rest = rest.trim_start_matches([' ', '/']).trim_end_matches('/');
    if rest.is_empty() {
        head.to_string()
    } else if head.is_empty() {
        format!("{rest}/")
    } else {
        format!("{head} {rest}/")
    }
}

/// Full datastore path "[ds] dir/file" in a canonical form (for matching VM files).
pub fn norm_path(p: &str) -> String {
    match p.rfind('/') {
        Some(i) if p.find(']').map(|b| i > b).unwrap_or(true) => {
            let folder = norm_folder(&p[..i]);
            join(&folder, &p[i + 1..])
        }
        _ => {
            // "[ds] file" (root of the datastore)
            let folder = norm_folder(p.split(']').next().map(|h| format!("{h}]")).as_deref().unwrap_or(""));
            let file = p.split(']').nth(1).unwrap_or(p).trim_start_matches([' ', '/']);
            join(&folder, file)
        }
    }
}

fn join(folder: &str, file: &str) -> String {
    if folder.ends_with(']') { format!("{folder} {file}") } else { format!("{folder}{file}") }
}

async fn browse(vim: &Vim, browser: &MoRef, ds_name: &str, timeout: Duration) -> Result<Vec<Node>> {
    // Typed queries first (the first match decides the FileInfo subclass), then a plain FileQuery for the rest.
    let mut q = String::new();
    for t in [
        "VmConfigFileQuery",
        "TemplateConfigFileQuery",
        "VmDiskFileQuery",
        "VmSnapshotFileQuery",
        "VmNvramFileQuery",
        "VmLogFileQuery",
        "IsoImageFileQuery",
        "FloppyImageFileQuery",
        "FileQuery",
    ] {
        q.push_str(&format!("<query xsi:type=\"{t}\"/>"));
    }
    let args = format!(
        "<datastorePath>[{}]</datastorePath><searchSpec>{q}<details><fileType>true</fileType><fileSize>true</fileSize><modification>false</modification><fileOwner>false</fileOwner></details><matchPattern>*</matchPattern><sortFoldersFirst>true</sortFoldersFirst></searchSpec>",
        crate::xml::esc(ds_name)
    );
    let rv = vim.invoke("SearchDatastoreSubFolders_Task", browser, &args).await?;
    let task = rv.first().and_then(MoRef::from_node).ok_or_else(|| anyhow!("no task returned"))?;
    let started = Instant::now();
    loop {
        let o = vim.retrieve_one(&task, &["info"]).await?;
        let Some(mut o) = o else { return Err(anyhow!("task vanished")) };
        let Some(mut info) = o.take("info") else { return Err(anyhow!("task has no info")) };
        match info.s("state") {
            Some("success") => {
                let res = info.children.drain(..).find(|c| c.name == "result").map(|n| n.children).unwrap_or_default();
                return Ok(res);
            }
            Some("error") => {
                let msg = info.at("error.localizedMessage").map(|n| n.text.clone()).unwrap_or_else(|| "error".into());
                return Err(anyhow!("{msg}"));
            }
            _ => {}
        }
        if started.elapsed() > timeout {
            return Err(anyhow!("datastore browse timed out after {}s", timeout.as_secs()));
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
}

pub async fn collect(vim: &Vim, c: &FileCtx<'_>, health: &mut Health, timeout: Duration) -> Rows {
    let mut rows = Vec::new();
    let sdk = [Cell::from(c.inv.server.clone()), Cell::from(c.inv.vc_uuid.clone())];
    let ids: Vec<MoRef> = c.inv.datastores.iter().map(|d| d.obj.clone()).collect();
    let mut browsers: HashMap<String, MoRef> = HashMap::new();
    let _ = vim
        .retrieve_objects(&ids, "Datastore", &["browser"], 500, |o| {
            if let Some(b) = o.get("browser").and_then(MoRef::from_node) {
                browsers.insert(o.obj.id.clone(), b);
            }
            Ok(())
        })
        .await;
    let mut n = 0usize;
    for ds in &c.inv.datastores {
        let accessible = ds.get("summary").and_then(|s| s.b("accessible")).unwrap_or(false);
        let name = c.inv.name(&ds.obj.id);
        let Some(br) = browsers.get(&ds.obj.id) else { continue };
        if !accessible {
            continue;
        }
        match browse(vim, br, &name, timeout).await {
            Ok(results) => {
                for res in results {
                    let folder = norm_folder(res.s("folderPath").unwrap_or(""));
                    for f in res.all("file") {
                        let file = f.s("path").unwrap_or("").to_string();
                        let full = join(&folder, &file);
                        let fa = anon_path(&folder, c.names);
                        let na = anon_path(&file, c.names);
                        let r = vec![
                            Cell::from(fa.clone()),
                            Cell::from(na.clone()),
                            Cell::txt(f.xtype.as_deref()),
                            Cell::int(f.i("fileSize")),
                            Cell::from(fa.clone()),
                            Cell::from(if fa.ends_with(']') { format!("{fa} {na}") } else { format!("{fa}{na}") }),
                            sdk[0].clone(),
                            sdk[1].clone(),
                        ];
                        rows.push((format!("{}\u{0}{n:09}", sort_key(&name)), r));
                        n += 1;
                        let ty = f.ty();
                        let is_desc = ty == "VmDiskFileInfo" && !file.ends_with("-flat.vmdk") && !file.contains("-delta") && !file.ends_with("-ctk.vmdk");
                        if is_desc && !c.vm_files.contains(&full) {
                            health.add(&anon_path(&full, c.names), "Possibly a Zombie vmdk file! Please check.".into(), "Zombie");
                        }
                        if ty == "VmConfigFileInfo" && file.ends_with(".vmx") && !c.vm_files.contains(&full) {
                            health.add(&anon_path(&full, c.names), "Possibly a zombie vm! Please check.".into(), "Zombie");
                        }
                    }
                }
            }
            Err(e) => {
                vim.log.warn(format!("vFileInfo: cannot browse datastore {name}: {e}"));
                health.add(&name, format!("Search datastore error! {e}"), "Search datastore");
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_forms() {
        assert_eq!(norm_folder("[ds1]/vm1"), "[ds1] vm1/");
        assert_eq!(norm_folder("[ds1] vm1/"), "[ds1] vm1/");
        assert_eq!(norm_folder("[ds1]"), "[ds1]");
        assert_eq!(norm_path("[ds1] vm1/vm1.vmx"), "[ds1] vm1/vm1.vmx");
        assert_eq!(norm_path("[ds1]/vm1/vm1.vmx"), "[ds1] vm1/vm1.vmx");
        assert_eq!(norm_path("[ds1] a.iso"), "[ds1] a.iso");
    }
}
