//! vSource, vRP, vCluster, dvSwitch, dvPort, vDatastore, vLicense rows (+ their health checks).

use crate::cell::Cell;
use crate::health::{Health, Thresholds};
use crate::hostrows::Rows;
use crate::inv::{mo_list, sort_key, Inv};
use crate::schema::Dynamic;
use crate::util::{self, mib, time};
use crate::vim::About;
use crate::xml::Node;
use std::collections::HashMap;

fn sdk(inv: &Inv) -> [Cell; 2] {
    [Cell::from(inv.server.clone()), Cell::from(inv.vc_uuid.clone())]
}

pub fn vsource(inv: &Inv, a: &About) -> Vec<Cell> {
    let mut r = vec![
        Cell::from(a.name.clone()),
        Cell::from(a.os_type.clone()),
        Cell::from(a.api_type.clone()),
        Cell::from(a.api_version.clone()),
        Cell::from(a.version.clone()),
        Cell::from(a.patch_level.clone()),
        Cell::from(a.build.clone()),
        Cell::from(a.full_name.clone()),
        Cell::from(a.license_product_name.clone()),
        Cell::from(a.license_product_version.clone()),
        Cell::from(a.product_line_id.clone()),
        Cell::from(a.vendor.clone()),
    ];
    r.extend(sdk(inv));
    r
}

fn alloc(n: Option<&Node>) -> [Cell; 6] {
    // limit, overheadLimit, reservation, level, shares, expandableReservation
    [
        Cell::int(n.and_then(|x| x.i("limit"))),
        Cell::int(n.and_then(|x| x.i("overheadLimit"))),
        Cell::int(n.and_then(|x| x.i("reservation"))),
        Cell::txt(n.and_then(|x| x.s("shares.level"))),
        Cell::int(n.and_then(|x| x.i("shares.shares"))),
        Cell::bool(n.and_then(|x| x.b("expandableReservation"))),
    ]
}

fn usage(n: Option<&Node>) -> [Cell; 6] {
    [
        Cell::int(n.and_then(|x| x.i("maxUsage"))),
        Cell::int(n.and_then(|x| x.i("overallUsage"))),
        Cell::int(n.and_then(|x| x.i("reservationUsed"))),
        Cell::int(n.and_then(|x| x.i("reservationUsedForVm"))),
        Cell::int(n.and_then(|x| x.i("unreservedForPool"))),
        Cell::int(n.and_then(|x| x.i("unreservedForVm"))),
    ]
}

pub fn vrp(inv: &Inv, d: &Dynamic) -> Rows {
    let mut pools = Vec::new();
    let mut vapps = Vec::new();
    for p in &inv.pools {
        let vms = mo_list(p.get("vm"));
        let (mut total, mut on, mut vcpu) = (0i64, 0i64, 0i64);
        for v in &vms {
            if let Some(x) = inv.vm(v) {
                total += 1;
                if x.powered_on {
                    on += 1;
                    vcpu += x.num_cpu;
                }
            }
        }
        let cfg = p.get("config");
        let rt = p.get("runtime");
        let qs = p.get("summary").and_then(|s| s.child("quickStats"));
        let mut r = vec![Cell::from(inv.name(&p.obj.id)), Cell::from(inv.pool_path(&p.obj.id))];
        r.push(Cell::txt(rt.and_then(|x| x.s("overallStatus"))));
        r.push(Cell::I(total));
        r.push(Cell::I(on));
        r.push(Cell::I(vcpu));
        let ca = alloc(cfg.and_then(|c| c.child("cpuAllocation")));
        r.extend(ca);
        r.extend(usage(rt.and_then(|x| x.child("cpu"))));
        r.push(Cell::int(p.get("summary").and_then(|s| s.i("configuredMemoryMB"))));
        r.extend(alloc(cfg.and_then(|c| c.child("memoryAllocation"))));
        r.extend(usage(rt.and_then(|x| x.child("memory"))));
        for k in [
            "overallCpuDemand",
            "overallCpuUsage",
            "staticCpuEntitlement",
            "distributedCpuEntitlement",
            "balloonedMemory",
            "compressedMemory",
            "consumedOverheadMemory",
            "distributedMemoryEntitlement",
            "guestMemoryUsage",
            "hostMemoryUsage",
            "overheadMemory",
            "privateMemory",
            "sharedMemory",
            "staticMemoryEntitlement",
            "swappedMemory",
        ] {
            r.push(Cell::int(qs.and_then(|x| x.i(k))));
        }
        r.push(Cell::from(p.obj.id.clone()));
        r.extend(inv.tag_cells(&p.obj.id, &d.rp_tags));
        r.extend(sdk(inv));
        let key = sort_key(&inv.pool_path(&p.obj.id));
        if p.obj.ty == "VirtualApp" {
            vapps.push((key, r));
        } else {
            pools.push((key, r));
        }
    }
    pools.sort_by(|a, b| a.0.cmp(&b.0));
    vapps.sort_by(|a, b| a.0.cmp(&b.0));
    pools.extend(vapps);
    // Keep the pools-then-vApps order when the caller sorts by key.
    pools.into_iter().enumerate().map(|(i, (_, r))| (format!("{i:08}"), r)).collect()
}

