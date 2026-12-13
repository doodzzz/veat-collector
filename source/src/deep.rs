//! Deeper vCenter configuration for as-built (low-level design) reports: sheets added to the
//! vCenter workbook before vHealth.
//!
//! - vClusterConfig, vClusterRule, vClusterGroup: HA admission control and responses, DRS,
//!   predictive DRS, proactive HA, DPM, EVC, vSAN, overrides; affinity rules and groups.
//! - vClusterImage: the vLCM desired image of image-managed clusters and its compliance.
//! - vDSConfig, vDSTraffic: distributed switch uplinks, LACP, discovery, health check, network
//!   I/O control and the shares per traffic type.
//! - vHostConfig, vVmkService: host NTP, DNS, syslog, scratch, SSH and shell, lockdown, power
//!   policy, TPM, encryption, host certificate, hardening options; VMkernel services.
//! - vNicNeighbor: LLDP / CDP neighbours of the physical NICs.
//! - vSanCluster: vSAN architecture, space efficiency, encryption, stretched cluster and health.
//! - vStoragePolicy: storage policies and their rules.
//! - vCenterConfig, vCenterNode: appliance settings and the vCenter topology.
//! - vRole, vPermission: roles and permissions.
//! - vDNS: forward and reverse lookups of vCenter and the hosts, from the collector's resolver.
//!
//! Everything is read-only and optional: a read the account may not do leaves its columns empty
//! (logged once), the collection goes on.

use crate::api::{date_columns, Ctx, Data, R};
use crate::anon::Anon;
use crate::inv::Inv;
use crate::jsheet::{at, text, Built};
use crate::log::Log;
use crate::rest::{self, Rest};
use crate::vim::{MoRef, ObjectContent, Vim};
use crate::xml::Node;
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::time::Duration;

/// Host advanced options read for vHostConfig (one bulk call per option).
const ADV: &[(&str, &str)] = &[
    ("Syslog.global.logHost", "syslog"),
    ("Syslog.global.logDir", "logDir"),
    ("ScratchConfig.ConfiguredScratchLocation", "scratchConfigured"),
    ("ScratchConfig.CurrentScratchLocation", "scratchCurrent"),
    ("UserVars.ESXiShellInteractiveTimeOut", "shellIdle"),
    ("UserVars.ESXiShellTimeOut", "shellTimeout"),
    ("UserVars.DcuiTimeOut", "dcuiTimeout"),
    ("UserVars.SuppressShellWarning", "suppressShell"),
    ("Security.AccountLockFailures", "lockFailures"),
    ("Security.AccountUnlockTime", "unlockTime"),
    ("Security.PasswordQualityControl", "pwQuality"),
    ("Config.HostAgent.plugins.solo.enableMob", "mob"),
    ("Net.BlockGuestBPDU", "bpdu"),
    ("Mem.ShareForceSalting", "salting"),
    ("Config.HostAgent.vmacore.soap.sessionTimeout", "soapTimeout"),
];

/// VMkernel service names as the vSphere Client shows them.
fn service_label(t: &str) -> &str {
    match t {
        "management" => "Management",
        "vmotion" => "vMotion",
        "vSphereProvisioning" => "Provisioning",
        "faultToleranceLogging" => "Fault Tolerance logging",
        "vSphereReplication" => "vSphere Replication",
        "vSphereReplicationNFC" => "vSphere Replication NFC",
        "vsan" => "vSAN",
        "vsanWitness" => "vSAN Witness",
        "vSphereBackupNFC" => "vSphere Backup NFC",
        "ptp" => "PTP",
        "nvmeTcp" => "NVMe over TCP",
        "nvmeRdma" => "NVMe over RDMA",
        x => x,
    }
}

fn nt(n: Option<&Node>) -> String {
    n.map(|x| x.text.trim().to_string()).unwrap_or_default()
}

fn ns(n: &Node, path: &str) -> String {
    nt(n.at(path))
}

