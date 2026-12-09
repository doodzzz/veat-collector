//! `compare`: checks a VEAT-Collector export against a reference export of the same vCenter.

use anyhow::{Context, Result};
use calamine::{open_workbook_auto, Data, Reader};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

type Sheet = (Vec<String>, Vec<Vec<String>>);

fn cell(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{:.4}", f).trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Data::DateTime(d) => d.as_datetime().map(|x| x.format("%Y/%m/%d %H:%M:%S").to_string()).unwrap_or_else(|| d.to_string()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#ERR {e:?}"),
    }
}

fn load(p: &Path) -> Result<BTreeMap<String, Sheet>> {
    let mut wb = open_workbook_auto(p).with_context(|| format!("cannot open {}", p.display()))?;
    let mut out = BTreeMap::new();
    for name in wb.sheet_names().to_vec() {
        let Ok(r) = wb.worksheet_range(&name) else { continue };
        let mut rows = r.rows();
        let headers: Vec<String> = rows.next().map(|h| h.iter().map(cell).collect()).unwrap_or_default();
        let body: Vec<Vec<String>> = rows.map(|row| row.iter().map(cell).collect()).collect();
        out.insert(name, (headers, body));
    }
    Ok(out)
}

fn key_columns(sheet: &str) -> &'static [&'static str] {
    match sheet {
        "vInfo" | "vCPU" | "vMemory" | "vTools" => &["VM ID"],
        "vDisk" => &["VM ID", "Disk Key"],
        "vPartition" => &["VM ID", "Disk"],
        "vNetwork" => &["VM ID", "NIC label"],
        "vCD" | "vUSB" => &["VM ID", "Device Node"],
        "vSnapshot" => &["VM ID", "Name", "Date / time"],
        "vHost" | "vCluster" | "vRP" | "vDatastore" | "dvSwitch" | "dvPort" => &["Object ID"],
        "vHBA" => &["Host", "Device"],
        "vNIC" => &["Host", "Network Device"],
        "vSwitch" => &["Host", "Switch"],
        "vPort" => &["Host", "Port Group"],
        "vSC_VMK" => &["Host", "Device"],
        "vMultiPath" => &["Host", "Disk"],
        "vLicense" => &["Key"],
        "vFileInfo" => &["Internal Sort Column"],
        "vSource" => &["VI SDK UUID"],
        _ => &[],
    }
}

/// Columns the collector adds to a reference sheet on purpose (reported, not counted as differences).
fn addition(sheet: &str, col: &str) -> bool {
    (sheet == "vNIC" && matches!(col, "Model" | "Vendor" | "VID" | "DID" | "SVID" | "SSID"))
        || (sheet == "vHost" && matches!(col, "Memory Tier NVMe MiB" | "Memory Tier NVMe %" | "Persistent Memory MiB"))
}

/// Columns whose values legitimately differ between two collections taken at different times.
fn volatile(col: &str) -> bool {
    matches!(
        col,
        "Heartbeat" | "Overall Cpu Readiness" | "Active Memory" | "Max" | "Overall" | "Entitlement" | "DRS Entitlement"
            | "Overhead" | "Consumed" | "Consumed Overhead" | "Private" | "Shared" | "Swapped" | "Ballooned" | "Active"
            | "CPU usage %" | "Memory usage %" | "VM Used memory" | "VM Memory Swapped" | "VM Memory Ballooned"
            | "In Use MiB" | "Free MiB" | "Free %" | "Consumed MiB" | "Provisioned MiB" | "Unshared MiB" | "Num VMotions"
            | "Internal Sort Column" | "VMRef" | "xlsx creation datetime"
    ) || col.starts_with("QS ")
        || col.starts_with("CPU maxUsage")
        || col.starts_with("CPU overallUsage")
        || col.starts_with("Mem maxUsage")
        || col.starts_with("Mem overallUsage")
}

