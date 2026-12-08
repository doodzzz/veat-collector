//! Per-VM tabs: vInfo, vCPU, vMemory, vDisk, vPartition, vNetwork, vCD, vUSB,
//! vSnapshot, vTools, vVMGPU — plus the VM-level vHealth checks.

use crate::anon::Anon;
use crate::cell::Cell;
use crate::health::{Health, Thresholds};
use crate::inv::{mo_list, Inv};
use crate::schema::{Dynamic, Sheet};
use crate::util::{self, hw_version, mib, time};
use crate::vim::ObjectContent;
use crate::writer::Book;
use crate::xml::Node;
use anyhow::Result;
use std::collections::HashMap;

/// VM properties fetched in the detailed pass. Whole objects are requested so
/// the same list works on every vCenter version (no InvalidProperty faults).
pub const VM_PATHS: &[&str] = &[
    "name",
    "config",
    "runtime",
    "guest",
    "summary.config",
    "summary.quickStats",
    "summary.storage",
    "resourcePool",
    "parent",
    "parentVApp",
    "customValue",
    "snapshot",
    "layoutEx",
    "configStatus",
    "guestHeartbeatStatus",
    "configIssue",
];

pub struct VmCtx<'a> {
    pub inv: &'a Inv,
    pub anon: Option<&'a Anon>,
    pub dynamic: &'a Dynamic,
    /// (host id, port group name) -> standard vSwitch name
    pub host_pg_switch: &'a HashMap<(String, String), String>,
    pub thresholds: &'a Thresholds,
    /// Host GPUs (vVMGPU model names, vGPU placement).
    pub gpus: &'a crate::gpu::GpuIndex,
    /// (host id, PCI address) -> VMs holding that GPU through DirectPath I/O (for vHostGPU).
    pub gpu_users: std::cell::RefCell<HashMap<(String, String), Vec<String>>>,
}

struct Common {
    name: String,
    real_name: String,
    power: Cell,
    template: Cell,
    srm: Cell,
    tail: Vec<Cell>,      // vCPU/vMemory/... tail (without VMRef)
    tail_ref: Vec<Cell>,  // tail with VMRef (vCD/vUSB/vTools)
}

fn dev_list(cfg: Option<&Node>) -> Vec<&Node> {
    // Arrays inside data objects are repeated elements: <hardware><device/><device/>...
    cfg.map(|c| c.at_all("hardware.device")).unwrap_or_default()
}

fn label(d: &Node) -> Option<&str> {
    d.s("deviceInfo.label")
}

fn controller_kind(ty: &str) -> &'static str {
    match ty {
        "ParaVirtualSCSIController" => "VMware Paravirtual",
        "VirtualLsiLogicSASController" => "LSI Logic SAS",
        "VirtualLsiLogicController" => "LSI Logic",
        "VirtualBusLogicController" => "BusLogic",
        "VirtualAHCIController" => "AHCI",
        "VirtualSATAController" => "SATA",
        "VirtualIDEController" => "IDE",
        "VirtualNVMEController" => "NVMe",
        "VirtualNVDIMMController" => "NVDIMM",
        "VirtualSCSIController" => "SCSI",
        _ => "",
    }
}

fn nic_adapter(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "VirtualE1000" => "E1000",
        "VirtualE1000e" => "E1000e",
        "VirtualPCNet32" => "PCNet32",
        "VirtualSriovEthernetCard" => "SR-IOV",
        "VirtualVmxnet" => "Vmxnet",
        "VirtualVmxnet2" => "Vmxnet2",
        "VirtualVmxnet3" => "Vmxnet3",
        "VirtualVmxnet3Vrdma" => "Vmxnet3Vrdma",
        _ => return None,
    })
}

fn extra<'a>(cfg: Option<&'a Node>, key: &str) -> Option<&'a str> {
    cfg?.all("extraConfig").find(|o| o.s("key") == Some(key)).and_then(|o| o.s("value"))
}

impl<'a> VmCtx<'a> {
    fn host_name(&self, id: Option<&str>) -> String {
        id.map(|h| self.inv.name(h)).unwrap_or_default()
    }

    /// Network name and switch name for a NIC backing.
    fn nic_network(&self, nic: &Node, host: Option<&str>) -> (String, String) {
        let Some(b) = nic.child("backing") else { return (String::new(), String::new()) };
        match b.ty() {
            "VirtualEthernetCardDistributedVirtualPortBackingInfo" => {
                let pgk = b.s("port.portgroupKey").unwrap_or("");
                let su = b.s("port.switchUuid").unwrap_or("");
                let pg = self
                    .inv
                    .dvpg_by_key
                    .get(pgk)
                    .map(|i| self.inv.name(&self.inv.dvpgs[*i].obj.id))
                    .unwrap_or_else(|| pgk.to_string());
                let sw = self.inv.dvs_by_uuid.get(su).map(|i| self.inv.name(&self.inv.dvs[*i].obj.id)).unwrap_or_default();
                (pg, sw)
            }
            "VirtualEthernetCardOpaqueNetworkBackingInfo" => {
                let id = b.s("opaqueNetworkId").unwrap_or("").to_string();
                (id, String::new())
            }
            _ => {
                let name = b.s("deviceName").map(|s| s.to_string()).unwrap_or_else(|| b.s("network").map(|n| self.inv.name(n)).unwrap_or_default());
                let sw = host
                    .and_then(|h| self.host_pg_switch.get(&(h.to_string(), name.clone())))
                    .cloned()
                    .unwrap_or_default();
                (name, sw)
            }
        }
    }

