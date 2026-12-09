//! The Cloud Director workbook: provider sheets, tenant sheets, vcdHealth and vcdMetaData.
//!
//! Each sheet is one closure that reads an item (a JSON object) column by column through `R`;
//! the same closure run on `null` gives the headers, so headers and values cannot drift apart.
//! Every sheet ends with `VCD Server`, the Cloud Director the row comes from.

use super::fetch::Data;
use super::uuid_of;
use crate::anon::Anon;
use crate::cell::Cell;
use crate::writer::SheetDef;
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct Ctx<'a> {
    pub anon: Option<&'a Anon>,
    /// host:port of the Cloud Director.
    pub server: String,
    /// API version used.
    pub version: String,
}

impl Ctx<'_> {
    fn vm(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.vm(n),
            _ => n.to_string(),
        }
    }
    fn host(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.host(n),
            _ => n.to_string(),
        }
    }
    fn ip(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.ip_list(n),
            _ => n.to_string(),
        }
    }
}

pub struct Built {
    pub name: &'static str,
    pub headers: Vec<String>,
    pub dates: Vec<bool>,
    pub rows: Vec<Vec<Cell>>,
}

impl Built {
    pub fn def(&self) -> SheetDef {
        SheetDef { name: self.name.to_string(), headers: self.headers.clone(), dates: self.dates.clone() }
    }
}

// ---------------------------------------------------------------- JSON access

/// Dotted path into a JSON value; a numeric segment indexes an array.
pub fn at<'v>(v: &'v Value, path: &str) -> Option<&'v Value> {
    let mut cur = v;
    for seg in path.split('.') {
        cur = match cur {
            Value::Object(m) => m.get(seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    if cur.is_null() { None } else { Some(cur) }
}

/// Text of a value: strings, numbers, booleans; arrays of those (or of named objects) joined;
/// an object's `name`.
pub fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(a)) => a.iter().map(|x| text(Some(x))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        Some(Value::Object(o)) => o.get("name").map(|n| text(Some(n))).unwrap_or_default(),
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn int(v: Option<&Value>) -> Option<i64> {
    num(v).map(|f| f.round() as i64)
}

fn boolean(v: Option<&Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => crate::util::truthy(s),
        Value::Number(n) => n.as_i64().map(|x| x != 0),
        _ => None,
    }
}

fn arr<'v>(v: &'v Value, path: &str) -> Vec<&'v Value> {
    match at(v, path) {
        Some(Value::Array(a)) => a.iter().collect(),
        _ => Vec::new(),
    }
}

fn join<F: Fn(&Value) -> String>(v: &Value, path: &str, f: F) -> String {
    arr(v, path).into_iter().map(f).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

fn first(v: &Value, paths: &[&str]) -> String {
    paths.iter().map(|p| text(at(v, p))).find(|s| !s.is_empty()).unwrap_or_default()
}

// ---------------------------------------------------------------- row builder

pub struct R<'a> {
    hdr: bool,
    heads: Vec<(String, bool)>,
    cells: Vec<Cell>,
    pub ctx: &'a Ctx<'a>,
}

impl<'a> R<'a> {
    fn put(&mut self, h: &str, date: bool, c: Cell) {
        if self.hdr {
            self.heads.push((h.to_string(), date));
        } else {
            self.cells.push(c);
        }
    }
    /// Text at a path.
    fn s(&mut self, h: &str, v: &Value, path: &str) {
        let t = text(at(v, path));
        self.put(h, false, Cell::txt(Some(&t)));
    }
    /// Computed text.
    fn t(&mut self, h: &str, t: impl AsRef<str>) {
        self.put(h, false, Cell::txt(Some(t.as_ref())));
    }
    fn i(&mut self, h: &str, v: &Value, path: &str) {
        self.put(h, false, Cell::int(int(at(v, path))));
    }
    fn n(&mut self, h: &str, x: Option<i64>) {
        self.put(h, false, Cell::int(x));
    }
    fn f(&mut self, h: &str, x: Option<f64>) {
        self.put(h, false, x.map(|f| Cell::F((f * 10.0).round() / 10.0)).unwrap_or(Cell::E));
    }
    fn b(&mut self, h: &str, v: &Value, path: &str) {
        self.put(h, false, Cell::bool(boolean(at(v, path))));
    }
    fn bv(&mut self, h: &str, x: Option<bool>) {
        self.put(h, false, Cell::bool(x));
    }
    fn d(&mut self, h: &str, v: &Value, path: &str) {
        let s = text(at(v, path));
        self.put(h, true, Cell::date(crate::util::time(Some(s.as_str()))));
    }
}

fn sheet<F: Fn(&mut R, &Value)>(name: &'static str, items: &[Value], ctx: &Ctx, f: F) -> Built {
    sheet_with(name, items, ctx, true, f)
}

/// `sorted` = false keeps the order of `items` (rules are evaluated in that order).
fn sheet_with<F: Fn(&mut R, &Value)>(name: &'static str, items: &[Value], ctx: &Ctx, sorted: bool, f: F) -> Built {
    let mut h = R { hdr: true, heads: Vec::new(), cells: Vec::new(), ctx };
    f(&mut h, &Value::Null);
    h.put("VCD Server", false, Cell::E);
    let mut rows: Vec<Vec<Cell>> = items
        .iter()
        .map(|it| {
            let mut r = R { hdr: false, heads: Vec::new(), cells: Vec::new(), ctx };
            f(&mut r, it);
            r.cells.push(Cell::s(ctx.server.clone()));
            debug_assert_eq!(r.cells.len(), h.heads.len(), "{name}");
            r.cells
        })
        .collect();
    let key = |r: &Vec<Cell>| -> (String, String, String) {
        let t = |i: usize| r.get(i).map(|c| c.to_csv().to_lowercase()).unwrap_or_default();
        (t(0), t(1), t(2))
    };
    if sorted {
        rows.sort_by_key(key);
    }
    Built { name, headers: h.heads.iter().map(|x| x.0.clone()).collect(), dates: h.heads.iter().map(|x| x.1).collect(), rows }
}

// ---------------------------------------------------------------- helpers

/// uuid -> name for hrefs and ids of the objects the records point at.
struct Names(HashMap<String, String>);

impl Names {
    fn of(&self, href: &str) -> String {
        if href.is_empty() {
            return String::new();
        }
        self.0.get(&uuid_of(href)).cloned().unwrap_or_default()
    }
}

fn names(d: &Data) -> Names {
    let mut m = HashMap::new();
    for list in [&d.vcenters, &d.pvdcs, &d.org_vdcs, &d.orgs, &d.catalogs, &d.vapps, &d.vdc_groups] {
        for x in list.iter() {
            let n = text(x.get("name"));
            for k in ["href", "id"] {
                let h = text(x.get(k));
                if !h.is_empty() && !n.is_empty() {
                    m.insert(uuid_of(&h), n.clone());
                }
            }
        }
    }
    Names(m)
}

fn subnets(v: &Value, path: &str) -> String {
    join(v, path, |s| {
        let g = text(s.get("gateway"));
        let p = text(s.get("prefixLength"));
        if g.is_empty() { String::new() } else if p.is_empty() { g } else { format!("{g}/{p}") }
    })
}

fn ranges(v: &Value, path: &str, a: &str, b: &str) -> String {
    join(v, path, |r| {
        let (x, y) = (text(r.get(a)), text(r.get(b)));
        if y.is_empty() || x == y { x } else { format!("{x}-{y}") }
    })
}