pub fn run(rv: &Path, ours: &Path, values: bool) -> Result<i32> {
    let a = load(rv)?;
    let b = load(ours)?;
    let mut problems = 0usize;
    println!("Reference export: {}", rv.display());
    println!("Collector export: {}\n", ours.display());
    let a_order: Vec<&String> = a.keys().collect();
    for name in a_order {
        if name == "vMetaData" {
            // describes the program that wrote each file, so it always differs
            println!("[vMetaData] skipped (it names the program that wrote each file)");
            continue;
        }
        let (ha, ra) = &a[name];
        let Some((hb, rb)) = b.get(name) else {
            println!("[{name}] MISSING in the collector export");
            problems += 1;
            continue;
        };
        let missing: Vec<&String> = ha.iter().filter(|h| !hb.contains(h)).collect();
        let added: Vec<&String> = hb.iter().filter(|h| !ha.contains(h) && addition(name, h)).collect();
        let extra: Vec<&String> = hb.iter().filter(|h| !ha.contains(h) && !addition(name, h)).collect();
        let common_a: Vec<&String> = ha.iter().filter(|h| hb.contains(h)).collect();
        let common_b: Vec<&String> = hb.iter().filter(|h| ha.contains(h)).collect();
        let order_ok = common_a == common_b;
        let status = if missing.is_empty() && extra.is_empty() && order_ok { "headers identical" } else { "headers DIFFER" };
        println!("[{name}] {status}; rows: reference {} / collector {}", ra.len(), rb.len());
        if !added.is_empty() {
            println!("    collector additions (not a difference): {}", added.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" | "));
        }
        if !missing.is_empty() {
            problems += 1;
            println!("    columns only in the reference: {}", missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" | "));
        }
        if !extra.is_empty() {
            problems += 1;
            println!("    columns only in the collector: {}", extra.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" | "));
        }
        if !order_ok {
            problems += 1;
            println!("    column order differs");
        }
        if values {
            let keys = key_columns(name);
            let ka: Vec<usize> = keys.iter().filter_map(|k| ha.iter().position(|h| h == k)).collect();
            let kb: Vec<usize> = keys.iter().filter_map(|k| hb.iter().position(|h| h == k)).collect();
            if keys.is_empty() || ka.len() != keys.len() || kb.len() != keys.len() {
                continue;
            }
            let index = |rows: &Vec<Vec<String>>, ks: &Vec<usize>| -> HashMap<String, usize> {
                rows.iter().enumerate().map(|(i, r)| (ks.iter().map(|k| r.get(*k).cloned().unwrap_or_default()).collect::<Vec<_>>().join("|"), i)).collect()
            };
            let ia = index(ra, &ka);
            let ib = index(rb, &kb);
            let only_a = ia.keys().filter(|k| !ib.contains_key(*k)).count();
            let only_b = ib.keys().filter(|k| !ia.contains_key(*k)).count();
            if only_a + only_b > 0 {
                println!("    rows only in the reference: {only_a}, only in the collector: {only_b}");
            }
            let mut diffs: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
            for (k, i) in &ia {
                let Some(j) = ib.get(k) else { continue };
                for col in &common_a {
                    if volatile(col) {
                        continue;
                    }
                    let ca = ha.iter().position(|h| h == *col).unwrap();
                    let cb = hb.iter().position(|h| h == *col).unwrap();
                    let va = ra[*i].get(ca).cloned().unwrap_or_default();
                    let vb = rb[*j].get(cb).cloned().unwrap_or_default();
                    if va != vb {
                        let e = diffs.entry(col.to_string()).or_default();
                        e.0 += 1;
                        if e.1.len() < 3 {
                            e.1.push(format!("{k}: reference='{va}' collector='{vb}'"));
                        }
                    }
                }
            }
            for (col, (n, ex)) in &diffs {
                problems += 1;
                println!("    value differences in '{col}': {n} row(s)");
                for e in ex {
                    println!("        {e}");
                }
            }
        }
    }
    for name in b.keys() {
        if !a.contains_key(name) {
            let pos = crate::schema::ALL.iter().position(|s| s.name() == name);
            let sv = pos.is_some_and(|i| i >= crate::schema::Sheet::VSupervisor.idx() && i <= crate::schema::Sheet::VIpBlock.idx());
            let gpu = pos.is_some_and(|i| i == crate::schema::Sheet::VHostGpu.idx() || i == crate::schema::Sheet::VVmGpu.idx());
            let disk = pos.is_some_and(|i| i == crate::schema::Sheet::VHostDisk.idx());
            if sv {
                println!("[{name}] only in the collector export (Supervisor/VPC sheet, not a difference)");
            } else if gpu {
                println!("[{name}] only in the collector export (GPU sheet, not a difference)");
            } else if disk {
                println!("[{name}] only in the collector export (host storage devices, not a difference)");
            } else {
                println!("[{name}] only in the collector export");
            }
        }
    }
    println!(
        "\n{}",
        if problems == 0 { "RESULT: identical layout".to_string() } else { format!("RESULT: {problems} difference(s) — please send this report so the layout can be aligned") }
    );
    Ok(if problems == 0 { 0 } else { 3 })
}