    fn cluster_settings(&self, vm_id: &str, host: Option<&str>) -> [Cell; 5] {
        let empty = || [Cell::E, Cell::E, Cell::E, Cell::E, Cell::E];
        let Some(cl) = host.and_then(|h| self.inv.host_cluster(h)) else { return empty() };
        let Some(c) = self.inv.cluster(&cl) else { return empty() };
        let Some(cx) = c.get("configurationEx") else { return empty() };
        let das = cx.child("dasConfig");
        let mut restart = das.and_then(|d| d.s("defaultVmSettings.restartPriority")).map(|s| s.to_string());
        let mut iso = das.and_then(|d| d.s("defaultVmSettings.isolationResponse")).map(|s| s.to_string());
        let mut mon = das.and_then(|d| d.s("vmMonitoring")).map(|s| s.to_string());
        for v in cx.all("dasVmConfig") {
            if v.s("key") == Some(vm_id) {
                if let Some(ds) = v.child("dasSettings") {
                    if let Some(r) = ds.s("restartPriority")
                        && r != "clusterRestartPriority" {
                            restart = Some(r.to_string());
                        }
                    if let Some(r) = ds.s("isolationResponse")
                        && r != "clusterIsolationResponse" {
                            iso = Some(r.to_string());
                        }
                    if let Some(m) = ds.s("vmToolsMonitoringSettings.vmMonitoring")
                        && ds.b("vmToolsMonitoringSettings.clusterSettings") != Some(true) {
                            mon = Some(m.to_string());
                        }
                } else if let Some(r) = v.s("restartPriority") {
                    restart = Some(r.to_string());
                }
            }
        }
        let mut kinds = Vec::new();
        let mut names = Vec::new();
        for r in cx.all("rule") {
            let kind = match r.ty() {
                "ClusterAffinityRuleSpec" => "Affinity",
                "ClusterAntiAffinityRuleSpec" => "Anti Affinity",
                _ => continue,
            };
            if r.all("vm").any(|v| v.text == vm_id) {
                kinds.push(kind.to_string());
                names.push(r.s("name").unwrap_or("").to_string());
            }
        }
        [
            Cell::txt(restart.as_deref()),
            Cell::txt(iso.as_deref()),
            Cell::txt(mon.as_deref()),
            Cell::from(kinds.join(", ")),
            Cell::from(names.join(", ")),
        ]
    }
}