fn ip_ranges(v: &Value, subnets_path: &str) -> String {
    arr(v, subnets_path)
        .into_iter()
        .map(|s| ranges(s, "ipRanges.values", "startAddress", "endAddress"))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn sum_ints(v: &Value, path: &str, k: &str) -> Option<i64> {
    let xs: Vec<i64> = arr(v, path).into_iter().filter_map(|x| int(x.get(k))).collect();
    if xs.is_empty() { None } else { Some(xs.iter().sum()) }
}

fn pct(part: Option<i64>, whole: Option<i64>) -> Option<f64> {
    match (part, whole) {
        (Some(p), Some(w)) if w > 0 => Some(p as f64 * 100.0 / w as f64),
        _ => None,
    }
}

fn mib_of_bytes(v: Option<i64>) -> Option<i64> {
    v.map(|b| b / 1_048_576)
}

fn allocation(m: &str) -> &str {
    match m {
        "AllocationVApp" => "Pay-As-You-Go",
        "AllocationPool" => "Allocation pool",
        "ReservationPool" => "Reservation pool",
        "Flex" => "Flex",
        other => other,
    }
}

fn controller(code: &str) -> &str {
    match code {
        "1" => "IDE",
        "2" => "BusLogic",
        "3" => "LSI Logic Parallel",
        "4" => "LSI Logic SAS",
        "5" => "VMware Paravirtual",
        "6" => "SATA",
        "7" => "NVMe",
        other => other,
    }
}

/// The OVF/VCD section of a VM by type (`NetworkConnectionSectionType`, …).
fn section<'v>(vm: &'v Value, ty: &str) -> Option<&'v Value> {
    arr(vm, "section").into_iter().find(|s| text(s.get("_type")) == ty)
}

fn fw_names(v: &Value, path: &str) -> String {
    let t = join(v, path, |x| text(x.get("name")));
    if t.is_empty() { "Any".into() } else { t }
}

/// (subject CN-ish text, issuer, not before, not after, days left) of a PEM certificate.
fn cert_info(pem: &str) -> Option<(String, String, i64, i64)> {
    use rustls::pki_types::pem::PemObject;
    let der = rustls::pki_types::CertificateDer::from_pem_slice(pem.as_bytes()).ok()?;
    let (_, c) = x509_parser::parse_x509_certificate(&der).ok()?;
    Some((c.subject().to_string(), c.issuer().to_string(), c.validity().not_before.timestamp(), c.validity().not_after.timestamp()))
}

fn ts_cell(ts: i64) -> Cell {
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp(ts, 0).map(|d| d.to_rfc3339());
    Cell::date(crate::util::time(dt.as_deref()))
}

// ---------------------------------------------------------------- the workbook

/// Sheet names and headers of the Cloud Director workbook (`layout --source vcd`).
pub fn layout() -> Vec<(&'static str, Vec<String>)> {
    let ctx = Ctx { anon: None, server: String::new(), version: String::new() };
    build(&Data::default(), &ctx).into_iter().map(|b| (b.name, b.headers)).collect()
}