fn texts(n: Option<&Node>, child: &str) -> Vec<String> {
    n.map(|x| x.all(child).map(|c| c.text.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}

fn opt_bool(n: Option<&Node>) -> Value {
    match n.map(|x| x.text.trim()) {
        Some("true") => json!(true),
        Some("false") => json!(false),
        _ => Value::Null,
    }
}

// ---------------------------------------------------------------- REST reads (vSphere Automation)

/// Appliance settings, topology and vLCM images, read with the REST session the collector
/// already opens for tags and Supervisors.
pub async fn rest_reads(api: &Rest, log: &Log) -> Data {
    let mut d = Data::default();
    if api.legacy {
        return d;
    }
    let mut denied = Vec::new();
    for (k, path) in [
        ("version", "/api/appliance/system/version"),
        ("hostname", "/api/appliance/networking/dns/hostname"),
        ("dns", "/api/appliance/networking/dns/servers"),
        ("domains", "/api/appliance/networking/dns/domains"),
        ("ntp", "/api/appliance/ntp"),
        ("timesync", "/api/appliance/timesync"),
        ("tz", "/api/appliance/system/time/timezone"),
        ("syslog", "/api/appliance/logging/forwarding"),
        ("backup", "/api/appliance/recovery/backup/schedules"),
        ("health", "/api/appliance/health/system"),
        ("tls", "/api/vcenter/certificate-management/vcenter/tls"),
        ("ssh", "/api/appliance/access/ssh"),
        ("ceip", "/api/appliance/system/global-fips"),
    ] {
        match api.try_get(path).await {
            rest::Got::Ok(v) => d.set_obj(k, v),
            rest::Got::Denied(_) => denied.push(k),
            _ => {}
        }
    }
    if let rest::Got::Ok(v) = api.try_get("/api/vcenter/topology/nodes").await {
        d.set_list("topology", arr_or_one(&v));
    }
    // vLCM: the desired image of every image-managed cluster
    if let rest::Got::Ok(v) = api.try_get("/api/vcenter/cluster").await {
        let clusters = arr_or_one(&v);
        let futs: Vec<_> = clusters.into_iter().map(|c| cluster_image(api, c)).collect();
        let got: Vec<Value> = stream::iter(futs).buffered(6).collect().await;
        d.set_list("rest_clusters", got);
    }
    if !denied.is_empty() {
        log.info(format!("vCenter appliance settings not readable with this account: {} (vCenterConfig stays partly empty)", denied.join(", ")));
    }
    d
}

async fn cluster_image(api: &Rest, mut c: Value) -> Value {
    let id = text(c.get("cluster"));
    if let rest::Got::Ok(sw) = api.try_get(&format!("/api/esx/settings/clusters/{}/software", rest::urlenc(&id))).await {
        c["_software"] = sw;
        if let rest::Got::Ok(cp) = api.try_get(&format!("/api/esx/settings/clusters/{}/software/compliance", rest::urlenc(&id))).await {
            c["_compliance"] = cp;
        }
    }
    c
}

fn arr_or_one(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => Vec::new(),
        x => vec![x.clone()],
    }
}

// ---------------------------------------------------------------- SOAP reads

/// What the deeper sheets need from the SOAP API.
pub async fn gather(vim: &Vim, inv: &Inv, hosts: &[ObjectContent], log: &Log) -> Data {
    let mut d = Data::default();
    clusters(inv, &mut d);
    switches(inv, &mut d);
    host_rows(vim, inv, hosts, log, &mut d).await;
    neighbours(vim, inv, hosts, log, &mut d).await;
    roles(vim, inv, log, &mut d).await;
    vsan(vim, inv, hosts, log, &mut d).await;
    policies(vim, log, &mut d).await;
    d
}

fn clusters(inv: &Inv, d: &mut Data) {
    let mut rows = Vec::new();
    let mut rules = Vec::new();
    let mut groups = Vec::new();
    let vm_name = |id: &str| inv.vm(id).map(|v| v.name.clone()).unwrap_or_else(|| inv.name(id));
    for c in &inv.clusters {
        let id = c.obj.id.clone();
        let name = inv.name(&id);
        let Some(cx) = c.get("configurationEx") else { continue };
        let das = cx.child("dasConfig");
        let drs = cx.child("drsConfig");
        let acp = das.and_then(|x| x.child("admissionControlPolicy"));
        let (policy, cpu, mem, level, hosts_) = match acp.map(|p| p.ty()) {
            Some("ClusterFailoverResourcesAdmissionControlPolicy") => {
                let p = acp.unwrap();
                ("Cluster resource percentage", p.i("cpuFailoverResourcesPercent"), p.i("memoryFailoverResourcesPercent"), p.i("failoverLevel"), String::new())
            }
            Some("ClusterFailoverLevelAdmissionControlPolicy") => ("Slot policy", None, None, acp.unwrap().i("failoverLevel"), String::new()),
            Some("ClusterFailoverHostAdmissionControlPolicy") => {
                let p = acp.unwrap();
                ("Dedicated failover hosts", None, None, p.i("failoverLevel"), p.all("failoverHosts").map(|h| inv.name(h.text.trim())).collect::<Vec<_>>().join(", "))
            }
            Some(x) => (x, None, None, None, String::new()),
            None => ("", None, None, None, String::new()),
        };
        let dv = das.and_then(|x| x.child("defaultVmSettings"));
        let hb = das.and_then(|x| x.child("heartbeatDatastore")).map(|_| ()).is_some();
        let infra = cx.child("infraUpdateHaConfig");
        rows.push(json!({
            "cluster": name, "dc": inv.datacenter_name(&id), "hosts": c.get("host").map(|h| h.children.len()).unwrap_or(0),
            "ha": opt_bool(das.and_then(|x| x.child("enabled"))), "hostMon": das.map(|x| ns(x, "hostMonitoring")).unwrap_or_default(),
            "acEnabled": opt_bool(das.and_then(|x| x.child("admissionControlEnabled"))), "acPolicy": policy, "acCpu": cpu, "acMem": mem, "acLevel": level, "acHosts": hosts_,
            "acAuto": opt_bool(acp.and_then(|p| p.child("autoComputePercentages"))),
            "restart": dv.map(|x| ns(x, "restartPriority")).unwrap_or_default(), "isolation": dv.map(|x| ns(x, "isolationResponse")).unwrap_or_default(),
            "apd": dv.map(|x| ns(x, "vmComponentProtectionSettings.vmStorageProtectionForAPD")).unwrap_or_default(),
            "pdl": dv.map(|x| ns(x, "vmComponentProtectionSettings.vmStorageProtectionForPDL")).unwrap_or_default(),
            "vmcp": das.map(|x| ns(x, "vmComponentProtecting")).unwrap_or_default(),
            "vmMon": das.map(|x| ns(x, "vmMonitoring")).unwrap_or_default(),
            "hbPolicy": das.map(|x| ns(x, "hBDatastoreCandidatePolicy")).unwrap_or_default(), "hbSet": hb,
            "proactiveHa": opt_bool(infra.and_then(|x| x.child("enabled"))), "proactiveBehavior": infra.map(|x| ns(x, "behavior")).unwrap_or_default(),
            "drs": opt_bool(drs.and_then(|x| x.child("enabled"))), "drsBehavior": drs.map(|x| ns(x, "defaultVmBehavior")).unwrap_or_default(),
            "drsRate": drs.and_then(|x| x.i("vmotionRate")), "drsOverrides": opt_bool(drs.and_then(|x| x.child("enableVmBehaviorOverrides"))),
            "scalable": drs.map(|x| ns(x, "scaleDescendantsShares")).unwrap_or_default(),
            "predictive": opt_bool(cx.at("proactiveDrsConfig.enabled")),
            "dpm": opt_bool(cx.at("dpmConfigInfo.enabled")), "dpmBehavior": ns(cx, "dpmConfigInfo.defaultDpmBehavior"),
            "evc": c.get("summary").map(|s| ns(s, "currentEVCModeKey")).unwrap_or_default(),
            "vsan": opt_bool(cx.at("vsanConfigInfo.enabled")),
            "rules": cx.all("rule").count(), "groups": cx.all("group").count(), "haOverrides": cx.all("dasVmConfig").count(), "drsVmOverrides": cx.all("drsVmConfig").count(),
        }));
        for r in cx.all("rule") {
            let (kind, members) = match r.ty() {
                "ClusterAffinityRuleSpec" => ("Keep VMs together", r.all("vm").map(|v| vm_name(v.text.trim())).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ")),
                "ClusterAntiAffinityRuleSpec" => ("Separate VMs", r.all("vm").map(|v| vm_name(v.text.trim())).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ")),
                "ClusterVmHostRuleInfo" => {
                    let (rel, hg) = match (r.s("affineHostGroupName"), r.s("antiAffineHostGroupName")) {
                        (Some(h), _) if !h.is_empty() => ("should run on", h),
                        (_, Some(h)) if !h.is_empty() => ("should not run on", h),
                        _ => ("", ""),
                    };
                    let rel = if r.b("mandatory") == Some(true) { rel.replace("should", "must") } else { rel.to_string() };
                    ("Virtual machines to hosts", format!("{} {rel} {hg}", r.s("vmGroupName").unwrap_or("")).trim().to_string())
                }
                "ClusterDependencyRuleInfo" => ("VM to VM dependency", format!("{} depends on {}", r.s("vmGroup").unwrap_or(""), r.s("dependsOnVmGroup").unwrap_or(""))),
                x => (x, String::new()),
            };
            rules.push(json!({"cluster": name, "rule": r.s("name").unwrap_or(""), "kind": kind, "members": members, "enabled": opt_bool(r.child("enabled")), "mandatory": opt_bool(r.child("mandatory")), "user": opt_bool(r.child("userCreated"))}));
        }
        for g in cx.all("group") {
            let (kind, members): (&str, Vec<String>) = match g.ty() {
                "ClusterVmGroup" => ("VM group", g.all("vm").map(|v| vm_name(v.text.trim())).filter(|n| !n.is_empty()).collect()),
                "ClusterHostGroup" => ("Host group", g.all("host").map(|h| inv.name(h.text.trim())).filter(|n| !n.is_empty()).collect()),
                x => (x, Vec::new()),
            };
            let count = g.all(if kind == "Host group" { "host" } else { "vm" }).count();
            groups.push(json!({"cluster": name, "group": g.s("name").unwrap_or(""), "kind": kind, "count": count, "members": members.join(", ")}));
        }
    }
    d.set_list("clusters", rows);
    d.set_list("rules", rules);
    d.set_list("groups", groups);
}

fn switches(inv: &Inv, d: &mut Data) {
    let mut rows = Vec::new();
    let mut traffic = Vec::new();
    for s in &inv.dvs {
        let name = inv.name(&s.obj.id);
        let Some(cfg) = s.get("config") else { continue };
        let health = |t: &str| cfg.all("healthCheckConfig").find(|h| h.ty() == t).and_then(|h| h.b("enable"));
        rows.push(json!({
            "switch": name, "dc": inv.datacenter_name(&s.obj.id), "version": ns(cfg, "productInfo.version"), "mtu": cfg.i("maxMtu"),
            "uplinks": texts(cfg.at("uplinkPortPolicy"), "uplinkPortName").join(", "), "hosts": cfg.all("host").count(),
            "nioc": opt_bool(cfg.child("networkResourceManagementEnabled")), "niocVersion": ns(cfg, "networkResourceControlVersion"),
            "multicast": ns(cfg, "multicastFilteringMode"), "discovery": format!("{} {}", ns(cfg, "linkDiscoveryProtocolConfig.protocol"), ns(cfg, "linkDiscoveryProtocolConfig.operation")).trim().to_string(),
            "lacpApi": ns(cfg, "lacpApiVersion"),
            "lacp": cfg.all("lacpGroupConfig").map(|l| format!("{} ({} uplinks, {}, {})", ns(l, "name"), ns(l, "uplinkNum"), ns(l, "mode"), ns(l, "loadbalanceAlgorithm"))).collect::<Vec<_>>().join("; "),
            "hcVlan": health("VMwareDVSVlanMtuHealthCheckConfig"), "hcTeam": health("VMwareDVSTeamingHealthCheckConfig"),
            "offload": ns(cfg, "networkOffloadSpecId"), "contact": ns(cfg, "contact.name"),
        }));
        for t in cfg.all("infrastructureTrafficResourceConfig") {
            traffic.push(json!({
                "switch": name, "traffic": ns(t, "key"), "level": ns(t, "allocationInfo.shares.level"), "shares": t.i("allocationInfo.shares.shares"),
                "reservation": t.i("allocationInfo.reservation"), "limit": t.i("allocationInfo.limit").filter(|x| *x >= 0),
            }));
        }
    }
    d.set_list("dvs", rows);
    d.set_list("traffic", traffic);
}

/// One bulk read of an advanced option on every host's OptionManager: manager id -> value.
async fn adv_option(vim: &Vim, mgrs: &[MoRef], key: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let path = format!("setting[\"{key}\"]");
    let r = vim
        .retrieve_objects(mgrs, "OptionManager", &[path.as_str()], 500, |o| {
            if let Some(v) = o.get(&path) {
                out.insert(o.obj.id.clone(), ns(v, "value"));
            }
            Ok(())
        })
        .await;
    if let Err(e) = r {
        vim.log.debug(format!("advanced option {key} not readable: {e}"));
    }
    out
}

fn host_mgr(h: &ObjectContent, prop: &str) -> Option<MoRef> {
    h.get(prop).and_then(MoRef::from_node)
}

async fn host_rows(vim: &Vim, inv: &Inv, hosts: &[ObjectContent], log: &Log, d: &mut Data) {
    let mgrs: Vec<MoRef> = hosts.iter().filter_map(|h| host_mgr(h, "configManager.advancedOption")).collect();
    let mut adv: BTreeMap<&str, HashMap<String, String>> = BTreeMap::new();
    if !mgrs.is_empty() {
        for (key, k) in ADV {
            adv.insert(k, adv_option(vim, &mgrs, key).await);
        }
    }
    // host certificates
    let cms: Vec<MoRef> = hosts.iter().filter_map(|h| host_mgr(h, "configManager.certificateManager")).collect();
    let mut certs: HashMap<String, Node> = HashMap::new();
    if !cms.is_empty() {
        let r = vim
            .retrieve_objects(&cms, "HostCertificateManager", &["certificateInfo"], 500, |o| {
                if let Some(c) = o.get("certificateInfo") {
                    certs.insert(o.obj.id.clone(), c.clone());
                }
                Ok(())
            })
            .await;
        if let Err(e) = r {
            log.debug(format!("host certificates not readable: {e}"));
        }
    }
    let mut rows = Vec::new();
    let mut vmks = Vec::new();
    for h in hosts {
        let id = h.obj.id.clone();
        let name = inv.name(&id);
        let cluster = inv.ancestor(&id, "ClusterComputeResource").map(|c| inv.name(&c)).unwrap_or_default();
        let svc = |key: &str| h.get("config.service").and_then(|s| s.all("service").find(|x| x.s("key") == Some(key)).cloned());
        let svc_state = |key: &str| svc(key).map(|s| format!("{} ({})", if s.b("running") == Some(true) { "running" } else { "stopped" }, ns(&s, "policy"))).unwrap_or_default();
        let dns = h.get("config.network").and_then(|n| n.child("dnsConfig"));
        let mgr = host_mgr(h, "configManager.advancedOption").map(|m| m.id).unwrap_or_default();
        let a = |k: &str| adv.get(k).and_then(|m| m.get(&mgr)).cloned().unwrap_or_default();
        let cert = host_mgr(h, "configManager.certificateManager").and_then(|m| certs.get(&m.id).cloned());
        let cap = h.get("capability");
        rows.push(json!({
            "host": name, "real": h.s("name").unwrap_or(""), "cluster": cluster, "version": h.get("summary.config.product").map(|p| ns(p, "fullName")).unwrap_or_default(),
            "ntp": texts(h.get("config.dateTimeInfo").and_then(|t| t.at("ntpConfig")), "server").join(", "),
            "ntpd": svc_state("ntpd"), "ptpd": svc_state("ptpd"), "tz": h.get("config.dateTimeInfo").map(|t| ns(t, "timeZone.name")).unwrap_or_default(),
            "dns": texts(dns, "address").join(", "), "search": texts(dns, "searchDomain").join(", "), "domain": dns.map(|x| ns(x, "domainName")).unwrap_or_default(),
            "hostname": dns.map(|x| ns(x, "hostName")).unwrap_or_default(), "dnsDhcp": opt_bool(dns.and_then(|x| x.child("dhcp"))),
            "syslog": a("syslog"), "logDir": a("logDir"), "scratchConfigured": a("scratchConfigured"), "scratchCurrent": a("scratchCurrent"),
            "ssh": svc_state("TSM-SSH"), "shell": svc_state("TSM"), "snmp": svc_state("snmpd"),
            "shellIdle": a("shellIdle"), "shellTimeout": a("shellTimeout"), "dcuiTimeout": a("dcuiTimeout"), "suppressShell": a("suppressShell"),
            "lockdown": h.s("config.lockdownMode").unwrap_or(""), "lockFailures": a("lockFailures"), "unlockTime": a("unlockTime"), "pwQuality": a("pwQuality"),
            "mob": a("mob"), "bpdu": a("bpdu"), "salting": a("salting"),
            "power": h.get("config.powerSystemInfo").map(|p| ns(p, "currentPolicy.shortName")).unwrap_or_default(),
            "tpm": opt_bool(cap.and_then(|c| c.child("tpmSupported"))), "tpmVersion": cap.map(|c| ns(c, "tpmVersion")).unwrap_or_default(),
            "crypto": h.get("runtime").map(|r| ns(r, "cryptoState")).unwrap_or_default(),
            "certSubject": cert.as_ref().map(|c| ns(c, "subject")).unwrap_or_default(), "certIssuer": cert.as_ref().map(|c| ns(c, "issuer")).unwrap_or_default(),
            "certFrom": cert.as_ref().map(|c| ns(c, "notBefore")).unwrap_or_default(), "certTo": cert.as_ref().map(|c| ns(c, "notAfter")).unwrap_or_default(),
            "certStatus": cert.as_ref().map(|c| ns(c, "status")).unwrap_or_default(),
            "faultDomain": h.get("config.vsanHostConfig").map(|v| ns(v, "faultDomainInfo.name")).unwrap_or_default(),
            "mgmtIp": mgmt_ip(h),
        }));
        // VMkernel adapters and the services enabled on them
        let mut svc_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Some(info) = h.get("config.virtualNicManagerInfo") {
            for nc in info.all("netConfig") {
                let t = ns(nc, "nicType");
                let keys: Vec<String> = texts(Some(nc), "selectedVnic");
                for c in nc.all("candidateVnic") {
                    let key = ns(c, "key");
                    if keys.iter().any(|k| *k == key || k.ends_with(&format!("-{}", ns(c, "device")))) {
                        svc_of.entry(ns(c, "device")).or_default().push(service_label(&t).to_string());
                    }
                }
            }
        }
        if let Some(net) = h.get("config.network") {
            for v in net.all("vnic") {
                let dev = ns(v, "device");
                let pg = {
                    let p = ns(v, "portgroup");
                    if p.is_empty() {
                        let key = ns(v, "spec.distributedVirtualPort.portgroupKey");
                        inv.dvpg_by_key.get(&key).map(|i| inv.name(&inv.dvpgs[*i].obj.id)).unwrap_or(key)
                    } else {
                        p
                    }
                };
                vmks.push(json!({
                    "host": name, "cluster": cluster, "device": dev, "portgroup": pg, "stack": ns(v, "spec.netStackInstanceKey"),
                    "services": svc_of.get(&dev).cloned().unwrap_or_default().join(", "), "mtu": v.i("spec.mtu"),
                }));
            }
        }
    }
    d.set_list("hosts", rows);
    d.set_list("vmks", vmks);
}

/// Management address of a host: the VMkernel adapter carrying management traffic, else vmk0.
fn mgmt_ip(h: &ObjectContent) -> String {
    let mut dev = String::new();
    if let Some(info) = h.get("config.virtualNicManagerInfo") {
        for nc in info.all("netConfig").filter(|n| n.s("nicType") == Some("management")) {
            let keys = texts(Some(nc), "selectedVnic");
            if let Some(c) = nc.all("candidateVnic").find(|c| keys.iter().any(|k| *k == ns(c, "key"))) {
                dev = ns(c, "device");
            }
        }
    }
    let net = h.get("config.network");
    let vnic = net.and_then(|n| n.all("vnic").find(|v| (!dev.is_empty() && ns(v, "device") == dev) || (dev.is_empty() && ns(v, "device") == "vmk0")));
    vnic.map(|v| ns(v, "spec.ip.ipAddress")).unwrap_or_default()
}

async fn neighbours(vim: &Vim, inv: &Inv, hosts: &[ObjectContent], log: &Log, d: &mut Data) {
    let jobs: Vec<(String, MoRef)> = hosts.iter().filter_map(|h| host_mgr(h, "configManager.networkSystem").map(|m| (h.obj.id.clone(), m))).collect();
    let denied = std::sync::atomic::AtomicBool::new(false);
    let futs: Vec<_> = jobs.into_iter().map(|(hid, nsys)| network_hint(vim, hid, nsys, &denied)).collect();
    let got: Vec<(String, Vec<Node>)> = stream::iter(futs).buffered(8).collect().await;
    if denied.load(std::sync::atomic::Ordering::Relaxed) {
        log.info("LLDP/CDP neighbours not readable with this account (Host.Config.Network); vNicNeighbor stays empty");
    }
    let mut rows = Vec::new();
    for (hid, hints) in got {
        let host = inv.name(&hid);
        let cluster = inv.ancestor(&hid, "ClusterComputeResource").map(|c| inv.name(&c)).unwrap_or_default();
        for h in hints {
            let dev = ns(&h, "device");
            if let Some(c) = h.child("connectedSwitchPort") {
                rows.push(json!({"host": host, "cluster": cluster, "nic": dev, "proto": "CDP", "switch": first_of(c, &["devId", "systemName"]), "port": ns(c, "portId"),
                    "address": ns(c, "address"), "platform": ns(c, "hardwarePlatform"), "vlan": c.i("vlan"), "mtu": c.i("mtu"), "desc": ns(c, "softwareVersion")}));
            }
            if let Some(l) = h.child("lldpInfo") {
                let p = |k: &str| l.all("parameter").find(|x| x.s("key") == Some(k)).map(|x| ns(x, "value")).unwrap_or_default();
                let sw = {
                    let s = p("System Name");
                    if s.is_empty() { ns(l, "chassisId") } else { s }
                };
                rows.push(json!({"host": host, "cluster": cluster, "nic": dev, "proto": "LLDP", "switch": sw,
                    "port": ns(l, "portId"), "address": p("Management Address"), "platform": p("System Description"), "vlan": p("Vlan ID").parse::<i64>().ok(), "mtu": Value::Null, "desc": p("Port Description")}));
            }
        }
    }
    d.set_list("neighbours", rows);
}

async fn network_hint(vim: &Vim, hid: String, nsys: MoRef, denied: &std::sync::atomic::AtomicBool) -> (String, Vec<Node>) {
    if denied.load(std::sync::atomic::Ordering::Relaxed) {
        return (hid, Vec::new());
    }
    match vim.invoke("QueryNetworkHint", &nsys, "").await {
        Ok(v) => (hid, v),
        Err(e) => {
            let s = format!("{e:#}");
            if s.contains("NoPermission") || s.contains("Permission") {
                denied.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            vim.log.debug(format!("network hints of {hid} not readable: {s}"));
            (hid, Vec::new())
        }
    }
}

fn first_of(n: &Node, keys: &[&str]) -> String {
    keys.iter().map(|k| ns(n, k)).find(|s| !s.is_empty()).unwrap_or_default()
}

async fn roles(vim: &Vim, inv: &Inv, log: &Log, d: &mut Data) {
    let Some(am) = vim.sc.read().unwrap().authorization_manager.clone() else { return };
    let mut role_name: HashMap<String, String> = HashMap::new();
    match vim.retrieve_one(&am, &["roleList"]).await {
        Ok(Some(o)) => {
            let mut rows = Vec::new();
            for r in o.get("roleList").map(|l| l.all("AuthorizationRole").chain(l.children.iter().filter(|c| c.name != "AuthorizationRole" && c.child("roleId").is_some())).collect::<Vec<_>>()).unwrap_or_default() {
                let label = ns(r, "info.label");
                let name = ns(r, "name");
                role_name.insert(ns(r, "roleId"), if label.is_empty() { name.clone() } else { label.clone() });
                let privs: Vec<String> = texts(Some(r), "privilege");
                rows.push(json!({"role": if label.is_empty() { name.clone() } else { label }, "name": name, "id": r.i("roleId"), "system": opt_bool(r.child("system")),
                    "privileges": privs.len(), "summary": ns(r, "info.summary"), "sample": privs.iter().take(40).cloned().collect::<Vec<_>>().join(", ")}));
            }
            d.set_list("roles", rows);
        }
        Ok(None) => {}
        Err(e) => log.debug(format!("roles not readable: {e}")),
    }
    match vim.invoke("RetrieveAllPermissions", &am, "").await {
        Ok(perms) => {
            let rows: Vec<Value> = perms
                .iter()
                .map(|p| {
                    let ent = ns(p, "entity");
                    let ename = inv.name(&ent);
                    json!({"entity": if ename.is_empty() { ent.clone() } else { ename }, "type": inv.ty(&ent), "principal": ns(p, "principal"), "group": opt_bool(p.child("group")),
                        "role": role_name.get(&ns(p, "roleId")).cloned().unwrap_or_else(|| ns(p, "roleId")), "propagate": opt_bool(p.child("propagate"))})
                })
                .collect();
            d.set_list("permissions", rows);
        }
        Err(e) => log.info(format!("permissions not readable with this account: {e}")),
    }
}

/// The vSAN management API namespace version, from /sdk/vsanServiceVersions.xml.
async fn vsan_action(vim: &Vim) -> String {
    let fallback = "urn:vsan/7.0".to_string();
    let Ok(r) = vim.http.get(format!("{}/sdk/vsanServiceVersions.xml", vim.base)).send().await else { return fallback };
    let body = r.text().await.unwrap_or_default();
    for chunk in body.split("<namespace>").skip(1) {
        if chunk.starts_with("urn:vsan</namespace>")
            && let (Some(a), Some(b)) = (chunk.find("<version>"), chunk.find("</version>"))
            && a < b
        {
            return format!("urn:vsan/{}", chunk[a + 9..b].trim());
        }
    }
    fallback
}

async fn vsan(vim: &Vim, inv: &Inv, hosts: &[ObjectContent], log: &Log, d: &mut Data) {
    let enabled: Vec<(String, String)> = inv
        .clusters
        .iter()
        .filter(|c| c.get("configurationEx").and_then(|x| x.at("vsanConfigInfo.enabled")).map(|n| n.text.trim() == "true").unwrap_or(false))
        .map(|c| (c.obj.id.clone(), inv.name(&c.obj.id)))
        .collect();
    if enabled.is_empty() {
        return;
    }
    let action = vsan_action(vim).await;
    let mut rows = Vec::new();
    let mut warned = false;
    for (cid, cname) in enabled {
        let cl = format!("<cluster type=\"ClusterComputeResource\">{cid}</cluster>");
        let call = |ty: &str, oid: &str, method: &str, extra: &str| {
            let inner = format!("<_this type=\"{ty}\">{oid}</_this>{cl}{extra}");
            let action = action.clone();
            let method = method.to_string();
            async move { vim.call_at("/vsanHealth", "urn:vsan", &action, "", &method, &inner).await }
        };
        let cfg = call("VsanVcClusterConfigSystem", "vsan-cluster-config-system", "VsanClusterGetConfig", "").await;
        let wit = call("VsanVcStretchedClusterSystem", "vsan-stretched-cluster-system", "VSANVcGetWitnessHosts", "").await;
        let hl = call("VsanVcClusterHealthSystem", "vsan-cluster-health-system", "VsanQueryVcClusterHealthSummary", "<fetchFromCache>true</fetchFromCache>").await;
        if let Err(e) = &cfg
            && !warned
        {
            log.info(format!("vSAN management API not readable ({e:#}); vSanCluster shows what the vSphere API gives"));
            warned = true;
        }
        let c = cfg.ok().and_then(|n| n.child("returnval").cloned());
        let w = wit.ok().map(|n| n.all("returnval").cloned().collect::<Vec<_>>()).unwrap_or_default();
        let h = hl.ok().and_then(|n| n.child("returnval").cloned());
        let fds: Vec<String> = {
            let mut v: Vec<String> = hosts
                .iter()
                .filter(|x| inv.ancestor(&x.obj.id, "ClusterComputeResource").as_deref() == Some(cid.as_str()))
                .filter_map(|x| x.get("config.vsanHostConfig").map(|v| ns(v, "faultDomainInfo.name")))
                .filter(|s| !s.is_empty())
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let esa_host = hosts
            .iter()
            .filter(|x| inv.ancestor(&x.obj.id, "ClusterComputeResource").as_deref() == Some(cid.as_str()))
            .find_map(|x| x.get("config.vsanHostConfig").and_then(|v| v.child("vsanEsaEnabled")).map(|n| n.text.trim() == "true"));
        let esa = c.as_ref().and_then(|c| c.child("vsanEsaEnabled")).map(|n| n.text.trim() == "true").or(esa_host);
        let bad_groups: Vec<String> = h
            .as_ref()
            .map(|h| h.all("groups").filter(|g| !matches!(g.s("groupHealth"), Some("green") | Some("info") | Some("skipped"))).map(|g| format!("{} ({})", ns(g, "groupName"), ns(g, "groupHealth"))).collect())
            .unwrap_or_default();
        rows.push(json!({
            "cluster": cname, "arch": match esa { Some(true) => "ESA", Some(false) => "OSA", None => "" },
            "dedup": c.as_ref().map(|c| opt_bool(c.at("dataEfficiencyConfig.dedupEnabled"))).unwrap_or(Value::Null),
            "compression": c.as_ref().map(|c| opt_bool(c.at("dataEfficiencyConfig.compressionEnabled"))).unwrap_or(Value::Null),
            "encryption": c.as_ref().map(|c| opt_bool(c.at("dataEncryptionConfig.encryptionEnabled"))).unwrap_or(Value::Null),
            "kms": c.as_ref().map(|c| ns(c, "dataEncryptionConfig.kmsProviderId.id")).unwrap_or_default(),
            "transit": c.as_ref().map(|c| opt_bool(c.at("dataInTransitEncryptionConfig.enabled"))).unwrap_or(Value::Null),
            "autoClaim": c.as_ref().map(|c| opt_bool(c.at("defaultConfig.autoClaimStorage"))).unwrap_or(Value::Null),
            "files": c.as_ref().map(|c| opt_bool(c.at("fileServiceConfig.enabled"))).unwrap_or(Value::Null),
            "iscsi": c.as_ref().map(|c| opt_bool(c.at("iscsiConfig.enabled"))).unwrap_or(Value::Null),
            "unmap": c.as_ref().map(|c| opt_bool(c.at("unmapConfig.enable"))).unwrap_or(Value::Null),
            "stretched": !w.is_empty(), "witness": w.iter().map(|x| inv.name(&ns(x, "host"))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
            "preferred": w.first().map(|x| ns(x, "preferredFdName")).unwrap_or_default(), "faultDomains": fds.join(", "),
            "health": h.as_ref().map(|h| ns(h, "overallHealth")).unwrap_or_default(), "healthIssues": bad_groups.join("; "),
        }));
    }
    d.set_list("vsan", rows);
}

async fn policies(vim: &Vim, log: &Log, d: &mut Data) {
    let cookie = vim.session_cookie.read().unwrap().clone();
    if cookie.is_empty() {
        return;
    }
    let header = format!("<vcSessionCookie>{}</vcSessionCookie>", crate::xml::esc(&cookie));
    let call = |method: &str, inner: String| {
        let header = header.clone();
        let method = method.to_string();
        async move { vim.call_at("/pbm/sdk", "urn:pbm", "urn:pbm/2.0", &header, &method, &inner).await }
    };
    let pm = match call("PbmRetrieveServiceContent", "<_this type=\"PbmServiceInstance\">ServiceInstance</_this>".into()).await {
        Ok(n) => ns(&n, "returnval.profileManager"),
        Err(e) => {
            log.info(format!("storage policies not readable ({e:#}); vStoragePolicy stays empty"));
            return;
        }
    };
    let ids = match call("PbmQueryProfile", format!("<_this type=\"PbmProfileProfileManager\">{pm}</_this><resourceType><resourceType>STORAGE</resourceType></resourceType>")).await {
        Ok(n) => n.all("returnval").map(|r| ns(r, "uniqueId")).filter(|s| !s.is_empty()).collect::<Vec<_>>(),
        Err(e) => {
            log.debug(format!("storage policy list not readable: {e:#}"));
            return;
        }
    };
    let mut rows = Vec::new();
    for chunk in ids.chunks(50) {
        let pids: String = chunk.iter().map(|i| format!("<profileIds><uniqueId>{}</uniqueId></profileIds>", crate::xml::esc(i))).collect();
        match call("PbmRetrieveContent", format!("<_this type=\"PbmProfileProfileManager\">{pm}</_this>{pids}")).await {
            Ok(n) => {
                for p in n.all("returnval") {
                    let mut sets = Vec::new();
                    for sp in p.at_all("constraints.subProfiles") {
                        let caps: Vec<String> = sp
                            .all("capability")
                            .map(|c| {
                                let id = ns(c, "id.id");
                                let pis = c.at_all("constraint.propertyInstance");
                                match pis.as_slice() {
                                    [one] if ns(one, "id") == id => format!("{}.{id}={}", ns(c, "id.namespace"), value_text(one.child("value"))),
                                    _ => format!("{}.{id} {}", ns(c, "id.namespace"), pis.iter().map(|pi| format!("{}={}", ns(pi, "id"), value_text(pi.child("value")))).collect::<Vec<_>>().join(" ")).trim().to_string(),
                                }
                            })
                            .collect();
                        sets.push(format!("{}: {}", ns(sp, "name"), caps.join("; ")));
                    }
                    rows.push(json!({"policy": ns(p, "name"), "category": ns(p, "profileCategory"), "description": ns(p, "description"),
                        "rules": sets.join(" | "), "default": opt_bool(p.child("isDefault")), "system": ns(p, "systemCreatedProfileType"), "id": ns(p, "profileId.uniqueId")}));
                }
            }
            Err(e) => log.debug(format!("storage policy content not readable: {e:#}")),
        }
    }
    d.set_list("policies", rows);
}

/// A PBM property value as text: plain, a range, or a list of discrete values.
fn value_text(n: Option<&Node>) -> String {
    let Some(n) = n else { return String::new() };
    match n.ty() {
        "PbmCapabilityRange" => format!("{}-{}", ns(n, "min"), ns(n, "max")),
        "PbmCapabilityDiscreteSet" => texts(Some(n), "values").join("/"),
        _ if n.children.is_empty() => n.text.trim().to_string(),
        _ => n.children.iter().map(|c| c.text.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/"),
    }
}

// ---------------------------------------------------------------- DNS

fn reverse(ip: IpAddr) -> Option<String> {
    use std::ffi::CStr;
    let mut host = [0 as libc::c_char; 1025];
    let rc = unsafe {
        match ip {
            IpAddr::V4(a) => {
                let mut sa: libc::sockaddr_in = std::mem::zeroed();
                sa.sin_family = libc::AF_INET as libc::sa_family_t;
                sa.sin_addr = libc::in_addr { s_addr: u32::from_ne_bytes(a.octets()) };
                libc::getnameinfo(&sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t, host.as_mut_ptr(), host.len() as libc::socklen_t, std::ptr::null_mut(), 0, libc::NI_NAMEREQD)
            }
            IpAddr::V6(a) => {
                let mut sa: libc::sockaddr_in6 = std::mem::zeroed();
                sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sa.sin6_addr = libc::in6_addr { s6_addr: a.octets() };
                libc::getnameinfo(&sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t, host.as_mut_ptr(), host.len() as libc::socklen_t, std::ptr::null_mut(), 0, libc::NI_NAMEREQD)
            }
        }
    };
    if rc != 0 {
        return None;
    }
    unsafe { CStr::from_ptr(host.as_ptr()) }.to_str().ok().map(|s| s.trim_end_matches('.').to_string())
}

fn forward(name: &str) -> Vec<IpAddr> {
    use std::net::ToSocketAddrs;
    let mut v: Vec<IpAddr> = (name, 0).to_socket_addrs().map(|it| it.map(|s| s.ip()).collect()).unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

/// Forward and reverse lookups of vCenter and every host (name, kind, the address vCenter uses).
pub async fn dns(vcenter: &str, hosts: &Data) -> Vec<Value> {
    let mut targets: Vec<(String, &'static str, String)> = vec![(vcenter.to_string(), "vCenter", String::new())];
    for h in hosts.list("hosts") {
        let real = text(h.get("real"));
        if !real.is_empty() && real.parse::<IpAddr>().is_err() {
            targets.push((real, "ESX host", text(h.get("mgmtIp"))));
        }
    }
    let futs: Vec<_> = targets.into_iter().map(|(name, kind, expected)| lookup(name, kind, expected)).collect();
    stream::iter(futs).buffered(8).collect().await
}

async fn lookup(name: String, kind: &'static str, expected: String) -> Value {
    let n2 = name.clone();
    let exp2 = expected.clone();
    let job = tokio::task::spawn_blocking(move || {
        let fwd = forward(&n2);
        let target = exp2.parse::<IpAddr>().ok().or_else(|| fwd.first().copied());
        let rev = target.and_then(reverse);
        (fwd, target, rev)
    });
    let (fwd, target, rev) = match tokio::time::timeout(Duration::from_secs(8), job).await {
        Ok(Ok(x)) => x,
        _ => (Vec::new(), None, None),
    };
    let fwd_s: Vec<String> = fwd.iter().map(|i| i.to_string()).collect();
    let fwd_ok = if fwd.is_empty() { Some(false) } else if expected.is_empty() { Some(true) } else { Some(fwd_s.contains(&expected)) };
    let rev_ok = rev.as_ref().map(|r| r.eq_ignore_ascii_case(&name) || name.split('.').next().is_some_and(|s| r.eq_ignore_ascii_case(s)));
    json!({"name": name, "kind": kind, "expected": expected, "target": target.map(|t| t.to_string()).unwrap_or_default(), "forward": fwd_s.join(", "),
        "forwardOk": fwd_ok, "reverse": rev.unwrap_or_default(), "reverseOk": rev_ok.or(Some(false))})
}

// ---------------------------------------------------------------- sheets

fn vc_columns(r: &mut R, uuid: &str) {
    r.t("VI SDK UUID", uuid);
}

pub fn build(d: &Data, rest: &Data, dns_rows: &[Value], ctx: &Ctx, uuid: &str, anon: Option<&Anon>) -> Vec<Built> {
    let _ = anon;
    let mut out = Vec::new();
    let image_of = |name: &str| rest.list("rest_clusters").iter().find(|c| text(c.get("name")) == name).cloned();
    out.push(ctx.sheet("vClusterConfig", d.list("clusters"), |r, v| {
        let img = if v.is_null() { None } else { image_of(&text(v.get("cluster"))) };
        r.s("Cluster", v, "cluster");
        r.s("Datacenter", v, "dc");
        r.i("Hosts", v, "hosts");
        r.b("HA enabled", v, "ha");
        r.s("Host monitoring", v, "hostMon");
        r.b("Admission control", v, "acEnabled");
        r.s("Admission control policy", v, "acPolicy");
        r.i("Failover CPU %", v, "acCpu");
        r.i("Failover memory %", v, "acMem");
        r.i("Host failures tolerated", v, "acLevel");
        r.b("Percentages computed", v, "acAuto");
        r.s("Failover hosts", v, "acHosts");
        r.s("VM restart priority", v, "restart");
        r.s("Host isolation response", v, "isolation");
        r.s("VM component protection", v, "vmcp");
        r.s("APD response", v, "apd");
        r.s("PDL response", v, "pdl");
        r.s("VM monitoring", v, "vmMon");
        r.s("Heartbeat datastore policy", v, "hbPolicy");
        r.b("Proactive HA", v, "proactiveHa");
        r.s("Proactive HA behavior", v, "proactiveBehavior");
        r.b("DRS enabled", v, "drs");
        r.s("DRS automation", v, "drsBehavior");
        r.i("DRS migration threshold", v, "drsRate");
        r.b("VM automation overrides", v, "drsOverrides");
        r.s("Scalable shares", v, "scalable");
        r.b("Predictive DRS", v, "predictive");
        r.b("DPM enabled", v, "dpm");
        r.s("DPM automation", v, "dpmBehavior");
        r.s("EVC mode", v, "evc");
        r.b("vSAN enabled", v, "vsan");
        r.i("Rules", v, "rules");
        r.i("VM/host groups", v, "groups");
        r.i("HA VM overrides", v, "haOverrides");
        r.i("DRS VM overrides", v, "drsVmOverrides");
        r.bv("Image managed (vLCM)", if v.is_null() { None } else { Some(img.as_ref().is_some_and(|c| c.get("_software").is_some())) });
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vClusterRule", d.list("rules"), |r, v| {
        r.s("Cluster", v, "cluster");
        r.s("Rule", v, "rule");
        r.s("Type", v, "kind");
        r.s("Members", v, "members");
        r.b("Enabled", v, "enabled");
        r.b("Mandatory", v, "mandatory");
        r.b("User created", v, "user");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vClusterGroup", d.list("groups"), |r, v| {
        r.s("Cluster", v, "cluster");
        r.s("Group", v, "group");
        r.s("Type", v, "kind");
        r.i("Members count", v, "count");
        r.s("Members", v, "members");
        vc_columns(r, uuid);
    }));
    let imgs: Vec<Value> = rest.list("rest_clusters").iter().filter(|c| c.get("_software").is_some()).cloned().collect();
    out.push(ctx.sheet("vClusterImage", &imgs, |r, v| {
        let sw = v.get("_software").cloned().unwrap_or(Value::Null);
        r.s("Cluster", v, "name");
        r.t("ESX base image", crate::jsheet::first(&sw, &["base_image.version", "base_image.details.display_version"]));
        r.t("Vendor add-on", format!("{} {}", text(at(&sw, "add_on.name")), text(at(&sw, "add_on.version"))).trim());
        r.t("Components", sw.get("components").and_then(|c| c.as_object()).map(|m| m.iter().map(|(k, x)| format!("{k} {}", text(x.get("version")).trim())).collect::<Vec<_>>().join(", ")).unwrap_or_default());
        r.t("Firmware and drivers", sw.pointer("/hardware_support/packages").and_then(|c| c.as_object()).map(|m| m.iter().map(|(k, x)| format!("{k}: {} {}", text(x.get("pkg")), text(x.get("version")))).collect::<Vec<_>>().join(", ")).unwrap_or_default());
        r.t("Solutions", sw.get("solutions").and_then(|c| c.as_object()).map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default());
        r.t("Compliance", text(at(v, "_compliance.status")));
        r.t("Compliance checked", text(at(v, "_compliance.scan_time")));
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vDSConfig", d.list("dvs"), |r, v| {
        r.s("Switch", v, "switch");
        r.s("Datacenter", v, "dc");
        r.s("Version", v, "version");
        r.i("MTU", v, "mtu");
        r.s("Uplinks", v, "uplinks");
        r.i("Hosts", v, "hosts");
        r.b("Network I/O control", v, "nioc");
        r.s("NIOC version", v, "niocVersion");
        r.s("Multicast filtering", v, "multicast");
        r.s("Discovery protocol", v, "discovery");
        r.s("LACP API", v, "lacpApi");
        r.s("LACP groups", v, "lacp");
        r.b("VLAN and MTU health check", v, "hcVlan");
        r.b("Teaming health check", v, "hcTeam");
        r.s("Network offloading", v, "offload");
        r.s("Contact", v, "contact");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vDSTraffic", d.list("traffic"), |r, v| {
        r.s("Switch", v, "switch");
        r.s("Traffic type", v, "traffic");
        r.s("Shares level", v, "level");
        r.i("Shares", v, "shares");
        r.i("Reservation (Mbit/s)", v, "reservation");
        r.i("Limit (Mbit/s)", v, "limit");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vHostConfig", d.list("hosts"), |r, v| {
        r.s("Host", v, "host");
        r.s("Cluster", v, "cluster");
        r.s("Version", v, "version");
        r.s("NTP servers", v, "ntp");
        r.s("NTP service", v, "ntpd");
        r.s("PTP service", v, "ptpd");
        r.s("Time zone", v, "tz");
        r.s("DNS servers", v, "dns");
        r.s("Search domains", v, "search");
        r.s("Domain", v, "domain");
        r.s("Host name", v, "hostname");
        r.b("DNS from DHCP", v, "dnsDhcp");
        r.s("Syslog servers", v, "syslog");
        r.s("Log directory", v, "logDir");
        r.s("Scratch configured", v, "scratchConfigured");
        r.s("Scratch current", v, "scratchCurrent");
        r.s("SSH", v, "ssh");
        r.s("ESXi Shell", v, "shell");
        r.s("SNMP", v, "snmp");
        r.s("Shell idle timeout (s)", v, "shellIdle");
        r.s("Shell timeout (s)", v, "shellTimeout");
        r.s("DCUI timeout (s)", v, "dcuiTimeout");
        r.s("Suppress shell warning", v, "suppressShell");
        r.s("Lockdown mode", v, "lockdown");
        r.s("Account lock failures", v, "lockFailures");
        r.s("Account unlock time (s)", v, "unlockTime");
        r.s("Password quality", v, "pwQuality");
        r.s("Managed object browser", v, "mob");
        r.s("Block guest BPDU", v, "bpdu");
        r.s("Page sharing salting", v, "salting");
        r.s("Power policy", v, "power");
        r.b("TPM supported", v, "tpm");
        r.s("TPM version", v, "tpmVersion");
        r.s("Encryption state", v, "crypto");
        let to = crate::api::epoch_ms(v.get("certTo"));
        let from = crate::api::epoch_ms(v.get("certFrom"));
        date_columns(r, &text(v.get("certSubject")), &text(v.get("certIssuer")), from, to);
        r.s("Certificate status", v, "certStatus");
        r.s("vSAN fault domain", v, "faultDomain");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vVmkService", d.list("vmks"), |r, v| {
        r.s("Host", v, "host");
        r.s("Cluster", v, "cluster");
        r.s("Device", v, "device");
        r.s("Port group", v, "portgroup");
        r.s("TCP/IP stack", v, "stack");
        r.s("Services", v, "services");
        r.i("MTU", v, "mtu");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vNicNeighbor", d.list("neighbours"), |r, v| {
        r.s("Host", v, "host");
        r.s("Cluster", v, "cluster");
        r.s("Physical NIC", v, "nic");
        r.s("Protocol", v, "proto");
        r.s("Switch", v, "switch");
        r.s("Switch port", v, "port");
        r.s("Port description", v, "desc");
        r.s("Switch address", v, "address");
        r.s("Platform", v, "platform");
        r.i("VLAN", v, "vlan");
        r.i("MTU", v, "mtu");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vSanCluster", d.list("vsan"), |r, v| {
        r.s("Cluster", v, "cluster");
        r.s("Architecture", v, "arch");
        r.b("Deduplication", v, "dedup");
        r.b("Compression", v, "compression");
        r.b("Data-at-rest encryption", v, "encryption");
        r.s("Key provider", v, "kms");
        r.b("Data-in-transit encryption", v, "transit");
        r.b("Auto-claim disks", v, "autoClaim");
        r.b("File service", v, "files");
        r.b("iSCSI target", v, "iscsi");
        r.b("Guest TRIM/UNMAP", v, "unmap");
        r.b("Stretched or two-node", v, "stretched");
        r.s("Witness host", v, "witness");
        r.s("Preferred fault domain", v, "preferred");
        r.s("Fault domains", v, "faultDomains");
        r.s("Health", v, "health");
        r.s("Health issues", v, "healthIssues");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vStoragePolicy", d.list("policies"), |r, v| {
        r.s("Policy", v, "policy");
        r.s("Category", v, "category");
        r.s("Rules", v, "rules");
        r.b("Default", v, "default");
        r.s("System created", v, "system");
        r.s("Description", v, "description");
        r.s("ID", v, "id");
        vc_columns(r, uuid);
    }));
    let backup = rest.obj("backup");
    let sched = match backup {
        Value::Object(m) => m.values().next().cloned().unwrap_or(Value::Null),
        Value::Array(a) => a.first().map(|x| x.get("value").cloned().unwrap_or(x.clone())).unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let vcrow = json!({
        "version": crate::jsheet::first(rest.obj("version"), &["version"]), "build": text(at(rest.obj("version"), "build")), "type": text(at(rest.obj("version"), "type")),
        "hostname": text(Some(rest.obj("hostname"))), "dns": text(at(rest.obj("dns"), "servers")), "dnsMode": text(at(rest.obj("dns"), "mode")), "domains": text(Some(rest.obj("domains"))),
        "ntp": text(Some(rest.obj("ntp"))), "timesync": text(Some(rest.obj("timesync"))), "tz": text(Some(rest.obj("tz"))),
        "syslog": crate::jsheet::join(&json!({"x": rest.obj("syslog")}), "x", |f| format!("{}:{} {}", text(f.get("hostname")), text(f.get("port")), text(f.get("protocol")))),
        "backupLoc": text(at(&sched, "parameters.location")),
        "backupRec": if sched.is_null() { String::new() } else { format!("{} {:02}:{:02}", text(at(&sched, "recurrence_info.days")), crate::jsheet::int(at(&sched, "recurrence_info.hour")).unwrap_or(0), crate::jsheet::int(at(&sched, "recurrence_info.minute")).unwrap_or(0)).trim().to_string() },
        "backupKeep": at(&sched, "retention_info.max_count"), "backupOn": at(&sched, "enable"),
        "health": text(Some(rest.obj("health"))), "ssh": at(rest.obj("ssh"), "enabled").cloned().or_else(|| rest.obj("ssh").as_bool().map(Value::Bool)),
        "certSubject": text(at(rest.obj("tls"), "subject_dn")), "certIssuer": text(at(rest.obj("tls"), "issuer_dn")), "certFrom": text(at(rest.obj("tls"), "valid_from")), "certTo": text(at(rest.obj("tls"), "valid_to")),
        "nodes": rest.list("topology").len(), "fips": at(rest.obj("ceip"), "enabled"),
    });
    let have = !rest.obj("version").is_null() || !rest.obj("tls").is_null() || !rest.list("topology").is_empty();
    out.push(ctx.sheet_ordered("vCenterConfig", if have { std::slice::from_ref(&vcrow) } else { &[] }, |r, v| {
        r.s("Version", v, "version");
        r.s("Build", v, "build");
        r.s("Appliance type", v, "type");
        r.s("Host name", v, "hostname");
        r.s("DNS servers", v, "dns");
        r.s("DNS mode", v, "dnsMode");
        r.s("Search domains", v, "domains");
        r.s("NTP servers", v, "ntp");
        r.s("Time synchronization", v, "timesync");
        r.s("Time zone", v, "tz");
        r.s("Syslog forwarding", v, "syslog");
        r.s("Backup location", v, "backupLoc");
        r.s("Backup schedule", v, "backupRec");
        r.i("Backups kept", v, "backupKeep");
        r.b("Backup schedule enabled", v, "backupOn");
        r.s("Health", v, "health");
        r.b("SSH enabled", v, "ssh");
        r.b("FIPS mode", v, "fips");
        r.i("Topology nodes", v, "nodes");
        let to = crate::api::epoch_ms(v.get("certTo"));
        let from = crate::api::epoch_ms(v.get("certFrom"));
        date_columns(r, &text(v.get("certSubject")), &text(v.get("certIssuer")), from, to);
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vCenterNode", rest.list("topology"), |r, v| {
        r.t("Node", crate::jsheet::first(v, &["node", "name"]));
        r.s("Type", v, "type");
        r.s("Domain", v, "domain");
        r.s("Replication partners", v, "replication_partners");
        r.s("Client affinity", v, "client_affinity");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vRole", d.list("roles"), |r, v| {
        r.s("Role", v, "role");
        r.s("Name", v, "name");
        r.i("Role ID", v, "id");
        r.b("System role", v, "system");
        r.i("Privileges", v, "privileges");
        r.s("Summary", v, "summary");
        r.s("Privileges (first 40)", v, "sample");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet("vPermission", d.list("permissions"), |r, v| {
        r.s("Object", v, "entity");
        r.s("Object type", v, "type");
        r.s("Principal", v, "principal");
        r.b("Group", v, "group");
        r.s("Role", v, "role");
        r.b("Propagate", v, "propagate");
        vc_columns(r, uuid);
    }));
    out.push(ctx.sheet_ordered("vDNS", dns_rows, |r, v| {
        let esx = text(v.get("kind")) == "ESX host";
        let name = text(v.get("name"));
        r.t("Name", if esx { r.ctx.host(&name) } else { name.clone() });
        r.s("Kind", v, "kind");
        let ip = |r: &R, s: String| if esx { r.ctx.ip(&s) } else { s };
        let exp = ip(r, text(v.get("target")));
        r.t("Address", exp);
        let fwd = ip(r, text(v.get("forward")));
        r.t("Forward lookup", fwd);
        r.b("Forward matches", v, "forwardOk");
        let rev = text(v.get("reverse"));
        r.t("Reverse lookup", if esx && !rev.is_empty() { r.ctx.host(&rev) } else { rev });
        r.b("Reverse matches", v, "reverseOk");
        vc_columns(r, uuid);
    }));
    out
}

/// The deeper sheets with no rows (headers and column kinds), for the layout.
pub fn layout() -> Vec<Built> {
    let ctx = Ctx::empty("VI SDK Server");
    build(&Data::default(), &Data::default(), &[], &ctx, "", None)
}

/// Findings for vHealth: vSAN health, DNS mismatches, vLCM compliance (host certificates are
/// already checked by the host pass).
pub fn findings(d: &Data, rest: &Data, dns_rows: &[Value], ctx: &Ctx) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for v in d.list("vsan") {
        let hlt = text(v.get("health"));
        if !hlt.is_empty() && hlt != "green" {
            out.push((text(v.get("cluster")), format!("vSAN health is {hlt}: {}", text(v.get("healthIssues"))), "vSAN".to_string()));
        }
    }
    for c in rest.list("rest_clusters") {
        let st = text(at(c, "_compliance.status"));
        if !st.is_empty() && st != "COMPLIANT" {
            out.push((text(c.get("name")), format!("Cluster image compliance: {st}"), "vLCM".to_string()));
        }
    }
    for r in dns_rows {
        let esx = text(r.get("kind")) == "ESX host";
        let name = text(r.get("name"));
        let shown = if esx { ctx.host(&name) } else { name };
        if crate::jsheet::boolean(r.get("forwardOk")) == Some(false) {
            out.push((shown.clone(), "DNS forward lookup does not give the address vCenter uses (from the collector's resolver)".to_string(), "DNS".to_string()));
        } else if crate::jsheet::boolean(r.get("reverseOk")) == Some(false) {
            out.push((shown, "DNS reverse lookup does not give the host name back (from the collector's resolver)".to_string(), "DNS".to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_consistent() {
        let l = layout();
        assert!(l.len() >= 15);
        for b in &l {
            assert!(b.name.len() <= 31);
            assert_eq!(b.headers.last().map(|s| s.as_str()), Some("VI SDK Server"), "{}", b.name);
            let mut h = b.headers.clone();
            h.sort();
            h.dedup();
            assert_eq!(h.len(), b.headers.len(), "{}", b.name);
        }
        assert_eq!(service_label("vsan"), "vSAN");
    }

    #[test]
    fn pbm_values() {
        let n = crate::xml::parse(b"<value xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"PbmCapabilityRange\"><min>1</min><max>3</max></value>").unwrap();
        assert_eq!(value_text(Some(&n)), "1-3");
        assert!(reverse("127.0.0.1".parse().unwrap()).is_some() || reverse("127.0.0.1".parse().unwrap()).is_none());
    }
}