pub fn vcluster(inv: &Inv, d: &Dynamic, health: &mut Health) -> Rows {
    let mut rows = Vec::new();
    for c in &inv.clusters {
        let id = &c.obj.id;
        let name = inv.name(id);
        let s = c.get("summary");
        let cx = c.get("configurationEx");
        let das = cx.and_then(|x| x.child("dasConfig"));
        let drs = cx.and_then(|x| x.child("drsConfig"));
        let dpm = cx.and_then(|x| x.child("dpmConfigInfo"));
        let tm = das.and_then(|x| x.at("defaultVmSettings.vmToolsMonitoringSettings"));
        let mut r = vec![Cell::from(name.clone())];
        r.push(Cell::txt(c.s("configStatus")));
        r.push(Cell::txt(c.s("overallStatus")));
        r.push(Cell::int(s.and_then(|x| x.i("numHosts"))));
        r.push(Cell::int(s.and_then(|x| x.i("numEffectiveHosts"))));
        r.push(Cell::int(s.and_then(|x| x.i("totalCpu"))));
        r.push(Cell::int(s.and_then(|x| x.i("numCpuCores"))));
        r.push(Cell::int(s.and_then(|x| x.i("numCpuThreads"))));
        r.push(Cell::int(s.and_then(|x| x.i("effectiveCpu"))));
        r.push(Cell::int(mib(s.and_then(|x| x.i("totalMemory")))));
        r.push(Cell::int(s.and_then(|x| x.i("effectiveMemory"))));
        r.push(Cell::int(s.and_then(|x| x.i("numVmotions"))));
        r.push(Cell::bool(das.and_then(|x| x.b("enabled"))));
        r.push(Cell::int(das.and_then(|x| x.i("failoverLevel"))));
        r.push(Cell::bool(das.and_then(|x| x.b("admissionControlEnabled"))));
        r.push(Cell::txt(das.and_then(|x| x.s("hostMonitoring"))));
        r.push(Cell::txt(das.and_then(|x| x.s("hBDatastoreCandidatePolicy"))));
        r.push(Cell::txt(das.and_then(|x| x.s("defaultVmSettings.isolationResponse"))));
        r.push(Cell::txt(das.and_then(|x| x.s("defaultVmSettings.restartPriority"))));
        r.push(Cell::bool(tm.and_then(|x| x.b("clusterSettings"))));
        r.push(Cell::int(tm.and_then(|x| x.i("maxFailures"))));
        r.push(Cell::int(tm.and_then(|x| x.i("maxFailureWindow"))));
        r.push(Cell::int(tm.and_then(|x| x.i("failureInterval"))));
        r.push(Cell::int(tm.and_then(|x| x.i("minUpTime"))));
        r.push(Cell::txt(das.and_then(|x| x.s("vmMonitoring"))));
        r.push(Cell::bool(drs.and_then(|x| x.b("enabled"))));
        r.push(Cell::txt(drs.and_then(|x| x.s("defaultVmBehavior"))));
        r.push(Cell::int(drs.and_then(|x| x.i("vmotionRate"))));
        r.push(Cell::bool(dpm.and_then(|x| x.b("enabled"))));
        r.push(Cell::txt(dpm.and_then(|x| x.s("defaultDpmBehavior"))));
        r.push(Cell::int(dpm.and_then(|x| x.i("hostPowerActionRate"))));
        r.push(Cell::from(id.clone()));
        r.extend(inv.field_cells(c.get("customValue"), &d.cluster_fields, &["ClusterComputeResource"]));
        r.extend(inv.tag_cells(id, &d.cluster_tags));
        r.extend(sdk(inv));
        rows.push((sort_key(&name), r));
        if let Some(ci) = c.get("configIssue") {
            for ev in ci.children.iter() {
                if let Some(m) = ev.s("fullFormattedMessage") {
                    health.add(&name, m.to_string(), "Cluster config");
                }
            }
        }
    }
    rows
}