pub fn build(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let nm = names(d);
    let mut out = Vec::new();

    // ---------------- provider
    let powered_on = d.vms.iter().filter(|v| text(v.get("status")) == "POWERED_ON").count();
    let site = json!({
        "site": text(at(&d.session, "site.name")),
        "version": d.product_version(),
        "cells": d.cells.len(), "vcenters": d.vcenters.len(), "nsx": d.nsx.len(), "pvdcs": d.pvdcs.len(),
        "orgs": d.orgs.len(), "vdcs": d.org_vdcs.len(), "edges": d.edges.len(), "nets": d.org_nets.len(),
        "vapps": d.vapps.len(), "vms": d.vms.len(), "on": powered_on,
        "user": format!("{}@System", text(at(&d.session, "user.name"))),
    });
    out.push(sheet("vcdSite", &[site], ctx, |r, v| {
        r.s("Site", v, "site");
        r.s("Cloud Director version", v, "version");
        r.t("API version", r.ctx.version.clone());
        r.i("Cells", v, "cells");
        r.i("vCenters", v, "vcenters");
        r.i("NSX Managers", v, "nsx");
        r.i("Provider VDCs", v, "pvdcs");
        r.i("Organizations", v, "orgs");
        r.i("Org VDCs", v, "vdcs");
        r.i("Edge gateways", v, "edges");
        r.i("Org VDC networks", v, "nets");
        r.i("vApps", v, "vapps");
        r.i("VMs", v, "vms");
        r.i("Powered-on VMs", v, "on");
        r.s("Collected as", v, "user");
    }));
    out.push(sheet("vcdCell", &d.cells, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Primary IP", v, "primaryIp");
        r.b("Active", v, "isActive");
        r.s("Version", v, "version");
        r.d("Build date", v, "buildDate");
    }));
    out.push(sheet("vcdVCenter", &d.vcenters, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("URL", v, "url");
        r.s("Version", v, "vcVersion");
        r.b("Enabled", v, "isEnabled");
        r.s("Status", v, "status");
        r.s("Listener state", v, "listenerState");
        r.s("Cluster health", v, "clusterHealthStatus");
        r.b("Supported", v, "isSupported");
        r.b("Busy", v, "isBusy");
        r.b("Tenant scoped", v, "isTenantScoped");
        r.b("Provider scoped", v, "isProviderScoped");
        r.i("Clusters", v, "clustersCount");
        r.i("VMs", v, "totalVmCount");
        r.i("Powered-on VMs", v, "poweredOnVmCount");
        r.i("CPU total MHz", v, "totalCpuMhz");
        r.i("CPU reserved MHz", v, "reservedCpuMhz");
        r.i("Memory total MiB", v, "totalMemMb");
        r.i("Memory reserved MiB", v, "reservedMemMb");
        r.i("Disk MiB", v, "diskSizeMb");
        r.i("Disk free MiB", v, "diskFreeMb");
        r.i("Disk uncommitted MiB", v, "diskUncommittedMb");
        r.s("NSX-V Manager", v, "vsmIP");
        r.b("Proxy", v, "hasProxy");
        r.s("UUID", v, "uuid");
    }));
    out.push(sheet("vcdNsxManager", &d.nsx, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("URL", v, "url");
        r.s("Deployment type", v, "deploymentType");
        r.s("Network provider scope", v, "networkProviderScope");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&first(v, &["id", "href"])));
    }));
    out.push(sheet("vcdProviderVdc", &d.pvdcs, ctx, |r, v| {
        r.s("Name", v, "name");
        r.b("Enabled", v, "isEnabled");
        r.s("Status", v, "status");
        r.s("vCenter", v, "vcName");
        r.i("CPU allocation MHz", v, "cpuAllocationMhz");
        r.i("CPU limit MHz", v, "cpuLimitMhz");
        r.i("CPU used MHz", v, "cpuUsedMhz");
        r.i("Memory allocation MiB", v, "memoryAllocationMB");
        r.i("Memory limit MiB", v, "memoryLimitMB");
        r.i("Memory used MiB", v, "memoryUsedMB");
        r.i("Storage allocation MiB", v, "storageAllocationMB");
        r.i("Storage limit MiB", v, "storageLimitMB");
        r.i("Storage used MiB", v, "storageUsedMB");
        r.i("Datastores", v, "numberOfDatastores");
        r.i("Storage policies", v, "numberOfStorageProfiles");
        r.i("Resource pools", v, "numberOfResourcePools");
        r.i("Org VDCs", v, "numberOfVdcs");
        r.s("Network provider", v, "networkProviderType");
        r.s("Compute provider scope", v, "computeProviderScope");
        r.b("Kubernetes enabled", v, "isKubernetesEnabled");
        r.b("GPU enabled", v, "isGpuEnabled");
        r.t("Id", uuid_of(&text(v.get("href"))));
    }));
    out.push(sheet("vcdPvdcStoragePolicy", &d.pvdc_sp, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Provider VDC", nm.of(&text(v.get("providerVdc"))));
        r.b("Enabled", v, "isEnabled");
        r.i("Total MiB", v, "storageTotalMB");
        r.i("Used MiB", v, "storageUsedMB");
        r.i("Allocated MiB", v, "storageAllocatedMB");
        r.i("Provisioned MiB", v, "storageProvisionedMB");
        r.i("Requested MiB", v, "storageRequestedMB");
        r.b("IOPS limiting", v, "iopsLimitingEnabled");
        r.i("IOPS capacity", v, "iopsCapacity");
        r.i("IOPS allocated", v, "iopsAllocated");
        r.t("vCenter", nm.of(&text(v.get("vc"))));
        r.s("Storage policy MoRef", v, "storageProfileMoref");
    }));
    out.push(sheet("vcdHost", &d.hosts, ctx, |r, v| {
        let n = text(v.get("name"));
        r.t("Name", r.ctx.host(&n));
        r.s("vCenter", v, "vcName");
        r.s("Version", v, "osVersion");
        r.s("Connection state", v, "connectionState");
        r.b("Maintenance mode", v, "isInMaintenanceMode");
        r.b("Supported", v, "isSupported");
        r.b("Hung", v, "isHung");
        r.b("Busy", v, "isBusy");
        r.i("VMs", v, "numberOfVMs");
        r.i("State", v, "state");
    }));
    out.push(sheet("vcdDatastore", &d.datastores, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("vCenter", v, "vcName");
        r.s("Type", v, "datastoreType");
        r.b("Enabled", v, "isEnabled");
        r.i("Capacity MiB", v, "storageMB");
        r.i("Used MiB", v, "storageUsedMB");
        let cap = int(v.get("storageMB"));
        let used = int(v.get("storageUsedMB"));
        r.f("Free %", match (cap, used) {
            (Some(c), Some(u)) if c > 0 => Some((c - u) as f64 * 100.0 / c as f64),
            _ => None,
        });
        r.i("Provisioned MiB", v, "provisionedStorageMB");
        r.i("Requested MiB", v, "requestedStorageMB");
        r.i("Provider VDCs", v, "numberOfProviderVdcs");
        r.b("Datastore cluster", v, "datastoreCluster");
        r.i("IOPS capacity", v, "iopsCapacity");
        r.i("IOPS allocated", v, "iopsAllocated");
        r.s("MoRef", v, "moref");
    }));
    out.push(sheet("vcdNetworkPool", &d.net_pools, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Type", v, "poolType");
        r.s("Status", v, "status");
        r.b("Promiscuous mode", v, "promiscuousMode");
        r.i("Backings total", v, "totalBackingsCount");
        r.i("Backings used", v, "usedBackingsCount");
        r.s("Transport zone", v, "backing.transportZoneRef.name");
        r.s("Network provider", v, "backing.providerRef.name");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdExternalNetwork", &d.ext_nets, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Backing type", v, "networkBackings.values.0.backingType");
        r.s("Backing", v, "networkBackings.values.0.name");
        r.s("Network provider", v, "networkBackings.values.0.networkProvider.name");
        r.t("Gateway CIDR", subnets(v, "subnets.values"));
        r.t("IP ranges", ip_ranges(v, "subnets.values"));
        r.t("DNS", join(v, "subnets.values", |s| [text(s.get("dnsServer1")), text(s.get("dnsServer2"))].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")));
        r.i("Total IPs", v, "totalIpCount");
        r.i("Used IPs", v, "usedIpCount");
        r.s("Dedicated organization", v, "dedicatedOrg.name");
        r.s("Dedicated edge gateway", v, "dedicatedEdgeGateway.name");
        r.b("Using IP Spaces", v, "usingIpSpace");
        r.s("Status", v, "status");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdIpSpace", &d.ip_spaces, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Type", v, "type");
        r.s("Organization", v, "orgRef.name");
        r.s("Internal scopes", v, "ipSpaceInternalScope");
        r.s("External scope", v, "ipSpaceExternalScope");
        r.t("IP ranges", ranges(v, "ipSpaceRanges.ipRanges", "startIpAddress", "endIpAddress"));
        r.i("Default floating IP quota", v, "ipSpaceRanges.defaultFloatingIPQuota");
        r.t("Prefixes", arr(v, "ipSpacePrefixes").into_iter().map(|p| join(p, "ipPrefixSequence", |q| format!("{}/{}", text(q.get("startingPrefixIpAddress")), text(q.get("prefixLength"))))).collect::<Vec<_>>().join(", "));
        r.i("Floating IPs total", v, "utilization.floatingIPs.totalCount");
        r.i("Floating IPs allocated", v, "utilization.floatingIPs.allocatedCount");
        r.i("Floating IPs used", v, "utilization.floatingIPs.usedCount");
        r.i("Prefixes total", v, "utilization.ipPrefixes.totalCount");
        r.i("Prefixes allocated", v, "utilization.ipPrefixes.allocatedCount");
        r.b("Route advertisement", v, "routeAdvertisementEnabled");
        r.s("Status", v, "status");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdEdgeCluster", &d.edge_clusters, ctx, |r, v| {
        r.s("Name", v, "name");
        r.i("Nodes", v, "nodeCount");
        r.i("Organizations", v, "orgCount");
        r.i("Edge gateways", v, "edgeGatewayCount");
        r.f("Average CPU %", num(v.get("averageCpuUsagePercentage")));
        r.f("Average memory %", num(v.get("averageMemoryUsagePercentage")));
        r.s("Deployment type", v, "deploymentType");
        r.s("Node type", v, "nodeType");
        r.t("NSX Manager", first(v, &["edgeClusterBacking.provider.name", "backing.provider.name", "backing.networkProvider.name"]));
        r.t("Backing id", first(v, &["edgeClusterBacking.backingId", "backing.backingId"]));
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdComputePolicy", &d.compute_policies, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Type", v, "policyType");
        r.b("Sizing only", v, "isSizingOnly");
        r.i("vCPUs", v, "cpuCount");
        r.i("Cores per socket", v, "coresPerSocket");
        r.i("CPU speed MHz", v, "cpuSpeed");
        r.i("Memory MiB", v, "memory");
        r.f("CPU reservation", num(v.get("cpuReservationGuarantee")));
        r.f("Memory reservation", num(v.get("memoryReservationGuarantee")));
        r.i("CPU limit MHz", v, "cpuLimit");
        r.i("Memory limit MiB", v, "memoryLimit");
        r.i("CPU shares", v, "cpuShares");
        r.i("Memory shares", v, "memoryShares");
        r.b("vGPU", v, "isVgpuPolicy");
        r.t("vGPU profiles", join(v, "vgpuProfiles", |p| text(p.get("name"))));
        r.s("Provider VDC policy", v, "pvdcComputePolicy.name");
        r.b("Auto-generated", v, "isAutoGenerated");
        r.i("Org VDCs", v, "_vdcCount");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdGlobalRole", &d.global_roles, ctx, |r, v| {
        r.s("Name", v, "name");
        r.b("Read only", v, "readOnly");
        r.b("Published to all", v, "publishAll");
        r.s("Tenants", v, "_tenants");
        r.s("Bundle key", v, "bundleKey");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdRightsBundle", &d.rights_bundles, ctx, |r, v| {
        r.s("Name", v, "name");
        r.b("Read only", v, "readOnly");
        r.b("Published to all", v, "publishAll");
        r.s("Tenants", v, "_tenants");
        r.s("Bundle key", v, "bundleKey");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdCertificate", &d.certs, ctx, |r, v| {
        let info = cert_info(&text(v.get("certificate")));
        r.s("Alias", v, "alias");
        r.t("Subject", info.as_ref().map(|x| x.0.clone()).unwrap_or_default());
        r.t("Issuer", info.as_ref().map(|x| x.1.clone()).unwrap_or_default());
        r.put("Valid from", true, info.as_ref().map(|x| ts_cell(x.2)).unwrap_or(Cell::E));
        r.put("Valid until", true, info.as_ref().map(|x| ts_cell(x.3)).unwrap_or(Cell::E));
        r.n("Days left", info.as_ref().map(|x| (x.3 - chrono::Utc::now().timestamp()).div_euclid(86_400)));
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdPlugin", &d.plugins, ctx, |r, v| {
        r.s("Name", v, "pluginName");
        r.s("Vendor", v, "vendor");
        r.s("Version", v, "version");
        r.b("Enabled", v, "enabled");
        r.b("Provider scoped", v, "provider_scoped");
        r.b("Tenant scoped", v, "tenant_scoped");
        r.s("Status", v, "plugin_status");
        r.s("License", v, "license");
        r.s("Description", v, "description");
    }));
    out.push(sheet_with("vcdSettings", &d.settings, ctx, false, |r, v| {
        r.s("Area", v, "area");
        r.s("Setting", v, "setting");
        r.s("Value", v, "value");
    }));

    // ---------------- tenants
    let vdc_org: HashMap<String, String> = d.org_vdcs.iter().map(|x| (uuid_of(&text(x.get("href"))), text(x.get("orgName")))).collect();
    let default_policy: HashMap<String, String> =
        d.org_vdcs.iter().map(|x| (uuid_of(&text(x.get("href"))), uuid_of(&text(at(x, "_admin.defaultComputePolicy.id"))))).collect();
    out.push(sheet("vcdOrg", &d.orgs, ctx, |r, v| {
        let g = "_admin.settings.orgGeneralSettings";
        let l = "_admin.settings.vAppLeaseSettings";
        r.s("Name", v, "name");
        r.s("Display name", v, "displayName");
        r.b("Enabled", v, "isEnabled");
        r.i("Org VDCs", v, "orgVdcCount");
        r.i("Catalogs", v, "catalogCount");
        r.i("vApps", v, "vappCount");
        r.i("Running VMs", v, "runningVMCount");
        r.i("Users", v, "userCount");
        r.i("Named disks", v, "diskCount");
        r.b("Can manage orgs", v, "canManageOrgs");
        r.b("Can publish", v, "canPublish");
        r.s("Managed by", v, "managedBy.name");
        r.b("Classic tenant", v, "isClassicTenant");
        r.i("Deployed VM quota", v, &format!("{g}.deployedVMQuota"));
        r.i("Stored VM quota", v, &format!("{g}.storedVmQuota"));
        r.b("Can publish catalogs", v, &format!("{g}.canPublishCatalogs"));
        r.b("Can publish externally", v, &format!("{g}.canPublishExternally"));
        r.b("Can subscribe", v, &format!("{g}.canSubscribe"));
        r.i("vApp runtime lease (s)", v, &format!("{l}.deploymentLeaseSeconds"));
        r.i("vApp storage lease (s)", v, &format!("{l}.storageLeaseSeconds"));
        r.b("Power off at runtime lease expiry", v, &format!("{l}.powerOffOnRuntimeLeaseExpiration"));
        r.b("Delete at storage lease expiry", v, &format!("{l}.deleteOnStorageLeaseExpiration"));
        r.i("Template storage lease (s)", v, "_admin.settings.vAppTemplateLeaseSettings.storageLeaseSeconds");
        r.s("LDAP mode", v, "_admin.settings.orgLdapSettings.orgLdapMode");
        r.b("Account lockout", v, "_admin.settings.orgPasswordPolicySettings.accountLockoutEnabled");
        r.i("Invalid logins before lockout", v, "_admin.settings.orgPasswordPolicySettings.invalidLoginsBeforeLockout");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("id"))));
    }));
    out.push(sheet_with("vcdOrgSettings", &d.org_settings, ctx, false, |r, v| {
        r.s("Organization", v, "org");
        r.s("Area", v, "area");
        r.s("Setting", v, "setting");
        r.s("Value", v, "value");
    }));
    out.push(sheet("vcdOrgVdc", &d.org_vdcs, ctx, |r, v| {
        let a = "_admin";
        r.s("Name", v, "name");
        r.s("Organization", v, "orgName");
        r.b("Enabled", v, "isEnabled");
        r.s("Status", v, "status");
        let model = first(v, &["_admin.allocationModel", "allocationModel"]);
        r.t("Allocation model", allocation(&model));
        r.s("Provider VDC", v, "providerVdcName");
        r.s("vCenter", v, "vcName");
        r.t("Network pool", first(v, &["_admin.networkPoolReference.name", "networkPool"]));
        r.s("Network provider", v, "networkProviderType");
        r.i("CPU allocation MHz", v, "cpuAllocationMhz");
        r.i("CPU limit MHz", v, "cpuLimitMhz");
        r.i("CPU reserved MHz", v, &format!("{a}.computeCapacity.cpu.reserved"));
        r.i("CPU used MHz", v, "cpuUsedMhz");
        r.f("CPU guaranteed %", num(at(v, "_admin.resourceGuaranteedCpu")).map(|x| x * 100.0));
        r.n("vCPU speed MHz", int(at(v, "_admin.vCpuInMhz2")).or_else(|| int(at(v, "_admin.vCpuInMhz"))));
        r.i("Memory allocation MiB", v, "memoryAllocationMB");
        r.i("Memory limit MiB", v, "memoryLimitMB");
        r.i("Memory reserved MiB", v, &format!("{a}.computeCapacity.memory.reserved"));
        r.i("Memory used MiB", v, "memoryUsedMB");
        r.f("Memory guaranteed %", num(at(v, "_admin.resourceGuaranteedMemory")).map(|x| x * 100.0));
        r.i("Storage limit MiB", v, "storageLimitMB");
        r.i("Storage used MiB", v, "storageUsedMB");
        r.b("Thin provisioning", v, "isThinProvisioned");
        r.b("Fast provisioning", v, "isFastProvisioned");
        r.b("Elastic", v, &format!("{a}.isElastic"));
        r.b("Include memory overhead", v, &format!("{a}.includeMemoryOverhead"));
        r.i("VM quota", v, &format!("{a}.vmQuota"));
        r.i("NIC quota", v, &format!("{a}.nicQuota"));
        r.i("Network quota", v, &format!("{a}.networkQuota"));
        r.i("Networks", v, "usedNetworksInVdc");
        r.i("vApps", v, "numberOfVApps");
        r.i("VMs", v, "numberOfVMs");
        r.i("Running VMs", v, "numberOfRunningVMs");
        r.i("Templates", v, "numberOfVAppTemplates");
        r.i("Media", v, "numberOfMedia");
        r.i("Named disks", v, "numberOfDisks");
        r.i("Storage policies", v, "numberOfStorageProfiles");
        r.s("Default VM policy", v, &format!("{a}.defaultComputePolicy.name"));
        r.b("vGPU enabled", v, "isVgpuEnabled");
        r.i("Kubernetes policies", v, "numberOfKubernetesPolicies");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("href"))));
    }));
    out.push(sheet("vcdVdcStoragePolicy", &d.vdc_sp, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Org VDC", v, "vdcName");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.b("Enabled", v, "isEnabled");
        r.b("Default", v, "isDefaultStorageProfile");
        r.i("Limit MiB", v, "storageLimitMB");
        r.i("Used MiB", v, "storageUsedMB");
        r.f("Used %", pct(int(v.get("storageUsedMB")), int(v.get("storageLimitMB"))));
        r.i("IOPS limit", v, "iopsLimit");
        r.i("IOPS allocated", v, "iopsAllocated");
        r.b("Disk IOPS enabled", v, "diskIopsEnabled");
        r.t("vCenter", nm.of(&text(v.get("vc"))));
        r.s("Storage policy MoRef", v, "storageProfileMoref");
    }));
    out.push(sheet("vcdVdcComputePolicy", &d.vdc_policies, ctx, |r, v| {
        let vdc = uuid_of(&text(at(v, "vdc.id")));
        r.s("VM policy", v, "policy.name");
        r.s("Type", v, "policy.policyType");
        r.b("Sizing only", v, "policy.isSizingOnly");
        r.s("Org VDC", v, "vdc.name");
        r.t("Organization", vdc_org.get(&vdc).cloned().unwrap_or_default());
        let pid = uuid_of(&text(at(v, "policy.id")));
        r.bv("Default", if vdc.is_empty() { None } else { Some(default_policy.get(&vdc).is_some_and(|d| !d.is_empty() && *d == pid)) });
    }));
    out.push(sheet("vcdVdcGroup", &d.vdc_groups, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("orgId"))));
        r.s("Type", v, "type");
        r.s("Status", v, "status");
        r.b("Distributed firewall", v, "dfwEnabled");
        r.b("Local egress", v, "localEgress");
        r.b("Universal networking", v, "universalNetworkingEnabled");
        r.s("Network provider", v, "networkProviderType");
        r.t("Org VDCs", join(v, "participatingOrgVdcs", |p| text(at(p, "vdcRef.name"))));
        r.n("Org VDC count", (!v.is_null()).then_some(arr(v, "participatingOrgVdcs").len() as i64));
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdEdgeGateway", &d.edges, ctx, |r, v| {
        let up = "edgeGatewayUplinks.0";
        r.s("Name", v, "name");
        r.s("Organization", v, "orgRef.name");
        r.t("Owner", first(v, &["ownerRef.name", "orgVdc.name"]));
        let oid = first(v, &["ownerRef.id", "orgVdc.id"]);
        r.t("Owner type", if oid.contains("vdcGroup") { "VDC group" } else if oid.is_empty() { "" } else { "Org VDC" });
        r.s("Status", v, "status");
        r.s("Uplink", v, &format!("{up}.uplinkName"));
        r.n("Uplinks", (!v.is_null()).then_some(arr(v, "edgeGatewayUplinks").len() as i64));
        r.s("Primary IP", v, &format!("{up}.subnets.values.0.primaryIp"));
        r.t("Gateway CIDR", arr(v, "edgeGatewayUplinks").into_iter().map(|u| subnets(u, "subnets.values")).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "));
        r.n("Allocated IPs", arr(v, "edgeGatewayUplinks").into_iter().filter_map(|u| sum_ints(u, "subnets.values", "totalIpCount")).reduce(|a, b| a + b));
        r.n("Used IPs", arr(v, "edgeGatewayUplinks").into_iter().filter_map(|u| sum_ints(u, "subnets.values", "usedIpCount")).reduce(|a, b| a + b));
        r.b("Using IP Spaces", v, &format!("{up}.usingIpSpace"));
        r.b("Dedicated uplink", v, &format!("{up}.dedicated"));
        r.b("Distributed routing", v, "distributedRoutingEnabled");
        r.s("Edge cluster", v, "edgeClusterConfig.primaryEdgeCluster.edgeClusterRef.name");
        r.s("NSX Manager", v, "gatewayBacking.networkProvider.name");
        r.s("Backing id", v, "gatewayBacking.backingId");
        r.i("Org VDC networks", v, "orgVdcNetworkCount");
        r.i("NAT rules", v, "_natCount");
        r.i("Firewall rules", v, "_fwCount");
        r.i("IPsec tunnels", v, "_ipsecCount");
        r.b("BGP", v, "_bgp.enabled");
        r.s("Local AS", v, "_bgp.localASNumber");
        r.i("BGP neighbors", v, "_bgpNeighbors");
        r.b("DNS forwarder", v, "_dns.enabled");
        r.b("DHCP forwarder", v, "_dhcp.enabled");
        r.b("Load balancer", v, "_lb.enabled");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("id"))));
    }));
    out.push(sheet_with("vcdNatRule", &d.nat, ctx, false, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Name", v, "rule.name");
        r.t("Type", first(v, &["rule.type", "rule.ruleType"]));
        r.b("Enabled", v, "rule.enabled");
        r.s("External addresses", v, "rule.externalAddresses");
        r.s("Internal addresses", v, "rule.internalAddresses");
        r.s("External port", v, "rule.dnatExternalPort");
        r.s("Internal port", v, "rule.internalPort");
        r.s("Application", v, "rule.applicationPortProfile.name");
        r.s("SNAT destination", v, "rule.snatDestinationAddresses");
        r.s("Firewall match", v, "rule.firewallMatch");
        r.i("Priority", v, "rule.priority");
        r.b("Logging", v, "rule.logging");
        r.b("System rule", v, "rule.systemRule");
        r.s("Applied to", v, "rule.appliedTo.name");
        r.s("Description", v, "rule.description");
    }));
    out.push(sheet_with("vcdFirewallRule", &d.fw, ctx, false, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Category", v, "category");
        r.i("Order", v, "seq");
        r.s("Name", v, "rule.name");
        r.b("Enabled", v, "rule.enabled");
        r.t("Action", first(v, &["rule.actionValue", "rule.action"]));
        r.s("Direction", v, "rule.direction");
        r.s("IP protocol", v, "rule.ipProtocol");
        r.t("Sources", if v.is_null() { String::new() } else { fw_names(v, "rule.sourceFirewallGroups") });
        r.t("Destinations", if v.is_null() { String::new() } else { fw_names(v, "rule.destinationFirewallGroups") });
        r.t("Applications", if v.is_null() { String::new() } else { fw_names(v, "rule.applicationPortProfiles") });
        r.b("Logging", v, "rule.logging");
        r.s("Description", v, "rule.description");
    }));
    out.push(sheet_with("vcdDfwRule", &d.dfw, ctx, false, |r, v| {
        r.s("VDC group", v, "group.name");
        r.i("Order", v, "seq");
        r.s("Name", v, "rule.name");
        r.b("Enabled", v, "rule.enabled");
        r.t("Action", first(v, &["rule.actionValue", "rule.action"]));
        r.s("Direction", v, "rule.direction");
        r.s("IP protocol", v, "rule.ipProtocol");
        r.t("Sources", if v.is_null() { String::new() } else { fw_names(v, "rule.sourceFirewallGroups") });
        r.t("Destinations", if v.is_null() { String::new() } else { fw_names(v, "rule.destinationFirewallGroups") });
        r.t("Applications", if v.is_null() { String::new() } else { fw_names(v, "rule.applicationPortProfiles") });
        r.t("Context profiles", join(v, "rule.networkContextProfiles", |x| text(x.get("name"))));
        r.b("Logging", v, "rule.logging");
        r.s("Description", v, "rule.description");
    }));
    out.push(sheet("vcdFirewallGroup", &d.fw_groups, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Type", first(v, &["typeValue", "type"]));
        r.s("Owner", v, "ownerRef.name");
        r.s("Organization", v, "orgRef.name");
        r.s("Edge gateway", v, "edgeGatewayRef.name");
        r.s("IP addresses", v, "ipAddresses");
        r.t("Members", join(v, "members", |x| text(x.get("name"))));
        r.s("Network provider scope", v, "networkProviderScope");
        r.s("Status", v, "status");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdAppPortProfile", &d.app_profiles, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Scope", v, "scope");
        r.s("Organization", v, "orgRef.name");
        r.t("Ports", join(v, "applicationPorts", |p| format!("{} {}", text(p.get("protocol")), text(p.get("destinationPorts"))).trim().to_string()));
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdIpsecVpn", &d.ipsec, ctx, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Name", v, "tunnel.name");
        r.b("Enabled", v, "tunnel.enabled");
        r.s("Local endpoint", v, "tunnel.localEndpoint.localAddress");
        r.s("Local ID", v, "tunnel.localEndpoint.localId");
        r.s("Local networks", v, "tunnel.localEndpoint.localNetworks");
        r.s("Remote endpoint", v, "tunnel.remoteEndpoint.remoteAddress");
        r.s("Remote ID", v, "tunnel.remoteEndpoint.remoteId");
        r.s("Remote networks", v, "tunnel.remoteEndpoint.remoteNetworks");
        r.s("Authentication", v, "tunnel.authenticationMode");
        r.s("Initiation", v, "tunnel.connectorInitiationMode");
        r.s("Security profile", v, "tunnel.securityType");
        r.b("Logging", v, "tunnel.logging");
        r.s("Description", v, "tunnel.description");
    }));
    out.push(sheet("vcdStaticRoute", &d.routes, ctx, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Name", v, "route.name");
        r.s("Network", v, "route.networkCidr");
        r.t("Next hops", join(v, "route.nextHops", |h| {
            let ad = text(h.get("adminDistance"));
            format!("{}{}", text(h.get("ipAddress")), if ad.is_empty() { String::new() } else { format!(" ({ad})") })
        }));
        r.b("System owned", v, "route.systemOwned");
        r.s("Description", v, "route.description");
    }));
    out.push(sheet("vcdLbVirtualService", &d.lb_vs, ctx, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Name", v, "vs.name");
        r.b("Enabled", v, "vs.enabled");
        r.s("Virtual IP", v, "vs.virtualIpAddress");
        r.t("Ports", join(v, "vs.servicePorts", |p| {
            let (a, b) = (text(p.get("portStart")), text(p.get("portEnd")));
            let port = if b.is_empty() || a == b { a } else { format!("{a}-{b}") };
            if boolean(p.get("sslEnabled")) == Some(true) { format!("{port} (SSL)") } else { port }
        }));
        r.s("Application profile", v, "vs.applicationProfile.type");
        r.s("Pool", v, "vs.loadBalancerPoolRef.name");
        r.s("Service engine group", v, "vs.serviceEngineGroupRef.name");
        r.s("Certificate", v, "vs.certificateRef.name");
        r.s("Health", v, "vs.healthStatus");
        r.s("Description", v, "vs.description");
    }));
    out.push(sheet("vcdLbPool", &d.lb_pools, ctx, |r, v| {
        r.s("Edge gateway", v, "edge.name");
        r.s("Organization", v, "edge.org");
        r.s("Name", v, "pool.name");
        r.b("Enabled", v, "pool.enabled");
        r.s("Algorithm", v, "pool.algorithm");
        r.i("Default port", v, "pool.defaultPort");
        r.i("Members", v, "pool.memberCount");
        r.i("Enabled members", v, "pool.enabledMemberCount");
        r.i("Up members", v, "pool.upMemberCount");
        r.s("Health", v, "pool.healthStatus");
        r.s("Description", v, "pool.description");
    }));
    out.push(sheet("vcdOrgNetwork", &d.org_nets, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Organization", v, "orgRef.name");
        r.t("Owner", first(v, &["ownerRef.name", "orgVdc.name"]));
        r.s("Type", v, "networkType");
        r.s("Connected to", v, "connection.routerRef.name");
        r.s("Connection type", v, "connection.connectionType");
        r.t("Gateway CIDR", subnets(v, "subnets.values"));
        r.t("IP ranges", ip_ranges(v, "subnets.values"));
        r.t("DNS", [text(at(v, "subnets.values.0.dnsServer1")), text(at(v, "subnets.values.0.dnsServer2"))].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "));
        r.s("DNS suffix", v, "subnets.values.0.dnsSuffix");
        r.n("Total IPs", int(v.get("totalIpCount")).or_else(|| sum_ints(v, "subnets.values", "totalIpCount")));
        r.n("Used IPs", int(v.get("usedIpCount")).or_else(|| sum_ints(v, "subnets.values", "usedIpCount")));
        r.b("Shared", v, "shared");
        r.s("Status", v, "status");
        r.s("Backing type", v, "backingNetworkType");
        r.s("Backing", v, "backingNetworkId");
        r.s("Parent network", v, "parentNetworkId.name");
        r.b("Guest VLAN tagging", v, "guestVlanTaggingAllowed");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("id"))));
    }));
    out.push(sheet("vcdVApp", &d.vapps, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Org VDC", v, "vdcName");
        r.s("Status", v, "status");
        r.b("Deployed", v, "isDeployed");
        r.i("VMs", v, "numberOfVMs");
        r.i("vCPUs", v, "numberOfCpus");
        r.i("Memory MiB", v, "memoryAllocationMB");
        r.n("Storage MiB", int(v.get("totalStorageAllocatedMb")).or_else(|| int(v.get("storageKB")).map(|k| k / 1024)));
        r.s("Owner", v, "ownerName");
        r.d("Created", v, "creationDate");
        r.b("Expired", v, "isExpired");
        r.b("Maintenance mode", v, "isInMaintenanceMode");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("href"))));
    }));
    out.push(sheet("vcdVM", &d.vms, ctx, |r, v| {
        let disks: Vec<&Value> = arr(v, "_d.vmSpecSection.diskSection.diskSettings");
        let nics = section(v.get("_d").unwrap_or(&Value::Null), "NetworkConnectionSectionType").map(|s| arr(s, "networkConnection").len());
        r.t("Name", r.ctx.vm(&text(v.get("name"))));
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Org VDC", v, "vdcName");
        r.s("vApp", v, "containerName");
        r.s("Status", v, "status");
        r.b("Deployed", v, "isDeployed");
        r.s("Guest OS", v, "guestOs");
        r.s("Detected guest OS", v, "detectedGuestOs");
        r.i("vCPUs", v, "numberOfCpus");
        r.i("Cores per socket", v, "_d.vmSpecSection.numCoresPerSocket");
        r.i("Memory MiB", v, "memoryMB");
        r.n("Disks", if v.get("_d").is_some_and(|x| !x.is_null()) { Some(disks.len() as i64) } else { None });
        r.n("Disk MiB", if disks.is_empty() { None } else { Some(disks.iter().filter_map(|x| int(x.get("sizeMb"))).sum()) });
        r.n("NICs", nics.map(|n| n as i64));
        let ip = text(v.get("ipAddress"));
        r.t("Primary IP", r.ctx.ip(&ip));
        r.s("Network", v, "networkName");
        r.s("Storage policy", v, "storageProfileName");
        r.s("Sizing policy", v, "_d.computePolicy.vmSizingPolicy.name");
        r.s("Placement policy", v, "_d.computePolicy.vmPlacementPolicy.name");
        r.b("Policy compliant", v, "isComputePolicyCompliant");
        r.b("vGPU policy", v, "hasVgpuPolicy");
        r.i("Hardware version", v, "hardwareVersion");
        r.i("VMware Tools version", v, "vmToolsVersion");
        r.s("Firmware", v, "firmware");
        r.b("TPM", v, "tpmPresent");
        r.b("Encrypted", v, "encrypted");
        let host = text(v.get("hostName"));
        r.t("Host", r.ctx.host(&host));
        r.s("Datastore", v, "datastoreName");
        r.t("vCenter", nm.of(&text(v.get("vc"))));
        r.t("VM name in vCenter", r.ctx.vm(&text(v.get("vmNameInVc"))));
        r.s("MoRef", v, "moref");
        r.d("Created", v, "dateCreated");
        r.b("Expired", v, "isExpired");
        r.s("Description", v, "description");
        r.t("Id", uuid_of(&text(v.get("href"))));
    }));
    let mut nic_items = Vec::new();
    let mut disk_items = Vec::new();
    for vm in &d.vms {
        let base = json!({
            "vm": text(vm.get("name")), "org": nm.of(&text(vm.get("org"))), "vdc": text(vm.get("vdcName")), "vapp": text(vm.get("containerName")),
        });
        let detail = vm.get("_d").unwrap_or(&Value::Null);
        if let Some(s) = section(detail, "NetworkConnectionSectionType") {
            let primary = text(s.get("primaryNetworkConnectionIndex"));
            for n in arr(s, "networkConnection") {
                nic_items.push(json!({"vm": base, "nic": n, "primary": primary}));
            }
        }
        for disk in arr(detail, "vmSpecSection.diskSection.diskSettings") {
            disk_items.push(json!({"vm": base, "disk": disk}));
        }
    }
    out.push(sheet("vcdVMNic", &nic_items, ctx, |r, v| {
        r.t("VM", r.ctx.vm(&text(at(v, "vm.vm"))));
        r.s("Organization", v, "vm.org");
        r.s("Org VDC", v, "vm.vdc");
        r.s("vApp", v, "vm.vapp");
        r.i("NIC", v, "nic.networkConnectionIndex");
        let idx = text(at(v, "nic.networkConnectionIndex"));
        r.bv("Primary", if v.is_null() { None } else { Some(!idx.is_empty() && idx == text(v.get("primary"))) });
        r.b("Connected", v, "nic.isConnected");
        r.s("Network", v, "nic.network");
        r.s("Adapter type", v, "nic.networkAdapterType");
        r.s("IP mode", v, "nic.ipAddressAllocationMode");
        let ip = text(at(v, "nic.ipAddress"));
        r.t("IP address", r.ctx.ip(&ip));
        let ext = text(at(v, "nic.externalIpAddress"));
        r.t("External IP", r.ctx.ip(&ext));
        r.s("MAC", v, "nic.macAddress");
    }));
    out.push(sheet("vcdVMDisk", &disk_items, ctx, |r, v| {
        r.t("VM", r.ctx.vm(&text(at(v, "vm.vm"))));
        r.s("Organization", v, "vm.org");
        r.s("Org VDC", v, "vm.vdc");
        r.s("vApp", v, "vm.vapp");
        r.s("Disk", v, "disk.diskId");
        r.i("Size MiB", v, "disk.sizeMb");
        r.t("Controller", controller(&text(at(v, "disk.adapterType"))));
        r.i("Bus", v, "disk.busNumber");
        r.i("Unit", v, "disk.unitNumber");
        r.b("Thin", v, "disk.thinProvisioned");
        r.s("Storage policy", v, "disk.storageProfile.name");
        r.i("IOPS", v, "disk.iops");
        r.b("Shareable", v, "disk.shareable");
        r.b("Encrypted", v, "disk.encrypted");
        r.s("Named disk", v, "disk.disk.name");
    }));
    out.push(sheet("vcdCatalog", &d.catalogs, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Organization", v, "orgName");
        r.s("Owner", v, "ownerName");
        r.b("Published", v, "isPublished");
        r.b("Shared", v, "isShared");
        r.i("Templates", v, "numberOfTemplates");
        r.i("Media", v, "numberOfMedia");
        r.b("Local", v, "isLocal");
        r.d("Created", v, "creationDate");
    }));
    out.push(sheet("vcdVAppTemplate", &d.templates, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Catalog", v, "catalogName");
        r.s("Org VDC", v, "vdcName");
        r.s("Status", v, "status");
        r.s("Storage policy", v, "storageProfileName");
        r.s("Owner", v, "ownerName");
        r.b("Gold master", v, "isGoldMaster");
        r.b("Published", v, "isPublished");
        r.b("Expired", v, "isExpired");
        r.d("Created", v, "creationDate");
        r.d("Last updated", v, "lastUpdatedTime");
    }));
    out.push(sheet("vcdMedia", &d.media, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Catalog", v, "catalogName");
        r.s("Org VDC", v, "vdcName");
        r.n("Size MiB", mib_of_bytes(int(v.get("storageB"))));
        r.s("Status", v, "status");
        r.s("Storage policy", v, "storageProfileName");
        r.s("Owner", v, "ownerName");
        r.s("Media type", v, "mediaType");
        r.d("Created", v, "creationDate");
    }));
    out.push(sheet("vcdNamedDisk", &d.named_disks, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Org VDC", v, "vdcName");
        r.i("Size MiB", v, "sizeMb");
        r.s("Storage policy", v, "storageProfileName");
        r.t("Bus type", first(v, &["busTypeDesc", "busType"]));
        r.b("Attached", v, "isAttached");
        r.i("Attached VMs", v, "attachedVmCount");
        r.b("Shareable", v, "isShareable");
        r.s("Sharing type", v, "sharingType");
        r.b("Encrypted", v, "encrypted");
        r.s("Datastore", v, "datastoreName");
        r.s("Owner", v, "ownerName");
        r.s("Status", v, "status");
        r.i("IOPS limit", v, "iopsLimit");
        r.s("Description", v, "description");
    }));
    out.push(sheet("vcdUser", &d.users, ctx, |r, v| {
        r.s("Organization", v, "org");
        r.s("User name", v, "user.username");
        r.s("Full name", v, "user.fullName");
        r.b("Enabled", v, "user.enabled");
        r.s("Provider type", v, "user.providerType");
        r.t("Roles", join(v, "user.roleEntityRefs", |x| text(x.get("name"))));
        r.b("Role from group", v, "user.isGroupRole");
        r.b("Locked", v, "user.locked");
        r.b("Stranded", v, "user.stranded");
        r.i("Deployed VM quota", v, "user.deployedVmQuota");
        r.i("Stored VM quota", v, "user.storedVmQuota");
        r.s("Description", v, "user.description");
    }));
    out.push(sheet("vcdGroup", &d.groups, ctx, |r, v| {
        r.s("Name", v, "name");
        r.t("Organization", nm.of(&text(v.get("org"))));
        r.s("Role", v, "roleName");
        r.s("Provider type", v, "identityProviderType");
        r.b("Read only", v, "isReadOnly");
    }));
    out.push(sheet("vcdRole", &d.roles, ctx, |r, v| {
        r.s("Organization", v, "org");
        r.s("Name", v, "role.name");
        r.b("Read only", v, "role.readOnly");
        r.s("Bundle key", v, "role.bundleKey");
        r.s("Description", v, "role.description");
    }));
    out.push(sheet("vcdHealth", &health(d, &nm, ctx), ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Kind", v, "kind");
        r.s("Organization", v, "org");
        r.s("Message", v, "message");
    }));
    let meta = json!({
        "server": ctx.server, "version": d.product_version(), "api": ctx.version,
        "collector": env!("CARGO_PKG_VERSION"), "zone": crate::util::zone_label(), "anon": ctx.anon.is_some(),
    });
    out.push(sheet("vcdMetaData", &[meta], ctx, |r, v| {
        r.s("Cloud Director", v, "server");
        r.s("Cloud Director version", v, "version");
        r.s("API version", v, "api");
        r.s("VEAT-Collector version", v, "collector");
        r.put("xlsx creation datetime", true, if v.is_null() { Cell::E } else { Cell::D(crate::util::now_local()) });
        r.s("Time zone", v, "zone");
        r.b("Anonymized", v, "anon");
    }));
    out
}

