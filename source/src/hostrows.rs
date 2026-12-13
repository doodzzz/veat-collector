//! Host tabs: vHost, vHBA, vNIC, vSwitch, vPort, vSC_VMK, vMultiPath (+ host health), and the
//! host side of vHostGPU (finished after the VM pass, see `gpu`).

use crate::anon::Anon;
use crate::cell::Cell;
use crate::disks;
use crate::gpu;
use crate::health::{Health, Thresholds};
use crate::inv::{sort_key, Inv};
use crate::schema::{Dynamic, Sheet};
use crate::util::{self, mib, time};
use crate::vim::{api_at_least, MoRef, ObjectContent, Vim};
use crate::xml::Node;
use anyhow::Result;
use std::collections::HashMap;

pub type Rows = Vec<(String, Vec<Cell>)>;

#[derive(Default)]
pub struct HostOut {
    pub host: Rows,
    pub hba: Rows,
    pub nic: Rows,
    pub vswitch: Rows,
    pub port: Rows,
    pub vmk: Rows,
    pub multipath: Rows,
    pub disks: Rows,
    /// (host id, port group name) -> vSwitch name (for vNetwork "Switch").
    pub pg_switch: HashMap<(String, String), String>,
    pub count: usize,
    /// vHostGPU rows waiting for the VMs that use each GPU through passthrough.
    pub gpus: Vec<gpu::HostGpu>,
    /// Host GPUs for the VM pass (vVMGPU).
    pub gpu_index: gpu::GpuIndex,
    /// The host properties the deeper configuration sheets read (`deep`), trimmed.
    pub raw: Vec<ObjectContent>,
}

/// Properties kept for `deep` (config.network trimmed to DNS and VMkernel adapters).
const DEEP_PROPS: &[&str] = &[
    "name",
    "config.dateTimeInfo",
    "config.service",
    "config.powerSystemInfo",
    "config.lockdownMode",
    "config.virtualNicManagerInfo",
    "config.vsanHostConfig",
    "capability",
    "runtime",
    "summary.config.product",
    "configManager.advancedOption",
    "configManager.certificateManager",
    "configManager.networkSystem",
];

fn trimmed(h: &ObjectContent) -> ObjectContent {
    let mut props: Vec<Node> = h.props.iter().filter(|p| DEEP_PROPS.contains(&p.name.as_str())).cloned().collect();
    if let Some(n) = h.get("config.network") {
        let mut t = Node { name: n.name.clone(), xtype: n.xtype.clone(), mtype: None, text: String::new(), children: Vec::new() };
        t.children = n.children.iter().filter(|c| c.name == "dnsConfig" || c.name == "vnic" || c.name == "pnic").cloned().collect();
        props.push(t);
    }
    ObjectContent { obj: h.obj.clone(), props, missing: Vec::new() }
}

pub fn host_paths(api: &str) -> Vec<&'static str> {
    let mut p = vec![
        "name",
        "summary.hardware",
        "summary.quickStats",
        "summary.config.product",
        "summary.currentEVCModeKey",
        "summary.maxEVCModeKey",
        "hardware",
        "runtime",
        "capability",
        "configStatus",
        "customValue",
        "config.network",
        "config.storageDevice",
        "config.dateTimeInfo",
        "config.service",
        "config.powerSystemInfo",
        "config.hyperThread",
        "config.consoleReservation",
        "config.vsanHostConfig",
        "configManager.advancedOption",
        "configManager.storageSystem",
        "configManager.networkSystem",
        "configIssue",
    ];
    if api_at_least(api, "4.0") {
        p.push("config.pciPassthruInfo");
        p.push("config.virtualNicManagerInfo");
    }
    if api_at_least(api, "5.5") {
        p.push("config.graphicsInfo");
    }
    if api_at_least(api, "6.0") {
        p.push("config.domainList");
        p.push("configManager.certificateManager");
        p.push("config.sharedPassthruGpuTypes");
        p.push("config.lockdownMode");
    }
    if api_at_least(api, "6.5") {
        p.push("config.graphicsConfig");
    }
    if api_at_least(api, "6.7") {
        p.push("complianceCheckState");
    }
    p
}