fn shaping(n: Option<&Node>) -> [Cell; 4] {
    // DVS shaping values are BoolPolicy/LongPolicy wrappers: <enabled><value>..</value></enabled>
    [
        Cell::bool(n.and_then(|x| x.b("enabled.value"))),
        Cell::I(n.and_then(|x| x.i("averageBandwidth.value")).map(|v| v / 1000).unwrap_or(0)),
        Cell::I(n.and_then(|x| x.i("peakBandwidth.value")).map(|v| v / 1000).unwrap_or(0)),
        Cell::I(n.and_then(|x| x.i("burstSize.value")).map(|v| v / 1024).unwrap_or(0)),
    ]
}

pub fn dvswitch(inv: &Inv, d: &Dynamic) -> Rows {
    let mut rows = Vec::new();
    for s in &inv.dvs {
        let id = &s.obj.id;
        let cfg = s.get("config");
        let sum = s.get("summary");
        let name = inv.name(id);
        let hosts: Vec<String> = cfg
            .map(|c| c.all("host").filter_map(|h| h.s("config.host")).map(|h| inv.name(h)).collect())
            .unwrap_or_default();
        let dpc = cfg.and_then(|c| c.child("defaultPortConfig"));
        let lacp: Vec<&Node> = cfg.map(|c| c.all("lacpGroupConfig").collect()).unwrap_or_default();
        let mut r = vec![Cell::from(name.clone()), Cell::from(inv.datacenter_name(id))];
        r.push(Cell::txt(cfg.and_then(|c| c.s("productInfo.name"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("productInfo.vendor"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("productInfo.version"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("description"))));
        r.push(Cell::date(time(cfg.and_then(|c| c.s("createTime")))));
        r.push(Cell::from(hosts.join(", ")));
        r.push(Cell::int(cfg.and_then(|c| c.i("maxPorts"))));
        r.push(Cell::int(cfg.and_then(|c| c.i("numPorts"))));
        r.push(Cell::I(sum.map(|x| x.all("vm").count() as i64).unwrap_or(0)));
        r.extend(shaping(dpc.and_then(|x| x.child("inShapingPolicy"))));
        r.extend(shaping(dpc.and_then(|x| x.child("outShapingPolicy"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("linkDiscoveryProtocolConfig.protocol"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("linkDiscoveryProtocolConfig.operation"))));
        r.push(Cell::from(lacp.iter().filter_map(|l| l.string("name")).collect::<Vec<_>>().join(", ")));
        r.push(Cell::from(lacp.iter().filter_map(|l| l.string("mode")).collect::<Vec<_>>().join(", ")));
        r.push(Cell::from(lacp.iter().filter_map(|l| l.string("loadbalanceAlgorithm")).collect::<Vec<_>>().join(", ")));
        r.push(Cell::int(cfg.and_then(|c| c.i("maxMtu"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("contact.contact"))));
        r.push(Cell::txt(cfg.and_then(|c| c.s("contact.name"))));
        r.push(Cell::from(id.clone()));
        r.extend(inv.tag_cells(id, &d.dvs_tags));
        r.extend(sdk(inv));
        rows.push((sort_key(&name), r));
    }
    rows
}

fn vlan_text(v: Option<&Node>) -> String {
    let Some(v) = v else { return String::new() };
    match v.ty() {
        "VmwareDistributedVirtualSwitchVlanIdSpec" => v.s("vlanId").unwrap_or("").to_string(),
        "VmwareDistributedVirtualSwitchTrunkVlanSpec" => {
            let parts: Vec<String> = v
                .all("vlanId")
                .map(|r| {
                    let (s, e) = (r.s("start").unwrap_or(""), r.s("end").unwrap_or(""));
                    if s == e { s.to_string() } else { format!("{s}-{e}") }
                })
                .collect();
            if parts.is_empty() { "trunk".into() } else { format!("trunk {}", parts.join(",")) }
        }
        "VmwareDistributedVirtualSwitchPvlanSpec" => format!("pvlan {}", v.s("pvlanId").unwrap_or("")),
        _ => v.s("vlanId").unwrap_or("").to_string(),
    }
}

pub fn dvport(inv: &Inv, d: &Dynamic) -> Rows {
    let mut rows = Vec::new();
    for p in &inv.dvpgs {
        let id = &p.obj.id;
        let cfg = p.get("config");
        let name = inv.name(id);
        let sw = cfg.and_then(|c| c.s("distributedVirtualSwitch")).map(|s| inv.name(s)).unwrap_or_default();
        let dpc = cfg.and_then(|c| c.child("defaultPortConfig"));
        let team = dpc.and_then(|x| x.child("uplinkTeamingPolicy"));
        let fc = team.and_then(|x| x.child("failureCriteria"));
        let sec = dpc.and_then(|x| x.child("securityPolicy"));
        let pol = cfg.and_then(|c| c.child("policy"));
        let uplink_pg = cfg.and_then(|c| c.b("uplink")).unwrap_or(false);
        let mut r = vec![Cell::from(name.clone()), Cell::from(sw.clone())];
        r.push(Cell::txt(cfg.and_then(|c| c.s("type"))));
        r.push(Cell::int(cfg.and_then(|c| c.i("numPorts"))));
        r.push(if uplink_pg { Cell::E } else { Cell::from(vlan_text(dpc.and_then(|x| x.child("vlan")))) });
        r.push(Cell::int(fc.and_then(|x| x.i("speed.value"))));
        r.push(Cell::bool(fc.and_then(|x| x.b("fullDuplex.value"))));
        r.push(Cell::bool(dpc.and_then(|x| x.b("blocked.value"))));
        r.push(Cell::bool(sec.and_then(|x| x.b("allowPromiscuous.value"))));
        r.push(Cell::bool(sec.and_then(|x| x.b("macChanges.value"))));
        r.push(Cell::from(join_all(team, "uplinkPortOrder.activeUplinkPort")));
        r.push(Cell::from(join_all(team, "uplinkPortOrder.standbyUplinkPort")));
        r.push(Cell::txt(team.and_then(|x| x.s("policy.value"))));
        r.push(Cell::bool(sec.and_then(|x| x.b("forgedTransmits.value"))));
        r.extend(shaping(dpc.and_then(|x| x.child("inShapingPolicy"))));
        r.extend(shaping(dpc.and_then(|x| x.child("outShapingPolicy"))));
        r.push(Cell::bool(team.and_then(|x| x.b("reversePolicy.value"))));
        r.push(Cell::bool(team.and_then(|x| x.b("notifySwitches.value"))));
        r.push(Cell::bool(team.and_then(|x| x.b("rollingOrder.value"))));
        r.push(Cell::bool(fc.and_then(|x| x.b("checkBeacon.value"))));
        r.push(Cell::bool(pol.and_then(|x| x.b("livePortMovingAllowed"))));
        r.push(Cell::bool(fc.and_then(|x| x.b("checkDuplex.value"))));
        r.push(Cell::bool(fc.and_then(|x| x.b("checkErrorPercent.value"))));
        r.push(Cell::txt(fc.and_then(|x| x.s("checkSpeed.value"))));
        r.push(Cell::int(fc.and_then(|x| x.i("percentage.value"))));
        for k in [
            "blockOverrideAllowed",
            "portConfigResetAtDisconnect",
            "shapingOverrideAllowed",
            "vendorConfigOverrideAllowed",
            "securityPolicyOverrideAllowed",
            "uplinkTeamingOverrideAllowed",
            "vlanOverrideAllowed",
        ] {
            r.push(Cell::bool(pol.and_then(|x| x.b(k))));
        }
        r.push(Cell::from(id.clone()));
        r.extend(inv.tag_cells(id, &d.dvpg_tags));
        r.extend(sdk(inv));
        rows.push((format!("{}\u{0}{}", sort_key(&sw), sort_key(&name)), r));
    }
    rows
}

fn join_all(n: Option<&Node>, path: &str) -> String {
    n.map(|x| x.at_all(path).iter().map(|v| v.text.clone()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

pub fn vdatastore(inv: &Inv, d: &Dynamic, th: &Thresholds, health: &mut Health) -> Rows {
    let mut rows = Vec::new();
    // VMs per datastore (templates excluded, as RVTools counts them).
    let mut per: HashMap<&str, (i64, i64)> = HashMap::new();
    for v in &inv.vms {
        if v.template {
            continue;
        }
        for ds in &v.datastores {
            let e = per.entry(ds.as_str()).or_default();
            e.0 += 1;
            if v.powered_on {
                e.1 += 1;
            }
        }
    }
    for ds in &inv.datastores {
        let id = &ds.obj.id;
        let name = inv.name(id);
        let s = ds.get("summary");
        let info = ds.get("info");
        let vmfs = info.and_then(|i| i.child("vmfs"));
        let nas = info.and_then(|i| i.child("nas"));
        let cap = s.and_then(|x| x.i("capacity")).unwrap_or(0);
        let free = s.and_then(|x| x.i("freeSpace")).unwrap_or(0);
        let unc = s.and_then(|x| x.i("uncommitted")).unwrap_or(0);
        let hosts: Vec<String> = ds.get("host").map(|h| h.children.iter().filter_map(|m| m.s("key")).map(|k| inv.name(k)).collect()).unwrap_or_default();
        let address = if let Some(v) = vmfs {
            v.all("extent").filter_map(|e| e.string("diskName")).collect::<Vec<_>>().join(", ")
        } else if let Some(n) = nas {
            let host = n.all("remoteHostNames").map(|x| x.text.clone()).collect::<Vec<_>>();
            let host = if host.is_empty() { n.s("remoteHost").unwrap_or("").to_string() } else { host.join(", ") };
            format!("{} {}", host, n.s("remotePath").unwrap_or("")).trim().to_string()
        } else {
            String::new()
        };
        let (total, on) = per.get(id.as_str()).copied().unwrap_or((0, 0));
        let pod = ds.get("parent").map(|p| p.text.clone()).filter(|p| inv.ty(p) == "StoragePod");
        let pod_sum = pod.as_ref().and_then(|p| inv.pods.get(p)).and_then(|o| o.get("summary"));
        let free_pct = util::pct(free as f64, cap as f64);
        let mut r = vec![Cell::from(name.clone())];
        r.push(Cell::txt(ds.s("configStatus")));
        r.push(Cell::from(address));
        r.push(Cell::bool(s.and_then(|x| x.b("accessible"))));
        r.push(Cell::txt(s.and_then(|x| x.s("type"))));
        r.push(Cell::I(total));
        r.push(Cell::I(on));
        r.push(Cell::int(mib(Some(cap))));
        r.push(Cell::int(mib(Some(cap - free + unc))));
        r.push(Cell::int(mib(Some(cap - free))));
        r.push(Cell::int(mib(Some(free))));
        r.push(Cell::int(free_pct));
        r.push(Cell::bool(ds.get("iormConfiguration").and_then(|x| x.b("enabled"))));
        r.push(Cell::int(ds.get("iormConfiguration").and_then(|x| x.i("congestionThreshold"))));
        r.push(Cell::I(hosts.len() as i64));
        r.push(Cell::from(hosts.join(", ")));
        r.push(Cell::from(pod.as_deref().map(|p| inv.name(p)).unwrap_or_default()));
        r.push(Cell::int(mib(pod_sum.and_then(|x| x.i("capacity")))));
        r.push(Cell::int(mib(pod_sum.and_then(|x| x.i("freeSpace")))));
        r.push(Cell::I(vmfs.and_then(|v| v.i("blockSizeMb")).unwrap_or(0)));
        r.push(Cell::int(vmfs.and_then(|v| v.i("maxBlocks"))));
        r.push(Cell::int(vmfs.map(|v| v.all("extent").count() as i64)));
        r.push(Cell::int(vmfs.and_then(|v| v.i("majorVersion"))));
        r.push(Cell::txt(vmfs.and_then(|v| v.s("version"))));
        r.push(Cell::bool(vmfs.and_then(|v| v.b("vmfsUpgradable"))));
        r.push(Cell::bool(s.and_then(|x| x.b("multipleHostAccess"))));
        r.push(Cell::txt(s.and_then(|x| x.s("url"))));
        r.push(Cell::from(id.clone()));
        r.extend(inv.field_cells(ds.get("customValue"), &d.datastore_fields, &["Datastore"]));
        r.extend(inv.tag_cells(id, &d.datastore_tags));
        r.extend(sdk(inv));
        rows.push((sort_key(&name), r));
        if let Some(p) = free_pct
            && p < th.ds_free_pct {
                health.add(
                    &name,
                    format!("On datastore {name} is {p}% disk space available! The threshold value is {}%", th.ds_free_pct),
                    "Datastore",
                );
            }
        if on > th.vms_per_ds {
            health.add(
                &name,
                format!("There are {on} VMs active on this datastore. The threshold value is {}", th.vms_per_ds),
                "Datastore",
            );
        }
    }
    rows
}

pub fn vlicense(inv: &Inv) -> Rows {
    let mut rows = Vec::new();
    for l in &inv.licenses {
        let name = l.s("name").unwrap_or("").to_string();
        let labels: Vec<String> = l.all("labels").map(|x| format!("{}={}", x.s("key").unwrap_or(""), x.s("value").unwrap_or(""))).collect();
        let props: Vec<&Node> = l.all("properties").collect();
        let prop = |k: &str| props.iter().find(|p| p.s("key") == Some(k)).and_then(|p| p.child("value"));
        let expiration = prop("expirationDate").map(|v| v.text.clone()).filter(|s| !s.is_empty());
        let features: Vec<String> = props
            .iter()
            .filter(|p| p.s("key") == Some("feature"))
            .filter_map(|p| p.child("value").and_then(|v| v.s("value")).map(|s| s.to_string()))
            .collect();
        let mut r = vec![Cell::from(name.clone())];
        r.push(Cell::txt(l.s("licenseKey")));
        r.push(Cell::from(labels.join(", ")));
        r.push(Cell::txt(l.s("costUnit")));
        r.push(Cell::int(l.i("total")));
        r.push(Cell::int(l.i("used")));
        r.push(match expiration.as_deref().and_then(|e| time(Some(e))) {
            Some(d) => Cell::s(d.format("%Y/%m/%d %H:%M:%S").to_string()),
            None => Cell::s("Never"),
        });
        r.push(Cell::from(features.join(", ")));
        r.extend(sdk(inv));
        rows.push((sort_key(&name), r));
    }
    rows
}