pub fn write_vm(c: &VmCtx, o: &ObjectContent, vmref: usize, book: &mut Book, health: &mut Health) -> Result<()> {
    let inv = c.inv;
    let id = o.obj.id.as_str();
    let idx = inv.vm(id);
    let real_name = o.string("name").unwrap_or_default();
    let name = match c.anon {
        Some(a) => a.vm(&real_name),
        None => real_name.clone(),
    };
    let cfg = o.get("config");
    let rt = o.get("runtime");
    let guest = o.get("guest");
    let sc = o.get("summary.config");
    let qs = o.get("summary.quickStats");
    let st = o.get("summary.storage");
    let devices = dev_list(cfg);
    let by_key: HashMap<&str, &Node> = devices.iter().filter_map(|d| d.s("key").map(|k| (k, *d))).collect();

    let powered = rt.and_then(|r| r.s("powerState")).unwrap_or("");
    let is_template = cfg.and_then(|x| x.b("template")).or_else(|| sc.and_then(|x| x.b("template"))).unwrap_or(false);
    let managed_by = cfg.and_then(|x| x.child("managedBy"));
    let srm = managed_by.map(|m| m.s("extensionKey") == Some("com.vmware.vcDr") && m.s("type") == Some("placeholderVm")).unwrap_or(false);
    let host = rt.and_then(|r| r.s("host")).map(|s| s.to_string());
    let host_name = c.host_name(host.as_deref());
    let cluster_name = host.as_deref().and_then(|h| inv.host_cluster(h)).map(|cl| inv.name(&cl)).unwrap_or_default();
    let vapp = o.s("parentVApp").map(|s| s.to_string()).or_else(|| idx.and_then(|i| i.vapp.clone()));
    let folder_id = if vapp.is_some() { None } else { o.s("parent").map(|s| s.to_string()) };
    let folder = folder_id.as_deref().map(|f| inv.folder_path(f)).unwrap_or_default();
    let dc_name = {
        let mut n = inv.datacenter_name(id);
        if n.is_empty()
            && let Some(p) = o.s("resourcePool").or(vapp.as_deref()) {
                n = inv.datacenter_name(p);
            }
        if n.is_empty()
            && let Some(h) = host.as_deref() {
                n = inv.datacenter_name(h);
            }
        n
    };
    let os_cfg = cfg.and_then(|x| x.s("guestFullName")).or_else(|| sc.and_then(|x| x.s("guestFullName"))).unwrap_or("").to_string();
    let os_tools = guest.and_then(|g| g.s("guestFullName")).unwrap_or("").to_string();
    let annotation = cfg.and_then(|x| x.s("annotation")).unwrap_or("").to_string();
    let instance_uuid = cfg.and_then(|x| x.s("instanceUuid")).unwrap_or("").to_string();
    let fields = inv.field_cells(o.get("customValue"), &c.dynamic.vm_fields, &["VirtualMachine"]);
    let tags = inv.tag_cells(id, &c.dynamic.vm_tags);
    let sdk = [Cell::from(inv.server.clone()), Cell::from(inv.vc_uuid.clone())];

    let mut tail = vec![Cell::from(annotation.clone())];
    tail.extend(fields.iter().cloned());
    tail.extend([
        Cell::from(dc_name.clone()),
        Cell::from(cluster_name.clone()),
        Cell::from(host_name.clone()),
        Cell::from(folder.clone()),
        Cell::from(os_cfg.clone()),
        Cell::from(os_tools.clone()),
    ]);
    let mut tail_ref = tail.clone();
    tail_ref.push(Cell::I(vmref as i64));
    for t in [&mut tail, &mut tail_ref] {
        t.push(Cell::s(id));
        t.push(Cell::from(instance_uuid.clone()));
        t.extend(tags.iter().cloned());
        t.extend(sdk.iter().cloned());
    }
    let cm = Common {
        name: name.clone(),
        real_name: real_name.clone(),
        power: Cell::txt(Some(powered)),
        template: Cell::B(is_template),
        srm: Cell::B(srm),
        tail,
        tail_ref,
    };
    let head = |cm: &Common| vec![Cell::from(cm.name.clone()), cm.power.clone(), cm.template.clone(), cm.srm.clone()];
    let path_anon = |p: &str| -> String {
        match c.anon {
            Some(a) => a.in_path(p, &cm.real_name, &cm.name),
            None => p.to_string(),
        }
    };

    // ---- devices -------------------------------------------------------
    let disks: Vec<&Node> = devices.iter().copied().filter(|d| d.ty() == "VirtualDisk").collect();
    let nics: Vec<&Node> = devices.iter().copied().filter(|d| nic_adapter(d.ty()).is_some()).collect();
    let video = devices.iter().find(|d| d.ty() == "VirtualMachineVideoCard");
    let total_disk_mib: i64 = disks
        .iter()
        .map(|d| d.i("capacityInBytes").map(|b| b as f64 / util::MIB).or_else(|| d.i("capacityInKB").map(|k| k as f64 / 1024.0)).unwrap_or(0.0))
        .sum::<f64>()
        .round() as i64;
    let nic_nets: Vec<(String, String)> = nics.iter().map(|n| c.nic_network(n, host.as_deref())).collect();

    // ---- vInfo -------------------------------------------------------------
    {
        let mut r = head(&cm);
        r.push(Cell::txt(o.s("configStatus")));
        let dns = guest.and_then(|g| g.s("hostName")).unwrap_or("");
        r.push(Cell::from(match c.anon {
            Some(a) => a.guest_hostname(dns),
            None => dns.to_string(),
        }));
        r.push(Cell::txt(rt.and_then(|x| x.s("connectionState"))));
        r.push(Cell::txt(guest.and_then(|g| g.s("guestState"))));
        r.push(Cell::txt(o.s("guestHeartbeatStatus")));
        r.push(Cell::bool(rt.and_then(|x| x.b("consolidationNeeded"))));
        r.push(Cell::date(time(rt.and_then(|x| x.s("bootTime")))));
        r.push(Cell::bool(rt.and_then(|x| x.b("suspendedToMemory"))));
        r.push(Cell::date(time(rt.and_then(|x| x.s("suspendTime")))));
        r.push(Cell::int(rt.and_then(|x| x.i("suspendInterval"))));
        r.push(Cell::date(time(cfg.and_then(|x| x.s("createDate")))));
        let cv = cfg.and_then(|x| x.s("changeVersion"));
        r.push(match time(cv) {
            Some(d) => Cell::D(d),
            None => Cell::txt(cv),
        });
        r.push(Cell::int(cfg.and_then(|x| x.i("hardware.numCPU")).or_else(|| sc.and_then(|x| x.i("numCpu")))));
        r.push(Cell::int(qs.and_then(|x| x.i("overallCpuReadiness"))));
        r.push(Cell::int(cfg.and_then(|x| x.i("hardware.memoryMB")).or_else(|| sc.and_then(|x| x.i("memorySizeMB")))));
        r.push(Cell::int(qs.and_then(|x| x.i("activeMemory"))));
        r.push(if cfg.is_some() { Cell::I(nics.len() as i64) } else { Cell::int(sc.and_then(|x| x.i("numEthernetCards"))) });
        r.push(if cfg.is_some() { Cell::I(disks.len() as i64) } else { Cell::int(sc.and_then(|x| x.i("numVirtualDisks"))) });
        r.push(if cfg.is_some() { Cell::I(total_disk_mib) } else { Cell::E });
        r.push(Cell::bool(cfg.and_then(|x| x.b("fixedPassthruHotPlugEnabled"))));
        r.push(Cell::txt(rt.and_then(|x| x.s("minRequiredEVCModeKey"))));
        r.push(Cell::txt(cfg.and_then(|x| x.s("latencySensitivity.level"))));
        r.push(Cell::int(rt.and_then(|x| x.i("opNotificationTimeout"))));
        r.push(Cell::bool(extra(cfg, "disk.EnableUUID").and_then(util::truthy)));
        r.push(Cell::bool(extra(cfg, "ctkEnabled").and_then(util::truthy)));
        let pip = guest.and_then(|g| g.s("ipAddress")).unwrap_or("");
        r.push(Cell::from(match c.anon {
            Some(a) => a.ip(pip),
            None => pip.to_string(),
        }));
        for i in 0..8 {
            r.push(Cell::from(nic_nets.get(i).map(|n| n.0.clone()).unwrap_or_default()));
        }
        r.push(Cell::int(video.and_then(|v| v.i("numDisplays"))));
        r.push(Cell::int(video.and_then(|v| v.i("videoRamSizeInKB"))));
        let pool = o.s("resourcePool").map(|s| s.to_string());
        let rp_path = match (&vapp, &pool) {
            (Some(va), _) => inv.pool_path(va),
            (None, Some(p)) => inv.pool_path(p),
            _ => String::new(),
        };
        r.push(Cell::from(rp_path));
        r.push(Cell::txt(folder_id.as_deref()));
        r.push(Cell::from(folder.clone()));
        r.push(Cell::from(vapp.as_deref().map(|v| inv.name(v)).unwrap_or_default()));
        let das_on = host
            .as_deref()
            .and_then(|h| inv.host_cluster(h))
            .and_then(|cl| inv.cluster(&cl))
            .and_then(|c| c.get("configurationEx"))
            .and_then(|x| x.b("dasConfig.enabled"))
            .unwrap_or(false);
        r.push(if das_on { Cell::bool(rt.and_then(|x| x.b("dasVmProtection.dasProtected"))) } else { Cell::E });
        r.push(Cell::txt(rt.and_then(|x| x.s("faultToleranceState"))));
        r.push(Cell::int(cfg.and_then(|x| x.i("ftInfo.role"))));
        r.push(Cell::txt(qs.and_then(|x| x.s("ftLatencyStatus"))));
        r.push(Cell::int(qs.and_then(|x| x.i("ftLogBandwidth"))));
        r.push(Cell::int(qs.and_then(|x| x.i("ftSecondaryLatency"))));
        r.push(Cell::bool(rt.and_then(|x| x.b("vmFailoverInProgress"))));
        let committed = st.and_then(|x| x.i("committed"));
        let uncommitted = st.and_then(|x| x.i("uncommitted"));
        r.push(Cell::int(mib(committed.map(|c| c + uncommitted.unwrap_or(0)))));
        r.push(Cell::int(mib(committed)));
        r.push(Cell::int(mib(st.and_then(|x| x.i("unshared")))));
        r.extend(c.cluster_settings(id, host.as_deref()));
        r.push(Cell::B(cfg.and_then(|x| x.b("vAppConfig.installBootRequired")).or_else(|| sc.and_then(|x| x.b("installBootRequired"))).unwrap_or(false)));
        r.push(Cell::int(cfg.and_then(|x| x.i("bootOptions.bootDelay"))));
        r.push(Cell::int(cfg.and_then(|x| x.i("bootOptions.bootRetryDelay"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("bootOptions.bootRetryEnabled"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("bootOptions.enterBIOSSetup"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("rebootPowerOff"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("bootOptions.efiSecureBootEnabled"))));
        r.push(Cell::txt(cfg.and_then(|x| x.s("firmware"))));
        r.push(Cell::int(hw_version(cfg.and_then(|x| x.s("version")))));
        r.push(Cell::txt(cfg.and_then(|x| x.s("scheduledHardwareUpgradeInfo.scheduledHardwareUpgradeStatus"))));
        r.push(Cell::txt(cfg.and_then(|x| x.s("scheduledHardwareUpgradeInfo.upgradePolicy"))));
        r.push(Cell::txt(cfg.and_then(|x| x.s("scheduledHardwareUpgradeInfo.versionKey"))));
        let vmx = cfg.and_then(|x| x.s("files.vmPathName")).or_else(|| sc.and_then(|x| x.s("vmPathName"))).unwrap_or("");
        r.push(Cell::from(path_anon(vmx)));
        r.push(Cell::from(path_anon(cfg.and_then(|x| x.s("files.logDirectory")).unwrap_or(""))));
        r.push(Cell::from(path_anon(cfg.and_then(|x| x.s("files.snapshotDirectory")).unwrap_or(""))));
        r.push(Cell::from(path_anon(cfg.and_then(|x| x.s("files.suspendDirectory")).unwrap_or(""))));
        r.push(Cell::from(annotation.clone()));
        r.extend(fields.iter().cloned());
        r.push(Cell::from(dc_name.clone()));
        r.push(Cell::from(cluster_name.clone()));
        r.push(Cell::from(host_name.clone()));
        r.push(Cell::from(os_cfg.clone()));
        r.push(Cell::from(os_tools.clone()));
        let cust = guest.and_then(|g| g.s("customizationInfo.customizationStatus")).map(|s| s.trim_start_matches("TOOLSDEPLOYPKG_").to_string());
        r.push(Cell::from(cust));
        r.push(Cell::txt(guest.and_then(|g| g.s("guestDetailedData"))));
        r.push(Cell::s(id));
        r.push(Cell::txt(cfg.and_then(|x| x.s("uuid"))));
        r.push(Cell::from(instance_uuid.clone()));
        r.push(Cell::from(inv.full_name.clone()));
        r.push(Cell::from(inv.api_version.clone()));
        r.extend(tags.iter().cloned());
        r.extend(sdk.iter().cloned());
        book.row(Sheet::VInfo, &r)?;
    }

    // ---- vCPU --------------------------------------------------------------
    {
        let mut r = head(&cm);
        let ncpu = cfg.and_then(|x| x.i("hardware.numCPU")).or_else(|| sc.and_then(|x| x.i("numCpu")));
        let cps = cfg.and_then(|x| x.i("hardware.numCoresPerSocket")).filter(|v| *v > 0);
        let cps_eff = cps.unwrap_or(1);
        r.push(Cell::int(ncpu));
        r.push(Cell::int(ncpu.map(|n| if cps_eff > 0 { n / cps_eff } else { n })));
        r.push(Cell::int(if cfg.is_some() { Some(cps_eff) } else { None }));
        r.push(Cell::int(rt.and_then(|x| x.i("maxCpuUsage"))));
        r.push(Cell::int(qs.and_then(|x| x.i("overallCpuUsage"))));
        let a = cfg.and_then(|x| x.child("cpuAllocation"));
        r.push(Cell::txt(a.and_then(|x| x.s("shares.level"))));
        r.push(Cell::int(a.and_then(|x| x.i("shares.shares"))));
        r.push(Cell::int(a.and_then(|x| x.i("reservation"))));
        r.push(Cell::int(qs.and_then(|x| x.i("staticCpuEntitlement"))));
        r.push(Cell::int(qs.and_then(|x| x.i("distributedCpuEntitlement"))));
        r.push(Cell::int(a.and_then(|x| x.i("limit"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("cpuHotAddEnabled"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("cpuHotRemoveEnabled"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("hardware.virtualNumaInfo.vnumaOnCpuHotaddExposed"))));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VCpu, &r)?;
    }

    // ---- vMemory -----------------------------------------------------------
    {
        let mut r = head(&cm);
        r.push(Cell::int(cfg.and_then(|x| x.i("hardware.memoryMB")).or_else(|| sc.and_then(|x| x.i("memorySizeMB")))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("memoryReservationLockedToMax"))));
        r.push(Cell::int(mib(rt.and_then(|x| x.i("memoryOverhead")))));
        r.push(Cell::int(rt.and_then(|x| x.i("maxMemoryUsage"))));
        for k in [
            "hostMemoryUsage",
            "consumedOverheadMemory",
            "privateMemory",
            "sharedMemory",
            "swappedMemory",
            "balloonedMemory",
            "guestMemoryUsage",
            "staticMemoryEntitlement",
            "distributedMemoryEntitlement",
        ] {
            r.push(Cell::int(qs.and_then(|x| x.i(k))));
        }
        let a = cfg.and_then(|x| x.child("memoryAllocation"));
        r.push(Cell::txt(a.and_then(|x| x.s("shares.level"))));
        r.push(Cell::int(a.and_then(|x| x.i("shares.shares"))));
        r.push(Cell::int(a.and_then(|x| x.i("reservation"))));
        r.push(Cell::int(a.and_then(|x| x.i("limit"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("memoryHotAddEnabled"))));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VMemory, &r)?;
    }

    // Guest filesystems (for vDisk "Disk Path" and vPartition).
    let gdisks: Vec<&Node> = guest.map(|g| g.all("disk").collect()).unwrap_or_default();
    let guest_paths_for = |key: &str| -> String {
        let mut v = Vec::new();
        for gd in &gdisks {
            if gd.all("mappings").any(|m| m.s("key") == Some(key)) {
                v.push(gd.s("diskPath").unwrap_or("").to_string());
            }
        }
        v.join(", ")
    };

    // ---- vDisk -------------------------------------------------------------
    for (n, d) in disks.iter().enumerate() {
        let b = d.child("backing");
        let key = d.s("key").unwrap_or("");
        let ctrl = d.s("controllerKey").and_then(|k| by_key.get(k).copied());
        let mut r = head(&cm);
        r.push(Cell::txt(label(d)));
        r.push(Cell::int(d.i("key")));
        r.push(Cell::txt(b.and_then(|x| x.s("uuid"))));
        r.push(Cell::from(guest_paths_for(key)));
        let cap = d.i("capacityInBytes").map(|v| (v as f64 / util::MIB).round() as i64).or_else(|| util::kib_to_mib(d.i("capacityInKB")));
        r.push(Cell::int(cap));
        let raw = b.map(|x| x.ty() == "VirtualDiskRawDiskMappingVer1BackingInfo" || x.ty() == "VirtualDiskRawDiskVer2BackingInfo").unwrap_or(false);
        r.push(Cell::B(raw));
        r.push(Cell::txt(b.and_then(|x| x.s("diskMode"))));
        r.push(Cell::txt(b.and_then(|x| x.s("sharing"))));
        r.push(Cell::bool(b.and_then(|x| x.b("thinProvisioned"))));
        r.push(Cell::bool(b.and_then(|x| x.b("eagerlyScrub"))));
        r.push(Cell::bool(b.and_then(|x| x.b("split"))));
        r.push(Cell::bool(b.and_then(|x| x.b("writeThrough"))));
        let io = d.child("storageIOAllocation");
        r.push(Cell::txt(io.and_then(|x| x.s("shares.level"))));
        r.push(Cell::int(io.and_then(|x| x.i("shares.shares"))));
        r.push(Cell::int(io.and_then(|x| x.i("reservation"))));
        r.push(Cell::int(io.and_then(|x| x.i("limit"))));
        r.push(Cell::from(ctrl.map(|x| controller_kind(x.ty()).to_string()).unwrap_or_default()));
        r.push(Cell::txt(ctrl.and_then(label)));
        r.push(Cell::int(ctrl.and_then(|x| x.i("scsiCtlrUnitNumber"))));
        r.push(Cell::int(d.i("unitNumber")));
        r.push(Cell::txt(ctrl.and_then(|x| x.s("sharedBus"))));
        r.push(Cell::from(path_anon(b.and_then(|x| x.s("fileName")).unwrap_or(""))));
        r.push(Cell::txt(b.and_then(|x| x.s("lunUuid"))));
        r.push(Cell::txt(b.and_then(|x| x.s("compatibilityMode"))));
        r.push(Cell::I(n as i64));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VDisk, &r)?;
    }

    // ---- vPartition --------------------------------------------------------
    for (n, gd) in gdisks.iter().enumerate() {
        let cap = gd.i("capacity").unwrap_or(0);
        let free = gd.i("freeSpace").unwrap_or(0);
        let keys: Vec<String> = gd.all("mappings").filter_map(|m| m.string("key")).collect();
        let mut r = head(&cm);
        r.push(if keys.is_empty() {
            Cell::E
        } else if keys.len() == 1 {
            Cell::int(keys[0].parse().ok())
        } else {
            Cell::from(keys.join(", "))
        });
        r.push(Cell::txt(gd.s("diskPath")));
        r.push(Cell::int(mib(Some(cap))));
        r.push(Cell::int(mib(Some((cap - free).max(0)))));
        r.push(Cell::int(mib(Some(free))));
        r.push(Cell::I(util::pct(free as f64, cap as f64).unwrap_or(0)));
        r.push(Cell::I(n as i64));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VPartition, &r)?;
        if powered == "poweredOn" && cap > 0 {
            let p = util::pct(free as f64, cap as f64).unwrap_or(100);
            if p < c.thresholds.disk_free_pct {
                health.add(
                    &cm.name,
                    format!(
                        "On disk {} is {}% disk space available! The threshold value is {}%",
                        gd.s("diskPath").unwrap_or(""),
                        p,
                        c.thresholds.disk_free_pct
                    ),
                    "Disk space",
                );
            }
        }
    }

    // ---- vNetwork ----------------------------------------------------------
    let gnets: Vec<&Node> = guest.map(|g| g.all("net").collect()).unwrap_or_default();
    for (n, nic) in nics.iter().enumerate() {
        let key = nic.s("key").unwrap_or("");
        let (net, sw) = nic_nets[n].clone();
        let gn = gnets.iter().find(|g| g.s("deviceConfigId") == Some(key));
        let mut v4 = Vec::new();
        let mut v6 = Vec::new();
        if let Some(g) = gn {
            let mut addrs: Vec<String> = g.all("ipAddress").map(|a| a.text.clone()).collect();
            if addrs.is_empty() {
                addrs = g.at_all("ipConfig.ipAddress").iter().filter_map(|a| a.string("ipAddress")).collect();
            }
            for a in addrs {
                let a = match c.anon {
                    Some(an) => an.ip(&a),
                    None => a,
                };
                if a.contains(':') {
                    v6.push(a);
                } else {
                    v4.push(a);
                }
            }
        }
        let mut r = head(&cm);
        r.push(Cell::txt(label(nic)));
        r.push(Cell::s(nic_adapter(nic.ty()).unwrap_or("")));
        r.push(Cell::from(net));
        r.push(Cell::from(sw));
        r.push(Cell::bool(nic.b("connectable.connected")));
        r.push(Cell::bool(nic.b("connectable.startConnected")));
        r.push(Cell::txt(nic.s("macAddress")));
        r.push(Cell::txt(nic.s("addressType")));
        r.push(Cell::from(v4.join(", ")));
        r.push(Cell::from(v6.join(", ")));
        r.push(Cell::B(nic.b("uptCompatibilityEnabled").unwrap_or(false)));
        r.push(Cell::I(n as i64));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VNetwork, &r)?;
    }

    // ---- vCD ---------------------------------------------------------------
    for d in devices.iter().filter(|d| d.ty() == "VirtualCdrom") {
        let mut r = head(&cm);
        r.push(Cell::txt(label(d)));
        let connected = d.b("connectable.connected");
        r.push(Cell::bool(connected));
        r.push(Cell::bool(d.b("connectable.startConnected")));
        r.push(Cell::from(path_anon(d.s("deviceInfo.summary").unwrap_or(""))));
        r.extend(cm.tail_ref.iter().cloned());
        book.row(Sheet::VCd, &r)?;
        if connected == Some(true) && !is_template {
            health.add(&cm.name, "VM has a CDROM device connected!".to_string(), "CDROM");
        }
    }
    for d in devices.iter().filter(|d| d.ty() == "VirtualFloppy") {
        if d.b("connectable.connected") == Some(true) && !is_template {
            health.add(&cm.name, "VM has a Floppy device connected!".to_string(), "Floppy");
        }
    }

    // ---- vUSB --------------------------------------------------------------
    for d in devices.iter().filter(|d| d.ty() == "VirtualUSB") {
        let ctrl = d.s("controllerKey").and_then(|k| by_key.get(k).copied());
        let mut r = head(&cm);
        r.push(Cell::txt(label(d)));
        r.push(Cell::txt(d.s("deviceInfo.summary")));
        r.push(Cell::bool(d.b("connected")));
        r.push(Cell::from(d.all("family").map(|f| f.text.clone()).collect::<Vec<_>>().join(", ")));
        r.push(Cell::from(d.all("speed").map(|f| f.text.clone()).collect::<Vec<_>>().join(", ")));
        r.push(Cell::bool(ctrl.and_then(|x| x.b("ehciEnabled"))));
        r.push(Cell::bool(ctrl.and_then(|x| x.b("autoConnectDevices"))));
        r.push(Cell::int(ctrl.and_then(|x| x.i("busNumber"))));
        r.push(Cell::int(d.i("unitNumber")));
        r.extend(cm.tail_ref.iter().cloned());
        book.row(Sheet::VUsb, &r)?;
    }

    // ---- vVMGPU ------------------------------------------------------------
    for g in crate::gpu::vm_gpus(c.gpus, &devices, id, host.as_deref(), powered == "poweredOn") {
        let mut r = head(&cm);
        r.extend(g.cells);
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VVmGpu, &r)?;
        if let Some(k) = g.uses {
            c.gpu_users.borrow_mut().entry(k).or_default().push(cm.name.clone());
        }
    }

    // ---- vSnapshot ---------------------------------------------------------
    let layout = o.get("layoutEx");
    let files: HashMap<&str, (&str, i64)> = layout
        .map(|l| l.all("file").filter_map(|f| Some((f.s("key")?, (f.s("name").unwrap_or(""), f.i("size").unwrap_or(0))))).collect())
        .unwrap_or_default();
    let mut snaps: Vec<&Node> = Vec::new();
    if let Some(s) = o.get("snapshot") {
        fn walk<'n>(n: &'n Node, out: &mut Vec<&'n Node>) {
            for c in n.all("rootSnapshotList").chain(n.all("childSnapshotList")) {
                out.push(c);
                walk(c, out);
            }
        }
        walk(s, &mut snaps);
    }
    for sn in &snaps {
        let smo = sn.s("snapshot").unwrap_or("");
        let sl = layout.and_then(|l| l.all("snapshot").find(|x| x.s("key") == Some(smo)));
        let (vmsn_name, vmsn_size) = sl.and_then(|x| x.s("dataKey")).and_then(|k| files.get(k)).copied().unwrap_or(("", 0));
        let mut total: i64 = 0;
        if let Some(sl) = sl {
            for dk in sl.all("disk") {
                if let Some(last) = dk.all("chain").last() {
                    for fk in last.all("fileKey") {
                        total += files.get(fk.text.as_str()).map(|f| f.1).unwrap_or(0);
                    }
                }
            }
        }
        let created = time(sn.s("createTime"));
        let mut r = vec![Cell::from(cm.name.clone()), cm.power.clone()];
        r.push(Cell::txt(sn.s("name")));
        r.push(Cell::txt(sn.s("description")));
        r.push(Cell::date(created));
        r.push(Cell::from(path_anon(vmsn_name)));
        r.push(if sl.is_some() { Cell::F(vmsn_size as f64 / util::MIB) } else { Cell::E });
        r.push(if sl.is_some() { Cell::F(total as f64 / util::MIB) } else { Cell::E });
        r.push(Cell::bool(sn.b("quiesced")));
        r.push(Cell::txt(sn.s("state")));
        r.extend(cm.tail.iter().cloned());
        book.row(Sheet::VSnapshot, &r)?;
    }
    if !snaps.is_empty() {
        health.add(&cm.name, "VM has an active snapshot!".to_string(), "Snapshot");
    }

    // ---- vTools ------------------------------------------------------------
    {
        let tools_status = guest.and_then(|g| g.s("toolsStatus")).unwrap_or("");
        let mut r = head(&cm);
        r.push(Cell::int(hw_version(cfg.and_then(|x| x.s("version")))));
        r.push(Cell::txt(Some(tools_status)));
        r.push(Cell::txt(guest.and_then(|g| g.s("toolsVersion"))));
        r.push(Cell::txt(extra(cfg, "vmware.tools.requiredversion")));
        let upgradeable = powered == "poweredOn" && tools_status == "toolsOld";
        r.push(Cell::s(if upgradeable { "Yes" } else { "No" }));
        r.push(Cell::txt(cfg.and_then(|x| x.s("tools.toolsUpgradePolicy"))));
        r.push(Cell::bool(cfg.and_then(|x| x.b("tools.syncTimeWithHost"))));
        r.push(Cell::txt(guest.and_then(|g| g.s("appState"))));
        r.push(Cell::txt(guest.and_then(|g| g.s("appHeartbeatStatus"))));
        r.push(Cell::bool(guest.and_then(|g| g.b("guestKernelCrashed"))));
        r.push(Cell::bool(guest.and_then(|g| g.b("guestOperationsReady"))));
        r.push(Cell::bool(guest.and_then(|g| g.b("guestStateChangeSupported"))));
        r.push(Cell::bool(guest.and_then(|g| g.b("interactiveGuestOperationsReady"))));
        r.extend(cm.tail_ref.iter().cloned());
        book.row(Sheet::VTools, &r)?;
        if !is_template && powered == "poweredOn" && tools_status != "toolsOk" {
            health.add(&cm.name, "VMware tools are out of date, not running or not installed!".to_string(), "VM Tools");
        }
    }

    // ---- remaining VM health checks -----------------------------------------
    if rt.and_then(|x| x.b("consolidationNeeded")) == Some(true) {
        health.add(&cm.name, "Virtual machine disks consolidation is needed!".to_string(), "Consolidation");
    }
    let is_vcls = real_name.starts_with("vCLS") || managed_by.and_then(|m| m.s("extensionKey")) == Some("com.vmware.vim.eam");
    if !is_template && !srm && !is_vcls {
        let vmx = cfg.and_then(|x| x.s("files.vmPathName")).unwrap_or("");
        if let Some(folder) = vmx_folder(vmx)
            && !folder.is_empty() && folder != real_name {
                let shown = path_anon(&folder);
                health.add(
                    &cm.name,
                    format!("Inconsistent Foldername! VMname = {}  Foldername = {}", cm.name, shown),
                    "Foldername",
                );
            }
    }
    if let Some(ci) = o.get("configIssue") {
        for ev in ci.children.iter() {
            if let Some(m) = ev.s("fullFormattedMessage") {
                health.add(&cm.name, m.to_string(), "VM config");
            }
        }
    }
    // Performance tips ("VM performance optimization considerations" health checks).
    if powered == "poweredOn" && !is_template {
        let ncpu = cfg.and_then(|x| x.i("hardware.numCPU")).unwrap_or(0);
        let cps = cfg.and_then(|x| x.i("hardware.numCoresPerSocket")).unwrap_or(1);
        let cpu_hot = cfg.and_then(|x| x.b("cpuHotAddEnabled")).unwrap_or(false);
        let mem_hot = cfg.and_then(|x| x.b("memoryHotAddEnabled")).unwrap_or(false);
        let numa_exposed = cfg.and_then(|x| x.b("hardware.virtualNumaInfo.vnumaOnCpuHotaddExposed")).unwrap_or(false);
        if ncpu >= 4 && !numa_exposed && (cpu_hot || mem_hot || cps <= 1) {
            health.add(&cm.name, "In-Memory VM performance improvement possible! Please check documentation".to_string(), "Performance tip");
        }
        let connected_disks = disks.len();
        let pvscsi = devices.iter().filter(|d| d.ty() == "ParaVirtualSCSIController").count();
        if connected_disks > 3 && total_disk_mib > 750 * 1024 && pvscsi < 2 {
            health.add(&cm.name, "Disk I/O performance improvement possible! Please check documentation".to_string(), "Performance tip");
        }
    }
    let _ = mo_list(None);
    Ok(())
}

/// "[ds] folder/vm.vmx" -> "folder"
fn vmx_folder(p: &str) -> Option<String> {
    let rest = match p.find(']') {
        Some(i) => p[i + 1..].trim_start(),
        None => p,
    };
    let i = rest.rfind('/')?;
    let folder = &rest[..i];
    Some(folder.rsplit('/').next().unwrap_or(folder).to_string())
}