/// vcdHealth: things worth a look, one row each.
fn health(d: &Data, nm: &Names, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let mut add = |name: String, kind: &str, org: String, msg: String| h.push(json!({"name": name, "kind": kind, "org": org, "message": msg}));
    for c in &d.cells {
        if int(c.get("isActive")) == Some(0) || boolean(c.get("isActive")) == Some(false) {
            add(text(c.get("name")), "Cell", String::new(), "cell is not active".into());
        }
    }
    for v in &d.vcenters {
        let n = text(v.get("name"));
        if boolean(v.get("isEnabled")) == Some(false) {
            add(n.clone(), "vCenter", String::new(), "vCenter is disabled".into());
        }
        let ls = text(v.get("listenerState"));
        if !ls.is_empty() && ls != "CONNECTED" {
            add(n.clone(), "vCenter", String::new(), format!("listener state {ls}"));
        }
        let ch = text(v.get("clusterHealthStatus"));
        if !ch.is_empty() && ch != "GREEN" {
            add(n, "vCenter", String::new(), format!("cluster health {ch}"));
        }
    }
    for x in &d.hosts {
        let n = ctx.host(&text(x.get("name")));
        if boolean(x.get("isInMaintenanceMode")) == Some(true) {
            add(n.clone(), "Host", String::new(), "in maintenance mode".into());
        }
        let cs = text(x.get("connectionState"));
        if !cs.is_empty() && !cs.eq_ignore_ascii_case("CONNECTED") {
            add(n.clone(), "Host", String::new(), format!("connection state {cs}"));
        }
        if boolean(x.get("isHung")) == Some(true) {
            add(n, "Host", String::new(), "host agent is hung".into());
        }
    }
    for x in &d.datastores {
        if let (Some(c), Some(u)) = (int(x.get("storageMB")), int(x.get("storageUsedMB")))
            && c > 0
        {
            let free = (c - u) as f64 * 100.0 / c as f64;
            if free < 10.0 {
                add(text(x.get("name")), "Datastore", String::new(), format!("{free:.1}% free"));
            }
        }
    }
    for x in &d.vdc_sp {
        if let Some(p) = pct(int(x.get("storageUsedMB")), int(x.get("storageLimitMB")))
            && p >= 90.0
        {
            add(format!("{} / {}", text(x.get("vdcName")), text(x.get("name"))), "Storage policy", nm.of(&text(x.get("org"))), format!("{p:.1}% of the limit used"));
        }
    }
    for x in &d.org_vdcs {
        if boolean(x.get("isEnabled")) == Some(false) {
            add(text(x.get("name")), "Org VDC", text(x.get("orgName")), "org VDC is disabled".into());
        }
    }
    for x in &d.edges {
        let st = text(x.get("status"));
        if !st.is_empty() && st != "REALIZED" {
            add(text(x.get("name")), "Edge gateway", text(at(x, "orgRef.name")), format!("status {st}"));
        }
    }
    for x in &d.org_nets {
        let st = text(x.get("status"));
        if !st.is_empty() && st != "REALIZED" {
            add(text(x.get("name")), "Org VDC network", text(at(x, "orgRef.name")), format!("status {st}"));
        }
    }
    for x in &d.vms {
        let n = ctx.vm(&text(x.get("name")));
        let org = nm.of(&text(x.get("org")));
        if boolean(x.get("isComputePolicyCompliant")) == Some(false) {
            add(n.clone(), "VM", org.clone(), "not compliant with its VM policy".into());
        }
        let st = text(x.get("status"));
        if st.contains("FAIL") || st == "UNRESOLVED" || st == "UNKNOWN" || st == "UNRECOGNIZED" {
            add(n.clone(), "VM", org.clone(), format!("status {st}"));
        }
        if boolean(x.get("isExpired")) == Some(true) {
            add(n, "VM", org, "lease expired".into());
        }
    }
    for x in &d.vapps {
        if boolean(x.get("isExpired")) == Some(true) {
            add(text(x.get("name")), "vApp", nm.of(&text(x.get("org"))), "lease expired".into());
        }
    }
    for x in &d.certs {
        if let Some((_, _, _, until)) = cert_info(&text(x.get("certificate"))) {
            let days = (until - chrono::Utc::now().timestamp()).div_euclid(86_400);
            if days < 0 {
                add(text(x.get("alias")), "Certificate", String::new(), format!("expired {} day(s) ago", -days));
            } else if days <= 30 {
                add(text(x.get("alias")), "Certificate", String::new(), format!("expires in {days} day(s)"));
            }
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx<'static> {
        Ctx { anon: None, server: "vcd.example.com:443".into(), version: "39.0".into() }
    }

    #[test]
    fn paths_and_text() {
        let v = json!({"a": {"b": [{"c": 5}, {"c": "x"}]}, "n": null, "t": true, "names": [{"name": "p"}, {"name": "q"}]});
        assert_eq!(text(at(&v, "a.b.0.c")), "5");
        assert_eq!(text(at(&v, "a.b.1.c")), "x");
        assert!(at(&v, "n").is_none() && at(&v, "a.b.9").is_none());
        assert_eq!(text(at(&v, "t")), "True");
        assert_eq!(text(at(&v, "names")), "p, q");
        assert_eq!(int(Some(&json!("42"))), Some(42));
    }

    #[test]
    fn headers_match_rows() {
        let mut d = Data::default();
        d.vms.push(json!({"name": "web01", "org": "https://x/api/org/1", "numberOfCpus": 2, "_d": {
            "section": [{"_type": "NetworkConnectionSectionType", "primaryNetworkConnectionIndex": 0,
                "networkConnection": [{"network": "net1", "networkConnectionIndex": 0, "ipAddress": "10.0.0.5", "isConnected": true}]}],
            "vmSpecSection": {"numCoresPerSocket": 2, "diskSection": {"diskSettings": [{"diskId": "2000", "sizeMb": 16384, "adapterType": "5"}]}}}}));
        d.orgs.push(json!({"name": "acme", "id": "urn:vcloud:org:1"}));
        let built = build(&d, &ctx());
        for b in &built {
            assert_eq!(b.headers.len(), b.dates.len(), "{}", b.name);
            for r in &b.rows {
                assert_eq!(r.len(), b.headers.len(), "{}", b.name);
            }
            assert_eq!(b.headers.last().map(String::as_str), Some("VCD Server"));
        }
        let get = |n: &str| built.iter().find(|b| b.name == n).unwrap();
        let vm = get("vcdVM");
        let col = |b: &Built, h: &str| b.headers.iter().position(|x| x == h).unwrap();
        assert_eq!(vm.rows[0][col(vm, "Organization")], Cell::s("acme"));
        assert_eq!(vm.rows[0][col(vm, "Disk MiB")], Cell::I(16384));
        assert_eq!(vm.rows[0][col(vm, "NICs")], Cell::I(1));
        let nic = get("vcdVMNic");
        assert_eq!(nic.rows[0][col(nic, "Primary")], Cell::B(true));
        let disk = get("vcdVMDisk");
        assert_eq!(disk.rows[0][col(disk, "Controller")], Cell::s("VMware Paravirtual"));
        let names: Vec<&str> = built.iter().map(|b| b.name).collect();
        let mut sorted = names.clone();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
        assert!(names.iter().all(|n| n.len() <= 31));
    }

    #[test]
    fn versions() {
        let xml = r#"<SupportedVersions><VersionInfo deprecated="true"><Version>36.0</Version></VersionInfo><VersionInfo deprecated="false"><Version>38.1</Version></VersionInfo><VersionInfo deprecated="false"><Version>39.0</Version></VersionInfo><VersionInfo deprecated="false"><Version>41.0</Version></VersionInfo></SupportedVersions>"#;
        let l = super::super::parse_versions(xml);
        assert_eq!(l.len(), 4);
        assert_eq!(super::super::pick_version(&l).as_deref(), Some("39.0"));
        assert_eq!(super::super::uuid_of("urn:vcloud:org:abc-1"), "abc-1");
        assert_eq!(super::super::uuid_of("https://vcd/api/vApp/vm-abc-2"), "abc-2");
        assert_eq!(super::super::path_of("https://public.example.com/api/admin/vdc/1"), "/api/admin/vdc/1");
    }
}