fn join_text(n: Option<&Node>, child: &str) -> String {
    n.map(|x| x.all(child).map(|c| c.text.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

fn hba_type(t: &str) -> &str {
    match t {
        "HostBlockHba" => "Block SCSI",
        "HostFibreChannelHba" => "Fibre Channel",
        "HostFibreChannelOverEthernetHba" => "FCoE",
        "HostInternetScsiHba" => "iSCSI",
        "HostParallelScsiHba" => "Parallel SCSI",
        "HostSerialAttachedHba" => "SAS",
        "HostPcieHba" => "PCIe",
        "HostRdmaHba" => "RDMA",
        "HostTcpHba" => "TCP",
        other => other,
    }
}

pub fn wwn(v: Option<i64>) -> String {
    match v {
        Some(x) => {
            let b = (x as u64).to_be_bytes();
            b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":")
        }
        None => String::new(),
    }
}

/// Policy columns shared by vSwitch and vPort: Traffic Shaping .. Zero Copy Xmit.
fn policy_cells(p: Option<&Node>) -> Vec<Cell> {
    let sh = p.and_then(|x| x.child("shapingPolicy"));
    let tm = p.and_then(|x| x.child("nicTeaming"));
    let of = p.and_then(|x| x.child("offloadPolicy"));
    vec![
        Cell::bool(sh.and_then(|x| x.b("enabled"))),
        Cell::I(sh.and_then(|x| x.i("averageBandwidth")).map(|v| v / 1000).unwrap_or(0)),
        Cell::I(sh.and_then(|x| x.i("peakBandwidth")).map(|v| v / 1000).unwrap_or(0)),
        Cell::I(sh.and_then(|x| x.i("burstSize")).map(|v| v / 1024).unwrap_or(0)),
        Cell::txt(tm.and_then(|x| x.s("policy"))),
        Cell::bool(tm.and_then(|x| x.b("reversePolicy"))),
        Cell::bool(tm.and_then(|x| x.b("notifySwitches"))),
        Cell::bool(tm.and_then(|x| x.b("rollingOrder"))),
        Cell::bool(of.and_then(|x| x.b("csumOffload"))),
        Cell::bool(of.and_then(|x| x.b("tcpSegmentation"))),
        Cell::bool(of.and_then(|x| x.b("zeroCopyXmit"))),
    ]
}

fn security_cells(p: Option<&Node>) -> Vec<Cell> {
    let s = p.and_then(|x| x.child("security"));
    vec![
        Cell::bool(s.and_then(|x| x.b("allowPromiscuous"))),
        Cell::bool(s.and_then(|x| x.b("macChanges"))),
        Cell::bool(s.and_then(|x| x.b("forgedTransmits"))),
    ]
}

#[derive(Default, Clone)]
struct Density {
    total: i64,
    on: i64,
    vcpu: i64,
    vram: i64,
    used: i64,
    swapped: i64,
    ballooned: i64,
}

#[allow(clippy::too_many_arguments)]
pub async fn collect_hosts(
    vim: &Vim,
    view: &MoRef,
    inv: &Inv,
    anon: Option<&Anon>,
    dynamic: &Dynamic,
    th: &Thresholds,
    health: &mut Health,
) -> Result<HostOut> {
    let mut out = HostOut::default();
    let paths = host_paths(&inv.api_version);
    let mut hosts: Vec<ObjectContent> = Vec::new();
    vim.retrieve_view(view, "HostSystem", &paths, 25, |o| {
        hosts.push(o);
        Ok(())
    })
    .await?;
    out.count = hosts.len();
    out.raw = hosts.iter().map(trimmed).collect();

    // VM density per host (templates excluded; running VMs for the load figures).
    let mut dens: HashMap<&str, Density> = HashMap::new();
    for v in &inv.vms {
        if v.template {
            continue;
        }
        let Some(h) = v.host.as_deref() else { continue };
        let d = dens.entry(h).or_default();
        d.total += 1;
        if v.powered_on {
            d.on += 1;
            d.vcpu += v.num_cpu;
            d.vram += v.mem_mb;
            d.used += v.guest_mem;
            d.swapped += v.swapped;
            d.ballooned += v.ballooned;
        }
    }

    // ATS settings (two VMFS advanced options) in one bulk call.
    let mut ats: HashMap<String, (Option<i64>, Option<i64>)> = HashMap::new();
    let mgrs: Vec<MoRef> = hosts.iter().filter_map(|h| h.get("configManager.advancedOption").and_then(MoRef::from_node)).collect();
    if !mgrs.is_empty() {
        let k1 = "setting[\"VMFS3.UseATSForHBOnVMFS5\"]";
        let k2 = "setting[\"VMFS3.HardwareAcceleratedLocking\"]";
        let r = vim
            .retrieve_objects(&mgrs, "OptionManager", &[k1, k2], 500, |o| {
                let v = |k: &str| o.get(k).and_then(|n| n.i("value"));
                ats.insert(o.obj.id.clone(), (v(k1), v(k2)));
                Ok(())
            })
            .await;
        if let Err(e) = r {
            vim.log.debug(format!("ATS settings not readable: {e}"));
        }
    }

    // Mem.TierNvmePct (memory tiering ratio) on hosts that know it, in its own call so an older
    // host can never cost the ATS columns.
    let mut tier_pct: HashMap<String, i64> = HashMap::new();
    let tmgrs: Vec<MoRef> = hosts
        .iter()
        .filter(|h| disks::knows_tier_pct(h))
        .filter_map(|h| h.get("configManager.advancedOption").and_then(MoRef::from_node))
        .collect();
    if !tmgrs.is_empty() {
        let k = "setting[\"Mem.TierNvmePct\"]";
        let r = vim
            .retrieve_objects(&tmgrs, "OptionManager", &[k], 500, |o| {
                if let Some(v) = o.get(k).and_then(|n| n.i("value")) {
                    tier_pct.insert(o.obj.id.clone(), v);
                }
                Ok(())
            })
            .await;
        if let Err(e) = r {
            vim.log.debug(format!("Mem.TierNvmePct not readable: {e}"));
        }
    }

    // Partitions of the local disks and NVMe devices (vHostDisk "Used by").
    let tp = std::time::Instant::now();
    let parts = disks::partitions(vim, &hosts).await;
    vim.log.debug(format!("vHostDisk: partitions of {} host(s) read ({} ms)", parts.len(), tp.elapsed().as_millis()));

    // VMFS extents per host: device canonical name -> datastore names mounted on that host.
    let mut vmfs: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
    for ds in &inv.datastores {
        let ds_name = inv.name(&ds.obj.id);
        let extents: Vec<&Node> = ds.get("info").map(|x| x.at_all("vmfs.extent")).unwrap_or_default();
        if extents.is_empty() {
            continue;
        }
        for m in ds.get("host").map(|hn| hn.children.iter().collect::<Vec<_>>()).unwrap_or_default() {
            let Some(hid) = m.s("key") else { continue };
            for e in &extents {
                if let Some(disk) = e.s("diskName") {
                    let v = vmfs.entry(hid.to_string()).or_default().entry(disk.to_string()).or_default();
                    if !v.contains(&ds_name) {
                        v.push(ds_name.clone());
                    }
                }
            }
        }
    }
    let no_vmfs: HashMap<String, Vec<String>> = HashMap::new();

    // Host certificate details (HostCertificateManager.certificateInfo).
    let mut certs: HashMap<String, Node> = HashMap::new();
    let cms: Vec<MoRef> = hosts.iter().filter_map(|h| h.get("configManager.certificateManager").and_then(MoRef::from_node)).collect();
    if !cms.is_empty() {
        let r = vim
            .retrieve_objects(&cms, "HostCertificateManager", &["certificateInfo"], 500, |mut o| {
                if let Some(n) = o.take("certificateInfo") {
                    certs.insert(o.obj.id.clone(), n);
                }
                Ok(())
            })
            .await;
        if let Err(e) = r {
            vim.log.debug(format!("host certificate info not readable: {e}"));
        }
    }

    let sdk = [Cell::from(inv.server.clone()), Cell::from(inv.vc_uuid.clone())];
    let ip = |s: &str| -> String {
        match anon {
            Some(a) => a.ip(s),
            None => s.to_string(),
        }
    };

    for h in &hosts {
        let id = h.obj.id.as_str();
        let name = inv.name(id); // anonymized in the entity map already
        let sk = sort_key(&name);
        let dc = inv.datacenter_name(id);
        let cl = inv.host_cluster(id).map(|c| inv.name(&c)).unwrap_or_default();
        let loc = [Cell::from(name.clone()), Cell::from(dc.clone()), Cell::from(cl.clone())];
        let hw = h.get("summary.hardware");
        let hwf = h.get("hardware");
        let rt = h.get("runtime");
        let qs = h.get("summary.quickStats");
        let net = h.get("config.network");
        let sd = h.get("config.storageDevice");
        let dt = h.get("config.dateTimeInfo");
        let cores = hw.and_then(|x| x.i("numCpuCores")).unwrap_or(0);
        let pkgs = hw.and_then(|x| x.i("numCpuPkgs"));
        let mhz = hw.and_then(|x| x.i("cpuMhz"));
        let mem_mib = mib(hwf.and_then(|x| x.i("memorySize")).or_else(|| hw.and_then(|x| x.i("memorySize"))));
        let d = dens.get(id).cloned().unwrap_or_default();
        let services = h.get("config.service");
        let svc_running = |key: &str| -> Option<bool> {
            services.and_then(|s| s.all("service").find(|x| x.s("key") == Some(key))).and_then(|x| x.b("running"))
        };
        let dns = net.and_then(|n| n.child("dnsConfig"));
        let (mut service_tag, mut oem) = (String::new(), Vec::new());
        if let Some(hw) = hw {
            for oi in hw.all("otherIdentifyingInfo") {
                let v = oi.s("identifierValue").unwrap_or("").trim().to_string();
                match oi.s("identifierType.key") {
                    Some("ServiceTag") if !v.is_empty() => service_tag = v,
                    Some("OemSpecificString") if !v.is_empty() => oem.push(v),
                    _ => {}
                }
            }
        }
        let ats_v = h.get("configManager.advancedOption").and_then(|m| ats.get(&m.text)).cloned().unwrap_or((None, None));
        let cert = h.get("configManager.certificateManager").and_then(|m| certs.get(&m.text));
        let ntp_servers = join_text(dt.and_then(|x| x.child("ntpConfig")), "server");

        // ---- vHost ----
        let mut r = loc.to_vec();
        r.push(Cell::txt(h.s("configStatus")));
        r.push(Cell::txt(h.get("complianceCheckState").and_then(|x| x.s("state"))));
        r.push(Cell::bool(rt.and_then(|x| x.b("inMaintenanceMode"))));
        r.push(Cell::bool(rt.and_then(|x| x.b("inQuarantineMode"))));
        r.push(Cell::txt(h.get("config.vsanHostConfig").and_then(|x| x.s("faultDomainInfo.name"))));
        r.push(Cell::from(hw.and_then(|x| x.s("cpuModel")).unwrap_or("").trim().to_string()));
        r.push(Cell::int(mhz));
        r.push(Cell::bool(h.get("config.hyperThread").and_then(|x| x.b("available"))));
        r.push(Cell::bool(h.get("config.hyperThread").and_then(|x| x.b("active"))));
        r.push(Cell::int(pkgs));
        r.push(Cell::int(pkgs.filter(|p| *p > 0).map(|p| cores / p)));
        r.push(Cell::I(cores));
        let cpu_cap = mhz.unwrap_or(0) as f64 * cores as f64;
        r.push(Cell::int(util::pct(qs.and_then(|x| x.i("overallCpuUsage")).unwrap_or(0) as f64, cpu_cap)));
        r.push(Cell::int(mem_mib));
        r.push(Cell::txt(hwf.and_then(|x| x.s("memoryTieringType"))));
        let pct = h.get("configManager.advancedOption").and_then(|m| tier_pct.get(&m.text)).copied();
        r.extend(disks::tier_cells(hwf, pct));
        r.push(Cell::int(util::pct(qs.and_then(|x| x.i("overallMemoryUsage")).unwrap_or(0) as f64, mem_mib.unwrap_or(0) as f64)));
        r.push(Cell::I(mib(h.get("config.consoleReservation").and_then(|x| x.i("serviceConsoleReserved"))).unwrap_or(0)));
        let pnics: Vec<&Node> = net.map(|n| n.all("pnic").collect()).unwrap_or_default();
        let hbas: Vec<&Node> = sd.map(|n| n.all("hostBusAdapter").collect()).unwrap_or_default();
        if net.is_some() {
            r.push(Cell::I(pnics.len() as i64));
            r.push(Cell::I(hbas.len() as i64));
        } else {
            r.push(Cell::int(hw.and_then(|x| x.i("numNics"))));
            r.push(Cell::int(hw.and_then(|x| x.i("numHBAs"))));
        }
        r.push(Cell::I(d.total));
        r.push(Cell::I(d.on));
        let per_core = |n: i64| if cores > 0 { Cell::F(((n as f64 / cores as f64) * 100.0).round() / 100.0) } else { Cell::E };
        r.push(per_core(d.on));
        r.push(Cell::I(d.vcpu));
        r.push(per_core(d.vcpu));
        r.push(Cell::I(d.vram));
        r.push(Cell::I(d.used));
        r.push(Cell::I(d.swapped));
        r.push(Cell::I(d.ballooned));
        r.push(Cell::bool(h.get("capability").and_then(|x| x.b("vmotionSupported"))));
        r.push(Cell::bool(h.get("capability").and_then(|x| x.b("storageVMotionSupported"))));
        r.push(Cell::txt(h.s("summary.currentEVCModeKey")));
        r.push(Cell::txt(h.s("summary.maxEVCModeKey")));
        r.push(Cell::from(inv.host_licenses.get(id).map(|v| v.join(", ")).unwrap_or_default()));
        r.push(Cell::int(ats_v.0));
        r.push(Cell::int(ats_v.1));
        let pm = hwf.and_then(|x| x.child("cpuPowerManagementInfo"));
        r.push(Cell::from(pm.and_then(|x| x.s("currentPolicy")).unwrap_or("").trim().to_string()));
        r.push(Cell::from(pm.and_then(|x| x.s("hardwareSupport")).unwrap_or("").trim().to_string()));
        r.push(Cell::txt(h.get("config.powerSystemInfo").and_then(|x| x.s("currentPolicy.shortName"))));
        r.push(Cell::txt(h.get("summary.config.product").and_then(|x| x.s("fullName"))));
        r.push(Cell::date(time(rt.and_then(|x| x.s("bootTime")))));
        r.push(Cell::from(join_text(dns, "address")));
        r.push(Cell::bool(dns.and_then(|x| x.b("dhcp"))));
        r.push(Cell::txt(dns.and_then(|x| x.s("domainName"))));
        // domainList is an array property: its value node holds <string> children.
        r.push(Cell::from(join_text(h.get("config.domainList"), "string")));
        r.push(Cell::from(join_text(dns, "searchDomain")));
        r.push(Cell::from(ntp_servers.clone()));
        r.push(Cell::bool(svc_running("ntpd")));
        r.push(Cell::txt(dt.and_then(|x| x.s("timeZone.key"))));
        r.push(Cell::txt(dt.and_then(|x| x.s("timeZone.name"))));
        r.push(Cell::int(dt.and_then(|x| x.i("timeZone.gmtOffset"))));
        r.push(Cell::txt(hw.and_then(|x| x.s("vendor"))));
        r.push(Cell::txt(hw.and_then(|x| x.s("model"))));
        r.push(Cell::from(hwf.and_then(|x| x.s("systemInfo.serialNumber")).unwrap_or("").trim().to_string()));
        r.push(Cell::from(service_tag));
        r.push(Cell::from(oem.join(", ")));
        r.push(Cell::from(hwf.and_then(|x| x.s("biosInfo.vendor")).unwrap_or("").trim().to_string()));
        r.push(Cell::from(hwf.and_then(|x| x.s("biosInfo.biosVersion")).unwrap_or("").trim().to_string()));
        r.push(Cell::date(time(hwf.and_then(|x| x.s("biosInfo.releaseDate")))));
        r.push(Cell::txt(cert.and_then(|c| c.s("issuer"))));
        r.push(Cell::date(time(cert.and_then(|c| c.s("notBefore")))));
        let expiry = time(cert.and_then(|c| c.s("notAfter")));
        r.push(Cell::date(expiry));
        r.push(Cell::txt(cert.and_then(|c| c.s("status"))));
        r.push(Cell::txt(cert.and_then(|c| c.s("subject"))));
        r.push(Cell::s(id));
        r.extend(inv.field_cells(h.get("customValue"), &dynamic.host_fields, &["HostSystem"]));
        r.extend(inv.tag_cells(id, &dynamic.host_tags));
        r.push(Cell::txt(hw.and_then(|x| x.s("uuid"))));
        r.extend(sdk.iter().cloned());
        out.host.push((sk.clone(), r));

        // ---- host health ----
        if dt.is_some() && ntp_servers.is_empty() {
            health.add(&name, "NTP Server value is null!".to_string(), "Host config");
        } else if svc_running("ntpd") == Some(false) {
            health.add(&name, "NTPD service is not running!".to_string(), "NTP");
        }
        if svc_running("TSM") == Some(true) {
            health.add(&name, "ESXi Shell is enabled on this host!".to_string(), "ESXi shell");
        }
        if svc_running("TSM-SSH") == Some(true) {
            health.add(&name, "SSH is enabled on this host!".to_string(), "SSH");
        }
        if cores > 0 {
            let per = d.vcpu as f64 / cores as f64;
            if per > th.vcpu_per_core {
                health.add(
                    &name,
                    format!(
                        "There are {:.2} virtual CPUs active per core on this host. The threshold value is {}",
                        per, th.vcpu_per_core
                    ),
                    "vCPU",
                );
            }
        }
        if let Some(exp) = expiry {
            let days = (exp - util::now_local()).num_days();
            if days <= th.cert_days {
                health.add(&name, format!("Certificate within {} days of expiring or has expired.", th.cert_days), "Certificate");
            }
        }
        if let Some(ci) = h.get("configIssue") {
            for ev in ci.children.iter() {
                if let Some(m) = ev.s("fullFormattedMessage") {
                    health.add(&name, m.to_string(), "Host config");
                }
            }
        }

        // ---- vHBA ----
        for (i, a) in hbas.iter().enumerate() {
            let mut r = loc.to_vec();
            r.push(Cell::txt(a.s("device")));
            r.push(Cell::s(hba_type(a.ty())));
            r.push(Cell::txt(a.s("status")));
            r.push(Cell::int(a.i("bus")));
            r.push(Cell::txt(a.s("pci")));
            r.push(Cell::txt(a.s("driver")));
            r.push(Cell::txt(a.s("model")));
            let w = match a.ty() {
                "HostFibreChannelHba" | "HostFibreChannelOverEthernetHba" => wwn(a.i("portWorldWideName")),
                "HostInternetScsiHba" => a.s("iScsiName").unwrap_or("").to_string(),
                _ => String::new(),
            };
            r.push(Cell::from(w));
            r.extend(sdk.iter().cloned());
            out.hba.push((format!("{sk}\u{0}{i:06}"), r));
        }

        // ---- vNIC ----
        let pci = gpu::pci_map(hwf);
        let mut pnic_switch: HashMap<String, (String, String)> = HashMap::new(); // pnic key -> (switch, uplink port)
        if let Some(n) = net {
            for vs in n.all("vswitch") {
                let swn = vs.s("name").unwrap_or("").to_string();
                for p in vs.all("pnic") {
                    pnic_switch.insert(p.text.clone(), (swn.clone(), String::new()));
                }
            }
            for ps in n.all("proxySwitch") {
                let swn = ps.s("dvsName").unwrap_or("").to_string();
                let uplinks: HashMap<&str, &str> = ps.all("uplinkPort").filter_map(|u| Some((u.s("key")?, u.s("value")?))).collect();
                for p in ps.at_all("spec.backing.pnicSpec") {
                    let dev = p.s("pnicDevice").unwrap_or("");
                    let port = p.s("uplinkPortKey").and_then(|k| uplinks.get(k)).copied().unwrap_or("");
                    if let Some(pn) = pnics.iter().find(|x| x.s("device") == Some(dev)) {
                        pnic_switch.insert(pn.s("key").unwrap_or("").to_string(), (swn.clone(), port.to_string()));
                    }
                }
            }
        }
        for (i, p) in pnics.iter().enumerate() {
            let key = p.s("key").unwrap_or("");
            let (sw, up) = pnic_switch.get(key).cloned().unwrap_or_default();
            let mut r = loc.to_vec();
            r.push(Cell::txt(p.s("device")));
            r.push(Cell::txt(p.s("driver")));
            r.push(Cell::int(p.i("linkSpeed.speedMb")));
            r.push(Cell::bool(p.b("linkSpeed.duplex")));
            r.push(Cell::txt(p.s("mac")));
            r.push(Cell::from(sw));
            r.push(Cell::from(up));
            r.push(Cell::txt(p.s("pci")));
            r.push(Cell::bool(p.b("wakeOnLanSupported")));
            r.extend(gpu::pci_cells(p.s("pci").and_then(|x| pci.get(&gpu::norm_pci(x)).copied())));
            r.extend(sdk.iter().cloned());
            out.nic.push((format!("{sk}\u{0}{i:06}"), r));
        }

        // ---- vHostDisk ----
        out.disks.extend(disks::rows(h, &loc, &sk, &sdk, vmfs.get(id).unwrap_or(&no_vmfs), parts.get(id)));

        // ---- vHostGPU (the VMs using each GPU are added after the VM pass) ----
        let gpus = gpu::host_gpus(h, inv, &loc, &sk, &sdk, &mut out.gpu_index);
        out.gpus.extend(gpus);

        // ---- vSwitch / vPort ----
        if let Some(n) = net {
            for (i, vs) in n.all("vswitch").enumerate() {
                let pol = vs.at("spec.policy");
                let mut r = loc.to_vec();
                r.push(Cell::txt(vs.s("name")));
                r.push(Cell::int(vs.i("numPorts")));
                r.push(Cell::int(vs.i("numPortsAvailable")));
                r.extend(security_cells(pol));
                r.extend(policy_cells(pol));
                r.push(Cell::int(vs.i("mtu")));
                r.extend(sdk.iter().cloned());
                out.vswitch.push((format!("{sk}\u{0}{i:06}"), r));
            }
            for (i, pg) in n.all("portgroup").enumerate() {
                let pgname = pg.s("spec.name").unwrap_or("").to_string();
                let vsw = pg.s("spec.vswitchName").unwrap_or("").to_string();
                out.pg_switch.insert((id.to_string(), pgname.clone()), vsw.clone());
                let pol = pg.child("computedPolicy").or_else(|| pg.at("spec.policy"));
                let mut r = loc.to_vec();
                r.push(Cell::from(pgname));
                r.push(Cell::from(vsw));
                r.push(Cell::int(pg.i("spec.vlanId")));
                r.extend(security_cells(pol));
                r.extend(policy_cells(pol));
                r.extend(sdk.iter().cloned());
                out.port.push((format!("{sk}\u{0}{i:06}"), r));
            }

            // ---- vSC_VMK ----
            let route = n.child("ipRouteConfig");
            let gw = route.and_then(|x| x.s("defaultGateway")).unwrap_or("");
            let gw6 = route.and_then(|x| x.s("ipV6DefaultGateway")).unwrap_or("");
            for (i, v) in n.all("consoleVnic").chain(n.all("vnic")).enumerate() {
                let spec = v.child("spec");
                let pgname = match v.s("portgroup").filter(|s| !s.is_empty()) {
                    Some(p) => p.to_string(),
                    None => spec
                        .and_then(|s| s.s("distributedVirtualPort.portgroupKey"))
                        .and_then(|k| inv.dvpg_by_key.get(k))
                        .map(|i| inv.name(&inv.dvpgs[*i].obj.id))
                        .unwrap_or_default(),
                };
                let ipn = spec.and_then(|s| s.child("ip"));
                let v6: Vec<String> = ipn
                    .map(|x| x.at_all("ipV6Config.ipV6Address").iter().filter_map(|a| a.string("ipAddress")).map(|a| ip(&a)).collect())
                    .unwrap_or_default();
                let mut r = loc.to_vec();
                r.push(Cell::from(pgname));
                r.push(Cell::txt(v.s("device")));
                r.push(Cell::txt(spec.and_then(|s| s.s("mac"))));
                r.push(Cell::bool(ipn.and_then(|x| x.b("dhcp"))));
                r.push(Cell::from(ip(ipn.and_then(|x| x.s("ipAddress")).unwrap_or(""))));
                r.push(Cell::from(v6.join(", ")));
                r.push(Cell::txt(ipn.and_then(|x| x.s("subnetMask"))));
                r.push(Cell::from(ip(gw)));
                r.push(Cell::from(ip(gw6)));
                r.push(Cell::int(spec.and_then(|s| s.i("mtu"))));
                r.extend(sdk.iter().cloned());
                out.vmk.push((format!("{sk}\u{0}{i:06}"), r));
            }
        }

        // ---- vMultiPath ----
        if let Some(sd) = sd {
            let luns: HashMap<&str, &Node> = sd.all("scsiLun").filter_map(|l| Some((l.s("canonicalName")?, l))).collect();
            let mp: HashMap<&str, &Node> = sd.at_all("multipathInfo.lun").into_iter().filter_map(|l| Some((l.s("lun")?, l))).collect();
            let mut i = 0usize;
            for ds in &inv.datastores {
                let mounted = ds.get("host").map(|hn| hn.children.iter().any(|m| m.s("key") == Some(id))).unwrap_or(false);
                if !mounted {
                    continue;
                }
                let ds_name = inv.name(&ds.obj.id);
                let extents: Vec<&Node> = ds.get("info").map(|x| x.at_all("vmfs.extent")).unwrap_or_default();
                for e in extents {
                    let disk = e.s("diskName").unwrap_or("");
                    let Some(lun) = luns.get(disk) else { continue };
                    let m = lun.s("key").and_then(|k| mp.get(k));
                    let mut r = vec![Cell::from(name.clone()), Cell::from(cl.clone()), Cell::from(dc.clone())];
                    r.push(Cell::from(ds_name.clone()));
                    r.push(Cell::s(disk));
                    r.push(Cell::txt(lun.s("displayName")));
                    r.push(Cell::txt(m.and_then(|x| x.s("policy.policy"))));
                    r.push(Cell::from(join_text(Some(lun), "operationalState")));
                    let paths: Vec<&Node> = m.map(|x| x.all("path").collect()).unwrap_or_default();
                    for k in 0..8 {
                        match paths.get(k) {
                            Some(p) => {
                                r.push(Cell::txt(p.s("name")));
                                r.push(Cell::txt(p.s("pathState").or(p.s("state"))));
                            }
                            None => {
                                r.push(Cell::E);
                                r.push(Cell::E);
                            }
                        }
                    }
                    r.push(Cell::txt(lun.s("vStorageSupport")));
                    r.push(Cell::int(lun.i("queueDepth")));
                    r.push(Cell::txt(lun.s("vendor")));
                    r.push(Cell::txt(lun.s("model")));
                    r.push(Cell::txt(lun.s("revision")));
                    r.push(Cell::int(lun.i("scsiLevel")));
                    r.push(Cell::txt(lun.s("serialNumber")));
                    r.push(Cell::txt(lun.s("uuid")));
                    r.push(Cell::from(ds.obj.id.clone()));
                    r.extend(sdk.iter().cloned());
                    let state = join_text(Some(lun), "operationalState");
                    if !state.is_empty() && !state.split(", ").all(|s| s == "ok") {
                        health.add(&name, format!("Multipath operational state of {disk} on datastore {ds_name} is {state}!"), "Multipath");
                    }
                    out.multipath.push((format!("{sk}\u{0}{}\u{0}{i:06}", sort_key(&ds_name)), r));
                    i += 1;
                }
            }
        }
    }
    let _ = Sheet::VHost;
    Ok(out)
}
